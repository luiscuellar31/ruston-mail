//! The open account's labels of this device: read from the file core keeps
//! for the account, shown in the sidebar after Proton's, and given to
//! conversations without asking Proton for anything. The demo keeps its own
//! in memory.

use std::sync::{Arc, Mutex, PoisonError};

use ruston_core::local_labels::{self, Change, LocalLabels, LocalLabelsFile};

use super::{App, Effects, PlaceTask};
use crate::mail::{Folder, FolderError, LABEL_COLORS, MailboxError, PlaceLook};

/// The labels of this device as the session holds them, and what their file
/// has yet to take.
#[derive(Default)]
pub(super) struct Kept {
    pub(super) labels: LocalLabels,
    /// The account's file; none for the demo, whose labels stay in memory.
    file: Option<LocalLabelsFile>,
    /// The changes made here that the file has not taken, oldest first.
    unwritten: Arc<Mutex<Vec<Change>>>,
}

/// Has `file` take the changes waiting in `unwritten`, in their order, on
/// top of what it holds now: another program, such as the command line, may
/// have changed it since it was read.
fn write_changes(file: &LocalLabelsFile, unwritten: &Mutex<Vec<Change>>) {
    let waiting = || unwritten.lock().unwrap_or_else(PoisonError::into_inner);
    let mut taken = Vec::new();
    let written = file.update(|labels| {
        // Taken under the file's lock, so two writes keep the order.
        taken = std::mem::take(&mut *waiting());
        for change in &taken {
            // Refused only if the other program took the name meanwhile.
            let _ = labels.apply(change);
        }
    });
    if written.is_err() {
        // They wait for the next change to be written with it.
        waiting().splice(0..0, taken);
    }
}

impl App {
    /// The open account's labels of this device, and what carries them.
    pub fn local_labels(&self) -> &LocalLabels {
        &self.session.local.labels
    }

    /// Reads the labels the account now signed in kept on this device, which
    /// stayed in its file while it was signed out or another account used
    /// its profile.
    pub(super) fn open_local_labels(&mut self) {
        let file = self
            .local_label_files
            .as_deref()
            .zip(self.account.as_deref())
            .map(|(folder, account)| LocalLabelsFile::in_folder(folder, account));
        // Read here, not in the background: the sidebar lists them from its
        // first frame, before Proton's places arrive.
        let labels = file.as_ref().map(LocalLabelsFile::load).unwrap_or_default();
        self.session.local = Kept {
            labels,
            file,
            ..Kept::default()
        };
        self.show_local_labels();
    }

    /// Lists the labels of this device after the places Proton keeps, each
    /// in its color.
    pub(super) fn show_local_labels(&mut self) {
        let session = &mut self.session;
        let looks = &mut session.place_looks;
        session.folders.retain(|place| {
            if let (true, Some(id)) = (place.is_local(), place.custom_id()) {
                looks.remove(id);
            }
            !place.is_local()
        });
        for label in session.local.labels.labels() {
            let look = PlaceLook {
                depth: 0,
                color: Some(label.color),
            };
            session.place_looks.insert(label.id.clone(), look);
            session.folders.push(Folder::local(&label.id, &label.name));
        }
    }

    /// Makes `change` to the labels held here, and has the account's file
    /// take it off the interface's thread: what there is to run for that,
    /// or `None` when it changed nothing. The demo's stay in memory.
    fn change_local_labels(&mut self, change: Change) -> Result<Option<Effects>, &'static str> {
        let kept = &mut self.session.local;
        if !kept.labels.apply(&change)? {
            return Ok(None);
        }
        let Some(file) = kept.file.clone() else {
            return Ok(Some(Effects::none()));
        };
        let unwritten = Arc::clone(&kept.unwritten);
        unwritten
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(change);
        Ok(Some(Effects::background(async move {
            let _ = tokio::task::spawn_blocking(move || write_changes(&file, &unwritten)).await;
        })))
    }

    /// Does what the dialog of a label of this device says, at once: there
    /// is nobody to ask.
    pub(super) fn confirm_local_place(&mut self) -> Effects {
        let Some(dialog) = self.session.place_dialog.as_ref() else {
            return Effects::none();
        };
        let name = dialog.name.trim().to_owned();
        let id = |place: &Folder| place.custom_id().unwrap_or_default().to_owned();
        let change = match &dialog.task {
            PlaceTask::Make { .. } => local_labels::new_id().map(|id| Change::Make {
                id,
                name,
                color: dialog.color.unwrap_or(LABEL_COLORS[0].0),
            }),
            PlaceTask::Edit { place, .. } => Ok(Change::Edit {
                id: id(place),
                name: Some(name),
                color: dialog.color,
            }),
            PlaceTask::Delete { place, .. } => Ok(Change::Delete { id: id(place) }),
        };
        let done = match change {
            Ok(change) => self
                .change_local_labels(change)
                .map_err(|why| FolderError::Refused(why.to_owned())),
            Err(_) => Err(FolderError::Mailbox(MailboxError::Unavailable)),
        };
        match done {
            Err(why) => {
                if let Some(dialog) = self.session.place_dialog.as_mut() {
                    dialog.error = Some(why);
                }
                Effects::none()
            }
            Ok(keep) => {
                self.session.place_dialog = None;
                self.show_local_labels();
                Effects::batch([
                    keep.unwrap_or_else(Effects::none),
                    // The open label takes its new name, or gives way to
                    // the Inbox.
                    self.reconcile_open_folder(),
                ])
            }
        }
    }

    /// Gives the conversations of `rows` the label `label` of this device,
    /// or takes it from them. A message listed on its own stands for the
    /// conversation it is part of, since these labels mark conversations.
    pub(super) fn set_local_label(&mut self, rows: &[String], label: &Folder, on: bool) -> Effects {
        let (Some(mailbox), Some(id)) = (self.mailbox.as_ref(), label.custom_id()) else {
            return Effects::none();
        };
        let conversations: Vec<String> = rows
            .iter()
            .filter_map(|row| mailbox.row_conversation(mailbox.row(row)?))
            .map(str::to_owned)
            .collect();
        let change = Change::Set {
            id: id.to_owned(),
            conversations,
            on,
        };
        let Ok(Some(keep)) = self.change_local_labels(change) else {
            return Effects::none();
        };
        let Some(mailbox) = self.mailbox.as_mut() else {
            return keep;
        };
        // The label's own list is asked for again, now or when it next opens.
        if mailbox.folder() == label {
            mailbox.invalidate_listings();
            Effects::batch([keep, self.refresh_mailbox()])
        } else {
            mailbox.invalidate_cached_listings();
            keep
        }
    }
}
