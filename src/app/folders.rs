//! The folders and labels of the account's own: making one, from the sidebar
//! or on the way to moving mail into it, and renaming, recoloring or
//! deleting one. Proton does each, and the sidebar shows it once Proton has.

use std::ops::Range;

use super::{App, Effects, Message, SessionEpoch};
use crate::mail::{
    CustomKind, FOLDER_LEVELS, Folder, FolderError, LABEL_COLORS, MailAction, MailBackend,
    PlaceLook,
};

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

/// What is asked of a place of the account's own.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PlaceTask {
    /// Making a folder or a label: inside a folder or at the top, with the
    /// rows that go into it once it is made.
    Make {
        kind: CustomKind,
        inside: Option<Folder>,
        rows: Vec<String>,
    },
    /// Giving it another name, and a label another color than this one.
    Edit {
        place: Folder,
        color: Option<[u8; 3]>,
    },
    /// Deleting it, and the folders inside it, which are this many.
    Delete { place: Folder, inside: usize },
}

/// A place of the account's own being named, recolored or deleted, as its
/// dialog shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlaceDialog {
    pub task: PlaceTask,
    pub name: String,
    /// A label's color. A folder has none to choose.
    pub color: Option<[u8; 3]>,
    /// Whether it is on its way to Proton.
    pub busy: bool,
    /// Why the last try changed nothing.
    pub error: Option<FolderError>,
}

impl PlaceDialog {
    /// Whether it is about a folder or a label.
    pub fn kind(&self) -> CustomKind {
        match &self.task {
            PlaceTask::Make { kind, .. } => *kind,
            PlaceTask::Edit { place, .. } | PlaceTask::Delete { place, .. } => {
                place.kind().unwrap_or(CustomKind::Folder)
            }
        }
    }

    /// How many rows go into the place once it is made.
    pub fn moving(&self) -> usize {
        match &self.task {
            PlaceTask::Make { rows, .. } => rows.len(),
            PlaceTask::Edit { .. } | PlaceTask::Delete { .. } => 0,
        }
    }

    /// Whether there is something to ask Proton for: a name to make it with,
    /// a name or a color it does not have yet, or its deletion.
    pub fn can_confirm(&self) -> bool {
        let name = self.name.trim();
        !self.busy
            && match &self.task {
                PlaceTask::Make { .. } => !name.is_empty(),
                PlaceTask::Edit { place, color } => {
                    !name.is_empty() && (name != place.name() || self.color != *color)
                }
                PlaceTask::Delete { .. } => true,
            }
    }
}

impl App {
    /// The place being named, recolored or deleted, if any.
    pub fn place_dialog(&self) -> Option<&PlaceDialog> {
        self.session.place_dialog.as_ref()
    }

    /// Whether a folder can be made inside `folder`: one of the account's
    /// own with room under it for another level.
    pub fn takes_folder_inside(&self, folder: &Folder) -> bool {
        folder.kind() == Some(CustomKind::Folder)
            && self.place_look(folder).depth + 1 < FOLDER_LEVELS
    }

    /// Where `place` is among the account's own, with the folders inside it,
    /// which the list has right after it.
    fn with_what_is_inside(&self, place: &Folder) -> Option<Range<usize>> {
        let places = &self.session.folders;
        let at = places.iter().position(|listed| listed == place)?;
        let depth = self.place_look(place).depth;
        let inside = places[at + 1..]
            .iter()
            .take_while(|listed| {
                listed.kind() == Some(CustomKind::Folder) && self.place_look(listed).depth > depth
            })
            .count();
        Some(at..at + 1 + inside)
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
        self.ask_of_place(
            PlaceTask::Make {
                kind: CustomKind::Folder,
                inside: None,
                rows,
            },
            String::new(),
            None,
        );
    }

    /// Asks for the name of a folder to make inside `folder`.
    pub(super) fn name_new_folder_inside(&mut self, folder: Folder) {
        if self.takes_folder_inside(&folder) && self.session.folders.contains(&folder) {
            self.ask_of_place(
                PlaceTask::Make {
                    kind: CustomKind::Folder,
                    inside: Some(folder),
                    rows: Vec::new(),
                },
                String::new(),
                None,
            );
        }
    }

    /// Asks for the name and the color of a label to make: one of Proton's,
    /// or one this device keeps, as `kind` says.
    pub(super) fn name_new_label(&mut self, kind: CustomKind) {
        self.ask_of_place(
            PlaceTask::Make {
                kind,
                inside: None,
                rows: Vec::new(),
            },
            String::new(),
            Some(LABEL_COLORS[0].0),
        );
    }

    /// Asks for another name for `place`, and another color for a label.
    pub(super) fn edit_place(&mut self, place: Folder) {
        if !self.session.folders.contains(&place) {
            return;
        }
        let color = (place.kind() != Some(CustomKind::Folder))
            .then(|| self.place_look(&place).color)
            .flatten();
        let name = place.name().to_owned();
        self.ask_of_place(PlaceTask::Edit { place, color }, name, color);
    }

    /// Asks whether to delete `place`.
    pub(super) fn ask_to_delete_place(&mut self, place: Folder) {
        let Some(all) = self.with_what_is_inside(&place) else {
            return;
        };
        let name = place.name().to_owned();
        let inside = all.len() - 1;
        self.ask_of_place(PlaceTask::Delete { place, inside }, name, None);
    }

    /// Opens the dialog of `task`, while a mailbox is open and no other
    /// place waits for Proton.
    fn ask_of_place(&mut self, task: PlaceTask, name: String, color: Option<[u8; 3]>) {
        if self.mailbox.is_none() || self.place_dialog().is_some_and(|dialog| dialog.busy) {
            return;
        }
        self.session.place_dialog = Some(PlaceDialog {
            task,
            name,
            color,
            busy: false,
            error: None,
        });
    }

    /// Keeps the name as it is typed. A new name is a new try.
    pub(super) fn name_place(&mut self, name: String) {
        if let Some(dialog) = self.session.place_dialog.as_mut()
            && !dialog.busy
        {
            dialog.name = name;
            dialog.error = None;
        }
    }

    /// Keeps the color chosen for a label.
    pub(super) fn color_place(&mut self, color: [u8; 3]) {
        if let Some(dialog) = self.session.place_dialog.as_mut()
            && !dialog.busy
            && dialog.kind() != CustomKind::Folder
        {
            dialog.color = Some(color);
            dialog.error = None;
        }
    }

    /// Closes the dialog. One on its way to Proton stays until Proton
    /// answers.
    pub(super) fn cancel_place(&mut self) {
        if self.place_dialog().is_some_and(|dialog| !dialog.busy) {
            self.session.place_dialog = None;
        }
    }

    /// Asks Proton for what the dialog says, unless it is about a label of
    /// this device, which is the app's own to change.
    pub(super) fn confirm_place(&mut self) -> Effects {
        let Some(dialog) = self
            .session
            .place_dialog
            .as_mut()
            .filter(|dialog| dialog.can_confirm())
        else {
            return Effects::none();
        };
        if dialog.kind() == CustomKind::Local {
            return self.confirm_local_place();
        }
        let Some(backend) = self.backend.clone() else {
            return Effects::none();
        };
        dialog.busy = true;
        dialog.error = None;
        let task = dialog.task.clone();
        let name = dialog.name.trim().to_owned();
        // A color a label already has is not sent again.
        let color = match &task {
            PlaceTask::Edit { color: had, .. } => dialog.color.filter(|color| Some(*color) != *had),
            PlaceTask::Make { .. } | PlaceTask::Delete { .. } => dialog.color,
        };
        let epoch = self.session_epoch;
        match backend {
            MailBackend::Demo(service) => {
                let done = match &task {
                    PlaceTask::Make { kind, inside, .. } => {
                        service.create_place(*kind, &name, color, inside.as_ref())
                    }
                    PlaceTask::Edit { place, .. } => service.edit_place(place, &name, color),
                    PlaceTask::Delete { place, .. } => service.delete_place(place),
                };
                self.finish_place(epoch, done)
            }
            backend @ MailBackend::Proton(_) => Effects::perform(
                async move {
                    match &task {
                        PlaceTask::Make { kind, inside, .. } => {
                            backend
                                .create_place(*kind, &name, color, inside.as_ref())
                                .await
                        }
                        PlaceTask::Edit { place, .. } => {
                            backend.edit_place(place, &name, color).await
                        }
                        PlaceTask::Delete { place, .. } => backend.delete_place(place).await,
                    }
                },
                move |result| Message::PlaceDone(epoch, result),
            ),
        }
    }

    /// Shows what Proton made of the dialog's task: the place as it is now,
    /// in the sidebar, with the mail it was made for on its way into it, or
    /// gone from there; or why nothing changed, in the dialog.
    pub(super) fn finish_place(
        &mut self,
        epoch: SessionEpoch,
        result: Result<Folder, FolderError>,
    ) -> Effects {
        if !self.is_current_session(epoch) {
            return Effects::none();
        }
        let place = match result {
            Ok(place) => place,
            Err(error) => {
                let lost = match &error {
                    FolderError::Mailbox(lost) => Some(*lost),
                    FolderError::Refused(_) => None,
                };
                if self.end_session_if_expired(lost) {
                    return Effects::none();
                }
                if let Some(dialog) = self.session.place_dialog.as_mut() {
                    dialog.busy = false;
                    dialog.error = Some(error);
                }
                // An answer that never arrived can be from a change made.
                return match lost {
                    Some(_) => self.fetch_folders(),
                    None => Effects::none(),
                };
            }
        };
        let Some(dialog) = self.session.place_dialog.take() else {
            return self.fetch_folders();
        };
        // The sidebar shows it at once; the list asked for next says the
        // rest, as where a new place goes among the others.
        let rows = match dialog.task {
            PlaceTask::Make { inside, rows, .. } => {
                self.show_new_place(&place, inside.as_ref(), dialog.color);
                rows
            }
            PlaceTask::Edit { place: before, .. } => {
                let places = &mut self.session.folders;
                if let Some(listed) = places.iter_mut().find(|listed| **listed == before) {
                    *listed = place.clone();
                }
                if let (Some(id), Some(color)) = (place.custom_id(), dialog.color) {
                    let look = self.session.place_looks.entry(id.to_owned()).or_default();
                    look.color = Some(color);
                }
                Vec::new()
            }
            PlaceTask::Delete { .. } => {
                if let Some(gone) = self.with_what_is_inside(&place) {
                    for place in self.session.folders.drain(gone) {
                        if let Some(id) = place.custom_id() {
                            self.session.place_looks.remove(id);
                        }
                    }
                }
                Vec::new()
            }
        };
        Effects::batch([
            // The open folder takes its new name, or gives way to the Inbox.
            self.reconcile_open_folder(),
            self.fetch_folders(),
            self.apply_to_rows(rows, MailAction::MoveTo(place)),
        ])
    }

    /// Lists `place`, just made: a folder inside another after what that one
    /// holds, a step deeper; any other folder after the folders, which come
    /// before the labels; and a label after Proton's others, before those of
    /// this device.
    fn show_new_place(&mut self, place: &Folder, inside: Option<&Folder>, color: Option<[u8; 3]>) {
        let places = &self.session.folders;
        if places.contains(place) {
            return;
        }
        let under = inside.and_then(|parent| {
            let end = self.with_what_is_inside(parent)?.end;
            Some((end, self.place_look(parent).depth + 1))
        });
        let is_folder = |listed: &Folder| listed.kind() == Some(CustomKind::Folder);
        let after_its_kind = match place.kind() {
            Some(CustomKind::Folder) => places.iter().position(|listed| !is_folder(listed)),
            _ => places.iter().position(Folder::is_local),
        };
        let (at, depth) = under.unwrap_or((after_its_kind.unwrap_or(places.len()), 0));
        self.session.folders.insert(at, place.clone());
        if let Some(id) = place.custom_id() {
            let look = PlaceLook { depth, color };
            self.session.place_looks.insert(id.to_owned(), look);
        }
    }
}
