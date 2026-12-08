//! Making a folder of the account's own: from the sidebar, or on the way to
//! moving mail into it. Proton makes it, and it shows once Proton has.

use super::{App, Effects, Message, SessionEpoch};
use crate::mail::{Folder, FolderError, MailAction, MailBackend};

/// The mail a new folder is made for, which goes into it once it is there.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NewFolderFor {
    /// None: the folder alone, as the sidebar asks for it.
    Itself,
    /// The rows the reader's toolbar acts on.
    RowsActedOn,
    /// This row of the list.
    Row(String),
}

/// A folder being named, and then made.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewFolder {
    pub name: String,
    /// The rows that go into it once it is made.
    rows: Vec<String>,
    /// Whether it is on its way to Proton.
    pub creating: bool,
    /// Why the last try made none.
    pub error: Option<FolderError>,
}

impl NewFolder {
    /// How many rows go into it once it is made.
    pub fn moving(&self) -> usize {
        self.rows.len()
    }

    /// Whether it has a name to be made with, and is not being made.
    pub fn can_create(&self) -> bool {
        !self.creating && !self.name.trim().is_empty()
    }
}

impl App {
    /// The folder being named or made, if any.
    pub fn new_folder(&self) -> Option<&NewFolder> {
        self.session.new_folder.as_ref()
    }

    /// Asks for the name of a folder to make. One made for mail is asked
    /// for only while that mail can be moved.
    pub(super) fn name_new_folder(&mut self, made_for: NewFolderFor) {
        let Some(mailbox) = self.mailbox.as_ref() else {
            return;
        };
        let for_mail = made_for != NewFolderFor::Itself;
        if for_mail && !mailbox.takes_actions() {
            return;
        }
        let rows = match made_for {
            NewFolderFor::Itself => Vec::new(),
            NewFolderFor::RowsActedOn => mailbox.rows_acted_on(),
            NewFolderFor::Row(row) => vec![row],
        };
        if for_mail && rows.is_empty() {
            return;
        }
        self.session.new_folder = Some(NewFolder {
            name: String::new(),
            rows,
            creating: false,
            error: None,
        });
    }

    /// Keeps the name as it is typed. A new name is a new try.
    pub(super) fn rename_new_folder(&mut self, name: String) {
        if let Some(folder) = self.session.new_folder.as_mut()
            && !folder.creating
        {
            folder.name = name;
            folder.error = None;
        }
    }

    /// Drops the folder being named. One on its way to Proton stays until
    /// Proton answers.
    pub(super) fn cancel_new_folder(&mut self) {
        if self.new_folder().is_some_and(|folder| !folder.creating) {
            self.session.new_folder = None;
        }
    }

    /// Asks Proton for the folder as it is named.
    pub(super) fn create_folder(&mut self) -> Effects {
        let Some(folder) = self
            .session
            .new_folder
            .as_mut()
            .filter(|folder| folder.can_create())
        else {
            return Effects::none();
        };
        let Some(backend) = self.backend.clone() else {
            return Effects::none();
        };
        folder.creating = true;
        folder.error = None;
        let name = folder.name.trim().to_owned();
        let epoch = self.session_epoch;
        match backend {
            MailBackend::Demo(service) => {
                self.finish_new_folder(epoch, service.create_folder(&name))
            }
            backend @ MailBackend::Proton(_) => Effects::perform(
                async move { backend.create_folder(&name).await },
                move |result| Message::FolderCreated(epoch, result),
            ),
        }
    }

    /// Shows what Proton made of the folder: the folder, in the sidebar and
    /// with the mail it was made for on its way into it, or why there is
    /// none, beside its name.
    pub(super) fn finish_new_folder(
        &mut self,
        epoch: SessionEpoch,
        result: Result<Folder, FolderError>,
    ) -> Effects {
        if !self.is_current_session(epoch) {
            return Effects::none();
        }
        let folder = match result {
            Ok(folder) => folder,
            Err(error) => {
                let lost = match &error {
                    FolderError::Mailbox(lost) => Some(*lost),
                    FolderError::Refused(_) => None,
                };
                if self.end_session_if_expired(lost) {
                    return Effects::none();
                }
                self.fail_new_folder(error);
                // An answer that never arrived can be from a folder made.
                return match lost {
                    Some(_) => self.fetch_folders(),
                    None => Effects::none(),
                };
            }
        };
        let rows = self
            .session
            .new_folder
            .take()
            .map(|folder| folder.rows)
            .unwrap_or_default();
        // It shows at once; the list asked for next says where it goes
        // among the others.
        if !self.session.folders.contains(&folder) {
            self.session.folders.push(folder.clone());
        }
        Effects::batch([
            self.fetch_folders(),
            self.apply_to_rows(rows, MailAction::MoveTo(folder)),
        ])
    }

    fn fail_new_folder(&mut self, error: FolderError) {
        if let Some(folder) = self.session.new_folder.as_mut() {
            folder.creating = false;
            folder.error = Some(error);
        }
    }
}
