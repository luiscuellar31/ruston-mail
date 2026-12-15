//! The account's folders, the one the mailbox opens in, and loading its pages.

use super::*;

#[test]
fn signing_out_takes_the_account_folders_with_it() {
    let mut app = loaded_demo_app();
    let previous_epoch = app.session_epoch;
    deliver_folders(
        &mut app,
        Ok(vec![
            Folder::custom("kZ9", "Invoices"),
            Folder::label("wN2", "Receipts"),
        ]),
    );
    assert_eq!(app.folders().len(), 2);

    let _ = app.update(Message::Logout);

    // The next sign-in can be a different account, and its sidebar must
    // not open showing names that belong to the last one.
    assert!(app.folders().is_empty());

    let _ = app.open_mailbox(MailBackend::demo(), None, None);
    let _ = app.update(Message::FoldersLoaded(
        previous_epoch,
        Ok(crate::mail::OwnPlaces {
            folders: vec![Folder::custom("old", "Previous account")],
            ..Default::default()
        }),
    ));
    assert!(app.folders().is_empty());
}

#[test]
fn a_place_shows_as_its_list_says_until_the_session_ends() {
    let mut app = loaded_demo_app();
    let nested = Folder::custom("nested", "2024");
    let label = Folder::label("work", "Work");
    let looks = [
        (
            "nested",
            crate::mail::PlaceLook {
                depth: 1,
                color: None,
            },
        ),
        (
            "work",
            crate::mail::PlaceLook {
                depth: 0,
                color: Some([0, 102, 204]),
            },
        ),
    ]
    .into_iter()
    .map(|(id, look)| (id.to_owned(), look))
    .collect();
    let epoch = app.session_epoch;
    let _ = app.update(Message::FoldersLoaded(
        epoch,
        Ok(crate::mail::OwnPlaces {
            folders: vec![nested.clone(), label.clone()],
            looks,
        }),
    ));
    assert_eq!(app.place_look(&nested).depth, 1);
    assert_eq!(app.place_look(&label).color, Some([0, 102, 204]));
    assert_eq!(
        app.place_look(&Folder::INBOX),
        crate::mail::PlaceLook::default()
    );

    let _ = app.update(Message::Logout);
    assert_eq!(app.place_look(&label), crate::mail::PlaceLook::default());
}

#[test]
fn the_account_folders_reach_the_sidebar() {
    let mut app = loaded_demo_app();
    assert!(app.folders().is_empty(), "the demo account has none");

    let invoices = Folder::custom("kZ9", "Invoices");
    let receipts = Folder::label("wN2", "Receipts");
    deliver_folders(&mut app, Ok(vec![invoices.clone(), receipts.clone()]));

    assert_eq!(app.folders(), [invoices, receipts]);
}

#[test]
fn the_mailbox_opens_where_it_was_left() {
    let (app, _) = App::boot(true, Settings::opening(sys(MailFolder::Archive)));

    assert_eq!(app.mailbox().unwrap().folder(), &sys(MailFolder::Archive));
}

#[test]
fn a_pinned_folder_opens_instead_of_the_one_last_read() {
    let (app, _) = App::boot(
        true,
        Settings::opening(sys(MailFolder::Spam))
            .with_start(StartFolder::Always(MailFolder::Archive)),
    );

    assert_eq!(app.mailbox().unwrap().folder(), &sys(MailFolder::Archive));
}

#[test]
fn the_demo_opens_its_own_mailbox_and_leaves_the_setting_alone() {
    let invoices = Folder::custom("kZ9", "Invoices");
    let (mut app, _) = App::boot(true, Settings::opening(invoices.clone()));

    // Demo mode cannot open a real account folder.
    assert_eq!(app.mailbox().unwrap().folder(), &Folder::INBOX);

    let _ = app.update(Message::SelectFolder(sys(MailFolder::Archive)));
    // Reading demo mail says nothing about where the real mailbox was
    // left, so the remembered folder is untouched.
    assert_eq!(app.settings.start_folder(), invoices);
}

#[test]
fn a_renamed_folder_is_taken_up_and_a_removed_one_falls_back() {
    let mut app = loaded_demo_app();
    let _ = app.update(Message::SelectFolder(Folder::custom("kZ9", "Invoices")));

    // The account renamed it since the settings file was written, so the
    // sidebar and the header agree on the name it has now.
    let renamed = Folder::custom("kZ9", "Facturas");
    deliver_folders(&mut app, Ok(vec![renamed.clone()]));
    assert_eq!(app.mailbox().unwrap().folder(), &renamed);

    // Once it is gone from the account there is nothing to show under it,
    // so reading falls back to the one folder that is always there.
    deliver_folders(&mut app, Ok(Vec::new()));
    assert_eq!(app.mailbox().unwrap().folder(), &Folder::INBOX);
}

#[test]
fn a_remembered_folder_stays_with_its_account() {
    let invoices = Folder::custom("kZ9", "Invoices");
    let mut app = App::signed_in_as("user-1", "alex@proton.me");
    // A real account's folders are remembered, the demo mailbox's are not.
    app.backend = None;
    let _ = app.update(Message::SelectFolder(invoices.clone()));
    // Its session ended, the folder waits for the account to sign in again.
    app.close_mailbox(Some(AuthError::SessionExpired));
    assert_eq!(app.settings.start_folder(), invoices);
    // Another account signing in there starts in its own Inbox, and never
    // has this one's folder asked for.
    let _ = app.open_mailbox(
        MailBackend::demo(),
        Some("kim@proton.me".to_owned()),
        Some("user-2".to_owned()),
    );
    assert_eq!(app.settings.start_folder(), Folder::INBOX);

    // Leaving the demo keeps the real account's remembered folder.
    let (mut app, _) = App::boot(true, Settings::opening(invoices.clone()));
    app.close_mailbox(None);
    assert_eq!(app.settings.start_folder(), invoices);
}

#[test]
fn a_folder_list_that_fails_to_load_keeps_the_open_folder_and_is_asked_again() {
    let invoices = Folder::custom("kZ9", "Invoices");

    // A list that never arrived says nothing about the folder being gone, so
    // neither the open folder nor the remembered one changes.
    let mut app = authenticated_app();
    let _ = app.update(Message::SelectFolder(invoices.clone()));
    deliver_folders(&mut app, Err(MailboxError::Connection));
    assert_eq!(app.mailbox().unwrap().folder(), &invoices);
    assert_eq!(app.settings.start_folder(), invoices);

    // The next refresh asks for the list again, besides the page and counts,
    // and only until it arrives.
    let mut app = loaded_demo_app();
    deliver_folders(&mut app, Err(MailboxError::Connection));
    assert_eq!(
        app.update(Message::RefreshMailbox).units(),
        PAGE_AND_COUNTS + 1
    );
    let page_request = pending_list_request(&app);
    deliver_demo_page(&mut app, page_request, 0);
    deliver_folders(&mut app, Ok(vec![invoices.clone()]));
    assert_eq!(app.folders(), [invoices]);
    assert_eq!(app.update(Message::RefreshMailbox).units(), PAGE_AND_COUNTS);
}

#[test]
fn demo_mailbox_uses_production_pagination() {
    let mut app = loaded_demo_app();

    let mailbox = app.mailbox().unwrap();
    assert_eq!(mailbox.conversations().len(), demo::PAGE_SIZE as usize);
    assert!(mailbox.has_more());
    assert_eq!(
        mailbox.counts().unwrap().unread(&sys(MailFolder::Inbox)),
        Some(6)
    );

    for page in 1..=3 {
        let _ = app.update(Message::LoadMoreConversations);
        deliver_latest_demo_page(&mut app, page);
    }

    let mailbox = app.mailbox().unwrap();
    assert_eq!(mailbox.conversations().len(), 35);
    assert!(!mailbox.has_more());
    assert_eq!(mailbox.status(), ListStatus::Loaded);
}

#[test]
fn demo_empty_and_spam_folders_load() {
    let (mut app, _) = App::boot(true, Settings::default());

    let _ = app.update(Message::SelectFolder(sys(MailFolder::Trash)));
    deliver_latest_demo_page(&mut app, 0);
    let mailbox = app.mailbox().unwrap();
    assert_eq!(mailbox.status(), ListStatus::Loaded);
    assert!(mailbox.conversations().is_empty());

    let _ = app.update(Message::SelectFolder(sys(MailFolder::Spam)));
    deliver_latest_demo_page(&mut app, 0);
    let mailbox = app.mailbox().unwrap();
    assert_eq!(mailbox.status(), ListStatus::Loaded);
    assert_eq!(mailbox.conversations().len(), 2);
    assert!(app.is_demo());
}

#[test]
fn returning_to_a_loaded_folder_does_not_fetch_it_again() {
    let mut app = loaded_demo_app();
    let inbox_ids: Vec<_> = app
        .mailbox()
        .unwrap()
        .conversations()
        .iter()
        .map(|row| row.id.clone())
        .collect();

    assert_eq!(
        app.update(Message::SelectFolder(sys(MailFolder::Sent)))
            .units(),
        1
    );
    deliver_latest_demo_page(&mut app, 0);

    assert_eq!(
        app.update(Message::SelectFolder(sys(MailFolder::Inbox)))
            .units(),
        0
    );
    let mailbox = app.mailbox().unwrap();
    assert_eq!(mailbox.status(), ListStatus::Loaded);
    assert_eq!(
        mailbox
            .conversations()
            .iter()
            .map(|row| row.id.clone())
            .collect::<Vec<_>>(),
        inbox_ids
    );
}

#[test]
fn under_the_unread_filter_the_demo_keeps_what_was_read_and_adds_nothing_read() {
    let mut app = loaded_demo_app();
    let _ = app.update(Message::ShowOnly(ListFilter::Unread));
    let request = pending_list_request(&app);
    let page = demo_service(&app).list_filtered(
        &Folder::INBOX,
        ListFilter::Unread,
        ListOrder::NewestFirst,
        0,
        demo::PAGE_SIZE,
        NOW,
    );
    let _ = app.update(Message::ConversationsLoaded(request, page));
    let rows = |app: &App| -> Vec<(String, bool)> {
        app.mailbox()
            .unwrap()
            .conversations()
            .iter()
            .map(|row| (row.id.clone(), row.unread))
            .collect()
    };
    let listed = rows(&app);
    assert!(listed.len() > 1 && listed.iter().all(|(_, unread)| *unread));

    open_conversation(&mut app, &listed[0].0);

    // Read now, it stays in its place and open, the next one is not opened
    // in its stead, and no conversation read before joins the list.
    let mailbox = app.mailbox().unwrap();
    assert_eq!(mailbox.selected_conversation(), Some(listed[0].0.as_str()));
    let mut expected = listed.clone();
    expected[0].1 = false;
    assert_eq!(rows(&app), expected);
}

#[test]
fn oldest_first_the_demo_lists_the_inbox_the_other_way_and_keeps_it_so_after_a_change() {
    let mut app = loaded_demo_app();
    let ids = |app: &App| -> Vec<String> {
        let rows = app.mailbox().unwrap().conversations();
        rows.iter().map(|row| row.id.clone()).collect()
    };
    let newest_first = ids(&app);

    let _ = app.update(Message::SortBy(ListOrder::OldestFirst));
    let request = pending_list_request(&app);
    let page = demo_service(&app).list_filtered(
        &Folder::INBOX,
        ListFilter::All,
        ListOrder::OldestFirst,
        0,
        demo::PAGE_SIZE,
        NOW,
    );
    let _ = app.update(Message::ConversationsLoaded(request, page));
    let oldest_first = ids(&app);
    assert_eq!(app.mailbox().unwrap().order(), ListOrder::OldestFirst);
    assert_ne!(oldest_first, newest_first);
    assert!(newest_first.iter().all(|id| !oldest_first.contains(id)));

    // A star leaves every row where it was: the demo lists them again in
    // the same order.
    let _ = app.update(Message::ApplyRowAction(
        oldest_first[1].clone(),
        MailAction::SetStarred(true),
    ));
    assert_eq!(ids(&app), oldest_first);
}

/// Names the folder being made and asks for it.
fn create_folder_named(app: &mut App, name: &str) {
    let _ = app.update(Message::PlaceName(name.to_owned()));
    let _ = app.update(Message::ConfirmPlace);
}

#[test]
fn a_folder_made_from_the_sidebar_shows_there() {
    let mut app = loaded_demo_app();
    let _ = app.update(Message::NewFolder(NewFolderFor::Itself));
    let naming = app.place_dialog().expect("the folder waits for its name");
    assert!(!naming.can_confirm(), "nothing to make it with yet");
    // Nothing is asked of Proton for a name of spaces.
    create_folder_named(&mut app, "   ");
    assert!(app.place_dialog().is_some());
    assert!(demo_service(&app).own_places().folders.len() == demo::own_places().folders.len());

    create_folder_named(&mut app, "  Taxes ");

    assert_eq!(app.place_dialog(), None);
    let made = app
        .folders()
        .iter()
        .find(|place| place.name() == "Taxes")
        .expect("the folder shows at once");
    assert_eq!(made.kind(), Some(crate::mail::CustomKind::Folder));
    // The list asked for next has it among the folders, before the labels.
    let listed = demo_service(&app).own_places().folders;
    assert_eq!(
        listed.iter().map(Folder::name).collect::<Vec<_>>(),
        ["Receipts", "Taxes", "Work", "Family", "Travel"]
    );
}

#[test]
fn a_name_proton_refuses_stays_to_be_changed() {
    let mut app = loaded_demo_app();
    let _ = app.update(Message::NewFolder(NewFolderFor::Itself));
    // The demo account already has a folder and a label by these names.
    for taken in ["receipts", "Work"] {
        create_folder_named(&mut app, taken);
        let refused = app.place_dialog().expect("the name stays to be changed");
        assert_eq!(refused.name, taken);
        assert!(!refused.busy);
        assert!(matches!(refused.error, Some(FolderError::Refused(_))));
    }

    // Another name is another try, and Escape gives the folder up.
    let _ = app.update(Message::PlaceName("Taxes".into()));
    assert_eq!(app.place_dialog().unwrap().error, None);
    press(&mut app, Key::Escape);
    assert_eq!(app.place_dialog(), None);
    assert!(app.folders().iter().all(|place| place.name() != "Taxes"));
}

#[test]
fn a_folder_made_for_mail_takes_it() {
    let mut app = loaded_demo_app();
    assert!(is_listed(&app, "demo-3"));
    let _ = app.update(Message::NewFolder(NewFolderFor::Row("demo-3".into())));
    assert_eq!(app.place_dialog().map(PlaceDialog::moving), Some(1));

    create_folder_named(&mut app, "Taxes");

    let made = app
        .folders()
        .iter()
        .find(|place| place.name() == "Taxes")
        .cloned()
        .expect("the folder is made");
    assert!(!is_listed(&app, "demo-3"), "the row left the Inbox");
    let moved = demo_service(&app)
        .list_conversations(&made, 0, demo::PAGE_SIZE, NOW)
        .unwrap();
    assert_eq!(
        moved
            .conversations
            .iter()
            .map(|row| row.id.as_str())
            .collect::<Vec<_>>(),
        ["demo-3"]
    );

    // With no row to act on, no folder is asked for.
    let mut app = loaded_demo_app();
    let _ = app.update(Message::NewFolder(NewFolderFor::RowsActedOn));
    assert_eq!(app.place_dialog(), None);
}

#[test]
fn what_proton_answers_about_a_new_folder_reaches_only_its_session() {
    let mut app = authenticated_app();
    let epoch = app.session_epoch;
    let _ = app.update(Message::NewFolder(NewFolderFor::Itself));
    let _ = app.update(Message::PlaceName("Taxes".into()));

    // A failure keeps the name, with the reason, for another try.
    let lost = FolderError::Mailbox(MailboxError::Connection);
    let _ = app.update(Message::PlaceDone(epoch, Err(lost.clone())));
    let failed = app.place_dialog().expect("the name stays");
    assert_eq!((failed.name.as_str(), failed.busy), ("Taxes", false));
    assert_eq!(failed.error, Some(lost));

    // An answer for a session since closed makes nothing here.
    let folder = Folder::custom("f1", "Taxes");
    let _ = app.update(Message::PlaceDone(epoch + 1, Ok(folder.clone())));
    assert!(app.folders().is_empty());

    let _ = app.update(Message::PlaceDone(epoch, Ok(folder.clone())));
    assert_eq!(app.folders(), [folder]);
    assert_eq!(app.place_dialog(), None);

    // A session Proton no longer takes ends, as for anything else.
    let _ = app.update(Message::NewFolder(NewFolderFor::Itself));
    let expired = FolderError::Mailbox(MailboxError::SessionExpired);
    let _ = app.update(Message::PlaceDone(epoch, Err(expired)));
    assert!(!app.auth_state().is_authenticated());
    assert_eq!(app.place_dialog(), None);
}

/// The demo, loaded, with its folders and labels in the sidebar, as they
/// are once the list asked for on opening arrives.
fn demo_app_with_places() -> App {
    let mut app = loaded_demo_app();
    let places = demo_service(&app).own_places();
    let _ = app.update(Message::FoldersLoaded(app.session_epoch, Ok(places)));
    app
}

/// The place of the account's own named `name`, as the sidebar lists it.
fn place_named(app: &App, name: &str) -> Folder {
    app.folders()
        .iter()
        .find(|place| place.name() == name)
        .cloned()
        .unwrap_or_else(|| panic!("no place named {name}: {:?}", app.folders()))
}

/// The names of the account's own places, in the sidebar's order.
fn place_names(app: &App) -> Vec<&str> {
    app.folders().iter().map(Folder::name).collect()
}

#[test]
fn a_label_made_from_the_sidebar_takes_the_color_chosen() {
    use crate::mail::{CustomKind, LABEL_COLORS};

    let mut app = demo_app_with_places();
    let _ = app.update(Message::NewLabel);
    let naming = app.place_dialog().expect("the label waits for its name");
    assert_eq!(naming.kind(), CustomKind::Label);
    assert_eq!(naming.color, Some(LABEL_COLORS[0].0), "the first color");

    let teal = LABEL_COLORS[7].0;
    let _ = app.update(Message::PlaceColor(teal));
    create_folder_named(&mut app, "Bills");

    assert_eq!(app.place_dialog(), None);
    let made = place_named(&app, "Bills");
    assert_eq!(made.kind(), Some(CustomKind::Label));
    assert_eq!(app.place_look(&made).color, Some(teal));
    // After the other labels, and so in the list asked for next.
    assert_eq!(
        place_names(&app),
        ["Receipts", "Work", "Family", "Travel", "Bills"]
    );
    assert_eq!(demo_service(&app).own_places().folders, app.folders());

    // A folder has no color to choose.
    let _ = app.update(Message::NewFolder(NewFolderFor::Itself));
    let _ = app.update(Message::PlaceColor(teal));
    assert_eq!(app.place_dialog().unwrap().color, None);
}

#[test]
fn a_folder_made_inside_another_sits_under_it_as_deep_as_proton_lets() {
    let mut app = demo_app_with_places();
    let receipts = place_named(&app, "Receipts");
    assert!(app.takes_folder_inside(&receipts));
    assert!(!app.takes_folder_inside(&place_named(&app, "Work")));
    assert!(!app.takes_folder_inside(&Folder::INBOX));

    let _ = app.update(Message::NewFolder(NewFolderFor::Itself));
    create_folder_named(&mut app, "Taxes");
    let _ = app.update(Message::NewFolderInside(receipts));
    create_folder_named(&mut app, "2026");
    let year = place_named(&app, "2026");
    let _ = app.update(Message::NewFolderInside(year.clone()));
    create_folder_named(&mut app, "March");
    let month = place_named(&app, "March");

    // Each right after the folder it is in, a step deeper.
    assert_eq!(
        place_names(&app),
        [
            "Receipts", "2026", "March", "Taxes", "Work", "Family", "Travel"
        ]
    );
    assert_eq!(
        [&year, &month].map(|place| app.place_look(place).depth),
        [1, 2]
    );
    assert_eq!(demo_service(&app).own_places().folders, app.folders());

    // Proton takes three levels, so the third takes none inside it.
    assert!(!app.takes_folder_inside(&month));
    let _ = app.update(Message::NewFolderInside(month));
    assert_eq!(app.place_dialog(), None);
}

#[test]
fn a_renamed_folder_stays_open_with_its_mail() {
    let mut app = demo_app_with_places();
    let receipts = place_named(&app, "Receipts");
    let _ = app.update(Message::SelectFolder(receipts.clone()));
    deliver_latest_demo_page(&mut app, 0);
    let rows = app.mailbox().unwrap().conversations().len();
    assert!(rows > 0, "the demo's folder holds mail");

    let _ = app.update(Message::EditPlace(receipts));
    let editing = app.place_dialog().expect("the folder waits for its name");
    assert_eq!(editing.name, "Receipts");
    assert!(!editing.can_confirm(), "the name it has changes nothing");

    // A name a label has is refused, and stays to be changed.
    create_folder_named(&mut app, "work");
    let refused = app.place_dialog().expect("the name stays to be changed");
    assert!(matches!(refused.error, Some(FolderError::Refused(_))));

    create_folder_named(&mut app, " Invoices ");
    assert_eq!(app.place_dialog(), None);
    assert_eq!(place_names(&app), ["Invoices", "Work", "Family", "Travel"]);
    let open = app.mailbox().unwrap();
    assert_eq!(open.folder().name(), "Invoices");
    assert_eq!(open.conversations().len(), rows);
    // The list asked for next has it by its new name, with its mail.
    let listed = demo_service(&app)
        .list_conversations(&place_named(&app, "Invoices"), 0, demo::PAGE_SIZE, NOW)
        .unwrap();
    assert_eq!(listed.conversations.len(), rows);
}

#[test]
fn a_label_takes_another_color_under_the_name_it_has() {
    use crate::mail::LABEL_COLORS;

    let mut app = demo_app_with_places();
    let work = place_named(&app, "Work");
    let before = app.place_look(&work).color;
    let _ = app.update(Message::EditPlace(work.clone()));
    assert_eq!(app.place_dialog().unwrap().color, before);
    assert!(!app.place_dialog().unwrap().can_confirm());

    let green = LABEL_COLORS[8].0;
    let _ = app.update(Message::PlaceColor(green));
    assert!(app.place_dialog().unwrap().can_confirm());
    let _ = app.update(Message::ConfirmPlace);

    assert_eq!(app.place_dialog(), None);
    assert_eq!(app.place_look(&work).color, Some(green));
    assert_eq!(
        demo_service(&app).own_places().looks[work.custom_id().unwrap()].color,
        Some(green)
    );
}

#[test]
fn a_deleted_folder_goes_with_those_inside_it_and_gives_way_to_the_inbox() {
    let mut app = demo_app_with_places();
    let receipts = place_named(&app, "Receipts");
    let _ = app.update(Message::NewFolderInside(receipts.clone()));
    create_folder_named(&mut app, "2026");
    let year = place_named(&app, "2026");
    let _ = app.update(Message::SelectFolder(year.clone()));
    assert_eq!(app.mailbox().unwrap().folder(), &year);

    let _ = app.update(Message::DeletePlace(receipts.clone()));
    let asked = app.place_dialog().expect("deleting waits for an answer");
    assert_eq!(
        asked.task,
        PlaceTask::Delete {
            place: receipts.clone(),
            inside: 1
        }
    );
    // Escape leaves everything as it was.
    press(&mut app, Key::Escape);
    assert_eq!(app.place_dialog(), None);
    assert_eq!(app.folders().len(), 5);

    let _ = app.update(Message::DeletePlace(receipts));
    let _ = app.update(Message::ConfirmPlace);
    assert_eq!(app.place_dialog(), None);
    assert_eq!(place_names(&app), ["Work", "Family", "Travel"]);
    assert_eq!(app.place_look(&year), crate::mail::PlaceLook::default());
    assert_eq!(app.mailbox().unwrap().folder(), &Folder::INBOX);
    assert_eq!(demo_service(&app).own_places().folders, app.folders());

    // A label goes alone.
    let _ = app.update(Message::DeletePlace(place_named(&app, "Family")));
    let _ = app.update(Message::ConfirmPlace);
    assert_eq!(place_names(&app), ["Work", "Travel"]);
}

#[test]
fn what_proton_answers_about_a_place_changes_only_what_it_was_asked() {
    let mut app = authenticated_app();
    let epoch = app.session_epoch;
    let (invoices, year, work) = (
        Folder::custom("f1", "Invoices"),
        Folder::custom("f2", "2026"),
        Folder::label("l1", "Work"),
    );
    let looks = [(
        "f2".to_owned(),
        crate::mail::PlaceLook {
            depth: 1,
            color: None,
        },
    )]
    .into();
    let _ = app.update(Message::FoldersLoaded(
        epoch,
        Ok(crate::mail::OwnPlaces {
            folders: vec![invoices.clone(), year.clone(), work.clone()],
            looks,
        }),
    ));

    // A refusal changes nothing, and stays to be read.
    let _ = app.update(Message::EditPlace(invoices.clone()));
    let _ = app.update(Message::PlaceName("Bills".into()));
    let taken = FolderError::Refused("taken".into());
    let _ = app.update(Message::PlaceDone(epoch, Err(taken.clone())));
    assert_eq!(app.place_dialog().unwrap().error, Some(taken));
    assert_eq!(app.folders()[0], invoices);

    let bills = Folder::custom("f1", "Bills");
    let _ = app.update(Message::PlaceDone(epoch, Ok(bills.clone())));
    assert_eq!(app.place_dialog(), None);
    assert_eq!(app.folders(), [bills.clone(), year.clone(), work.clone()]);
    assert_eq!(
        app.place_look(&year).depth,
        1,
        "what is inside stays inside"
    );

    // A folder deleted takes those inside it, and nothing else.
    let _ = app.update(Message::DeletePlace(bills.clone()));
    let _ = app.update(Message::PlaceDone(epoch, Ok(bills)));
    assert_eq!(app.folders(), [work]);
}
