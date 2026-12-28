//! Labels kept on this device alone: their names, their colors and the IDs
//! of the conversations that carry them, in a file for each account. Proton
//! never hears of them, so no other device or app shows them, and they take
//! none of the labels a plan allows.
//!
//! The file is named after the account, not the profile it signs in under,
//! and signing out leaves it: the labels come back with the account, and
//! only with it. Each program changes it under a lock, reading it first, so
//! the desktop app and the command line do not undo each other's changes.

use std::fs::File;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::error::{Error, Result};

/// Why a label was not made or renamed.
pub const NAME_TAKEN: &str = "A label on this device already has this name";

/// One label and the conversations that carry it, the last one given it
/// last.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LocalLabel {
    /// What names it for good, whatever it is called.
    pub id: String,
    /// What it is called.
    pub name: String,
    /// Its color: red, green and blue.
    pub color: [u8; 3],
    /// The IDs of the conversations that carry it.
    #[serde(default)]
    pub conversations: Vec<String>,
}

/// One change to an account's labels, which the file takes as memory does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Change {
    /// Makes a label under `id`, which [`new_id`] gives.
    Make {
        /// The ID of the label to be.
        id: String,
        /// Its name, taken without the spaces around it.
        name: String,
        /// Its color.
        color: [u8; 3],
    },
    /// Gives the label `id` another name, another color, or both.
    Edit {
        /// The label.
        id: String,
        /// Its new name, when it takes one.
        name: Option<String>,
        /// Its new color, when it takes one.
        color: Option<[u8; 3]>,
    },
    /// Deletes the label `id`, which comes off every conversation.
    Delete {
        /// The label.
        id: String,
    },
    /// Gives `conversations` the label `id`, or takes it from them.
    Set {
        /// The label.
        id: String,
        /// The IDs of the conversations.
        conversations: Vec<String>,
        /// Whether they are to carry it.
        on: bool,
    },
}

/// An ID for a label to be made under, which no other label has: chosen at
/// random, so two programs making labels at once do not give the same one.
pub fn new_id() -> Result<String> {
    let mut random = [0_u8; 8];
    getrandom::fill(&mut random).map_err(|error| Error::Other(format!("label ID: {error}")))?;
    Ok(format!("local-{:016x}", u64::from_be_bytes(random)))
}

/// The labels one account keeps on this device, in the order they were made.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LocalLabels {
    #[serde(default)]
    labels: Vec<LocalLabel>,
}

impl LocalLabels {
    /// Every label, in the order they were made.
    pub fn labels(&self) -> &[LocalLabel] {
        &self.labels
    }

    /// The label `reference` names: by its ID, or else by its name,
    /// whatever its case.
    pub fn find(&self, reference: &str) -> Option<&LocalLabel> {
        let named = || {
            let name = reference.trim().to_lowercase();
            self.labels
                .iter()
                .find(|label| label.name.to_lowercase() == name)
        };
        self.labels
            .iter()
            .find(|label| label.id == reference)
            .or_else(named)
    }

    /// Makes `change`: whether anything is different after it. A name
    /// another label has, whatever its case, is refused with
    /// [`NAME_TAKEN`]; a change to a label that is not there changes
    /// nothing.
    pub fn apply(&mut self, change: &Change) -> std::result::Result<bool, &'static str> {
        match change {
            Change::Make { id, name, color } => {
                let name = self.free_name(name, None)?;
                if self.labels.iter().any(|label| &label.id == id) {
                    return Ok(false);
                }
                self.labels.push(LocalLabel {
                    id: id.clone(),
                    name,
                    color: *color,
                    conversations: Vec::new(),
                });
                Ok(true)
            }
            Change::Edit { id, name, color } => {
                let name = match name {
                    Some(name) => Some(self.free_name(name, Some(id))?),
                    None => None,
                };
                let Some(label) = self.label_mut(id) else {
                    return Ok(false);
                };
                let before = label.clone();
                label.name = name.unwrap_or(before.name.clone());
                label.color = color.unwrap_or(label.color);
                Ok(*label != before)
            }
            Change::Delete { id } => {
                let before = self.labels.len();
                self.labels.retain(|label| &label.id != id);
                Ok(self.labels.len() != before)
            }
            Change::Set {
                id,
                conversations,
                on,
            } => {
                let Some(label) = self.label_mut(id) else {
                    return Ok(false);
                };
                let before = label.conversations.len();
                for conversation in conversations {
                    let carried = label.conversations.contains(conversation);
                    if *on && !carried {
                        label.conversations.push(conversation.clone());
                    } else if !*on && carried {
                        label.conversations.retain(|known| known != conversation);
                    }
                }
                Ok(label.conversations.len() != before)
            }
        }
    }

    /// The IDs of the labels `conversation` carries.
    pub fn carried_by<'a>(&'a self, conversation: &'a str) -> impl Iterator<Item = &'a str> {
        self.labels
            .iter()
            .filter(move |label| {
                label
                    .conversations
                    .iter()
                    .any(|known| known == conversation)
            })
            .map(|label| label.id.as_str())
    }

    /// The conversations that carry the label `id`; none for no such label.
    pub fn conversations(&self, id: &str) -> &[String] {
        self.labels
            .iter()
            .find(|label| label.id == id)
            .map_or(&[], |label| &label.conversations)
    }

    fn label_mut(&mut self, id: &str) -> Option<&mut LocalLabel> {
        self.labels.iter_mut().find(|label| label.id == id)
    }

    /// `name` without the spaces around it, unless a label other than `but`
    /// has it.
    fn free_name(
        &self,
        name: &str,
        but: Option<&str>,
    ) -> std::result::Result<String, &'static str> {
        let name = name.trim();
        let taken = self.labels.iter().any(|label| {
            Some(label.id.as_str()) != but && label.name.to_lowercase() == name.to_lowercase()
        });
        if taken {
            Err(NAME_TAKEN)
        } else {
            Ok(name.to_owned())
        }
    }
}

/// The folder that holds every account's labels of this device, beside the
/// saved sessions.
pub fn system_folder() -> Result<PathBuf> {
    directories::ProjectDirs::from("", "", crate::STORAGE_NAME)
        .map(|folders| folders.config_dir().join("local-labels"))
        .ok_or_else(|| Error::Other("cannot resolve config dir".into()))
}

/// The file that keeps one account's labels of this device.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocalLabelsFile {
    path: PathBuf,
}

impl LocalLabelsFile {
    /// The file of the account `user_id` where this system keeps them.
    pub fn of_account(user_id: &str) -> Result<Self> {
        Ok(Self::in_folder(&system_folder()?, user_id))
    }

    /// The file of the account `user_id` in `folder` instead, as tests keep
    /// it. Its name is a digest of the ID: fixed in size, with nothing a
    /// file system reads as a path or tells apart by case alone.
    pub fn in_folder(folder: &Path, user_id: &str) -> Self {
        let digest = Sha256::digest(user_id.as_bytes());
        Self {
            path: folder.join(format!("{digest:x}.json")),
        }
    }

    /// The labels the file keeps, to show them: none when there is no file,
    /// or when it cannot be read now.
    pub fn load(&self) -> LocalLabels {
        self.read().unwrap_or_default()
    }

    /// The labels the file keeps: none when there is no file. What does not
    /// read as labels, such as a file a later version wrote, is set aside
    /// under another name rather than written over by the next change.
    fn read(&self) -> io::Result<LocalLabels> {
        let bytes = match std::fs::read(&self.path) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                return Ok(LocalLabels::default());
            }
            Err(error) => return Err(error),
        };
        match serde_json::from_slice(&bytes) {
            Ok(labels) => Ok(labels),
            Err(_) => {
                std::fs::rename(&self.path, self.path.with_extension("json.unreadable"))?;
                Ok(LocalLabels::default())
            }
        }
    }

    /// Changes the labels as the file has them now, under its lock, and
    /// keeps the result: what another program changed since they were last
    /// read stays. Gives back what `change` answers. A file that is there
    /// but cannot be read is left as it is, and `change` is not called.
    pub fn update<T>(&self, change: impl FnOnce(&mut LocalLabels) -> T) -> io::Result<T> {
        if let Some(folder) = self.path.parent() {
            create_private_folder(folder)?;
        }
        let lock = File::options()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(self.path.with_extension("lock"))?;
        lock.lock()?;
        let before = self.read()?;
        let mut labels = before.clone();
        let answer = change(&mut labels);
        if labels != before {
            self.write(&labels)?;
        }
        Ok(answer)
    }

    /// Replaces the file in one rename, so a write that fails part way
    /// leaves the labels before it whole. The caller holds the lock.
    fn write(&self, labels: &LocalLabels) -> io::Result<()> {
        let text = serde_json::to_vec_pretty(labels).map_err(io::Error::other)?;
        let temporary = self.path.with_extension("json.tmp");
        // What an interrupted write left behind.
        let _ = std::fs::remove_file(&temporary);
        let written = crate::private_file::create_private(&temporary)
            .and_then(|mut file| {
                file.write_all(&text)?;
                file.sync_all()
            })
            .and_then(|()| std::fs::rename(&temporary, &self.path));
        if written.is_err() {
            let _ = std::fs::remove_file(&temporary);
        }
        written
    }
}

/// Creates `folder`, which only its owner can list where the system has
/// such a mode.
fn create_private_folder(folder: &Path) -> io::Result<()> {
    std::fs::create_dir_all(folder)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(folder, std::fs::Permissions::from_mode(0o700))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicU32, Ordering};

    use super::*;

    const TEAL: [u8; 3] = [0x1d, 0xa5, 0x83];
    const RED: [u8; 3] = [0xc4, 0x48, 0x00];

    fn make(labels: &mut LocalLabels, name: &str) -> std::result::Result<String, &'static str> {
        let id = new_id().unwrap();
        let change = Change::Make {
            id: id.clone(),
            name: name.to_owned(),
            color: TEAL,
        };
        labels.apply(&change).map(|_| id)
    }

    fn set(labels: &mut LocalLabels, id: &str, conversations: &[&str], on: bool) -> bool {
        let change = Change::Set {
            id: id.to_owned(),
            conversations: conversations.iter().map(|id| (*id).to_owned()).collect(),
            on,
        };
        labels.apply(&change).unwrap()
    }

    fn scratch_folder(label: &str) -> PathBuf {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        std::env::temp_dir().join(format!(
            "ruston-local-labels-{label}-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ))
    }

    #[test]
    fn a_label_is_made_once_under_its_id_and_found_by_id_or_name() {
        let mut labels = LocalLabels::default();
        let bills = make(&mut labels, " Bills ").unwrap();
        let trips = make(&mut labels, "Trips").unwrap();
        assert_ne!(bills, trips);
        assert_eq!(labels.find(&bills).unwrap().name, "Bills", "spaces go");
        assert_eq!(labels.find("bILLS").unwrap().id, bills);
        assert!(labels.find("Receipts").is_none());

        // Made again under the same ID, as the file may be asked twice.
        let again = Change::Make {
            id: trips.clone(),
            name: "Holidays".into(),
            color: RED,
        };
        assert_eq!(labels.apply(&again), Ok(false));
        assert_eq!(labels.labels().len(), 2);
    }

    #[test]
    fn a_name_another_label_has_is_refused_whatever_its_case() {
        let mut labels = LocalLabels::default();
        let bills = make(&mut labels, "Bills").unwrap();
        let trips = make(&mut labels, "Trips").unwrap();
        assert_eq!(make(&mut labels, "bills"), Err(NAME_TAKEN));

        let rename = |id: &str, name: &str| Change::Edit {
            id: id.to_owned(),
            name: Some(name.to_owned()),
            color: None,
        };
        assert_eq!(labels.apply(&rename(&trips, "BILLS")), Err(NAME_TAKEN));
        // Its own name in another case is no one else's.
        assert_eq!(labels.apply(&rename(&bills, "BILLS")), Ok(true));
        // A color alone leaves the name, and no such label changes nothing.
        let recolor = Change::Edit {
            id: bills.clone(),
            name: None,
            color: Some(RED),
        };
        assert_eq!(labels.apply(&recolor), Ok(true));
        assert_eq!(labels.apply(&recolor), Ok(false));
        let bills = labels.find(&bills).unwrap();
        assert_eq!((bills.name.as_str(), bills.color), ("BILLS", RED));
        assert_eq!(labels.apply(&rename("local-none", "Other")), Ok(false));
    }

    #[test]
    fn a_conversation_carries_the_labels_it_was_given_until_they_go() {
        let mut labels = LocalLabels::default();
        let bills = make(&mut labels, "Bills").unwrap();
        let trips = make(&mut labels, "Trips").unwrap();
        assert!(set(&mut labels, &bills, &["c1", "c2"], true));
        assert!(!set(&mut labels, &bills, &["c1"], true), "given once");
        assert!(set(&mut labels, &trips, &["c1"], true));
        assert!(!set(&mut labels, "local-none", &["c1"], true));

        assert_eq!(labels.conversations(&bills), ["c1", "c2"]);
        let carried: Vec<&str> = labels.carried_by("c1").collect();
        assert_eq!(carried, [bills.as_str(), trips.as_str()]);

        assert!(set(&mut labels, &bills, &["c1", "c9"], false));
        assert_eq!(labels.conversations(&bills), ["c2"]);
        let delete = Change::Delete { id: trips.clone() };
        assert_eq!(labels.apply(&delete), Ok(true));
        assert_eq!(labels.apply(&delete), Ok(false));
        assert_eq!(labels.carried_by("c1").count(), 0);
    }

    #[test]
    fn each_account_has_its_own_file_which_keeps_what_every_program_changed() {
        let folder = scratch_folder("file");
        let file = LocalLabelsFile::in_folder(&folder, "user-one==");
        assert_eq!(file.load(), LocalLabels::default());
        assert!(!folder.exists(), "reading makes nothing");

        // Two programs that each read the file before the other changed it.
        let bills = file
            .update(|labels| make(labels, "Bills"))
            .unwrap()
            .unwrap();
        let trips = file
            .update(|labels| make(labels, "Trips"))
            .unwrap()
            .unwrap();
        file.update(|labels| set(labels, &bills, &["c1"], true))
            .unwrap();
        let kept = file.load();
        assert_eq!(kept.find("Bills").unwrap().conversations, ["c1"]);
        assert_eq!(kept.find("Trips").unwrap().id, trips);
        // A refusal is the caller's to read, and nothing is written for it.
        assert_eq!(
            file.update(|labels| make(labels, "bills")).unwrap(),
            Err(NAME_TAKEN)
        );
        assert_eq!(file.load(), kept);

        // Another account, and the same one under another case of its ID.
        let other = LocalLabelsFile::in_folder(&folder, "user-two==");
        assert_eq!(other.load(), LocalLabels::default());
        assert_ne!(file, LocalLabelsFile::in_folder(&folder, "USER-ONE=="));
        let name = file.path.file_name().unwrap().to_str().unwrap();
        assert_eq!(name.len(), 64 + ".json".len());
        assert!(!name.contains("user"));

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = |path: &Path| std::fs::metadata(path).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode(&folder), 0o700);
            assert_eq!(mode(&file.path), 0o600);
        }
        let _ = std::fs::remove_dir_all(folder);
    }

    #[cfg(unix)]
    #[test]
    fn a_file_that_cannot_be_read_now_keeps_its_labels_through_a_change() {
        use std::os::unix::fs::PermissionsExt;
        let folder = scratch_folder("locked");
        let file = LocalLabelsFile::in_folder(&folder, "user-one==");
        file.update(|labels| make(labels, "Bills"))
            .unwrap()
            .unwrap();
        let allow = |mode| {
            std::fs::set_permissions(&file.path, std::fs::Permissions::from_mode(mode)).unwrap();
        };

        allow(0o000);
        let refused = file.update(|labels| make(labels, "Trips"));
        assert_eq!(refused.unwrap_err().kind(), io::ErrorKind::PermissionDenied);
        allow(0o600);

        assert!(file.load().find("Bills").is_some());
        let _ = std::fs::remove_dir_all(folder);
    }

    #[test]
    fn a_file_that_does_not_read_as_labels_is_set_aside_not_written_over() {
        let folder = scratch_folder("unreadable");
        std::fs::create_dir_all(&folder).unwrap();
        let file = LocalLabelsFile::in_folder(&folder, "user-one==");
        std::fs::write(&file.path, b"{ \"labels\": 7 }").unwrap();

        assert_eq!(file.load(), LocalLabels::default());
        let aside = file.path.with_extension("json.unreadable");
        assert_eq!(std::fs::read(&aside).unwrap(), b"{ \"labels\": 7 }");
        assert!(!file.path.exists());
        let _ = std::fs::remove_dir_all(folder);
    }
}
