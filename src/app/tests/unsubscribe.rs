//! Leaving a mailing list: each way it offers, and nothing before the person
//! says so.

use super::*;
use crate::accounts::SignWith;
use crate::mail::Unsubscribe;

/// The demo conversations from a list left in one step, by writing to it,
/// and on its page.
const NEWSLETTER: &str = "Neighborhood Newsletter";
const GARDEN: &str = "Community Garden Club";

/// The demo with two pages of its Inbox listed, which reach the newsletter.
fn two_pages() -> App {
    let mut app = loaded_demo_app();
    let _ = app.update(Message::LoadMoreConversations);
    deliver_latest_demo_page(&mut app, 1);
    app
}

/// Opens the mail listed from `sender`, and gives the ID of its
/// message and the way to leave its list.
fn open_from(app: &mut App, sender: &str) -> (String, Option<Unsubscribe>) {
    let id = app
        .mailbox()
        .unwrap()
        .visible_conversations()
        .find(|row| row.correspondents.as_deref() == Some(sender))
        .expect("the demo has mail from it")
        .id
        .clone();
    open_conversation(app, &id);
    let message = &app.mailbox().unwrap().reader().unwrap().detail().messages[0];
    (message.id.clone(), message.unsubscribe.clone())
}

/// The way the open conversation's only message says its list is left.
fn offered(app: &App) -> Option<Unsubscribe> {
    app.mailbox().unwrap().reader().unwrap().detail().messages[0]
        .unsubscribe
        .clone()
}

fn deliver(app: &mut App, message_id: &str, result: Result<(), MailboxError>) {
    let epoch = app.session_epoch;
    let _ = app.update(Message::Unsubscribed(epoch, message_id.into(), result));
}

#[test]
fn a_list_left_in_one_step_is_asked_only_once_confirmed() {
    let mut app = two_pages();
    let (id, way) = open_from(&mut app, NEWSLETTER);
    assert_eq!(way, Some(Unsubscribe::OneClick));

    // The question waits; Cancel and Escape drop it, and nothing is asked.
    let effects = app.update(Message::Unsubscribe(id.clone()));
    assert_eq!(effects.units(), 0);
    assert!(app.pending_unsubscribe().is_some());
    let _ = app.update(Message::CancelUnsubscribe);
    assert_eq!(app.update(Message::ConfirmUnsubscribe).units(), 0);
    let _ = app.update(Message::Unsubscribe(id.clone()));
    press(&mut app, Key::Escape);
    assert!(app.pending_unsubscribe().is_none());
    assert!(app.mailbox().unwrap().reader().is_some(), "the mail stays");

    let _ = app.update(Message::Unsubscribe(id.clone()));
    assert_eq!(app.update(Message::ConfirmUnsubscribe).units(), 1);
    assert_eq!(app.unsubscribing(), Some(id.as_str()));
    // One at a time.
    let _ = app.update(Message::Unsubscribe(id.clone()));
    assert!(app.pending_unsubscribe().is_none());

    // Refused, the list can be asked again.
    deliver(&mut app, &id, Err(MailboxError::Service));
    assert_eq!(app.notice(), Some(&Notice::NotUnsubscribed));
    assert_eq!(offered(&app), Some(Unsubscribe::OneClick));

    let _ = app.update(Message::Unsubscribe(id.clone()));
    let _ = app.update(Message::ConfirmUnsubscribe);
    deliver(&mut app, &id, Ok(()));
    assert_eq!(app.notice(), Some(&Notice::Unsubscribed));
    assert_eq!(app.unsubscribing(), None);
    assert_eq!(offered(&app), Some(Unsubscribe::Done));
    // Left already: there is nothing more to ask.
    let _ = app.update(Message::Unsubscribe(id));
    assert!(app.pending_unsubscribe().is_none());
}

#[test]
fn an_answer_for_a_session_that_ended_is_dropped() {
    let mut app = two_pages();
    let (id, _) = open_from(&mut app, NEWSLETTER);
    let epoch = app.session_epoch;
    let _ = app.update(Message::Unsubscribe(id.clone()));
    let _ = app.update(Message::ConfirmUnsubscribe);
    app.close_mailbox(None);

    let _ = app.update(Message::Unsubscribed(epoch, id, Ok(())));

    assert_eq!(app.notice(), None);
    assert_eq!(app.unsubscribing(), None);
}

#[test]
fn a_list_that_takes_a_message_has_it_written_and_left_to_send() {
    let mut app = loaded_demo_app();
    let _ = app.update(Message::SetSignature("Sent by Demo".into()));
    let _ = app.update(Message::SetSignWith(Some(SignWith::Own)));
    let (id, way) = open_from(&mut app, GARDEN);
    assert!(matches!(way, Some(Unsubscribe::Mail { .. })));

    let _ = app.update(Message::Unsubscribe(id.clone()));

    let draft = app.compose().expect("the message to the list");
    assert_eq!(draft.field(ComposeField::To), "leave@garden.example.org");
    assert_eq!(draft.field(ComposeField::Subject), "unsubscribe volunteers");
    assert_eq!(draft.field(ComposeField::Body), "Unsubscribe", "unsigned");
    assert!(!draft.in_flight(), "nothing goes on its own");
    assert_eq!(
        offered(&app),
        way,
        "writing it is not having left the list yet"
    );

    // A message being written is never replaced.
    let _ = app.update(Message::ComposeChanged(
        ComposeField::Subject,
        "Mine".into(),
    ));
    let _ = app.update(Message::Unsubscribe(id));
    let draft = app.compose().unwrap();
    assert_eq!(draft.field(ComposeField::Subject), "Mine");
}

#[test]
fn a_lists_page_waits_for_a_yes_even_when_links_open_without_asking() {
    let mut app = loaded_demo_app();
    let _ = app.update(Message::SetConfirmLinks(false));
    let _ = app.update(Message::SelectFolder(sys(MailFolder::Archive)));
    deliver_latest_demo_page(&mut app, 0);
    let (id, way) = open_from(&mut app, "newsletter@example.org");

    let effects = app.update(Message::Unsubscribe(id));

    assert_eq!(effects.units(), 0);
    let page = app.pending_link().expect("the question");
    assert_eq!(way, Some(Unsubscribe::Page(page.url.clone())));
    assert_eq!(page.target, "library.example.org");
}
