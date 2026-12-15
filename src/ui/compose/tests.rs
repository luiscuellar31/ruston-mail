use super::*;

#[test]
fn screen_readers_hear_each_field_by_its_name() {
    let context = egui::Context::default();
    theme::install(&context);
    context.enable_accesskit();
    let (mut app, _) = crate::app::App::boot(true, crate::settings::Settings::default());
    let _ = app.update(Message::OpenCompose);
    let _ = app.update(Message::ToggleComposeCopies);
    let output = context.run_ui(egui::RawInput::default(), |ui| {
        show(ui, app.compose().unwrap(), &mut Vec::new());
    });
    let names = widgets::text_field_names(&output);
    output.drop_without_applying_deltas();

    for name in ["To", "Cc", "Bcc", "Subject", "Message"] {
        assert!(
            names.iter().any(|heard| heard == name),
            "{name} in {names:?}"
        );
    }
}

#[test]
fn the_composer_asks_which_address_sends_above_to() {
    use egui::accesskit::Role;

    let context = egui::Context::default();
    theme::install(&context);
    context.enable_accesskit();
    let (mut app, _) = crate::app::App::boot(true, crate::settings::Settings::default());
    let _ = app.update(Message::OpenCompose);
    let output = context.run_ui(egui::RawInput::default(), |ui| {
        show(ui, app.compose().unwrap(), &mut Vec::new());
    });
    let from = crate::ui::test_support::text_rect(&output.shapes, "From");
    let sender = crate::ui::test_support::text_rect(&output.shapes, "demo@example.com");
    let to = crate::ui::test_support::text_rect(&output.shapes, "To");
    assert!(
        from.bottom() <= sender.top() && sender.bottom() <= to.top(),
        "From {from:?}, its address {sender:?}, To {to:?}"
    );
    // Screen readers hear the choice by its label.
    let nodes: std::collections::HashMap<_, _> = output
        .platform_output
        .accesskit_update
        .iter()
        .flat_map(|update| update.nodes.iter().cloned())
        .collect();
    let labelled_from = nodes.values().any(|node| {
        node.role() == Role::ComboBox
            && node
                .labelled_by()
                .iter()
                .filter_map(|id| nodes.get(id))
                .any(|label| label.label().or(label.value()) == Some("From"))
    });
    output.drop_without_applying_deltas();
    assert!(labelled_from);
}

#[test]
fn a_small_composer_keeps_actions_visible_and_fields_scrollable() {
    let context = egui::Context::default();
    theme::install(&context);
    let (mut app, _) = crate::app::App::boot(true, crate::settings::Settings::default());
    let _ = app.update(Message::OpenCompose);
    let _ = app.update(Message::ToggleComposeCopies);
    let window = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(410.0, 240.0));
    let mut messages = Vec::new();
    for _ in 0..3 {
        let output = context.run_ui(
            egui::RawInput {
                screen_rect: Some(window),
                ..Default::default()
            },
            |ui| show(ui, app.compose().unwrap(), &mut messages),
        );
        for label in ["Send", "Discard", "Attach…"] {
            let (rect, clip) = output
                .shapes
                .iter()
                .find_map(|clipped| {
                    crate::ui::test_support::shape_text_rect(&clipped.shape, label)
                        .map(|rect| (rect, clipped.clip_rect))
                })
                .unwrap();
            assert!(
                window.contains_rect(rect) && clip.contains_rect(rect),
                "{label} is clipped: {rect:?} in {clip:?}"
            );
        }
        output.drop_without_applying_deltas();
    }
    assert!(!messages.iter().any(|message| matches!(
        message,
        Message::Send | Message::CloseCompose | Message::ComposeChanged(_, _)
    )));
}

#[test]
fn the_composer_offers_one_attach_button_and_writes_at_reading_size() {
    let context = egui::Context::default();
    theme::install(&context);
    let (mut app, _) = crate::app::App::boot(true, crate::settings::Settings::default());
    let _ = app.update(Message::OpenCompose);
    let draft = app.compose().unwrap().id();
    let _ = app.update(Message::AddComposeAttachments(
        draft,
        vec![std::path::PathBuf::from("/nonexistent/notes.txt")],
    ));
    let _ = app.update(Message::ComposeChanged(ComposeField::Body, "Hello".into()));
    let output = context.run_ui(egui::RawInput::default(), |ui| {
        show(ui, app.compose().unwrap(), &mut Vec::new());
    });
    let texts: Vec<_> = output
        .shapes
        .iter()
        .filter_map(|clipped| match &clipped.shape {
            egui::epaint::Shape::Text(text) => Some(text.galley.clone()),
            _ => None,
        })
        .collect();
    output.drop_without_applying_deltas();

    let attach: Vec<_> = texts
        .iter()
        .map(|galley| galley.text())
        .filter(|text| text.starts_with("Attach") && *text != "Attachments")
        .collect();
    assert_eq!(attach, ["Attach…"]);
    let body = texts
        .iter()
        .find(|galley| galley.text() == "Hello")
        .expect("the body should be drawn");
    assert_eq!(body.job.sections[0].format.font_id.size, theme::BODY_SIZE);
}

#[test]
fn an_attachment_shows_its_size_once_read_away_from_the_interface() {
    let file =
        std::env::temp_dir().join(format!("ruston-attachment-size-{}.txt", std::process::id()));
    std::fs::write(&file, [b'a'; 2048]).unwrap();
    let context = egui::Context::default();
    theme::install(&context);
    let (mut app, _) = crate::app::App::boot(true, crate::settings::Settings::default());
    let _ = app.update(Message::OpenCompose);
    let draft = app.compose().unwrap().id();
    let _ = app.update(Message::AddComposeAttachments(draft, vec![file.clone()]));
    let attachment_label = |app: &crate::app::App| {
        let output = context.run_ui(egui::RawInput::default(), |ui| {
            show(ui, app.compose().unwrap(), &mut Vec::new());
        });
        let label = output
            .shapes
            .iter()
            .find_map(|clipped| match &clipped.shape {
                egui::epaint::Shape::Text(text)
                    if text.galley.text().starts_with("ruston-attachment-size") =>
                {
                    Some(text.galley.text().to_owned())
                }
                _ => None,
            })
            .expect("the attachment should be listed");
        output.drop_without_applying_deltas();
        label
    };

    // Drawing never asks the file system, which can hang on a share that
    // went away; the size shows once the app has read it.
    let unread = attachment_label(&app);
    std::fs::remove_file(&file).unwrap();
    assert!(!unread.contains('('), "{unread}");
    let _ = app.update(Message::AttachmentSizesRead(
        draft,
        [(file, Some(2048))].into_iter().collect(),
    ));
    assert!(attachment_label(&app).ends_with(&format!("({})", reader::size_label(2048))));
}

#[test]
fn undo_in_a_new_draft_never_brings_back_an_earlier_one() {
    let context = egui::Context::default();
    theme::install(&context);
    let (mut app, _) = crate::app::App::boot(true, crate::settings::Settings::default());
    let mut time = 0.0;
    let mut frame = |app: &crate::app::App, events: Vec<egui::Event>| {
        time += 1.5;
        let mut messages = Vec::new();
        context
            .run_ui(
                egui::RawInput {
                    events,
                    time: Some(time),
                    ..Default::default()
                },
                |ui| show(ui, app.compose().unwrap(), &mut messages),
            )
            .drop_without_applying_deltas();
        messages
    };
    let body_id = |app: &crate::app::App| body_id(app.compose().unwrap().id());

    let _ = app.update(Message::OpenCompose);
    frame(&app, Vec::new());
    context.memory_mut(|memory| memory.request_focus(body_id(&app)));
    frame(&app, Vec::new());
    for message in frame(&app, vec![egui::Event::Text("private draft".into())]) {
        let _ = app.update(message);
    }
    // Pauses let the editor record what was typed as an undo step.
    frame(&app, Vec::new());
    frame(&app, Vec::new());
    let _ = app.update(Message::CloseCompose);
    let _ = app.update(Message::DiscardCompose);
    assert!(app.compose().is_none());

    let _ = app.update(Message::OpenCompose);
    frame(&app, Vec::new());
    context.memory_mut(|memory| memory.request_focus(body_id(&app)));
    frame(&app, Vec::new());
    let undo = egui::Event::Key {
        key: egui::Key::Z,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::COMMAND,
    };
    let messages = frame(&app, vec![undo]);
    assert!(
        !messages
            .iter()
            .any(|message| matches!(message, Message::ComposeChanged(_, text) if text.contains("private draft"))),
        "undo brought back another draft"
    );
}

#[test]
fn forgetting_a_draft_drops_only_its_editor_memory() {
    let context = egui::Context::default();
    remember_draft(&context, 1);
    remember_draft(&context, 2);

    forget_draft(&context, 1);

    assert!(!remembers_draft(&context, 1));
    assert!(remembers_draft(&context, 2));
}

#[test]
fn forgetting_a_draft_drops_what_every_field_it_showed_kept() {
    let context = egui::Context::default();
    theme::install(&context);
    let (mut app, _) = crate::app::App::boot(true, crate::settings::Settings::default());
    let _ = app.update(Message::OpenCompose);
    let _ = app.update(Message::ToggleComposeCopies);
    let draft = app.compose().unwrap().id();
    context
        .run_ui(egui::RawInput::default(), |ui| {
            show(ui, app.compose().unwrap(), &mut Vec::new());
        })
        .drop_without_applying_deltas();
    let kept = || context.data(|data| data.count::<egui::text_edit::TextEditState>());
    // To, Cc, Bcc, Subject, the body and the message password each keep
    // their own memory.
    assert_eq!(kept(), 6);

    forget_draft(&context, draft);
    assert_eq!(kept(), 0, "a field of the draft kept what was typed");
}

#[test]
fn a_reply_warns_when_reply_to_redirects_it() {
    let context = egui::Context::default();
    theme::install(&context);
    let answer = Answering {
        sender: "Alex Rivera".into(),
        subject: "Invoice".into(),
        kind: AnswerKind::ReplyAll,
        to: vec!["attacker@evil.example".into()],
        cc: vec!["bob@corp.example".into()],
        redirected_from: Some("alex@corp.example".into()),
        quotes_original: true,
        forwarded: Vec::new(),
    };
    let mut danger = egui::Color32::PLACEHOLDER;
    let mut body = 0.0;
    let output = context.run_ui(egui::RawInput::default(), |ui| {
        danger = theme::colors(ui).danger;
        body = egui::TextStyle::Body.resolve(ui.style()).size;
        answered(ui, &answer);
    });
    let texts: Vec<(String, bool)> = output
        .shapes
        .iter()
        .filter_map(|clipped| match &clipped.shape {
            egui::epaint::Shape::Text(text) => Some((
                text.galley.text().to_owned(),
                text.galley.job.sections.iter().all(|section| {
                    section.format.color == danger && section.format.font_id.size == body
                }),
            )),
            _ => None,
        })
        .collect();
    output.drop_without_applying_deltas();

    let shown = |wanted: &str| texts.iter().find(|(text, _)| text.contains(wanted));
    // The recipients are in the fields, where they can be changed.
    assert!(shown("To: ").is_none() && shown("Cc: ").is_none());
    let warning = shown("not to its sender, alex@corp.example").expect("redirect warning");
    assert!(warning.1, "the redirect warning stands out");
}

#[test]
fn the_composer_names_recipients_whose_copy_is_not_encrypted() {
    use crate::app::Effect;
    use futures::executor::block_on;

    let context = egui::Context::default();
    theme::install(&context);
    let (mut app, _) = crate::app::App::boot(true, crate::settings::Settings::default());
    let _ = app.update(Message::OpenCompose);
    let _ = app.update(Message::ComposeChanged(
        ComposeField::To,
        "ada@proton.me, plain@example.com".into(),
    ));
    let shown = |app: &crate::app::App| {
        let mut messages = Vec::new();
        let mut danger = egui::Color32::PLACEHOLDER;
        let mut body = 0.0;
        let output = context.run_ui(egui::RawInput::default(), |ui| {
            danger = theme::colors(ui).danger;
            body = egui::TextStyle::Body.resolve(ui.style()).size;
            show(ui, app.compose().unwrap(), &mut messages);
        });
        // The warning is named and drawn in the danger color at full
        // size, not as a field label.
        let found = output.shapes.iter().any(|clipped| {
            matches!(&clipped.shape, egui::epaint::Shape::Text(text)
                if text.galley.text().contains("not end-to-end encrypt this message for: plain@example.com")
                    && text.galley.job.sections.iter().all(|section| section.format.color == danger && section.format.font_id.size == body))
        });
        output.drop_without_applying_deltas();
        found
    };
    assert!(!shown(&app));

    let effect = app
        .update(Message::ComposeRecipientsLeft)
        .into_iter()
        .next()
        .unwrap();
    let Effect::Future(lookup) = effect else {
        panic!("the lookup runs off the UI thread");
    };
    let _ = app.update(block_on(lookup));

    assert!(shown(&app));
}

#[test]
fn the_composer_shows_the_ascii_form_of_an_international_domain() {
    let context = egui::Context::default();
    theme::install(&context);
    let shown = |accept_international_domains| {
        let mut settings = crate::settings::Settings::default();
        settings.accept_international_domains = accept_international_domains;
        let (mut app, _) = crate::app::App::boot(true, settings);
        let _ = app.update(Message::OpenCompose);
        let _ = app.update(Message::ComposeChanged(
            ComposeField::To,
            "ceo@p\u{430}ypal.com".into(),
        ));
        let mut messages = Vec::new();
        let mut danger = egui::Color32::PLACEHOLDER;
        let mut body = 0.0;
        let output = context.run_ui(egui::RawInput::default(), |ui| {
            danger = theme::colors(ui).danger;
            body = egui::TextStyle::Body.resolve(ui.style()).size;
            show(ui, app.compose().unwrap(), &mut messages);
        });
        // The look-alike is named beside a form that is plainly not paypal.com.
        let found = output.shapes.iter().any(|clipped| {
            matches!(&clipped.shape, egui::epaint::Shape::Text(text)
                if text.galley.text().contains("p\u{430}ypal.com is sent as xn--pypal-4ve.com")
                    && text.galley.job.sections.iter().all(|section| section.format.color == danger && section.format.font_id.size == body))
        });
        output.drop_without_applying_deltas();
        found
    };

    assert!(!shown(false));
    assert!(shown(true));
}

#[test]
fn a_new_draft_puts_the_cursor_where_writing_starts() {
    let context = egui::Context::default();
    theme::install(&context);
    let focused_after_showing = |app: &crate::app::App| {
        context
            .run_ui(egui::RawInput::default(), |ui| {
                show(ui, app.compose().unwrap(), &mut Vec::new());
            })
            .drop_without_applying_deltas();
        context.memory(|memory| memory.focused())
    };

    let (mut app, _) = crate::app::App::boot(true, crate::settings::Settings::default());
    let _ = app.update(Message::OpenCompose);
    let draft = app.compose().unwrap().id();
    assert_eq!(
        focused_after_showing(&app),
        Some(field_id(ComposeField::To, draft))
    );
    // Given once: after that the cursor stays wherever the writer puts it.
    context.memory_mut(|memory| memory.surrender_focus(field_id(ComposeField::To, draft)));
    assert_eq!(focused_after_showing(&app), None);

    // A reply knows its recipients, so it starts in the body.
    let _ = app.update(Message::DiscardCompose);
    answer(&mut app, AnswerKind::Reply, Vec::new());
    let reply = app.compose().expect("a reply is open").id();
    assert_eq!(focused_after_showing(&app), Some(body_id(reply)));
}

#[test]
fn a_signed_reply_is_written_above_its_signature() {
    let context = egui::Context::default();
    theme::install(&context);
    let (mut app, _) = crate::app::App::boot(true, crate::settings::Settings::default());
    let _ = app.update(Message::SetSignature("Alex".into()));
    let _ = app.update(Message::SetSignWith(Some(crate::accounts::SignWith::Own)));
    answer(&mut app, AnswerKind::Reply, Vec::new());
    let frame = |app: &crate::app::App, events: Vec<egui::Event>| {
        let mut messages = Vec::new();
        context
            .run_ui(
                egui::RawInput {
                    events,
                    ..Default::default()
                },
                |ui| show(ui, app.compose().unwrap(), &mut messages),
            )
            .drop_without_applying_deltas();
        messages
    };

    // The reply starts in its body, where the first letters go above.
    frame(&app, Vec::new());
    for message in frame(&app, vec![egui::Event::Text("Thanks".into())]) {
        let _ = app.update(message);
    }
    assert_eq!(
        app.compose().unwrap().field(ComposeField::Body),
        "Thanks\n\nAlex"
    );
}

/// Opens the demo's first conversation in `app`, its last message carrying
/// `files`, and answers that message `kind`.
fn answer(app: &mut crate::app::App, kind: AnswerKind, files: Vec<crate::mail::MailAttachment>) {
    use crate::mail::demo;

    let mailbox = demo::DemoMailbox::new();
    let page =
        mailbox.list_conversations(&crate::mail::Folder::INBOX, 0, demo::PAGE_SIZE, demo::now());
    let _ = app.update(Message::ConversationsLoaded(1, page));
    let _ = app.update(Message::SelectConversation("demo-0".into()));
    let crate::app::ReaderState::Loading {
        conversation_id,
        request,
    } = app.mailbox().unwrap().reader_state()
    else {
        panic!("the conversation is loading");
    };
    let request = crate::app::ReaderRequest {
        id: *request,
        conversation_id: conversation_id.clone(),
        kind: crate::mail::SummaryKind::Conversation,
        messages: 1,
    };
    let detail = mailbox
        .conversation_detail(&request.conversation_id, demo::now())
        .map(|mut detail| {
            detail.messages.last_mut().unwrap().attachments = files;
            detail
        });
    let _ = app.update(Message::ConversationLoaded(request, detail));
    let _ = app.update(Message::Answer {
        message_id: "demo-0-2".into(),
        kind,
    });
}

#[test]
fn an_answer_offers_to_leave_the_original_out() {
    let context = egui::Context::default();
    theme::install(&context);
    let frame = |app: &crate::app::App, events: Vec<egui::Event>| {
        let mut messages = Vec::new();
        let output = context.run_ui(
            egui::RawInput {
                events,
                ..Default::default()
            },
            |ui| show(ui, app.compose().unwrap(), &mut messages),
        );
        let shapes = output.shapes.clone();
        output.drop_without_applying_deltas();
        (shapes, messages)
    };

    for kind in [AnswerKind::Reply, AnswerKind::Forward] {
        let (mut app, _) = crate::app::App::boot(true, crate::settings::Settings::default());
        answer(&mut app, kind, Vec::new());
        let (shapes, _) = frame(&app, Vec::new());
        let choice =
            crate::ui::test_support::text_rect(&shapes, "Quote the original under your text")
                .center();
        let (_, asked) = frame(
            &app,
            crate::ui::test_support::click_events(choice, egui::PointerButton::Primary),
        );
        assert!(
            matches!(asked.as_slice(), [Message::ToggleComposeQuote]),
            "{kind:?} asked for {} messages",
            asked.len()
        );
    }

    // A new message answers nothing, so it offers nothing to quote.
    let (mut app, _) = crate::app::App::boot(true, crate::settings::Settings::default());
    let _ = app.update(Message::OpenCompose);
    let (shapes, _) = frame(&app, Vec::new());
    assert!(!shapes.iter().any(|clipped| matches!(
        &clipped.shape,
        egui::epaint::Shape::Text(text) if text.galley.text().contains("Quote the original")
    )));
}

#[test]
fn field_labels_are_drawn_at_body_size() {
    let context = egui::Context::default();
    theme::install(&context);
    let (mut app, _) = crate::app::App::boot(true, crate::settings::Settings::default());
    let _ = app.update(Message::OpenCompose);
    let mut messages = Vec::new();
    let mut body = 0.0;
    let output = context.run_ui(egui::RawInput::default(), |ui| {
        body = egui::TextStyle::Body.resolve(ui.style()).size;
        show(ui, app.compose().unwrap(), &mut messages);
    });
    let size_of = |label: &str| {
        output
            .shapes
            .iter()
            .find_map(|clipped| match &clipped.shape {
                egui::epaint::Shape::Text(text) if text.galley.text() == label => text
                    .galley
                    .job
                    .sections
                    .first()
                    .map(|section| section.format.font_id.size),
                _ => None,
            })
    };

    for label in ["To", "Subject"] {
        assert_eq!(size_of(label), Some(body), "{label}");
    }
    output.drop_without_applying_deltas();
}

#[test]
fn a_folded_draft_waits_in_a_strip_with_the_way_back() {
    let context = egui::Context::default();
    theme::install(&context);
    let (mut app, _) = crate::app::App::boot(true, crate::settings::Settings::default());
    let _ = app.update(Message::OpenCompose);
    let _ = app.update(Message::ComposeChanged(
        ComposeField::Subject,
        "Plans for Friday".into(),
    ));
    let frame = |events: Vec<egui::Event>| {
        let mut messages = Vec::new();
        let output = context.run_ui(
            egui::RawInput {
                events,
                ..Default::default()
            },
            |ui| folded_strip(ui, app.compose().unwrap(), &mut messages),
        );
        let shapes = output.shapes.clone();
        output.drop_without_applying_deltas();
        (shapes, messages)
    };

    let (shapes, _) = frame(Vec::new());
    crate::ui::test_support::text_rect(&shapes, "Draft: Plans for Friday");
    let back = crate::ui::test_support::text_rect(&shapes, "Continue writing").center();
    let press = |pressed| egui::Event::PointerButton {
        pos: back,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::default(),
    };
    let (_, asked) = frame(vec![
        egui::Event::PointerMoved(back),
        press(true),
        press(false),
    ]);

    assert!(matches!(asked.as_slice(), [Message::ContinueWriting]));
}

#[tokio::test]
async fn a_failed_send_is_told_right_under_send() {
    let context = egui::Context::default();
    theme::install(&context);
    let (mut app, _) = crate::app::App::boot(true, crate::settings::Settings::default());
    let _ = app.update(Message::OpenCompose);
    let draft = app.compose().unwrap().id();
    for (field, value) in [
        (ComposeField::To, "ana@example.org"),
        (ComposeField::Subject, "Plans"),
        (ComposeField::Body, "See you there"),
    ] {
        let _ = app.update(Message::ComposeChanged(field, value.into()));
    }
    // A file that is gone by the time the message goes.
    let gone = std::env::temp_dir().join(format!("ruston-gone-{}.txt", std::process::id()));
    let _ = app.update(Message::AddComposeAttachments(draft, vec![gone]));
    for effect in app.update(Message::Send).into_iter() {
        if let crate::app::Effect::Future(sending) = effect {
            let sent = sending.await;
            let _ = app.update(sent);
        }
    }
    let Sending::Failed(error) = app.compose().unwrap().sending() else {
        panic!("the send should have failed");
    };

    let output = context.run_ui(egui::RawInput::default(), |ui| {
        show(ui, app.compose().unwrap(), &mut Vec::new());
    });
    let said = crate::ui::test_support::text_rect(&output.shapes, &error.message());
    let title = crate::ui::test_support::text_rect(&output.shapes, "New message");
    let to = crate::ui::test_support::text_rect(&output.shapes, "To");
    output.drop_without_applying_deltas();

    assert!(
        title.bottom() <= said.top() && said.bottom() <= to.top(),
        "between Send's row {title:?} and the fields {to:?}: {said:?}"
    );
}

#[test]
fn a_draft_says_why_asking_for_another_message_opened_none() {
    let context = egui::Context::default();
    theme::install(&context);
    let (mut app, _) = crate::app::App::boot(true, crate::settings::Settings::default());
    let _ = app.update(Message::OpenCompose);
    let _ = app.update(Message::ComposeChanged(
        ComposeField::Subject,
        "Plans".into(),
    ));
    let _ = app.update(Message::OpenCompose);

    let output = context.run_ui(egui::RawInput::default(), |ui| {
        show(ui, app.compose().unwrap(), &mut Vec::new());
    });
    crate::ui::test_support::text_rect(
        &output.shapes,
        "You are already writing a message. Send, save or discard it to start another.",
    );
    output.drop_without_applying_deltas();
}

#[test]
fn asking_to_discard_a_written_message_leaves_its_form_in_place() {
    let context = egui::Context::default();
    theme::install(&context);
    let (mut app, _) = crate::app::App::boot(true, crate::settings::Settings::default());
    let _ = app.update(Message::OpenCompose);
    let _ = app.update(Message::ComposeChanged(
        ComposeField::Subject,
        "Plans".into(),
    ));
    let draw = |app: &crate::app::App| {
        let mut shapes = Vec::new();
        for _ in 0..2 {
            let output = context.run_ui(egui::RawInput::default(), |ui| {
                show(ui, app.compose().unwrap(), &mut Vec::new());
            });
            shapes = output.shapes.clone();
            output.drop_without_applying_deltas();
        }
        shapes
    };

    let before = crate::ui::test_support::text_rect(&draw(&app), "To");
    let _ = app.update(Message::CloseCompose);
    assert!(app.compose().unwrap().confirming_discard());
    let asking = draw(&app);

    assert_eq!(crate::ui::test_support::text_rect(&asking, "To"), before);
    crate::ui::test_support::text_rect(&asking, "Discard unsaved message?");
}

#[test]
fn leaving_a_recipient_field_asks_how_the_message_will_be_protected() {
    let context = egui::Context::default();
    theme::install(&context);
    let (mut app, _) = crate::app::App::boot(true, crate::settings::Settings::default());
    let _ = app.update(Message::OpenCompose);
    let frame = |events: Vec<egui::Event>| {
        let mut messages = Vec::new();
        context
            .run_ui(
                egui::RawInput {
                    events,
                    ..Default::default()
                },
                |ui| show(ui, app.compose().unwrap(), &mut messages),
            )
            .drop_without_applying_deltas();
        messages
            .iter()
            .any(|message| matches!(message, Message::ComposeRecipientsLeft))
    };

    frame(Vec::new());
    let to = field_id(ComposeField::To, app.compose().unwrap().id());
    context.memory_mut(|memory| memory.request_focus(to));
    assert!(!frame(Vec::new()), "entering the field looks nothing up");
    assert!(!frame(Vec::new()), "staying in the field looks nothing up");

    let tab = egui::Event::Key {
        key: egui::Key::Tab,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    };
    // Focus moves during the frame that sees the key; the field reports it by the next one.
    let asked = [frame(vec![tab]), frame(Vec::new())];
    assert!(asked.contains(&true));
    assert!(!frame(Vec::new()), "the lookup is asked for once");
}

#[test]
fn compose_fields_start_at_the_left_and_are_taller_than_the_default() {
    let context = egui::Context::default();
    let mut geometry = None;
    context
        .run_ui(egui::RawInput::default(), |ui| {
            ui.set_width(400.0);
            let left = ui.available_rect_before_wrap().left();
            let mut messages = Vec::new();
            let field = line(
                ui,
                "To",
                ComposeField::To,
                &Compose::default(),
                false,
                &mut messages,
            );

            let mut plain = String::new();
            let plain = ui.add(egui::TextEdit::singleline(&mut plain));
            geometry = Some((left, field.rect, plain.rect.height()));
        })
        .drop_without_applying_deltas();

    let (left, field, plain_height) = geometry.expect("the field was laid out");
    assert!((field.left() - left).abs() <= 1.0);
    assert!(field.height() >= plain_height + 8.0);
}

#[test]
fn a_forward_lists_the_files_it_carries_and_each_can_be_left_out() {
    let context = egui::Context::default();
    theme::install(&context);
    let frame = |app: &crate::app::App, events: Vec<egui::Event>| {
        let mut messages = Vec::new();
        let output = context.run_ui(
            egui::RawInput {
                events,
                ..Default::default()
            },
            |ui| show(ui, app.compose().unwrap(), &mut messages),
        );
        let shapes = output.shapes.clone();
        output.drop_without_applying_deltas();
        (shapes, messages)
    };
    let file = |id: &str, name: &str| crate::mail::MailAttachment {
        id: id.into(),
        name: name.into(),
        size: 2048,
        inline: false,
        content_id: None,
    };
    let (mut app, _) = crate::app::App::boot(true, crate::settings::Settings::default());
    answer(
        &mut app,
        AnswerKind::Forward,
        vec![
            file("invoice", "invoice.pdf"),
            file("receipt", "receipt.png"),
        ],
    );

    let (shapes, _) = frame(&app, Vec::new());
    crate::ui::test_support::text_rect(&shapes, "Forwarded with it");
    crate::ui::test_support::text_rect(&shapes, "invoice.pdf (2.0 KB)");
    crate::ui::test_support::text_rect(&shapes, "receipt.png (2.0 KB)");
    // The first Remove is the invoice's.
    let remove = crate::ui::test_support::text_rect(&shapes, "Remove").center();
    let (_, asked) = frame(
        &app,
        crate::ui::test_support::click_events(remove, egui::PointerButton::Primary),
    );
    // Leaving To for the button also says the field was left.
    let left_out: Vec<&String> = asked
        .iter()
        .filter_map(|message| match message {
            Message::LeaveOutForwarded(id) => Some(id),
            _ => None,
        })
        .collect();
    assert_eq!(left_out, ["invoice"]);
    let id = left_out[0];

    let _ = app.update(Message::LeaveOutForwarded(id.clone()));
    let left: Vec<&str> = app
        .compose()
        .unwrap()
        .forwarded()
        .map(|file| file.name.as_str())
        .collect();
    assert_eq!(left, ["receipt.png"]);
    let (shapes, _) = frame(&app, Vec::new());
    assert!(crate::ui::test_support::visible_text_rect(&shapes, "invoice.pdf (2.0 KB)").is_none());
}

#[test]
fn the_sender_choice_stands_as_the_fields_under_it_do() {
    use egui::accesskit::Role;

    let context = egui::Context::default();
    theme::install(&context);
    context.enable_accesskit();
    let (mut app, _) = crate::app::App::boot(true, crate::settings::Settings::default());
    let _ = app.update(Message::OpenCompose);
    for scale in [1.0, 1.5] {
        theme::set_text_scale(&context, scale);
        let output = context.run_ui(egui::RawInput::default(), |ui| {
            show(ui, app.compose().unwrap(), &mut Vec::new());
        });
        let first = |role: Role| {
            output
                .platform_output
                .accesskit_update
                .iter()
                .flat_map(|update| &update.nodes)
                .find(|(_, node)| node.role() == role)
                .and_then(|(_, node)| node.bounds())
                .unwrap_or_else(|| panic!("no {role:?}"))
        };
        let (from, to) = (first(Role::ComboBox), first(Role::TextInput));
        let address = crate::ui::test_support::text_rect(&output.shapes, "demo@example.com");
        output.drop_without_applying_deltas();
        // As wide and as tall as To, which comes under it.
        assert_eq!((from.x0, from.x1), (to.x0, to.x1), "at {scale}");
        // A field's line keeps the fraction of a point a button's rounds off.
        let taller = (from.y1 - from.y0) - (to.y1 - to.y0);
        assert!(taller.abs() < 0.5, "at {scale}: {from:?} over {to:?}");
        // Its address starts where what is typed in To does.
        assert_eq!(
            address.left() - from.x0 as f32,
            widgets::field_padding().x,
            "at {scale}"
        );
    }
}

#[test]
fn a_files_line_is_centered_on_the_button_that_removes_it() {
    let file = std::path::PathBuf::from("/nowhere/ruston-centered-line.txt");
    let context = egui::Context::default();
    theme::install(&context);
    let (mut app, _) = crate::app::App::boot(true, crate::settings::Settings::default());
    let _ = app.update(Message::OpenCompose);
    let draft = app.compose().unwrap().id();
    let _ = app.update(Message::AddComposeAttachments(draft, vec![file]));
    for scale in [1.0, 1.5] {
        theme::set_text_scale(&context, scale);
        let output = context.run_ui(egui::RawInput::default(), |ui| {
            show(ui, app.compose().unwrap(), &mut Vec::new());
        });
        let name = crate::ui::test_support::text_rect(&output.shapes, "ruston-centered-line.txt");
        let remove = crate::ui::test_support::text_rect(&output.shapes, "Remove");
        output.drop_without_applying_deltas();
        assert!(
            (name.center().y - remove.center().y).abs() < 0.5,
            "at {scale}: the file's name at {name:?}, Remove at {remove:?}"
        );
    }
}

/// What the composer draws for `app`'s draft, once laid out.
fn drawn(context: &egui::Context, app: &crate::app::App) -> Vec<egui::epaint::ClippedShape> {
    let mut shapes = Vec::new();
    for _ in 0..2 {
        let output = context.run_ui(egui::RawInput::default(), |ui| {
            show(ui, app.compose().unwrap(), &mut Vec::new());
        });
        shapes = output.shapes.clone();
        output.drop_without_applying_deltas();
    }
    shapes
}

#[test]
fn more_options_hold_the_expiration_and_the_password_and_what_is_set_shows_folded() {
    use crate::ui::test_support::{text_rect, visible_text_rect};
    let context = egui::Context::default();
    theme::install(&context);
    let (mut app, _) = crate::app::App::boot(true, crate::settings::Settings::default());
    let _ = app.update(Message::OpenCompose);
    let folded = drawn(&context, &app);
    for label in ["Expiration", "Message password"] {
        assert!(
            visible_text_rect(&folded, label).is_none(),
            "{label} shows folded"
        );
    }

    let _ = app.update(Message::ToggleComposeCopies);
    let open = drawn(&context, &app);
    text_rect(&open, "Expiration");
    text_rect(&open, "Message password");
    // The hint is asked for once there is a password to recall.
    assert!(visible_text_rect(&open, "Password hint").is_none());

    let _ = app.update(Message::ComposePassword(zeroize::Zeroizing::new(
        "correct horse".to_owned(),
    )));
    let _ = app.update(Message::ComposeExpiration(Some(86_400)));
    let open = drawn(&context, &app);
    text_rect(&open, "Password hint");
    assert!(
        visible_text_rect(&open, "correct horse").is_none(),
        "the password is drawn as typed"
    );

    // Folded again, the message still says how it goes.
    let _ = app.update(Message::ToggleComposeCopies);
    let folded = drawn(&context, &app);
    text_rect(&folded, "Deletes itself 1 day after it is sent.");
    text_rect(
        &folded,
        "Has a password for recipients without end-to-end encryption.",
    );
}

#[test]
fn closing_a_written_message_offers_to_keep_it_in_drafts() {
    use crate::ui::test_support::text_rect;
    let context = egui::Context::default();
    theme::install(&context);
    let (mut app, _) = crate::app::App::boot(true, crate::settings::Settings::default());
    let _ = app.update(Message::OpenCompose);
    let _ = app.update(Message::ComposeChanged(ComposeField::Body, "Notes".into()));
    let _ = app.update(Message::CloseCompose);

    let asking = drawn(&context, &app);

    text_rect(&asking, "Discard unsaved message?");
    text_rect(
        &asking,
        "Save it in Drafts to go on later, or lose what you wrote.",
    );
    text_rect(&asking, "Keep writing");
}

#[test]
fn a_draft_from_drafts_shows_its_files_and_says_when_it_has_formatting() {
    use crate::ui::test_support::{text_rect, visible_text_rect};
    let context = egui::Context::default();
    theme::install(&context);
    let (mut app, _) = crate::app::App::boot(true, crate::settings::Settings::default());
    app.open_draft(crate::mail::OpenDraft {
        id: "draft-1".into(),
        subject: "Monday".into(),
        text: "See you Monday.".into(),
        html: Some("<p>See you <b>Monday</b>.</p>".into()),
        files: vec![crate::mail::SavedFile {
            id: "file-1".into(),
            name: "agenda.pdf".into(),
            size: 2048,
        }],
        ..Default::default()
    });

    let shapes = drawn(&context, &app);

    text_rect(&shapes, "Draft");
    text_rect(&shapes, "Saved with the draft");
    text_rect(&shapes, "agenda.pdf (2.0 KB)");
    text_rect(&shapes, FORMATTING_NOTE);
    // It stays in Drafts: the button closes it, and throws nothing away.
    text_rect(&shapes, "Close");
    assert!(visible_text_rect(&shapes, "Discard").is_none());
}

#[test]
fn a_file_a_draft_holds_can_be_taken_off_it() {
    use crate::ui::test_support::{click_events, text_rect};
    let context = egui::Context::default();
    theme::install(&context);
    let (mut app, _) = crate::app::App::boot(true, crate::settings::Settings::default());
    let file = |id: &str, name: &str| crate::mail::SavedFile {
        id: id.into(),
        name: name.into(),
        size: 2048,
    };
    app.open_draft(crate::mail::OpenDraft {
        id: "draft-1".into(),
        files: vec![file("file-1", "agenda.pdf"), file("file-2", "budget.pdf")],
        ..Default::default()
    });
    let frame = |app: &crate::app::App, events: Vec<egui::Event>| {
        let mut messages = Vec::new();
        let output = context.run_ui(
            egui::RawInput {
                events,
                ..Default::default()
            },
            |ui| show(ui, app.compose().unwrap(), &mut messages),
        );
        let shapes = output.shapes.clone();
        output.drop_without_applying_deltas();
        (shapes, messages)
    };

    let (shapes, _) = frame(&app, Vec::new());
    // The first Remove is the agenda's.
    let remove = text_rect(&shapes, "Remove").center();
    let (_, asked) = frame(&app, click_events(remove, egui::PointerButton::Primary));
    assert!(
        asked
            .iter()
            .any(|message| matches!(message, Message::RemoveSavedFile(0))),
        "asked for {} messages",
        asked.len()
    );

    let _ = app.update(Message::RemoveSavedFile(0));
    let (shapes, _) = frame(&app, Vec::new());
    assert!(crate::ui::test_support::visible_text_rect(&shapes, "agenda.pdf (2.0 KB)").is_none());
    text_rect(&shapes, "budget.pdf (2.0 KB)");
}
