//! Sending mail. A new message, a reply or a forward has its recipients'
//! keys looked up, is saved as a draft with its files, and then goes out in
//! packages, one for each way its copies are protected.

mod attachments;
mod packages;
mod recipients;
mod reply;

pub(super) use attachments::{HeldFile, upload_attachments, upload_held_and_attachments};
pub use attachments::{
    MAX_OUTGOING_ATTACHMENT_BYTES, MAX_OUTGOING_ATTACHMENT_TOTAL_BYTES, validate_attachments,
};
pub(crate) use recipients::recipient_list;
pub use recipients::{PROTECTION_LOOKUP_LIMIT, RecipientProtection};
pub use reply::{
    ReplyRecipients, forward_subject, reply_recipients, reply_redirected, reply_subject,
};

use super::Client;
use super::drafts::draft_message_json;
use crate::api;
use crate::crypto::keys::AddressKeys;
use crate::crypto::{self, SessionKeyMaterial};
use crate::error::{Error, Result};
use crate::model::MimeType;
use crate::model::enums::message_action;
use crate::model::message::Message;
use packages::{
    AttachmentKey, Delivery, EncryptedBody, SAVE_RECIPIENTS_AS_CONTACTS, build_packages,
    cleanup_failed_draft, password_entry, submit_send,
};
use recipients::{RecipientKey, dedupe, look_up_recipients};
pub(super) use reply::Answering;
use reply::{Carried, quote_block};
use serde_json::{Value, json};
use std::path::PathBuf;
use zeroize::Zeroizing;

/// Whether an answer carries the message it answers under its own text.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum Quote {
    /// The original goes under the text, when it can be opened.
    #[default]
    Original,
    /// The answer goes without the original.
    Omitted,
}

/// What opens a message's copies for recipients with no key of their own: a
/// password the sender gives them some other way, and a hint to recall it by.
#[derive(Clone, PartialEq, Eq)]
pub struct MessagePassword {
    password: Zeroizing<String>,
    hint: String,
}

impl MessagePassword {
    /// `password`, with `hint` to recall it by, which may be empty.
    pub fn new(password: impl Into<String>, hint: impl Into<String>) -> Self {
        Self {
            password: Zeroizing::new(password.into()),
            hint: hint.into(),
        }
    }
}

/// Says nothing of the password, nor of the hint that helps to guess it.
impl std::fmt::Debug for MessagePassword {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("MessagePassword(..)")
    }
}

/// A message as it is written: to send, or to keep as a draft.
#[derive(Debug, Default, Clone)]
pub struct SendOptions {
    /// The To addresses.
    pub to: Vec<String>,
    /// The Cc addresses.
    pub cc: Vec<String>,
    /// The Bcc addresses.
    pub bcc: Vec<String>,
    /// Sender address to send from. Defaults to the primary address, or for a
    /// reply or forward to the address the original message reached.
    pub from: Option<String>,
    /// The subject.
    pub subject: String,
    /// The text, as plain text or as HTML, which `html` tells apart.
    pub body: String,
    /// Whether `body` is HTML rather than plain text. PGP/Inline
    /// recipients, who can only receive text, get a plain-text version.
    pub html: bool,
    /// Regular readable file paths to attach, limited to 32 MiB each and
    /// 128 MiB combined. Files are checked again when read.
    pub attachments: Vec<PathBuf>,
    /// When to send it, in Unix seconds, for a message scheduled for later.
    pub send_at: Option<i64>,
    /// How many seconds it lasts once sent, before it deletes itself.
    pub expires_in: Option<i64>,
    /// What opens the copies for recipients without a key. Recipients with
    /// one still get copies encrypted to it.
    pub password: Option<MessagePassword>,
    /// For a reply or a forward, whether the original goes under the text; a
    /// new message answers nothing.
    pub quote: Quote,
    /// For a forward, the original's attachments, by ID, that do not go with
    /// it; it carries all the others.
    pub leave_out: Vec<String>,
}

impl SendOptions {
    /// The MIME type of the body as written.
    pub(super) fn body_mime_type(&self) -> &'static str {
        if self.html {
            MimeType::Html.as_str()
        } else {
            MimeType::PlainText.as_str()
        }
    }
}

impl Client {
    /// Look up how a message to `email` would be protected. This is the key
    /// request sending makes for each recipient; it creates no draft.
    pub async fn recipient_protection(&self, email: &str) -> Result<RecipientProtection> {
        let keys = api::keys::get_all_public_keys(self.http(), email).await?;
        Ok(RecipientProtection::of(&keys))
    }

    /// Sends a new message, which answers none, and returns its ID.
    pub async fn send(&self, opts: &SendOptions) -> Result<String> {
        self.send_with_parent(opts, None).await
    }

    /// Sends a new message as [`Client::send`] does, except that the copies
    /// for recipients without a key open with `password`, and `hint` helps
    /// them recall it. Recipients with a key still get copies encrypted to
    /// it.
    pub async fn send_eo(
        &self,
        opts: &SendOptions,
        password: &str,
        hint: Option<&str>,
    ) -> Result<String> {
        let opts = SendOptions {
            password: Some(MessagePassword::new(password, hint.unwrap_or_default())),
            ..opts.clone()
        };
        self.send_with_parent(&opts, None).await
    }

    /// Reply to a message. It goes to the recipients `opts` names, when it
    /// names any, as its writer chose them; otherwise to whoever
    /// [`reply_recipients`] picks, with its Cc too when `all`.
    pub async fn reply(&self, reference: &str, all: bool, opts: &SendOptions) -> Result<String> {
        let (answer, answering) = self.reply_to(reference, all, opts).await?;
        self.send_with_parent(&answer, Some(answering)).await
    }

    /// Forward a message, with the original's attachments except those
    /// `opts` leaves out.
    pub async fn forward(&self, reference: &str, opts: &SendOptions) -> Result<String> {
        let (answer, answering) = self.forward_of(reference, opts).await?;
        self.send_with_parent(&answer, Some(answering)).await
    }

    /// A reply to the message `reference` names, as [`Client::reply`] sends
    /// it and [`Client::save_reply_draft`] keeps it: what it says, and what
    /// it answers.
    pub(super) async fn reply_to(
        &self,
        reference: &str,
        all: bool,
        opts: &SendOptions,
    ) -> Result<(SendOptions, Answering)> {
        let (parent_id, parent) = self.fetch_parent(reference).await?;
        let mut answer = self.answer_options(&parent, opts).await;
        if opts.to.is_empty() && opts.cc.is_empty() && opts.bcc.is_empty() {
            let own: Vec<String> = self
                .keys()
                .addresses
                .iter()
                .map(|a| a.email.clone())
                .collect();
            let recipients = reply_recipients(&parent.meta, &parent.reply_tos, &own);
            answer.to = recipients.to;
            if all {
                answer.cc = recipients.cc;
            }
        }
        answer.subject = reply_subject(&parent.meta.subject);
        let answering = Answering {
            parent_id,
            action: if all {
                message_action::REPLY_ALL
            } else {
                message_action::REPLY
            },
            carried: None,
        };
        Ok((answer, answering))
    }

    /// What a reply to the message `reference` names says, as
    /// [`Client::save_reply_draft`] keeps it: its subject, and its text with
    /// the original quoted under it, addressed to the recipients given
    /// alone. [`Client::update_draft`] and [`Client::send_draft`] take it to
    /// write that reply's draft again.
    pub async fn reply_content(
        &self,
        reference: &str,
        all: bool,
        opts: &SendOptions,
    ) -> Result<SendOptions> {
        let (mut answer, _) = self.reply_to(reference, all, opts).await?;
        answer.to.clone_from(&opts.to);
        answer.cc.clone_from(&opts.cc);
        Ok(answer)
    }

    /// What a forward of the message `reference` names says, as
    /// [`Client::save_forward_draft`] keeps it, to write that forward's
    /// draft again. The files it carries from the original are on the draft
    /// since it was saved, and are not carried again.
    pub async fn forward_content(
        &self,
        reference: &str,
        opts: &SendOptions,
    ) -> Result<SendOptions> {
        let (_, parent) = self.fetch_parent(reference).await?;
        let mut answer = self.answer_options(&parent, opts).await;
        answer.subject = forward_subject(&parent.meta.subject);
        Ok(answer)
    }

    /// A forward of the message `reference` names, as [`Client::forward`]
    /// sends it and [`Client::save_forward_draft`] keeps it.
    pub(super) async fn forward_of(
        &self,
        reference: &str,
        opts: &SendOptions,
    ) -> Result<(SendOptions, Answering)> {
        let (parent_id, parent) = self.fetch_parent(reference).await?;
        let mut answer = self.answer_options(&parent, opts).await;
        answer.subject = forward_subject(&parent.meta.subject);
        let carried = Carried {
            address_id: parent.meta.address_id.clone(),
            key_packets: parent
                .attachments
                .iter()
                .filter(|a| !opts.leave_out.contains(&a.id))
                .filter_map(|a| Some((a.id.clone(), a.key_packets.clone()?)))
                .collect(),
            inside: self.files_inside(&parent, &opts.leave_out).await,
        };
        let answering = Answering {
            parent_id,
            action: message_action::FORWARD,
            carried: Some(carried),
        };
        Ok((answer, answering))
    }

    /// The files inside a PGP/MIME `parent`, as reading it lists them, except
    /// those `leave_out` names. Like the quote, they go only when the
    /// original can be opened.
    async fn files_inside(&self, parent: &Message, leave_out: &[String]) -> Vec<HeldFile> {
        if !parent.mime_type.starts_with("multipart/") {
            return Vec::new();
        }
        let Ok((opened, parts)) = self
            .open_message_and_parts(parent.clone(), Vec::new())
            .await
        else {
            return Vec::new();
        };
        // What Proton lists comes first, and then what the body holds.
        opened
            .attachments
            .into_iter()
            .skip(parent.attachments.len())
            .zip(parts)
            .filter(|(listed, _)| !leave_out.contains(&listed.id))
            .map(|(listed, bytes)| HeldFile {
                name: listed.name,
                mime_type: listed
                    .mime_type
                    .unwrap_or_else(|| "application/octet-stream".into()),
                bytes: Zeroizing::new(bytes),
            })
            .collect()
    }

    /// The message `reference` names, and its ID, to answer it.
    async fn fetch_parent(&self, reference: &str) -> Result<(String, Message)> {
        let parent_id = self.resolve_ref(reference).await?;
        let parent = api::messages::get_message(self.http(), &parent_id).await?;
        Ok((parent_id, parent))
    }

    /// `opts` as an answer to `parent`: sent from the address the original
    /// reached unless another is chosen, with the original quoted under the
    /// text unless `opts` leaves it out. Only the text is quoted, so the
    /// original is opened as it was fetched, without asking for its sender's
    /// keys, and one that does not open is answered without a quote rather
    /// than not at all.
    async fn answer_options(&self, parent: &Message, opts: &SendOptions) -> SendOptions {
        let mut answer = opts.clone();
        answer.from = answer.from.or_else(|| self.receiving_address(parent));
        if opts.quote == Quote::Omitted {
            return answer;
        }
        let quoted = self
            .open_message_with(parent.clone(), Vec::new())
            .await
            .ok();
        if let Some(original) = quoted {
            answer.body = format!(
                "{}\n\n{}",
                answer.body,
                quote_block(parent, &original.body, &original.mime_type, answer.html)
            );
        }
        answer
    }

    /// The address `parent` reached, so an answer without a chosen sender does
    /// not reveal another of the account's addresses. `None`, also when mail
    /// can no longer go out from it, falls back to the primary address, as
    /// for a new message.
    fn receiving_address(&self, parent: &Message) -> Option<String> {
        self.keys()
            .address(&parent.meta.address_id)
            .filter(|address| address.can_send)
            .map(|address| address.email.clone())
    }

    /// Stops the message `reference` names from going at the time it was
    /// scheduled for.
    pub async fn cancel_send(&self, reference: &str) -> Result<()> {
        let id = self.resolve_ref(reference).await?;
        api::messages::cancel_send(self.http(), &id).await
    }

    /// Sends `opts` as an answer to what `answering` names, or as a new
    /// message without it.
    async fn send_with_parent(
        &self,
        opts: &SendOptions,
        answering: Option<Answering>,
    ) -> Result<String> {
        validate_attachments(&opts.attachments).await?;
        let addr = self.sender_keys(opts.from.as_deref())?;
        tracing::info!(target: "ruston_core::send", from = %addr.email, to = opts.to.len(), cc = opts.cc.len(), bcc = opts.bcc.len(), attachments = opts.attachments.len(), mime = opts.body_mime_type(), "send: starting pipeline");

        // 1. every recipient's keys before anything is created or uploaded,
        // so a recipient Proton refuses leaves no draft to clean up.
        let recipients = self.recipient_keys(opts).await?;

        // 2. create draft (self-encrypted body).
        tracing::debug!(target: "ruston_core::send", "send step 2: creating encrypted draft (POST /mail/v4/messages)");
        let (created, inside) = self.create_draft(addr, opts, answering).await?;
        let message_id = created.meta.id.clone();
        tracing::debug!(target: "ruston_core::send", message_id = %message_id, "send: draft created");

        // Clean up only when the failure proves the message was not sent.
        match self
            .finish_send(addr, &created, &recipients, opts, inside)
            .await
        {
            Ok(()) => {
                tracing::info!(target: "ruston_core::send", message_id = %message_id, "send: complete");
                Ok(message_id)
            }
            Err(e) => {
                cleanup_failed_draft(self.http(), &message_id, &e).await;
                Err(e)
            }
        }
    }

    /// The keys of everyone `opts` is addressed to, each asked for once.
    async fn recipient_keys(
        &self,
        opts: &SendOptions,
    ) -> Result<Vec<(String, api::keys::RecipientKeys)>> {
        let recipients = dedupe(&[&opts.to, &opts.cc, &opts.bcc]);
        tracing::debug!(target: "ruston_core::send", recipients = recipients.len(), "send step 1: looking up recipient keys");
        look_up_recipients(self.http(), recipients).await
    }

    /// Makes the draft of `opts`, written from `addr`, which names what it
    /// answers and takes over the attachments it carries from there: the
    /// draft as Proton made it, and the files still to upload to it, which
    /// Proton could not copy.
    pub(super) async fn create_draft(
        &self,
        addr: &AddressKeys,
        opts: &SendOptions,
        answering: Option<Answering>,
    ) -> Result<(Message, Vec<HeldFile>)> {
        let mut draft = draft_message_json(addr, self.sender_name(addr), opts)?;
        let mut inside = Vec::new();
        if let Some(answering) = answering {
            draft["ParentID"] = json!(answering.parent_id);
            draft["Action"] = json!(answering.action);
            if let Some(carried) = answering.carried {
                if !carried.key_packets.is_empty() {
                    draft["AttachmentKeyPackets"] =
                        carried.rekeyed(&crypto::provider(), self.keys(), addr)?;
                }
                inside = carried.inside;
            }
        }
        let created = api::messages::create_draft(self.http(), draft).await?;
        Ok((created, inside))
    }

    /// Sends the draft `id` as `opts` writes it: its content is replaced,
    /// `opts.attachments` join the files it has, and it goes as a new
    /// message does. What it answers stays as it was saved. Any other
    /// message is refused, and a draft whose send fails stays in Drafts.
    pub async fn send_draft(&self, id: &str, opts: &SendOptions) -> Result<String> {
        validate_attachments(&opts.attachments).await?;
        // Before the draft changes, so a refused recipient leaves it as it was.
        let recipients = self.recipient_keys(opts).await?;
        let (addr, mut draft) = self.write_draft(id, opts).await?;
        // Every file it holds is keyed for its recipients, so it is read
        // again should the answer to writing it list fewer than it has.
        if (draft.attachments.len() as i64) < draft.meta.num_attachments {
            draft = api::messages::get_message(self.http(), id).await?;
        }
        tracing::info!(target: "ruston_core::send", message_id = %id, attachments = opts.attachments.len(), "send: sending a saved draft");
        self.finish_send(addr, &draft, &recipients, opts, Vec::new())
            .await?;
        Ok(id.to_owned())
    }

    async fn finish_send(
        &self,
        addr: &AddressKeys,
        draft: &Message,
        recipients: &[(String, api::keys::RecipientKeys)],
        opts: &SendOptions,
        inside: Vec<HeldFile>,
    ) -> Result<()> {
        let provider = &crypto::provider();
        let message_id = draft.meta.id.as_str();
        // 3. attachments: those the draft already carries (a forward's copies
        // of the original's) are keyed for recipients like new uploads, and
        // so are the files from inside a PGP/MIME original.
        let mut attachment_keys: Vec<AttachmentKey> = Vec::new();
        for attachment in &draft.attachments {
            let key_packets = attachment.key_packets.as_deref().ok_or_else(|| {
                Error::Crypto(format!(
                    "draft attachment {} has no key packet",
                    attachment.id
                ))
            })?;
            attachment_keys.push(AttachmentKey {
                id: attachment.id.clone(),
                session_key: crypto::decrypt_session_key(provider, addr, key_packets)?,
                signed: attachment
                    .signature
                    .as_deref()
                    .is_some_and(|s| !s.is_empty()),
            });
        }
        let uploaded =
            upload_held_and_attachments(self.http(), addr, message_id, inside, &opts.attachments)
                .await?;
        attachment_keys.extend(uploaded);

        if !attachment_keys.is_empty() {
            tracing::debug!(target: "ruston_core::send", count = attachment_keys.len(), "send step 3: attachments uploaded");
        }

        // 4. encrypt the transport body, then decide how each recipient's
        // copy goes out and build the packages they go in.
        let transport_body = EncryptedBody::encrypt(provider, addr, &opts.body)?;
        tracing::debug!(target: "ruston_core::send", recipients = recipients.len(), "send step 4: building packages");
        let deliveries = self
            .deliveries(
                recipients,
                &transport_body.session_key,
                &attachment_keys,
                opts.password.as_ref(),
            )
            .await?;
        let packages = build_packages(
            provider,
            addr,
            opts,
            &transport_body,
            &attachment_keys,
            deliveries,
        )?;

        // 5. send.
        let mut send_request = json!({
            "ExpirationTime": Value::Null,
            "AutoSaveContacts": SAVE_RECIPIENTS_AS_CONTACTS,
            "Packages": packages,
        });
        if let Some(t) = opts.send_at {
            send_request["DeliveryTime"] = json!(t);
        }
        if let Some(s) = opts.expires_in {
            send_request["ExpiresIn"] = json!(s);
        }
        tracing::debug!(target: "ruston_core::send", packages = packages.len(), "send step 5: submitting (POST /mail/v4/messages/{{id}})");
        submit_send(self.http(), message_id, send_request).await
    }

    /// How each recipient's copy goes out, by the key [`RecipientKey::pick`]
    /// finds. Without a key, a copy goes behind the message password when
    /// there is one, else unencrypted.
    async fn deliveries<'a>(
        &self,
        recipients: &'a [(String, api::keys::RecipientKeys)],
        body_key: &SessionKeyMaterial,
        attachment_keys: &[AttachmentKey],
        eo: Option<&MessagePassword>,
    ) -> Result<Vec<(&'a str, Delivery<'a>)>> {
        let mut modulus_cache: Option<api::keys::SrpModulus> = None;
        let mut deliveries = Vec::with_capacity(recipients.len());
        let mut unencrypted = 0;
        for (email, keys) in recipients {
            let delivery = match (RecipientKey::pick(keys), eo) {
                (RecipientKey::Verified(key), _) => {
                    tracing::debug!(target: "ruston_core::send", recipient = %email, "internal recipient — E2E package (Type 1)");
                    Delivery::EndToEnd(key)
                }
                (RecipientKey::Published(key), _) => {
                    tracing::debug!(target: "ruston_core::send", recipient = %email, "external recipient with PGP key — PGP-inline (Type 8)");
                    Delivery::PgpInline(key)
                }
                (RecipientKey::Missing, Some(eo)) => {
                    let modulus = match &modulus_cache {
                        Some(m) => m.clone(),
                        None => {
                            let m = api::keys::get_modulus(self.http()).await?;
                            modulus_cache = Some(m.clone());
                            m
                        }
                    };
                    // Up to seconds of key derivation per recipient: keep it
                    // off the async workers.
                    let password = eo.password.clone();
                    let hint = eo.hint.clone();
                    let body_key = body_key.clone();
                    let attachments = attachment_keys.to_vec();
                    let entry = tokio::task::spawn_blocking(move || {
                        password_entry(&password, &hint, &modulus, &body_key, &attachments)
                    })
                    .await
                    .map_err(|error| {
                        Error::Other(format!("password protection failed: {error}"))
                    })??;
                    tracing::debug!(target: "ruston_core::send", recipient = %email, "external recipient — encrypted-outside (Type 2)");
                    Delivery::Password(entry)
                }
                (RecipientKey::Missing, None) => {
                    tracing::debug!(target: "ruston_core::send", recipient = %email, "external recipient with no key — sending CLEARTEXT (Type 4)");
                    unencrypted += 1;
                    Delivery::Clear
                }
            };
            deliveries.push((email.as_str(), delivery));
        }
        if unencrypted > 0 {
            // How many, not who: warnings show without `-v`, where a log
            // could keep them.
            tracing::warn!(target: "ruston_core::send", recipients = unencrypted, "external recipients with no key — sending CLEARTEXT (Type 4)");
        }
        Ok(deliveries)
    }
}

#[cfg(test)]
mod tests;
