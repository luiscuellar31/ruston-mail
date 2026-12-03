//! Export reconstructed MIME messages to `.eml` files.

use super::Client;
use super::read::{FullMessage, UnreadableMessage};
use crate::api;
use crate::api::messages::{ListQuery, is_last_page};
use crate::error::{Error, Result};
use crate::mail::attachments::safe_attachment_name;
use crate::model::MimeType;
use crate::model::enums::resolve_folder;
use crate::model::message::{Attachment, MessageMetadata, Recipient};
pub use crate::private_file::create_private;
use base64::{Engine, engine::general_purpose::STANDARD};
use futures::{StreamExt, stream};
use std::collections::HashSet;
use std::io::{self, BufWriter, Write};
use std::path::{Path, PathBuf};

/// Every part is base64, which never contains `-`, so this fixed boundary
/// cannot turn up inside one.
const MIME_BOUNDARY: &str = "ruston-mail-export";
/// Messages an export lists at a time.
const EXPORT_PAGE_SIZE: u32 = 50;
/// Messages an export downloads and opens at once, as `index` does.
const EXPORT_CONCURRENCY: usize = 3;
/// Bytes per base64 line: 57 encode to 76 characters, the longest line RFC
/// 2045 allows.
const BASE64_LINE_BYTES: usize = 57;
/// Text bytes per RFC 2047 encoded word, so a word, 60 characters once
/// encoded, fits on a 76-character line after a header's name.
const ENCODED_WORD_BYTES: usize = 36;
/// Percent-encoded characters per RFC 2231 filename section, each on a short
/// folded line of its own.
const FILENAME_SECTION_BYTES: usize = 40;
/// The longest address an export writes; a longer one is refused.
const MAX_ADDRESS_LEN: usize = 512;
/// The longest message ID an export writes, which keeps each of its lines
/// within RFC 5322's 998 characters; a longer one is left out.
const MAX_MESSAGE_ID_LEN: usize = 900;
/// The longest MIME type an export trusts: RFC 6838 allows 127 characters on
/// each side of the slash.
const MAX_MIME_TYPE_LEN: usize = 255;
/// The symbols a MIME type's names may hold besides letters and digits: RFC
/// 6838's restricted-name-chars.
const MIME_TOKEN_SYMBOLS: &[u8] = b"!#$&^_.+-";
/// The symbols an RFC 5987 attr-char may be besides letters and digits; any
/// other byte of a filename is percent-encoded.
const ATTR_CHAR_SYMBOLS: &[u8] = b"!#$&+-.^_`|~";
/// What an exported message's file name starts and ends with.
const EXPORT_FILE_PREFIX: &str = "message-";
const EXPORT_FILE_SUFFIX: &str = ".eml";

/// What an export did with the messages it went through.
#[derive(Debug, Default)]
pub struct ExportReport {
    /// Messages written to a new file.
    pub written: usize,
    /// Messages whose file an earlier export already wrote.
    pub already_exported: usize,
    /// Messages with no file, because they or their attachments could not be
    /// opened.
    pub skipped: Vec<UnreadableMessage>,
}

/// What exporting one message did.
enum Exported {
    Written,
    AlreadyThere,
    Skipped(Box<UnreadableMessage>),
}

impl Client {
    /// Writes up to `max` of a folder's messages into `out_dir`, each rebuilt
    /// as a MIME `.eml` file with its attachments decrypted, as
    /// [`export_folder_report`](Self::export_folder_report) does. Returns the
    /// number written, or the error of the first message that could not be
    /// exported, once the others are written.
    pub async fn export_folder(&self, folder: &str, out_dir: &Path, max: u32) -> Result<usize> {
        let report = self.export_folder_report(folder, out_dir, max).await?;
        match report.skipped.into_iter().next() {
            Some(skipped) => Err(skipped.error),
            None => Ok(report.written),
        }
    }

    /// Writes up to `max` of a folder's messages into `out_dir`, each rebuilt
    /// as a MIME `.eml` file with its attachments decrypted, and reports what
    /// happened to each. Existing files are never replaced: a message whose
    /// file is already there counts as exported, so running again into the
    /// same folder resumes. A message that cannot be opened, or whose
    /// attachments cannot be, is skipped and the others are still exported.
    /// A failed request stops the export.
    pub async fn export_folder_report(
        &self,
        folder: &str,
        out_dir: &Path,
        max: u32,
    ) -> Result<ExportReport> {
        self.export_folder_pages(folder, out_dir, max, EXPORT_PAGE_SIZE)
            .await
    }

    /// [`export_folder_report`](Self::export_folder_report), listing the
    /// folder `page_size` messages at a time.
    ///
    /// The folder may change while it runs. Mail that comes meanwhile pushes
    /// the last messages of a page onto the next, where they are passed over;
    /// mail deleted or moved out moves later messages up into pages already
    /// gone through, shrinking the total, so those pages are listed again.
    pub(crate) async fn export_folder_pages(
        &self,
        folder: &str,
        out_dir: &Path,
        max: u32,
        page_size: u32,
    ) -> Result<ExportReport> {
        std::fs::create_dir_all(out_dir)?;
        let label = resolve_folder(folder);
        let max = usize::try_from(max).unwrap_or(usize::MAX);
        let mut report = ExportReport::default();
        // Every message gone through counts, once, so a rerun covers the
        // same ones.
        let mut gone_through = HashSet::new();
        let mut last_total = None;
        let mut page = 0u32;
        while gone_through.len() < max {
            let query = ListQuery::folder_page(label.clone(), page, page_size);
            let (total, messages) = api::messages::list_messages(self.http(), &query).await?;
            let mut ids = Vec::new();
            for meta in &messages {
                if gone_through.len() == max {
                    break;
                }
                if gone_through.insert(meta.id.clone()) {
                    ids.push(meta.id.as_str());
                }
            }
            // A few at once, each reported in listing order; a failure that
            // stops the export lets go of the others under way.
            let mut exports = stream::iter(ids)
                .map(|id| self.export_message(id, out_dir))
                .buffered(EXPORT_CONCURRENCY);
            while let Some(exported) = exports.next().await {
                match exported? {
                    Exported::Written => report.written += 1,
                    Exported::AlreadyThere => report.already_exported += 1,
                    Exported::Skipped(skipped) => report.skipped.push(*skipped),
                }
            }
            let shrunk = last_total.map_or(0, |before: u32| before.saturating_sub(total));
            last_total = Some(total);
            if shrunk > 0 {
                page = page.saturating_sub(shrunk.div_ceil(page_size));
                continue;
            }
            if messages.is_empty() || is_last_page(messages.len(), page_size) {
                break;
            }
            page += 1;
            // One page past the folder's total is as far as mail arriving
            // meanwhile pushes a message; Proton answering a full page
            // whatever page was asked would otherwise go on forever.
            if u64::from(page) * u64::from(page_size) >= u64::from(total) + u64::from(page_size) {
                break;
            }
        }
        tracing::info!(
            target: "ruston_core::mail",
            folder,
            exported = report.written,
            already_exported = report.already_exported,
            skipped = report.skipped.len(),
            "export_folder"
        );
        Ok(report)
    }

    async fn export_message(&self, message_id: &str, out_dir: &Path) -> Result<Exported> {
        let path = out_dir.join(export_filename(message_id));
        // Only finished files ever get this name.
        if std::fs::symlink_metadata(&path).is_ok() {
            return Ok(Exported::AlreadyThere);
        }
        let mut message = api::messages::get_message(self.http(), message_id).await?;
        let header = message.header.take();
        // What a report of it would name, kept apart: the message itself,
        // its encrypted body and all, goes to be opened.
        let (meta, reply_tos) = (message.meta.clone(), message.reply_tos.clone());
        // The file carries no word on who signed the body, so the sender's
        // keys are asked for only for a PGP/MIME body, whose signature also
        // covers the parts written from it: one lookup a message is what
        // gets a long export refused for asking too much. A lookup that
        // fails leaves that body unverified, as reading shows it.
        let sender_pubs = if message.mime_type.starts_with("multipart/") {
            self.verifier_keys(&message.meta.sender.address).await
        } else {
            Vec::new()
        };
        let (full, mut inside) = match self.open_message_and_parts(message, sender_pubs).await {
            Ok(opened) => opened,
            Err(error) => return Ok(skipped(meta, reply_tos, error)),
        };
        // The file is written under a hidden name and moved into place once
        // complete, so an interrupted export never leaves a partial file
        // that a rerun would take as exported.
        let temp = Unfinished(out_dir.join(format!(".{}.tmp", export_filename(message_id))));
        // One left by an interrupted export is incomplete.
        let _ = std::fs::remove_file(&temp.0);
        let mut file = BufWriter::new(create_private(&temp.0)?);

        let result = async {
            let mut eml = EmlWriter::new(&mut file, &full, header.as_deref())?;
            // Those inside a PGP/MIME body come from the one opened here.
            let refused = full.verdict == crate::crypto::Verdict::Invalid;
            for attachment in &full.attachments {
                let (_, bytes) = self
                    .take_attachment(&full.meta, attachment, &mut inside, refused)
                    .await?;
                eml.attachment(attachment, &bytes)?;
            }
            eml.finish()?;
            file.flush()?;
            file.get_ref().sync_all()?;
            Ok(())
        }
        .await;

        drop(file);
        let placed = result.and_then(|()| place_export(&temp.0, &path));
        drop(temp);
        match placed {
            Ok(true) => Ok(Exported::Written),
            Ok(false) => Ok(Exported::AlreadyThere),
            Err(error) if is_about_the_message(&error) => {
                Ok(skipped(full.meta, full.reply_tos, error))
            }
            Err(error) => Err(error),
        }
    }
}

/// The hidden file a message is written into, removed once the message is
/// done with: placed, failed, or let go of when another message's failure
/// stops the export.
struct Unfinished(PathBuf);

impl Drop for Unfinished {
    fn drop(&mut self) {
        // After a hard link the file has both names; after anything else
        // the hidden one is gone or unfinished.
        let _ = std::fs::remove_file(&self.0);
    }
}

fn skipped(meta: MessageMetadata, reply_tos: Vec<Recipient>, error: Error) -> Exported {
    tracing::debug!(target: "ruston_core::mail", message_id = %meta.id, error = %error, "message skipped by export");
    Exported::Skipped(Box::new(UnreadableMessage {
        meta,
        reply_tos,
        error,
    }))
}

/// Whether writing a message's file failed because of that message alone,
/// so the export skips it and goes on. Anything else, such as a failed
/// request or a full disk, would fail the next message too and stops the
/// export.
///
/// A request Proton refuses for what it asks, as it refuses the keys of a
/// sender's address it no longer has, is refused the same on every run: an
/// export that stopped there would never get past that message. One refused
/// for the session, or while Proton is busy or down, is not about it.
fn is_about_the_message(error: &Error) -> bool {
    match error {
        Error::Crypto(_)
        | Error::AttachmentVerificationFailed
        | Error::AttachmentTooLarge { .. }
        | Error::ResponseTooLarge { .. }
        | Error::Other(_) => true,
        Error::Api(refusal) => !refusal.refuses_session() && !refusal.may_pass(),
        Error::Unauthorized
        | Error::HumanVerification(_)
        | Error::Http(_)
        | Error::AttachmentBatchTooLarge { .. }
        | Error::AttachmentUnavailable { .. }
        | Error::SendUnconfirmed { .. }
        | Error::Json(_)
        | Error::Srp(_)
        | Error::Session(_)
        | Error::SessionAddressMismatch
        | Error::MailboxPasswordRequired
        | Error::SecurityKeyRequired
        | Error::UserKeysLocked
        | Error::Cache(_)
        | Error::CacheChanged(_)
        | Error::Io(_)
        | Error::NotFound { .. }
        | Error::Ambiguous(_) => false,
    }
}

/// Moves a finished export from `temp` to `path` unless a file is already
/// there, and says whether it moved. A hard link fails when the name is
/// taken, so nothing is ever replaced; on a file system without hard links,
/// a rename follows a check that the name is free.
fn place_export(temp: &Path, path: &Path) -> Result<bool> {
    match std::fs::hard_link(temp, path) {
        Ok(()) => Ok(true),
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => Ok(false),
        Err(_) if std::fs::symlink_metadata(path).is_ok() => Ok(false),
        Err(_) => {
            std::fs::rename(temp, path)?;
            Ok(true)
        }
    }
}

/// Hex preserves every ID byte and stays distinct on case-insensitive filesystems.
fn export_filename(id: &str) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut name =
        String::with_capacity(EXPORT_FILE_PREFIX.len() + id.len() * 2 + EXPORT_FILE_SUFFIX.len());
    name.push_str(EXPORT_FILE_PREFIX);
    for byte in id.bytes() {
        name.push(HEX[(byte >> 4) as usize] as char);
        name.push(HEX[(byte & 0x0f) as usize] as char);
    }
    name.push_str(EXPORT_FILE_SUFFIX);
    name
}

struct EmlWriter<W: Write> {
    out: W,
    multipart: bool,
}

impl<W: Write> EmlWriter<W> {
    /// Starts the export of `message`: writes its headers and its body, so
    /// only its attachments and the end are left to write. `original_headers`
    /// are the message's own headers as Proton keeps them, which name the
    /// messages it answers.
    fn new(mut out: W, message: &FullMessage, original_headers: Option<&str>) -> Result<Self> {
        write_address_header(&mut out, "From", std::slice::from_ref(&message.meta.sender))?;
        write_address_header(&mut out, "To", &message.meta.to_list)?;
        write_address_header(&mut out, "Cc", &message.meta.cc_list)?;
        write_address_header(&mut out, "Bcc", &message.meta.bcc_list)?;
        write_reply_to(&mut out, message)?;
        write_encoded_header(&mut out, "Subject", &message.meta.subject)?;
        write!(out, "Date: {}\r\n", date_header(message.meta.time))?;
        write_thread_headers(
            &mut out,
            message.meta.external_id.as_deref(),
            original_headers,
        )?;
        out.write_all(b"MIME-Version: 1.0\r\n")?;

        let multipart = !message.attachments.is_empty();
        if multipart {
            write!(
                out,
                "Content-Type: multipart/mixed; boundary=\"{MIME_BOUNDARY}\"\r\n\r\n--{MIME_BOUNDARY}\r\n"
            )?;
        }
        let body_type = if crate::html::is_html_mime(&message.mime_type) {
            MimeType::Html
        } else {
            MimeType::PlainText
        }
        .as_str();
        write!(
            out,
            "Content-Type: {body_type}; charset=UTF-8\r\nContent-Transfer-Encoding: base64\r\n\r\n"
        )?;
        write_base64_text(&mut out, &message.body)?;
        Ok(Self { out, multipart })
    }

    fn attachment(&mut self, attachment: &Attachment, bytes: &[u8]) -> Result<()> {
        if !self.multipart {
            return Err(Error::Other("attachment in non-multipart export".into()));
        }
        write!(
            self.out,
            "--{MIME_BOUNDARY}\r\nContent-Type: {}\r\nContent-Transfer-Encoding: base64\r\nContent-Disposition: {}",
            attachment_content_type(attachment),
            if attachment.is_inline() {
                "inline"
            } else {
                "attachment"
            }
        )?;
        write_filename_parameter(&mut self.out, &safe_attachment_name(&attachment.name))?;
        self.out.write_all(b"\r\n\r\n")?;
        write_base64_bytes(&mut self.out, bytes)?;
        Ok(())
    }

    fn finish(mut self) -> Result<W> {
        if self.multipart {
            write!(self.out, "--{MIME_BOUNDARY}--\r\n")?;
        }
        Ok(self.out)
    }
}

fn checked_address(address: &str) -> Result<&str> {
    if address.is_empty()
        || address.len() > MAX_ADDRESS_LEN
        || address
            .chars()
            .any(|c| c.is_control() || c == '<' || c == '>')
    {
        return Err(Error::Other(
            "message has an invalid address for EML export".into(),
        ));
    }
    Ok(address)
}

fn write_address_header<W: Write>(out: &mut W, field: &str, addresses: &[Recipient]) -> Result<()> {
    if addresses.is_empty() {
        return Ok(());
    }
    write!(out, "{field}:")?;
    for (index, recipient) in addresses.iter().enumerate() {
        let address = checked_address(&recipient.address)?;
        if index > 0 {
            out.write_all(b",\r\n")?;
        }
        if !recipient.name.is_empty() {
            write_encoded_words(out, &recipient.name)?;
            write!(out, "\r\n <{address}>")?;
        } else {
            write!(out, " <{address}>")?;
        }
    }
    out.write_all(b"\r\n")?;
    Ok(())
}

/// Reply-To, when it names someone besides the sender. An address that
/// cannot be written safely is left out, not the message.
/// The moment `time`, in Unix seconds, as an RFC 2822 date in UTC. A time no
/// such date can hold is written as the epoch.
fn date_header(time: i64) -> String {
    jiff::Timestamp::from_second(time)
        .and_then(|time| {
            jiff::fmt::rfc2822::to_string(&time.to_zoned_datetime(jiff::tz::TimeZone::UTC))
        })
        .unwrap_or_else(|_| "Thu, 1 Jan 1970 00:00:00 +0000".to_owned())
}

fn write_reply_to<W: Write>(out: &mut W, message: &FullMessage) -> Result<()> {
    let reply_tos: Vec<Recipient> = message
        .reply_tos
        .iter()
        .filter(|recipient| checked_address(&recipient.address).is_ok())
        .cloned()
        .collect();
    let sender = &message.meta.sender.address;
    if reply_tos
        .iter()
        .all(|recipient| recipient.address.eq_ignore_ascii_case(sender))
    {
        return Ok(());
    }
    write_address_header(out, "Reply-To", &reply_tos)
}

/// Message-ID, In-Reply-To and References, so a mail program that imports
/// the file can place it in its conversation. `external_id` is Proton's copy
/// of the Message-ID; `original_headers` name the messages it answers.
fn write_thread_headers<W: Write>(
    out: &mut W,
    external_id: Option<&str>,
    original_headers: Option<&str>,
) -> Result<()> {
    let original = original_headers
        .and_then(|headers| mail_parser::MessageParser::default().parse_headers(headers));
    let message_id =
        external_id.or_else(|| original.as_ref().and_then(|original| original.message_id()));
    write_message_ids(out, "Message-ID", message_id)?;
    if let Some(original) = &original {
        for (field, ids) in [
            ("In-Reply-To", original.in_reply_to()),
            ("References", original.references()),
        ] {
            let ids = ids.as_text_list().unwrap_or_default();
            write_message_ids(out, field, ids.iter().map(|id| id.as_ref()))?;
        }
    }
    Ok(())
}

/// A header of message IDs, one to a line; an ID that could break the header
/// is left out, and with no ID left, so is the header.
fn write_message_ids<'a, W: Write>(
    out: &mut W,
    field: &str,
    ids: impl IntoIterator<Item = &'a str>,
) -> Result<()> {
    let mut ids = ids.into_iter().filter_map(checked_message_id);
    let Some(first) = ids.next() else {
        return Ok(());
    };
    write!(out, "{field}: <{first}>")?;
    for id in ids {
        write!(out, "\r\n <{id}>")?;
    }
    out.write_all(b"\r\n")?;
    Ok(())
}

/// `id` without angle brackets, when it can go between them: printable ASCII
/// with no bracket, short enough for its line.
fn checked_message_id(id: &str) -> Option<&str> {
    let id = id.trim();
    let id = id
        .strip_prefix('<')
        .and_then(|id| id.strip_suffix('>'))
        .unwrap_or(id);
    let printable = |c: char| c.is_ascii_graphic() && c != '<' && c != '>';
    (!id.is_empty() && id.len() <= MAX_MESSAGE_ID_LEN && id.chars().all(printable)).then_some(id)
}

fn write_encoded_header<W: Write>(out: &mut W, field: &str, value: &str) -> Result<()> {
    write!(out, "{field}:")?;
    write_encoded_words(out, value)?;
    out.write_all(b"\r\n")?;
    Ok(())
}

/// RFC 2047 encoded words, folded below the 76-character line limit.
fn write_encoded_words<W: Write>(out: &mut W, value: &str) -> Result<()> {
    let mut chunk = String::new();
    let mut first = true;
    for character in value.chars() {
        let character = if character.is_control() {
            ' '
        } else {
            character
        };
        if chunk.len() + character.len_utf8() > ENCODED_WORD_BYTES {
            write_encoded_word(out, &chunk, first)?;
            chunk.clear();
            first = false;
        }
        chunk.push(character);
    }
    if !chunk.is_empty() {
        write_encoded_word(out, &chunk, first)?;
    }
    Ok(())
}

fn write_encoded_word<W: Write>(out: &mut W, chunk: &str, first: bool) -> Result<()> {
    if first {
        out.write_all(b" ")?;
    } else {
        out.write_all(b"\r\n ")?;
    }
    write!(out, "=?UTF-8?B?{}?=", STANDARD.encode(chunk.as_bytes()))?;
    Ok(())
}

fn attachment_content_type(attachment: &Attachment) -> &str {
    attachment
        .mime_type
        .as_deref()
        .filter(|value| {
            value.len() <= MAX_MIME_TYPE_LEN
                && value.split_once('/').is_some_and(|(kind, subtype)| {
                    !subtype.contains('/') && is_mime_token(kind) && is_mime_token(subtype)
                })
        })
        .unwrap_or("application/octet-stream")
}

fn is_mime_token(value: &str) -> bool {
    !value.is_empty()
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || MIME_TOKEN_SYMBOLS.contains(&byte))
}

/// RFC 2231 extended filename parameter, continued on short folded lines.
fn write_filename_parameter<W: Write>(out: &mut W, filename: &str) -> Result<()> {
    let mut chunks = vec![String::new()];
    for byte in filename.bytes() {
        let piece = if byte.is_ascii_alphanumeric() || ATTR_CHAR_SYMBOLS.contains(&byte) {
            (byte as char).to_string()
        } else {
            format!("%{byte:02X}")
        };
        if chunks
            .last()
            .is_some_and(|chunk| chunk.len() + piece.len() > FILENAME_SECTION_BYTES)
        {
            chunks.push(String::new());
        }
        chunks.last_mut().unwrap().push_str(&piece);
    }
    if chunks.len() == 1 {
        write!(out, ";\r\n filename*=UTF-8''{}", chunks[0])?;
    } else {
        for (index, chunk) in chunks.iter().enumerate() {
            let charset = if index == 0 { "UTF-8''" } else { "" };
            write!(out, ";\r\n filename*{index}*={charset}{chunk}")?;
        }
    }
    Ok(())
}

struct Base64Lines<'a, W: Write> {
    out: &'a mut W,
    line: [u8; BASE64_LINE_BYTES],
    len: usize,
}

impl<'a, W: Write> Base64Lines<'a, W> {
    fn new(out: &'a mut W) -> Self {
        Self {
            out,
            line: [0; BASE64_LINE_BYTES],
            len: 0,
        }
    }

    fn write_bytes(&mut self, mut bytes: &[u8]) -> Result<()> {
        while !bytes.is_empty() {
            let count = (BASE64_LINE_BYTES - self.len).min(bytes.len());
            self.line[self.len..self.len + count].copy_from_slice(&bytes[..count]);
            self.len += count;
            bytes = &bytes[count..];
            if self.len == BASE64_LINE_BYTES {
                self.flush_line()?;
            }
        }
        Ok(())
    }

    fn flush_line(&mut self) -> Result<()> {
        // Encoded where it is written, with no string a line.
        let mut encoded = [0; BASE64_LINE_BYTES / 3 * 4 + 2];
        let length = STANDARD
            .encode_slice(&self.line[..self.len], &mut encoded)
            .map_err(|error| Error::Other(format!("base64 line: {error}")))?;
        encoded[length..length + 2].copy_from_slice(b"\r\n");
        self.out.write_all(&encoded[..length + 2])?;
        self.len = 0;
        Ok(())
    }

    fn finish(mut self) -> Result<()> {
        if self.len > 0 {
            self.flush_line()?;
        }
        Ok(())
    }
}

fn write_base64_bytes<W: Write>(out: &mut W, bytes: &[u8]) -> Result<()> {
    let mut encoder = Base64Lines::new(out);
    encoder.write_bytes(bytes)?;
    encoder.finish()
}

/// Writes `text` as base64 lines, its line ends, CR, LF or CRLF, all made
/// CRLF, as MIME text must have them.
fn write_base64_text<W: Write>(out: &mut W, text: &str) -> Result<()> {
    let mut encoder = Base64Lines::new(out);
    let bytes = text.as_bytes();
    let mut start = 0;
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'\r' || bytes[index] == b'\n' {
            encoder.write_bytes(&bytes[start..index])?;
            if bytes[index] == b'\r' && bytes.get(index + 1) == Some(&b'\n') {
                index += 1;
            }
            encoder.write_bytes(b"\r\n")?;
            start = index + 1;
        }
        index += 1;
    }
    encoder.write_bytes(&bytes[start..])?;
    encoder.finish()
}

#[cfg(test)]
mod tests;
