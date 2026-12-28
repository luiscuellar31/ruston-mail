//! Leaving the mailing list a message came from, the way the list offers:
//! Proton asks it once the person confirms, its page opens after the
//! question every link waits for, or the message that asks it is written and
//! left for the person to send.

use super::{
    App, ComposeField, Effects, MailtoError, Message, Notice, PendingLink, ReaderState,
    SessionEpoch,
};
use crate::mail::{MailMessage, MailboxError, Unsubscribe};
use crate::mailto::Request;

/// A list Proton is to ask to stop writing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Unsubscribing {
    /// Waiting for the person to confirm it.
    Asked { message_id: String, sender: String },
    /// On its way, for this message.
    Running(String),
}

impl App {
    /// Who sent the message whose list waits for the person to confirm that
    /// they leave it, if any does.
    pub fn pending_unsubscribe(&self) -> Option<&str> {
        match &self.session.unsubscribing {
            Some(Unsubscribing::Asked { sender, .. }) => Some(sender),
            _ => None,
        }
    }

    /// The message whose list is being left now, by its ID.
    pub fn unsubscribing(&self) -> Option<&str> {
        match &self.session.unsubscribing {
            Some(Unsubscribing::Running(message_id)) => Some(message_id),
            _ => None,
        }
    }

    /// Takes the first step to leave the list the open message `message_id`
    /// came from. Nothing reaches the list yet.
    pub(super) fn ask_to_unsubscribe(&mut self, message_id: &str) -> Effects {
        let Some(ReaderState::Loaded(reader)) = self.mailbox().map(super::Mailbox::reader_state)
        else {
            return Effects::none();
        };
        let mut messages = reader.detail().messages.iter();
        let Some(message) = messages.find(|message| message.id == message_id).cloned() else {
            return Effects::none();
        };
        match message.unsubscribe.clone() {
            Some(Unsubscribe::OneClick) => {
                if self.unsubscribing().is_none() {
                    self.session.unsubscribing = Some(Unsubscribing::Asked {
                        sender: message.sender.address,
                        message_id: message.id,
                    });
                }
            }
            // The page belongs to the sender, so it asks whatever Settings
            // say of links.
            Some(Unsubscribe::Page(page)) => {
                self.session.pending_link = PendingLink::parse(&page);
            }
            Some(Unsubscribe::Mail { to, subject, body }) => {
                return self.write_to_list(&message, &to, subject, &body);
            }
            Some(Unsubscribe::Done) | None => {}
        }
        Effects::none()
    }

    /// Writes the message that asks the list `message` came from to stop,
    /// from the address the list knows and unsigned, since a program reads
    /// it. The person sends it.
    fn write_to_list(
        &mut self,
        message: &MailMessage,
        to: &[String],
        subject: String,
        body: &str,
    ) -> Effects {
        // The list chose the words, so they pass what an email link's do.
        let Some(request) = Request::new(&to.join(","), subject, body) else {
            self.session.mailto_error = Some(MailtoError::Unreadable);
            return Effects::none();
        };
        let writing = self.compose.is_some();
        let opened = self.open_compose();
        if writing {
            return opened;
        }
        if let Some(address) = self.answer_sender(message) {
            self.choose_compose_sender(address);
        }
        self.change_compose(ComposeField::To, request.to());
        self.change_compose(ComposeField::Subject, request.subject().to_owned());
        self.change_compose(ComposeField::Body, request.body().to_owned());
        opened
    }

    /// Has Proton ask the list the person confirmed.
    pub(super) fn confirm_unsubscribe(&mut self) -> Effects {
        let (message_id, backend) = match (self.session.unsubscribing.take(), &self.backend) {
            (Some(Unsubscribing::Asked { message_id, .. }), Some(backend)) => {
                (message_id, backend.clone())
            }
            (kept, _) => {
                self.session.unsubscribing = kept;
                return Effects::none();
            }
        };
        self.session.unsubscribing = Some(Unsubscribing::Running(message_id.clone()));
        let epoch = self.session_epoch;
        Effects::perform(
            async move {
                let result = backend.unsubscribe(&message_id).await;
                (message_id, result)
            },
            move |(message_id, result)| Message::Unsubscribed(epoch, message_id, result),
        )
    }

    /// Drops the question, and says whether there was one.
    pub(super) fn cancel_unsubscribe(&mut self) -> bool {
        let asked = self.pending_unsubscribe().is_some();
        if asked {
            self.session.unsubscribing = None;
        }
        asked
    }

    /// Says what came of leaving the list of the message `message_id`.
    pub(super) fn finish_unsubscribe(
        &mut self,
        epoch: SessionEpoch,
        message_id: &str,
        result: Result<(), MailboxError>,
    ) {
        if !self.is_current_session(epoch) {
            return;
        }
        self.session.unsubscribing = None;
        if let Err(error) = result {
            if !self.end_session_if_expired(Some(error)) {
                self.session.notice = Some(Notice::NotUnsubscribed);
            }
            return;
        }
        if let Some(mailbox) = self.mailbox.as_mut() {
            mailbox.show_unsubscribed(message_id);
        }
        self.session.notice = Some(Notice::Unsubscribed);
    }
}
