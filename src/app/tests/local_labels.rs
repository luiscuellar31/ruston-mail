//! The labels a device keeps for an account: made, given to conversations
//! and listed without asking the mailbox, and kept in the account's file.

use super::auto_delete::settle;
use super::*;
use crate::mail::{CustomKind, LABEL_COLORS};
use crate::test_support::scratch_folder;
use ruston_core::local_labels::{Change, LocalLabelsFile, NAME_TAKEN};

/// Makes a label of this device named `name`, through its dialog.
fn make_local_label(app: &mut App, name: &str) -> Effects {
    let _ = app.update(Message::NewLocalLabel);
    let _ = app.update(Message::PlaceName(name.to_owned()));
    app.update(Message::ConfirmPlace)
}

/// The label of this device named `name`, as the sidebar lists it.
fn local_label(app: &App, name: &str) -> Folder {
    app.folders()
        .iter()
        .find(|place| place.is_local() && place.name() == name)
        .cloned()
        .unwrap_or_else(|| panic!("no label of this device named {name}"))
}

fn set_label(app: &mut App, row: &str, label: &Folder, on: bool) -> Effects {
    let label = label.clone();
    let action = MailAction::SetLabel { label, on };
    app.update(Message::ApplyRowAction(row.to_owned(), action))
}

fn listed(app: &App) -> Vec<&str> {
    let rows = app.mailbox().unwrap().conversations();
    rows.iter().map(|row| row.id.as_str()).collect()
}

#[test]
fn a_label_of_this_device_is_made_without_the_mailbox_hearing_of_it() {
    let mut app = loaded_demo_app();
    let own = demo_service(&app).own_places();
    let _ = app.update(Message::FoldersLoaded(app.session_epoch, Ok(own.clone())));

    let _ = app.update(Message::NewLocalLabel);
    let naming = app.place_dialog().expect("the label waits for its name");
    assert_eq!(naming.kind(), CustomKind::Local);
    assert_eq!(naming.color, Some(LABEL_COLORS[0].0));
    let teal = LABEL_COLORS[7].0;
    let _ = app.update(Message::PlaceColor(teal));
    let _ = app.update(Message::PlaceName(" Bills ".to_owned()));
    let _ = app.update(Message::ConfirmPlace);

    assert_eq!(app.place_dialog(), None);
    let bills = local_label(&app, "Bills");
    assert_eq!(app.folders().last(), Some(&bills), "after Proton's places");
    assert_eq!(app.place_look(&bills).color, Some(teal));
    assert_eq!(demo_service(&app).own_places(), own);

    // The mailbox's places, asked for again, come before it still.
    let _ = app.update(Message::FoldersLoaded(app.session_epoch, Ok(own.clone())));
    assert_eq!(app.folders().len(), own.folders.len() + 1);
    assert_eq!(app.folders().last(), Some(&bills));
    assert_eq!(app.place_look(&bills).color, Some(teal));

    // Another label cannot take its name, and the dialog says so.
    let _ = make_local_label(&mut app, "bills");
    let refused = app.place_dialog().expect("the dialog stays");
    assert_eq!(
        refused.error.as_ref().map(FolderError::message),
        Some(NAME_TAKEN)
    );
    let _ = app.update(Message::CancelPlace);

    // One of Proton's labels made next comes before those of this device.
    let _ = app.update(Message::NewLabel);
    let _ = app.update(Message::PlaceName("Later".to_owned()));
    let _ = app.update(Message::ConfirmPlace);
    let names: Vec<&str> = app.folders().iter().map(Folder::name).collect();
    assert_eq!(names[names.len() - 2..], ["Later", "Bills"]);
}

#[tokio::test]
async fn a_conversation_given_a_label_of_this_device_is_listed_under_it() {
    let mut app = loaded_demo_app();
    let _ = make_local_label(&mut app, "Bills");
    let bills = local_label(&app, "Bills");
    let rows: Vec<String> = listed(&app).iter().map(|id| (*id).to_owned()).collect();
    let (newer, older) = (&rows[0], &rows[2]);

    let _ = set_label(&mut app, older, &bills, true);
    let _ = set_label(&mut app, newer, &bills, true);
    // Given twice, it is carried once.
    assert_eq!(set_label(&mut app, newer, &bills, true).units(), 0);

    let carried: Vec<&str> = app.local_labels().carried_by(newer).collect();
    assert_eq!(carried, [bills.custom_id().unwrap()]);
    // The mailbox was told nothing: its rows carry what they did.
    let inbox = demo_service(&app)
        .list_conversations(&Folder::INBOX, 0, demo::PAGE_SIZE, NOW)
        .unwrap();
    assert!(
        inbox
            .conversations
            .iter()
            .all(|row| !row.labels.iter().any(|id| id.starts_with("local-")))
    );

    let opened = app.update(Message::SelectFolder(bills.clone()));
    settle(&mut app, opened).await;
    assert_eq!(
        listed(&app),
        [newer.as_str(), older.as_str()],
        "newest first"
    );

    // Taken away in the label's own list, the row leaves it.
    let taken = set_label(&mut app, newer, &bills, false);
    settle(&mut app, taken).await;
    assert_eq!(listed(&app), [older.as_str()]);
    assert_eq!(app.local_labels().carried_by(newer).count(), 0);
}

#[tokio::test]
async fn a_label_of_this_device_is_renamed_and_deleted_while_it_is_open() {
    let mut app = loaded_demo_app();
    let _ = make_local_label(&mut app, "Bills");
    let bills = local_label(&app, "Bills");
    let row = listed(&app)[0].to_owned();
    let _ = set_label(&mut app, &row, &bills, true);
    let opened = app.update(Message::SelectFolder(bills.clone()));
    settle(&mut app, opened).await;

    let red = LABEL_COLORS[2].0;
    let _ = app.update(Message::EditPlace(bills.clone()));
    assert_eq!(app.place_dialog().unwrap().color, Some(LABEL_COLORS[0].0));
    let _ = app.update(Message::PlaceColor(red));
    let _ = app.update(Message::PlaceName("Invoices".to_owned()));
    let _ = app.update(Message::ConfirmPlace);

    let invoices = local_label(&app, "Invoices");
    assert_eq!(invoices.custom_id(), bills.custom_id());
    assert_eq!(app.place_look(&invoices).color, Some(red));
    assert_eq!(app.mailbox().unwrap().folder(), &invoices, "it stays open");
    assert_eq!(listed(&app), [row.as_str()]);

    let _ = app.update(Message::DeletePlace(invoices.clone()));
    let _ = app.update(Message::ConfirmPlace);

    assert!(!app.folders().contains(&invoices));
    assert_eq!(app.place_look(&invoices), crate::mail::PlaceLook::default());
    assert_eq!(app.mailbox().unwrap().folder(), &Folder::INBOX);
    assert_eq!(app.local_labels().carried_by(&row).count(), 0);
}

/// A real account's session, the demo mailbox standing in for its mail, its
/// labels of this device kept in a folder of the test's own; and its file.
fn account_keeping_labels(folder: &std::path::Path) -> (App, LocalLabelsFile) {
    let mut app = App::new(Settings::default());
    app.local_label_files = Some(folder.to_owned());
    let _ = sign_in(&mut app, "account-1", "alex@proton.me");
    (app, LocalLabelsFile::in_folder(folder, "account-1"))
}

fn sign_in(app: &mut App, account: &str, address: &str) -> Effects {
    let opened = app.open_mailbox(
        MailBackend::demo(),
        Some(address.to_owned()),
        Some(account.to_owned()),
    );
    deliver_latest_demo_page(app, 0);
    opened
}

#[tokio::test]
async fn an_accounts_labels_of_this_device_stay_in_its_file_when_it_signs_out() {
    let folder = scratch_folder("local-labels-session");
    let (mut app, file) = account_keeping_labels(&folder);

    let made = make_local_label(&mut app, "Bills");
    settle(&mut app, made).await;
    let bills = local_label(&app, "Bills");
    let row = listed(&app)[0].to_owned();
    let given = set_label(&mut app, &row, &bills, true);
    settle(&mut app, given).await;
    assert_eq!(&file.load(), app.local_labels());

    // Signed out, the app shows none of them, and the file stays.
    app.auth_state = AuthState::SigningOut;
    let epoch = app.session_epoch;
    let out = app.finish_logout(epoch, Ok(()));
    settle(&mut app, out).await;
    assert!(app.folders().is_empty());
    assert_eq!(app.local_labels().labels().len(), 0);
    assert_eq!(
        file.load().conversations(bills.custom_id().unwrap()),
        std::slice::from_ref(&row)
    );

    // Another account under the same profile starts with none of its own
    // and never sees them.
    let _ = sign_in(&mut app, "account-2", "kim@proton.me");
    assert!(app.folders().is_empty());
    let made = make_local_label(&mut app, "Trips");
    settle(&mut app, made).await;
    assert!(file.load().find("Trips").is_none());
    app.close_mailbox(None);

    // The first one comes back to what it kept, from its first frame.
    let _ = sign_in(&mut app, "account-1", "alex@proton.me");
    assert_eq!(app.folders(), std::slice::from_ref(&bills));
    assert_eq!(app.local_labels().carried_by(&row).count(), 1);
    assert!(app.local_labels().find("Trips").is_none());
    let _ = std::fs::remove_dir_all(folder);
}

#[tokio::test]
async fn a_change_here_keeps_what_the_command_line_changed_meanwhile() {
    let folder = scratch_folder("local-labels-shared");
    let (mut app, file) = account_keeping_labels(&folder);
    let made = make_local_label(&mut app, "Bills");
    settle(&mut app, made).await;
    let bills = local_label(&app, "Bills");

    // Another program gives the label to a conversation and makes a label.
    let id = bills.custom_id().unwrap().to_owned();
    let theirs = file.update(|labels| {
        let given = Change::Set {
            id: id.clone(),
            conversations: vec!["from-the-command-line".into()],
            on: true,
        };
        let made = Change::Make {
            id: "local-cli".into(),
            name: "Trips".into(),
            color: LABEL_COLORS[3].0,
        };
        (labels.apply(&given), labels.apply(&made))
    });
    assert_eq!(theirs.unwrap(), (Ok(true), Ok(true)));

    // Two changes here, written in their order on top of the file's own.
    let row = listed(&app)[0].to_owned();
    let given = set_label(&mut app, &row, &bills, true);
    let _ = app.update(Message::EditPlace(bills.clone()));
    let _ = app.update(Message::PlaceName("Invoices".to_owned()));
    let renamed = app.update(Message::ConfirmPlace);
    settle(&mut app, renamed).await;
    settle(&mut app, given).await;

    let kept = file.load();
    assert_eq!(
        kept.find("Invoices").unwrap().conversations,
        ["from-the-command-line", row.as_str()]
    );
    assert!(kept.find("Trips").is_some());
    assert!(kept.find("Bills").is_none());

    // The app reads the other program's changes when the account next opens.
    app.close_mailbox(Some(AuthError::SessionExpired));
    let _ = sign_in(&mut app, "account-1", "alex@proton.me");
    assert_eq!(app.local_labels(), &kept);
    let names: Vec<&str> = app.folders().iter().map(Folder::name).collect();
    assert_eq!(names, ["Invoices", "Trips"]);
    let _ = std::fs::remove_dir_all(folder);
}
