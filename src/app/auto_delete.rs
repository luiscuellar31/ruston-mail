//! Deleting what stays in the open account's Trash and Spam on its own. A
//! check rides the mailbox's own refresh, at most once an hour, and does
//! something only once a whole period has passed since the last one.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use super::{App, Deletion, Effects, Message, Notice, RequestId, SessionEpoch};
use crate::auto_delete::{self, DeleteAfter, LastCheck};
use crate::mail::{MailBackend, MailboxError};

/// How long after a check starts the next one may: what a check that was
/// not due yet, or that failed, waits.
const RECHECK: Duration = Duration::from_secs(60 * 60);

/// What one check did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Checked {
    /// Nothing went: the period had not passed, nothing was due, or the
    /// check was stopped first.
    Nothing,
    /// This many messages went for good.
    Deleted(usize),
    /// Deleting what was due failed, for some of it or all.
    Failed(MailboxError),
}

/// The checks of one session: when the last one started, and the one under
/// way, which clearing its flag stops before it deletes or notes anything.
#[derive(Default)]
pub(super) struct Checks {
    started: Option<Instant>,
    running: Option<(RequestId, Arc<AtomicBool>)>,
}

impl Checks {
    /// Whether a check may start: none is under way, and none started in
    /// the last hour.
    fn due(&self) -> bool {
        self.running.is_none()
            && self
                .started
                .is_none_or(|started| started.elapsed() >= RECHECK)
    }

    fn start(&mut self, request: RequestId) -> Arc<AtomicBool> {
        let wanted = Arc::new(AtomicBool::new(true));
        self.started = Some(Instant::now());
        self.running = Some((request, Arc::clone(&wanted)));
        wanted
    }

    fn finish(&mut self, request: RequestId) {
        if self
            .running
            .as_ref()
            .is_some_and(|(running, _)| *running == request)
        {
            self.running = None;
        }
    }

    /// Stops the check under way, and lets the next refresh check at once.
    fn restart(&mut self) {
        self.stop();
        self.started = None;
    }

    fn stop(&mut self) {
        if let Some((_, wanted)) = self.running.take() {
            wanted.store(false, Ordering::SeqCst);
        }
    }
}

/// A session that ends stops its check: nothing is deleted on behalf of an
/// account that is no longer open.
impl Drop for Checks {
    fn drop(&mut self) {
        self.stop();
    }
}

impl App {
    /// Starts a check of the open account's Trash and Spam if one may run:
    /// the account chose to delete on its own, its settings keep files, and
    /// no check started in the last hour. The demo's fictional account is
    /// never checked.
    pub(super) fn start_auto_delete(&mut self) -> Effects {
        let after = self.settings.accounts.delete_after();
        let (Some(after), Some(backend), Some(file)) =
            (after, self.backend.clone(), self.auto_delete_file())
        else {
            return Effects::none();
        };
        if self.demo_process
            || !self.auth_state.is_authenticated()
            || !self.session.auto_delete.due()
        {
            return Effects::none();
        }
        let request = self.next_request();
        let wanted = self.session.auto_delete.start(request);
        let epoch = self.session_epoch;
        Effects::perform(
            check(backend, file, after, wanted, unix_now()),
            move |result| Message::AutoDeleteChecked(epoch, request, result),
        )
    }

    /// Says what a check deleted, or that deleting failed, and shows Trash
    /// and Spam without what went. A check that read nothing is tried again
    /// within the hour.
    pub(super) fn finish_auto_delete(
        &mut self,
        epoch: SessionEpoch,
        request: RequestId,
        result: Result<Checked, MailboxError>,
    ) -> Effects {
        if !self.is_current_session(epoch) {
            return Effects::none();
        }
        self.session.auto_delete.finish(request);
        let notice = match result {
            Ok(Checked::Nothing) => return Effects::none(),
            Ok(Checked::Deleted(count)) => Notice::AutoDeleted(count),
            Ok(Checked::Failed(error)) => {
                if self.end_session_if_expired(Some(error)) {
                    return Effects::none();
                }
                Notice::AutoDeleteFailed
            }
            Err(error) => {
                self.end_session_if_expired(Some(error));
                return Effects::none();
            }
        };
        self.session.notice = Some(notice);
        let listed = self.mailbox.as_mut().map(|mailbox| {
            mailbox.invalidate_cached_listings();
            mailbox.folder().deletes_for_good()
        });
        match listed {
            Some(true) => self.refresh_mailbox(),
            Some(false) => self.reload_counts(),
            None => Effects::none(),
        }
    }

    /// Asks before mail starts going from the open account's Trash and Spam
    /// on its own. Another period, or never, needs no question.
    pub(super) fn set_delete_after(&mut self, after: Option<DeleteAfter>) -> Effects {
        let current = self.settings.accounts.delete_after();
        if after == current {
            return Effects::none();
        }
        if let (None, Some(after)) = (current, after) {
            self.session.pending_deletion = Some(Deletion::Automatic(after));
            return Effects::none();
        }
        self.choose_delete_after(after)
    }

    /// Keeps `after` for the open account. The check under way stops, and the
    /// next refresh checks again. Turning deletion on or off forgets what the
    /// last check found, so the next one only notes what is there.
    pub(super) fn choose_delete_after(&mut self, after: Option<DeleteAfter>) -> Effects {
        let turned = after.is_some() != self.settings.accounts.delete_after().is_some();
        self.remember(|settings| settings.accounts.set_delete_after(after));
        self.session.auto_delete.restart();
        if turned {
            let profile = self.settings.accounts.active_profile().to_owned();
            self.forget_auto_delete(&profile)
        } else {
            Effects::none()
        }
    }

    /// Forgets what the last check found for the account under `profile`.
    pub(super) fn forget_auto_delete(&self, profile: &str) -> Effects {
        let Some(file) = self.auto_delete_file_of(profile) else {
            return Effects::none();
        };
        Effects::background(async move {
            let _ = tokio::task::spawn_blocking(move || auto_delete::forget(&file)).await;
        })
    }

    fn auto_delete_file(&self) -> Option<PathBuf> {
        self.auto_delete_file_of(self.settings.accounts.active_profile())
    }

    /// Where the last check of the account under `profile` is kept: beside
    /// the settings of a real account, and nowhere for others.
    fn auto_delete_file_of(&self, profile: &str) -> Option<PathBuf> {
        Some(
            self.account_files
                .as_ref()?
                .join(auto_delete::file_name(profile)?),
        )
    }
}

/// Checks Trash and Spam at `now` for the account whose last check `file`
/// keeps. Once the period has passed, it deletes for good what that check
/// found and this one finds again, then keeps what this one found for the
/// next. Clearing `wanted` stops it before it deletes or keeps anything.
pub(super) async fn check(
    backend: MailBackend,
    file: PathBuf,
    after: DeleteAfter,
    wanted: Arc<AtomicBool>,
    now: i64,
) -> Result<Checked, MailboxError> {
    let kept = file.clone();
    let last = tokio::task::spawn_blocking(move || auto_delete::load(&kept))
        .await
        .ok()
        .flatten();
    let Some(before) = auto_delete::due(last.as_ref(), after, now) else {
        return Ok(Checked::Nothing);
    };
    let found = backend.trash_and_spam().await?;
    let due = auto_delete::found_again(before, &found);
    if !wanted.load(Ordering::SeqCst) {
        return Ok(Checked::Nothing);
    }
    let mut kept = found;
    let checked = if due.is_empty() {
        Checked::Nothing
    } else {
        match backend.delete_messages(&due).await {
            Ok(()) => {
                for id in &due {
                    kept.remove(id);
                }
                Checked::Deleted(due.len())
            }
            // What failed to go is kept, found again by the next check, and
            // goes then.
            Err(error) => Checked::Failed(error),
        }
    };
    if wanted.load(Ordering::SeqCst) {
        let last = LastCheck::new(now, kept);
        let _ = tokio::task::spawn_blocking(move || auto_delete::save(&file, &last)).await;
    }
    Ok(checked)
}

/// The time now, in Unix seconds.
fn unix_now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| {
            i64::try_from(elapsed.as_secs()).unwrap_or(i64::MAX)
        })
}
