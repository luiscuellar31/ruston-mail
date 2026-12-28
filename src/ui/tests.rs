use super::*;
use crate::accounts::SignWith;
use crate::app::{NewFolderFor, SettingsSection};

#[test]
fn email_link_waits_for_file_settings_and_close_guards_without_losing_the_request() {
    let context = egui::Context::default();
    let mut desktop = DesktopApp::with_context(&context, true, Settings::default());
    desktop.dispatch(
        Message::ReceiveMailto(
            crate::mailto::Request::parse("mailto:team@example.org?body=Hello").unwrap(),
        ),
        &context,
    );
    desktop.file_dialog_open = true;
    desktop.focus_after_activation = true;
    desktop.focus_activated_composer(&context);
    assert!(desktop.focus_after_activation);
    desktop.open_waiting_mailto(&context);
    assert!(desktop.app.compose().is_none());
    desktop.file_dialog_open = false;
    desktop.pending_discard = Some(close::Leaving::Window);
    desktop.open_waiting_mailto(&context);
    assert!(desktop.app.compose().is_none());
    desktop.pending_discard = None;
    desktop.dispatch(Message::ShowSettings(true), &context);
    desktop.open_waiting_mailto(&context);
    assert!(desktop.app.compose().is_none());
    desktop.dispatch(Message::ShowSettings(false), &context);
    desktop.open_waiting_mailto(&context);
    assert_eq!(
        desktop
            .app
            .compose()
            .unwrap()
            .field(crate::app::ComposeField::To),
        "team@example.org"
    );
    assert_eq!(desktop.ui.compact_view, mailbox::CompactView::Reader);
    assert_eq!(desktop.app.pending_mailto_count(), 0);
    desktop.focus_activated_composer(&context);
    assert!(!desktop.focus_after_activation);
}

fn native_close(desktop: &mut DesktopApp, context: &egui::Context) -> Vec<egui::ViewportCommand> {
    let mut raw = egui::RawInput::default();
    let viewport = raw.viewports.get_mut(&egui::ViewportId::ROOT).unwrap();
    viewport.minimized = Some(true);
    viewport.events.push(egui::ViewportEvent::Close);
    let mut output = context.run_logic(&raw, |context| desktop.check_window_close(context));
    output
        .viewport_commands
        .remove(&egui::ViewportId::ROOT)
        .unwrap_or_default()
}

/// A demo window whose mailbox has one change on its way, as Proton's
/// would be, and that change.
fn window_with_a_change_on_its_way(
    context: &egui::Context,
) -> (DesktopApp, crate::app::ActionRequest) {
    let mut desktop = DesktopApp::with_context(context, true, Settings::default());
    let page = crate::mail::demo::DemoMailbox::new().list_conversations(
        &Folder::INBOX,
        0,
        crate::mail::demo::PAGE_SIZE,
        crate::mail::demo::now(),
    );
    desktop.dispatch(Message::ConversationsLoaded(1, page), context);
    let sent = desktop
        .app
        .mailbox_mut()
        .unwrap()
        .start_action_on(
            "demo-0".into(),
            crate::mail::SummaryKind::Conversation,
            crate::mail::MailAction::SetStarred(true),
            900,
        )
        .unwrap()
        .send
        .unwrap();
    (desktop, sent)
}

#[test]
fn closing_waits_for_changes_on_their_way_to_proton() {
    let context = egui::Context::default();
    let (mut desktop, sent) = window_with_a_change_on_its_way(&context);

    let commands = native_close(&mut desktop, &context);
    assert!(commands.contains(&egui::ViewportCommand::CancelClose));
    assert!(!desktop.window_close_approved);

    // Once Proton has it, the close goes ahead by itself.
    let _ = desktop
        .app
        .mailbox_mut()
        .unwrap()
        .finish_action(&sent, Ok(()));
    let mut output = context.run_logic(&egui::RawInput::default(), |context| {
        desktop.check_window_close(context);
    });
    let commands = output
        .viewport_commands
        .remove(&egui::ViewportId::ROOT)
        .unwrap_or_default();
    assert!(commands.contains(&egui::ViewportCommand::Close));
    assert!(desktop.window_close_approved);
}

#[test]
fn closing_again_while_changes_are_on_their_way_closes_at_once() {
    let context = egui::Context::default();
    let (mut desktop, _) = window_with_a_change_on_its_way(&context);

    assert!(native_close(&mut desktop, &context).contains(&egui::ViewportCommand::CancelClose));
    assert!(native_close(&mut desktop, &context).contains(&egui::ViewportCommand::Close));
    assert!(desktop.window_close_approved);
}

#[test]
fn mail_is_checked_by_a_clock_that_runs_while_the_window_is_hidden() {
    // What eframe runs for a window minimized or covered draws no pass, and
    // leaves egui's time where the last pass put it: a refresh timed by it
    // never came due until the window showed again.
    let context = egui::Context::default();
    let shown = egui::RawInput {
        time: Some(1.0),
        ..Default::default()
    };
    context.run_ui(shown, |_| {}).drop_without_applying_deltas();
    let hidden = egui::RawInput {
        time: Some(500.0),
        ..Default::default()
    };
    let _ = context.run_logic(&hidden, |context| {
        assert_eq!(context.input(|input| input.time), 1.0);
    });

    // The window's own clock goes on.
    let desktop = DesktopApp::with_context(&context, true, Settings::default());
    let before = desktop.clock();
    std::thread::sleep(std::time::Duration::from_millis(5));
    assert!(desktop.clock() > before);
}

#[test]
fn a_minimized_window_counts_as_away_when_mail_is_checked() {
    // A minimized window draws no pass, so egui goes on saying it has the
    // keyboard: mail was checked every minute, as in front, not every three.
    let context = egui::Context::default();
    let desktop = DesktopApp::with_context(&context, true, Settings::default());
    let has_focus = |minimized| {
        let mut input = egui::RawInput {
            focused: true,
            ..Default::default()
        };
        input.viewports.insert(
            egui::ViewportId::ROOT,
            egui::ViewportInfo {
                minimized: Some(minimized),
                ..Default::default()
            },
        );
        context.run_ui(input, |_| {}).drop_without_applying_deltas();
        desktop.app_has_focus(&context)
    };

    assert!(has_focus(false));
    assert!(!has_focus(true));
}

#[test]
fn settled_settings_are_written_off_the_interface() {
    let context = egui::Context::default();
    let mut desktop = DesktopApp::with_context(&context, true, Settings::default());
    desktop.dispatch(Message::SetConfirmLinks(false), &context);
    assert!(desktop.app.settings_unsaved());

    // The change settles, and the frame after the quiet time writes it.
    for time in [0.0, f64::from(SETTINGS_QUIET) + 0.1] {
        context
            .run_ui(egui::RawInput::default(), |ui| {
                desktop.save_settled_settings(time, ui.ctx());
            })
            .drop_without_applying_deltas();
    }
    // The write's result comes back through the runtime.
    for _ in 0..200 {
        desktop.drain_runtime(&context);
        if !desktop.app.settings_unsaved() {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    panic!("the settled change was never written");
}

#[test]
fn closing_while_signing_out_waits_until_the_session_is_forgotten() {
    let context = egui::Context::default();
    let mut desktop = DesktopApp::with_context(&context, true, Settings::default());
    desktop.app.set_auth_state(AuthState::SigningOut);

    let commands = native_close(&mut desktop, &context);
    assert!(commands.contains(&egui::ViewportCommand::CancelClose));
    assert!(!desktop.window_close_approved);

    // The sign-out ends: this device has forgotten the session.
    desktop.app.set_auth_state(AuthState::SignedOut);
    let mut output = context.run_logic(&egui::RawInput::default(), |context| {
        desktop.check_window_close(context);
    });
    let commands = output
        .viewport_commands
        .remove(&egui::ViewportId::ROOT)
        .unwrap_or_default();
    assert!(commands.contains(&egui::ViewportCommand::Close));
    assert!(desktop.window_close_approved);
}

fn signed_in(desktop: &DesktopApp) -> bool {
    desktop.app.auth_state().is_authenticated()
}

#[test]
fn signing_out_waits_for_changes_on_their_way_to_proton() {
    let context = egui::Context::default();
    let (mut desktop, sent) = window_with_a_change_on_its_way(&context);

    // In the demo, signing out is leaving it; it waits the same way.
    desktop.dispatch(Message::Logout, &context);
    assert!(signed_in(&desktop));
    assert_eq!(desktop.deferred_leave.waiting(), Some(close::Leaving::Demo));

    // Once Proton has the change, the sign-out goes ahead by itself.
    let _ = desktop
        .app
        .mailbox_mut()
        .unwrap()
        .finish_action(&sent, Ok(()));
    let _ = context.run_logic(&egui::RawInput::default(), |context| {
        desktop.check_window_close(context);
    });
    assert!(!signed_in(&desktop));
    assert_eq!(desktop.deferred_leave.waiting(), None);
}

#[test]
fn signing_out_again_while_changes_are_on_their_way_signs_out_at_once() {
    let context = egui::Context::default();
    let (mut desktop, _) = window_with_a_change_on_its_way(&context);

    desktop.dispatch(Message::Logout, &context);
    assert!(signed_in(&desktop));
    desktop.dispatch(Message::Logout, &context);
    assert!(!signed_in(&desktop));
}

#[test]
fn main_window_close_requires_explicit_discard_in_both_composer_placements() {
    for placement in [ComposePlacement::ReadingPane, ComposePlacement::Window] {
        let context = egui::Context::default();
        let mut desktop = DesktopApp::with_context(&context, true, Settings::default());
        desktop.dispatch(Message::SetComposePlacement(placement), &context);
        desktop.dispatch(Message::OpenCompose, &context);
        desktop.dispatch(
            Message::ComposeChanged(crate::app::ComposeField::Body, "Keep this draft".into()),
            &context,
        );
        for _ in 0..2 {
            assert!(
                native_close(&mut desktop, &context).contains(&egui::ViewportCommand::CancelClose)
            );
            assert_eq!(desktop.pending_discard, Some(close::Leaving::Window));
            assert!(!desktop.window_close_approved);
            assert_eq!(
                desktop
                    .app
                    .compose()
                    .unwrap()
                    .field(crate::app::ComposeField::Body),
                "Keep this draft"
            );
        }
        desktop.resolve_discard(Message::CancelDiscard, &context);
        assert_eq!(desktop.pending_discard, None);
        assert!(desktop.app.compose().is_some());
        native_close(&mut desktop, &context);
        desktop.resolve_discard(Message::DiscardCompose, &context);
        assert!(desktop.app.compose().is_none());
        assert!(desktop.window_close_approved);
    }
}

#[test]
fn changing_account_asks_before_dropping_a_written_message() {
    let context = egui::Context::default();
    let mut desktop = DesktopApp::with_context(&context, true, Settings::default());
    desktop.app = App::signed_in_as("user-1", "alex@proton.me");
    desktop.dispatch(Message::OpenCompose, &context);
    desktop.dispatch(
        Message::ComposeChanged(crate::app::ComposeField::Body, "Keep this draft".into()),
        &context,
    );
    desktop.dispatch(Message::AddAccount, &context);
    assert_eq!(desktop.pending_discard, Some(close::Leaving::Account));
    assert!(matches!(desktop.pending_account, Some(Message::AddAccount)));
    assert!(signed_in(&desktop));
    desktop.resolve_discard(Message::CancelDiscard, &context);
    assert!(desktop.pending_account.is_none());
    assert!(desktop.app.compose().is_some());
    assert!(signed_in(&desktop));

    // Discarded, the account is left for the sign-in screen, its session kept.
    desktop.dispatch(Message::AddAccount, &context);
    desktop.resolve_discard(Message::DiscardCompose, &context);
    assert!(desktop.app.compose().is_none());
    assert_eq!(desktop.app.auth_state(), &AuthState::SignedOut);
    assert_eq!(desktop.app.other_accounts().count(), 1);
}

#[test]
fn closing_asks_before_dropping_a_draft_kept_for_its_account() {
    let context = egui::Context::default();
    let mut desktop = DesktopApp::with_context(&context, true, Settings::default());
    desktop.app = App::signed_in_as("user-1", "alex@proton.me");
    desktop.dispatch(Message::OpenCompose, &context);
    desktop.dispatch(
        Message::ComposeChanged(crate::app::ComposeField::Body, "Keep this draft".into()),
        &context,
    );
    desktop.dispatch(
        Message::ConversationsLoaded(1, Err(crate::mail::MailboxError::SessionExpired)),
        &context,
    );
    assert!(desktop.app.has_parked_draft());

    assert!(native_close(&mut desktop, &context).contains(&egui::ViewportCommand::CancelClose));
    assert_eq!(desktop.pending_discard, Some(close::Leaving::Window));
    desktop.resolve_discard(Message::CancelDiscard, &context);
    assert!(desktop.app.has_parked_draft());

    native_close(&mut desktop, &context);
    desktop.resolve_discard(Message::DiscardCompose, &context);
    assert!(!desktop.app.has_parked_draft());
    assert!(desktop.window_close_approved);
}

#[test]
fn untouched_main_window_closes_but_native_dialogs_block_it() {
    let context = egui::Context::default();
    let mut desktop = DesktopApp::with_context(&context, true, Settings::default());
    desktop.dispatch(Message::OpenCompose, &context);
    desktop.file_dialog_open = true;
    assert!(native_close(&mut desktop, &context).contains(&egui::ViewportCommand::CancelClose));
    assert!(!desktop.window_close_approved);
    assert_eq!(desktop.pending_discard, None);
    desktop.file_dialog_open = false;
    assert!(native_close(&mut desktop, &context).contains(&egui::ViewportCommand::Close));
    assert!(desktop.window_close_approved);
}

#[test]
fn pending_send_cannot_be_discarded_by_a_window_close_decision() {
    let context = egui::Context::default();
    let mut desktop = DesktopApp::with_context(&context, true, Settings::default());
    desktop.dispatch(Message::OpenCompose, &context);
    desktop.dispatch(
        Message::ComposeChanged(crate::app::ComposeField::To, "alex@example.com".into()),
        &context,
    );
    native_close(&mut desktop, &context);
    desktop.dispatch(Message::Send, &context);
    assert!(desktop.app.compose().unwrap().in_flight());
    desktop.resolve_discard(Message::DiscardCompose, &context);
    assert!(desktop.app.compose().unwrap().in_flight());
    assert!(!desktop.window_close_approved);
    assert!(native_close(&mut desktop, &context).contains(&egui::ViewportCommand::CancelClose));
}

#[test]
fn the_send_key_waits_while_a_file_dialog_is_choosing_attachments() {
    let context = egui::Context::default();
    let mut desktop = DesktopApp::with_context(&context, true, Settings::default());
    theme::install(&context);
    desktop.dispatch(Message::OpenCompose, &context);
    desktop.dispatch(
        Message::ComposeChanged(crate::app::ComposeField::To, "alex@example.com".into()),
        &context,
    );
    let command_enter = || egui::RawInput {
        events: vec![
            egui::Event::ModifiersChanged(egui::Modifiers::COMMAND),
            egui::Event::Key {
                key: egui::Key::Enter,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::COMMAND,
            },
        ],
        ..Default::default()
    };

    // The composer's own window may have its picker open while the main
    // window takes the key: the files still to come would be left out.
    desktop.file_dialog_open = true;
    context
        .run_ui(command_enter(), |ui| desktop.keyboard_shortcuts(ui.ctx()))
        .drop_without_applying_deltas();
    assert!(!desktop.app.compose().unwrap().in_flight());

    desktop.file_dialog_open = false;
    context
        .run_ui(command_enter(), |ui| desktop.keyboard_shortcuts(ui.ctx()))
        .drop_without_applying_deltas();
    assert!(desktop.app.compose().unwrap().in_flight());
}

#[test]
fn signing_out_asks_before_discarding_a_written_message() {
    let context = egui::Context::default();
    let mut desktop = DesktopApp::with_context(&context, true, Settings::default());
    desktop.dispatch(Message::OpenCompose, &context);
    desktop.dispatch(
        Message::ComposeChanged(crate::app::ComposeField::Body, "Keep this draft".into()),
        &context,
    );

    desktop.dispatch(Message::Logout, &context);
    assert_eq!(desktop.pending_discard, Some(close::Leaving::Demo));
    desktop.resolve_discard(Message::CancelDiscard, &context);
    assert!(desktop.app.compose().is_some());
    assert!(desktop.app.auth_state().is_authenticated());

    desktop.dispatch(Message::Logout, &context);
    desktop.resolve_discard(Message::DiscardCompose, &context);
    assert!(desktop.app.compose().is_none());
    assert!(matches!(desktop.app.auth_state(), AuthState::SignedOut));
}

/// A demo window with a message written in it.
fn window_with_a_written_message(context: &egui::Context, settings: Settings) -> DesktopApp {
    let mut desktop = DesktopApp::with_context(context, true, settings);
    desktop.dispatch(Message::OpenCompose, context);
    desktop.dispatch(
        Message::ComposeChanged(crate::app::ComposeField::Body, "Keep this draft".into()),
        context,
    );
    desktop
}

/// Runs the window's close checks, taking in the runtime's answers first,
/// until `left` says the window went ahead; the main window's commands of
/// the pass that did.
fn passes_until(
    desktop: &mut DesktopApp,
    context: &egui::Context,
    left: impl Fn(&DesktopApp) -> bool,
) -> Vec<egui::ViewportCommand> {
    for _ in 0..200 {
        desktop.drain_runtime(context);
        let mut output = context.run_logic(&egui::RawInput::default(), |context| {
            desktop.check_window_close(context);
        });
        if left(desktop) {
            return output
                .viewport_commands
                .remove(&egui::ViewportId::ROOT)
                .unwrap_or_default();
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    panic!("the written message was never saved, or the window never went ahead");
}

#[test]
fn closing_the_window_saves_a_written_message_first_when_settings_say_so() {
    let context = egui::Context::default();
    let mut settings = Settings::default();
    settings.save_drafts_on_close = true;
    let mut desktop = window_with_a_written_message(&context, settings);

    // Nothing is asked: the window stays open only while Proton takes it.
    assert!(native_close(&mut desktop, &context).contains(&egui::ViewportCommand::CancelClose));
    assert_eq!(desktop.pending_discard, None);
    assert_eq!(desktop.saving_to_leave, Some(close::Leaving::Window));
    assert!(!desktop.window_close_approved);

    let commands = passes_until(&mut desktop, &context, |desktop| {
        desktop.window_close_approved
    });
    assert!(commands.contains(&egui::ViewportCommand::Close));
    assert!(desktop.app.compose().is_none());
    assert_eq!(desktop.saving_to_leave, None);
}

#[test]
fn saving_from_the_question_signs_out_once_the_draft_is_kept() {
    let context = egui::Context::default();
    let mut desktop = window_with_a_written_message(&context, Settings::default());

    desktop.dispatch(Message::Logout, &context);
    assert_eq!(desktop.pending_discard, Some(close::Leaving::Demo));
    desktop.resolve_discard(Message::SaveDraft, &context);
    assert_eq!(desktop.pending_discard, None);
    assert_eq!(desktop.saving_to_leave, Some(close::Leaving::Demo));
    assert!(desktop.app.auth_state().is_authenticated());

    passes_until(&mut desktop, &context, |desktop| {
        matches!(desktop.app.auth_state(), AuthState::SignedOut)
    });
    assert!(desktop.app.compose().is_none());
    assert_eq!(desktop.saving_to_leave, None);
}

#[test]
fn a_message_that_could_not_be_saved_calls_off_leaving() {
    let context = egui::Context::default();
    let mut desktop = window_with_a_written_message(&context, Settings::default());
    // The save is on its way, answered here by hand as Proton would.
    let _ = desktop.app.update(Message::SaveDraft);
    desktop.saving_to_leave = Some(close::Leaving::Demo);
    let (epoch, compose) = (
        desktop.app.session_epoch(),
        desktop.app.compose().unwrap().id(),
    );
    let pass = |desktop: &mut DesktopApp| {
        let _ = context.run_logic(&egui::RawInput::default(), |context| {
            desktop.check_window_close(context);
        });
    };

    pass(&mut desktop);
    assert_eq!(desktop.saving_to_leave, Some(close::Leaving::Demo));

    let failed = crate::mail::SendError::Mailbox(crate::mail::MailboxError::Connection);
    let _ = desktop
        .app
        .update(Message::DraftWritten(epoch, compose, true, Err(failed)));
    pass(&mut desktop);
    assert_eq!(desktop.saving_to_leave, None);
    assert!(desktop.app.auth_state().is_authenticated());
    assert!(matches!(
        desktop.app.compose().map(crate::app::Compose::sending),
        Some(crate::app::Sending::SaveFailed(_))
    ));

    // Once called off, a save that goes through later leaves nothing.
    desktop.dispatch(Message::SaveDraft, &context);
    for _ in 0..200 {
        desktop.drain_runtime(&context);
        pass(&mut desktop);
        if desktop.app.compose().is_none() {
            assert!(desktop.app.auth_state().is_authenticated());
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    panic!("the message was never saved");
}

#[test]
fn a_message_being_sent_keeps_the_session_open() {
    let context = egui::Context::default();
    let mut desktop = DesktopApp::with_context(&context, true, Settings::default());
    desktop.dispatch(Message::OpenCompose, &context);
    desktop.dispatch(
        Message::ComposeChanged(crate::app::ComposeField::To, "alex@example.com".into()),
        &context,
    );
    desktop.dispatch(Message::Send, &context);

    desktop.dispatch(Message::Logout, &context);
    assert_eq!(desktop.pending_discard, None, "a send cannot be discarded");
    assert!(desktop.app.compose().unwrap().in_flight());
    assert!(desktop.app.auth_state().is_authenticated());
}

#[test]
fn main_close_from_settings_asks_only_about_the_draft() {
    let (mut desktop, context) = demo_with_settings();
    desktop.dispatch(Message::OpenCompose, &context);
    desktop.dispatch(
        Message::ComposeChanged(crate::app::ComposeField::Body, "Draft".into()),
        &context,
    );
    desktop.dispatch(Message::ShowSettings(true), &context);
    desktop.dispatch(Message::SetConfirmLinks(false), &context);
    assert!(native_close(&mut desktop, &context).contains(&egui::ViewportCommand::CancelClose));
    assert_eq!(desktop.pending_discard, Some(close::Leaving::Window));
    assert!(!desktop.window_close_approved);
    desktop.resolve_discard(Message::CancelDiscard, &context);
    assert!(desktop.app.compose().is_some());
    native_close(&mut desktop, &context);
    desktop.resolve_discard(Message::DiscardCompose, &context);
    assert!(desktop.window_close_approved);
    assert!(!desktop.app.settings().confirm_links);
}

#[cfg(target_os = "macos")]
#[test]
fn native_commands_leave_settings_and_never_replace_an_existing_draft() {
    let (mut desktop, context) = demo_with_settings();
    desktop.native_action(macos::Action::NewMessage, &context);
    assert!(!desktop.app.showing_settings());
    let draft = desktop.app.compose().unwrap().id();
    desktop.native_action(macos::Action::NewMessage, &context);
    assert_eq!(desktop.app.compose().unwrap().id(), draft);
    desktop.native_action(macos::Action::Settings, &context);
    assert!(desktop.app.showing_settings());
    desktop.native_action(macos::Action::Settings, &context);
    assert!(desktop.app.showing_settings());
    desktop.dispatch(Message::Logout, &context);
    desktop.native_action(macos::Action::NewMessage, &context);
    assert!(desktop.app.compose().is_none());
}

#[test]
fn a_finished_draft_leaves_no_editor_memory_behind() {
    let context = egui::Context::default();
    let mut desktop = DesktopApp::with_context(&context, true, Settings::default());
    desktop.dispatch(Message::OpenCompose, &context);
    let draft = desktop.app.compose().unwrap().id();
    desktop.forget_finished_draft(&context);
    compose::remember_draft(&context, draft);

    desktop.forget_finished_draft(&context);
    assert!(
        compose::remembers_draft(&context, draft),
        "an open draft keeps its undo history"
    );

    desktop.dispatch(Message::CloseCompose, &context);
    desktop.forget_finished_draft(&context);
    assert!(!compose::remembers_draft(&context, draft));
}

#[test]
fn changing_folders_releases_a_superseded_poll_even_without_its_response() {
    let context = egui::Context::default();
    let mut desktop = DesktopApp::with_context(&context, true, Settings::default());
    let demo = crate::mail::demo::DemoMailbox::new();
    desktop.dispatch(
        Message::ConversationsLoaded(
            1,
            demo.list_conversations(&Folder::INBOX, 0, 50, crate::mail::demo::now()),
        ),
        &context,
    );
    assert!(
        !desktop
            .auto_refresh
            .should_start(0.0, auto_refresh::FOREGROUND)
    );
    desktop.dispatch(Message::AutoRefreshMailbox, &context);
    let crate::app::ListStatus::Refreshing(request) = desktop.app.mailbox().unwrap().status()
    else {
        panic!("expected refresh");
    };
    desktop.auto_refresh.started(request);

    let sent = Folder::System(crate::mail::MailFolder::Sent);
    desktop.dispatch(Message::SelectFolder(sent), &context);
    // The old result need never arrive for the scheduler to recover. The
    // folder change released it by the window's clock, so what follows is
    // timed from there.
    let now = desktop.clock();
    assert!(desktop.auto_refresh.repaint_after(now, true).is_some());
    assert!(
        desktop
            .auto_refresh
            .should_start(now + 60.0, auto_refresh::FOREGROUND)
    );
}

#[test]
fn stale_pages_do_not_reset_polling_backoff() {
    let context = egui::Context::default();
    let mut desktop = DesktopApp::with_context(&context, true, Settings::default());
    assert!(
        !desktop
            .auto_refresh
            .should_start(0.0, auto_refresh::FOREGROUND)
    );
    assert!(
        desktop
            .auto_refresh
            .should_start(60.0, auto_refresh::FOREGROUND)
    );
    desktop.auto_refresh.started(7);
    desktop.auto_refresh.page_finished(7, false, 61.0);
    let page = crate::mail::demo::DemoMailbox::new().list_conversations(
        &Folder::INBOX,
        0,
        50,
        crate::mail::demo::now(),
    );
    desktop.dispatch(Message::ConversationsLoaded(99, page), &context);
    assert!(
        !desktop
            .auto_refresh
            .should_start(100.0, auto_refresh::FOREGROUND)
    );
    assert!(
        desktop
            .auto_refresh
            .should_start(181.0, auto_refresh::FOREGROUND)
    );
}

#[test]
fn file_dialog_slot_blocks_duplicates_and_releases_after_a_stale_cancellation() {
    let context = egui::Context::default();
    let mut desktop = DesktopApp::with_context(&context, true, Settings::default());
    desktop.dispatch(Message::OpenCompose, &context);
    let draft = desktop.app.compose().unwrap().id();
    // Model an already-open native picker without opening a GUI in CI.
    desktop.file_dialog_open = true;
    desktop.dispatch(Message::PickComposeAttachments, &context);
    desktop.dispatch(
        Message::SaveAttachmentAs {
            message_id: "message".into(),
            attachment_id: "file".into(),
            name: "report.pdf".into(),
        },
        &context,
    );
    assert!(desktop.file_dialog_open);
    assert!(desktop.app.saving_attachment().is_none());
    desktop.dispatch(Message::CloseCompose, &context);
    assert!(desktop.app.compose().is_none());
    desktop.dispatch(Message::AddComposeAttachments(draft, Vec::new()), &context);
    assert!(!desktop.file_dialog_open);
    assert!(desktop.app.compose().is_none());
}

#[test]
fn compact_navigation_follows_open_search_and_compose_without_losing_a_draft() {
    let context = egui::Context::default();
    let mut desktop = DesktopApp::with_context(&context, true, Settings::default());
    let page = crate::mail::demo::DemoMailbox::new().list_conversations(
        &Folder::INBOX,
        0,
        crate::mail::demo::PAGE_SIZE,
        crate::mail::demo::now(),
    );
    let id = page.as_ref().unwrap().conversations[0].id.clone();
    desktop.dispatch(Message::ConversationsLoaded(1, page), &context);
    desktop.dispatch(Message::SelectConversation(id.clone()), &context);
    assert_eq!(desktop.ui.compact_view, mailbox::CompactView::Reader);
    desktop.ui.compact_view = mailbox::CompactView::Mail;
    desktop.dispatch(Message::SelectConversation(id), &context);
    assert_eq!(desktop.ui.compact_view, mailbox::CompactView::Reader);
    desktop.dispatch(
        Message::KeyPressed(KeyPress::with_command(Key::Character('f'))),
        &context,
    );
    assert_eq!(desktop.ui.compact_view, mailbox::CompactView::Mail);
    assert!(desktop.ui.focus_search);
    desktop.dispatch(
        Message::KeyPressed(KeyPress::with_command(Key::Character('n'))),
        &context,
    );
    assert_eq!(desktop.ui.compact_view, mailbox::CompactView::Reader);
    desktop.dispatch(
        Message::ComposeChanged(crate::app::ComposeField::Body, "Keep this draft".into()),
        &context,
    );
    desktop.ui.compact_view = mailbox::CompactView::Mail;
    desktop.dispatch(Message::SelectFolder(Folder::INBOX), &context);
    assert_eq!(
        desktop
            .app
            .compose()
            .unwrap()
            .field(crate::app::ComposeField::Body),
        "Keep this draft"
    );
    desktop.dispatch(Message::ShowSettings(true), &context);
    desktop.dispatch(Message::ShowSettings(false), &context);
    assert_eq!(
        desktop
            .app
            .compose()
            .unwrap()
            .field(crate::app::ComposeField::Body),
        "Keep this draft"
    );
}

fn demo_with_settings() -> (DesktopApp, egui::Context) {
    let context = egui::Context::default();
    let mut desktop = DesktopApp::with_context(&context, true, Settings::default());
    desktop.dispatch(Message::ShowSettings(true), &context);
    (desktop, context)
}

#[test]
fn command_equals_steps_the_zoom_with_settings_open() {
    let (mut desktop, context) = demo_with_settings();
    theme::install(&context);
    let zoom_in = egui::RawInput {
        events: vec![egui::Event::Key {
            key: egui::Key::Equals,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::COMMAND,
        }],
        ..Default::default()
    };
    let output = context.run_ui(zoom_in, |ui| desktop.zoom_shortcuts(ui.ctx()));
    output.drop_without_applying_deltas();

    assert_eq!(desktop.app.settings().zoom, 1.15);
    // egui no longer zooms on its own, so no frame shows another scale.
    assert_eq!(context.zoom_factor(), 1.0);
}

#[cfg(target_os = "windows")]
#[test]
fn ctrl_alt_types_on_windows_instead_of_taking_ctrl_shortcuts() {
    let context = egui::Context::default();
    let mut desktop = DesktopApp::with_context(&context, true, Settings::default());
    theme::install(&context);
    let mut press = |key, modifiers| {
        let raw = egui::RawInput {
            events: vec![
                egui::Event::ModifiersChanged(modifiers),
                egui::Event::Key {
                    key,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers,
                },
            ],
            ..Default::default()
        };
        context
            .run_ui(raw, |ui| {
                desktop.zoom_shortcuts(ui.ctx());
                desktop.keyboard_shortcuts(ui.ctx());
            })
            .drop_without_applying_deltas();
        (desktop.app.compose().is_some(), desktop.app.settings().zoom)
    };
    let ctrl_alt = egui::Modifiers::COMMAND | egui::Modifiers::ALT;

    // "ń" on a Polish layout, and "}" on a German one.
    assert_eq!(press(egui::Key::N, ctrl_alt), (false, 1.0));
    assert_eq!(press(egui::Key::Num0, ctrl_alt), (false, 1.0));
    assert_eq!(press(egui::Key::Equals, ctrl_alt), (false, 1.0));
    // Ctrl alone still takes them.
    assert_eq!(
        press(egui::Key::Equals, egui::Modifiers::COMMAND),
        (false, 1.15)
    );
    assert_eq!(press(egui::Key::N, egui::Modifiers::COMMAND), (true, 1.15));
}

#[test]
fn a_typed_key_is_a_shortcut_unless_a_field_has_the_keyboard() {
    let context = egui::Context::default();
    let mut desktop = DesktopApp::with_context(&context, true, Settings::default());
    theme::install(&context);
    let mut field = String::new();
    let mut frame = |desktop: &mut DesktopApp, typed: &str, shift: bool, in_field: bool| {
        let modifiers = egui::Modifiers {
            shift,
            ..Default::default()
        };
        let raw = egui::RawInput {
            events: vec![
                egui::Event::ModifiersChanged(modifiers),
                egui::Event::Text(typed.to_owned()),
            ],
            ..Default::default()
        };
        context
            .run_ui(raw, |ui| {
                let edit = ui.text_edit_singleline(&mut field);
                if in_field {
                    edit.request_focus();
                } else {
                    edit.surrender_focus();
                }
                desktop.keyboard_shortcuts(ui.ctx());
            })
            .drop_without_applying_deltas();
    };

    frame(&mut desktop, "", false, true);
    frame(&mut desktop, "n", false, true);
    assert!(desktop.app.compose().is_none(), "typed into the field");
    frame(&mut desktop, "", false, false);

    // Shift counts with a letter, and not with a symbol it types.
    frame(&mut desktop, "U", true, false);
    assert_eq!(
        desktop.app.mailbox().unwrap().filter(),
        crate::mail::ListFilter::Unread
    );
    frame(&mut desktop, "n", false, false);
    assert!(desktop.app.compose().is_some());
    frame(&mut desktop, "?", true, false);
    assert!(desktop.app.showing_settings());
}

#[test]
fn f9_folds_the_sidebar_where_no_menu_does() {
    let context = egui::Context::default();
    let mut desktop = DesktopApp::with_context(&context, true, Settings::default());
    theme::install(&context);
    let mut press = |modifiers| {
        let raw = egui::RawInput {
            events: vec![
                egui::Event::ModifiersChanged(modifiers),
                egui::Event::Key {
                    key: egui::Key::F9,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers,
                },
            ],
            ..Default::default()
        };
        context
            .run_ui(raw, |ui| desktop.keyboard_shortcuts(ui.ctx()))
            .drop_without_applying_deltas();
        desktop.app.settings().sidebar_folded
    };

    // Held with Ctrl, or Cmd, it is no shortcut of the mailbox.
    assert!(!press(egui::Modifiers::COMMAND));
    // On macOS the View menu folds it, with Control-Command-S.
    assert_eq!(press(egui::Modifiers::NONE), cfg!(not(target_os = "macos")));
}

#[test]
fn zoom_keys_in_the_composer_window_reach_the_shell() {
    let context = egui::Context::default();
    let mut desktop = DesktopApp::with_context(&context, true, Settings::default());
    desktop.dispatch(Message::OpenCompose, &context);
    let zoom_out = egui::RawInput {
        events: vec![egui::Event::Key {
            key: egui::Key::Minus,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::COMMAND,
        }],
        ..Default::default()
    };
    // Without a backend the window is drawn inside this one, with its keys.
    let mut zoom = None;
    let output = context.run_ui(zoom_out, |ui| {
        let compose = desktop.app.compose().unwrap();
        zoom = compose::show_window(
            ui.ctx(),
            compose,
            false,
            Vec::new(),
            &mut theme::TitleBar::default(),
        )
        .zoom;
    });
    output.drop_without_applying_deltas();

    assert_eq!(zoom, Some(settings::ZoomStep::Out));
}

#[derive(Debug)]
struct DroppedFile(std::path::PathBuf);

impl egui::DroppedFile for DroppedFile {
    fn path(&self) -> &std::path::Path {
        &self.0
    }

    fn bytes(&self) -> Result<Vec<u8>, String> {
        Ok(Vec::new())
    }
}

#[test]
fn files_dropped_on_the_composer_window_reach_the_shell() {
    let context = egui::Context::default();
    let mut desktop = DesktopApp::with_context(&context, true, Settings::default());
    desktop.dispatch(Message::OpenCompose, &context);
    let path = std::env::temp_dir().join("agenda, ñ.pdf");
    let drop = egui::RawInput {
        dropped_files: vec![std::sync::Arc::new(DroppedFile(path.clone()))],
        ..Default::default()
    };
    let mut dropped = Vec::new();
    let output = context.run_ui(drop, |ui| {
        let compose = desktop.app.compose().unwrap();
        dropped = compose::show_window(
            ui.ctx(),
            compose,
            false,
            Vec::new(),
            &mut theme::TitleBar::default(),
        )
        .dropped;
    });
    output.drop_without_applying_deltas();

    assert_eq!(dropped, [path]);
}

/// What the composer's own window makes of `input` for the draft open in
/// `desktop`, `blocked` while a dialog of the mailbox window holds the app,
/// and whether the window turned down a request to close it.
fn composer_window_pass(
    desktop: &DesktopApp,
    context: &egui::Context,
    input: egui::RawInput,
    blocked: bool,
) -> (compose::WindowPass, bool) {
    let mut pass = None;
    let output = context.run_ui(input, |ui| {
        let compose = desktop.app.compose().unwrap();
        pass = Some(compose::show_window(
            ui.ctx(),
            compose,
            blocked,
            Vec::new(),
            &mut theme::TitleBar::default(),
        ));
    });
    // Without a backend the window is drawn inside this one, so its commands
    // go to this one.
    let kept_open = output
        .viewport_output
        .get(&egui::ViewportId::ROOT)
        .is_some_and(|viewport| {
            viewport
                .commands
                .contains(&egui::ViewportCommand::CancelClose)
        });
    output.drop_without_applying_deltas();
    (pass.unwrap(), kept_open)
}

/// `key` pressed with `modifiers` held, as the window reports it.
fn key_with(key: egui::Key, modifiers: egui::Modifiers) -> egui::RawInput {
    egui::RawInput {
        events: vec![
            egui::Event::ModifiersChanged(modifiers),
            egui::Event::Key {
                key,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers,
            },
        ],
        ..Default::default()
    }
}

/// The system asking to close the window.
fn close_request() -> egui::RawInput {
    let mut input = egui::RawInput::default();
    let viewport = input.viewports.get_mut(&egui::ViewportId::ROOT).unwrap();
    viewport.events.push(egui::ViewportEvent::Close);
    input
}

#[test]
fn escape_in_the_composer_window_closes_the_draft_or_keeps_writing() {
    let context = egui::Context::default();
    let mut desktop = DesktopApp::with_context(&context, true, Settings::default());
    desktop.dispatch(Message::OpenCompose, &context);
    let escape = || key_with(egui::Key::Escape, egui::Modifiers::NONE);

    let (pass, _) = composer_window_pass(&desktop, &context, escape(), false);
    assert!(matches!(pass.messages[..], [Message::CloseCompose]));

    desktop.dispatch(
        Message::ComposeChanged(crate::app::ComposeField::Body, "Hello".into()),
        &context,
    );
    desktop.dispatch(Message::CloseCompose, &context);
    assert!(desktop.app.compose().unwrap().confirming_discard());
    let (pass, _) = composer_window_pass(&desktop, &context, escape(), false);
    assert!(
        !pass.messages.is_empty()
            && pass
                .messages
                .iter()
                .all(|message| matches!(message, Message::CancelDiscard))
    );
}

#[test]
fn command_enter_in_the_composer_window_sends_only_a_message_that_can_go() {
    let context = egui::Context::default();
    let mut desktop = DesktopApp::with_context(&context, true, Settings::default());
    desktop.dispatch(Message::OpenCompose, &context);
    let send = || key_with(egui::Key::Enter, egui::Modifiers::COMMAND);

    let (pass, _) = composer_window_pass(&desktop, &context, send(), false);
    assert!(pass.messages.is_empty(), "no recipient yet");

    desktop.dispatch(
        Message::ComposeChanged(crate::app::ComposeField::To, "team@example.org".into()),
        &context,
    );
    let (pass, _) = composer_window_pass(&desktop, &context, send(), false);
    assert!(matches!(pass.messages[..], [Message::Send]));

    desktop.dispatch(Message::Send, &context);
    assert!(desktop.app.compose().unwrap().in_flight());
    let (pass, _) = composer_window_pass(&desktop, &context, send(), false);
    assert!(pass.messages.is_empty(), "already on its way");
}

#[test]
fn closing_the_composer_window_drops_only_what_needs_no_second_thought() {
    let context = egui::Context::default();
    let mut desktop = DesktopApp::with_context(&context, true, Settings::default());
    desktop.dispatch(Message::OpenCompose, &context);

    let (pass, kept_open) = composer_window_pass(&desktop, &context, close_request(), false);
    assert!(matches!(pass.messages[..], [Message::DiscardCompose]) && !kept_open);

    desktop.dispatch(
        Message::ComposeChanged(crate::app::ComposeField::Body, "Hello".into()),
        &context,
    );
    let (pass, kept_open) = composer_window_pass(&desktop, &context, close_request(), false);
    assert!(matches!(pass.messages[..], [Message::CloseCompose]) && kept_open);

    // Closing again while asked is the answer.
    desktop.dispatch(Message::CloseCompose, &context);
    let (pass, kept_open) = composer_window_pass(&desktop, &context, close_request(), false);
    assert!(matches!(pass.messages[..], [Message::DiscardCompose]) && !kept_open);

    // While a dialog of the mailbox window holds the app, nothing reaches
    // the draft, a dropped file included.
    let mut held = close_request();
    held.dropped_files
        .push(std::sync::Arc::new(DroppedFile("notes.txt".into())));
    let (pass, kept_open) = composer_window_pass(&desktop, &context, held, true);
    assert!(pass.messages.is_empty() && pass.dropped.is_empty() && kept_open);

    desktop.dispatch(Message::CancelDiscard, &context);
    desktop.dispatch(
        Message::ComposeChanged(crate::app::ComposeField::To, "team@example.org".into()),
        &context,
    );
    desktop.dispatch(Message::Send, &context);
    let (pass, kept_open) = composer_window_pass(&desktop, &context, close_request(), false);
    assert!(pass.messages.is_empty() && kept_open, "on its way");
}

#[test]
fn dropped_files_join_the_draft_unless_a_file_dialog_is_open() {
    let context = egui::Context::default();
    let mut desktop = DesktopApp::with_context(&context, true, Settings::default());
    desktop.dispatch(Message::OpenCompose, &context);
    let first = std::path::PathBuf::from("/tmp/first.pdf");
    let second = std::path::PathBuf::from("/tmp/second.pdf");

    // The picker is choosing: a drop must not join, nor free its slot.
    desktop.file_dialog_open = true;
    desktop.attach_dropped(vec![first.clone()], &context);
    assert!(desktop.app.compose().unwrap().attachments().is_empty());
    assert!(desktop.file_dialog_open);

    desktop.file_dialog_open = false;
    desktop.attach_dropped(vec![first.clone(), second.clone()], &context);
    assert_eq!(
        desktop.app.compose().unwrap().attachments(),
        [first, second]
    );
}

#[test]
fn files_dragged_over_the_draft_show_where_they_go() {
    let context = egui::Context::default();
    theme::install(&context);
    let (mut app, _) = App::boot(true, Settings::default());
    let _ = app.update(Message::OpenCompose);
    let hovering = egui::RawInput {
        hovered_files: vec![egui::HoveredFile::default()],
        ..Default::default()
    };
    let output = context.run_ui(hovering, |ui| {
        compose::show_in_pane(ui, app.compose().unwrap(), &mut Vec::new());
    });
    let shows_hint = output.shapes.iter().any(|clipped| {
        matches!(&clipped.shape, egui::epaint::Shape::Text(text)
            if text.galley.text() == "Drop files to attach")
    });
    output.drop_without_applying_deltas();
    assert!(shows_hint);
}

#[test]
fn sign_out_clears_the_saved_conversation_viewport() {
    let context = egui::Context::default();
    let mut desktop = DesktopApp::with_context(&context, true, Settings::default());
    let page = crate::mail::demo::DemoMailbox::new().list_conversations(
        &Folder::INBOX,
        0,
        crate::mail::demo::PAGE_SIZE,
        crate::mail::demo::now(),
    );
    desktop.dispatch(Message::ConversationsLoaded(1, page), &context);
    context
        .run_ui(egui::RawInput::default(), |root| {
            mailbox::show(root, &desktop.app, &mut desktop.ui, &mut Vec::new());
        })
        .drop_without_applying_deltas();
    assert!(desktop.ui.conversation_scroll.is_some());

    desktop.dispatch(Message::Logout, &context);
    assert!(desktop.app.mailbox().is_none());
    assert!(desktop.ui.conversation_scroll.is_none());
}

#[test]
fn j_moves_the_list_past_a_focused_button_but_types_into_a_focused_field() {
    let context = egui::Context::default();
    let mut desktop = DesktopApp::with_context(&context, true, Settings::default());
    let page = crate::mail::demo::DemoMailbox::new().list_conversations(
        &Folder::INBOX,
        0,
        crate::mail::demo::PAGE_SIZE,
        crate::mail::demo::now(),
    );
    desktop.dispatch(Message::ConversationsLoaded(1, page), &context);
    let rows: Vec<String> = desktop
        .app
        .mailbox()
        .unwrap()
        .visible_conversations()
        .map(|row| row.id.clone())
        .collect();
    desktop.dispatch(Message::SelectConversation(rows[0].clone()), &context);
    let mut text = String::new();
    // Focus is taken in one frame, and j pressed in the next.
    let mut press_j = |desktop: &mut DesktopApp, field: bool| {
        for events in [Vec::new(), vec![egui::Event::Text("j".into())]] {
            let input = egui::RawInput {
                events,
                ..Default::default()
            };
            context
                .run_ui(input, |ui| {
                    let widget = if field {
                        ui.add(egui::TextEdit::singleline(&mut text))
                    } else {
                        ui.button("Archive")
                    };
                    if !field || ui.ctx().memory(|memory| memory.focused()).is_none() {
                        widget.request_focus();
                    }
                    desktop.keyboard_shortcuts(ui.ctx());
                })
                .drop_without_applying_deltas();
        }
    };
    let selected = |desktop: &DesktopApp| {
        desktop
            .app
            .mailbox()
            .unwrap()
            .selected_conversation()
            .map(str::to_owned)
    };

    press_j(&mut desktop, false);
    assert_eq!(selected(&desktop), Some(rows[1].clone()));
    // The button lets focus go, so its ring does not stay behind.
    assert_eq!(context.memory(|memory| memory.focused()), None);

    press_j(&mut desktop, true);
    assert_eq!(selected(&desktop), Some(rows[1].clone()));
    assert_eq!(text, "j");
}

#[test]
fn command_a_chooses_every_conversation_but_not_from_a_text_field() {
    let context = egui::Context::default();
    let mut desktop = DesktopApp::with_context(&context, true, Settings::default());
    let page = crate::mail::demo::DemoMailbox::new().list_conversations(
        &Folder::INBOX,
        0,
        crate::mail::demo::PAGE_SIZE,
        crate::mail::demo::now(),
    );
    desktop.dispatch(Message::ConversationsLoaded(1, page), &context);
    let listed = desktop.app.mailbox().unwrap().visible_count();
    let mut text = String::new();
    // Focus is taken in one frame, and Command and A pressed in the next; the
    // keys held are whatever `held` says, as for the Edit menu's Select All,
    // clicked with none.
    let mut press = |desktop: &mut DesktopApp, field: bool, held: egui::Modifiers| {
        let command_a = egui::Event::Key {
            key: egui::Key::A,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::COMMAND,
        };
        let events = [
            Vec::new(),
            vec![egui::Event::ModifiersChanged(held), command_a],
        ];
        for events in events {
            let input = egui::RawInput {
                events,
                ..Default::default()
            };
            context
                .run_ui(input, |ui| {
                    // An id each, so focus cannot carry from one to the other.
                    let widget = if field {
                        ui.push_id("field", |ui| ui.add(egui::TextEdit::singleline(&mut text)))
                            .inner
                    } else {
                        ui.push_id("button", |ui| ui.button("Archive")).inner
                    };
                    if !field || ui.ctx().memory(|memory| memory.focused()).is_none() {
                        widget.request_focus();
                    }
                    desktop.keyboard_shortcuts(ui.ctx());
                })
                .drop_without_applying_deltas();
        }
        desktop.app.mailbox().unwrap().selected_rows().len()
    };

    assert_eq!(press(&mut desktop, true, egui::Modifiers::COMMAND), 0);
    assert_eq!(press(&mut desktop, false, egui::Modifiers::NONE), listed);
}

#[test]
fn escape_closes_an_open_menu_and_nothing_behind_it() {
    let context = egui::Context::default();
    let mut desktop = DesktopApp::with_context(&context, true, Settings::default());
    let page = crate::mail::demo::DemoMailbox::new().list_conversations(
        &Folder::INBOX,
        0,
        crate::mail::demo::PAGE_SIZE,
        crate::mail::demo::now(),
    );
    desktop.dispatch(Message::ConversationsLoaded(1, page), &context);
    let first = desktop
        .app
        .mailbox()
        .unwrap()
        .visible_conversations()
        .next()
        .unwrap()
        .id
        .clone();
    desktop.dispatch(Message::SelectConversation(first.clone()), &context);
    let escape = || egui::RawInput {
        events: vec![egui::Event::Key {
            key: egui::Key::Escape,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        }],
        ..Default::default()
    };
    let selected = |desktop: &DesktopApp| {
        desktop
            .app
            .mailbox()
            .unwrap()
            .selected_conversation()
            .map(str::to_owned)
    };

    egui::Popup::open_id(&context, egui::Id::unique("labels-menu"));
    context
        .run_ui(escape(), |ui| desktop.keyboard_shortcuts(ui.ctx()))
        .drop_without_applying_deltas();
    assert_eq!(selected(&desktop), Some(first), "the menu took Escape");

    egui::Popup::close_all(&context);
    context
        .run_ui(escape(), |ui| desktop.keyboard_shortcuts(ui.ctx()))
        .drop_without_applying_deltas();
    assert_eq!(selected(&desktop), None, "with no menu, Escape closes");
}

#[test]
fn settings_give_way_to_their_keys_a_folder_or_a_new_message() {
    for key in [
        KeyPress::plain(Key::Escape),
        KeyPress::with_command(Key::Character(',')),
    ] {
        let (mut desktop, context) = demo_with_settings();
        desktop.dispatch(Message::KeyPressed(key), &context);
        assert!(!desktop.app.showing_settings(), "{key:?}");
    }

    let (mut desktop, context) = demo_with_settings();
    let sent = Folder::System(crate::mail::MailFolder::Sent);
    desktop.dispatch(Message::SelectFolder(sent.clone()), &context);
    assert!(!desktop.app.showing_settings());
    assert_eq!(desktop.app.mailbox().unwrap().folder(), &sent);

    let (mut desktop, context) = demo_with_settings();
    desktop.dispatch(Message::OpenCompose, &context);
    assert!(!desktop.app.showing_settings());
    assert!(desktop.app.compose().is_some());
}

#[test]
fn the_title_carries_unread_mail_only_when_there_is_some() {
    assert_eq!(title_label(Some(3), false), "Ruston Mail (3)");
    assert_eq!(title_label(Some(0), false), "Ruston Mail");
    assert_eq!(title_label(None, false), "Ruston Mail");
    assert_eq!(title_label(Some(3), true), "Ruston Mail (demo) (3)");
}

#[test]
fn unread_badge_count_returns_none_when_unauthenticated() {
    let (app, _) = App::boot(false, crate::settings::Settings::default());
    assert_eq!(unread_badge_count(&app), None);
}

#[test]
#[cfg(target_os = "macos")]
fn main_viewport_enables_macos_fullsize_content_view() {
    let settings = Settings::default();
    let viewport = main_viewport(&settings);
    assert_eq!(viewport.fullsize_content_view, Some(true));
    assert_eq!(viewport.titlebar_shown, Some(false));
    assert_eq!(viewport.title_shown, Some(false));
}

#[test]
#[cfg(not(target_os = "macos"))]
fn main_viewport_leaves_system_decorations_intact() {
    let settings = Settings::default();
    let viewport = main_viewport(&settings);
    assert_eq!(viewport.fullsize_content_view, None);
    assert_eq!(viewport.titlebar_shown, None);
    assert_eq!(viewport.title_shown, None);
}

#[test]
fn mailbox_and_composer_share_the_desktop_identity_and_icon() {
    let settings = Settings::default();
    let (mut app, _) = App::boot(true, settings.clone());
    let _ = app.update(Message::OpenCompose);
    let main = main_viewport(&settings);
    let composer = compose::window_viewport(app.compose().unwrap());
    assert_eq!(main.app_id.as_deref(), Some(identity::APP_ID));
    assert_eq!(composer.app_id, main.app_id);
    assert!(std::sync::Arc::ptr_eq(
        main.icon.as_ref().unwrap(),
        composer.icon.as_ref().unwrap(),
    ));
}

#[test]
fn dispatch_clears_password_visibility_on_submit_cancel_or_other_auth_step() {
    let context = egui::Context::default();
    let mut desktop = DesktopApp::with_context(&context, true, Settings::default());

    desktop.ui.show_password = true;
    desktop.dispatch(
        Message::SetAppearance(crate::settings::Appearance::Light),
        &context,
    );
    assert!(!desktop.ui.show_password);

    desktop.app = App::signed_out();
    desktop.ui.show_password = true;
    desktop.dispatch(
        Message::SetAppearance(crate::settings::Appearance::Dark),
        &context,
    );
    assert!(desktop.ui.show_password);

    desktop.dispatch(Message::Submit, &context);
    assert!(matches!(desktop.app.auth_state(), AuthState::SignedOut));
    assert!(!desktop.ui.show_password);

    desktop.ui.show_password = true;
    desktop.dispatch(Message::CancelChallenge, &context);
    assert!(!desktop.ui.show_password);
}

#[test]
fn a_waiting_screen_repaints_on_a_delay_and_holds_still_without_focus() {
    use std::time::Duration;

    let repaint_delay = |focused: bool| {
        let context = egui::Context::default();
        let mut delay = Duration::ZERO;
        // The first frames settle fonts and layout; the last one shows
        // what the screen asks for while it only waits.
        for _ in 0..3 {
            let output = context.run_ui(
                egui::RawInput {
                    focused,
                    ..Default::default()
                },
                |ui| status_view(ui, "Opening Ruston Mail…"),
            );
            delay = output.viewport_output[&egui::ViewportId::ROOT].repaint_delay;
            output.drop_without_applying_deltas();
        }
        delay
    };

    let focused = repaint_delay(true);
    assert!(
        focused > Duration::ZERO && focused <= Duration::from_millis(100),
        "{focused:?}"
    );
    assert_eq!(repaint_delay(false), Duration::MAX);
}

#[test]
fn opening_a_saved_session_shows_the_columns_it_opens_into_and_waits_alike() {
    use std::time::Duration;

    let (app, _) = App::boot(true, Settings::default());
    // The panel widths a frame of `width` gives, and its repaint delay. The
    // first frames settle fonts and layout.
    let frame = |width: f32, focused: bool| {
        let context = egui::Context::default();
        let mut delay = Duration::ZERO;
        for _ in 0..3 {
            let output = context.run_ui(
                egui::RawInput {
                    focused,
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(width, 700.0),
                    )),
                    ..Default::default()
                },
                |ui| mailbox::show_opening(ui, &app),
            );
            delay = output.viewport_output[&egui::ViewportId::ROOT].repaint_delay;
            output.drop_without_applying_deltas();
        }
        let width_of = |id: &str| {
            egui::containers::panel::PanelState::load(&context, mailbox::panel_id(id))
                .map(|state| state.outer_rect.width())
        };
        (
            width_of("opening-sidebar"),
            width_of("opening-conversations"),
            delay,
        )
    };

    let (sidebar, conversations, focused) = frame(1200.0, true);
    let widths = crate::app::panel_widths(app.panels(), 1200.0, crate::app::MIN_READER_WIDTH);
    // As stored, to the pixel egui rounds them to.
    let near = |width: Option<f32>, stored: f32| width.is_some_and(|w| (w - stored).abs() < 0.5);
    assert!(near(sidebar, widths.sidebar), "{sidebar:?} {widths:?}");
    assert!(
        near(conversations, widths.conversations),
        "{conversations:?} {widths:?}"
    );
    assert!(
        focused > Duration::ZERO && focused <= Duration::from_millis(100),
        "{focused:?}"
    );
    assert_eq!(frame(1200.0, false).2, Duration::MAX);
    // Too narrow for columns: the list alone.
    assert_eq!(frame(500.0, true).0, None);
}

#[test]
fn execute_only_requests_repaint_for_visual_effects() {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};

    let check_effect = |effect: UiEffect, should_repaint: bool| {
        let boot_ctx = egui::Context::default();
        let mut desktop = DesktopApp::with_context(&boot_ctx, true, Settings::default());
        desktop.runtime.attach(&egui::Context::default());

        let ctx = egui::Context::default();
        let repainted = Arc::new(AtomicBool::new(false));
        let r = repainted.clone();
        ctx.set_request_repaint_callback(move |_info| {
            r.store(true, Ordering::SeqCst);
        });

        desktop.execute(Effects::ui(effect), &ctx);
        assert_eq!(repainted.load(Ordering::SeqCst), should_repaint);
    };

    // Non-visual effects must not request repaint.
    check_effect(UiEffect::CopyText("test".into()), false);
    check_effect(
        UiEffect::NotifyNewMail {
            sender: "a".into(),
            subject: "b".into(),
        },
        false,
    );

    // Visual effects must request repaint.
    check_effect(UiEffect::FocusSearch, true);
    check_effect(UiEffect::ScrollReaderTop, true);
    check_effect(UiEffect::RevealConversation("123".into()), true);

    // Empty effects must not request repaint.
    let boot_ctx = egui::Context::default();
    let mut desktop = DesktopApp::with_context(&boot_ctx, true, Settings::default());
    desktop.runtime.attach(&egui::Context::default());

    let ctx = egui::Context::default();
    let repainted = Arc::new(AtomicBool::new(false));
    let r = repainted.clone();
    ctx.set_request_repaint_callback(move |_info| {
        r.store(true, Ordering::SeqCst);
    });
    desktop.execute(Effects::none(), &ctx);
    assert!(!repainted.load(Ordering::SeqCst));
}

#[test]
fn remember_window_size_deduplicates_unchanged_dimensions() {
    let ctx = egui::Context::default();
    let mut raw_input = egui::RawInput::default();
    raw_input
        .viewports
        .entry(egui::ViewportId::ROOT)
        .or_default()
        .inner_rect = Some(egui::Rect::from_min_size(
        egui::Pos2::ZERO,
        egui::vec2(1000.0, 700.0),
    ));

    let mut output = ctx.run_ui(raw_input, |_| {});
    output.textures_delta.clear();

    let mut desktop = DesktopApp::with_context(&ctx, true, Settings::default());
    assert_eq!(desktop.last_window_size, None);

    // First pass: records the window size and updates last_window_size.
    desktop.remember_window_size(&ctx);
    assert_eq!(
        desktop.last_window_size,
        Some(Window {
            width: 1000.0,
            height: 700.0,
            ..Window::default()
        })
    );

    // Simulate subsequent idle frames where window size has not changed.
    // We track settings revision to verify no new WindowResized messages are dispatched.
    let revision_before = desktop.app.settings_revision();
    for _ in 0..10 {
        desktop.remember_window_size(&ctx);
    }
    assert_eq!(desktop.app.settings_revision(), revision_before);

    // When the window is resized, a new message is dispatched and settings updated.
    let mut resized_input = egui::RawInput::default();
    resized_input
        .viewports
        .entry(egui::ViewportId::ROOT)
        .or_default()
        .inner_rect = Some(egui::Rect::from_min_size(
        egui::Pos2::ZERO,
        egui::vec2(1200.0, 800.0),
    ));
    let mut output2 = ctx.run_ui(resized_input, |_| {});
    output2.textures_delta.clear();

    desktop.remember_window_size(&ctx);
    assert_eq!(
        desktop.last_window_size,
        Some(Window {
            width: 1200.0,
            height: 800.0,
            ..Window::default()
        })
    );
    assert_eq!(desktop.app.settings().window.width, 1200.0);
    assert_eq!(desktop.app.settings().window.height, 800.0);
    assert!(desktop.app.settings_revision() > revision_before);
}

#[test]
fn full_screen_and_maximized_windows_keep_the_size_to_come_back_to() {
    let context = egui::Context::default();
    let frame = |size: egui::Vec2, maximized: bool, fullscreen: bool| {
        let mut input = egui::RawInput::default();
        let viewport = input.viewports.entry(egui::ViewportId::ROOT).or_default();
        viewport.inner_rect = Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size));
        viewport.maximized = Some(maximized);
        viewport.fullscreen = Some(fullscreen);
        context.run_ui(input, |_| {}).drop_without_applying_deltas();
    };
    let mut settings = Settings::default();
    settings.window.width = 1_000.0;
    settings.window.height = 700.0;
    let mut desktop = DesktopApp::with_context(&context, true, settings);
    let window = |desktop: &DesktopApp| desktop.app.settings().window;

    // Full screen changes nothing that is remembered.
    frame(egui::vec2(1_512.0, 982.0), false, true);
    desktop.remember_window_size(&context);
    assert_eq!(
        (
            window(&desktop).width,
            window(&desktop).height,
            window(&desktop).maximized
        ),
        (1_000.0, 700.0, false)
    );

    frame(egui::vec2(1_512.0, 945.0), true, false);
    desktop.remember_window_size(&context);
    if cfg!(target_os = "macos") {
        // A zoomed Mac window is remembered as the frame it has.
        assert!(!window(&desktop).maximized);
        assert_eq!(window(&desktop).width, 1_512.0);
    } else {
        assert!(window(&desktop).maximized);
        assert_eq!(
            (window(&desktop).width, window(&desktop).height),
            (1_000.0, 700.0)
        );
    }

    frame(egui::vec2(1_100.0, 750.0), false, false);
    desktop.remember_window_size(&context);
    assert!(!window(&desktop).maximized);
    assert_eq!(
        (window(&desktop).width, window(&desktop).height),
        (1_100.0, 750.0)
    );
}

#[test]
fn reset_layout_handles_window_resize_and_rejection() {
    fn input(size: egui::Vec2) -> egui::RawInput {
        let mut input = egui::RawInput::default();
        input
            .viewports
            .entry(egui::ViewportId::ROOT)
            .or_default()
            .inner_rect = Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size));
        input
    }

    let context = egui::Context::default();
    let old = Window {
        width: 1_300.0,
        height: 900.0,
        ..Window::default()
    };
    context
        .run_ui(input(egui::vec2(old.width, old.height)), |_| {})
        .drop_without_applying_deltas();
    let mut settings = Settings::default();
    settings.window = old;
    let mut desktop = DesktopApp::with_context(&context, true, settings);
    desktop.remember_window_size(&context);

    let panel_ids = ["mailbox-sidebar", "conversation-list"].map(mailbox::panel_id);
    context.data_mut(|data| {
        for id in panel_ids {
            data.insert_persisted(
                id,
                egui::containers::panel::PanelState {
                    outer_rect: egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(350.0, 900.0),
                    ),
                },
            );
        }
    });

    desktop.dispatch(Message::ResetLayout, &context);
    desktop.dispatch(
        Message::PanelsResized(crate::settings::Panels {
            sidebar: 0.35,
            conversations: 0.6,
        }),
        &context,
    );
    desktop.remember_window_size(&context);
    assert_eq!(desktop.app.settings().window, Window::default());
    assert_eq!(desktop.app.panels(), crate::settings::Panels::default());
    assert!(matches!(
        desktop.window_wait,
        Some(WindowWait::DefaultSize(_))
    ));
    for id in panel_ids {
        assert!(egui::containers::panel::PanelState::load(&context, id).is_some());
    }

    let default = Window::default();
    context
        .run_ui(input(egui::vec2(default.width, default.height)), |_| {})
        .drop_without_applying_deltas();
    desktop.remember_window_size(&context);
    assert_eq!(desktop.window_wait, None);
    assert_eq!(desktop.app.settings().window, default);
    for id in panel_ids {
        assert!(egui::containers::panel::PanelState::load(&context, id).is_none());
    }

    // If the window manager refuses a later resize, keep its actual size.
    context
        .run_ui(input(egui::vec2(old.width, old.height)), |_| {})
        .drop_without_applying_deltas();
    desktop.remember_window_size(&context);
    desktop.dispatch(Message::ResetLayout, &context);
    let Some(WindowWait::DefaultSize(started)) = desktop.window_wait else {
        panic!("a reset waits for the window");
    };
    let mut denied = input(egui::vec2(old.width, old.height));
    denied.time = Some(started + LAYOUT_RESET_WAIT + 1.0);
    context
        .run_ui(denied, |_| {})
        .drop_without_applying_deltas();
    desktop.remember_window_size(&context);
    assert_eq!(desktop.window_wait, None);
    assert_eq!(desktop.app.settings().window, old);
}

#[test]
fn a_layout_reset_in_full_screen_ends_when_its_wait_does() {
    let context = egui::Context::default();
    let mut desktop = DesktopApp::with_context(&context, true, Settings::default());
    desktop.dispatch(Message::ResetLayout, &context);
    let Some(WindowWait::DefaultSize(started)) = desktop.window_wait else {
        panic!("a reset waits for the window");
    };

    // Full screen keeps the window from ever reaching the default size.
    let mut full_screen = egui::RawInput {
        time: Some(started + LAYOUT_RESET_WAIT + 1.0),
        ..Default::default()
    };
    let viewport = full_screen
        .viewports
        .entry(egui::ViewportId::ROOT)
        .or_default();
    viewport.inner_rect = Some(egui::Rect::from_min_size(
        egui::Pos2::ZERO,
        egui::vec2(1920.0, 1080.0),
    ));
    viewport.fullscreen = Some(true);
    context
        .run_ui(full_screen, |_| {})
        .drop_without_applying_deltas();
    desktop.remember_window_size(&context);

    assert_eq!(desktop.window_wait, None);
}

// A Mac window is never remembered as maximized.
#[cfg(not(target_os = "macos"))]
#[test]
fn a_window_left_maximized_keeps_its_panes_until_it_is_maximized_again() {
    fn input(size: egui::Vec2, maximized: bool, time: f64) -> egui::RawInput {
        let mut input = egui::RawInput {
            time: Some(time),
            ..Default::default()
        };
        let viewport = input.viewports.entry(egui::ViewportId::ROOT).or_default();
        viewport.inner_rect = Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size));
        viewport.maximized = Some(maximized);
        input
    }
    let pass = |context: &egui::Context, desktop: &mut DesktopApp, input| {
        context.run_ui(input, |_| {}).drop_without_applying_deltas();
        desktop.restore_shown_window(context);
        desktop.remember_window_size(context);
    };
    // What a first frame at the size to come back to leaves behind: the
    // panes' widths in egui, and their shares of that smaller window.
    let draw_small = |context: &egui::Context, desktop: &mut DesktopApp| {
        for id in ["mailbox-sidebar", "conversation-list"].map(mailbox::panel_id) {
            let outer_rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(200.0, 600.0));
            context.data_mut(|data| {
                data.insert_persisted(id, egui::containers::panel::PanelState { outer_rect });
            });
        }
        desktop.dispatch(
            Message::PanelsResized(crate::settings::Panels {
                sidebar: 0.22,
                conversations: 0.4,
            }),
            context,
        );
    };
    let sidebar = mailbox::panel_id("mailbox-sidebar");
    let left = Window {
        width: 900.0,
        height: 600.0,
        maximized: true,
        position: None,
    };
    let panes = crate::settings::Panels {
        sidebar: 0.15,
        conversations: 0.3,
    };
    let small = egui::vec2(left.width, left.height);
    let large = egui::vec2(1_920.0, 1_050.0);
    let opened = || {
        let context = egui::Context::default();
        let mut settings = Settings::default();
        settings.window = left;
        settings.panels = panes;
        let mut desktop = DesktopApp::with_context(&context, true, settings);
        // As `DesktopApp::new` leaves a window that was maximized.
        desktop.window_wait = Some(WindowWait::FirstShow);
        (context, desktop)
    };

    let (context, mut desktop) = opened();
    // Not drawn yet, the window is not asked again, and nothing of the
    // smaller one is remembered.
    pass(&context, &mut desktop, input(small, false, 0.0));
    assert_eq!(desktop.window_wait, Some(WindowWait::FirstShow));
    draw_small(&context, &mut desktop);
    desktop.first_frame_drawn = true;
    pass(&context, &mut desktop, input(small, false, 0.1));
    assert_eq!(desktop.window_wait, Some(WindowWait::Maximized(0.1)));
    // Under X11 it says it is maximized before it has grown.
    pass(&context, &mut desktop, input(small, true, 0.2));
    assert_eq!(desktop.window_wait, Some(WindowWait::Maximized(0.1)));
    assert_eq!(desktop.app.settings().window, left);
    assert_eq!(desktop.app.panels(), panes);
    assert!(egui::containers::panel::PanelState::load(&context, sidebar).is_some());

    // Maximized, the panes take their shares of the larger window.
    pass(&context, &mut desktop, input(large, true, 0.3));
    assert_eq!(desktop.window_wait, None);
    assert_eq!(desktop.app.settings().window, left);
    assert_eq!(desktop.app.panels(), panes);
    assert!(egui::containers::panel::PanelState::load(&context, sidebar).is_none());

    // A system that does not maximize it leaves the window as it is, which
    // is then the one to remember.
    let (context, mut desktop) = opened();
    desktop.first_frame_drawn = true;
    pass(&context, &mut desktop, input(small, false, 0.1));
    pass(
        &context,
        &mut desktop,
        input(small, false, LAYOUT_RESET_WAIT + 1.0),
    );
    assert_eq!(desktop.window_wait, None);
    assert!(!desktop.app.settings().window.maximized);
}

#[test]
fn reset_layout_requests_the_default_window_size_at_current_zoom() {
    let context = egui::Context::default();
    let mut settings = Settings::default();
    settings.zoom = 2.0;
    let mut desktop = DesktopApp::with_context(&context, true, settings);
    context.set_zoom_factor(2.0);
    context
        .run_ui(egui::RawInput::default(), |_| {})
        .drop_without_applying_deltas();

    let output = context.run_ui(egui::RawInput::default(), |_| {
        desktop.dispatch(Message::ResetLayout, &context);
    });
    let expected = egui::vec2(
        Window::default().width / 2.0,
        Window::default().height / 2.0,
    );
    let requested = output.viewport_output[&egui::ViewportId::ROOT]
        .commands
        .iter()
        .any(|command| {
            matches!(command, egui::ViewportCommand::InnerSize(size) if *size == expected)
        });
    output.drop_without_applying_deltas();
    assert!(requested);
}

/// Runs one pass on `context` as the window runs it: the runtime's answers
/// and the keys first, then the screen, then what the screen asked for.
fn run_pass(desktop: &mut DesktopApp, context: &egui::Context, events: Vec<egui::Event>) {
    let raw = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(1100.0, 700.0),
        )),
        events,
        ..Default::default()
    };
    context
        .run_ui(raw, |ui| {
            let context = ui.ctx().clone();
            desktop.drain_runtime(&context);
            desktop.keyboard_shortcuts(&context);
            let pass = desktop.draw_screen(ui, &context);
            for message in pass.messages {
                desktop.dispatch(message, &context);
            }
        })
        .drop_without_applying_deltas();
}

fn typed(text: &str) -> egui::Event {
    egui::Event::Text(text.to_owned())
}

fn pressed(key: egui::Key) -> egui::Event {
    egui::Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    }
}

#[test]
fn typing_on_after_enter_in_a_field_types_there_and_moves_no_mail() {
    let context = egui::Context::default();
    let mut desktop = DesktopApp::with_context(&context, true, Settings::default());
    let page = crate::mail::demo::DemoMailbox::new().list_conversations(
        &Folder::INBOX,
        0,
        crate::mail::demo::PAGE_SIZE,
        crate::mail::demo::now(),
    );
    desktop.dispatch(Message::ConversationsLoaded(1, page), &context);
    run_pass(&mut desktop, &context, Vec::new());
    // "/" puts the keys in the search field.
    run_pass(&mut desktop, &context, vec![typed("/")]);
    run_pass(&mut desktop, &context, Vec::new());
    for letter in ["t", "h", "e"] {
        run_pass(&mut desktop, &context, vec![typed(letter)]);
    }
    assert_eq!(desktop.app.mailbox().unwrap().search_query(), "the");

    // Enter searches all mail, and the field keeps the keys: "just" goes on
    // the search rather than opening, marking, and moving to Spam and Trash.
    run_pass(&mut desktop, &context, vec![pressed(egui::Key::Enter)]);
    for letter in ["j", "u", "s", "t"] {
        run_pass(&mut desktop, &context, vec![typed(letter)]);
    }
    assert!(context.text_edit_focused());
    let mailbox = desktop.app.mailbox().unwrap();
    assert_eq!(mailbox.search_query(), "thejust");
    assert_eq!(mailbox.selected_conversation(), None);
    assert!(mailbox.undo().is_none());
    // The search's answer comes back through the runtime; until it does the
    // list holds only what "thejust" matches here, which is nothing to open.
    for _ in 0..200 {
        if desktop
            .app
            .mailbox()
            .unwrap()
            .shown_search_query()
            .is_some()
        {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
        run_pass(&mut desktop, &context, Vec::new());
    }
    assert_eq!(
        desktop.app.mailbox().unwrap().shown_search_query(),
        Some("the")
    );
    // Tab gives the keys back to the window.
    run_pass(&mut desktop, &context, vec![pressed(egui::Key::Tab)]);
    run_pass(&mut desktop, &context, vec![typed("j")]);
    assert!(!context.text_edit_focused());
    let opened = desktop.app.mailbox().unwrap().selected_conversation();
    assert!(opened.is_some());

    // So does a single-line field of the composer.
    desktop.dispatch(Message::OpenCompose, &context);
    run_pass(&mut desktop, &context, Vec::new());
    run_pass(&mut desktop, &context, Vec::new());
    run_pass(&mut desktop, &context, vec![typed("a")]);
    run_pass(&mut desktop, &context, vec![pressed(egui::Key::Enter)]);
    run_pass(&mut desktop, &context, vec![typed("n")]);
    let compose = desktop.app.compose().unwrap();
    assert_eq!(compose.field(crate::app::ComposeField::To), "an");
    assert!(!compose.asked_again());
}

/// Command on macOS, Ctrl elsewhere, held down.
const COMMAND: egui::Modifiers = egui::Modifiers {
    alt: false,
    ctrl: cfg!(not(target_os = "macos")),
    shift: false,
    mac_cmd: cfg!(target_os = "macos"),
    command: true,
};

/// The key that undoes what was typed.
fn undo_key() -> egui::Event {
    egui::Event::Key {
        key: egui::Key::Z,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: COMMAND,
    }
}

/// Runs one pass a moment after `time`: undo keeps what was typed within a
/// moment as one step, so each pass comes at its own time.
fn timed_pass(
    desktop: &mut DesktopApp,
    context: &egui::Context,
    time: &mut f64,
    modifiers: egui::Modifiers,
    events: Vec<egui::Event>,
) {
    *time += 0.1;
    let raw = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(1100.0, 700.0),
        )),
        time: Some(*time),
        events: std::iter::once(egui::Event::ModifiersChanged(modifiers))
            .chain(events)
            .collect(),
        ..Default::default()
    };
    context
        .run_ui(raw, |ui| {
            let context = ui.ctx().clone();
            desktop.drain_runtime(&context);
            desktop.keyboard_shortcuts(&context);
            let pass = desktop.draw_screen(ui, &context);
            for message in pass.messages {
                desktop.dispatch(message, &context);
            }
        })
        .drop_without_applying_deltas();
}

#[test]
fn the_search_fields_undo_reaches_no_later_session() {
    let context = egui::Context::default();
    let mut desktop = DesktopApp::with_context(&context, true, Settings::default());
    let page = || {
        crate::mail::demo::DemoMailbox::new().list_conversations(
            &Folder::INBOX,
            0,
            crate::mail::demo::PAGE_SIZE,
            crate::mail::demo::now(),
        )
    };
    desktop.dispatch(Message::ConversationsLoaded(1, page()), &context);
    let mut time = 1.0;
    let mut pass = |desktop: &mut DesktopApp, modifiers: egui::Modifiers, events| {
        timed_pass(desktop, &context, &mut time, modifiers, events);
    };
    let none = egui::Modifiers::NONE;

    // The first account searches for something.
    pass(&mut desktop, none, Vec::new());
    pass(&mut desktop, none, vec![typed("/")]);
    pass(&mut desktop, none, Vec::new());
    for letter in ["s", "e", "c", "r", "e", "t"] {
        pass(&mut desktop, none, vec![typed(letter)]);
    }
    assert_eq!(desktop.app.mailbox().unwrap().search_query(), "secret");
    for _ in 0..20 {
        pass(&mut desktop, none, Vec::new());
    }

    // It signs out, and another account signs in in the same window.
    desktop.dispatch(Message::Logout, &context);
    pass(&mut desktop, none, Vec::new());
    desktop.app = App::signed_in_as("user-2", "second@example.com");
    desktop.dispatch(Message::ConversationsLoaded(1, page()), &context);
    pass(&mut desktop, none, Vec::new());
    pass(&mut desktop, none, vec![typed("/")]);
    pass(&mut desktop, none, Vec::new());
    assert!(context.text_edit_focused());

    // Undo in its empty search field gives back nothing.
    pass(&mut desktop, COMMAND, vec![undo_key()]);
    pass(&mut desktop, none, Vec::new());
    assert_eq!(desktop.app.mailbox().unwrap().search_query(), "");
}

#[test]
fn the_signature_fields_undo_reaches_no_other_account() {
    let context = egui::Context::default();
    let mut desktop = DesktopApp::with_context(&context, true, Settings::default());
    let mut time = 1.0;
    let mut pass = |desktop: &mut DesktopApp, modifiers: egui::Modifiers, events| {
        timed_pass(desktop, &context, &mut time, modifiers, events);
    };
    let none = egui::Modifiers::NONE;
    let field = egui::Id::unique(settings::SIGNATURE_FIELD);
    let open_field = |desktop: &mut DesktopApp| {
        desktop.dispatch(Message::SetSignWith(Some(SignWith::Own)), &context);
        desktop.dispatch(
            Message::ShowSettingsSection(SettingsSection::Writing),
            &context,
        );
        desktop.dispatch(Message::ShowSettings(true), &context);
        context.memory_mut(|memory| memory.request_focus(field));
    };

    // The first account writes its signature.
    open_field(&mut desktop);
    pass(&mut desktop, none, Vec::new());
    for letter in ["A", "l", "e", "x"] {
        pass(&mut desktop, none, vec![typed(letter)]);
    }
    assert_eq!(desktop.app.settings().accounts.signature(), "Alex");
    for _ in 0..20 {
        pass(&mut desktop, none, Vec::new());
    }

    // It signs out, and another account signs in in the same window.
    desktop.dispatch(Message::Logout, &context);
    pass(&mut desktop, none, Vec::new());
    desktop.app = App::signed_in_as("user-2", "second@example.com");
    open_field(&mut desktop);
    pass(&mut desktop, none, Vec::new());
    assert!(context.text_edit_focused());

    // Undo in its empty signature gives back nothing.
    pass(&mut desktop, COMMAND, vec![undo_key()]);
    pass(&mut desktop, none, Vec::new());
    assert_eq!(desktop.app.settings().accounts.signature(), "");
}

#[test]
fn the_name_of_a_folder_leaves_no_editor_memory_to_a_later_session() {
    let context = egui::Context::default();
    let mut desktop = DesktopApp::with_context(&context, true, Settings::default());
    let kept = || {
        let field = egui::Id::unique(mailbox::PLACE_NAME_FIELD);
        egui::text_edit::TextEditState::load(&context, field).is_some()
    };
    desktop.dispatch(Message::NewFolder(NewFolderFor::Itself), &context);
    context
        .run_ui(egui::RawInput::default(), |ui| {
            let dialog = desktop.app.place_dialog().unwrap();
            mailbox::place_dialog(ui.ctx(), dialog, &mut Vec::new());
        })
        .drop_without_applying_deltas();
    assert!(kept());

    desktop.dispatch(Message::Logout, &context);
    assert!(!kept());
}
