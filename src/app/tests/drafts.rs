//! Drafts kept in Proton: a written message saved in Drafts, and a draft
//! opened from there to go on writing it, send it or save it again.

use super::auto_delete::settle;
use super::*;
use crate::mail::{ListFilter, ListOrder, OpenDraft, SavedFile, SummaryKind};

/// How many conversations the demo's `folder` holds.
async fn held(app: &App, folder: MailFolder) -> u32 {
    let backend = app.backend.clone().unwrap();
    backend
        .list_conversations(&sys(folder), ListFilter::All, ListOrder::NewestFirst, 0, 50)
        .await
        .unwrap()
        .total
}

/// The ID of the draft the demo ships that answers Riley.
async fn shipped_draft(app: &App) -> String {
    let backend = app.backend.clone().unwrap();
    let page = backend
        .list_conversations(
            &sys(MailFolder::Drafts),
            ListFilter::All,
            ListOrder::NewestFirst,
            0,
            50,
        )
        .await
        .unwrap();
    let row = page
        .conversations
        .iter()
        .find(|row| {
            row.subject
                .as_deref()
                .is_some_and(|s| s.contains("translation"))
        })
        .unwrap();
    let detail = backend
        .conversation_detail(SummaryKind::Conversation, &row.id, 1)
        .await
        .unwrap();
    let draft = detail.messages.last().unwrap();
    assert!(draft.is_draft);
    draft.id.clone()
}

/// Opens the demo's shipped draft in the composer.
async fn open_shipped_draft(app: &mut App) -> String {
    let id = shipped_draft(app).await;
    let effects = app.update(Message::EditDraft(id.clone()));
    settle(app, effects).await;
    id
}

/// A draft Proton hands over, as `Message::DraftOpened` carries it.
fn hand_over(app: &mut App, draft: OpenDraft) {
    let epoch = app.session_epoch;
    let _ = app.update(Message::DraftOpened(epoch, Ok(draft)));
}

#[tokio::test]
async fn a_written_message_is_saved_in_drafts_and_put_away() {
    let mut app = loaded_demo_app();
    let before = held(&app, MailFolder::Drafts).await;
    write(&mut app, "alex@example.com");

    let effects = app.update(Message::SaveDraft);
    assert_eq!(app.compose().map(Compose::sending), Some(Sending::Saving));
    // On its way to Drafts it is out of the writer's hands, as when sent.
    let _ = app.update(Message::ComposeChanged(ComposeField::Body, "more".into()));
    assert_eq!(
        app.compose().unwrap().field(ComposeField::Body),
        "See you then."
    );
    settle(&mut app, effects).await;

    assert!(app.compose().is_none());
    assert_eq!(
        app.notice(),
        Some(&Notice::DraftSaved {
            send_options_dropped: false
        })
    );
    assert_eq!(held(&app, MailFolder::Drafts).await, before + 1);
    assert_eq!(held(&app, MailFolder::Sent).await, {
        let (fresh, _) = App::boot(true, Settings::default());
        held(&fresh, MailFolder::Sent).await
    });
}

#[tokio::test]
async fn a_draft_needs_no_recipient_but_no_piece_of_one_is_dropped_unseen() {
    let mut app = loaded_demo_app();
    let _ = app.update(Message::OpenCompose);
    assert!(!app.compose().unwrap().can_save(), "nothing is written yet");

    let _ = app.update(Message::ComposeChanged(ComposeField::Body, "Notes".into()));
    assert!(app.compose().unwrap().can_save());

    let _ = app.update(Message::ComposeChanged(
        ComposeField::To,
        "half-typed".into(),
    ));
    assert!(!app.compose().unwrap().can_save());
    assert_eq!(app.update(Message::SaveDraft).units(), 0);
    assert_eq!(app.compose().map(Compose::sending), Some(Sending::Writing));
}

#[tokio::test]
async fn a_saved_draft_says_when_it_left_a_password_or_an_expiration_behind() {
    let mut app = loaded_demo_app();
    write(&mut app, "alex@example.com");
    let _ = app.update(Message::ComposeExpiration(Some(3_600)));

    let effects = app.update(Message::SaveDraft);
    settle(&mut app, effects).await;

    assert_eq!(
        app.notice(),
        Some(&Notice::DraftSaved {
            send_options_dropped: true
        })
    );
}

#[tokio::test]
async fn a_draft_that_could_not_be_saved_stays_open_and_says_so() {
    let mut app = loaded_demo_app();
    write(&mut app, "alex@example.com");
    let _ = app.update(Message::SaveDraft);
    let (epoch, compose) = (app.session_epoch, app.compose().unwrap().id());

    let _ = app.update(Message::DraftWritten(
        epoch,
        compose,
        true,
        Err(SendError::Mailbox(MailboxError::Connection)),
    ));

    let Some(Sending::SaveFailed(error)) = app.compose().map(Compose::sending) else {
        panic!("the draft closed, or does not say it was not saved");
    };
    assert!(error.save_message().contains("draft was not saved"));
    // Writing on clears it, and it can be saved again.
    let _ = app.update(Message::ComposeChanged(ComposeField::Body, "again".into()));
    assert_eq!(app.compose().map(Compose::sending), Some(Sending::Writing));
}

#[tokio::test]
async fn a_draft_opens_from_drafts_as_it_was_written() {
    let mut app = loaded_demo_app();
    open_shipped_draft(&mut app).await;

    let compose = app.compose().unwrap();
    assert!(compose.continues_draft());
    assert_eq!(
        compose.field(ComposeField::Subject),
        "Re: Draft proposal for the translation workflow"
    );
    assert!(compose.field(ComposeField::Body).starts_with("Hi Riley,"));
    assert!(!compose.field(ComposeField::To).is_empty());
    assert!(compose.asks_for_subject());
    // As it was saved, it closes without a question and stays in Drafts.
    assert!(compose.is_untouched());
    let before = held(&app, MailFolder::Drafts).await;
    let _ = app.update(Message::CloseCompose);
    assert!(app.compose().is_none());
    assert_eq!(held(&app, MailFolder::Drafts).await, before);
}

#[tokio::test]
async fn a_draft_from_drafts_is_the_one_sent_and_leaves_drafts() {
    let mut app = loaded_demo_app();
    let (drafts, sent) = (
        held(&app, MailFolder::Drafts).await,
        held(&app, MailFolder::Sent).await,
    );
    open_shipped_draft(&mut app).await;
    let _ = app.update(Message::ComposeChanged(
        ComposeField::Subject,
        "Friday's review".into(),
    ));

    let effects = app.update(Message::Send);
    settle(&mut app, effects).await;

    assert!(app.compose().is_none());
    assert_eq!(app.notice(), Some(&Notice::Sent));
    // The reader no longer offers to edit a draft that went.
    assert!(matches!(
        app.mailbox().unwrap().reader_state(),
        ReaderState::Empty
    ));
    // No second message was made: the draft itself went.
    assert_eq!(held(&app, MailFolder::Drafts).await, drafts - 1);
    assert_eq!(held(&app, MailFolder::Sent).await, sent + 1);
}

#[tokio::test]
async fn a_changed_draft_is_written_again_in_place() {
    let mut app = loaded_demo_app();
    let drafts = held(&app, MailFolder::Drafts).await;
    let id = open_shipped_draft(&mut app).await;
    let _ = app.update(Message::ComposeChanged(
        ComposeField::Body,
        "Shorter.".into(),
    ));
    // Changed, closing it asks first.
    let _ = app.update(Message::CloseCompose);
    assert!(app.compose().unwrap().confirming_discard());

    let effects = app.update(Message::SaveDraft);
    settle(&mut app, effects).await;

    assert!(app.compose().is_none());
    assert_eq!(held(&app, MailFolder::Drafts).await, drafts);
    let saved = app.backend.clone().unwrap().open_draft(&id).await.unwrap();
    assert_eq!(saved.text, "Shorter.");
}

#[tokio::test]
async fn one_draft_is_written_at_a_time_and_one_asked_for_twice_opens_once() {
    let mut app = loaded_demo_app();
    let id = open_shipped_draft(&mut app).await;
    let opened = app.compose().unwrap().id();

    // The same draft again: it is already open.
    assert_eq!(app.update(Message::EditDraft(id)).units(), 0);
    assert_eq!(app.compose().unwrap().id(), opened);
    assert!(!app.compose().unwrap().asked_again());

    // Another one waits for this one to be sent, saved or closed.
    assert_eq!(app.update(Message::EditDraft("demo-0-0".into())).units(), 0);
    assert!(app.compose().unwrap().asked_again());
}

#[tokio::test]
async fn a_draft_that_cannot_be_opened_says_so() {
    let mut app = loaded_demo_app();

    // A received message is no draft.
    let effects = app.update(Message::EditDraft("demo-0-0".into()));
    settle(&mut app, effects).await;

    assert!(app.compose().is_none());
    assert_eq!(app.notice(), Some(&Notice::DraftNotOpened));
}

#[test]
fn a_drafts_new_files_join_it_one_by_one_before_it_is_saved() {
    let mut app = loaded_demo_app();
    hand_over(
        &mut app,
        OpenDraft {
            id: "draft-1".into(),
            text: "Minutes attached.".into(),
            files: vec![SavedFile {
                id: "file-1".into(),
                name: "agenda.pdf".into(),
                size: 10,
            }],
            ..OpenDraft::default()
        },
    );
    let compose = app.compose().unwrap().id();
    let (first, second) = (
        PathBuf::from("/tmp/minutes.txt"),
        PathBuf::from("/tmp/budget.txt"),
    );
    let _ = app.update(Message::AddComposeAttachments(
        compose,
        vec![first.clone(), second.clone()],
    ));

    // The files go first, on their own.
    assert_eq!(app.update(Message::SaveDraft).units(), 1);
    let epoch = app.session_epoch;
    let _ = app.update(Message::DraftFilesAttached(
        epoch,
        compose,
        vec![(first, "file-2".into())],
        Err(SendError::MissingAttachment("budget.txt".into())),
    ));

    // The one that joined the draft is its own now, and is not uploaded
    // again; the one that did not is still to attach.
    let draft = app.compose().unwrap();
    let saved: Vec<&str> = draft
        .saved_files()
        .iter()
        .map(|f| f.name.as_str())
        .collect();
    assert_eq!(saved, ["agenda.pdf", "minutes.txt"]);
    assert_eq!(draft.attachments(), std::slice::from_ref(&second));
    assert!(matches!(draft.sending(), Sending::SaveFailed(_)));

    // Once every file is on it, the draft itself is written.
    let _ = app.update(Message::ComposeChanged(ComposeField::Body, "Again.".into()));
    assert_eq!(app.update(Message::SaveDraft).units(), 1);
    let effects = app.update(Message::DraftFilesAttached(
        epoch,
        compose,
        vec![(second, "file-3".into())],
        Ok(()),
    ));
    assert_eq!(effects.units(), 1);
    assert!(app.compose().unwrap().attachments().is_empty());
    assert_eq!(app.compose().map(Compose::sending), Some(Sending::Saving));
}

#[test]
fn a_draft_with_files_stays_written_from_its_own_address() {
    let mut app = loaded_demo_app();
    let own = app.backend.as_ref().unwrap().addresses();
    assert!(own.len() > 1, "the demo account has several addresses");
    hand_over(
        &mut app,
        OpenDraft {
            id: "draft-1".into(),
            from: Some(own[1].email.clone()),
            files: vec![SavedFile {
                id: "file-1".into(),
                name: "agenda.pdf".into(),
                size: 10,
            }],
            ..OpenDraft::default()
        },
    );

    let compose = app.compose().unwrap();
    assert_eq!(compose.sender(), Some(own[1].email.as_str()));
    assert!(compose.sender_choices().is_empty());
}

#[tokio::test]
async fn a_draft_whose_sender_changed_is_written_from_it_before_it_takes_files() {
    for ask in [Message::SaveDraft, Message::Send] {
        let mut app = loaded_demo_app();
        let own = app.backend.as_ref().unwrap().addresses();
        hand_over(
            &mut app,
            OpenDraft {
                id: "draft-1".into(),
                from: Some(own[1].email.clone()),
                to: vec!["friend@proton.me".into()],
                ..OpenDraft::default()
            },
        );
        let compose = app.compose().unwrap().id();
        let _ = app.update(Message::ComposeSender(own[0].email.clone()));
        let _ = app.update(Message::AddComposeAttachments(
            compose,
            vec![PathBuf::from("/tmp/minutes.txt")],
        ));

        // Files are encrypted to the address Proton holds it written from,
        // so that changes first, and only once.
        let write = app.update(ask);
        assert!(matches!(
            asked(write).await,
            Message::DraftWritten(_, _, false, _)
        ));
        let written =
            Message::DraftWritten(app.session_epoch, compose, false, Ok("draft-1".into()));
        assert!(matches!(
            asked(app.update(written)).await,
            Message::DraftFilesAttached(..)
        ));
    }
}

#[test]
fn a_draft_not_known_to_be_written_before_its_files_is_not_said_to_have_gone() {
    let mut app = loaded_demo_app();
    let own = app.backend.as_ref().unwrap().addresses();
    hand_over(
        &mut app,
        OpenDraft {
            id: "draft-1".into(),
            from: Some(own[1].email.clone()),
            to: vec!["friend@proton.me".into()],
            ..OpenDraft::default()
        },
    );
    let compose = app.compose().unwrap().id();
    let _ = app.update(Message::ComposeSender(own[0].email.clone()));
    let _ = app.update(Message::AddComposeAttachments(
        compose,
        vec![PathBuf::from("/tmp/minutes.txt")],
    ));

    let _ = app.update(Message::Send);
    let _ = app.update(Message::DraftWritten(
        app.session_epoch,
        compose,
        false,
        Err(SendError::Unconfirmed),
    ));

    assert_eq!(
        app.compose().map(Compose::sending),
        Some(Sending::Failed(SendError::Mailbox(
            MailboxError::Connection
        )))
    );
}

#[test]
fn a_saved_forward_keeps_its_address_until_its_files_are_known() {
    let mut app = loaded_demo_app();
    open_conversation(&mut app, "demo-0");
    let _ = app.update(Message::Answer {
        message_id: "demo-0-2".into(),
        kind: AnswerKind::Forward,
    });
    let _ = app.update(Message::ComposeChanged(ComposeField::Body, "See.".into()));
    let compose = app.compose().unwrap();
    assert!(!compose.sender_choices().is_empty());
    let id = compose.id();
    let epoch = app.session_epoch;

    let _ = app.update(Message::SaveDraft);
    let _ = app.update(Message::DraftWritten(epoch, id, true, Ok("draft-1".into())));
    let _ = app.update(Message::DraftFilesRead(
        epoch,
        id,
        Err(MailboxError::Connection),
    ));

    // Proton may have copied files to it, keyed to the address it has.
    assert!(app.compose().unwrap().sender_choices().is_empty());
}

fn saved_file(id: &str, name: &str) -> SavedFile {
    SavedFile {
        id: id.into(),
        name: name.into(),
        size: 10,
    }
}

/// What the one request in `effects` answers, which says what was asked.
async fn asked(effects: Effects) -> Message {
    let mut effects = effects.into_iter();
    let (Some(Effect::Future(work)), None) = (effects.next(), effects.next()) else {
        panic!("not one request");
    };
    work.await
}

/// A draft from Drafts holding two files, open in the composer.
fn open_with_two_files(app: &mut App) -> ComposeId {
    hand_over(
        app,
        OpenDraft {
            id: "draft-1".into(),
            text: "Minutes attached.".into(),
            files: vec![
                saved_file("file-1", "agenda.pdf"),
                saved_file("file-2", "budget.pdf"),
            ],
            ..OpenDraft::default()
        },
    );
    app.compose().unwrap().id()
}

#[tokio::test]
async fn a_file_taken_off_a_draft_leaves_it_before_the_draft_is_written() {
    let mut app = loaded_demo_app();
    let compose = open_with_two_files(&mut app);
    let epoch = app.session_epoch;

    // Nothing is asked of Proton yet: the draft is only changed.
    assert_eq!(app.update(Message::RemoveSavedFile(0)).units(), 0);
    let draft = app.compose().unwrap();
    assert_eq!(draft.saved_files().len(), 1);
    assert_eq!(draft.saved_files()[0].name, "budget.pdf");
    assert!(!draft.is_untouched());
    // Its files are still keyed to the address it was written from.
    assert!(draft.sender_choices().is_empty());

    // Saving takes the file off first; what stops that leaves the draft
    // open, and the file is taken off again with the next save.
    assert_eq!(app.update(Message::SaveDraft).units(), 1);
    let _ = app.update(Message::DraftFilesRemoved(
        epoch,
        compose,
        Vec::new(),
        Err(SendError::Mailbox(MailboxError::Connection)),
    ));
    assert!(matches!(
        app.compose().unwrap().sending(),
        Sending::SaveFailed(_)
    ));
    assert!(!app.compose().unwrap().is_untouched());

    // Whether it left is not known, so the draft's files are read first.
    let again = app.update(Message::SaveDraft);
    assert!(matches!(asked(again).await, Message::DraftFilesRead(..)));
    let again = app.update(Message::DraftFilesRead(
        epoch,
        compose,
        Ok(vec![
            saved_file("file-1", "agenda.pdf"),
            saved_file("file-2", "budget.pdf"),
        ]),
    ));
    assert!(matches!(
        asked(again).await,
        Message::DraftFilesRemoved(_, _, gone, _) if gone == ["file-1"]
    ));
    let written = app.update(Message::DraftFilesRemoved(
        epoch,
        compose,
        vec!["file-1".into()],
        Ok(()),
    ));
    // Gone from it, the draft itself is written.
    assert_eq!(written.units(), 1);
    assert_eq!(app.compose().map(Compose::sending), Some(Sending::Saving));
}

#[tokio::test]
async fn a_file_already_gone_from_a_draft_does_not_hold_it_back() {
    let mut app = loaded_demo_app();
    let compose = open_with_two_files(&mut app);
    let epoch = app.session_epoch;
    let _ = app.update(Message::RemoveSavedFile(0));
    let _ = app.update(Message::SaveDraft);
    // Proton took it off, and its answer was lost.
    let _ = app.update(Message::DraftFilesRemoved(
        epoch,
        compose,
        Vec::new(),
        Err(SendError::Mailbox(MailboxError::Connection)),
    ));

    let _ = app.update(Message::SaveDraft);
    let written = app.update(Message::DraftFilesRead(
        epoch,
        compose,
        Ok(vec![saved_file("file-2", "budget.pdf")]),
    ));

    assert!(matches!(
        asked(written).await,
        Message::DraftWritten(_, _, false, _)
    ));
    assert_eq!(app.compose().unwrap().saved_files().len(), 1);
}

/// Attaches minutes.txt to a draft that holds two files, whose upload gets
/// no answer: the draft's composer and the file.
fn upload_with_no_answer(app: &mut App) -> (ComposeId, PathBuf) {
    let compose = open_with_two_files(app);
    let minutes = PathBuf::from("/tmp/minutes.txt");
    let _ = app.update(Message::AddComposeAttachments(
        compose,
        vec![minutes.clone()],
    ));
    let _ = app.update(Message::SaveDraft);
    let epoch = app.session_epoch;
    let _ = app.update(Message::DraftFilesAttached(
        epoch,
        compose,
        Vec::new(),
        Err(SendError::Mailbox(MailboxError::Connection)),
    ));
    (compose, minutes)
}

/// The files Proton holds once that upload arrived all the same, and
/// another joined them from the web.
fn held_with_the_copy() -> Vec<SavedFile> {
    vec![
        saved_file("file-1", "agenda.pdf"),
        saved_file("file-2", "budget.pdf"),
        saved_file("file-3", "minutes.txt"),
        saved_file("file-4", "notes.txt"),
    ]
}

#[tokio::test]
async fn a_file_whose_upload_got_no_answer_is_on_the_draft_once() {
    let mut app = loaded_demo_app();
    let (compose, minutes) = upload_with_no_answer(&mut app);
    let epoch = app.session_epoch;

    let again = app.update(Message::SaveDraft);
    assert!(matches!(asked(again).await, Message::DraftFilesRead(..)));
    // The copy that arrived comes off, and the file goes up again.
    let copy = app.update(Message::DraftFilesRead(
        epoch,
        compose,
        Ok(held_with_the_copy()),
    ));
    assert!(matches!(
        asked(copy).await,
        Message::DraftFilesRemoved(_, _, gone, _) if gone == ["file-3"]
    ));
    let upload = app.update(Message::DraftFilesRemoved(
        epoch,
        compose,
        vec!["file-3".into()],
        Ok(()),
    ));
    assert_eq!(upload.units(), 1);
    let draft = app.compose().unwrap();
    let saved: Vec<&str> = draft.saved_files().iter().map(|f| f.id.as_str()).collect();
    assert_eq!(saved, ["file-1", "file-2", "file-4"]);
    assert_eq!(draft.attachments(), [minutes]);
}

#[tokio::test]
async fn a_file_taken_off_after_its_upload_got_no_answer_does_not_go() {
    let mut app = loaded_demo_app();
    let (compose, _) = upload_with_no_answer(&mut app);
    let epoch = app.session_epoch;
    let _ = app.update(Message::RemoveComposeAttachment(0));

    let _ = app.update(Message::SaveDraft);
    let copy = app.update(Message::DraftFilesRead(
        epoch,
        compose,
        Ok(held_with_the_copy()),
    ));

    assert!(matches!(
        asked(copy).await,
        Message::DraftFilesRemoved(_, _, gone, _) if gone == ["file-3"]
    ));
}

#[tokio::test]
async fn an_upload_the_session_ended_on_is_looked_for_after_signing_in_again() {
    let mut app = App::signed_in_as("user-1", "alex@proton.me");
    let backend = app.backend.clone().unwrap();
    let compose = open_with_two_files(&mut app);
    let _ = app.update(Message::AddComposeAttachments(
        compose,
        vec![PathBuf::from("/tmp/minutes.txt")],
    ));
    let _ = app.update(Message::SaveDraft);

    app.close_mailbox(Some(AuthError::SessionExpired));
    let _ = app.open_mailbox(
        backend,
        Some("alex@proton.me".into()),
        Some("user-1".into()),
    );

    let again = app.update(Message::SaveDraft);
    assert!(matches!(asked(again).await, Message::DraftFilesRead(..)));
}

#[tokio::test]
async fn discarding_a_draft_whose_upload_got_no_answer_reads_what_it_holds() {
    let mut app = loaded_demo_app();
    let _ = upload_with_no_answer(&mut app);

    let effects = app.update(Message::DiscardCompose);

    // The demo has no such draft, so what became of the file is not known,
    // and leaving it there unsaid would be a lie.
    settle(&mut app, effects).await;
    assert_eq!(
        app.notice(),
        Some(&Notice::DraftLeftBehind { whole: false })
    );
}

#[tokio::test]
async fn discarding_the_changes_to_a_draft_takes_off_the_files_added_since() {
    let mut app = loaded_demo_app();
    let compose = open_with_two_files(&mut app);
    let epoch = app.session_epoch;
    let added = PathBuf::from("/tmp/minutes.txt");
    let _ = app.update(Message::AddComposeAttachments(compose, vec![added.clone()]));
    let _ = app.update(Message::SaveDraft);
    let _ = app.update(Message::DraftFilesAttached(
        epoch,
        compose,
        vec![(added, "file-3".into())],
        Ok(()),
    ));
    // The file is on the draft, but the draft could not be written.
    let _ = app.update(Message::DraftWritten(
        epoch,
        compose,
        false,
        Err(SendError::Mailbox(MailboxError::Connection)),
    ));
    assert_eq!(app.compose().unwrap().saved_files().len(), 3);

    let _ = app.update(Message::CloseCompose);
    assert!(app.compose().unwrap().confirming_discard());
    let effects = app.update(Message::DiscardCompose);

    // The message closes at once; leaving waits for Proton to let go.
    assert!(app.compose().is_none());
    assert_eq!(effects.units(), 1);
    assert_eq!(app.unsent_changes(), 1);
    settle(&mut app, effects).await;
    assert_eq!(app.unsent_changes(), 0);
    assert_eq!(app.notice(), None);
}

#[test]
fn a_draft_closed_as_it_was_opened_asks_nothing_of_proton() {
    let mut app = loaded_demo_app();
    open_with_two_files(&mut app);

    assert_eq!(app.update(Message::CloseCompose).units(), 0);
    assert!(app.compose().is_none());
    assert_eq!(app.unsent_changes(), 0);
}

#[test]
fn what_could_not_be_taken_back_from_drafts_is_said() {
    let mut app = loaded_demo_app();
    let epoch = app.session_epoch;

    let _ = app.update(Message::DraftDiscarded(epoch, true, false));

    assert_eq!(app.notice(), Some(&Notice::DraftLeftBehind { whole: true }));
}

/// Runs what `effects` ask for and all that follows from it, where
/// `settle` stops at the first answers.
async fn run_all(app: &mut App, effects: Effects) {
    let mut waiting = vec![effects];
    while let Some(effects) = waiting.pop() {
        for effect in effects.into_iter() {
            match effect {
                Effect::Future(work) => {
                    let message = work.await;
                    waiting.push(app.update(message));
                }
                Effect::Background(work) => work.await,
                _ => {}
            }
        }
    }
}

#[test]
fn closing_asks_about_a_written_message_unless_settings_say_to_save_it() {
    assert!(!Settings::default().save_drafts_on_close);
    let mut app = loaded_demo_app();
    write(&mut app, "alex@example.com");

    assert_eq!(app.update(Message::CloseCompose).units(), 0);
    assert!(app.compose().unwrap().confirming_discard());
    assert_eq!(app.compose().map(Compose::sending), Some(Sending::Writing));
}

#[tokio::test]
async fn closing_a_written_message_saves_it_without_asking_when_settings_say_so() {
    let mut app = loaded_demo_app();
    let _ = app.update(Message::SetSaveDraftsOnClose(true));
    let before = held(&app, MailFolder::Drafts).await;
    write(&mut app, "alex@example.com");

    let effects = app.update(Message::CloseCompose);
    assert!(!app.compose().unwrap().confirming_discard());
    assert_eq!(app.compose().map(Compose::sending), Some(Sending::Saving));
    run_all(&mut app, effects).await;

    assert!(app.compose().is_none());
    assert!(matches!(app.notice(), Some(Notice::DraftSaved { .. })));
    assert_eq!(held(&app, MailFolder::Drafts).await, before + 1);

    // A piece of an address that saving would drop is asked about instead,
    // and so is Discard, which never saves.
    write(&mut app, "half-typed");
    let _ = app.update(Message::CloseCompose);
    assert!(app.compose().unwrap().confirming_discard());
    let _ = app.update(Message::DiscardCompose);
    write(&mut app, "alex@example.com");
    assert_eq!(app.update(Message::AskToDiscard).units(), 0);
    assert!(app.compose().unwrap().confirming_discard());
    assert_eq!(held(&app, MailFolder::Drafts).await, before + 1);

    // A message sent is not kept in Drafts as well.
    let _ = app.update(Message::CancelDiscard);
    let sent = app.update(Message::Send);
    run_all(&mut app, sent).await;
    assert!(app.compose().is_none());
    assert_eq!(app.notice(), Some(&Notice::Sent));
    assert_eq!(held(&app, MailFolder::Drafts).await, before + 1);
}

#[tokio::test]
async fn a_draft_opened_and_changed_is_written_again_on_closing_when_settings_say_so() {
    let mut app = loaded_demo_app();
    let _ = app.update(Message::SetSaveDraftsOnClose(true));
    let drafts = held(&app, MailFolder::Drafts).await;
    let id = open_shipped_draft(&mut app).await;
    let _ = app.update(Message::ComposeChanged(
        ComposeField::Body,
        "Shorter.".into(),
    ));

    let effects = app.update(Message::CloseCompose);
    run_all(&mut app, effects).await;

    assert!(app.compose().is_none());
    assert_eq!(held(&app, MailFolder::Drafts).await, drafts);
    let saved = app.backend.clone().unwrap().open_draft(&id).await.unwrap();
    assert_eq!(saved.text, "Shorter.");
}

#[tokio::test]
async fn discarding_a_message_deletes_the_draft_a_save_left_half_done() {
    let mut app = loaded_demo_app();
    let before = held(&app, MailFolder::Drafts).await;
    write(&mut app, "alex@example.com");
    let compose = app.compose().unwrap().id();
    // A file that is not there: the draft is made, and the file stops it.
    let _ = app.update(Message::AddComposeAttachments(
        compose,
        vec![PathBuf::from("/nonexistent/ruston-test/minutes.txt")],
    ));
    let effects = app.update(Message::SaveDraft);
    run_all(&mut app, effects).await;

    let draft = app.compose().unwrap();
    assert!(matches!(draft.sending(), Sending::SaveFailed(_)));
    assert!(draft.has_own_draft());
    assert!(!draft.continues_draft());
    assert_eq!(held(&app, MailFolder::Drafts).await, before + 1);

    // Discard asks, and the draft goes with the message.
    let _ = app.update(Message::AskToDiscard);
    assert!(app.compose().unwrap().confirming_discard());
    let effects = app.update(Message::DiscardCompose);
    assert!(app.compose().is_none());
    assert_eq!(app.unsent_changes(), 1);
    run_all(&mut app, effects).await;

    assert_eq!(app.unsent_changes(), 0);
    assert_eq!(held(&app, MailFolder::Drafts).await, before);
    assert_eq!(app.notice(), None);
}

#[tokio::test]
async fn a_reply_saved_again_quotes_the_original_once() {
    let mut app = loaded_demo_app();
    let before = held(&app, MailFolder::Drafts).await;
    open_conversation(&mut app, "demo-0");
    let _ = app.update(Message::Answer {
        message_id: "demo-0-2".into(),
        kind: AnswerKind::Reply,
    });
    let compose = app.compose().unwrap().id();
    let _ = app.update(Message::ComposeChanged(ComposeField::Body, "Yes.".into()));
    // The first save makes the draft and stops at a file that is not there.
    let missing = PathBuf::from("/nonexistent/ruston-test/minutes.txt");
    let _ = app.update(Message::AddComposeAttachments(compose, vec![missing]));
    let effects = app.update(Message::SaveDraft);
    run_all(&mut app, effects).await;
    let id = app.compose().unwrap().draft_id().unwrap().to_owned();

    let _ = app.update(Message::RemoveComposeAttachment(0));
    let _ = app.update(Message::ComposeChanged(
        ComposeField::Body,
        "Yes, Friday.".into(),
    ));
    let effects = app.update(Message::SaveDraft);
    run_all(&mut app, effects).await;

    assert!(app.compose().is_none());
    assert_eq!(held(&app, MailFolder::Drafts).await, before + 1);
    let kept = app.backend.clone().unwrap().open_draft(&id).await.unwrap();
    let quoted = kept.text.strip_prefix("Yes, Friday.").unwrap().trim();
    assert!(!quoted.is_empty(), "the original is quoted under it");
    assert!(!quoted.contains("Yes."), "what was written before is gone");
}
