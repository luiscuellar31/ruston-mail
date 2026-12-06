//! Deleting mail for good, from Trash or Spam only: the rows chosen, or all
//! of the folder. Nothing goes before the person confirms it, and nothing
//! brings it back after.

use super::{App, Effects, Message, SessionEpoch};
use crate::auto_delete::DeleteAfter;
use crate::mail::{Folder, MailAction, MailBackend, MailboxError};

/// Mail waiting for the person to confirm it goes for good.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Deletion {
    /// These rows of the folder listed.
    Rows(Vec<String>),
    /// Everything in this folder.
    Folder(Folder),
    /// What stays this long in the open account's Trash and Spam, from now
    /// on.
    Automatic(DeleteAfter),
}

/// Emptying a folder: on its way to Proton, or refused by it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Emptying {
    Running(Folder),
    Failed(Folder, MailboxError),
}

impl App {
    /// What waits for the person to confirm it is deleted for good, if
    /// anything.
    pub fn pending_deletion(&self) -> Option<&Deletion> {
        self.session.pending_deletion.as_ref()
    }

    /// Where emptying a folder stands, if one was asked for.
    pub fn emptying(&self) -> Option<&Emptying> {
        self.session.emptying.as_ref()
    }

    /// Asks the person before `rows` are deleted for good, while the list
    /// shows Trash or Spam and takes actions.
    pub(super) fn ask_to_delete(&mut self, rows: Vec<String>) {
        if !rows.is_empty() && self.deletes_now() {
            self.session.pending_deletion = Some(Deletion::Rows(rows));
        }
    }

    /// Asks the person before the folder listed is emptied, as
    /// [`Self::ask_to_delete`] does.
    pub(super) fn ask_to_empty(&mut self) {
        let folder = self
            .mailbox
            .as_ref()
            .map(|mailbox| mailbox.folder().clone());
        if let Some(folder) = folder.filter(|_| self.deletes_now()) {
            self.session.pending_deletion = Some(Deletion::Folder(folder));
        }
    }

    /// Deletes what the person confirmed, if the list still shows where it
    /// was asked for, or lets mail go on its own from now on.
    pub(super) fn confirm_deletion(&mut self) -> Effects {
        let Some(deletion) = self.session.pending_deletion.take() else {
            return Effects::none();
        };
        match deletion {
            Deletion::Automatic(after) => self.choose_delete_after(Some(after)),
            _ if !self.deletes_now() => Effects::none(),
            Deletion::Rows(rows) => self.apply_to_rows(rows, MailAction::DeleteForever),
            Deletion::Folder(folder) => self.empty_folder(folder),
        }
    }

    pub(super) fn cancel_deletion(&mut self) {
        self.session.pending_deletion = None;
    }

    /// Whether mail can be deleted for good now: the list shows Trash or
    /// Spam, not search results, and is not loading.
    fn deletes_now(&self) -> bool {
        self.mailbox
            .as_ref()
            .is_some_and(|mailbox| mailbox.deletes_for_good() && mailbox.takes_actions())
    }

    fn empty_folder(&mut self, folder: Folder) -> Effects {
        if matches!(self.session.emptying, Some(Emptying::Running(_))) {
            return Effects::none();
        }
        match self.backend.clone() {
            Some(MailBackend::Demo(service)) => {
                service.empty(&folder);
                self.session.emptying = None;
                match self.apply_demo_snapshot(&service) {
                    Some(next) => self.select_conversation(next),
                    None => Effects::none(),
                }
            }
            Some(MailBackend::Proton(service)) => {
                self.session.emptying = Some(Emptying::Running(folder.clone()));
                let epoch = self.session_epoch;
                Effects::perform(
                    async move {
                        let result = service.empty_folder(&folder).await;
                        (folder, result)
                    },
                    move |(folder, result)| Message::FolderEmptied(epoch, folder, result),
                )
            }
            None => Effects::none(),
        }
    }

    /// Shows what Proton made of emptying `folder`: the list again, without
    /// what it held, or why it was refused.
    pub(super) fn finish_emptying(
        &mut self,
        epoch: SessionEpoch,
        folder: Folder,
        result: Result<(), MailboxError>,
    ) -> Effects {
        if !self.is_current_session(epoch) {
            return Effects::none();
        }
        if let Err(error) = result {
            if self.end_session_if_expired(Some(error)) {
                return Effects::none();
            }
            self.session.emptying = Some(Emptying::Failed(folder, error));
            return Effects::none();
        }
        self.session.emptying = None;
        let listed = self
            .mailbox
            .as_ref()
            .is_some_and(|mailbox| mailbox.folder() == &folder);
        if listed {
            self.refresh_mailbox()
        } else {
            self.reload_counts()
        }
    }
}
