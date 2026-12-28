use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use ruston_core::mail::send::PROTECTION_LOOKUP_LIMIT;
use ruston_core::{MessagePassword, Quote};
use zeroize::Zeroizing;

use crate::mail::{
    BodyFormat, Domains, InternationalDomain, MailAttachment, MailBackend, MailMessage,
    MailboxError, MessageBody, OpenDraft, Outgoing, OutgoingKind, Protection, ProtectionCheck,
    Recipients, SavedFile, SendError, reads_as, recipients,
};

use super::{App, Effects, Message, ReaderState, UiEffect};
use crate::accounts::SignWith;
use crate::settings::ComposePlacement;

pub type ComposeId = u64;

/// One of the fields being typed into.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ComposeField {
    To,
    Cc,
    Bcc,
    Subject,
    Body,
}

/// Why a message cannot leave yet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NotReady {
    /// Nobody to send it to.
    NoRecipients,
    /// Pieces of a recipient field that do not look like an address. Sending
    /// anyway would reach fewer people than the sender believes.
    BadAddresses(Vec<String>),
    /// Addresses refused only for a domain written in another script, which
    /// Settings do not accept.
    InternationalDomains(Vec<String>),
}

impl NotReady {
    pub fn message(&self) -> String {
        match self {
            Self::NoRecipients => "Add someone to send this to.".to_owned(),
            Self::BadAddresses(pieces) => {
                format!("This does not look like an address: {}", pieces.join(", "))
            }
            Self::InternationalDomains(addresses) => format!(
                "Domains in another script are not accepted: {}. Type the domain in its xn-- form, or turn on Accept international domain names in the Advanced section of Settings.",
                addresses.join(", ")
            ),
        }
    }
}

/// What is known about how one recipient's copy will be protected.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Checked {
    /// Asked, no answer yet.
    Checking,
    Known(Protection),
    /// The lookup failed; nothing is claimed either way.
    Unknown,
}

/// What the composer says about protection before a new message is sent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProtectionNotice {
    Checking,
    /// Every recipient has a key the message will be encrypted to.
    Encrypted,
    /// Every recipient has a key, or opens the message with its password:
    /// these do.
    Password(Vec<String>),
    /// Some recipients will not get an end-to-end encrypted copy, or could
    /// not be checked. Both are named, so an unchecked address never reads
    /// as encrypted.
    Warning {
        unencrypted: Vec<String>,
        /// Those without a key who open the message with its password.
        with_password: Vec<String>,
        unknown: Vec<String>,
        /// How many recipients past [`PROTECTION_LOOKUP_LIMIT`] were not
        /// looked up, counted rather than named.
        unchecked: usize,
    },
}

impl ProtectionNotice {
    pub fn is_warning(&self) -> bool {
        matches!(self, Self::Warning { .. })
    }

    pub fn message(&self) -> String {
        match self {
            Self::Checking => "Checking how this message will be protected…".to_owned(),
            Self::Encrypted => {
                "Proton will end-to-end encrypt this message for every recipient.".to_owned()
            }
            Self::Password(with_password) => password_line(with_password),
            Self::Warning {
                unencrypted,
                with_password,
                unknown,
                unchecked,
            } => {
                let mut lines = Vec::new();
                if !with_password.is_empty() {
                    lines.push(password_line(with_password));
                }
                if !unencrypted.is_empty() {
                    lines.push(format!(
                        "Proton will not end-to-end encrypt this message for: {}",
                        unencrypted.join(", ")
                    ));
                }
                if !unknown.is_empty() {
                    lines.push(format!(
                        "Could not check how this message will be protected for: {}",
                        unknown.join(", ")
                    ));
                }
                if *unchecked > 0 {
                    lines.push(unchecked_line(*unchecked));
                }
                lines.join("\n")
            }
        }
    }
}

/// Who opens the message with its password, having no key.
fn password_line(with_password: &[String]) -> String {
    format!(
        "Encrypted for every recipient checked. These open it with the password: {}",
        with_password.join(", ")
    )
}

/// The warning's line for the `count` recipients past
/// [`PROTECTION_LOOKUP_LIMIT`], which were not looked up.
fn unchecked_line(count: usize) -> String {
    let recipients = if count == 1 {
        "recipient"
    } else {
        "recipients"
    };
    format!("Not checked: {count} more {recipients}, past the first {PROTECTION_LOOKUP_LIMIT}.")
}

/// How far along a message is.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum Sending {
    /// Still being written.
    #[default]
    Writing,
    /// Handed over, waiting to hear back.
    InFlight,
    /// The send failed or its outcome could not be confirmed.
    Failed(SendError),
    /// On its way to Drafts, waiting to hear back.
    Saving,
    /// It could not be saved in Drafts, or whether it was is not known.
    SaveFailed(SendError),
}

/// Typed text that is never printed: a message's password.
#[derive(Clone, Default, PartialEq, Eq)]
struct Hidden(Zeroizing<String>);

impl std::fmt::Debug for Hidden {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Hidden(..)")
    }
}

/// How long a message can be set to last once sent, in seconds, with what
/// each choice is called.
pub const EXPIRATIONS: [(i64, &str); 4] = [
    (3_600, "1 hour"),
    (86_400, "1 day"),
    (3 * 86_400, "3 days"),
    (7 * 86_400, "7 days"),
];

/// A draft in Proton that the composer goes on writing.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct SavedDraft {
    /// Proton's ID for it.
    id: String,
    /// The files it carries already, less those to take off it.
    files: Vec<SavedFile>,
    /// The HTML it was written as, when it was: it goes as it is while its
    /// text is not changed.
    html: Option<String>,
    /// Whether that HTML holds formatting its text does not. Kept from when
    /// it opened: finding out reads all of it, and every frame asks.
    formatted: bool,
    /// Whether it was first saved from this composer, rather than opened
    /// from Drafts: discarding the message then deletes it.
    made_here: bool,
    /// Its files to take off it the next time it is written or sent.
    removing: Vec<SavedFile>,
    /// The files added to it in this sitting, by ID: discarding the changes
    /// to a draft opened from Drafts takes them off again.
    added: Vec<String>,
    /// Whether the files Proton holds on it are to be read before anything
    /// else is asked about it: those it copied to a forward first saved from
    /// here, or what a change to them that it did not confirm came to.
    files_unread: bool,
    /// The names of the files whose upload it did not confirm, which may be
    /// on the draft without the composer knowing.
    unconfirmed: Vec<String>,
    /// Whether another address was chosen since it was last written. Files
    /// are encrypted to the one it is written from, so it is written again
    /// before it takes any.
    sender_changed: bool,
}

impl SavedDraft {
    /// Takes `held`, the files Proton holds on the draft now. One to take
    /// off it that is no longer there is done with. The copy an unconfirmed
    /// upload left comes off: the file goes up again if it is still attached.
    fn files_read(&mut self, held: Vec<SavedFile>) {
        let (mut files, mut removing) = (Vec::new(), Vec::new());
        for file in held {
            let among = |known: &[SavedFile]| known.iter().any(|known| known.id == file.id);
            let mut going = among(&self.removing);
            if !going
                && !among(&self.files)
                && let Some(copy) = self.unconfirmed.iter().position(|name| *name == file.name)
            {
                self.unconfirmed.remove(copy);
                self.added.push(file.id.clone());
                going = true;
            }
            if going {
                removing.push(file);
            } else {
                files.push(file);
            }
        }
        self.added
            .retain(|id| files.iter().chain(&removing).any(|file| file.id == *id));
        self.files = files;
        self.removing = removing;
        self.unconfirmed.clear();
        self.files_unread = false;
    }
}

/// The name core uploads an attached file under.
fn uploaded_name(file: &Path) -> String {
    file.file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("attachment")
        .to_owned()
}

/// How a message is answered.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AnswerKind {
    /// A reply to whoever the message asks replies to go to.
    Reply,
    /// A reply that also copies in everyone else the message went to.
    ReplyAll,
    /// The message passed on to recipients the user types.
    Forward,
}

impl AnswerKind {
    /// What core sends to answer the message `message_id` this way.
    fn outgoing(self, message_id: &str) -> OutgoingKind {
        let message_id = message_id.to_owned();
        match self {
            AnswerKind::Reply => OutgoingKind::Reply {
                message_id,
                everyone: false,
                quote: Quote::Original,
            },
            AnswerKind::ReplyAll => OutgoingKind::Reply {
                message_id,
                everyone: true,
                quote: Quote::Original,
            },
            AnswerKind::Forward => OutgoingKind::Forward {
                message_id,
                quote: Quote::Original,
                leave_out: Vec::new(),
            },
        }
    }
}

/// The message being answered. Core writes the subject; a reply's recipient
/// fields open with whom core would answer, and the writer may change them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Answering {
    pub sender: String,
    pub subject: String,
    pub kind: AnswerKind,
    /// Whom a reply opens addressed to; empty for a forward, whose
    /// recipients are typed.
    pub to: Vec<String>,
    /// Whom Reply all opens copying in.
    pub cc: Vec<String>,
    /// The sender's address when the message's Reply-To sends the reply
    /// somewhere else, so the composer can say so.
    pub redirected_from: Option<String>,
    /// Whether core quotes the original under the text, which it does when
    /// the original opens, as it did in the reader.
    pub quotes_original: bool,
    /// The files a forward carries from the original, as the reader lists
    /// them; a reply carries none.
    pub forwarded: Vec<MailAttachment>,
}

/// A message being written.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Compose {
    id: ComposeId,
    kind: OutgoingKind,
    answering: Option<Answering>,
    /// The account's address it goes out from: the one chosen, or for an
    /// answer the one the original reached. `None` leaves it to core, which
    /// sends from the first of `senders`.
    from: Option<String>,
    /// The account's addresses it can go out from, in Proton's order.
    senders: Vec<String>,
    to: String,
    cc: String,
    bcc: String,
    /// What To and Cc opened with: for a reply, whom core would answer.
    /// Leaving them as they were is not writing.
    opened_to: String,
    opened_cc: String,
    subject: String,
    body: String,
    /// What the body opened with: the account's signature below a line to
    /// write on, or nothing. Leaving it as it was, or emptying it, is not
    /// writing.
    opened_body: String,
    attachments: Vec<PathBuf>,
    /// The size of each attached file once read on the blocking pool; `None`
    /// for a file that could not be read.
    sizes: HashMap<PathBuf, Option<u64>>,
    /// The draft in Proton this continues: one opened from Drafts, or the
    /// one this message was saved as.
    draft: Option<SavedDraft>,
    /// How many times it was changed, to tell what Proton holds of it from
    /// what was written since.
    edits: u64,
    /// The count of changes the draft in Proton was last written at.
    saved_edits: Option<u64>,
    /// Whether a request about its draft is waiting for Proton's answer.
    /// One goes at a time, and the next follows from its answer.
    working: bool,
    /// How many seconds the message lasts once sent; `None` keeps it.
    expires_in: Option<i64>,
    /// The password that opens it for recipients without a key; empty for
    /// none.
    password: Hidden,
    /// What helps those recipients recall the password.
    password_hint: String,
    /// Which domains the recipient fields take, from Settings.
    domains: Domains,
    /// The recipient fields as last read under `domains`.
    typed: Typed,
    /// Protection looked up for typed recipients, by address as sent. An
    /// address leaves this map as soon as it leaves every recipient field.
    protection: HashMap<String, Checked>,
    /// Whether the copy fields are on show. They start hidden: most mail goes
    /// to one person.
    copies_shown: bool,
    state: Sending,
    confirming_discard: bool,
    /// Another message was asked for while this one is open, so the
    /// composer says why none opened, until this one is edited.
    asked_again: bool,
    /// Folded into a strip over the reader, which shows the conversation
    /// chosen while writing; only a draft in the reading pane folds.
    folded: bool,
}

/// What the recipient fields came to. They are read again only when a field
/// or the rule for domains changes, so drawing a frame reads and copies
/// nothing. Empty fields read as the default.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct Typed {
    to: Recipients,
    cc: Recipients,
    bcc: Recipients,
    /// Every accepted address once, in field order, as first written.
    addresses: Vec<String>,
    /// Whether every refused piece would be taken if Settings accepted domains
    /// in other scripts, so the refusal can say how to allow them.
    script_only: bool,
}

impl Typed {
    fn read(to: &str, cc: &str, bcc: &str, domains: Domains) -> Self {
        let (to, cc, bcc) = (
            recipients(to, domains),
            recipients(cc, domains),
            recipients(bcc, domains),
        );
        let mut seen = HashSet::new();
        let addresses = [&to, &cc, &bcc]
            .into_iter()
            .flat_map(|field| &field.accepted)
            .filter(|address| seen.insert(address.to_ascii_lowercase()))
            .cloned()
            .collect();
        let mut refused = to
            .rejected
            .iter()
            .chain(&cc.rejected)
            .chain(&bcc.rejected)
            .peekable();
        let script_only = domains == Domains::Ascii
            && refused.peek().is_some()
            && refused.all(|piece| {
                recipients(piece, Domains::International)
                    .rejected
                    .is_empty()
            });
        Self {
            to,
            cc,
            bcc,
            addresses,
            script_only,
        }
    }

    /// The pieces that do not look like an address, To before Cc before Bcc.
    fn rejected(&self) -> Vec<String> {
        self.to
            .rejected
            .iter()
            .chain(&self.cc.rejected)
            .chain(&self.bcc.rejected)
            .cloned()
            .collect()
    }
}

impl Compose {
    /// Which draft this is; the editors keep their memory per draft.
    pub fn id(&self) -> ComposeId {
        self.id
    }

    pub fn field(&self, field: ComposeField) -> &str {
        match field {
            ComposeField::To => &self.to,
            ComposeField::Cc => &self.cc,
            ComposeField::Bcc => &self.bcc,
            ComposeField::Subject => &self.subject,
            ComposeField::Body => &self.body,
        }
    }

    fn set(&mut self, field: ComposeField, value: String) {
        let slot = match field {
            ComposeField::To => &mut self.to,
            ComposeField::Cc => &mut self.cc,
            ComposeField::Bcc => &mut self.bcc,
            ComposeField::Subject => &mut self.subject,
            ComposeField::Body => &mut self.body,
        };
        *slot = value;
        if matches!(
            field,
            ComposeField::To | ComposeField::Cc | ComposeField::Bcc
        ) {
            self.reread_recipients();
        }
        self.edited();
    }

    /// The draft changed: a pending discard question goes, and so does a
    /// failed send, but not a send whose outcome is unconfirmed. That warning
    /// stays until the user knows whether the message went.
    fn edited(&mut self) {
        self.edits += 1;
        self.confirming_discard = false;
        self.asked_again = false;
        if matches!(
            &self.state,
            Sending::Failed(error) | Sending::SaveFailed(error) if *error != SendError::Unconfirmed
        ) {
            self.state = Sending::Writing;
        }
    }

    /// Reads the recipient fields under another rule for domains. An address
    /// that changes form or stops being taken loses what was looked up.
    fn set_domains(&mut self, domains: Domains) {
        self.domains = domains;
        self.reread_recipients();
    }

    /// Reads the recipient fields again, after one of them or the rule for
    /// domains changed. What was looked up for an address that left them goes.
    fn reread_recipients(&mut self) {
        self.typed = Typed::read(&self.to, &self.cc, &self.bcc, self.domains);
        let typed: HashSet<&str> = self.typed.addresses.iter().map(String::as_str).collect();
        self.protection
            .retain(|address, _| typed.contains(address.as_str()));
    }

    pub fn showing_copies(&self) -> bool {
        self.copies_shown
    }

    /// The address the message goes out from, when the account has one.
    pub fn sender(&self) -> Option<&str> {
        self.from
            .as_deref()
            .or(self.senders.first().map(String::as_str))
    }

    /// The addresses the message can go out from, when there is a choice:
    /// with a single address there is nothing to choose.
    pub fn sender_choices(&self) -> &[String] {
        // A draft's files are keyed to the address it was written from, and
        // so are those Proton may have copied to a forward just saved.
        let keyed = self.draft.as_ref().is_some_and(|draft| {
            !draft.files.is_empty()
                || !draft.removing.is_empty()
                || (draft.files_unread && draft.unconfirmed.is_empty())
        });
        if self.senders.len() > 1 && !keyed {
            &self.senders
        } else {
            &[]
        }
    }

    /// Sends the message from `address`, one of the account's; says whether
    /// it is.
    fn choose_sender(&mut self, address: String) -> bool {
        let known = self.senders.contains(&address);
        if known {
            self.from = Some(address);
            if let Some(draft) = self.draft.as_mut() {
                draft.sender_changed = true;
            }
            self.edited();
        }
        known
    }

    /// Ends the body with `signature` in place of `replaced` while the body
    /// still ends with that one; a signature changed by hand stays.
    fn change_signature(&mut self, replaced: &str, signature: &str) {
        if replaced == signature {
            return;
        }
        if let Some(written) = self.body.strip_suffix(replaced) {
            self.body = format!("{written}{signature}");
        }
        if self.opened_body == replaced {
            self.opened_body = signature.to_owned();
        }
    }

    pub fn confirming_discard(&self) -> bool {
        self.confirming_discard
    }

    /// Whether another message was asked for while this one is open.
    pub fn asked_again(&self) -> bool {
        self.asked_again
    }

    /// Whether the draft is folded into a strip over the reader.
    pub fn folded(&self) -> bool {
        self.folded
    }

    /// What to say about protection, once every typed recipient was looked
    /// up. Silent while an address is still unchecked, so a partial answer
    /// never reads as the whole one.
    pub fn protection_notice(&self) -> Option<ProtectionNotice> {
        let typed = &self.typed.addresses;
        let looked_up = typed.len().min(PROTECTION_LOOKUP_LIMIT);
        let mut checked = Vec::with_capacity(looked_up);
        for address in &typed[..looked_up] {
            checked.push((address, *self.protection.get(address)?));
        }
        let unchecked = typed.len() - looked_up;
        let with = |wanted: fn(Checked) -> bool| -> Vec<String> {
            checked
                .iter()
                .filter(|(_, state)| wanted(*state))
                .map(|(address, _)| (*address).clone())
                .collect()
        };
        let keyless = with(|state| state == Checked::Known(Protection::Unencrypted));
        // With a password, those without a key open their copy with it.
        let (unencrypted, with_password) = if self.has_password() {
            (Vec::new(), keyless)
        } else {
            (keyless, Vec::new())
        };
        let unknown = with(|state| state == Checked::Unknown);
        if checked.is_empty() {
            None
        } else if !unencrypted.is_empty() || !unknown.is_empty() || unchecked > 0 {
            Some(ProtectionNotice::Warning {
                unencrypted,
                with_password,
                unknown,
                unchecked,
            })
        } else if checked.iter().any(|(_, state)| *state == Checked::Checking) {
            Some(ProtectionNotice::Checking)
        } else if with_password.is_empty() {
            Some(ProtectionNotice::Encrypted)
        } else {
            Some(ProtectionNotice::Password(with_password))
        }
    }

    /// How many seconds the message lasts once sent, when it is set to go.
    pub fn expires_in(&self) -> Option<i64> {
        self.expires_in
    }

    /// The password that opens the message for recipients without a key;
    /// empty for none.
    pub fn password(&self) -> &str {
        &self.password.0
    }

    pub fn has_password(&self) -> bool {
        !self.password.0.is_empty()
    }

    pub fn password_hint(&self) -> &str {
        &self.password_hint
    }

    /// What a message set to expire must say first: the recipients checked
    /// for whom it will not, since only Proton addresses and copies opened
    /// with the password delete themselves.
    pub fn expiration_notice(&self) -> Option<String> {
        self.expires_in?;
        let lasts_for: Vec<&str> = self
            .typed
            .addresses
            .iter()
            .filter(|address| match self.protection.get(address.as_str()) {
                Some(Checked::Known(Protection::Pgp)) => true,
                Some(Checked::Known(Protection::Unencrypted)) => !self.has_password(),
                _ => false,
            })
            .map(String::as_str)
            .collect();
        (!lasts_for.is_empty()).then(|| {
            format!(
                "It will not delete itself for: {}. Only Proton addresses and copies opened with a password do.",
                lasts_for.join(", ")
            )
        })
    }

    /// Whether this continues a draft opened from Drafts, which stays there
    /// when it is closed.
    pub fn continues_draft(&self) -> bool {
        self.draft.as_ref().is_some_and(|draft| !draft.made_here)
    }

    /// The ID of its draft in Proton, for tests outside this module.
    #[cfg(test)]
    pub(crate) fn draft_id(&self) -> Option<&str> {
        self.draft.as_ref().map(|draft| draft.id.as_str())
    }

    /// Whether Proton holds a draft of this message that was first saved
    /// from here: discarding the message deletes it.
    pub fn has_own_draft(&self) -> bool {
        self.draft.as_ref().is_some_and(|draft| draft.made_here)
    }

    /// The files its draft in Proton carries, less those to take off it.
    pub fn saved_files(&self) -> &[SavedFile] {
        self.draft.as_ref().map_or(&[], |draft| &draft.files)
    }

    /// Whether the draft it continues was written with formatting its text
    /// here does not hold, which changing that text gives up.
    pub fn has_formatting(&self) -> bool {
        self.draft.as_ref().is_some_and(|draft| draft.formatted)
    }

    /// These files joined the draft in Proton, each under the ID Proton
    /// gave it: they are its own from now on, and are not uploaded again.
    fn files_joined(&mut self, joined: Vec<(PathBuf, String)>) {
        let Some(draft) = self.draft.as_mut() else {
            return;
        };
        for (file, id) in joined {
            self.attachments.retain(|attached| *attached != file);
            draft.added.push(id.clone());
            draft.files.push(SavedFile {
                id,
                name: uploaded_name(&file),
                size: self.sizes.remove(&file).flatten().unwrap_or_default(),
            });
        }
    }

    /// Takes one of the draft's files off it the next time it is written
    /// or sent; until then Proton holds the draft with it.
    fn remove_saved_file(&mut self, index: usize) {
        if let Some(draft) = self.draft.as_mut().filter(|d| index < d.files.len()) {
            let file = draft.files.remove(index);
            draft.removing.push(file);
            self.edited();
        }
    }

    /// The files `gone` names are off the draft in Proton.
    fn files_removed(&mut self, gone: &[String]) {
        if let Some(draft) = self.draft.as_mut() {
            draft.removing.retain(|file| !gone.contains(&file.id));
            draft.added.retain(|id| !gone.contains(id));
        }
    }

    /// Proton answered a change to the draft's files: all of it was made
    /// when `result` says so, and otherwise the files not on the draft yet
    /// may be there all the same.
    fn files_confirmed(&mut self, result: &Result<(), SendError>) {
        if let Some(draft) = self.draft.as_mut() {
            draft.files_unread = result.is_err();
            if !draft.unconfirmed.is_empty() {
                draft.unconfirmed = self.attachments.iter().map(|f| uploaded_name(f)).collect();
            }
        }
    }

    /// Each domain typed in another script beside the ASCII form the message
    /// goes to, so a look-alike of a familiar domain shows for what it is.
    pub fn international_notice(&self) -> Option<String> {
        let mut domains: Vec<&InternationalDomain> = Vec::new();
        for field in [&self.typed.to, &self.typed.cc, &self.typed.bcc] {
            for domain in &field.international {
                if !domains.contains(&domain) {
                    domains.push(domain);
                }
            }
        }
        if domains.is_empty() {
            return None;
        }
        let mut lines = vec![
            "Check that each domain is the one you mean: letters from another script can imitate a familiar one."
                .to_owned(),
        ];
        lines.extend(
            domains
                .iter()
                .map(|domain| format!("{} is sent as {}", domain.typed, domain.ascii)),
        );
        Some(lines.join("\n"))
    }

    pub fn attachments(&self) -> &[PathBuf] {
        &self.attachments
    }

    /// The size of an attached file, once it has been read.
    pub fn attachment_size(&self, path: &Path) -> Option<u64> {
        self.sizes.get(path).copied().flatten()
    }

    pub fn add_attachments(&mut self, paths: impl IntoIterator<Item = PathBuf>) {
        for path in paths {
            if !self.attachments.contains(&path) {
                self.attachments.push(path);
            }
        }
        self.edited();
    }

    pub fn remove_attachment(&mut self, index: usize) {
        if index < self.attachments.len() {
            let path = self.attachments.remove(index);
            self.sizes.remove(&path);
            self.edited();
        }
    }

    /// What is being answered, when something is.
    pub fn answering(&self) -> Option<&Answering> {
        self.answering.as_ref()
    }

    /// For an answer, whether the original goes under the text.
    pub fn quote(&self) -> Option<Quote> {
        match &self.kind {
            OutgoingKind::New => None,
            OutgoingKind::Reply { quote, .. } | OutgoingKind::Forward { quote, .. } => Some(*quote),
        }
    }

    /// The files of the original that go with a forward: those the reader
    /// listed, less the ones left out.
    pub fn forwarded(&self) -> impl Iterator<Item = &MailAttachment> {
        let leave_out = self.kind.leave_out();
        self.answering
            .iter()
            // Once it is saved, Proton has copied them to its draft, which
            // lists them among its own files.
            .filter(|_| self.draft.is_none())
            .flat_map(|answering| &answering.forwarded)
            .filter(move |file| !leave_out.contains(&file.id))
    }

    fn leave_out_forwarded(&mut self, id: &str) {
        if self.draft.is_some() {
            return;
        }
        if let OutgoingKind::Forward { leave_out, .. } = &mut self.kind
            && !leave_out.iter().any(|known| known == id)
        {
            leave_out.push(id.to_owned());
        }
    }

    fn toggle_quote(&mut self) {
        if let OutgoingKind::Reply { quote, .. } | OutgoingKind::Forward { quote, .. } =
            &mut self.kind
        {
            *quote = match quote {
                Quote::Original => Quote::Omitted,
                Quote::Omitted => Quote::Original,
            };
            // What its draft says changes with it.
            self.edits += 1;
        }
    }

    /// Whether the window asks for a subject. Core writes one for an answer.
    pub fn asks_for_subject(&self) -> bool {
        matches!(self.kind, OutgoingKind::New)
    }

    pub fn sending(&self) -> Sending {
        self.state.clone()
    }

    /// Whether it is on its way, to its recipients or to Drafts: it is out
    /// of the writer's hands until Proton answers.
    pub fn in_flight(&self) -> bool {
        matches!(self.state, Sending::InFlight | Sending::Saving)
    }

    /// Whether anything has been typed. Closing an untouched message needs no
    /// second thought; closing a written one does. A reply still addressed
    /// as it opened is untouched.
    pub fn is_untouched(&self) -> bool {
        // With a draft in Proton, nothing is lost by closing only while that
        // draft says what the message says and holds the files it lists.
        if let Some(draft) = &self.draft {
            return self.saved_edits == Some(self.edits)
                && self.attachments.is_empty()
                && draft.removing.is_empty()
                && !self.working;
        }
        self.to.trim() == self.opened_to
            && self.cc.trim() == self.opened_cc
            && self.bcc.trim().is_empty()
            && self.subject.trim().is_empty()
            && (self.body.trim().is_empty() || self.body.trim() == self.opened_body.trim())
            && self.attachments.is_empty()
    }

    /// Whether it can be kept in Drafts now: something was written, every
    /// piece of the recipient fields is an address, so none is dropped
    /// unseen, and it is not already on its way. A draft needs no recipient.
    pub fn can_save(&self) -> bool {
        !self.is_untouched() && self.typed.rejected().is_empty() && !self.in_flight()
    }

    /// Whether the body opened with the signature, which writing goes above.
    pub fn opened_signed(&self) -> bool {
        !self.opened_body.is_empty()
    }

    /// Why the message cannot be sent, if it cannot. The window asks on every
    /// frame, so this only looks at the fields as they were last read.
    pub fn not_ready(&self) -> Option<NotReady> {
        self.check().err()
    }

    /// Whether the message can go now: it is ready and not already on its
    /// way.
    pub fn can_send(&self) -> bool {
        self.not_ready().is_none() && !self.in_flight()
    }

    /// Whether the message may leave, without building it: nothing is copied
    /// unless something is wrong. Subjects are optional.
    fn check(&self) -> Result<(), NotReady> {
        let rejected = self.typed.rejected();
        if !rejected.is_empty() {
            // When the only trouble is a domain's script, say how to allow it.
            return Err(if self.typed.script_only {
                NotReady::InternationalDomains(rejected)
            } else {
                NotReady::BadAddresses(rejected)
            });
        }
        if self.typed.addresses.is_empty() {
            return Err(NotReady::NoRecipients);
        }
        Ok(())
    }

    /// The message to send, or why it cannot be sent.
    fn ready(&self, format: BodyFormat) -> Result<Outgoing, NotReady> {
        self.check()?;
        Ok(self.outgoing(format))
    }

    /// The message as it is written now, to send or to keep in Drafts.
    fn outgoing(&self, format: BodyFormat) -> Outgoing {
        let draft = self.draft.as_ref();
        Outgoing {
            kind: self.kind.clone(),
            from: self.from.clone(),
            to: self.typed.to.accepted.clone(),
            cc: self.typed.cc.accepted.clone(),
            bcc: self.typed.bcc.accepted.clone(),
            subject: self.subject.trim().to_owned(),
            body: self.body.clone(),
            format,
            attachments: self.attachments.clone(),
            expires_in: self.expires_in,
            password: self
                .has_password()
                .then(|| MessagePassword::new(self.password(), self.password_hint.trim())),
            draft: draft.map(|draft| draft.id.clone()),
            // Text left as it opened goes as the HTML it was written as.
            saved_html: draft
                .and_then(|draft| draft.html.clone())
                .filter(|_| self.body == self.opened_body),
        }
    }
}

/// What the composer says about the message it answers this way.
fn answering_for(kind: AnswerKind, message: &MailMessage, subject: Option<&str>) -> Answering {
    let (to, cc) = match kind {
        AnswerKind::Reply => (message.reply_to.clone(), Vec::new()),
        AnswerKind::ReplyAll => (message.reply_to.clone(), message.reply_all_cc.clone()),
        AnswerKind::Forward => (Vec::new(), Vec::new()),
    };
    // Core says when Reply-To moved the answer: a reply to mail you sent
    // also goes to someone other than its sender, without any redirect.
    let sender = message.sender.address.trim();
    let redirected_from = (!to.is_empty() && message.reply_redirected && !sender.is_empty())
        .then(|| sender.to_owned());
    let forwarded = match kind {
        AnswerKind::Forward => message.attachments.clone(),
        AnswerKind::Reply | AnswerKind::ReplyAll => Vec::new(),
    };
    Answering {
        sender: message
            .sender
            .display_name()
            .unwrap_or("(unknown sender)")
            .to_owned(),
        subject: subject.unwrap_or("(No subject)").to_owned(),
        kind,
        to,
        cc,
        redirected_from,
        quotes_original: message.body != MessageBody::Unreadable,
        forwarded,
    }
}

/// A message being written when Proton ended the session. It stays in memory,
/// never on disk, for its own account to pick up by signing in again.
pub(super) struct ParkedDraft {
    /// The Proton account it was written in.
    account: String,
    /// That account's address, to say who to sign in as.
    address: Option<String>,
    compose: Compose,
}

impl App {
    pub fn compose(&self) -> Option<&Compose> {
        self.compose.as_ref()
    }

    /// Whether a draft fills the reading pane; a folded one leaves the reader
    /// in view.
    pub(super) fn draft_covers_reader(&self) -> bool {
        self.compose
            .as_ref()
            .is_some_and(|compose| !compose.folded())
            && self.settings.compose_placement == ComposePlacement::ReadingPane
    }

    /// A draft in its own window takes that window's Escape and Send keys;
    /// the keys `handle_key` takes come from the mailbox window.
    pub(super) fn draft_in_window(&self) -> bool {
        self.compose.is_some() && self.settings.compose_placement == ComposePlacement::Window
    }

    /// Whether a message waits for its account to sign in again.
    pub fn has_parked_draft(&self) -> bool {
        self.parked_draft.is_some()
    }

    /// The address of the account a waiting message belongs to, when known.
    pub fn parked_draft_address(&self) -> Option<&str> {
        self.parked_draft.as_ref()?.address.as_deref()
    }

    /// Takes the draft out of a session that is closing. Given the `account`
    /// whose session Proton ended, a written or sending draft waits in memory
    /// for it; otherwise it goes, so it never reaches another account. A send
    /// on its way may or may not have gone, so it comes back asking to check
    /// Sent; any other failure was the old session's.
    pub(super) fn park_draft(&mut self, ended: Option<String>) {
        let address = match &self.auth_state {
            super::AuthState::Authenticated { email } => email.clone(),
            _ => None,
        };
        let (Some(mut compose), Some(account)) = (self.compose.take(), ended) else {
            return;
        };
        if compose.is_untouched() && !compose.in_flight() {
            return;
        }
        compose.state = match std::mem::take(&mut compose.state) {
            Sending::InFlight | Sending::Failed(SendError::Unconfirmed) => {
                Sending::Failed(SendError::Unconfirmed)
            }
            Sending::Saving | Sending::SaveFailed(SendError::Unconfirmed) => {
                Sending::SaveFailed(SendError::Unconfirmed)
            }
            Sending::Writing | Sending::Failed(_) | Sending::SaveFailed(_) => Sending::Writing,
        };
        compose.confirming_discard = false;
        // What the ended session was asked never answers here.
        compose.working = false;
        self.parked_draft = Some(ParkedDraft {
            account,
            address,
            compose,
        });
    }

    /// Gives a waiting draft back when its own account has just signed in,
    /// under a new ID so nothing from the ended session reaches it, and asks
    /// again about recipients whose lookup that session left unanswered. Any
    /// other account, or the demo, drops it.
    pub(super) fn restore_parked_draft(&mut self) -> Effects {
        let Some(parked) = self.parked_draft.take() else {
            return Effects::none();
        };
        if self.account.as_deref() != Some(parked.account.as_str()) {
            return Effects::none();
        }
        let mut compose = parked.compose;
        compose.id = self.next_compose_id();
        compose.folded = false;
        compose
            .protection
            .retain(|_, checked| *checked != Checked::Checking);
        self.compose = Some(compose);
        self.check_compose_protection()
    }

    /// Folds a draft that covers the reader, so a conversation chosen while
    /// writing shows; the draft waits in a strip above it.
    pub(super) fn fold_compose(&mut self) {
        if self.draft_covers_reader()
            && let Some(compose) = self.compose.as_mut()
        {
            compose.folded = true;
        }
    }

    /// Brings a folded draft back over the reader.
    pub(super) fn continue_writing(&mut self) {
        if let Some(compose) = self.compose.as_mut() {
            compose.folded = false;
        }
    }

    pub(super) fn open_compose(&mut self) -> Effects {
        if self.compose.is_some() {
            return self.ask_for_another_message();
        }
        let id = self.next_compose_id();
        let body = self.signed_body(None);
        self.compose = Some(Compose {
            id,
            senders: self.sender_addresses(),
            domains: self.settings.recipient_domains(),
            body: body.clone(),
            opened_body: body,
            ..Compose::default()
        });
        Effects::none()
    }

    /// What a draft's body opens with: the signature the open account
    /// chose, for the address it goes out `from`, below an empty line to
    /// write on; nothing when it chose none, or that one is empty.
    pub(super) fn signed_body(&self, from: Option<&str>) -> String {
        let signature = match self.settings.accounts.sign_with() {
            None => return String::new(),
            Some(SignWith::Own) => self.settings.accounts.signature().to_owned(),
            Some(SignWith::Proton) => self
                .backend
                .as_ref()
                .map(|backend| backend.signature(from))
                .unwrap_or_default(),
        };
        let signature = signature.trim_end();
        if signature.trim().is_empty() {
            String::new()
        } else {
            format!("\n\n{signature}")
        }
    }

    /// The signature Proton keeps for each address mail can go out from, as
    /// plain text, for Settings to show.
    pub fn proton_signatures(&self) -> Vec<(String, String)> {
        let Some(backend) = &self.backend else {
            return Vec::new();
        };
        backend
            .addresses()
            .into_iter()
            .map(|address| {
                let signature = backend.signature(Some(&address.email));
                (address.email, signature)
            })
            .collect()
    }

    /// The account's addresses a draft can go out from, in Proton's order.
    fn sender_addresses(&self) -> Vec<String> {
        self.backend
            .as_ref()
            .map(MailBackend::addresses)
            .unwrap_or_default()
            .into_iter()
            .map(|address| address.email)
            .collect()
    }

    /// The account's address an answer to `message` goes out from unless
    /// another is chosen, as core picks it: the one the message reached, or
    /// went out from. `None` when mail cannot go out from that address, and
    /// core sends from the first.
    pub(super) fn answer_sender(&self, message: &MailMessage) -> Option<String> {
        self.backend
            .as_ref()?
            .addresses()
            .into_iter()
            .find(|address| address.id == message.address_id)
            .map(|address| address.email)
    }

    /// One message is written at a time: asking for another leaves the open
    /// one as it is, says why, and brings it back into view, unfolded or with
    /// its window forward.
    fn ask_for_another_message(&mut self) -> Effects {
        let in_window = self.draft_in_window();
        let Some(compose) = self.compose.as_mut() else {
            return Effects::none();
        };
        compose.asked_again = true;
        compose.folded = false;
        if in_window {
            Effects::ui(UiEffect::RaiseComposer)
        } else {
            Effects::none()
        }
    }

    /// Answers the message with the given id in the open conversation.
    pub(super) fn answer(&mut self, message_id: &str, kind: AnswerKind) -> Effects {
        let Some(ReaderState::Loaded(reader)) = self.mailbox().map(super::Mailbox::reader_state)
        else {
            return Effects::none();
        };
        let Some(message) = reader
            .detail()
            .messages
            .iter()
            .find(|message| message.id == message_id)
        else {
            return Effects::none();
        };
        // Read what the composer shows while the reader still holds the
        // message, rather than copying its decrypted body and attachments.
        let answering = answering_for(kind, message, reader.detail().subject.as_deref());
        let from = self.answer_sender(message);
        self.open_answer(kind.outgoing(message_id), answering, from)
    }

    /// Answers or forwards a message. A reply opens addressed to whom core
    /// would answer, in fields the writer may change, Cc on show when Reply
    /// all copies anyone in.
    fn open_answer(
        &mut self,
        kind: OutgoingKind,
        answering: Answering,
        from: Option<String>,
    ) -> Effects {
        if self.compose.is_some() {
            return self.ask_for_another_message();
        }
        let id = self.next_compose_id();
        let (to, cc) = (answering.to.join(", "), answering.cc.join(", "));
        let body = self.signed_body(from.as_deref());
        let mut compose = Compose {
            id,
            kind,
            answering: Some(answering),
            from,
            senders: self.sender_addresses(),
            copies_shown: !cc.is_empty(),
            opened_to: to.clone(),
            opened_cc: cc.clone(),
            to,
            cc,
            body: body.clone(),
            opened_body: body,
            domains: self.settings.recipient_domains(),
            ..Compose::default()
        };
        compose.reread_recipients();
        self.compose = Some(compose);
        // Its recipients come from a conversation Proton already holds, so
        // they are looked up at once, unlike a mailto: link's.
        self.check_compose_protection()
    }

    /// Puts an unsent message away. Untouched messages close at once;
    /// written ones are saved in Drafts first when Settings ask for that,
    /// and otherwise ask what becomes of them.
    pub(super) fn close_compose(&mut self) -> Effects {
        let saves = self.saves_on_close();
        let Some(compose) = self.compose.as_mut() else {
            return Effects::none();
        };
        if compose.in_flight() {
            return Effects::none();
        }
        if compose.is_untouched() {
            // The draft it was saved as from here stays in Drafts.
            let kept = compose.has_own_draft();
            let send_options_dropped = compose.expires_in.is_some() || compose.has_password();
            self.compose = None;
            if kept {
                self.session.notice = Some(super::Notice::DraftSaved {
                    send_options_dropped,
                });
                return self.mail_changed(false);
            }
            return Effects::none();
        }
        // A piece of an address that saving would drop is asked about.
        if saves && compose.can_save() {
            return self.save_compose();
        }
        compose.confirming_discard = true;
        Effects::none()
    }

    /// Asks whether to discard the message, which an untouched one with no
    /// draft of its own needs no question for.
    pub(super) fn ask_to_discard(&mut self) {
        let Some(compose) = self.compose.as_mut().filter(|c| !c.in_flight()) else {
            return;
        };
        if compose.is_untouched() && !compose.has_own_draft() {
            self.compose = None;
        } else {
            compose.confirming_discard = true;
        }
    }

    /// Discards an unsent message even if it carries text, and one waiting
    /// for its account to sign in again. The draft it was saved as from
    /// here goes with it; a draft opened from Drafts stays as it was, less
    /// the files added to it since.
    pub(super) fn discard_compose(&mut self) -> Effects {
        self.parked_draft = None;
        if self.compose.as_ref().is_some_and(Compose::in_flight) {
            return Effects::none();
        }
        let draft = self.compose.take().and_then(|compose| compose.draft);
        let (Some(mut draft), Some(backend)) = (draft, self.backend.clone()) else {
            return Effects::none();
        };
        let epoch = self.session_epoch;
        let whole = draft.made_here;
        if !whole && draft.added.is_empty() && draft.unconfirmed.is_empty() {
            return Effects::none();
        }
        self.draft_discards += 1;
        Effects::perform(
            async move {
                if whole {
                    return backend.delete_draft(&draft.id).await.is_ok();
                }
                if draft.files_unread {
                    let Ok(held) = backend.open_draft(&draft.id).await else {
                        return false;
                    };
                    draft.files_read(held.files);
                }
                backend
                    .remove_from_draft(&draft.id, &draft.added)
                    .await
                    .1
                    .is_ok()
            },
            move |done| Message::DraftDiscarded(epoch, whole, done),
        )
    }

    /// Whether Proton let go of what a discarded message left in Drafts:
    /// its own draft `whole`, or the files added to a draft from there.
    pub(super) fn finish_discard(
        &mut self,
        epoch: super::SessionEpoch,
        whole: bool,
        done: bool,
    ) -> Effects {
        if !self.is_current_session(epoch) {
            return Effects::none();
        }
        self.draft_discards = self.draft_discards.saturating_sub(1);
        if !done {
            self.session.notice = Some(super::Notice::DraftLeftBehind { whole });
        }
        self.mail_changed(false)
    }

    /// Cancels discard confirmation and keeps the message.
    pub(super) fn cancel_discard(&mut self) {
        if let Some(compose) = self.compose.as_mut() {
            compose.confirming_discard = false;
        }
    }

    /// Takes one of the files its draft carries off the message.
    pub(super) fn remove_saved_file(&mut self, index: usize) {
        if let Some(compose) = self.compose.as_mut().filter(|c| !c.in_flight()) {
            compose.remove_saved_file(index);
        }
    }

    pub(super) fn change_compose(&mut self, field: ComposeField, value: String) {
        if let Some(compose) = self.compose.as_mut().filter(|c| !c.in_flight()) {
            compose.set(field, value);
        }
    }

    /// Sends the draft from another of the account's addresses.
    pub(super) fn choose_compose_sender(&mut self, address: String) {
        let Some(compose) = self.compose.as_ref().filter(|c| !c.in_flight()) else {
            return;
        };
        // The signature follows the address while the body still ends with it.
        let replaced = self.signed_body(compose.from.as_deref());
        let signature = self.signed_body(Some(&address));
        if let Some(compose) = self.compose.as_mut()
            && compose.choose_sender(address)
        {
            compose.change_signature(&replaced, &signature);
        }
    }

    /// Leaves one of the original's files out of the forward being written.
    pub(super) fn leave_out_forwarded(&mut self, id: &str) {
        if let Some(compose) = self.compose.as_mut().filter(|c| !c.in_flight()) {
            compose.leave_out_forwarded(id);
        }
    }

    /// Puts the original under the text of the answer being written, or
    /// takes it away.
    pub(super) fn toggle_compose_quote(&mut self) {
        if let Some(compose) = self.compose.as_mut().filter(|c| !c.in_flight()) {
            compose.toggle_quote();
        }
    }

    pub(super) fn toggle_compose_copies(&mut self) {
        if let Some(compose) = self.compose.as_mut() {
            compose.copies_shown = !compose.copies_shown;
        }
    }

    pub(super) fn pick_compose_attachments(&self) -> Effects {
        if let Some(compose) = self.compose.as_ref().filter(|c| !c.in_flight()) {
            Effects::ui(UiEffect::PickComposeAttachments(compose.id))
        } else {
            Effects::none()
        }
    }

    /// Attaches files to the draft `id`, and reads their sizes on the blocking
    /// pool: asking the file system can hang on a share that went away.
    pub(super) fn add_compose_attachments(
        &mut self,
        id: ComposeId,
        paths: Vec<PathBuf>,
    ) -> Effects {
        let Some(compose) = self
            .compose
            .as_mut()
            .filter(|c| c.id == id && !c.in_flight())
        else {
            return Effects::none();
        };
        compose.add_attachments(paths.iter().cloned());
        if paths.is_empty() {
            return Effects::none();
        }
        Effects::perform(
            async move {
                tokio::task::spawn_blocking(move || file_sizes(paths))
                    .await
                    .unwrap_or_default()
            },
            move |sizes| Message::AttachmentSizesRead(id, sizes),
        )
    }

    /// Records sizes read for the draft `id`, if it is still the one open.
    pub(super) fn finish_attachment_sizes(
        &mut self,
        id: ComposeId,
        sizes: HashMap<PathBuf, Option<u64>>,
    ) {
        if let Some(compose) = self.compose.as_mut().filter(|c| c.id == id) {
            compose.sizes.extend(sizes);
        }
    }

    pub(super) fn remove_compose_attachment(&mut self, index: usize) {
        if let Some(compose) = self.compose.as_mut().filter(|c| !c.in_flight()) {
            compose.remove_attachment(index);
        }
    }

    /// Turns lookups while writing on or off. Turning them off also forgets
    /// what the open draft looked up, so its notice goes with them and a
    /// late answer finds nothing waiting for it.
    pub(super) fn set_check_recipient_protection(&mut self, on: bool) {
        self.remember(|settings| settings.check_recipient_protection = on);
        if !on && let Some(compose) = self.compose.as_mut() {
            compose.protection.clear();
        }
    }

    /// Takes domains in other scripts, or stops taking them. The open draft
    /// follows at once, so what Send would do matches what Settings say.
    pub(super) fn set_accept_international_domains(&mut self, on: bool) {
        self.remember(|settings| settings.accept_international_domains = on);
        let domains = self.settings.recipient_domains();
        if let Some(compose) = self.compose.as_mut() {
            compose.set_domains(domains);
        }
    }

    /// Looks up protection for typed recipients that were not looked up yet.
    /// Runs when a recipient field loses focus, not on every keystroke, so a
    /// half-typed address is never sent to Proton. Settings can turn it off.
    pub(super) fn check_compose_protection(&mut self) -> Effects {
        if !self.settings.check_recipient_protection {
            return Effects::none();
        }
        let epoch = self.session_epoch;
        let Some(compose) = self.compose.as_mut().filter(|c| !c.in_flight()) else {
            return Effects::none();
        };
        let unchecked: Vec<String> = compose
            .typed
            .addresses
            .iter()
            // One request each; the warning counts the rest.
            .take(PROTECTION_LOOKUP_LIMIT)
            .filter(|address| !compose.protection.contains_key(address.as_str()))
            .cloned()
            .collect();
        if unchecked.is_empty() {
            return Effects::none();
        }
        let Some(backend) = self.backend.clone() else {
            return Effects::none();
        };
        for address in &unchecked {
            compose
                .protection
                .insert(address.clone(), Checked::Checking);
        }
        let id = compose.id;
        Effects::perform(
            async move { backend.protection(&unchecked).await },
            move |checks| Message::ComposeProtectionChecked(epoch, id, checks),
        )
    }

    /// Records answers for addresses that are still typed and still waiting.
    pub(super) fn finish_protection_check(
        &mut self,
        epoch: super::SessionEpoch,
        id: ComposeId,
        checks: Vec<ProtectionCheck>,
    ) {
        if !self.is_current_session(epoch) {
            return;
        }
        let Some(compose) = self.compose.as_mut().filter(|c| c.id == id) else {
            return;
        };
        for (address, result) in checks {
            if let Some(state) = compose.protection.get_mut(&address)
                && *state == Checked::Checking
            {
                *state = result.map_or(Checked::Unknown, Checked::Known);
            }
        }
    }

    /// Hands the message over, if it is ready and no other is already gone.
    pub(super) fn send_compose(&mut self) -> Effects {
        let format = self.settings.compose_format;
        // Without a mailbox to send through, the message stays as written: on
        // its way, it could no longer be edited, sent again or closed.
        if self.backend.is_none() {
            return Effects::none();
        }
        let Some(compose) = self.compose.as_mut().filter(|c| !c.in_flight()) else {
            return Effects::none();
        };
        if compose.ready(format).is_err() {
            // Keep the existing validation error visible.
            return Effects::none();
        }
        compose.state = Sending::InFlight;
        self.advance()
    }

    /// Keeps the message in Drafts, or writes the draft it continues, and
    /// closes it once Proton has it.
    pub(super) fn save_compose(&mut self) -> Effects {
        if self.backend.is_none() {
            return Effects::none();
        }
        let Some(compose) = self.compose.as_mut().filter(|c| c.can_save()) else {
            return Effects::none();
        };
        compose.confirming_discard = false;
        compose.state = Sending::Saving;
        self.advance()
    }

    /// Asks Proton for the next thing the open message waits for, one
    /// request at a time: it is being sent, or saved to be closed. A message
    /// Proton holds no draft of is sent whole, or saved as a draft; a draft
    /// first gives up the files taken off it and takes its new ones, one at a
    /// time, so that a failure leaves it known which it has, and is then sent
    /// or written again. One whose sender changed is also written before it
    /// takes files, which are encrypted to that address. A change to its
    /// files that Proton does not confirm, whether it fails or the session
    /// ends first, has them read again before anything else.
    fn advance(&mut self) -> Effects {
        let epoch = self.session_epoch;
        let format = self.settings.compose_format;
        let Some(backend) = self.backend.clone() else {
            return Effects::none();
        };
        let Some(compose) = self.compose.as_mut().filter(|c| !c.working) else {
            return Effects::none();
        };
        let sending = match compose.state {
            Sending::InFlight => true,
            Sending::Saving => false,
            _ => return Effects::none(),
        };
        let id = compose.id;
        let outgoing = compose.outgoing(format);
        let sent = move |result| Message::Sent(epoch, result);
        compose.working = true;
        let Some(draft) = &mut compose.draft else {
            if sending {
                return Effects::perform(async move { backend.send(&outgoing).await }, sent);
            }
            return Effects::perform(
                async move { backend.save_draft(&outgoing).await },
                move |result| Message::DraftWritten(epoch, id, true, result),
            );
        };
        let draft_id = draft.id.clone();
        if draft.files_unread {
            return Effects::perform(
                async move { backend.open_draft(&draft_id).await.map(|draft| draft.files) },
                move |result| Message::DraftFilesRead(epoch, id, result),
            );
        }
        if !draft.removing.is_empty() {
            draft.files_unread = true;
            let mut going: Vec<String> = draft.removing.iter().map(|f| f.id.clone()).collect();
            return Effects::perform(
                async move {
                    let (gone, result) = backend.remove_from_draft(&draft_id, &going).await;
                    going.truncate(gone);
                    (going, result)
                },
                move |(gone, result)| Message::DraftFilesRemoved(epoch, id, gone, result),
            );
        }
        if !outgoing.attachments.is_empty() && !draft.sender_changed {
            let files = outgoing.attachments;
            draft.files_unread = true;
            draft.unconfirmed = files.iter().map(|file| uploaded_name(file)).collect();
            return Effects::perform(
                async move {
                    let (ids, result) = backend.attach_to_draft(&draft_id, &files).await;
                    (files.into_iter().zip(ids).collect(), result)
                },
                move |(joined, result)| Message::DraftFilesAttached(epoch, id, joined, result),
            );
        }
        // With files still to take, it is written for its new sender first.
        let before_files = !outgoing.attachments.is_empty();
        if sending && !before_files {
            return Effects::perform(async move { backend.send(&outgoing).await }, sent);
        }
        if !before_files && compose.saved_edits == Some(compose.edits) {
            compose.working = false;
            return self.saved_as_written();
        }
        Effects::perform(
            async move { backend.save_draft(&outgoing).await },
            move |result| Message::DraftWritten(epoch, id, false, result),
        )
    }

    /// The draft in Proton says what the message says, and holds its files:
    /// the message, saved to be closed, closes.
    fn saved_as_written(&mut self) -> Effects {
        let Some(compose) = self.compose.as_mut() else {
            return Effects::none();
        };
        // A draft keeps neither: they are set when it is sent.
        let send_options_dropped = compose.expires_in.is_some() || compose.has_password();
        let from_drafts = compose.continues_draft();
        self.compose = None;
        self.session.notice = Some(super::Notice::DraftSaved {
            send_options_dropped,
        });
        self.mail_changed(from_drafts)
    }

    /// The message `id`, when it is still the open one and this session's,
    /// now that Proton answered what `advance` asked for it.
    fn answered(&mut self, epoch: super::SessionEpoch, id: ComposeId) -> Option<&mut Compose> {
        if !self.is_current_session(epoch) {
            return None;
        }
        let compose = self.compose.as_mut().filter(|c| c.id == id)?;
        compose.working = false;
        Some(compose)
    }

    /// What the message says is in the draft Proton answers with, which it
    /// made if `created`, or could not be written there.
    pub(super) fn finish_draft_write(
        &mut self,
        epoch: super::SessionEpoch,
        id: ComposeId,
        created: bool,
        result: Result<String, SendError>,
    ) -> Effects {
        let Some(compose) = self.answered(epoch, id) else {
            return Effects::none();
        };
        let draft = match result {
            Ok(draft) => draft,
            // Written on the way to being sent, the message has not gone.
            Err(SendError::Unconfirmed) if compose.state == Sending::InFlight => {
                return self.fail_compose(SendError::Mailbox(MailboxError::Connection));
            }
            Err(error) => return self.fail_compose(error),
        };
        if compose.draft.is_none() {
            compose.draft = Some(SavedDraft {
                id: draft,
                made_here: true,
                files_unread: matches!(compose.kind, OutgoingKind::Forward { .. }),
                ..SavedDraft::default()
            });
        }
        // On its way to Drafts it could not be changed.
        compose.saved_edits = Some(compose.edits);
        // Proton holds it whole: closing without saving leaves it so.
        if let Some(draft) = compose.draft.as_mut() {
            draft.added.clear();
            draft.sender_changed = false;
        }
        let listed = if created {
            self.mail_changed(false)
        } else {
            Effects::none()
        };
        Effects::batch([listed, self.advance()])
    }

    /// The files Proton holds on the draft of the message `id`: the rest of
    /// what it waits for follows.
    pub(super) fn finish_draft_files_read(
        &mut self,
        epoch: super::SessionEpoch,
        id: ComposeId,
        result: Result<Vec<SavedFile>, MailboxError>,
    ) -> Effects {
        let Some(compose) = self.answered(epoch, id) else {
            return Effects::none();
        };
        match (result, compose.draft.as_mut()) {
            (Ok(files), Some(draft)) => {
                draft.files_read(files);
                self.advance()
            }
            (Ok(_), None) => Effects::none(),
            (Err(error), _) => self.fail_compose(SendError::Mailbox(error)),
        }
    }

    /// These files left the draft of the message `id` in Proton: the rest
    /// of what it waits for follows, unless something stopped the others.
    pub(super) fn finish_draft_files_removed(
        &mut self,
        epoch: super::SessionEpoch,
        id: ComposeId,
        gone: Vec<String>,
        result: Result<(), SendError>,
    ) -> Effects {
        let Some(compose) = self.answered(epoch, id) else {
            return Effects::none();
        };
        compose.files_removed(&gone);
        compose.files_confirmed(&result);
        match result {
            Ok(()) => self.advance(),
            Err(error) => self.fail_compose(error),
        }
    }

    /// These files joined the draft of the message `id` in Proton: the
    /// rest of what it waits for follows, unless something stopped the
    /// others.
    pub(super) fn finish_draft_files(
        &mut self,
        epoch: super::SessionEpoch,
        id: ComposeId,
        joined: Vec<(PathBuf, String)>,
        result: Result<(), SendError>,
    ) -> Effects {
        let Some(compose) = self.answered(epoch, id) else {
            return Effects::none();
        };
        compose.files_joined(joined);
        compose.files_confirmed(&result);
        match result {
            Ok(()) => self.advance(),
            Err(error) => self.fail_compose(error),
        }
    }

    /// The message stays open, saying why it did not go or was not saved.
    fn fail_compose(&mut self, error: SendError) -> Effects {
        let expired = error == SendError::Mailbox(MailboxError::SessionExpired);
        if let Some(compose) = self.compose.as_mut() {
            compose.state = if compose.state == Sending::Saving {
                Sending::SaveFailed(error)
            } else {
                Sending::Failed(error)
            };
        }
        // Signing in again is the way on, and the draft waits for it.
        self.end_session_if_expired(expired.then_some(MailboxError::SessionExpired));
        Effects::none()
    }

    /// Opens the draft `message_id` names in the composer, once Proton
    /// hands it over.
    pub(super) fn edit_draft(&mut self, message_id: String) -> Effects {
        if let Some(compose) = &self.compose {
            // Asked twice for the draft already open: it comes back in view.
            let same = compose
                .draft
                .as_ref()
                .is_some_and(|draft| draft.id == message_id);
            if same {
                self.continue_writing();
                return Effects::none();
            }
            return self.ask_for_another_message();
        }
        let Some(backend) = self.backend.clone() else {
            return Effects::none();
        };
        let epoch = self.session_epoch;
        Effects::perform(
            async move { backend.open_draft(&message_id).await },
            move |result| Message::DraftOpened(epoch, result),
        )
    }

    /// Shows a draft Proton handed over, to go on writing it.
    pub(super) fn finish_open_draft(
        &mut self,
        epoch: super::SessionEpoch,
        result: Result<OpenDraft, MailboxError>,
    ) -> Effects {
        if !self.is_current_session(epoch) {
            return Effects::none();
        }
        let draft = match result {
            Ok(draft) => draft,
            Err(error) => {
                self.session.notice = Some(super::Notice::DraftNotOpened);
                self.end_session_if_expired(Some(error));
                return Effects::none();
            }
        };
        if self.compose.is_some() {
            return self.ask_for_another_message();
        }
        let (to, cc, bcc) = (
            draft.to.join(", "),
            draft.cc.join(", "),
            draft.bcc.join(", "),
        );
        let formatted = draft
            .html
            .as_deref()
            .is_some_and(|html| !reads_as(html, &draft.text));
        let senders = self.sender_addresses();
        // An address the account no longer has leaves the choice to core.
        let from = draft.from.filter(|address| senders.contains(address));
        let mut compose = Compose {
            id: self.next_compose_id(),
            from,
            senders,
            copies_shown: !cc.is_empty() || !bcc.is_empty(),
            opened_to: to.clone(),
            opened_cc: cc.clone(),
            to,
            cc,
            bcc,
            subject: draft.subject,
            body: draft.text.clone(),
            opened_body: draft.text,
            draft: Some(SavedDraft {
                id: draft.id,
                files: draft.files,
                html: draft.html,
                formatted,
                ..SavedDraft::default()
            }),
            // Proton holds it as it opens.
            saved_edits: Some(0),
            domains: self.settings.recipient_domains(),
            ..Compose::default()
        };
        compose.reread_recipients();
        self.compose = Some(compose);
        self.check_compose_protection()
    }

    /// Opens `draft` in the composer as Proton handing it over does, for
    /// tests outside this module.
    #[cfg(test)]
    pub(crate) fn open_draft(&mut self, draft: OpenDraft) {
        let _ = self.finish_open_draft(self.session_epoch, Ok(draft));
    }

    /// The mailbox no longer shows what Proton holds: a message went, or a
    /// draft was saved. The lists and the reader ask again, and the counts.
    /// A draft opened `from_drafts` is no longer what the reader shows of
    /// it, so the reader closes rather than offer to edit what is gone.
    fn mail_changed(&mut self, from_drafts: bool) -> Effects {
        if let Some(mailbox) = &mut self.mailbox {
            mailbox.invalidate_listings();
            mailbox.invalidate_reader_cache();
            if from_drafts {
                mailbox.close_reader();
            }
        }
        self.reload_counts()
    }

    pub(super) fn finish_send(
        &mut self,
        epoch: super::SessionEpoch,
        result: Result<(), SendError>,
    ) -> Effects {
        if !self.is_current_session(epoch) {
            return Effects::none();
        }
        let Some(compose) = self.compose.as_mut() else {
            return Effects::none();
        };
        compose.working = false;
        match result {
            // Gone. The window closes, the mailbox says so, and the folder it
            // landed in catches up.
            Ok(()) => {
                let from_drafts = compose.continues_draft();
                self.compose = None;
                self.session.notice = Some(super::Notice::Sent);
                self.mail_changed(from_drafts)
            }
            Err(error) => self.fail_compose(error),
        }
    }

    /// Sets how long the message lasts once sent, or lets it stay.
    pub(super) fn set_compose_expiration(&mut self, seconds: Option<i64>) {
        if let Some(compose) = self.compose.as_mut().filter(|c| !c.in_flight()) {
            compose.expires_in = seconds;
            compose.edited();
        }
    }

    /// Sets the password that opens the message for recipients without a
    /// key; an empty one takes it away.
    pub(super) fn set_compose_password(&mut self, password: Zeroizing<String>) {
        if let Some(compose) = self.compose.as_mut().filter(|c| !c.in_flight()) {
            compose.password = Hidden(password);
            compose.edited();
        }
    }

    pub(super) fn set_compose_password_hint(&mut self, hint: String) {
        if let Some(compose) = self.compose.as_mut().filter(|c| !c.in_flight()) {
            compose.password_hint = hint;
            compose.edited();
        }
    }
}

/// The size of each file, or `None` for one that cannot be read.
fn file_sizes(paths: Vec<PathBuf>) -> HashMap<PathBuf, Option<u64>> {
    paths
        .into_iter()
        .map(|path| {
            let size = std::fs::metadata(&path).ok().map(|metadata| metadata.len());
            (path, size)
        })
        .collect()
}

#[cfg(test)]
mod tests;
