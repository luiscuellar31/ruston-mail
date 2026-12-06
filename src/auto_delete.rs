//! Deleting what stays in Trash and Spam on its own: how long each account
//! lets mail stay there, and what the last check found. A message goes only
//! when a check finds it where the check a whole period before found it, so
//! the first check after this is turned on deletes nothing.

use std::collections::HashSet;
use std::io::{self, ErrorKind};
use std::path::Path;

use serde::{Deserialize, Serialize};

const DAY: i64 = 24 * 60 * 60;

/// How long mail stays in Trash or Spam before it is deleted for good.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DeleteAfter {
    Day,
    Week,
    /// Thirty days.
    Month,
}

impl DeleteAfter {
    pub const ALL: [Self; 3] = [Self::Day, Self::Week, Self::Month];

    /// The time from one check to the next, in seconds.
    pub fn seconds(self) -> i64 {
        match self {
            Self::Day => DAY,
            Self::Week => 7 * DAY,
            Self::Month => 30 * DAY,
        }
    }

    /// The period as a sentence says it.
    pub fn name(self) -> &'static str {
        match self {
            Self::Day => "a day",
            Self::Week => "a week",
            Self::Month => "a month",
        }
    }
}

/// What a check found: when it ran, in Unix seconds, and the messages then
/// in Trash or Spam.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LastCheck {
    pub checked_at: i64,
    pub message_ids: Vec<String>,
}

impl LastCheck {
    /// The messages `found` at `checked_at`, in a steady order.
    pub fn new(checked_at: i64, found: HashSet<String>) -> Self {
        let mut message_ids: Vec<String> = found.into_iter().collect();
        message_ids.sort_unstable();
        Self {
            checked_at,
            message_ids,
        }
    }
}

/// The messages a check at `now` may delete: those `last` found, once a
/// whole period has passed since. None when there was no last check, or it
/// is dated after `now`, as when the clock was set back: that check only
/// notes what it finds. `None` while the period has not passed, when there
/// is nothing to check.
pub fn due(last: Option<&LastCheck>, after: DeleteAfter, now: i64) -> Option<&[String]> {
    match last {
        None => Some(&[]),
        Some(last) if last.checked_at > now => Some(&[]),
        Some(last) if now.saturating_sub(last.checked_at) < after.seconds() => None,
        Some(last) => Some(&last.message_ids),
    }
}

/// The messages of `before` that are in `found`, Trash and Spam now.
pub fn found_again(before: &[String], found: &HashSet<String>) -> Vec<String> {
    before
        .iter()
        .filter(|id| found.contains(*id))
        .cloned()
        .collect()
}

/// The name of the file that keeps the last check of the account under
/// `profile`. None for a profile the app never gives, such as one edited
/// into the settings by hand.
pub fn file_name(profile: &str) -> Option<String> {
    let own = !profile.is_empty()
        && profile
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-');
    own.then(|| format!("auto-delete-{profile}.json"))
}

/// The last check kept at `path`. One that is missing or cannot be read
/// counts as none, so the next check only notes what it finds.
pub fn load(path: &Path) -> Option<LastCheck> {
    let bytes = std::fs::read(path).ok()?;
    serde_json::from_slice(&bytes).ok()
}

/// Keeps `last` at `path`, in place of the one before.
pub fn save(path: &Path, last: &LastCheck) -> io::Result<()> {
    let text = serde_json::to_vec(last).map_err(io::Error::other)?;
    crate::settings::write_atomically(path, &text)
}

/// Forgets the last check kept at `path`, if there is one.
pub fn forget(path: &Path) -> io::Result<()> {
    match std::fs::remove_file(path) {
        Err(error) if error.kind() != ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::scratch_folder;

    const NOW: i64 = 1_764_650_000;

    fn ids(ids: &[&str]) -> HashSet<String> {
        ids.iter().map(|id| (*id).to_owned()).collect()
    }

    fn checked(ago: i64, found: &[&str]) -> LastCheck {
        LastCheck::new(NOW - ago, ids(found))
    }

    #[test]
    fn the_first_check_only_notes_what_it_finds() {
        assert_eq!(due(None, DeleteAfter::Week, NOW), Some(&[][..]));
    }

    #[test]
    fn a_check_waits_a_whole_period_then_may_delete_what_the_last_found() {
        for after in DeleteAfter::ALL {
            let period = after.seconds();
            let last = checked(period - 1, &["a", "b"]);
            assert_eq!(due(Some(&last), after, NOW), None, "{after:?}");
            let last = checked(period, &["a", "b"]);
            assert_eq!(
                due(Some(&last), after, NOW),
                Some(&["a".to_owned(), "b".to_owned()][..])
            );
        }
        assert_eq!(DeleteAfter::Day.seconds(), 86_400);
        assert_eq!(DeleteAfter::Week.seconds(), 7 * 86_400);
        assert_eq!(DeleteAfter::Month.seconds(), 30 * 86_400);
        // However long ago, without overflowing.
        let ancient = LastCheck {
            checked_at: i64::MIN,
            message_ids: vec!["a".into()],
        };
        assert_eq!(
            due(Some(&ancient), DeleteAfter::Month, NOW),
            Some(&["a".to_owned()][..])
        );
    }

    #[test]
    fn a_check_dated_later_than_now_deletes_nothing() {
        // The clock was set back: nothing is known to have been there long.
        let last = checked(-60, &["a"]);
        assert_eq!(due(Some(&last), DeleteAfter::Day, NOW), Some(&[][..]));
    }

    #[test]
    fn only_what_both_checks_found_goes() {
        let before = ["kept", "gone-since", "kept-too"].map(str::to_owned);
        let found = ids(&["kept", "kept-too", "new-since"]);
        let mut again = found_again(&before, &found);
        again.sort();
        assert_eq!(again, ["kept", "kept-too"]);
        assert!(found_again(&[], &found).is_empty());
    }

    #[test]
    fn a_kept_check_reads_back_and_is_forgotten() {
        let folder = scratch_folder("auto-delete-file");
        let path = folder.join(file_name("ruston-2").unwrap());
        assert_eq!(load(&path), None);

        let last = checked(0, &["b", "a"]);
        save(&path, &last).unwrap();
        assert_eq!(load(&path), Some(last));
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            r#"{"checked_at":1764650000,"message_ids":["a","b"]}"#
        );

        forget(&path).unwrap();
        assert!(!path.exists());
        // Forgetting again is no failure.
        forget(&path).unwrap();

        std::fs::write(&path, b"{ not json").unwrap();
        assert_eq!(load(&path), None);
        let _ = std::fs::remove_dir_all(folder);
    }

    #[test]
    fn only_the_apps_own_profiles_name_a_file() {
        assert_eq!(
            file_name("ruston").as_deref(),
            Some("auto-delete-ruston.json")
        );
        assert_eq!(
            file_name("ruston-5").as_deref(),
            Some("auto-delete-ruston-5.json")
        );
        for odd in ["", "../ruston", "ruston/2", "Ruston", "ruston 2"] {
            assert_eq!(file_name(odd), None, "{odd:?}");
        }
    }

    #[test]
    fn the_choice_is_kept_by_its_name() {
        assert_eq!(
            serde_json::to_string(&DeleteAfter::Week).unwrap(),
            "\"week\""
        );
        assert_eq!(
            serde_json::from_str::<DeleteAfter>("\"month\"").unwrap(),
            DeleteAfter::Month
        );
    }
}
