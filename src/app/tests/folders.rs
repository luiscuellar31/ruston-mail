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
    let _ = app.update(Message::NewFolderName(name.to_owned()));
    let _ = app.update(Message::CreateFolder);
}

#[test]
fn a_folder_made_from_the_sidebar_shows_there() {
    let mut app = loaded_demo_app();
    let _ = app.update(Message::NewFolder(NewFolderFor::Itself));
    let naming = app.new_folder().expect("the folder waits for its name");
    assert!(!naming.can_create(), "nothing to make it with yet");
    // Nothing is asked of Proton for a name of spaces.
    create_folder_named(&mut app, "   ");
    assert!(app.new_folder().is_some());
    assert!(demo_service(&app).own_places().folders.len() == demo::own_places().folders.len());

    create_folder_named(&mut app, "  Taxes ");

    assert_eq!(app.new_folder(), None);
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
        let refused = app.new_folder().expect("the name stays to be changed");
        assert_eq!(refused.name, taken);
        assert!(!refused.creating);
        assert!(matches!(refused.error, Some(FolderError::Refused(_))));
    }

    // Another name is another try, and Escape gives the folder up.
    let _ = app.update(Message::NewFolderName("Taxes".into()));
    assert_eq!(app.new_folder().unwrap().error, None);
    press(&mut app, Key::Escape);
    assert_eq!(app.new_folder(), None);
    assert!(app.folders().iter().all(|place| place.name() != "Taxes"));
}

#[test]
fn a_folder_made_for_mail_takes_it() {
    let mut app = loaded_demo_app();
    assert!(is_listed(&app, "demo-3"));
    let _ = app.update(Message::NewFolder(NewFolderFor::Row("demo-3".into())));
    assert_eq!(app.new_folder().map(NewFolder::moving), Some(1));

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
    assert_eq!(app.new_folder(), None);
}

#[test]
fn what_proton_answers_about_a_new_folder_reaches_only_its_session() {
    let mut app = authenticated_app();
    let epoch = app.session_epoch;
    let _ = app.update(Message::NewFolder(NewFolderFor::Itself));
    let _ = app.update(Message::NewFolderName("Taxes".into()));

    // A failure keeps the name, with the reason, for another try.
    let lost = FolderError::Mailbox(MailboxError::Connection);
    let _ = app.update(Message::FolderCreated(epoch, Err(lost.clone())));
    let failed = app.new_folder().expect("the name stays");
    assert_eq!((failed.name.as_str(), failed.creating), ("Taxes", false));
    assert_eq!(failed.error, Some(lost));

    // An answer for a session since closed makes nothing here.
    let folder = Folder::custom("f1", "Taxes");
    let _ = app.update(Message::FolderCreated(epoch + 1, Ok(folder.clone())));
    assert!(app.folders().is_empty());

    let _ = app.update(Message::FolderCreated(epoch, Ok(folder.clone())));
    assert_eq!(app.folders(), [folder]);
    assert_eq!(app.new_folder(), None);

    // A session Proton no longer takes ends, as for anything else.
    let _ = app.update(Message::NewFolder(NewFolderFor::Itself));
    let expired = FolderError::Mailbox(MailboxError::SessionExpired);
    let _ = app.update(Message::FolderCreated(epoch, Err(expired)));
    assert!(!app.auth_state().is_authenticated());
    assert_eq!(app.new_folder(), None);
}
