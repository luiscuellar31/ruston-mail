//! Deleting for good, from Trash or Spam: only after a question, never
//! from another folder or a search, and with nothing to undo.

use super::*;

/// The demo with `id` moved to Trash and Trash listed.
fn trash_with(id: &str) -> App {
    let mut app = loaded_demo_app();
    let _ = app.update(Message::ApplyRowAction(
        id.to_owned(),
        MailAction::MoveTo(sys(MailFolder::Trash)),
    ));
    let _ = app.update(Message::SelectFolder(sys(MailFolder::Trash)));
    deliver_latest_demo_page(&mut app, 0);
    assert!(is_listed(&app, id), "{id} is in Trash");
    app
}

/// Lists the folder opened, unless the app kept its list from before.
fn list_if_asked(app: &mut App) {
    let asked = app
        .mailbox()
        .and_then(|mailbox| mailbox.status().request_in_flight());
    if let Some(request) = asked {
        deliver_demo_page(app, request, 0);
    }
}

fn delete(id: &str) -> Message {
    Message::ApplyRowAction(id.to_owned(), MailAction::DeleteForever)
}

#[test]
fn deleting_for_good_asks_first_and_takes_the_conversation_for_good() {
    let mut app = trash_with("demo-3");

    let _ = app.update(delete("demo-3"));
    assert_eq!(
        app.pending_deletion(),
        Some(&Deletion::Rows(vec!["demo-3".into()]))
    );
    assert!(is_listed(&app, "demo-3"), "nothing goes before the answer");

    // Kept, by Cancel or Escape.
    let _ = app.update(Message::CancelDeletion);
    assert_eq!(app.pending_deletion(), None);
    let _ = app.update(delete("demo-3"));
    press(&mut app, Key::Escape);
    assert_eq!(app.pending_deletion(), None);
    assert!(is_listed(&app, "demo-3"));

    let _ = app.update(delete("demo-3"));
    let _ = app.update(Message::ConfirmDeletion);
    assert_eq!(app.pending_deletion(), None);
    assert!(!is_listed(&app, "demo-3"));
    // Nothing brings it back: no undo, and it is gone from every folder.
    assert!(app.mailbox().unwrap().undo().is_none());
    assert!(
        demo_service(&app)
            .conversation_detail("demo-3", NOW)
            .is_err()
    );
    let _ = app.update(Message::SelectFolder(sys(MailFolder::Inbox)));
    deliver_latest_demo_page(&mut app, 0);
    assert!(!is_listed(&app, "demo-3"));
}

#[test]
fn nothing_is_deleted_for_good_outside_trash_or_spam() {
    let mut app = loaded_demo_app();
    let _ = app.update(delete("demo-3"));
    let _ = app.update(Message::EmptyFolder);
    assert_eq!(app.pending_deletion(), None, "the Inbox");

    // Nor from search results, which can come from any folder.
    let mut app = trash_with("demo-3");
    let _ = app.update(Message::SearchChanged("Offsite".into()));
    let _ = app.update(Message::SearchSubmitted);
    let _ = app.update(delete("demo-3"));
    let _ = app.update(Message::EmptyFolder);
    assert_eq!(app.pending_deletion(), None, "search results");
}

#[test]
fn a_question_left_open_goes_with_the_folder() {
    let mut app = trash_with("demo-3");
    let _ = app.update(delete("demo-3"));
    let _ = app.update(Message::SelectFolder(sys(MailFolder::Inbox)));
    assert_eq!(app.pending_deletion(), None);
    list_if_asked(&mut app);
    let _ = app.update(Message::ConfirmDeletion);
    let _ = app.update(Message::SelectFolder(sys(MailFolder::Trash)));
    list_if_asked(&mut app);
    assert!(is_listed(&app, "demo-3"));
}

#[test]
fn emptying_spam_asks_first_and_takes_everything_there() {
    let mut app = loaded_demo_app();
    let _ = app.update(Message::SelectFolder(sys(MailFolder::Spam)));
    list_if_asked(&mut app);
    let spam = app.mailbox().unwrap().conversations().len();
    assert!(spam > 0, "the demo has spam");
    let inbox = demo_service(&app)
        .list_conversations(&Folder::INBOX, 0, demo::PAGE_SIZE, NOW)
        .unwrap()
        .conversations
        .len();

    let _ = app.update(Message::EmptyFolder);
    assert_eq!(
        app.pending_deletion(),
        Some(&Deletion::Folder(sys(MailFolder::Spam)))
    );
    assert_eq!(app.mailbox().unwrap().conversations().len(), spam);

    let _ = app.update(Message::ConfirmDeletion);
    assert!(app.mailbox().unwrap().conversations().is_empty());
    assert_eq!(
        demo_service(&app)
            .list_conversations(&Folder::INBOX, 0, demo::PAGE_SIZE, NOW)
            .unwrap()
            .conversations
            .len(),
        inbox,
        "the Inbox keeps its mail"
    );
}

#[test]
fn emptying_says_when_proton_refuses_it_and_lists_again_when_it_is_done() {
    let mut app = loaded_demo_app();
    let _ = app.update(Message::SelectFolder(sys(MailFolder::Spam)));
    list_if_asked(&mut app);
    let epoch = app.session_epoch;
    let spam = sys(MailFolder::Spam);

    let _ = app.update(Message::FolderEmptied(
        epoch,
        spam.clone(),
        Err(MailboxError::Service),
    ));
    assert_eq!(
        app.emptying(),
        Some(&Emptying::Failed(spam.clone(), MailboxError::Service))
    );
    // A refusal belongs to the folder it was asked in.
    let _ = app.update(Message::SelectFolder(sys(MailFolder::Inbox)));
    assert_eq!(app.emptying(), None);
    list_if_asked(&mut app);

    let _ = app.update(Message::SelectFolder(spam.clone()));
    list_if_asked(&mut app);
    let _ = app.update(Message::FolderEmptied(epoch, spam.clone(), Ok(())));
    assert_eq!(app.emptying(), None);
    assert!(
        matches!(app.mailbox().unwrap().status(), ListStatus::Refreshing(_)),
        "the folder is read again"
    );
    // One from a session since ended changes nothing.
    let _ = app.update(Message::FolderEmptied(
        epoch + 1,
        spam,
        Err(MailboxError::Service),
    ));
    assert_eq!(app.emptying(), None);
}

#[test]
fn the_toolbar_asks_about_the_open_conversation_or_those_chosen() {
    let mut app = trash_with("demo-3");
    open_conversation(&mut app, "demo-3");
    let _ = app.update(Message::ApplyAction(MailAction::DeleteForever));
    assert_eq!(
        app.pending_deletion(),
        Some(&Deletion::Rows(vec!["demo-3".into()]))
    );
    let _ = app.update(Message::CancelDeletion);

    let _ = app.update(Message::SelectFolder(sys(MailFolder::Inbox)));
    list_if_asked(&mut app);
    let _ = app.update(Message::ApplyRowAction(
        "demo-4".into(),
        MailAction::MoveTo(sys(MailFolder::Trash)),
    ));
    let _ = app.update(Message::SelectFolder(sys(MailFolder::Trash)));
    list_if_asked(&mut app);
    let _ = app.update(Message::SelectThrough("demo-3".into()));
    let _ = app.update(Message::SelectThrough("demo-4".into()));
    let _ = app.update(Message::ApplyAction(MailAction::DeleteForever));
    let Some(Deletion::Rows(rows)) = app.pending_deletion() else {
        panic!("the rows chosen are asked about");
    };
    assert_eq!(rows.len(), 2);
}
