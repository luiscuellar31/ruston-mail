use std::path::PathBuf;

use eframe::egui::{self, Align, Layout};

use super::settings::ZoomStep;
use super::widgets::{self, Emphasis, detail};
use super::{identity, login, reader, theme};
use crate::app::{
    AnswerKind, Answering, Compose, ComposeField, ComposeId, EXPIRATIONS, Message, Sending,
};
use crate::mail::SendError;
use crate::settings::MIN_WINDOW_SIZE;
use ruston_core::Quote;
use zeroize::Zeroizing;

const WINDOW_SIZE: [f32; 2] = [640.0, 600.0];

pub(super) fn viewport_id() -> egui::ViewportId {
    egui::ViewportId::from_hash_of("compose-window")
}

pub(super) fn show_in_pane(ui: &mut egui::Ui, compose: &Compose, messages: &mut Vec<Message>) {
    ui.scope(|ui| {
        ui.spacing_mut().scroll = theme::panel_scroll_style();
        egui::ScrollArea::vertical()
            .id_salt("compose-scroll")
            .auto_shrink([false, false])
            .show(ui, |ui| page(ui, compose, messages));
    });
    drop_hint(ui, ui.max_rect());
}

/// While files are dragged over the window, says that the draft takes them.
fn drop_hint(ui: &egui::Ui, rect: egui::Rect) {
    if ui.ctx().input(|input| input.raw.hovered_files.is_empty()) {
        return;
    }
    let colors = theme::colors(ui);
    ui.painter().rect(
        rect.shrink(4.0),
        8.0,
        colors.accent_soft,
        ui.visuals().selection.stroke,
        egui::StrokeKind::Inside,
    );
    ui.painter().text(
        rect.center(),
        egui::Align2::CENTER_CENTER,
        "Drop files to attach",
        egui::FontId::proportional(theme::text_size(ui, 18.0)),
        ui.visuals().strong_text_color(),
    );
}

pub(super) fn window_viewport(compose: &Compose) -> egui::ViewportBuilder {
    identity::viewport()
        .with_title(heading(compose))
        .with_inner_size(WINDOW_SIZE)
        .with_min_inner_size(MIN_WINDOW_SIZE)
}

/// What the composer's own window hands the shell after one pass.
pub(super) struct WindowPass {
    pub(super) messages: Vec<Message>,
    /// The step its zoom keys ask for: zoom applies to both windows, as from
    /// the mailbox window.
    pub(super) zoom: Option<ZoomStep>,
    /// Files dropped on the window, which the shell attaches when it may.
    pub(super) dropped: Vec<PathBuf>,
}

/// Shows the composer in its own window. `edits` are the window's Edit menu
/// commands, which reach its text as the keys would have; `title_bar` keeps
/// the window's title bar in the app's theme on Windows.
pub(super) fn show_window(
    context: &egui::Context,
    compose: &Compose,
    blocked: bool,
    mut edits: Vec<egui::Event>,
    title_bar: &mut theme::TitleBar,
) -> WindowPass {
    context.show_viewport_immediate(viewport_id(), window_viewport(compose), |root, _class| {
        title_bar.keep(root.ctx());
        root.ctx()
            .input_mut(|input| input.events.append(&mut edits));
        let zoom = super::zoom_keys(root.ctx());
        let dropped = super::dropped_paths(root.ctx());
        let mut messages = Vec::new();
        root.add_enabled_ui(!blocked, |root| show(root, compose, &mut messages));
        theme::paint_focus_ring(root.ctx());

        if blocked {
            // A confirmation or a file dialog of the mailbox window holds the
            // app, and decides first: what this window asked is dropped, and
            // so are the files dropped on it, so a drop never releases a
            // dialog's slot.
            if root.input(|input| input.viewport().close_requested()) {
                root.ctx()
                    .send_viewport_cmd(egui::ViewportCommand::CancelClose);
            }
            return WindowPass {
                messages: Vec::new(),
                zoom,
                dropped: Vec::new(),
            };
        }

        let answer = if root.input(|input| input.viewport().close_requested()) {
            window_close(root.ctx(), compose)
        } else {
            window_shortcut(root, compose)
        };
        messages.extend(answer);

        WindowPass {
            messages,
            zoom,
            dropped,
        }
    })
}

/// What a request to close the window does to the draft, as
/// `App::close_compose` decides for one in the pane: a message on its way
/// keeps the window open; an untouched one, or one whose discard was already
/// asked, goes; a written one keeps the window open, and is asked about or
/// saved. One that Drafts holds as it is closes and stays there.
fn window_close(context: &egui::Context, compose: &Compose) -> Option<Message> {
    if compose.in_flight() {
        context.send_viewport_cmd(egui::ViewportCommand::CancelClose);
        return None;
    }
    if compose.confirming_discard() || (compose.is_untouched() && !compose.has_own_draft()) {
        return Some(Message::DiscardCompose);
    }
    context.send_viewport_cmd(egui::ViewportCommand::CancelClose);
    Some(Message::CloseCompose)
}

/// What the window's own keys ask of the draft. `App` takes only the
/// mailbox window's keys (see `App::draft_in_window`), so these do here what
/// `Shortcut::Dismiss` and `Shortcut::Send` do for a draft in the pane:
/// Escape answers "Keep writing" to the discard question or closes the
/// draft, and Command+Enter sends one that can go.
fn window_shortcut(ui: &egui::Ui, compose: &Compose) -> Option<Message> {
    // An open menu takes Escape first, as in the mailbox window.
    if !egui::Popup::is_any_open(ui.ctx()) && ui.input(|input| input.key_pressed(egui::Key::Escape))
    {
        return Some(if compose.confirming_discard() {
            Message::CancelDiscard
        } else {
            Message::CloseCompose
        });
    }
    let send = ui.input(|input| input.modifiers.command && input.key_pressed(egui::Key::Enter));
    (send && compose.can_send()).then_some(Message::Send)
}

fn show(root: &mut egui::Ui, compose: &Compose, messages: &mut Vec<Message>) {
    egui::CentralPanel::default()
        .frame(theme::panel_frame(theme::colors(root).panel))
        .show(root, |ui| show_in_pane(ui, compose, messages));
}

fn page(ui: &mut egui::Ui, compose: &Compose, messages: &mut Vec<Message>) {
    let sending = compose.sending();
    let leaving = compose.in_flight();
    focus_new_draft(ui, compose);

    title_and_actions(ui, compose, leaving, &sending, messages);
    // Why the last send or save failed, right under the buttons, where the
    // person looks once they have pressed one.
    let failure = match &sending {
        Sending::Failed(error) => Some(error.message()),
        Sending::SaveFailed(error) => Some(error.save_message()),
        _ => None,
    };
    if let Some(failure) = &failure {
        ui.label(egui::RichText::new(failure.as_ref()).color(theme::colors(ui).danger));
    }
    ui.add_space(10.0);
    if compose.asked_again() {
        ui.label("You are already writing a message. Send, save or discard it to start another.");
        ui.add_space(10.0);
    }
    if compose.confirming_discard()
        && let Some(answer) = discard_prompt(ui.ctx(), compose)
    {
        messages.push(answer);
    }
    if compose.has_formatting() {
        detail(ui, FORMATTING_NOTE);
        ui.add_space(8.0);
    }
    if let Some(answer) = compose.answering() {
        answered(ui, answer);
        if answer.quotes_original {
            quote_choice(ui, compose, leaving, messages);
        }
    }
    sender_choice(ui, compose, leaving, messages);
    recipient_fields(ui, compose, leaving, messages);
    ui.add_space(4.0);
    if compose.asks_for_subject() {
        line(
            ui,
            "Subject",
            ComposeField::Subject,
            compose,
            leaving,
            messages,
        );
    }
    ui.add_space(6.0);
    if !compose.saved_files().is_empty() {
        saved_file_list(ui, compose, leaving, messages);
        ui.add_space(4.0);
    }
    if !compose.attachments().is_empty() {
        attachment_list(ui, compose, leaving, messages);
        ui.add_space(4.0);
    }
    if compose.forwarded().next().is_some() {
        forwarded_list(ui, compose, leaving, messages);
        ui.add_space(4.0);
    }
    ui.add_space(6.0);
    if failure.is_none() {
        not_ready(ui, compose);
    }
    ui.add_space(6.0);
    body_editor(ui, compose, leaving, messages);
}

/// What a draft opened from Drafts says when it holds more than its text.
const FORMATTING_NOTE: &str = "This draft was written with formatting, which is not shown here. Left as it is, its text goes as it was written; changed here, it is saved and sent as the text you see.";

/// The title, with Send, Save draft, Discard and Attach… beside it.
fn title_and_actions(
    ui: &mut egui::Ui,
    compose: &Compose,
    leaving: bool,
    sending: &Sending,
    messages: &mut Vec<Message>,
) {
    ui.horizontal_wrapped(|ui| {
        // As tall as the icon button beside the list's title, so the title
        // and the buttons are centered on the line that title is on.
        ui.set_row_height(widgets::icon_button_size(ui).y);
        ui.heading(
            egui::RichText::new(heading(compose))
                .size(theme::text_size(ui, theme::PAGE_TITLE_SIZE))
                .strong(),
        );
        ui.with_layout(
            Layout::right_to_left(Align::Center).with_main_wrap(true),
            |ui| {
                // Nothing is offered while the message is on its way: it is out
                // of the sender's hands, and a second press must not send twice.
                if ui
                    .add_enabled(
                        compose.can_send(),
                        widgets::primary(egui::Button::new(send_label(sending))),
                    )
                    .clicked()
                {
                    messages.push(Message::Send);
                }
                let save = if *sending == Sending::Saving {
                    "Saving…"
                } else {
                    "Save draft"
                };
                if ui
                    .add_enabled(compose.can_save(), egui::Button::new(save))
                    .clicked()
                {
                    messages.push(Message::SaveDraft);
                }
                // A draft from Drafts stays there: closing it throws away
                // only what was changed here.
                let (close, asked) = if compose.continues_draft() {
                    ("Close", Message::CloseCompose)
                } else {
                    ("Discard", Message::AskToDiscard)
                };
                if ui.add_enabled(!leaving, egui::Button::new(close)).clicked() {
                    messages.push(asked);
                }
                if ui
                    .add_enabled(!leaving, egui::Button::new("Attach…"))
                    .clicked()
                {
                    messages.push(Message::PickComposeAttachments);
                }
            },
        );
    });
}

/// What the Send button says for where the send stands.
fn send_label(sending: &Sending) -> &'static str {
    match sending {
        Sending::InFlight => "Sending…",
        Sending::Failed(SendError::Unconfirmed) => "Send again",
        _ => "Send",
    }
}

/// Asks what becomes of the written message being closed, over the window
/// the draft is in, so the form under the question stays where it is: kept
/// in Drafts, when it can be saved, or thrown away.
fn discard_prompt(context: &egui::Context, compose: &Compose) -> Option<Message> {
    let (question, detail, save, discard) = if compose.continues_draft() {
        (
            "Close this draft?",
            "Save your changes, or leave the draft in Drafts as it was last saved.",
            "Save changes",
            "Discard changes",
        )
    } else if compose.has_own_draft() {
        (
            "Discard this message?",
            "Its draft is deleted from Drafts too.",
            "Save draft",
            "Discard",
        )
    } else {
        (
            "Discard unsaved message?",
            "Save it in Drafts to go on later, or lose what you wrote.",
            "Save draft",
            "Discard",
        )
    };
    let mut detail = detail.to_owned();
    if compose.has_password() || compose.expires_in().is_some() {
        detail.push_str(" A draft keeps no password or expiration.");
    }
    let mut choices = vec![("Keep writing", Emphasis::Secondary, Message::CancelDiscard)];
    if compose.can_save() {
        choices.push((save, Emphasis::Secondary, Message::SaveDraft));
    }
    choices.push((discard, Emphasis::Danger, Message::DiscardCompose));
    widgets::confirmation(
        context,
        "discard-draft",
        question,
        &detail,
        &choices,
        Message::CancelDiscard,
    )
}

/// Which of the account's addresses the message goes out from, offered
/// when it has more than one: the first unless the message answers mail
/// that reached another.
fn sender_choice(ui: &mut egui::Ui, compose: &Compose, leaving: bool, messages: &mut Vec<Message>) {
    let choices = compose.sender_choices();
    let Some(sender) = compose.sender().filter(|_| !choices.is_empty()) else {
        return;
    };
    let name = ui.label(egui::RichText::new("From").color(theme::colors(ui).muted));
    let mut chosen = sender.to_owned();
    ui.add_enabled_ui(!leaving, |ui| {
        // As tall as the fields under it, with its address as far in as
        // what is typed in them; the list it opens keeps its own rows.
        let rows = std::mem::replace(
            &mut ui.spacing_mut().button_padding,
            widgets::field_padding(),
        );
        egui::ComboBox::from_id_salt(("compose-sender", compose.id()))
            .selected_text(sender)
            .width(ui.available_width())
            .show_ui(ui, |ui| {
                ui.spacing_mut().button_padding = rows;
                for address in choices {
                    ui.selectable_value(&mut chosen, address.clone(), address.as_str());
                }
            })
            .response
            .labelled_by(name.id);
    });
    if chosen != sender {
        messages.push(Message::ComposeSender(chosen));
    }
}

/// To, and Cc and Bcc once asked for; what the typed addresses mean for how
/// the message is protected; and the button that shows or hides the copies.
fn recipient_fields(
    ui: &mut egui::Ui,
    compose: &Compose,
    leaving: bool,
    messages: &mut Vec<Message>,
) {
    let mut left = line(ui, "To", ComposeField::To, compose, leaving, messages).lost_focus();
    if compose.showing_copies() {
        left |= line(ui, "Cc", ComposeField::Cc, compose, leaving, messages).lost_focus();
        left |= line(ui, "Bcc", ComposeField::Bcc, compose, leaving, messages).lost_focus();
    }
    // Addresses are looked up once typing has moved on, never per keystroke.
    if left {
        messages.push(Message::ComposeRecipientsLeft);
    }
    if let Some(notice) = compose.international_notice() {
        ui.label(egui::RichText::new(notice).color(theme::colors(ui).danger));
    }
    if let Some(notice) = compose.protection_notice() {
        if notice.is_warning() {
            // A copy that may leave without end-to-end encryption must
            // stand out from the field labels.
            ui.label(egui::RichText::new(notice.message()).color(theme::colors(ui).danger));
        } else {
            detail(ui, &notice.message());
        }
    }
    if compose.showing_copies() {
        send_options(ui, compose, leaving, messages);
    } else {
        // Folded away, what is set still shows.
        if let Some(lasts) = expiration_name(compose.expires_in()) {
            detail(ui, &format!("Deletes itself {lasts} after it is sent."));
        }
        if compose.has_password() {
            detail(
                ui,
                "Has a password for recipients without end-to-end encryption.",
            );
        }
    }
    if let Some(notice) = compose.expiration_notice() {
        ui.label(egui::RichText::new(notice).color(theme::colors(ui).danger));
    }
    let more = if compose.showing_copies() {
        "Fewer options"
    } else {
        "More options"
    };
    if ui
        .add_enabled(!leaving, widgets::compact_button(ui, more))
        .clicked()
    {
        messages.push(Message::ToggleComposeCopies);
    }
}

/// What a choice of [`EXPIRATIONS`] is called; `None` for a message that
/// stays.
fn expiration_name(seconds: Option<i64>) -> Option<&'static str> {
    let seconds = seconds?;
    EXPIRATIONS
        .iter()
        .find(|(lasts, _)| *lasts == seconds)
        .map(|(_, name)| *name)
}

/// How the message goes: how long it lasts once sent, and the password
/// that opens it for recipients Proton cannot encrypt it for, with a hint
/// for them once there is one.
fn send_options(ui: &mut egui::Ui, compose: &Compose, leaving: bool, messages: &mut Vec<Message>) {
    let muted = theme::colors(ui).muted;
    let name = ui.label(egui::RichText::new("Expiration").color(muted));
    let mut chosen = compose.expires_in();
    ui.add_enabled_ui(!leaving, |ui| {
        let rows = std::mem::replace(
            &mut ui.spacing_mut().button_padding,
            widgets::field_padding(),
        );
        egui::ComboBox::from_id_salt(("compose-expiration", compose.id()))
            .selected_text(expiration_name(chosen).unwrap_or("None"))
            .width(ui.available_width())
            .show_ui(ui, |ui| {
                ui.spacing_mut().button_padding = rows;
                ui.selectable_value(&mut chosen, None, "None");
                for (seconds, name) in EXPIRATIONS {
                    ui.selectable_value(&mut chosen, Some(seconds), name);
                }
            })
            .response
            .labelled_by(name.id);
    });
    if chosen != compose.expires_in() {
        messages.push(Message::ComposeExpiration(chosen));
    }

    let name = ui.label(egui::RichText::new("Message password").color(muted));
    let shown_id = egui::Id::unique(("compose-password-shown", compose.id()));
    let mut shown = ui.data(|data| data.get_temp::<bool>(shown_id)) == Some(true);
    let width =
        (ui.available_width() - widgets::icon_button_width(ui) - ui.spacing().item_spacing.x)
            .max(1.0);
    ui.horizontal(|ui| {
        let mut password = Zeroizing::new(compose.password().to_owned());
        let response = ui
            .add_enabled(
                !leaving,
                widgets::text_field(ui, &mut password)
                    .id(password_id(compose.id()))
                    .hint_text("For recipients without end-to-end encryption")
                    .password(!shown)
                    .desired_width(width),
            )
            .labelled_by(name.id);
        // Its undo history would hold the password as it was typed.
        login::keep_no_history(ui.ctx(), response.id);
        if response.changed() {
            messages.push(Message::ComposePassword(password));
        }
        login::password_toggle(ui, &mut shown, leaving, response.rect.height());
    });
    ui.data_mut(|data| data.insert_temp(shown_id, shown));

    if compose.has_password() {
        let name = ui.label(egui::RichText::new("Password hint").color(muted));
        let mut hint = compose.password_hint().to_owned();
        let response = ui
            .add_enabled(
                !leaving,
                widgets::text_field(ui, &mut hint)
                    .id(hint_id(compose.id()))
                    .hint_text("Optional, shown to those recipients")
                    .desired_width(f32::INFINITY),
            )
            .labelled_by(name.id);
        if response.changed() {
            messages.push(Message::ComposePasswordHint(hint));
        }
    }
}

/// The files the draft in Proton carries already, each with a Remove
/// button: it leaves the draft the next time that is saved or sent.
fn saved_file_list(
    ui: &mut egui::Ui,
    compose: &Compose,
    leaving: bool,
    messages: &mut Vec<Message>,
) {
    detail(ui, "Saved with the draft");
    for (index, file) in compose.saved_files().iter().enumerate() {
        let line = format!("{} ({})", file.name, reader::size_label(file.size));
        if file_row(ui, line, leaving) {
            messages.push(Message::RemoveSavedFile(index));
        }
    }
}

/// The attached files, each with its size and a Remove button.
fn attachment_list(
    ui: &mut egui::Ui,
    compose: &Compose,
    leaving: bool,
    messages: &mut Vec<Message>,
) {
    detail(ui, "Attachments");
    for (index, path) in compose.attachments().iter().enumerate() {
        let name = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("Attachment");
        let size = compose
            .attachment_size(path)
            .map(|bytes| format!(" ({})", reader::size_label(bytes)))
            .unwrap_or_default();
        if file_row(ui, format!("{name}{size}"), leaving) {
            messages.push(Message::RemoveComposeAttachment(index));
        }
    }
}

/// A file's row: its line, then the button that takes it out of the
/// message, in a row as tall as that button so the line is centered on it.
/// Returns whether the button was pressed.
fn file_row(ui: &mut egui::Ui, text: String, leaving: bool) -> bool {
    ui.allocate_ui_with_layout(
        egui::vec2(ui.available_width(), widgets::compact_button_height(ui)),
        Layout::left_to_right(Align::Center),
        |ui| {
            file_label(ui, text);
            ui.add_enabled(!leaving, widgets::compact_button(ui, "Remove"))
                .clicked()
        },
    )
    .inner
}

/// A file's line: a paperclip, painted as the reader's, then its name and
/// size.
fn file_label(ui: &mut egui::Ui, text: String) {
    let color = ui.visuals().text_color();
    let height = ui.text_style_height(&egui::TextStyle::Body);
    let (clip, _) = ui.allocate_exact_size(egui::vec2(6.0, height), egui::Sense::hover());
    theme::paint_clip(ui.painter(), clip.center(), color);
    ui.label(egui::RichText::new(text).color(color));
}

/// The original's files that go with a forward, each of which can be left
/// out.
fn forwarded_list(
    ui: &mut egui::Ui,
    compose: &Compose,
    leaving: bool,
    messages: &mut Vec<Message>,
) {
    detail(ui, "Forwarded with it");
    for file in compose.forwarded() {
        let line = format!("{} ({})", file.name, reader::size_label(file.size));
        if file_row(ui, line, leaving) {
            messages.push(Message::LeaveOutForwarded(file.id.clone()));
        }
    }
}

/// What still stops this message from going, under the fields it is about.
/// A failed send says why under Send instead, and takes priority.
fn not_ready(ui: &mut egui::Ui, compose: &Compose) {
    if let Some(problem) = compose.not_ready().filter(|_| !compose.is_untouched()) {
        detail(ui, &problem.message());
    }
}

/// The message body.
fn body_editor(ui: &mut egui::Ui, compose: &Compose, leaving: bool, messages: &mut Vec<Message>) {
    let mut body = compose.field(ComposeField::Body).to_owned();
    let response = ui.add_enabled(
        !leaving,
        egui::TextEdit::multiline(&mut body)
            .id(body_id(compose.id()))
            .hint_text("Write your message…")
            // What is written reads at the size it will be read at.
            .font(egui::FontId::proportional(theme::text_size(
                ui,
                theme::BODY_SIZE,
            )))
            .frame(widgets::field_frame(ui))
            .desired_width(f32::INFINITY)
            .desired_rows(16)
            // A body that opened with the signature is written above it.
            .cursor_at_end(!compose.opened_signed()),
    );
    // No label is drawn above the body, and its hint is only a placeholder.
    ui.ctx()
        .accesskit_node_builder(response.id, |node| node.set_label("Message"));
    if response.changed() {
        messages.push(Message::ComposeChanged(ComposeField::Body, body));
    }
}

/// Puts the cursor where writing starts the first time a draft shows: in To
/// while it is empty, as for a new message or a forward, or else in the body,
/// as for a reply that opened addressed. Asked before the fields are made, so
/// they take it on this pass.
fn focus_new_draft(ui: &egui::Ui, compose: &Compose) {
    let shown = egui::Id::unique("compose-focused-draft");
    let draft = compose.id();
    if ui.data(|data| data.get_temp::<ComposeId>(shown)) == Some(draft) {
        return;
    }
    ui.data_mut(|data| data.insert_temp(shown, draft));
    let field = if compose.field(ComposeField::To).trim().is_empty() {
        field_id(ComposeField::To, draft)
    } else {
        body_id(draft)
    };
    ui.memory_mut(|memory| memory.request_focus(field));
}

/// A draft folded above the reader: what it is, and the way back to it. A
/// long subject is shortened, whole on hover, so the button stays in view.
pub(super) fn folded_strip(ui: &mut egui::Ui, compose: &Compose, messages: &mut Vec<Message>) {
    let subject = compose.field(ComposeField::Subject).trim();
    let about = if subject.is_empty() {
        heading(compose)
    } else {
        subject
    };
    theme::card(ui).show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui
                    .add(widgets::compact_button(ui, "Continue writing"))
                    .clicked()
                {
                    messages.push(Message::ContinueWriting);
                }
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                    ui.add(egui::Label::new(format!("Draft: {about}")).truncate());
                });
            });
        });
    });
    ui.add_space(8.0);
}

fn heading(compose: &Compose) -> &'static str {
    match compose.answering() {
        None if compose.continues_draft() => "Draft",
        None => "New message",
        Some(answer) => match answer.kind {
            AnswerKind::Reply => "Reply",
            AnswerKind::ReplyAll => "Reply to everyone",
            AnswerKind::Forward => "Forward",
        },
    }
}

/// What is being answered, what goes with the text, and a Reply-To that
/// addressed the reply to someone other than the sender.
fn answered(ui: &mut egui::Ui, answer: &Answering) {
    detail(
        ui,
        &format!("Answering “{}” from {}.", answer.subject, answer.sender),
    );
    // A Reply-To header can send the answer somewhere the sender is not.
    if let Some(sender) = &answer.redirected_from {
        ui.label(
            egui::RichText::new(format!(
                "The message asks for replies to go to {}, not to its sender, {sender}.",
                answer.to.join(", ")
            ))
            .color(theme::colors(ui).danger),
        );
    }
    ui.add_space(8.0);
}

/// Whether the original goes under the text, which the composer does not
/// show; ticked to begin with.
fn quote_choice(ui: &mut egui::Ui, compose: &Compose, leaving: bool, messages: &mut Vec<Message>) {
    let mut quoted = compose.quote() == Some(Quote::Original);
    let choice = ui.add_enabled(
        !leaving,
        widgets::Checkbox::new(&mut quoted, "Quote the original under your text"),
    );
    if choice.changed() {
        messages.push(Message::ToggleComposeQuote);
    }
    ui.add_space(8.0);
}

/// One labelled single-line field.
fn line(
    ui: &mut egui::Ui,
    label: &str,
    field: ComposeField,
    compose: &Compose,
    leaving: bool,
    messages: &mut Vec<Message>,
) -> egui::Response {
    let name = ui.label(egui::RichText::new(label).color(theme::colors(ui).muted));
    let mut value = compose.field(field).to_owned();
    let response = ui
        .add_enabled(
            !leaving,
            widgets::text_field(ui, &mut value)
                .id(field_id(field, compose.id()))
                .desired_width(f32::INFINITY),
        )
        .labelled_by(name.id);
    if response.changed() {
        messages.push(Message::ComposeChanged(field, value));
    }
    // A single-line field gives up focus on Enter, which would leave the
    // next letters to the mailbox's single keys: it keeps it.
    if response.lost_focus() && ui.input(|input| input.key_pressed(egui::Key::Enter)) {
        response.request_focus();
    }
    response
}

/// Every field a draft has an editor for, so forgetting a draft reaches them
/// all.
const FIELDS: [ComposeField; 5] = [
    ComposeField::To,
    ComposeField::Cc,
    ComposeField::Bcc,
    ComposeField::Subject,
    ComposeField::Body,
];

/// Every draft gets its own editors: their undo history holds what was typed,
/// and must never reach into another draft or account. An editor is known by
/// its field, never by the label it shows.
fn field_id(field: ComposeField, draft: ComposeId) -> egui::Id {
    egui::Id::unique(("compose", field, draft))
}

fn body_id(draft: ComposeId) -> egui::Id {
    field_id(ComposeField::Body, draft)
}

fn password_id(draft: ComposeId) -> egui::Id {
    egui::Id::unique(("compose-password", draft))
}

fn hint_id(draft: ComposeId) -> egui::Id {
    egui::Id::unique(("compose-password-hint", draft))
}

/// Drops the editor memory of a draft that is gone, with the text its undo
/// history kept.
pub(super) fn forget_draft(context: &egui::Context, draft: ComposeId) {
    context.data_mut(|data| {
        for id in draft_editors(draft) {
            data.remove::<egui::text_edit::TextEditState>(id);
        }
    });
}

fn draft_editors(draft: ComposeId) -> impl Iterator<Item = egui::Id> {
    FIELDS
        .into_iter()
        .map(move |field| field_id(field, draft))
        .chain([password_id(draft), hint_id(draft)])
}

/// Gives every editor of `draft` some memory, as typing would.
#[cfg(test)]
pub(super) fn remember_draft(context: &egui::Context, draft: ComposeId) {
    for id in draft_editors(draft) {
        egui::text_edit::TextEditState::default().store(context, id);
    }
}

/// Whether any editor of `draft` still has memory.
#[cfg(test)]
pub(super) fn remembers_draft(context: &egui::Context, draft: ComposeId) -> bool {
    draft_editors(draft).any(|id| egui::text_edit::TextEditState::load(context, id).is_some())
}

#[cfg(test)]
mod tests;
