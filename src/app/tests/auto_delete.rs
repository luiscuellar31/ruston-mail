//! Deleting what stays in Trash and Spam on its own: asked once, checked as
//! the mailbox refreshes itself, and only ever what a check a whole period
//! before found there too.

use std::collections::HashSet;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use super::*;
use crate::app::auto_delete::{Checked, check};
use crate::auto_delete::{self, DeleteAfter, LastCheck};
use crate::test_support::scratch_folder;

/// A real account's session, the demo mailbox standing in for its mail, its
/// files kept in a folder of the test's own; and the file of its last check.
fn account_keeping_files(label: &str) -> (App, PathBuf, PathBuf) {
    let folder = scratch_folder(label);
    let file = folder.join(auto_delete::file_name(PROFILE).unwrap());
    let mut app = App::signed_in_as("account-1", "alex@proton.me");
    app.account_files = Some(folder.clone());
    (app, folder, file)
}

/// Turns deletion on, answering its question.
fn turn_on(app: &mut App, after: DeleteAfter) -> Effects {
    let _ = app.update(Message::SetDeleteAfter(Some(after)));
    app.update(Message::ConfirmDeletion)
}

/// Runs what `effects` ask for, as the shell would, handing results back.
pub(super) async fn settle(app: &mut App, effects: Effects) {
    for effect in effects.into_iter() {
        match effect {
            Effect::Future(work) => {
                let message = work.await;
                let _ = app.update(message);
            }
            Effect::Background(work) => work.await,
            _ => {}
        }
    }
}

/// Runs only the work `effects` leave to run on its own.
async fn run_background(effects: Effects) {
    for effect in effects.into_iter() {
        if let Effect::Background(work) = effect {
            work.await;
        }
    }
}

#[test]
fn turning_it_on_asks_first_and_another_period_or_never_does_not() {
    let mut app = loaded_demo_app();
    let _ = app.update(Message::SetDeleteAfter(Some(DeleteAfter::Week)));
    assert_eq!(
        app.pending_deletion(),
        Some(&Deletion::Automatic(DeleteAfter::Week))
    );
    assert_eq!(app.settings().accounts.delete_after(), None);

    // Kept off, by Cancel or Escape.
    let _ = app.update(Message::CancelDeletion);
    let _ = app.update(Message::SetDeleteAfter(Some(DeleteAfter::Week)));
    press(&mut app, Key::Escape);
    assert_eq!(app.pending_deletion(), None);
    assert_eq!(app.settings().accounts.delete_after(), None);

    let _ = turn_on(&mut app, DeleteAfter::Week);
    assert_eq!(app.pending_deletion(), None);
    assert_eq!(
        app.settings().accounts.delete_after(),
        Some(DeleteAfter::Week)
    );

    // Once on, another period or never needs no question.
    let _ = app.update(Message::SetDeleteAfter(Some(DeleteAfter::Day)));
    assert_eq!(app.pending_deletion(), None);
    assert_eq!(
        app.settings().accounts.delete_after(),
        Some(DeleteAfter::Day)
    );
    let _ = app.update(Message::SetDeleteAfter(None));
    assert_eq!(app.pending_deletion(), None);
    assert_eq!(app.settings().accounts.delete_after(), None);
}

#[tokio::test]
async fn mail_goes_only_when_a_check_a_whole_period_later_finds_it_again() {
    let (mut app, folder, file) = account_keeping_files("auto-delete-period");
    let demo = demo_service(&app);
    let left_there = demo.trash_and_spam();
    assert!(!left_there.is_empty(), "the demo has mail in Spam");
    assert!(demo.move_to("demo-3", &sys(MailFolder::Trash)));
    let there = demo.trash_and_spam();

    let turned_on = turn_on(&mut app, DeleteAfter::Week);
    settle(&mut app, turned_on).await;

    // The first check deletes nothing, and notes what is there.
    let first = app.start_auto_delete();
    assert_eq!(first.units(), 1);
    settle(&mut app, first).await;
    assert_eq!(demo.trash_and_spam(), there);
    assert_eq!(app.notice(), None);
    let noted = auto_delete::load(&file).expect("the first check is kept");
    assert_eq!(noted, LastCheck::new(noted.checked_at, there.clone()));
    // The next waits for the hour.
    assert_eq!(app.start_auto_delete().units(), 0);

    // Since then one more went to Spam, and one came back out of Trash.
    assert!(!there.contains("demo-5"));
    assert!(demo.move_to("demo-5", &sys(MailFolder::Spam)));
    assert!(demo.move_to("demo-3", &sys(MailFolder::Inbox)));

    let backend = app.backend.clone().unwrap();
    let at = |now| {
        let wanted = Arc::new(AtomicBool::new(true));
        check(
            backend.clone(),
            file.clone(),
            DeleteAfter::Week,
            wanted,
            now,
        )
    };
    let a_week = DeleteAfter::Week.seconds();
    assert_eq!(
        at(noted.checked_at + a_week - 1).await,
        Ok(Checked::Nothing)
    );
    assert_eq!(auto_delete::load(&file), Some(noted.clone()));

    let checked = at(noted.checked_at + a_week).await;
    assert_eq!(checked, Ok(Checked::Deleted(left_there.len())));
    assert_eq!(demo.trash_and_spam(), HashSet::from(["demo-5".to_owned()]));
    assert!(
        demo.conversation_detail("demo-3", NOW).is_ok(),
        "taken out of Trash, it stays"
    );
    assert_eq!(
        auto_delete::load(&file),
        Some(LastCheck::new(
            noted.checked_at + a_week,
            HashSet::from(["demo-5".to_owned()])
        ))
    );

    let epoch = app.session_epoch;
    let _ = app.update(Message::AutoDeleteChecked(epoch, 0, checked));
    assert_eq!(app.notice(), Some(&Notice::AutoDeleted(left_there.len())));
    let _ = std::fs::remove_dir_all(folder);
}

#[tokio::test]
async fn turning_it_off_or_closing_the_session_stops_a_check_before_it_deletes() {
    let (mut app, folder, file) = account_keeping_files("auto-delete-stop");
    let demo = demo_service(&app);
    let there = demo.trash_and_spam();
    let turned_on = turn_on(&mut app, DeleteAfter::Day);
    settle(&mut app, turned_on).await;
    // A check long ago found all that is there now, so all of it is due.
    let due = LastCheck::new(1, there.clone());
    auto_delete::save(&file, &due).unwrap();

    let running = app.start_auto_delete();
    let turned_off = app.update(Message::SetDeleteAfter(None));
    settle(&mut app, running).await;
    assert_eq!(demo.trash_and_spam(), there, "nothing went");
    assert_eq!(app.notice(), None);
    settle(&mut app, turned_off).await;
    assert!(!file.exists(), "turning it off forgets the last check");

    let turned_on = turn_on(&mut app, DeleteAfter::Day);
    settle(&mut app, turned_on).await;
    auto_delete::save(&file, &due).unwrap();
    let running = app.start_auto_delete();
    assert_eq!(running.units(), 1);
    app.close_mailbox(None);
    settle(&mut app, running).await;
    assert_eq!(demo.trash_and_spam(), there, "nothing went");
    assert_eq!(auto_delete::load(&file), Some(due), "nor was a check kept");
    let _ = std::fs::remove_dir_all(folder);
}

#[test]
fn a_check_says_what_went_or_that_it_failed_and_shows_what_is_left() {
    let mut app = loaded_demo_app();
    let epoch = app.session_epoch;
    let finish = |app: &mut App, result| app.update(Message::AutoDeleteChecked(epoch, 1, result));

    // Elsewhere, the counts are read again.
    let effects = finish(&mut app, Ok(Checked::Deleted(1)));
    assert_eq!(app.notice(), Some(&Notice::AutoDeleted(1)));
    assert_eq!(effects.units(), 1);
    assert_eq!(app.mailbox().unwrap().status().request_in_flight(), None);

    // Listing Trash, it is listed again.
    let _ = app.update(Message::SelectFolder(sys(MailFolder::Trash)));
    deliver_latest_demo_page(&mut app, 0);
    let _ = finish(&mut app, Ok(Checked::Deleted(3)));
    assert_eq!(app.notice(), Some(&Notice::AutoDeleted(3)));
    assert!(
        app.mailbox()
            .unwrap()
            .status()
            .request_in_flight()
            .is_some()
    );
    deliver_latest_demo_page(&mut app, 0);

    let _ = app.update(Message::DismissNotice(Notice::AutoDeleted(3)));
    assert_eq!(finish(&mut app, Ok(Checked::Nothing)).units(), 0);
    assert_eq!(finish(&mut app, Err(MailboxError::Connection)).units(), 0);
    assert_eq!(
        app.notice(),
        None,
        "nothing went, and a later check tries again"
    );
    let _ = finish(&mut app, Ok(Checked::Failed(MailboxError::Connection)));
    assert_eq!(app.notice(), Some(&Notice::AutoDeleteFailed));

    // A check of a session that ended says nothing.
    let _ = app.update(Message::DismissNotice(Notice::AutoDeleteFailed));
    let _ = app.update(Message::AutoDeleteChecked(
        epoch + 1,
        1,
        Ok(Checked::Deleted(2)),
    ));
    assert_eq!(app.notice(), None);

    // Proton ending the session signs out.
    let _ = finish(&mut app, Ok(Checked::Failed(MailboxError::SessionExpired)));
    assert_eq!(app.auth_state, AuthState::SignedOut);
    assert_eq!(app.notice(), None);
}

#[test]
fn neither_the_demo_nor_settings_without_files_are_ever_checked() {
    let folder = scratch_folder("auto-delete-demo");
    let mut demo = loaded_demo_app();
    demo.account_files = Some(folder.clone());
    let _ = turn_on(&mut demo, DeleteAfter::Day);
    assert_eq!(
        demo.settings().accounts.delete_after(),
        Some(DeleteAfter::Day)
    );
    assert_eq!(demo.start_auto_delete().units(), 0);

    // A real account, with settings held in memory.
    let mut app = App::signed_in_as("account-1", "alex@proton.me");
    let _ = turn_on(&mut app, DeleteAfter::Day);
    assert_eq!(app.start_auto_delete().units(), 0);
    app.account_files = Some(folder.clone());
    assert_eq!(app.start_auto_delete().units(), 1);
    let _ = std::fs::remove_dir_all(folder);
}

#[tokio::test]
async fn another_account_signing_in_there_starts_with_it_off_and_no_last_check() {
    let folder = scratch_folder("auto-delete-sign-in");
    let file = folder.join(auto_delete::file_name(PROFILE).unwrap());
    let mut app = App::new(Settings::default());
    app.account_files = Some(folder.clone());
    app.settings
        .accounts
        .set_delete_after(Some(DeleteAfter::Week));
    auto_delete::save(&file, &LastCheck::new(1, HashSet::new())).unwrap();

    let opened = app.open_mailbox(
        MailBackend::demo(),
        Some("alex@proton.me".into()),
        Some("account-1".into()),
    );
    run_background(opened).await;
    assert!(file.exists(), "its own account keeps it");

    app.close_mailbox(None);
    let opened = app.open_mailbox(
        MailBackend::demo(),
        Some("kim@proton.me".into()),
        Some("account-2".into()),
    );
    run_background(opened).await;
    assert_eq!(app.settings().accounts.delete_after(), None);
    assert!(!file.exists());
    let _ = std::fs::remove_dir_all(folder);
}

#[tokio::test]
async fn signing_out_forgets_the_accounts_last_check() {
    let (mut app, folder, file) = account_keeping_files("auto-delete-sign-out");
    let turned_on = turn_on(&mut app, DeleteAfter::Month);
    settle(&mut app, turned_on).await;
    auto_delete::save(&file, &LastCheck::new(1, HashSet::new())).unwrap();

    app.auth_state = AuthState::SigningOut;
    let epoch = app.session_epoch;
    run_background(app.finish_logout(epoch, Ok(()))).await;
    assert!(!file.exists());
    let _ = std::fs::remove_dir_all(folder);
}
