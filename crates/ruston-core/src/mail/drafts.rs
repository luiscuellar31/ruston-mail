//! Drafts: messages saved, changed, listed and deleted without being sent.

use super::Client;
use super::send::{
    Answering, SendOptions, recipient_list, upload_attachments, upload_held_and_attachments,
    validate_attachments,
};
use crate::api;
use crate::crypto::{self, AddressKeys};
use crate::error::{Error, Result};
use crate::model::enums::label_ids;
use crate::model::message::{Attachment, Message, MessageMetadata, Recipient};
use futures::{StreamExt, TryStreamExt, stream};
use serde_json::json;
use std::path::PathBuf;

/// How many of the drafts to delete are checked at once.
const DRAFT_CHECK_CONCURRENCY: usize = 3;

/// A draft written from `addr`, under the name `sender_name`, its body
/// encrypted to that address's key: what saving a draft writes, and what
/// sending one starts from.
pub(super) fn draft_message_json(
    addr: &AddressKeys,
    sender_name: &str,
    opts: &SendOptions,
) -> Result<serde_json::Value> {
    let body = crypto::encrypt_self_draft(&crypto::provider(), addr, &opts.body)?;
    Ok(json!({
        "Message": {
            "ToList": recipient_list(&opts.to),
            "CCList": recipient_list(&opts.cc),
            "BCCList": recipient_list(&opts.bcc),
            "Subject": opts.subject,
            "Sender": { "Address": addr.email, "Name": sender_name },
            "Body": body,
            "MIMEType": opts.body_mime_type(),
        }
    }))
}

/// A delivery time, an expiration and a password belong to sending, which
/// saving a draft is not: they are refused before anything is written, not
/// dropped.
fn refuse_send_options(opts: &SendOptions) -> Result<()> {
    if opts.send_at.is_some() || opts.expires_in.is_some() || opts.password.is_some() {
        return Err(Error::Other(
            "a draft keeps no delivery time, expiration or password; they are set when it is sent"
                .into(),
        ));
    }
    Ok(())
}

/// A draft opened to go on writing it.
#[derive(Debug, Clone, Default)]
pub struct DraftContent {
    /// The account's address it is written from, when the account still has
    /// it.
    pub from: Option<String>,
    /// The To addresses.
    pub to: Vec<String>,
    /// The Cc addresses.
    pub cc: Vec<String>,
    /// The Bcc addresses.
    pub bcc: Vec<String>,
    /// The subject.
    pub subject: String,
    /// What it says, as plain text: what its writer typed, or what a draft
    /// written as HTML reads as.
    pub text: String,
    /// The HTML of a draft written as HTML, as Proton holds it, which
    /// `text` cannot say all of.
    pub html: Option<String>,
    /// The files it carries.
    pub attachments: Vec<Attachment>,
}

fn addresses(recipients: &[Recipient]) -> Vec<String> {
    recipients
        .iter()
        .map(|recipient| recipient.address.clone())
        .collect()
}

/// Gives the recipients of `message`, a draft about to be written again,
/// the names `draft` has for their addresses: whoever wrote it knew them by
/// name, and the fields it is edited in hold addresses alone.
fn keep_names(message: &mut serde_json::Value, draft: &MessageMetadata) {
    let known = || {
        draft
            .to_list
            .iter()
            .chain(&draft.cc_list)
            .chain(&draft.bcc_list)
    };
    for list in ["ToList", "CCList", "BCCList"] {
        for recipient in message[list].as_array_mut().into_iter().flatten() {
            let address = recipient["Address"].as_str().unwrap_or_default();
            let named = known().find(|known| {
                known.address.eq_ignore_ascii_case(address) && !known.name.is_empty()
            });
            if let Some(named) = named {
                recipient["Name"] = json!(named.name);
            }
        }
    }
}

fn is_draft(meta: &MessageMetadata) -> bool {
    meta.label_ids
        .iter()
        .any(|label| label == label_ids::ALL_DRAFTS || label == label_ids::DRAFTS)
}

fn not_a_draft(id: &str) -> Error {
    Error::Other(format!("{id} is not a draft; nothing was changed"))
}

fn sender_not_found() -> Error {
    Error::NotFound {
        kind: "sender address".into(),
    }
}

impl Client {
    /// The keys of the address a new message is written from: `from`, or
    /// the account's primary address.
    pub(super) fn sender_keys(&self, from: Option<&str>) -> Result<&AddressKeys> {
        match from {
            Some(email) => self.keys().address_for_email(email),
            None => self.keys().primary_address(),
        }
        .ok_or_else(sender_not_found)
    }

    /// Saves a new message in Drafts with its attachments, its body encrypted
    /// to the sending address's own key, and sends nothing. A draft whose
    /// attachments fail to upload is deleted again, so trying again leaves no
    /// part-made copy.
    pub async fn save_draft(&self, opts: &SendOptions) -> Result<String> {
        self.save_draft_answering(opts, None).await
    }

    /// Saves in Drafts a reply to the message `reference` names, as
    /// [`Client::reply`] would send it, the original quoted under its text,
    /// and sends nothing. Proton keeps what it answers with the draft, so
    /// sending it later threads it and marks the original replied to. Unlike
    /// a reply being sent, it is addressed to the recipients given and no
    /// others, none included: recipients its writer removed never come back
    /// with the draft.
    pub async fn save_reply_draft(
        &self,
        reference: &str,
        all: bool,
        opts: &SendOptions,
    ) -> Result<String> {
        let (mut answer, answering) = self.reply_to(reference, all, opts).await?;
        answer.to.clone_from(&opts.to);
        answer.cc.clone_from(&opts.cc);
        self.save_draft_answering(&answer, Some(answering)).await
    }

    /// Saves in Drafts a forward of the message `reference` names, as
    /// [`Client::forward`] would send it, with the attachments it carries,
    /// and sends nothing.
    pub async fn save_forward_draft(&self, reference: &str, opts: &SendOptions) -> Result<String> {
        let (answer, answering) = self.forward_of(reference, opts).await?;
        self.save_draft_answering(&answer, Some(answering)).await
    }

    async fn save_draft_answering(
        &self,
        opts: &SendOptions,
        answering: Option<Answering>,
    ) -> Result<String> {
        tracing::info!(target: "ruston_core::mail", to = opts.to.len(), attachments = opts.attachments.len(), "save_draft");
        refuse_send_options(opts)?;
        validate_attachments(&opts.attachments).await?;
        let addr = self.sender_keys(opts.from.as_deref())?;
        let (created, inside) = self.create_draft(addr, opts, answering).await?;
        let id = created.meta.id;
        let uploaded =
            upload_held_and_attachments(self.http(), addr, &id, inside, &opts.attachments).await;
        if let Err(error) = uploaded {
            let _ = api::messages::delete(self.http(), std::slice::from_ref(&id)).await;
            return Err(error);
        }
        Ok(id)
    }

    /// Replace an existing draft's content, adding `opts.attachments` to the
    /// attachments it has. It stays written from its own address unless
    /// `opts.from` names another. Any other message is refused. When an
    /// upload fails, the new content and the files before it stay.
    pub async fn update_draft(&self, id: &str, opts: &SendOptions) -> Result<()> {
        tracing::info!(target: "ruston_core::mail", draft_id = %id, attachments = opts.attachments.len(), "update_draft");
        refuse_send_options(opts)?;
        validate_attachments(&opts.attachments).await?;
        let (addr, _) = self.write_draft(id, opts).await?;
        upload_attachments(self.http(), addr, id, &opts.attachments).await?;
        Ok(())
    }

    /// Adds the files at `paths` to the draft `id`, whose content stays as
    /// it is, and returns the ID Proton gives each, in their order. Any
    /// other message is refused. When an upload fails, the files before it
    /// stay.
    pub async fn attach_to_draft(&self, id: &str, paths: &[PathBuf]) -> Result<Vec<String>> {
        validate_attachments(paths).await?;
        let draft = self.draft_metadata(id).await?;
        let addr = self
            .keys()
            .address(&draft.address_id)
            .ok_or_else(sender_not_found)?;
        let uploaded = upload_attachments(self.http(), addr, id, paths).await?;
        Ok(uploaded.into_iter().map(|file| file.id).collect())
    }

    /// Takes the files `attachments` names by ID off the draft `id`, for
    /// good, and leaves its content as it is. Any other message is refused,
    /// and so is a file the draft does not hold: nothing is removed then.
    /// When Proton refuses one, those before it are gone.
    pub async fn remove_draft_attachments(&self, id: &str, attachments: &[String]) -> Result<()> {
        let draft = api::messages::get_message(self.http(), id).await?;
        if !is_draft(&draft.meta) {
            return Err(not_a_draft(id));
        }
        let held =
            |attachment: &String| draft.attachments.iter().any(|file| file.id == *attachment);
        if !attachments.iter().all(held) {
            return Err(Error::Other(format!(
                "{id} does not hold that attachment; nothing was removed"
            )));
        }
        for attachment in attachments {
            api::attachments::remove(self.http(), attachment, id).await?;
        }
        Ok(())
    }

    /// Opens the draft `id` to go on writing it. Any other message is
    /// refused.
    pub async fn draft_content(&self, id: &str) -> Result<DraftContent> {
        let draft = api::messages::get_message(self.http(), id).await?;
        if !is_draft(&draft.meta) {
            return Err(not_a_draft(id));
        }
        let addr = self
            .keys_for_message(&draft.meta.address_id)
            .ok_or_else(|| Error::Crypto("no address key for message".into()))?
            .clone();
        let from = self
            .keys()
            .address(&draft.meta.address_id)
            .map(|address| address.email.clone());
        super::off_thread(move || {
            let (body, _) = crypto::decrypt_body(&crypto::provider(), &addr, &[], &draft.body)?;
            let html = crate::html::is_html_mime(&draft.mime_type);
            Ok(DraftContent {
                from,
                to: addresses(&draft.meta.to_list),
                cc: addresses(&draft.meta.cc_list),
                bcc: addresses(&draft.meta.bcc_list),
                subject: draft.meta.subject,
                text: if html {
                    crate::html::to_text(&body)
                } else {
                    body.replace("\r\n", "\n")
                },
                html: html.then_some(body),
                attachments: draft.attachments,
            })
        })
        .await
    }

    /// Replaces the content of the draft `id` with what `opts` writes: the
    /// address it is written from then, and the draft as Proton holds it,
    /// with the files it has.
    pub(super) async fn write_draft(
        &self,
        id: &str,
        opts: &SendOptions,
    ) -> Result<(&AddressKeys, Message)> {
        let draft = self.draft_metadata(id).await?;
        let addr = match &opts.from {
            Some(email) => self.keys().address_for_email(email),
            None => self.keys().address(&draft.address_id),
        }
        .ok_or_else(sender_not_found)?;
        // Its attachments are keyed to the address it was written from, and
        // another one could not open them.
        if addr.address_id != draft.address_id && draft.num_attachments > 0 {
            return Err(Error::Other(format!(
                "{id} has attachments, so it stays written from its own address; nothing was changed"
            )));
        }
        let mut body = draft_message_json(addr, self.sender_name(addr), opts)?;
        keep_names(&mut body["Message"], &draft);
        let written = api::messages::update_draft(self.http(), id, body).await?;
        Ok((addr, written))
    }

    /// A page of the Drafts folder, with how many drafts it holds in all.
    pub async fn list_drafts(
        &self,
        page: u32,
        page_size: u32,
    ) -> Result<(u32, Vec<MessageMetadata>)> {
        self.list_messages("drafts", page, page_size, false).await
    }

    /// A draft's metadata. Any other message is refused, so a mistyped or
    /// copied ID cannot reach received or sent mail.
    pub async fn draft_metadata(&self, id: &str) -> Result<MessageMetadata> {
        let meta = self.message_metadata(id).await?;
        if is_draft(&meta) {
            Ok(meta)
        } else {
            Err(not_a_draft(id))
        }
    }

    /// Delete drafts permanently. Every ID is checked first, a few at a
    /// time and answered in order, so the first that is not a draft is the
    /// one named: if any is not, nothing is deleted.
    pub async fn delete_draft(&self, ids: &[String]) -> Result<()> {
        // Gathered first: a closure over borrowed IDs held across the await
        // keeps this future from being sent to another thread.
        let checks: Vec<_> = ids.iter().map(|id| self.draft_metadata(id)).collect();
        stream::iter(checks)
            .buffered(DRAFT_CHECK_CONCURRENCY)
            .try_collect::<Vec<_>>()
            .await?;
        api::messages::delete(self.http(), ids).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::crypto::StoredKey;
    use crate::mail::test_support;
    use crate::model::message::Message;
    use proton_crypto::crypto::{
        DataEncoding, KeyGenerator, KeyGeneratorAlgorithm, KeyGeneratorSync, PGPProviderSync,
    };
    use secrecy::SecretString;
    use std::path::PathBuf;
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    const DRAFT_LABELS: &[&str] = &[label_ids::ALL_DRAFTS, label_ids::DRAFTS];

    fn metadata(id: &str, labels: &[&str]) -> MessageMetadata {
        MessageMetadata {
            id: id.into(),
            label_ids: labels.iter().map(|label| label.to_string()).collect(),
            ..Default::default()
        }
    }

    async fn mount_message(server: &MockServer, meta: MessageMetadata) {
        let id = meta.id.clone();
        let message = Message {
            meta,
            ..Default::default()
        };
        Mock::given(method("GET"))
            .and(path(format!("/mail/v4/messages/{id}")))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_json(serde_json::json!({"Code": 1000, "Message": message})),
            )
            .mount(server)
            .await;
    }

    /// One of the account's addresses, with a fresh key.
    fn address(email: &str, address_id: &str) -> AddressKeys {
        let provider = crypto::provider();
        let key = provider
            .new_key_generator()
            .with_user_id("Test", email)
            .with_algorithm(KeyGeneratorAlgorithm::ECC)
            .generate()
            .unwrap();
        let armored = provider
            .private_key_export(&key, "pass", DataEncoding::Armor)
            .unwrap();
        AddressKeys {
            address_id: address_id.into(),
            email: email.into(),
            can_send: true,
            keys: vec![StoredKey {
                armored: String::from_utf8(armored.as_ref().to_vec()).unwrap(),
                passphrase: SecretString::from("pass"),
                unlocked: None,
            }],
        }
    }

    /// A file to attach, named after the test that writes it.
    fn attachment(test: &str) -> PathBuf {
        let path =
            std::env::temp_dir().join(format!("ruston-draft-{test}-{}.txt", std::process::id()));
        std::fs::write(&path, b"minutes").unwrap();
        path
    }

    fn requests_to<'a>(requests: &'a [wiremock::Request], at: &str) -> Vec<&'a wiremock::Request> {
        requests
            .iter()
            .filter(|request| request.url.path() == at)
            .collect()
    }

    async fn deletions(server: &MockServer) -> usize {
        requests_to(
            &server.received_requests().await.unwrap(),
            "/mail/v4/messages/delete",
        )
        .len()
    }

    async fn mount_created_draft(server: &MockServer) {
        Mock::given(method("POST"))
            .and(path("/mail/v4/messages"))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_json(serde_json::json!({"Code": 1000, "Message": {"ID": "draft-1"}})),
            )
            .expect(1)
            .mount(server)
            .await;
    }

    #[tokio::test]
    async fn a_saved_draft_carries_its_attachments() {
        let server = MockServer::start().await;
        mount_created_draft(&server).await;
        Mock::given(method("POST"))
            .and(path("/mail/v4/attachments"))
            .respond_with(ResponseTemplate::new(200).set_body_json(
                serde_json::json!({"Code": 1000, "Attachment": {"ID": "attachment-1"}}),
            ))
            .expect(1)
            .mount(&server)
            .await;
        let file = attachment("saved");
        let opts = SendOptions {
            to: vec!["friend@proton.me".into()],
            body: "The minutes are attached.".into(),
            attachments: vec![file.clone()],
            ..SendOptions::default()
        };

        let client = test_support::client(&server, vec![address("me@proton.me", "address-1")]);
        assert_eq!(client.save_draft(&opts).await.unwrap(), "draft-1");

        let requests = server.received_requests().await.unwrap();
        let uploads = requests_to(&requests, "/mail/v4/attachments");
        let form = String::from_utf8_lossy(&uploads[0].body);
        assert!(form.contains("name=\"MessageID\"\r\n\r\ndraft-1\r\n"));
        let name = file.file_name().unwrap().to_str().unwrap();
        assert!(form.contains(&format!("name=\"Filename\"\r\n\r\n{name}\r\n")));
        server.verify().await;
        std::fs::remove_file(file).unwrap();
    }

    #[tokio::test]
    async fn a_draft_whose_attachment_is_refused_is_deleted_again() {
        let server = MockServer::start().await;
        mount_created_draft(&server).await;
        Mock::given(method("POST"))
            .and(path("/mail/v4/attachments"))
            .respond_with(
                ResponseTemplate::new(422).set_body_json(
                    serde_json::json!({"Code": 2011, "Error": "Attachment refused"}),
                ),
            )
            .mount(&server)
            .await;
        Mock::given(method("PUT"))
            .and(path("/mail/v4/messages/delete"))
            .respond_with(
                ResponseTemplate::new(200).set_body_json(serde_json::json!({"Code": 1000})),
            )
            .expect(1)
            .mount(&server)
            .await;
        let file = attachment("refused");
        let opts = SendOptions {
            to: vec!["friend@proton.me".into()],
            attachments: vec![file.clone()],
            ..SendOptions::default()
        };

        let client = test_support::client(&server, vec![address("me@proton.me", "address-1")]);
        assert!(matches!(
            client.save_draft(&opts).await,
            Err(Error::Api(refused)) if refused.code == 2011
        ));

        let requests = server.received_requests().await.unwrap();
        let deleted = requests_to(&requests, "/mail/v4/messages/delete");
        let body: serde_json::Value = serde_json::from_slice(&deleted[0].body).unwrap();
        assert_eq!(body["IDs"], serde_json::json!(["draft-1"]));
        server.verify().await;
        std::fs::remove_file(file).unwrap();
    }

    #[tokio::test]
    async fn a_draft_refuses_a_delivery_time_an_expiration_or_a_password() {
        let server = MockServer::start().await;
        let client = test_support::client(&server, vec![address("me@proton.me", "address-1")]);
        let scheduled = SendOptions {
            send_at: Some(1_900_000_000),
            ..SendOptions::default()
        };
        let expiring = SendOptions {
            expires_in: Some(3_600),
            ..SendOptions::default()
        };

        let protected = SendOptions {
            password: Some(crate::mail::send::MessagePassword::new("correct horse", "")),
            ..SendOptions::default()
        };

        for opts in [scheduled, expiring, protected] {
            assert!(client.save_draft(&opts).await.is_err());
            assert!(client.update_draft("draft-1", &opts).await.is_err());
        }
        // Refused before anything reached Proton.
        assert!(server.received_requests().await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn editing_a_draft_keeps_the_address_it_was_written_from() {
        let server = MockServer::start().await;
        mount_message(
            &server,
            MessageMetadata {
                address_id: "address-2".into(),
                num_attachments: 1,
                ..metadata("draft-1", DRAFT_LABELS)
            },
        )
        .await;
        mount_message(&server, metadata("received", &[label_ids::INBOX])).await;
        Mock::given(method("PUT"))
            .and(path("/mail/v4/messages/draft-1"))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_json(serde_json::json!({"Code": 1000, "Message": {"ID": "draft-1"}})),
            )
            .expect(1)
            .mount(&server)
            .await;
        let second = address("second@proton.me", "address-2");
        let mut client = test_support::client(
            &server,
            vec![address("primary@proton.me", "address-1"), second.clone()],
        );
        client.address_settings.insert(
            "address-2".into(),
            crate::api::keys::AddressSettings {
                display_name: "Second".into(),
                ..Default::default()
            },
        );
        let opts = SendOptions {
            to: vec!["friend@proton.me".into()],
            body: "Revised.".into(),
            ..SendOptions::default()
        };

        client.update_draft("draft-1", &opts).await.unwrap();

        let requests = server.received_requests().await.unwrap();
        let updates = requests_to(&requests, "/mail/v4/messages/draft-1");
        let update = updates
            .iter()
            .find(|request| request.method.as_str() == "PUT")
            .unwrap();
        let body: serde_json::Value = serde_json::from_slice(&update.body).unwrap();
        assert_eq!(body["Message"]["Sender"]["Address"], "second@proton.me");
        // Under the name that address sends under.
        assert_eq!(body["Message"]["Sender"]["Name"], "Second");
        let armored = body["Message"]["Body"].as_str().unwrap();
        let (text, _) = crypto::decrypt_body(&crypto::provider(), &second, &[], armored).unwrap();
        assert_eq!(text, "Revised.");

        // Its attachment is keyed to that address, so it cannot move to another.
        let moved = SendOptions {
            from: Some("primary@proton.me".into()),
            ..opts.clone()
        };
        assert!(client.update_draft("draft-1", &moved).await.is_err());
        // Nor can an edit reach mail that is not a draft.
        assert!(client.update_draft("received", &opts).await.is_err());
        server.verify().await;
    }

    #[tokio::test]
    async fn deleting_drafts_refuses_any_other_message() {
        let server = MockServer::start().await;
        mount_message(&server, metadata("draft", DRAFT_LABELS)).await;
        mount_message(
            &server,
            metadata("received", &[label_ids::INBOX, label_ids::ALL_MAIL]),
        )
        .await;
        Mock::given(method("PUT"))
            .and(path("/mail/v4/messages/delete"))
            .respond_with(
                ResponseTemplate::new(200).set_body_json(serde_json::json!({"Code": 1000})),
            )
            .mount(&server)
            .await;
        let client = test_support::client(&server, Vec::new());

        // One received message among the IDs stops the whole delete.
        let refused = client
            .delete_draft(&["draft".into(), "received".into()])
            .await
            .unwrap_err();
        assert!(refused.to_string().contains("received is not a draft"));
        assert_eq!(deletions(&server).await, 0);

        client.delete_draft(&["draft".into()]).await.unwrap();
        assert_eq!(deletions(&server).await, 1);
    }

    /// The ID of a message to answer, as long as Proton's are.
    fn parent_id() -> String {
        format!("{}==", "p".repeat(60))
    }

    /// Answers for the original `parent_id` names, which reached `me` with
    /// one attachment and says "Numbers attached".
    async fn mount_parent(server: &MockServer, me: &AddressKeys) {
        let provider = crypto::provider();
        let body = crypto::encrypt_self_draft(&provider, me, "Numbers attached").unwrap();
        let file = crypto::encrypt_attachment(&provider, me, b"numbers").unwrap();
        let id = parent_id();
        Mock::given(method("GET"))
            .and(path(format!("/mail/v4/messages/{id}")))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "Code": 1000,
                "Message": {
                    "ID": id, "AddressID": me.address_id, "Subject": "Report",
                    "Sender": {"Name": "Boss", "Address": "boss@proton.me"},
                    "Body": body, "MIMEType": "text/plain",
                    "Attachments": [{
                        "ID": "parent-att", "Name": "numbers.txt",
                        "KeyPackets": base64::Engine::encode(
                            &base64::engine::general_purpose::STANDARD, &file.key_packet),
                    }]
                }
            })))
            .mount(server)
            .await;
    }

    /// What the one draft made on `server` was made with.
    async fn created_draft(server: &MockServer) -> serde_json::Value {
        let requests = server.received_requests().await.unwrap();
        let created = requests_to(&requests, "/mail/v4/messages");
        assert_eq!(created.len(), 1);
        serde_json::from_slice(&created[0].body).unwrap()
    }

    fn draft_text(me: &AddressKeys, draft: &serde_json::Value) -> String {
        let armored = draft["Message"]["Body"].as_str().unwrap();
        let (text, _) = crypto::decrypt_body(&crypto::provider(), me, &[], armored).unwrap();
        text.replace("\r\n", "\n")
    }

    #[tokio::test]
    async fn a_reply_is_saved_with_what_it_answers_and_nothing_is_sent() {
        let server = MockServer::start().await;
        let me = address("me@proton.me", "address-1");
        mount_parent(&server, &me).await;
        mount_created_draft(&server).await;
        let client = test_support::client(&server, vec![me.clone()]);
        // Its writer left nobody in it: the original's sender is not put back.
        let thanks = SendOptions {
            body: "Thanks".into(),
            ..SendOptions::default()
        };

        let id = client
            .save_reply_draft(&parent_id(), false, &thanks)
            .await
            .unwrap();

        assert_eq!(id, "draft-1");
        let draft = created_draft(&server).await;
        assert_eq!(draft["ParentID"], parent_id());
        assert_eq!(draft["Action"], 0);
        assert_eq!(draft["Message"]["Subject"], "Re: Report");
        assert_eq!(draft["Message"]["ToList"], serde_json::json!([]));
        assert_eq!(draft["Message"]["CCList"], serde_json::json!([]));
        let text = draft_text(&me, &draft);
        assert!(text.starts_with("Thanks\n\n"), "{text}");
        assert!(text.contains("> Numbers attached"), "{text}");
        // Only the original was read and the draft made: no keys were asked
        // for and nothing was sent.
        let requests = server.received_requests().await.unwrap();
        assert_eq!(requests.len(), 2);
        server.verify().await;
    }

    #[tokio::test]
    async fn a_forward_is_saved_with_the_attachments_it_carries() {
        let server = MockServer::start().await;
        let me = address("me@proton.me", "address-1");
        mount_parent(&server, &me).await;
        mount_created_draft(&server).await;
        let client = test_support::client(&server, vec![me]);
        let forward = SendOptions {
            to: vec!["friend@example.com".into()],
            body: "FYI".into(),
            ..SendOptions::default()
        };

        client
            .save_forward_draft(&parent_id(), &forward)
            .await
            .unwrap();

        let draft = created_draft(&server).await;
        assert_eq!(draft["Action"], 2);
        assert_eq!(draft["Message"]["Subject"], "Fw: Report");
        assert!(draft["AttachmentKeyPackets"]["parent-att"].is_string());
        server.verify().await;
    }

    /// Answers for `draft-1`, a draft written from `address-1`, and takes
    /// what is written to it.
    async fn mount_saved_draft(server: &MockServer) {
        mount_message(
            server,
            MessageMetadata {
                address_id: "address-1".into(),
                ..metadata("draft-1", DRAFT_LABELS)
            },
        )
        .await;
        Mock::given(method("PUT"))
            .and(path("/mail/v4/messages/draft-1"))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_json(serde_json::json!({"Code": 1000, "Message": {"ID": "draft-1"}})),
            )
            .mount(server)
            .await;
        Mock::given(method("GET"))
            .and(path("/core/v4/keys/all"))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_json(serde_json::json!({"Code": 1000, "RecipientType": 2})),
            )
            .mount(server)
            .await;
    }

    async fn mount_send(server: &MockServer, answer: ResponseTemplate) {
        Mock::given(method("POST"))
            .and(path("/mail/v4/messages/draft-1"))
            .respond_with(answer)
            .mount(server)
            .await;
    }

    fn sends(requests: &[wiremock::Request]) -> Vec<&wiremock::Request> {
        requests
            .iter()
            .filter(|request| {
                request.method == wiremock::http::Method::POST
                    && request.url.path() == "/mail/v4/messages/draft-1"
            })
            .collect()
    }

    #[tokio::test]
    async fn a_saved_draft_goes_out_as_it_is_written_when_it_is_sent() {
        let server = MockServer::start().await;
        mount_saved_draft(&server).await;
        mount_send(
            &server,
            ResponseTemplate::new(200).set_body_json(serde_json::json!({"Code": 1000})),
        )
        .await;
        let me = address("me@proton.me", "address-1");
        let client = test_support::client(&server, vec![me.clone()]);
        let opts = SendOptions {
            to: vec!["friend@example.com".into()],
            subject: "Minutes".into(),
            body: "As agreed.".into(),
            expires_in: Some(3_600),
            ..SendOptions::default()
        };

        assert_eq!(
            client.send_draft("draft-1", &opts).await.unwrap(),
            "draft-1"
        );

        let requests = server.received_requests().await.unwrap();
        // The draft that exists is written and sent: no other is made.
        assert!(requests_to(&requests, "/mail/v4/messages").is_empty());
        let written = requests
            .iter()
            .find(|request| request.method == wiremock::http::Method::PUT)
            .unwrap();
        let written: serde_json::Value = serde_json::from_slice(&written.body).unwrap();
        assert_eq!(written["Message"]["Subject"], "Minutes");
        assert_eq!(draft_text(&me, &written), "As agreed.");
        let sent = sends(&requests);
        assert_eq!(sent.len(), 1);
        let sent: serde_json::Value = serde_json::from_slice(&sent[0].body).unwrap();
        assert_eq!(sent["ExpiresIn"], 3_600);
        assert!(!sent["Packages"].as_array().unwrap().is_empty());
    }

    #[tokio::test]
    async fn a_saved_draft_whose_send_fails_stays_in_drafts() {
        let server = MockServer::start().await;
        mount_saved_draft(&server).await;
        mount_send(
            &server,
            ResponseTemplate::new(422)
                .set_body_json(serde_json::json!({"Code": 2001, "Error": "Refused"})),
        )
        .await;
        let client = test_support::client(&server, vec![address("me@proton.me", "address-1")]);
        let opts = SendOptions {
            to: vec!["friend@example.com".into()],
            ..SendOptions::default()
        };

        assert!(client.send_draft("draft-1", &opts).await.is_err());

        // A new message's draft is deleted when its send fails; this one is
        // the writer's own.
        assert_eq!(deletions(&server).await, 0);
    }

    #[tokio::test]
    async fn only_a_draft_is_sent_or_opened_as_one() {
        let server = MockServer::start().await;
        mount_saved_draft(&server).await;
        mount_message(&server, metadata("received", &[label_ids::INBOX])).await;
        let client = test_support::client(&server, vec![address("me@proton.me", "address-1")]);
        let opts = SendOptions {
            to: vec!["friend@example.com".into()],
            ..SendOptions::default()
        };

        for refused in [
            client.send_draft("received", &opts).await.map(drop),
            client.draft_content("received").await.map(drop),
            client.attach_to_draft("received", &[]).await.map(drop),
        ] {
            assert!(refused.unwrap_err().to_string().contains("is not a draft"));
        }

        let requests = server.received_requests().await.unwrap();
        assert!(
            requests
                .iter()
                .all(|request| request.method == wiremock::http::Method::GET),
            "something was written or sent"
        );
    }

    #[tokio::test]
    async fn a_draft_opens_as_text_with_the_html_it_was_written_as() {
        let server = MockServer::start().await;
        let me = address("me@proton.me", "address-1");
        let html = "<style>p { color: red }</style><p>See you <b>Monday</b>.</p>";
        let body = crypto::encrypt_self_draft(&crypto::provider(), &me, html).unwrap();
        Mock::given(method("GET"))
            .and(path("/mail/v4/messages/draft-1"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "Code": 1000,
                "Message": {
                    "ID": "draft-1", "AddressID": "address-1", "Subject": "Monday",
                    "LabelIDs": DRAFT_LABELS,
                    "ToList": [{"Name": "Ana", "Address": "ana@example.com"}],
                    "CCList": [{"Name": "", "Address": "team@example.com"}],
                    "Body": body, "MIMEType": "text/html",
                    "Attachments": [{"ID": "att-1", "Name": "plan.pdf", "Size": 2048}]
                }
            })))
            .mount(&server)
            .await;
        let client = test_support::client(&server, vec![me]);

        let draft = client.draft_content("draft-1").await.unwrap();

        assert_eq!(draft.from.as_deref(), Some("me@proton.me"));
        assert_eq!(draft.to, ["ana@example.com"]);
        assert_eq!(draft.cc, ["team@example.com"]);
        assert_eq!(draft.subject, "Monday");
        assert_eq!(draft.text.trim(), "See you Monday.");
        assert_eq!(draft.html.as_deref(), Some(html));
        assert_eq!(draft.attachments[0].name, "plan.pdf");
        assert_eq!(draft.attachments[0].size, 2048);
    }

    #[tokio::test]
    async fn files_join_a_draft_without_its_content_being_written_again() {
        let server = MockServer::start().await;
        mount_saved_draft(&server).await;
        Mock::given(method("POST"))
            .and(path("/mail/v4/attachments"))
            .respond_with(ResponseTemplate::new(200).set_body_json(
                serde_json::json!({"Code": 1000, "Attachment": {"ID": "attachment-1"}}),
            ))
            .expect(1)
            .mount(&server)
            .await;
        let file = attachment("joined");
        let client = test_support::client(&server, vec![address("me@proton.me", "address-1")]);

        let joined = client
            .attach_to_draft("draft-1", std::slice::from_ref(&file))
            .await
            .unwrap();

        assert_eq!(joined, ["attachment-1"]);
        let requests = server.received_requests().await.unwrap();
        assert!(
            requests
                .iter()
                .all(|request| request.method != wiremock::http::Method::PUT)
        );
        server.verify().await;
        std::fs::remove_file(file).unwrap();
    }

    /// Answers for `id`, a message with `labels` that holds the files
    /// `agenda` and `budget`.
    async fn mount_with_files(server: &MockServer, id: &str, labels: &[&str]) {
        Mock::given(method("GET"))
            .and(path(format!("/mail/v4/messages/{id}")))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "Code": 1000,
                "Message": {
                    "ID": id,
                    "LabelIDs": labels,
                    "Attachments": [{"ID": "agenda"}, {"ID": "budget"}],
                },
            })))
            .mount(server)
            .await;
    }

    async fn mount_removal(server: &MockServer, times: u64) {
        Mock::given(method("DELETE"))
            .and(wiremock::matchers::path_regex("^/mail/v4/attachments/"))
            .respond_with(
                ResponseTemplate::new(200).set_body_json(serde_json::json!({"Code": 1000})),
            )
            .expect(times)
            .mount(server)
            .await;
    }

    #[tokio::test]
    async fn a_file_is_taken_off_the_draft_that_holds_it() {
        let server = MockServer::start().await;
        mount_with_files(&server, "draft-1", DRAFT_LABELS).await;
        mount_removal(&server, 1).await;
        let client = test_support::client(&server, vec![address("me@proton.me", "address-1")]);

        client
            .remove_draft_attachments("draft-1", &["budget".into()])
            .await
            .unwrap();

        let requests = server.received_requests().await.unwrap();
        let removed = requests_to(&requests, "/mail/v4/attachments/budget");
        assert_eq!(removed.len(), 1);
        let body: serde_json::Value = serde_json::from_slice(&removed[0].body).unwrap();
        assert_eq!(body, serde_json::json!({"MessageID": "draft-1"}));
        server.verify().await;
    }

    #[tokio::test]
    async fn no_file_is_removed_from_other_mail_or_when_one_is_not_the_drafts() {
        let server = MockServer::start().await;
        mount_with_files(&server, "draft-1", DRAFT_LABELS).await;
        mount_with_files(&server, "received", &[label_ids::INBOX]).await;
        mount_removal(&server, 0).await;
        let client = test_support::client(&server, vec![address("me@proton.me", "address-1")]);

        // One of the two is another message's: neither goes.
        let foreign = client
            .remove_draft_attachments("draft-1", &["agenda".into(), "elsewhere".into()])
            .await
            .unwrap_err();
        assert!(foreign.to_string().contains("nothing was removed"));
        let received = client
            .remove_draft_attachments("received", &["agenda".into()])
            .await
            .unwrap_err();
        assert!(received.to_string().contains("not a draft"));
        server.verify().await;
    }

    #[tokio::test]
    async fn a_draft_written_again_keeps_the_names_of_whom_it_still_goes_to() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/mail/v4/messages/draft-1"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "Code": 1000,
                "Message": {
                    "ID": "draft-1",
                    "AddressID": "address-1",
                    "LabelIDs": DRAFT_LABELS,
                    "ToList": [{"Name": "Ana Ruiz", "Address": "ana@example.org"}],
                    "CCList": [{"Name": "Removed", "Address": "gone@example.org"}],
                },
            })))
            .mount(&server)
            .await;
        Mock::given(method("PUT"))
            .and(path("/mail/v4/messages/draft-1"))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_json(serde_json::json!({"Code": 1000, "Message": {"ID": "draft-1"}})),
            )
            .mount(&server)
            .await;
        let client = test_support::client(&server, vec![address("me@proton.me", "address-1")]);
        let again = SendOptions {
            to: vec!["new@example.org".into()],
            cc: vec!["ANA@example.org".into()],
            ..SendOptions::default()
        };

        client.update_draft("draft-1", &again).await.unwrap();

        let requests = server.received_requests().await.unwrap();
        let written = requests
            .iter()
            .find(|request| request.method == wiremock::http::Method::PUT)
            .unwrap();
        let body: serde_json::Value = serde_json::from_slice(&written.body).unwrap();
        // Known by name wherever she is moved to; a new address has none.
        assert_eq!(body["Message"]["CCList"][0]["Name"], "Ana Ruiz");
        assert_eq!(body["Message"]["CCList"][0]["Address"], "ANA@example.org");
        assert_eq!(body["Message"]["ToList"][0]["Name"], "new@example.org");
    }

    #[tokio::test]
    async fn a_replys_content_quotes_the_original_for_its_draft_to_be_written_again() {
        let server = MockServer::start().await;
        let me = address("me@proton.me", "address-1");
        mount_parent(&server, &me).await;
        let client = test_support::client(&server, vec![me]);
        let thanks = SendOptions {
            body: "Thanks".into(),
            ..SendOptions::default()
        };

        let reply = client
            .reply_content(&parent_id(), false, &thanks)
            .await
            .unwrap();
        let forward = client.forward_content(&parent_id(), &thanks).await.unwrap();

        assert_eq!(reply.subject, "Re: Report");
        assert!(reply.body.starts_with("Thanks\n\n"), "{}", reply.body);
        assert!(reply.body.contains("> Numbers attached"), "{}", reply.body);
        // Nobody was put back in a reply its writer left unaddressed.
        assert!(reply.to.is_empty() && reply.cc.is_empty());
        assert_eq!(forward.subject, "Fw: Report");
        assert!(
            forward.body.contains("Numbers attached"),
            "{}",
            forward.body
        );
        // Only the original was read: nothing was written.
        let requests = server.received_requests().await.unwrap();
        assert!(
            requests
                .iter()
                .all(|r| r.method == wiremock::http::Method::GET)
        );
    }
}
