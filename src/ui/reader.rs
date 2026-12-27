mod attachments;

use std::collections::HashMap;

use eframe::egui::text::LayoutJob;
use eframe::egui::text_selection::LabelSelectionState;
use eframe::egui::{self, Align, Color32, FontId, Layout, Sense, Stroke};
use jiff::tz::TimeZone;

use super::mailbox::folder_icon;
use super::widgets::{self, detail};
use super::{UiState, theme};
use crate::app::{
    AnswerKind, ConversationReader, Deletion, InlineImage, Mailbox, Message, MessagePictures,
    NewFolderFor, PendingLink, ReaderState,
};
use crate::downloads::SaveError;
use crate::mail::{
    BlockKind, ConversationSummary, CustomKind, Folder, MailAction, MailAddress, MailAttachment,
    MailFolder, MailMessage, MessageBody, RichBlock, RichBody, RichSpan, UNREADABLE_NOTICE,
    Unsubscribe, Verdict,
};
use crate::settings::Reading;
use ruston_core::html::rich::TableRow;
use ruston_core::local_labels::LocalLabels;

const SUBJECT_SIZE: f32 = 21.0;
/// The most lines a subject takes over its conversation, where it stays while
/// the mail scrolls: a longer one would leave a short window little to read.
const SUBJECT_ROWS: usize = 3;
/// A sender's address beside their name.
const ADDRESS_SIZE: f32 = 13.0;
const MAX_QUOTE_DEPTH: u8 = 4;
/// Deeper list items keep this level's indent, as in the CLI, so a deeply
/// nested list cannot push its text out of the column.
const MAX_LIST_DEPTH: u8 = 8;
const READING_WIDTH: f32 = 680.0;
const MARKER_WIDTH: f32 = 12.0;
const SIGNATURE_ICON_SIZE: f32 = 13.0;
const SIGNATURE_ICON_INSET: f32 = SIGNATURE_ICON_SIZE + 4.0;
/// The column left of a message header's text, which holds the chevron.
const HEADER_TEXT_INSET: f32 = 22.0;
/// Where the line under the sender's name starts in a header: the sender's
/// address when it has a line of its own, or else the first recipients.
const SECOND_LINE_TOP: f32 = 20.0;
/// Where a folded header's preview starts.
const PREVIEW_LINE_TOP: f32 = 22.0;
/// The date a loading card keeps room for, at most a share of its header.
const SKELETON_DATE_WIDTH: f32 = 122.0;
const SKELETON_DATE_SHARE: f32 = 0.3;
/// The space kept between a header's text and its date.
const HEADER_DATE_GAP: f32 = 8.0;
/// About six lines of a link's address before it scrolls.
const LINK_ADDRESS_MAX_HEIGHT: f32 = 120.0;
/// Code background padding, kept clear of adjacent lines.
const CODE_PADDING: f32 = 2.5;

/// What the reader draws around the open conversation, borrowed from the app
/// for one frame.
pub(super) struct ReaderView<'a> {
    pub(super) mailbox: &'a Mailbox,
    /// The folders and labels a conversation can be moved to or given.
    pub(super) places: &'a [Folder],
    /// The labels of this device, and the conversations that carry them.
    pub(super) local: &'a LocalLabels,
    pub(super) actions_available: bool,
    pub(super) saves: AttachmentSaves<'a>,
    pub(super) reading: Reading,
    /// The message whose mailing list is being left now, by its ID.
    pub(super) unsubscribing: Option<&'a str>,
}

/// What a message's card draws beside the message itself.
#[derive(Clone, Copy, Default)]
struct CardView<'a> {
    saves: AttachmentSaves<'a>,
    reading: Reading,
    /// As in [`ReaderView::unsubscribing`].
    unsubscribing: Option<&'a str>,
}

/// Where saving attachments stands, for the rows of the attachments.
#[derive(Clone, Copy, Default)]
pub(super) struct AttachmentSaves<'a> {
    /// The attachment being fetched now, by its message's ID and its own.
    pub(super) saving: Option<(&'a str, &'a str)>,
    /// The attachment whose last save failed, by its message's ID and its
    /// own, and why.
    pub(super) failed: Option<(&'a str, &'a str, SaveError)>,
    /// The pictures of the open conversation fetched so far, by message;
    /// none before any is asked for.
    pub(super) images: Option<&'a HashMap<String, MessagePictures>>,
}

pub(super) fn show(
    ui: &mut egui::Ui,
    view: &ReaderView<'_>,
    state: &mut UiState,
    messages: &mut Vec<Message>,
) {
    let chosen = view.mailbox.selected_rows();
    if !chosen.is_empty() {
        return rows_chosen(ui, &chosen, view, state, messages);
    }
    match view.mailbox.reader_state() {
        ReaderState::Empty => placeholder(ui, "Select a conversation to read it."),
        ReaderState::Loading { .. } => conversation_skeleton(ui, view, state),
        ReaderState::Failed { error, .. } => {
            theme::centered_group(ui, |ui| {
                ui.label(
                    egui::RichText::new(error.conversation_message())
                        .color(theme::colors(ui).danger),
                );
                if ui.button("Try again").clicked() {
                    messages.push(Message::RetryConversation);
                }
            });
        }
        ReaderState::Loaded(reader) => conversation(ui, reader, view, state, messages),
    }
}

/// Asks before a link leaves for the browser or the composer. It is the
/// window's question, so it shows wherever the reader is, and the address
/// scrolls inside it, so a long one cannot push the buttons away.
pub(super) fn link_dialog(context: &egui::Context, link: &PendingLink) -> Option<Message> {
    widgets::confirmation_with(
        context,
        "link-prompt",
        &format!("Open a link to {}?", link.target),
        |ui| {
            // The real destination is what the prompt is for, so it is never
            // smaller than the question.
            egui::ScrollArea::vertical()
                .max_height(LINK_ADDRESS_MAX_HEIGHT)
                .show(ui, |ui| ui.add(egui::Label::new(link.url.as_str()).wrap()));
        },
        &[
            ("Cancel", widgets::Emphasis::Secondary, Message::DismissLink),
            ("Copy link", widgets::Emphasis::Secondary, Message::CopyLink),
            ("Open", widgets::Emphasis::Primary, Message::OpenLink),
        ],
        Message::DismissLink,
    )
}

/// Asks before mail is deleted for good: the rows chosen, or all of a
/// folder. It is the window's question, as the link's is.
pub(super) fn deletion_dialog(context: &egui::Context, deletion: &Deletion) -> Option<Message> {
    let (question, detail, confirm) = match deletion {
        Deletion::Rows(rows) if rows.len() == 1 => (
            "Delete this conversation permanently?".to_owned(),
            "Proton deletes it for good. It cannot be brought back.".to_owned(),
            "Delete permanently".to_owned(),
        ),
        Deletion::Rows(rows) => (
            format!("Delete {} conversations permanently?", rows.len()),
            "Proton deletes them for good. They cannot be brought back.".to_owned(),
            "Delete permanently".to_owned(),
        ),
        Deletion::Folder(folder) => (
            format!("Empty {}?", folder.name()),
            format!(
                "Proton deletes everything in {} for good. It cannot be brought back.",
                folder.name()
            ),
            format!("Empty {}", folder.name()),
        ),
        Deletion::Automatic(after) => (
            "Delete mail in Trash and Spam automatically?".to_owned(),
            format!(
                "Mail that Ruston Mail finds in Trash or Spam, and that is still there {} later, is deleted for good. It cannot be brought back.",
                after.name()
            ),
            "Turn on".to_owned(),
        ),
    };
    widgets::confirmation(
        context,
        "deletion-prompt",
        &question,
        &detail,
        &[
            (
                "Cancel",
                widgets::Emphasis::Secondary,
                Message::CancelDeletion,
            ),
            (
                &confirm,
                widgets::Emphasis::Danger,
                Message::ConfirmDeletion,
            ),
        ],
        Message::CancelDeletion,
    )
}

/// Asks before Proton tells the list `sender` writes from to stop. It is the
/// window's question, as the link's is.
pub(super) fn unsubscribe_dialog(context: &egui::Context, sender: &str) -> Option<Message> {
    widgets::confirmation(
        context,
        "unsubscribe-prompt",
        "Unsubscribe from this mailing list?",
        &format!(
            "Proton asks the list of {sender} to stop writing to you. To get its mail again, you would have to subscribe again."
        ),
        &[
            (
                "Cancel",
                widgets::Emphasis::Secondary,
                Message::CancelUnsubscribe,
            ),
            (
                "Unsubscribe",
                widgets::Emphasis::Primary,
                Message::ConfirmUnsubscribe,
            ),
        ],
        Message::CancelUnsubscribe,
    )
}

/// What the reader shows for rows chosen together: how many, and what can be
/// done to all of them at once.
fn rows_chosen(
    ui: &mut egui::Ui,
    rows: &[&ConversationSummary],
    view: &ReaderView<'_>,
    state: &mut UiState,
    messages: &mut Vec<Message>,
) {
    let mailbox = view.mailbox;
    reader_scroll(ui, state, |ui| {
        ui.add(
            egui::Label::new(
                egui::RichText::new(format!("{} conversations selected", rows.len()))
                    .size(theme::text_size(ui, SUBJECT_SIZE))
                    .strong(),
            )
            .wrap(),
        );
        detail(ui, "Press Escape to clear the selection.");
        ui.add_space(8.0);
        if view.actions_available {
            ui.horizontal_wrapped(|ui| {
                let buttons = action_buttons(
                    mailbox.selection_location(),
                    mailbox.folder(),
                    view.places,
                    Vec::new(),
                    group_flags(rows),
                );
                // An action asked for while another is on its way waits its
                // turn.
                actions_group(ui, buttons, mailbox.takes_actions(), messages);
                delete_forever_button(ui, mailbox, mailbox.takes_actions(), messages);
            });
            if let Some(error) = mailbox.action_error() {
                ui.label(
                    egui::RichText::new(error.action_message()).color(theme::colors(ui).danger),
                );
            }
        }
    });
}

fn conversation(
    ui: &mut egui::Ui,
    reader: &ConversationReader,
    view: &ReaderView<'_>,
    state: &mut UiState,
    messages: &mut Vec<Message>,
) {
    let landing = std::mem::take(&mut state.land_reader)
        .then(|| reader.landing())
        .flatten();
    reader_head(ui, |ui| reading_head(ui, reader, view, messages));
    reader_scroll(ui, state, |ui| {
        message_cards(ui, reader, view, landing, messages);
    });
}

/// What stays over the mail while [`reader_scroll`] scrolls it, in the same
/// column.
fn reader_head(ui: &mut egui::Ui, content: impl FnOnce(&mut egui::Ui)) {
    ui.scope_builder(
        egui::UiBuilder::new().scope_id(egui::Id::unique("mailbox-reader-head")),
        |ui| in_reading_column(ui, content),
    );
    // Text selected here does not scroll the mail, though the pointer is
    // past its top edge.
    ui.data_mut(|data| data.remove_temp::<bool>(text_drag_id()));
}

fn in_reading_column(ui: &mut egui::Ui, content: impl FnOnce(&mut egui::Ui)) {
    let (gap, width) = reading_column_place(ui.available_width());
    ui.horizontal_top(|ui| {
        ui.add_space(gap);
        ui.vertical(|ui| {
            ui.set_width(width);
            content(ui);
        });
    });
}

fn reader_scroll(ui: &mut egui::Ui, state: &mut UiState, content: impl FnOnce(&mut egui::Ui)) {
    // Keep scrolling and message expansion attached to the reader when its
    // parent changes between a side-by-side layout and a compact central pane.
    ui.scope_builder(
        egui::UiBuilder::new().scope_id(egui::Id::unique("mailbox-reader-content")),
        |ui| {
            ui.spacing_mut().scroll = theme::panel_scroll_style();
            let mut scroll = egui::ScrollArea::vertical()
                .id_salt("reader-scroll")
                .auto_shrink([false, false]);
            if std::mem::take(&mut state.scroll_reader_top) {
                scroll = scroll.vertical_scroll_offset(0.0);
            }
            let scrolled = scroll.show(ui, |ui| {
                in_reading_column(ui, content);
                let down = text_selection_scroll(ui);
                if down != 0.0 {
                    ui.scroll_with_delta_animation(
                        egui::vec2(0.0, -down),
                        egui::style::ScrollAnimation::none(),
                    );
                    ui.ctx().request_repaint();
                }
            });
            // Where the mail goes under what stays over it.
            if scrolled.state.clamped_offset().y > 0.0 {
                let view = scrolled.inner_rect;
                ui.painter().hline(
                    view.x_range(),
                    view.top(),
                    ui.visuals().widgets.noninteractive.bg_stroke,
                );
            }
        },
    );
}

/// How far inside the reader's top or bottom edge a pointer selecting text
/// scrolls it, so that a window as tall as the screen scrolls too.
const SELECTION_SCROLL_EDGE: f32 = 12.0;
/// How fast the reader scrolls toward that pointer: points a second for
/// each point the pointer is past that line, up to the most.
const SELECTION_SCROLL_RATE: f32 = 25.0;
const SELECTION_SCROLL_MOST: f32 = 3000.0;

/// What marks, for a frame, that text of the reader is being selected.
fn text_drag_id() -> egui::Id {
    egui::Id::unique("reader-text-drag")
}

/// How far down to scroll the reader while its text is being selected, for
/// a pointer held at or past its top or bottom edge, as text views scroll.
/// The wheel's turn is egui's own, during a drag too.
fn text_selection_scroll(ui: &egui::Ui) -> f32 {
    let selecting = ui
        .data_mut(|data| data.remove_temp::<bool>(text_drag_id()))
        .unwrap_or(false);
    if !selecting {
        return 0.0;
    }
    let Some(pointer) = ui.ctx().pointer_latest_pos() else {
        return 0.0;
    };
    let view = ui.clip_rect();
    let past = (pointer.y - (view.bottom() - SELECTION_SCROLL_EDGE)).max(0.0)
        - (view.top() + SELECTION_SCROLL_EDGE - pointer.y).max(0.0);
    let speed = (past * SELECTION_SCROLL_RATE).clamp(-SELECTION_SCROLL_MOST, SELECTION_SCROLL_MOST);
    speed * ui.input(|input| input.stable_dt).min(0.1)
}

/// Text of the reader that can be selected, drawn as `egui::Label` draws
/// it, except that out of sight it still takes part in a selection: egui
/// drops a selection as soon as the text holding either end of it is not
/// drawn, so scrolling a long message lost what was selected.
fn selectable_label(ui: &mut egui::Ui, label: egui::Label) -> egui::Response {
    let (position, galley, response) = label.selectable(true).layout_in_ui(ui);
    response.widget_info(|| {
        egui::WidgetInfo::labeled(egui::Role::Label, ui.is_enabled(), galley.text())
    });
    if response.dragged() {
        ui.data_mut(|data| data.insert_temp(text_drag_id(), true));
    }
    let whole = galley.elided.then(|| galley.text().to_owned());
    let color = ui.visuals().text_color();
    if ui.is_rect_visible(response.rect) {
        let underline = if response.has_focus() || response.highlighted() {
            Stroke::new(1.0, color)
        } else {
            Stroke::NONE
        };
        LabelSelectionState::label_text_selection(
            ui, &response, position, galley, color, underline,
        );
    } else if ui
        .ctx()
        .plugin::<LabelSelectionState>()
        .lock()
        .has_selection()
    {
        // Clipped to nothing it paints nothing, and egui never moves the
        // selection's dragged end into it, yet it keeps the end it holds
        // and gives its part to a copy.
        let clip = ui.clip_rect();
        ui.set_clip_rect(egui::Rect::NOTHING);
        LabelSelectionState::label_text_selection(
            ui,
            &response,
            position,
            galley,
            color,
            Stroke::NONE,
        );
        ui.set_clip_rect(clip);
    }
    match whole {
        Some(whole) => response.on_hover_text(whole),
        None => response,
    }
}

/// Centers the bounded reading column, shrinking it when necessary.
fn reading_column_place(available: f32) -> (f32, f32) {
    let width = available.min(READING_WIDTH);
    (((available - width) * 0.5).max(0.0), width)
}

fn conversation_skeleton(ui: &mut egui::Ui, view: &ReaderView<'_>, state: &mut UiState) {
    let fill = theme::skeleton_fill(ui);
    let response = ui
        .scope(|ui| {
            let summary = view.mailbox.selected_summary();
            reader_head(ui, |ui| {
                // The listing already supplies this text. Rendering it normally
                // also reserves the correct height for wrapped subjects.
                if let Some(summary) = summary {
                    conversation_heading(
                        ui,
                        summary.subject.as_deref(),
                        summary.message_count as usize,
                    );
                    if view.actions_available {
                        disabled_action_toolbar(ui, summary, view.mailbox, view.places);
                    } else {
                        toolbar_row(ui, 0.0, |_, _| {}, None, &mut Vec::new());
                    }
                } else {
                    skeleton_label(
                        ui,
                        egui::RichText::new("Loading conversation")
                            .size(theme::text_size(ui, SUBJECT_SIZE))
                            .strong(),
                        fill,
                    );
                    skeleton_label(ui, egui::RichText::new("1 message").small(), fill);
                    toolbar_row(ui, 0.0, |_, _| {}, None, &mut Vec::new());
                }
                ui.add_space(8.0);
            });
            reader_scroll(ui, state, |ui| {
                let expanded = view.reading.expand_all_messages
                    || summary.is_none_or(|summary| summary.message_count <= 1);
                // In a thread, the card answers its message itself.
                let answers = summary.is_some_and(|summary| summary.message_count > 1);
                skeleton_message_card(ui, fill, expanded, answers);
            });
        })
        .response;
    response.widget_info(|| {
        egui::WidgetInfo::labeled(egui::Role::ProgressIndicator, true, "Loading conversation")
    });
}

/// A line a loading card's header keeps for text it does not have yet.
struct SkeletonLine {
    /// From the top of the header's text.
    top: f32,
    /// From the left of the header's text.
    inset: f32,
    /// How much of the rest of the line it takes.
    share: f32,
    height: f32,
}

fn skeleton_message_card(
    ui: &mut egui::Ui,
    fill: Color32,
    expanded: bool,
    answers: bool,
) -> egui::Response {
    theme::card(ui)
        .show(ui, |ui| {
            let width = ui.available_width();
            ui.set_min_width(width);
            // A loading card does not know the sender yet, so it keeps room
            // for a name and an address of its own.
            let scale = theme::text_scale(ui.ctx());
            let (header, _) = ui.allocate_exact_size(
                egui::vec2(
                    width,
                    message_header_height(expanded, SenderLine::NameOverAddress, 1, scale),
                ),
                Sense::hover(),
            );
            paint_message_chevron(ui, header, expanded, None);
            let date_width =
                (SKELETON_DATE_WIDTH * scale).min(header.width() * SKELETON_DATE_SHARE);
            let copy = header_copy_rect(header, date_width);
            let sender_font = FontId::proportional(theme::ROW_TEXT_SIZE * scale);
            let sender_height = ui.fonts_mut(|fonts| fonts.row_height(&sender_font));
            let detail_font = FontId::proportional(theme::FOOTNOTE_SIZE * scale);
            let detail_height = ui.fonts_mut(|fonts| fonts.row_height(&detail_font));
            let icon_inset = SIGNATURE_ICON_INSET * scale;
            theme::paint_skeleton(
                ui.painter(),
                egui::Rect::from_min_size(
                    copy.left_top() + egui::vec2(if expanded { 0.0 } else { icon_inset }, 0.0),
                    egui::vec2((copy.width() - icon_inset).max(0.0) * 0.55, sender_height),
                ),
                fill,
            );
            let expanded_lines = [
                // The address, right of the signature icon, as `paint_sender`
                // lays it out.
                SkeletonLine {
                    top: SECOND_LINE_TOP * scale,
                    inset: icon_inset,
                    share: 0.85,
                    height: detail_height,
                },
                SkeletonLine {
                    top: recipients_top(SenderLine::NameOverAddress, scale),
                    inset: 0.0,
                    share: 0.65,
                    height: detail_height,
                },
            ];
            let collapsed_lines = [SkeletonLine {
                top: PREVIEW_LINE_TOP * scale,
                inset: 0.0,
                share: 0.85,
                height: sender_height,
            }];
            let lines = if expanded {
                &expanded_lines[..]
            } else {
                &collapsed_lines[..]
            };
            for line in lines {
                theme::paint_skeleton(
                    ui.painter(),
                    egui::Rect::from_min_size(
                        copy.left_top() + egui::vec2(line.inset, line.top),
                        egui::vec2(
                            (copy.width() - line.inset).max(0.0) * line.share,
                            line.height,
                        ),
                    ),
                    fill,
                );
            }
            theme::paint_skeleton(
                ui.painter(),
                egui::Rect::from_min_size(
                    egui::pos2(header.right() - date_width, header.top() + 2.0 * scale),
                    egui::vec2(date_width, detail_height),
                ),
                fill,
            );
            if expanded {
                if answers {
                    replies_at_end(ui, None, &mut Vec::new());
                }
                ui.separator();
                let body_font = FontId::proportional(theme::BODY_SIZE * scale);
                let line_height = ui.fonts_mut(|fonts| fonts.row_height(&body_font));
                for fraction in [0.92, 0.76, 0.84, 0.48] {
                    skeleton_bar(ui, width * fraction, line_height, fill);
                }
            }
        })
        .response
}

fn skeleton_label(ui: &mut egui::Ui, text: egui::RichText, fill: Color32) {
    let response = ui
        .scope_builder(egui::UiBuilder::new().invisible(), |ui| ui.label(text))
        .inner;
    theme::paint_skeleton(ui.painter(), response.rect, fill);
}

fn skeleton_bar(ui: &mut egui::Ui, width: f32, height: f32, fill: Color32) -> egui::Response {
    let size = egui::vec2(width.min(ui.available_width()).max(0.0), height);
    let (rect, response) = ui.allocate_exact_size(size, Sense::hover());
    theme::paint_skeleton(ui.painter(), rect, fill);
    response
}

/// The open conversation's subject and what can be done to it.
fn reading_head(
    ui: &mut egui::Ui,
    reader: &ConversationReader,
    view: &ReaderView<'_>,
    messages: &mut Vec<Message>,
) {
    let mailbox = view.mailbox;
    let detail_data = reader.detail();
    conversation_heading(
        ui,
        detail_data.subject.as_deref(),
        detail_data.messages.len(),
    );

    let summary = mailbox
        .selected_summary()
        .filter(|_| view.actions_available);
    let newest = detail_data.messages.last().map(Answered::of);
    if let Some(summary) = summary {
        // Besides the labels Proton says it carries, those of this device.
        let local = mailbox
            .row_conversation(summary)
            .into_iter()
            .flat_map(|conversation| view.local.carried_by(conversation))
            .map(str::to_owned);
        let carried: Vec<String> = detail_data.labels.iter().cloned().chain(local).collect();
        let buttons = action_buttons(
            mailbox.selected_location(),
            mailbox.folder(),
            view.places,
            labels_carried(view.places, &carried),
            flags(summary.unread, summary.starred),
        );
        // An action asked for while another is on its way waits its turn.
        action_toolbar(
            ui,
            mailbox,
            buttons,
            mailbox.takes_actions(),
            newest,
            messages,
        );
        if let Some(error) = mailbox.action_error() {
            ui.label(egui::RichText::new(error.action_message()).color(theme::colors(ui).danger));
        }
    } else {
        toolbar_row(ui, 0.0, |_, _| {}, newest, messages);
    }
    ui.add_space(8.0);
}

/// The open conversation's messages. `landing` is the one to bring into
/// view, on the pass after the conversation opens.
fn message_cards(
    ui: &mut egui::Ui,
    reader: &ConversationReader,
    view: &ReaderView<'_>,
    landing: Option<&str>,
    messages: &mut Vec<Message>,
) {
    let card = CardView {
        saves: view.saves,
        reading: view.reading,
        unsubscribing: view.unsubscribing,
    };
    let detail_data = reader.detail();
    if detail_data.messages.is_empty() {
        detail(ui, "This conversation has no messages.");
    }
    for (index, message) in detail_data.messages.iter().enumerate() {
        let top = ui.cursor().top();
        message_card(
            ui,
            message,
            reader.preview_at(index),
            reader,
            card,
            messages,
        );
        if landing == Some(message.id.as_str()) {
            land_on(ui, top);
        }
        ui.add_space(12.0);
    }
}

/// Brings a card that starts at `top` to the top of the reader, unless it
/// already starts in the upper third, where a short thread keeps the message
/// before it in view.
fn land_on(ui: &egui::Ui, top: f32) {
    let visible = ui.clip_rect();
    if top <= visible.top() + visible.height() / 3.0 {
        return;
    }
    let card = egui::Rect::from_x_y_ranges(ui.max_rect().x_range(), top..=ui.cursor().top());
    ui.scroll_to_rect_animation(card, Some(Align::TOP), egui::style::ScrollAnimation::none());
}

fn conversation_heading(ui: &mut egui::Ui, subject: Option<&str>, count: usize) {
    let size = theme::text_size(ui, SUBJECT_SIZE);
    ui.add_space(widgets::title_inset(ui, size));
    let mut subject = LayoutJob::simple(
        subject.unwrap_or("(No subject)").to_owned(),
        FontId::proportional(size),
        ui.visuals().strong_text_color(),
        f32::INFINITY,
    );
    subject.wrap.max_rows = SUBJECT_ROWS;
    selectable_label(ui, egui::Label::new(subject).wrap());
    detail(ui, &message_count_label(count));
    ui.add_space(8.0);
}

/// The toolbar with every action disabled, holding its place while the
/// conversation loads.
fn disabled_action_toolbar(
    ui: &mut egui::Ui,
    summary: &ConversationSummary,
    mailbox: &Mailbox,
    places: &[Folder],
) {
    let buttons = action_buttons(
        mailbox.selected_location(),
        mailbox.folder(),
        places,
        labels_carried(places, &[]),
        flags(summary.unread, summary.starred),
    );
    action_toolbar(ui, mailbox, buttons, false, None, &mut Vec::new());
}

/// The row over a conversation: `buttons` as one group, and in Trash or Spam
/// the way to delete it for good, then the replies to its `newest` message.
fn action_toolbar(
    ui: &mut egui::Ui,
    mailbox: &Mailbox,
    buttons: Vec<ActionButton<'_>>,
    enabled: bool,
    newest: Option<Answered<'_>>,
    messages: &mut Vec<Message>,
) {
    let deletes = mailbox.deletes_for_good();
    let mut width = widgets::segmented_width(ui, buttons.len());
    if deletes {
        width += ui.spacing().item_spacing.x + button_width(ui, DELETE_FOREVER);
    }
    toolbar_row(
        ui,
        width,
        |ui, messages| {
            actions_group(ui, buttons, enabled, messages);
            delete_forever_button(ui, mailbox, enabled, messages);
        },
        newest,
        messages,
    );
}

/// The reader's row of buttons: what `left` draws, `left_width` wide, at its
/// start, and the replies to the `newest` message at its end. A reader too
/// narrow for both gives the replies a row of their own.
fn toolbar_row(
    ui: &mut egui::Ui,
    left_width: f32,
    left: impl FnOnce(&mut egui::Ui, &mut Vec<Message>),
    newest: Option<Answered<'_>>,
    messages: &mut Vec<Message>,
) {
    let height = widgets::icon_button_size(ui).y;
    let replies = if newest.is_some_and(|message| message.draft) {
        button_width(ui, EDIT_DRAFT)
    } else {
        widgets::segmented_width(ui, ANSWERS.len())
    };
    let both = left_width + 2.0 * ui.spacing().item_spacing.x + replies <= ui.available_width();
    if both {
        ui.allocate_ui_with_layout(
            egui::vec2(ui.available_width(), height),
            Layout::left_to_right(Align::Center),
            |ui| {
                left(ui, messages);
                replies_at_end(ui, newest, messages);
            },
        );
    } else {
        ui.horizontal_wrapped(|ui| left(ui, messages));
        replies_at_end(ui, newest, messages);
    }
}

/// The message the reader's row answers: by its ID, and whether it is a
/// draft, which is gone on with rather than answered.
#[derive(Clone, Copy)]
struct Answered<'a> {
    message_id: &'a str,
    draft: bool,
}

impl<'a> Answered<'a> {
    fn of(message: &'a MailMessage) -> Self {
        Self {
            message_id: &message.id,
            draft: message.is_draft,
        }
    }
}

/// The replies to `message` at the end of what is left of the row.
fn replies_at_end(ui: &mut egui::Ui, message: Option<Answered<'_>>, messages: &mut Vec<Message>) {
    ui.allocate_ui_with_layout(
        egui::vec2(ui.available_width(), widgets::icon_button_size(ui).y),
        Layout::right_to_left(Align::Center),
        |ui| reply_group(ui, message, messages),
    );
}

/// What the button that opens a draft in the composer says.
const EDIT_DRAFT: &str = "Edit draft";

/// The ways to answer a message, as core addresses each from the message
/// answered.
const ANSWERS: [(theme::Icon, &str, AnswerKind); 3] = [
    (theme::Icon::Reply, "Reply", AnswerKind::Reply),
    (theme::Icon::ReplyAll, "Reply all", AnswerKind::ReplyAll),
    (theme::Icon::Forward, "Forward", AnswerKind::Forward),
];

/// Reply, Reply all and Forward as one group, answering `message`; held
/// off while it is not known yet. A draft has the way to go on writing it
/// instead.
fn reply_group(ui: &mut egui::Ui, message: Option<Answered<'_>>, messages: &mut Vec<Message>) {
    if let Some(Answered {
        message_id,
        draft: true,
    }) = message
    {
        let button = egui::Button::new(EDIT_DRAFT).wrap_mode(egui::TextWrapMode::Extend);
        if ui.add(button).clicked() {
            messages.push(Message::EditDraft(message_id.to_owned()));
        }
        return;
    }
    let segments = ANSWERS.map(|(icon, label, _)| widgets::Segment::new(icon, label));
    let responses = ui
        .add_enabled_ui(message.is_some(), |ui| widgets::segmented(ui, &segments))
        .inner;
    let Some(Answered { message_id, .. }) = message else {
        return;
    };
    for ((_, _, kind), response) in ANSWERS.iter().zip(responses) {
        if response.clicked() {
            messages.push(Message::Answer {
                message_id: message_id.to_owned(),
                kind: *kind,
            });
        }
    }
}

/// What the toolbar's button for deleting for good says.
const DELETE_FOREVER: &str = "Delete permanently";

/// In Trash or Spam, the toolbar's way to delete what it acts on for good,
/// at its end, after a question.
fn delete_forever_button(
    ui: &mut egui::Ui,
    mailbox: &Mailbox,
    enabled: bool,
    messages: &mut Vec<Message>,
) {
    if !mailbox.deletes_for_good() {
        return;
    }
    wrap_for(ui, button_width(ui, DELETE_FOREVER));
    let button = egui::Button::new(DELETE_FOREVER).wrap_mode(egui::TextWrapMode::Extend);
    if ui
        .add_enabled_ui(enabled, |ui| {
            ui.add(widgets::emphasized(button, widgets::Emphasis::Danger))
        })
        .inner
        .clicked()
    {
        messages.push(Message::ApplyAction(MailAction::DeleteForever));
    }
}

/// A button of the actions group: how it shows, and what choosing it does.
struct ActionButton<'a> {
    icon: theme::Icon,
    label: String,
    /// Whether what it switches is on, for a button that switches.
    selected: Option<bool>,
    /// The move that deletes, drawn as a warning.
    danger: bool,
    does: Does<'a>,
}

/// What choosing an action button does.
enum Does<'a> {
    Apply(MailAction),
    /// Opens the Move to menu, with these places.
    MoveTo(Vec<&'a Folder>),
    /// Opens the labels menu: each label, and whether the rows carry it.
    Labels(Vec<(&'a Folder, bool)>),
}

/// The buttons the toolbar offers the rows it acts on, which are in
/// `location` and listed in `view`: the moves out of there, Move to, the
/// `labels`, if any, and the flags.
fn action_buttons<'a>(
    location: Option<&Folder>,
    view: &Folder,
    places: &'a [Folder],
    labels: Vec<(&'a Folder, bool)>,
    flags: [FlagButton; 2],
) -> Vec<ActionButton<'a>> {
    let mut buttons: Vec<_> = moves(location)
        .into_iter()
        .map(|button| ActionButton {
            icon: button.icon,
            label: button.label.to_owned(),
            selected: None,
            danger: button.risky,
            does: Does::Apply(MailAction::MoveTo(button.destination)),
        })
        .collect();
    buttons.push(ActionButton {
        icon: theme::Icon::MoveTo,
        label: "Move to…".to_owned(),
        selected: None,
        danger: false,
        does: Does::MoveTo(move_destinations(location, view, places)),
    });
    if !labels.is_empty() {
        // Filled, like the star, while the rows carry any.
        let applied = labels.iter().filter(|&&(_, carried)| carried).count();
        buttons.push(ActionButton {
            icon: theme::Icon::Label,
            label: if applied == 0 {
                "Labels".to_owned()
            } else {
                format!("Labels ({applied})")
            },
            selected: (applied > 0).then_some(true),
            danger: false,
            does: Does::Labels(labels),
        });
    }
    for flag in flags {
        buttons.push(ActionButton {
            icon: flag.icon,
            label: flag.label.to_owned(),
            selected: Some(flag.on),
            danger: false,
            does: Does::Apply(flag.action),
        });
    }
    buttons
}

/// `buttons` as one group of icons, doing what the one chosen does.
fn actions_group(
    ui: &mut egui::Ui,
    buttons: Vec<ActionButton<'_>>,
    enabled: bool,
    messages: &mut Vec<Message>,
) {
    let segments: Vec<_> = buttons
        .iter()
        .map(|button| {
            let mut segment = widgets::Segment::new(button.icon, &button.label);
            if let Some(on) = button.selected {
                segment = segment.selected(on);
            }
            if button.danger {
                segment = segment.danger();
            }
            segment
        })
        .collect();
    let responses = ui
        .add_enabled_ui(enabled, |ui| widgets::segmented(ui, &segments))
        .inner;
    for (button, response) in buttons.into_iter().zip(responses) {
        match button.does {
            Does::Apply(action) => {
                if response.clicked() {
                    messages.push(Message::ApplyAction(action));
                }
            }
            Does::MoveTo(destinations) => {
                widgets::menu_below(ui, &response, |ui| {
                    if let Some(destination) = destination_list(ui, &destinations) {
                        messages.push(match destination {
                            Destination::Place(folder) => {
                                Message::ApplyAction(MailAction::MoveTo(folder))
                            }
                            Destination::NewFolder => Message::NewFolder(NewFolderFor::RowsActedOn),
                        });
                        ui.close();
                    }
                });
            }
            Does::Labels(labels) => {
                widgets::menu_below(ui, &response, |ui| {
                    if let Some(action) = label_list(ui, &labels) {
                        messages.push(Message::ApplyAction(action));
                        ui.close();
                    }
                });
            }
        }
    }
}

/// A move out of where a conversation is, as a button and a menu item.
struct MoveButton {
    icon: theme::Icon,
    label: &'static str,
    destination: Folder,
    /// The move that deletes, drawn as a warning.
    risky: bool,
}

/// A flag a conversation can be switched to, as a button and a menu item.
struct FlagButton {
    icon: theme::Icon,
    label: &'static str,
    /// Whether the flag is on now.
    on: bool,
    /// The action that switches it.
    action: MailAction,
}

/// The Move to and label menus: wide enough for a folder's name, and they
/// scroll past this height.
const MENU_MIN_WIDTH: f32 = 180.0;
const MENU_MAX_HEIGHT: f32 = 240.0;

/// Proton's Inbox, which the Move to menu lists beside the account's folders.
static INBOX: Folder = Folder::INBOX;

/// The moves out of where a conversation is, as its buttons in the reader and
/// its menu in the list offer them: the way back to the Inbox from Archive,
/// Spam or Trash, then Archive, Spam and Trash, except where it already is.
fn moves(location: Option<&Folder>) -> Vec<MoveButton> {
    let back =
        back_to_inbox(location).map(|label| (theme::Icon::Inbox, label, MailFolder::Inbox, false));
    let away = [
        (theme::Icon::Archive, "Archive", MailFolder::Archive, false),
        (theme::Icon::Spam, "Move to Spam", MailFolder::Spam, false),
        (
            theme::Icon::Trash,
            "Delete (move to Trash)",
            MailFolder::Trash,
            true,
        ),
    ];
    back.into_iter()
        .chain(away)
        .map(|(icon, label, folder, risky)| MoveButton {
            icon,
            label,
            destination: Folder::System(folder),
            risky,
        })
        .filter(|button| location != Some(&button.destination))
        .collect()
}

/// The read and star flags a conversation can be switched to, from `unread`
/// and `starred`.
fn flags(unread: bool, starred: bool) -> [FlagButton; 2] {
    [
        FlagButton {
            icon: theme::Icon::Mail,
            label: if unread {
                "Mark as read"
            } else {
                "Mark as unread"
            },
            on: unread,
            action: MailAction::SetUnread(!unread),
        },
        FlagButton {
            icon: theme::Icon::Star,
            label: if starred { "Remove star" } else { "Add star" },
            on: starred,
            action: MailAction::SetStarred(!starred),
        },
    ]
}

/// The flags rows chosen together can be switched to: all read while any is
/// unread, and all starred unless every one is.
fn group_flags(rows: &[&ConversationSummary]) -> [FlagButton; 2] {
    flags(
        rows.iter().any(|row| row.unread),
        rows.iter().all(|row| row.starred),
    )
}

/// The menu a right click opens on a conversation in the list: the moves,
/// flags and labels the reader offers, for that conversation, without
/// opening it.
pub(super) fn conversation_menu(
    ui: &mut egui::Ui,
    mailbox: &Mailbox,
    row: &ConversationSummary,
    places: &[Folder],
    messages: &mut Vec<Message>,
) {
    let act = |action| Message::ApplyRowAction(row.id.clone(), action);
    action_menu(
        ui,
        mailbox,
        mailbox.location_of(&row.id),
        places,
        flags(row.unread, row.starred),
        NewFolderFor::Row(row.id.clone()),
        messages,
    );
    let labels = labels_carried(places, &row.labels);
    if labels.is_empty() {
        return;
    }
    ui.separator();
    let enabled = mailbox.takes_actions();
    icon_submenu(ui, enabled, theme::Icon::Label, "Labels", |ui| {
        if let Some(action) = label_list(ui, &labels) {
            messages.push(act(action));
            ui.close();
        }
    });
}

/// The menu a right click opens on a row chosen with others: what the reader
/// offers for all of them.
pub(super) fn selection_menu(
    ui: &mut egui::Ui,
    mailbox: &Mailbox,
    places: &[Folder],
    messages: &mut Vec<Message>,
) {
    action_menu(
        ui,
        mailbox,
        mailbox.selection_location(),
        places,
        group_flags(&mailbox.selected_rows()),
        NewFolderFor::RowsActedOn,
        messages,
    );
}

/// A list menu of the moves out of `location`, Move to among them, and of
/// `flags`, each acting on `rows`: one row of the list, or those the reader's
/// toolbar acts on.
fn action_menu(
    ui: &mut egui::Ui,
    mailbox: &Mailbox,
    location: Option<&Folder>,
    places: &[Folder],
    flags: [FlagButton; 2],
    rows: NewFolderFor,
    messages: &mut Vec<Message>,
) {
    let act = |action| match &rows {
        NewFolderFor::Row(row) => Message::ApplyRowAction(row.clone(), action),
        NewFolderFor::RowsActedOn | NewFolderFor::Itself => Message::ApplyAction(action),
    };
    ui.set_min_width(200.0);
    // An action asked for while the rows on screen take none would not start.
    let enabled = mailbox.takes_actions();
    let item = |ui: &mut egui::Ui, messages: &mut Vec<Message>, icon, label, action| {
        if ui
            .add_enabled_ui(enabled, |ui| icon_item(ui, icon, label))
            .inner
            .clicked()
        {
            messages.push(act(action));
            ui.close();
        }
    };
    for MoveButton {
        icon,
        label,
        destination,
        ..
    } in moves(location)
    {
        item(ui, messages, icon, label, MailAction::MoveTo(destination));
    }
    let destinations = move_destinations(location, mailbox.folder(), places);
    icon_submenu(ui, enabled, theme::Icon::Folder, "Move to…", |ui| {
        if let Some(destination) = destination_list(ui, &destinations) {
            messages.push(match destination {
                Destination::Place(folder) => act(MailAction::MoveTo(folder)),
                Destination::NewFolder => Message::NewFolder(rows.clone()),
            });
            ui.close();
        }
    });
    if mailbox.deletes_for_good() {
        let trash = theme::Icon::Trash;
        item(
            ui,
            messages,
            trash,
            "Delete permanently",
            MailAction::DeleteForever,
        );
    }
    ui.separator();
    for FlagButton {
        icon,
        label,
        action,
        ..
    } in flags
    {
        item(ui, messages, icon, label, action);
    }
}

/// The first button for a row in Archive, Spam or Trash: the way back to the
/// Inbox, which Spam calls Not spam.
fn back_to_inbox(location: Option<&Folder>) -> Option<&'static str> {
    match location.and_then(Folder::system)? {
        MailFolder::Archive | MailFolder::Trash => Some("Move to Inbox"),
        MailFolder::Spam => Some("Not spam (move to Inbox)"),
        MailFolder::Inbox | MailFolder::Drafts | MailFolder::Sent | MailFolder::Starred => None,
    }
}

/// The places the Move to menu lists: the Inbox, unless the row is there or a
/// button already offers it, then every folder the account made except the
/// one the row is in. Sent and Drafts list the account's own mail, which
/// Proton keeps out of the Inbox.
fn move_destinations<'a>(
    location: Option<&Folder>,
    view: &Folder,
    places: &'a [Folder],
) -> Vec<&'a Folder> {
    let own_mail = matches!(view.system(), Some(MailFolder::Sent | MailFolder::Drafts));
    let inbox = location != Some(&INBOX) && back_to_inbox(location).is_none() && !own_mail;
    let folders = places
        .iter()
        .filter(|place| place.kind() == Some(CustomKind::Folder) && Some(*place) != location);

    inbox.then_some(&INBOX).into_iter().chain(folders).collect()
}

/// Where rows in `location` can go, as their menu offers it: the moves out of
/// it and the places Move to lists. A drag onto the sidebar takes the same.
pub(super) fn move_targets(
    location: Option<&Folder>,
    view: &Folder,
    places: &[Folder],
) -> Vec<Folder> {
    moves(location)
        .into_iter()
        .map(|button| button.destination)
        .chain(
            move_destinations(location, view, places)
                .into_iter()
                .cloned(),
        )
        .collect()
}

/// Where a Move to menu was asked to take mail.
enum Destination {
    /// A place there is.
    Place(Folder),
    /// A folder to make first.
    NewFolder,
}

/// The places of a Move to menu, each with the icon the sidebar gives it,
/// then a folder to make, which stays in view however many they are: the
/// one clicked, if any.
fn destination_list(ui: &mut egui::Ui, destinations: &[&Folder]) -> Option<Destination> {
    ui.set_min_width(MENU_MIN_WIDTH);
    let mut chosen = None;
    if !destinations.is_empty() {
        egui::ScrollArea::vertical()
            .max_height(MENU_MAX_HEIGHT)
            .show(ui, |ui| {
                for destination in destinations {
                    if icon_item(ui, folder_icon(destination), destination.name()).clicked() {
                        chosen = Some(Destination::Place((*destination).clone()));
                    }
                }
            });
        ui.separator();
    }
    if icon_item(ui, theme::Icon::Plus, "New folder…").clicked() {
        chosen = Some(Destination::NewFolder);
    }
    chosen
}

/// A menu entry led by its icon.
pub(super) fn icon_item(ui: &mut egui::Ui, icon: theme::Icon, label: &str) -> egui::Response {
    let layout = egui::Button::new((theme::icon_atom(), label)).atom_ui(ui);
    let color = ui.style().interact(&layout.response).fg_stroke.color;
    theme::paint_atom_icon(ui, &layout, icon, color);
    layout.response
}

/// A menu entry led by its icon that opens `content` beside the menu, as
/// egui's `SubMenuButton` does: when the pointer rests on it, or on a click.
fn icon_submenu(
    ui: &mut egui::Ui,
    enabled: bool,
    icon: theme::Icon,
    label: &str,
    content: impl FnOnce(&mut egui::Ui),
) {
    use egui::containers::menu::{MenuState, SubMenu, SubMenuButton};
    ui.add_enabled_ui(enabled, |ui| {
        // Drawn as open while its menu is, so the way to it stays marked.
        let id = SubMenu::id_from_widget_id(ui.next_auto_id());
        let open = MenuState::from_ui(ui, |state, _| state.open_item == Some(id));
        let resting = ui.style().visuals.widgets.inactive;
        if open {
            ui.style_mut().visuals.widgets.inactive = ui.style().visuals.widgets.open;
        }
        let layout = egui::Button::new((theme::icon_atom(), label))
            .right_text(SubMenuButton::arrow_atom(None))
            .atom_ui(ui);
        let color = ui.style().interact(&layout.response).fg_stroke.color;
        theme::paint_atom_icon(ui, &layout, icon, color);
        ui.style_mut().visuals.widgets.inactive = resting;
        // Named by its words alone, not by the arrow drawn after them.
        layout
            .response
            .widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), label));
        SubMenu::new().show(ui, &layout.response, content);
    });
}

/// The width of a text button showing `title` on one line.
fn button_width(ui: &egui::Ui, title: &str) -> f32 {
    let galley = egui::WidgetText::from(title).into_galley(
        ui,
        Some(egui::TextWrapMode::Extend),
        f32::INFINITY,
        egui::TextStyle::Button,
    );
    galley.size().x + 2.0 * ui.spacing().button_padding.x
}

/// In a wrapping toolbar, starts a new row when a control `width` wide no
/// longer fits in this one. egui wraps widgets on its own, but not a child
/// `Ui` such as the one that disables a menu button, which would overflow.
fn wrap_for(ui: &mut egui::Ui, width: f32) {
    let row_started = ui.cursor().left() > ui.max_rect().left();
    if row_started && ui.available_size_before_wrap().x < width {
        ui.end_row();
    }
}

/// The account's labels among `places`, each with whether `carried`, a
/// conversation's labels, names it.
fn labels_carried<'a>(places: &'a [Folder], carried: &[String]) -> Vec<(&'a Folder, bool)> {
    places
        .iter()
        .filter(|place| matches!(place.kind(), Some(CustomKind::Label | CustomKind::Local)))
        .map(|label| {
            let on = label
                .custom_id()
                .is_some_and(|id| carried.iter().any(|known| known == id));
            (label, on)
        })
        .collect()
}

/// The labels of a label menu as boxes, checked while the conversation
/// carries them: the switch of the one clicked, if any.
fn label_list(ui: &mut egui::Ui, labels: &[(&Folder, bool)]) -> Option<MailAction> {
    ui.set_min_width(MENU_MIN_WIDTH);
    egui::ScrollArea::vertical()
        .max_height(MENU_MAX_HEIGHT)
        .show(ui, |ui| {
            let mut switched = None;
            for (at, &(label, carried)) in labels.iter().enumerate() {
                // Those only this device keeps come last, under their name.
                if label.is_local() && !labels[..at].iter().any(|(before, _)| before.is_local()) {
                    if at > 0 {
                        ui.separator();
                    }
                    widgets::detail(ui, "ON THIS DEVICE");
                }
                let mut on = carried;
                if ui
                    .add(widgets::Checkbox::new(&mut on, label.name()))
                    .changed()
                {
                    switched = Some(MailAction::SetLabel {
                        label: label.clone(),
                        on,
                    });
                }
            }
            switched
        })
        .inner
}

fn message_card(
    ui: &mut egui::Ui,
    message: &MailMessage,
    preview: &str,
    reader: &ConversationReader,
    view: CardView<'_>,
    messages: &mut Vec<Message>,
) {
    let CardView {
        saves,
        reading,
        unsubscribing,
    } = view;
    static NONE: std::sync::LazyLock<MessagePictures> = std::sync::LazyLock::new(HashMap::new);
    let images = saves
        .images
        .and_then(|images| images.get(&message.id))
        .unwrap_or(&NONE);
    let pictures = Pictures {
        images,
        message_id: &message.id,
        attachments: &message.attachments,
    };
    let expanded = reader.is_expanded(message, reading);
    ui.push_id(&message.id, |ui| {
        theme::card(ui).show(ui, |ui| {
            let header = message_header(ui, message, preview, expanded);
            if header.clicked() {
                messages.push(Message::ToggleMessageExpanded(message.id.clone()));
            }
            header.context_menu(|ui| address_menu(ui, message, messages));
            if expanded {
                // A message alone is answered from the row over it; in a
                // thread each open one is answered here too, where it is read.
                if reader.detail().messages.len() > 1 {
                    replies_at_end(ui, Some(Answered::of(message)), messages);
                }
                ui.separator();
                mailing_list(ui, message, unsubscribing, messages);
                theme::selectable_text(ui, |ui| {
                    message_body(ui, message, reader, pictures, reading, messages);
                });
                attachments::files(ui, &message.id, &message.attachments, saves, messages);
            }
        });
    });
}

/// Says a message came from a mailing list, and offers the way out that the
/// list gives; nothing for any other message.
fn mailing_list(
    ui: &mut egui::Ui,
    message: &MailMessage,
    unsubscribing: Option<&str>,
    messages: &mut Vec<Message>,
) {
    let Some(way) = &message.unsubscribe else {
        return;
    };
    let what_it_does = match way {
        Unsubscribe::OneClick => "Asks the list to stop writing to you",
        Unsubscribe::Page(_) => "Opens the list's page for leaving it",
        Unsubscribe::Mail { .. } => "Writes the message that asks the list to stop",
        Unsubscribe::Done => {
            detail(ui, "You unsubscribed from this mailing list.");
            ui.add_space(8.0);
            return;
        }
    };
    let running = unsubscribing == Some(message.id.as_str());
    ui.scope(|ui| {
        // A line as high as the button, for the words to sit at its middle.
        ui.spacing_mut().interact_size.y = widgets::compact_button_height(ui);
        ui.horizontal_wrapped(|ui| {
            detail(ui, "This message is from a mailing list.");
            let label = if running {
                "Unsubscribing…"
            } else {
                "Unsubscribe"
            };
            let button = widgets::compact_button(ui, label);
            // One list is left at a time.
            let button = ui.add_enabled(unsubscribing.is_none(), button);
            if button.on_hover_text(what_it_does).clicked() {
                messages.push(Message::Unsubscribe(message.id.clone()));
            }
        });
    });
    ui.add_space(8.0);
}

/// A header's right-click menu, which copies the addresses it names without
/// their names, as the composer's fields take them.
fn address_menu(ui: &mut egui::Ui, message: &MailMessage, messages: &mut Vec<Message>) {
    let sender = &message.sender.address;
    if !sender.is_empty() && ui.button("Copy sender's address").clicked() {
        messages.push(Message::CopyAddresses(vec![sender.clone()]));
        ui.close();
    }
    let recipients: Vec<String> = [&message.to, &message.cc, &message.bcc]
        .into_iter()
        .flatten()
        .map(|recipient| recipient.address.clone())
        .filter(|address| !address.is_empty())
        .collect();
    if !recipients.is_empty() && ui.button("Copy recipients' addresses").clicked() {
        messages.push(Message::CopyAddresses(recipients));
        ui.close();
    }
}

/// Only a verified body signature earns a closed lock, regardless of the
/// sender's email domain. Attachments have their own verification path.
fn signature_status(ui: &egui::Ui, verdict: Verdict) -> (theme::Icon, &'static str, Color32) {
    let colors = theme::colors(ui);
    match verdict {
        Verdict::Verified => (theme::Icon::Lock, "Message text verified", colors.success),
        Verdict::Unsigned => (theme::Icon::Unlock, "Message text not signed", colors.muted),
        Verdict::Unverified => (
            theme::Icon::Unlock,
            "Could not verify the message text",
            colors.muted,
        ),
        Verdict::Invalid => (
            theme::Icon::Spam,
            "Message verification failed. Use caution.",
            colors.danger,
        ),
    }
}

/// What the header says about the text: its signature, or that there is no
/// text to check.
fn message_status(ui: &egui::Ui, message: &MailMessage) -> (theme::Icon, &'static str, Color32) {
    if matches!(message.body, MessageBody::Unreadable) {
        (
            theme::Icon::Unlock,
            "Message could not be decrypted",
            theme::colors(ui).muted,
        )
    } else {
        signature_status(ui, message.verdict)
    }
}

/// How a header writes its sender.
#[derive(Clone, Copy, PartialEq, Eq)]
enum SenderLine {
    /// `Name <address>` on one line: a collapsed card with a named sender.
    NameAndAddress,
    /// One text: the address, or a name when there is no address to show.
    Alone,
    /// The name, and under it the address beside the signature icon: an
    /// open card with a named sender.
    NameOverAddress,
}

impl SenderLine {
    fn of(message: &MailMessage, expanded: bool) -> Self {
        let named = message.sender.name.is_some() && !message.sender.address.is_empty();
        match (named, expanded) {
            (true, false) => Self::NameAndAddress,
            (true, true) => Self::NameOverAddress,
            (false, _) => Self::Alone,
        }
    }

    /// Whether the address has a line of its own, under the name.
    fn separate_address(self) -> bool {
        self == Self::NameOverAddress
    }
}

/// The whole header is one disclosure control. Copy selection is enabled only
/// below it, so clicking a sender or preview reliably expands the message. It
/// toggles the card as part of the reader, not as a link, so the pointer
/// stays an arrow, and only the chevron and the signature icon explain
/// themselves.
fn message_header(
    ui: &mut egui::Ui,
    message: &MailMessage,
    preview: &str,
    expanded: bool,
) -> egui::Response {
    let line = SenderLine::of(message, expanded);
    let recipients = if expanded {
        recipient_lines(message)
    } else {
        Vec::new()
    };
    let scale = theme::text_scale(ui.ctx());
    let (rect, response) = ui.allocate_exact_size(
        egui::vec2(
            ui.available_width(),
            message_header_height(expanded, line, recipients.len(), scale),
        ),
        Sense::click(),
    );
    paint_message_chevron(ui, rect, expanded, Some(&response));

    let painter = ui.painter_at(rect);
    let time = message
        .time
        .map(|time| format_message_time(time, &TimeZone::system()))
        .unwrap_or_default();
    // The date keeps the width it needs, up to half the header, so in a
    // narrow reader it is shortened instead of drawn over the sender.
    let date = theme::truncated_galley(
        &painter,
        &time,
        FontId::proportional(theme::FOOTNOTE_SIZE * scale),
        theme::colors(ui).muted,
        (rect.width() - HEADER_TEXT_INSET) * 0.5,
    );
    let copy_rect = header_copy_rect(rect, date.size().x);
    let (icon_rect, status) = paint_sender(ui, &painter, message, line, copy_rect);
    paint_header_details(ui, &painter, &recipients, preview, line, copy_rect);
    painter.galley(
        egui::pos2(rect.right() - date.size().x, rect.top() + 2.0 * scale),
        date,
        theme::colors(ui).muted,
    );

    let identity = sender_identity(message, line);
    response.widget_info(|| {
        egui::WidgetInfo::labeled(
            egui::Role::DisclosureTriangle,
            true,
            format!("{identity}, {status}"),
        )
    });
    header_hover(ui, response, icon_rect, expanded, status)
}

/// Paints the signature icon and the sender as `line` lays it out, and
/// returns where the icon is and the status it stands for.
fn paint_sender(
    ui: &egui::Ui,
    painter: &egui::Painter,
    message: &MailMessage,
    line: SenderLine,
    copy_rect: egui::Rect,
) -> (egui::Rect, &'static str) {
    let sender = message.sender.display_name().unwrap_or("(Unknown sender)");
    let scale = theme::text_scale(ui.ctx());
    let identity_top = copy_rect.left_top()
        + egui::vec2(
            0.0,
            if line.separate_address() {
                SECOND_LINE_TOP * scale
            } else {
                0.0
            },
        );
    let icon_inset = SIGNATURE_ICON_INSET * scale;
    let icon_rect =
        egui::Rect::from_min_size(identity_top, egui::Vec2::splat(SIGNATURE_ICON_SIZE * scale));
    let (icon, status, color) = message_status(ui, message);
    egui::Image::new(icon.source())
        .tint(color)
        .paint_at(ui, icon_rect);
    let sender_inset = if line.separate_address() {
        0.0
    } else {
        icon_inset
    };
    let sender_origin = copy_rect.left_top() + egui::vec2(sender_inset, 0.0);
    let sender_width = (copy_rect.width() - sender_inset).max(0.0);
    match line {
        // The lock vouches for the address, never for the name the sender
        // chose, so a collapsed card keeps the address beside that name.
        SenderLine::NameAndAddress => paint_name_and_address(
            ui,
            painter,
            sender_origin,
            sender,
            &message.sender.address,
            sender_width,
        ),
        SenderLine::Alone | SenderLine::NameOverAddress => theme::paint_truncated_text(
            painter,
            sender_origin,
            sender,
            FontId::proportional(theme::ROW_TEXT_SIZE * scale),
            ui.visuals().strong_text_color(),
            sender_width,
        ),
    }
    if line.separate_address() {
        header_detail(
            painter,
            identity_top + egui::vec2(icon_inset, 0.0),
            &message.sender.address,
            theme::colors(ui).muted,
            (copy_rect.width() - icon_inset).max(0.0),
            scale,
        );
    }
    (icon_rect, status)
}

/// Paints what follows the sender: an open card's recipient lines, or, with
/// none, a collapsed card's preview.
fn paint_header_details(
    ui: &egui::Ui,
    painter: &egui::Painter,
    recipients: &[String],
    preview: &str,
    line: SenderLine,
    copy_rect: egui::Rect,
) {
    let scale = theme::text_scale(ui.ctx());
    if !recipients.is_empty() {
        let top = recipients_top(line, scale);
        let pitch = RECIPIENT_LINE_PITCH * scale;
        for (index, recipient_line) in recipients.iter().enumerate() {
            header_detail(
                painter,
                copy_rect.left_top() + egui::vec2(0.0, top + index as f32 * pitch),
                recipient_line,
                theme::colors(ui).muted,
                copy_rect.width(),
                scale,
            );
        }
    } else {
        theme::paint_truncated_text(
            painter,
            copy_rect.left_top() + egui::vec2(0.0, PREVIEW_LINE_TOP * scale),
            preview,
            FontId::proportional(theme::ROW_TEXT_SIZE * scale),
            theme::colors(ui).muted,
            copy_rect.width(),
        );
    }
}

/// The sender as screen readers hear it: a name always comes with its
/// address, as on screen.
fn sender_identity(message: &MailMessage, line: SenderLine) -> String {
    let sender = message.sender.display_name().unwrap_or("(Unknown sender)");
    match line {
        SenderLine::Alone => sender.to_owned(),
        SenderLine::NameAndAddress | SenderLine::NameOverAddress => {
            format!("{sender} <{}>", message.sender.address)
        }
    }
}

/// The header's tooltip: the signature icon names its status, and the
/// chevron the toggle. Elsewhere the header says nothing.
fn header_hover(
    ui: &egui::Ui,
    response: egui::Response,
    icon_rect: egui::Rect,
    expanded: bool,
    status: &str,
) -> egui::Response {
    if ui.rect_contains_pointer(icon_rect) {
        response.on_hover_text(status)
    } else if ui.rect_contains_pointer(chevron_area(response.rect, theme::text_scale(ui.ctx()))) {
        response.on_hover_text(if expanded { "Collapse" } else { "Expand" })
    } else {
        response
    }
}

/// Paints `name <address>` on one line. The address keeps up to two thirds of
/// the width, so the name is cut first.
fn paint_name_and_address(
    ui: &egui::Ui,
    painter: &egui::Painter,
    origin: egui::Pos2,
    name: &str,
    address: &str,
    width: f32,
) {
    let scale = theme::text_scale(ui.ctx());
    let gap = 6.0 * scale;
    let muted = theme::colors(ui).muted;
    let strong = ui.visuals().strong_text_color();
    let address = theme::truncated_galley(
        painter,
        &format!("<{address}>"),
        FontId::proportional(ADDRESS_SIZE * scale),
        muted,
        width * 2.0 / 3.0,
    );
    let name = theme::truncated_galley(
        painter,
        name,
        FontId::proportional(theme::ROW_TEXT_SIZE * scale),
        strong,
        (width - address.size().x - gap).max(0.0),
    );
    // Share the name's baseline rather than its top edge.
    let address_origin = origin
        + egui::vec2(
            name.size().x + gap,
            (name.size().y - address.size().y).max(0.0),
        );
    painter.galley(origin, name, strong);
    painter.galley(address_origin, address, muted);
}

/// A header's height with text drawn at `scale`: an open card lists its
/// recipients under the sender, and under the sender's address when `line`
/// gives that a line of its own, in `recipient_lines` lines.
fn message_header_height(
    expanded: bool,
    line: SenderLine,
    recipient_lines: usize,
    scale: f32,
) -> f32 {
    if expanded {
        let more = recipient_lines.saturating_sub(1) as f32;
        recipients_top(line, scale) + (27.0 + more * RECIPIENT_LINE_PITCH) * scale
    } else {
        44.0 * scale
    }
}

/// From one recipient line of an open header to the next: the same step as
/// from the sender's address down to "To:".
const RECIPIENT_LINE_PITCH: f32 = 19.0;

/// An open header's recipient lines: To always, Cc and Bcc when the message
/// has them, so a copy never reads as one of the people it was sent to.
fn recipient_lines(message: &MailMessage) -> Vec<String> {
    let mut lines = vec![format!("To: {}", recipients_label(&message.to))];
    for (field, people) in [("Cc", &message.cc), ("Bcc", &message.bcc)] {
        if !people.is_empty() {
            lines.push(format!("{field}: {}", recipients_label(people)));
        }
    }
    lines
}

/// How far below an open header's top its "To:" line starts, with text drawn
/// at `scale`: one line under the sender's address when that has a line of
/// its own.
fn recipients_top(line: SenderLine, scale: f32) -> f32 {
    if line.separate_address() {
        (SECOND_LINE_TOP + RECIPIENT_LINE_PITCH) * scale
    } else {
        SECOND_LINE_TOP * scale
    }
}

/// Paints a header's chevron, brighter while the pointer is over the header
/// whose `response` it is. A loading card has none.
fn paint_message_chevron(
    ui: &egui::Ui,
    rect: egui::Rect,
    expanded: bool,
    response: Option<&egui::Response>,
) {
    // In the middle of the sender's line, however tall text makes it.
    let sender = FontId::proportional(theme::ROW_TEXT_SIZE * theme::text_scale(ui.ctx()));
    let line = ui.fonts_mut(|fonts| fonts.row_height(&sender));
    let icon_center = egui::pos2(rect.left() + 8.0, rect.top() + line / 2.0);
    let points = chevron_points(icon_center, expanded);
    let color = if response.is_some_and(egui::Response::hovered) {
        ui.visuals().strong_text_color()
    } else {
        theme::colors(ui).muted
    };
    ui.painter()
        .line_segment([points[0], points[1]], Stroke::new(1.5, color));
    ui.painter()
        .line_segment([points[1], points[2]], Stroke::new(1.5, color));
}

/// The column left of the header's text, where the chevron sits, with text
/// drawn at `scale`.
fn chevron_area(rect: egui::Rect, scale: f32) -> egui::Rect {
    egui::Rect::from_min_max(
        rect.left_top(),
        egui::pos2(rect.left() + HEADER_TEXT_INSET, rect.top() + 22.0 * scale),
    )
}

/// Where a header's text goes: right of the chevron, short of the date.
fn header_copy_rect(rect: egui::Rect, date_width: f32) -> egui::Rect {
    egui::Rect::from_min_max(
        egui::pos2(rect.left() + HEADER_TEXT_INSET, rect.top()),
        egui::pos2(rect.right() - date_width - HEADER_DATE_GAP, rect.bottom()),
    )
}

fn header_detail(
    painter: &egui::Painter,
    position: egui::Pos2,
    text: &str,
    color: Color32,
    width: f32,
    scale: f32,
) {
    theme::paint_truncated_text(
        painter,
        position,
        text,
        FontId::proportional(theme::FOOTNOTE_SIZE * scale),
        color,
        width,
    );
}

/// A chevron's three points, pointing down when `expanded`, else right:
/// egui's bundled fonts have no glyph for one.
pub(super) fn chevron_points(center: egui::Pos2, expanded: bool) -> [egui::Pos2; 3] {
    if expanded {
        [
            center + egui::vec2(-4.0, -2.0),
            center + egui::vec2(0.0, 2.0),
            center + egui::vec2(4.0, -2.0),
        ]
    } else {
        [
            center + egui::vec2(-2.0, -4.0),
            center + egui::vec2(2.0, 0.0),
            center + egui::vec2(-2.0, 4.0),
        ]
    }
}

fn message_body(
    ui: &mut egui::Ui,
    message: &MailMessage,
    reader: &ConversationReader,
    pictures: Pictures<'_>,
    reading: Reading,
    messages: &mut Vec<Message>,
) {
    match &message.body {
        MessageBody::PlainText(content) => {
            selectable_label(
                ui,
                egui::Label::new(
                    egui::RichText::new(content).size(theme::text_size(ui, theme::BODY_SIZE)),
                )
                .wrap(),
            );
        }
        MessageBody::Rich(body) => {
            rich_body(ui, body, &message.id, reader, pictures, reading, messages);
        }
        MessageBody::Unreadable => {
            ui.label(
                egui::RichText::new(UNREADABLE_NOTICE)
                    .size(theme::text_size(ui, theme::BODY_SIZE))
                    .color(theme::colors(ui).danger),
            );
        }
    }
}

fn rich_body(
    ui: &mut egui::Ui,
    body: &RichBody,
    message_id: &str,
    reader: &ConversationReader,
    pictures: Pictures<'_>,
    reading: Reading,
    messages: &mut Vec<Message>,
) {
    // Images on the web are never loaded; those with no description would
    // vanish without a word, and a message of nothing else would seem empty.
    // One the message carries counts too while it cannot be shown.
    let images = body.undescribed_images
        + body
            .blocks
            .iter()
            .filter(|block| {
                (!block.hidden || reading.show_hidden_text) && !shown(block, pictures, reading)
            })
            .count();
    if images > 0 {
        detail(ui, &images_not_shown(images));
    }
    if !body
        .blocks
        .iter()
        .any(|block| shown(block, pictures, reading))
    {
        if images == 0 {
            detail(ui, "This message has no text.");
        }
        return;
    }
    // A message that is all quote shows it at once: behind a button, the
    // button would be all there is to read.
    if body.blocks.iter().all(|block| block.quote_depth > 0) {
        blocks(ui, &body.blocks, 0, pictures, reading, messages);
        return;
    }

    let sight = Sight::new(ui, reading);
    let mut rest = &body.blocks[..];
    let mut quote_index = 0;
    while let Some(first) = rest.first() {
        if first.quote_depth > 0 {
            let run = quoted_run(rest, 0);
            let expanded = reader.is_quote_expanded(message_id, quote_index, reading);
            if ui
                .add(widgets::compact_button(
                    ui,
                    if expanded {
                        "Hide quoted text"
                    } else {
                        "Show quoted text"
                    },
                ))
                .clicked()
            {
                messages.push(Message::ToggleQuoteExpanded(
                    message_id.to_owned(),
                    quote_index,
                ));
            }
            if expanded {
                quote_box(ui, |ui| {
                    blocks(ui, &rest[..run], 1, pictures, reading, messages);
                });
            }
            quote_index += 1;
            rest = &rest[run..];
        } else {
            rest = &rest[1..];
            if !shown(first, pictures, reading) {
                continue;
            }
            block_in_sight(ui, first, &sight, pictures, reading, messages);
        }
        room_after(ui, rest, pictures, reading);
    }
}

/// The room after a block of a body, before the next one `rest` shows: none
/// before a line the sender set tight against it, as a date under its label,
/// so it reads as the next line of a paragraph would; a gap before anything
/// else.
fn room_after(ui: &mut egui::Ui, rest: &[RichBlock], pictures: Pictures<'_>, reading: Reading) {
    let next = rest.iter().find(|block| shown(block, pictures, reading));
    if next.is_some_and(|block| block.joined) {
        // egui puts its item spacing after every block: this takes it back.
        ui.add_space(-ui.spacing().item_spacing.y);
    } else {
        ui.add_space(8.0);
    }
}

/// How many images with no description the reader leaves unloaded.
fn images_not_shown(count: usize) -> String {
    if count == 1 {
        "1 image not shown".to_owned()
    } else {
        format!("{count} images not shown")
    }
}

/// Whether a block shows: one the sender hid only when Settings ask for it,
/// and an image with no description only while its picture can be shown.
fn shown(block: &RichBlock, pictures: Pictures<'_>, reading: Reading) -> bool {
    if block.hidden && !reading.show_hidden_text {
        return false;
    }
    match &block.kind {
        BlockKind::Image {
            description,
            content_id,
            ..
        } if description.is_empty() => !matches!(
            pictures.find(content_id.as_deref(), reading),
            Found::Nothing
        ),
        _ => true,
    }
}

/// The pictures of the message being drawn: those fetched so far, and the
/// parts of the message a body may name.
#[derive(Clone, Copy)]
pub(super) struct Pictures<'a> {
    images: &'a MessagePictures,
    message_id: &'a str,
    attachments: &'a [MailAttachment],
}

/// What a body's image comes to.
enum Found<'a> {
    /// The picture, and the attachment it is.
    Picture(&'a str, &'a std::sync::Arc<crate::pictures::Picture>),
    /// It is on its way, or about to be asked for: the attachment to ask
    /// for, if no one has.
    Coming(Option<&'a str>),
    /// Nothing to show but its description: it is on the web, Settings show
    /// no pictures, the message carries no such part, or it was no picture.
    Nothing,
}

impl<'a> Pictures<'a> {
    fn find(self, content_id: Option<&str>, reading: Reading) -> Found<'a> {
        let Some(part) = content_id
            .filter(|_| reading.show_inline_images)
            .and_then(|id| {
                self.attachments
                    .iter()
                    .find(|file| file.content_id.as_deref() == Some(id))
            })
        else {
            return Found::Nothing;
        };
        match self.images.get(&part.id) {
            Some(InlineImage::Shown(picture)) => Found::Picture(&part.id, picture),
            Some(InlineImage::Loading) => Found::Coming(None),
            Some(InlineImage::Unavailable) => Found::Nothing,
            None if part.size <= crate::pictures::MAX_BYTES => Found::Coming(Some(&part.id)),
            None => Found::Nothing,
        }
    }
}

/// The textures of the pictures shown, by message and then by attachment,
/// each with the picture it was made from.
#[derive(Clone, Default)]
struct Textures(HashMap<String, HashMap<String, (usize, egui::TextureHandle)>>);

/// Lets go of the textures of pictures the app no longer keeps, as those of
/// a conversation left. Called once a frame whatever the window shows: a
/// reader with nothing open, Settings or the sign-in screen draw no message,
/// and the pictures of the last one must not stay in the graphics card.
pub(super) fn forget_textures(context: &egui::Context, images: &HashMap<String, MessagePictures>) {
    context.data_mut(|data| {
        data.get_temp_mut_or_default::<Textures>(egui::Id::NULL)
            .0
            .retain(|message, textures| {
                let kept = images.get(message);
                textures
                    .retain(|attachment, _| kept.is_some_and(|kept| kept.contains_key(attachment)));
                !textures.is_empty()
            });
    });
}

/// The texture of `picture`, the attachment `attachment` of `message`, made
/// the first time it is drawn.
fn texture(
    ui: &egui::Ui,
    message: &str,
    attachment: &str,
    picture: &std::sync::Arc<crate::pictures::Picture>,
) -> egui::TextureHandle {
    let made_from = std::sync::Arc::as_ptr(picture) as usize;
    // Looked up in place: `get_temp` would clone every picture's entry.
    let kept = ui.data_mut(|data| {
        data.get_temp_mut_or_default::<Textures>(egui::Id::NULL)
            .0
            .get(message)
            .and_then(|textures| textures.get(attachment))
            .cloned()
    });
    if let Some((from, texture)) = kept
        && from == made_from
    {
        return texture;
    }
    let texture = ui.ctx().load_texture(
        format!("message-picture-{attachment}"),
        egui::ColorImage::from_rgba_premultiplied(picture.size, &picture.rgba),
        egui::TextureOptions::LINEAR,
    );
    ui.data_mut(|data| {
        data.get_temp_mut_or_default::<Textures>(egui::Id::NULL)
            .0
            .entry(message.to_owned())
            .or_default()
            .insert(attachment.to_owned(), (made_from, texture.clone()));
    });
    texture
}

/// How many of `blocks`, from the first, are quoted deeper than `depth`: the
/// quote that starts there.
fn quoted_run(blocks: &[RichBlock], depth: u8) -> usize {
    blocks
        .iter()
        .take_while(|block| block.quote_depth > depth)
        .count()
}

fn blocks(
    ui: &mut egui::Ui,
    rich_blocks: &[RichBlock],
    depth: u8,
    pictures: Pictures<'_>,
    reading: Reading,
    messages: &mut Vec<Message>,
) {
    let sight = Sight::new(ui, reading);
    let mut rest = rich_blocks;
    while let Some(first) = rest.first() {
        if first.quote_depth > depth && depth < MAX_QUOTE_DEPTH {
            let run = quoted_run(rest, depth);
            let quoted = &rest[..run];
            rest = &rest[run..];
            if !quoted.iter().any(|block| shown(block, pictures, reading)) {
                continue;
            }
            quote_box(ui, |ui| {
                blocks(ui, quoted, depth + 1, pictures, reading, messages);
            });
        } else {
            rest = &rest[1..];
            if !shown(first, pictures, reading) {
                continue;
            }
            block_in_sight(ui, first, &sight, pictures, reading, messages);
        }
        room_after(ui, rest, pictures, reading);
    }
}

/// The heights blocks took when last laid out, by where each block is kept,
/// with what that height depended on. A long message costs what is in sight,
/// not all it holds: a block far from sight only leaves its room.
#[derive(Clone, Default)]
struct BlockHeights(std::sync::Arc<std::sync::Mutex<std::collections::HashMap<usize, (u64, f32)>>>);

/// The most heights remembered; past it they are forgotten and measured again.
const MAX_BLOCK_HEIGHTS: usize = 50_000;

/// What deciding whether a block is in sight needs, the same for every block
/// of a run: worked out once, not for each.
struct Sight {
    heights: BlockHeights,
    /// Whether everything is laid out: for a screen reader, which reads what
    /// is out of sight too, while the keyboard moves among the links, and
    /// while text is selected, which egui keeps only while it sees both ends.
    /// Not while it types in a field: the keys go there, and the message
    /// behind would be laid out whole at each one and each blink of the
    /// cursor.
    all: bool,
    /// What a height depends on besides the block: the width it wraps in,
    /// the scale, and the choices in Settings that change what shows.
    stamp: u64,
}

impl Sight {
    fn new(ui: &mut egui::Ui, reading: Reading) -> Self {
        use std::hash::{Hash, Hasher};
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        ui.available_width().to_bits().hash(&mut hasher);
        ui.pixels_per_point().to_bits().hash(&mut hasher);
        ui.text_style_height(&egui::TextStyle::Body)
            .to_bits()
            .hash(&mut hasher);
        (
            reading.show_hidden_text,
            reading.sender_text_styles,
            reading.data_tables,
            reading.show_inline_images,
        )
            .hash(&mut hasher);
        Self {
            heights: ui.data_mut(|data| {
                data.get_temp_mut_or_default::<BlockHeights>(egui::Id::NULL)
                    .clone()
            }),
            all: (ui.memory(|memory| memory.focused().is_some()) && !ui.ctx().text_edit_focused())
                || ui
                    .ctx()
                    .accesskit_node_builder(ui.unique_id(), |_| ())
                    .is_some()
                || ui
                    .ctx()
                    .plugin::<LabelSelectionState>()
                    .lock()
                    .has_selection(),
            stamp: hasher.finish(),
        }
    }
}

/// Draws `block`, or leaves the room it took last time when it is more than
/// a screen away.
fn block_in_sight(
    ui: &mut egui::Ui,
    rich_block: &RichBlock,
    sight: &Sight,
    pictures: Pictures<'_>,
    reading: Reading,
    messages: &mut Vec<Message>,
) {
    let key = std::ptr::from_ref(rich_block) as usize;
    let stamp = sight.stamp ^ text_stamp(rich_block);
    if !sight.all
        && let Some(height) = sight
            .heights
            .0
            .lock()
            .ok()
            .and_then(|heights| heights.get(&key).copied())
            .filter(|(stamped, _)| *stamped == stamp)
            .map(|(_, height)| height)
        && out_of_sight(ui.cursor().top(), height, ui.clip_rect())
    {
        ui.allocate_space(egui::vec2(ui.available_width(), height));
        return;
    }
    let height = ui
        .scope(|ui| block(ui, rich_block, pictures, reading, messages))
        .response
        .rect
        .height();
    if let Ok(mut heights) = sight.heights.0.lock() {
        if heights.len() >= MAX_BLOCK_HEIGHTS {
            heights.clear();
        }
        heights.insert(key, (stamp, height));
    }
}

/// Whether a block `height` tall from `top` lies more than a screen above or
/// below what `clip` shows.
fn out_of_sight(top: f32, height: f32, clip: egui::Rect) -> bool {
    let margin = clip.height();
    top + height < clip.top() - margin || top > clip.bottom() + margin
}

/// How much text a block holds, in how many runs: enough to tell another
/// block kept in the same place, at little cost.
fn text_stamp(block: &RichBlock) -> u64 {
    let texts = |spans: &[RichSpan]| -> (usize, usize) {
        (spans.len(), spans.iter().map(|span| span.text.len()).sum())
    };
    let (runs, bytes) = match &block.kind {
        BlockKind::Paragraph(spans)
        | BlockKind::Heading { spans, .. }
        | BlockKind::ListItem { spans, .. } => texts(spans),
        BlockKind::Preformatted(text) => (0, text.len()),
        BlockKind::Image { description, .. } => (0, description.len()),
        BlockKind::Rule => (0, 0),
        BlockKind::Table(rows) => return rows_stamp(rows),
        BlockKind::Columns(columns) => {
            return columns
                .iter()
                .flatten()
                .fold(columns.len() as u64, |stamp, block| {
                    stamp.rotate_left(7) ^ text_stamp(block)
                });
        }
    };
    (runs as u64).rotate_left(40) ^ bytes as u64
}

/// [`text_stamp`] of a table: how many rows it has and how much text.
fn rows_stamp(rows: &[TableRow]) -> u64 {
    let bytes: usize = rows
        .iter()
        .flat_map(|row| &row.cells)
        .flatten()
        .map(|span| span.text.len())
        .sum();
    (rows.len() as u64).rotate_left(40) ^ bytes as u64
}

/// What tables of data took when last laid out whole, by where their rows
/// are kept. A table is one block, so a long one in sight was laid out row
/// by row at every frame; once its rows' heights and its columns' widths are
/// known, the rows far from sight only leave their room, and those drawn
/// keep the columns as wide as the whole table made them.
#[derive(Clone, Default)]
struct TableLayouts(
    std::sync::Arc<std::sync::Mutex<std::collections::HashMap<usize, TableLayout>>>,
);

/// The most tables whose layout is remembered; past it they are forgotten
/// and measured again.
const MAX_TABLE_LAYOUTS: usize = 256;

#[derive(Clone, Default)]
struct TableLayout {
    /// What the layout depended on, as [`Sight::stamp`] and [`rows_stamp`].
    stamp: u64,
    /// The height of each row, without the space after it.
    rows: Vec<f32>,
    /// The width of each column, as a grid of data: its widest cell.
    columns: Vec<f32>,
}

impl TableLayouts {
    fn of(ui: &egui::Ui) -> Self {
        ui.data_mut(|data| data.get_temp_mut_or_default::<Self>(egui::Id::NULL).clone())
    }

    fn get(&self, key: usize, stamp: u64) -> Option<TableLayout> {
        let layouts = self.0.lock().ok()?;
        layouts
            .get(&key)
            .filter(|layout| layout.stamp == stamp)
            .cloned()
    }

    fn keep(&self, key: usize, layout: TableLayout) {
        if let Ok(mut layouts) = self.0.lock() {
            if layouts.len() >= MAX_TABLE_LAYOUTS {
                layouts.clear();
            }
            layouts.insert(key, layout);
        }
    }
}

fn quote_box(ui: &mut egui::Ui, content: impl FnOnce(&mut egui::Ui)) {
    egui::Frame::new()
        .fill(theme::colors(ui).quote_fill)
        .stroke(Stroke::new(1.0, theme::colors(ui).border))
        .inner_margin(10)
        .show(ui, content);
}

fn block(
    ui: &mut egui::Ui,
    block: &RichBlock,
    pictures: Pictures<'_>,
    reading: Reading,
    messages: &mut Vec<Message>,
) {
    match &block.kind {
        BlockKind::Paragraph(spans) => {
            rich_line(ui, spans, None, block.centered, reading, messages);
        }
        BlockKind::Heading { level, spans } => {
            rich_line(ui, spans, Some(*level), block.centered, reading, messages);
        }
        BlockKind::ListItem {
            marker,
            depth,
            spans,
        } => {
            ui.horizontal_top(|ui| {
                let indent = (*depth).min(MAX_LIST_DEPTH).saturating_sub(1);
                ui.add_space(18.0 * f32::from(indent));
                // A selectable marker column keeps wrapped text aligned.
                ui.allocate_ui_with_layout(
                    egui::vec2(MARKER_WIDTH, 0.0),
                    Layout::right_to_left(Align::TOP),
                    |ui| {
                        selectable_label(
                            ui,
                            egui::Label::new(
                                egui::RichText::new(marker.label())
                                    .size(theme::text_size(ui, theme::BODY_SIZE)),
                            ),
                        );
                    },
                );
                ui.vertical(|ui| rich_line(ui, spans, None, false, reading, messages));
            });
        }
        BlockKind::Preformatted(content) => {
            egui::Frame::new()
                .fill(theme::colors(ui).code_fill)
                .corner_radius(theme::BLOCK_CORNER_RADIUS)
                .inner_margin(10)
                .show(ui, |ui| {
                    selectable_label(
                        ui,
                        egui::Label::new(
                            egui::RichText::new(content)
                                .monospace()
                                .size(theme::text_size(ui, theme::BODY_SIZE)),
                        )
                        .wrap(),
                    );
                });
        }
        BlockKind::Image {
            description,
            content_id,
            link,
        } => {
            let note = match pictures.find(content_id.as_deref(), reading) {
                // A picture the message carries, no wider than the pane.
                Found::Picture(attachment, picture) => {
                    let texture = texture(ui, pictures.message_id, attachment, picture);
                    let size = texture.resolution_vec2();
                    let width = size.x.min(ui.available_width());
                    let shown = ui.add(
                        egui::Image::new(&texture)
                            .fit_to_exact_size(egui::vec2(width, size.y * width / size.x))
                            .corner_radius(theme::PICTURE_CORNER_RADIUS)
                            .sense(if link.is_some() {
                                Sense::click()
                            } else {
                                Sense::hover()
                            }),
                    );
                    // A picture inside a link is that link.
                    match link {
                        Some(link) => follow_link(
                            shown.on_hover_cursor(egui::CursorIcon::PointingHand),
                            link,
                            messages,
                        ),
                        None if !description.is_empty() => {
                            shown.on_hover_text(description);
                        }
                        None => {}
                    }
                    return;
                }
                Found::Coming(ask) => {
                    if let Some(attachment) = ask {
                        messages.push(Message::LoadInlineImage(
                            pictures.message_id.to_owned(),
                            attachment.to_owned(),
                        ));
                    }
                    if description.is_empty() {
                        "Loading picture…".to_owned()
                    } else {
                        format!("Loading picture: {description}")
                    }
                }
                Found::Nothing => format!("Image not loaded: {description}"),
            };
            // An image on the web is never fetched; the description stands
            // in for one, as a placeholder rather than a footnote.
            egui::Frame::new()
                .stroke(Stroke::new(1.0, theme::colors(ui).border))
                .corner_radius(theme::BLOCK_CORNER_RADIUS)
                .inner_margin(10)
                .show(ui, |ui| {
                    let note = egui::RichText::new(note)
                        .size(theme::text_size(ui, theme::BODY_SIZE - 2.0));
                    match link {
                        // It stands in for its link too, underlined at rest
                        // as text links are.
                        Some(link) => {
                            let response = ui.add(egui::Link::new(note.underline()));
                            follow_link(response, link, messages);
                        }
                        None => {
                            selectable_label(
                                ui,
                                egui::Label::new(note.color(theme::colors(ui).muted)).wrap(),
                            );
                        }
                    }
                });
        }
        BlockKind::Rule => {
            ui.separator();
        }
        BlockKind::Table(rows) => table(ui, rows, reading, messages),
        BlockKind::Columns(cells) => columns(ui, cells, pictures, reading, messages),
    }
}

/// The least width a column takes beside others; with less, cells stack.
const COLUMN_MIN_WIDTH: f32 = 150.0;
/// The room between columns.
const COLUMN_GAP: f32 = 24.0;

/// Cells a sender set side by side: beside one another, each as wide as the
/// others, where the pane gives each [`COLUMN_MIN_WIDTH`]; otherwise one
/// under the other, as a narrow screen sets them.
fn columns(
    ui: &mut egui::Ui,
    cells: &[Vec<RichBlock>],
    pictures: Pictures<'_>,
    reading: Reading,
    messages: &mut Vec<Message>,
) {
    let count = cells.len() as f32;
    if ui.available_width() >= count * COLUMN_MIN_WIDTH + (count - 1.0) * COLUMN_GAP {
        ui.scope(|ui| {
            ui.spacing_mut().item_spacing.x = COLUMN_GAP;
            ui.columns(cells.len(), |columns| {
                for (column, cell) in columns.iter_mut().zip(cells) {
                    cell_blocks(column, cell, pictures, reading, messages);
                }
            });
        });
    } else {
        for (index, cell) in cells.iter().enumerate() {
            if index > 0 {
                ui.add_space(8.0);
            }
            cell_blocks(ui, cell, pictures, reading, messages);
        }
    }
}

/// The blocks of one cell of a row of columns, spaced as a body's are.
fn cell_blocks(
    ui: &mut egui::Ui,
    cell: &[RichBlock],
    pictures: Pictures<'_>,
    reading: Reading,
    messages: &mut Vec<Message>,
) {
    for (index, rich_block) in cell.iter().enumerate() {
        if !shown(rich_block, pictures, reading) {
            continue;
        }
        block(ui, rich_block, pictures, reading, messages);
        if index + 1 < cell.len() {
            room_after(ui, &cell[index + 1..], pictures, reading);
        }
    }
}

/// A table of data, its columns lined up and its row of headings in the
/// bold ink, scrolling sideways if it is wider than the reader; or, when
/// Settings ask for it, its rows as lines of text, as before.
///
/// The first time, and whenever what it depends on changes, the table is
/// laid out whole and its shape kept; after that only the rows near sight
/// are, the first always, so the columns keep their widths.
fn table(ui: &mut egui::Ui, rows: &[TableRow], reading: Reading, messages: &mut Vec<Message>) {
    let sight = Sight::new(ui, reading);
    let layouts = TableLayouts::of(ui);
    let key = rows.as_ptr() as usize;
    let stamp = sight.stamp ^ rows_stamp(rows);
    let known = (!sight.all).then(|| layouts.get(key, stamp)).flatten();
    let mut measured = TableLayout {
        stamp,
        ..TableLayout::default()
    };
    // The room `index` takes when it is far from sight, if it is known. The
    // first and last rows are always laid out: they hold the table's edges.
    let skipped = |ui: &egui::Ui, index: usize| {
        let height = *known.as_ref()?.rows.get(index)?;
        let edge = index == 0 || index + 1 == rows.len();
        (!edge && out_of_sight(ui.cursor().top(), height, ui.clip_rect())).then_some(height)
    };
    if !reading.data_tables {
        for (index, row) in rows.iter().enumerate() {
            if index > 0 {
                ui.add_space(8.0);
            }
            if let Some(height) = skipped(ui, index) {
                ui.allocate_space(egui::vec2(ui.available_width(), height));
                continue;
            }
            let mut line = Vec::new();
            for cell in &row.cells {
                if !line.is_empty() {
                    line.push(RichSpan {
                        text: " ".to_owned(),
                        ..RichSpan::default()
                    });
                }
                line.extend(cell.iter().cloned());
            }
            let drawn = ui.scope(|ui| rich_line(ui, &line, None, false, reading, messages));
            measured.rows.push(drawn.response.rect.height());
        }
    } else {
        egui::ScrollArea::horizontal()
            .id_salt(ui.next_auto_id())
            .show(ui, |ui| {
                egui::Grid::new(ui.next_auto_id())
                    .striped(true)
                    .spacing([16.0, 6.0])
                    .show(ui, |ui| {
                        for (index, row) in rows.iter().enumerate() {
                            if let Some(height) = skipped(ui, index) {
                                ui.allocate_space(egui::vec2(0.0, height));
                                ui.end_row();
                                continue;
                            }
                            let mut tallest: f32 = 0.0;
                            for (column, cell) in row.cells.iter().enumerate() {
                                let header: Vec<RichSpan>;
                                let spans = if row.header {
                                    header = cell
                                        .iter()
                                        .map(|span| RichSpan {
                                            strong: true,
                                            ..span.clone()
                                        })
                                        .collect();
                                    &header
                                } else {
                                    cell
                                };
                                let width = known
                                    .as_ref()
                                    .and_then(|known| known.columns.get(column).copied());
                                let drawn = ui
                                    .horizontal(|ui| {
                                        if let Some(width) = width {
                                            ui.set_min_width(width);
                                        }
                                        rich_spans(ui, spans, None, reading, messages);
                                    })
                                    .response
                                    .rect;
                                tallest = tallest.max(drawn.height());
                                if measured.columns.len() <= column {
                                    measured.columns.resize(column + 1, 0.0);
                                }
                                measured.columns[column] =
                                    measured.columns[column].max(drawn.width());
                            }
                            measured.rows.push(tallest);
                            ui.end_row();
                        }
                    });
            });
    }
    // Only a table laid out whole knows all its rows.
    if known.is_none() {
        layouts.keep(key, measured);
    }
}

/// A line of text, wrapped. One the sender's style centers is centered when
/// it fits on one line; a longer one reads better from the left.
fn rich_line(
    ui: &mut egui::Ui,
    spans: &[RichSpan],
    heading: Option<u8>,
    centered: bool,
    reading: Reading,
    messages: &mut Vec<Message>,
) {
    if centered && reading.sender_text_styles {
        let shown: Vec<&RichSpan> = spans
            .iter()
            .filter(|span| !span.hidden || reading.show_hidden_text)
            .collect();
        // Each line a break ends is centered on its own, as in a browser.
        if shown.iter().any(|span| span.text.contains('\n')) {
            ui.scope(|ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                for line in broken_lines(&shown) {
                    rich_line(ui, &line, heading, true, reading, messages);
                }
            });
            return;
        }
        let text: f32 = shown
            .iter()
            .map(|span| {
                let job = span_layout(ui, span, heading, reading);
                ui.painter().layout_job(job).size().x
            })
            .sum();
        // A button is as wide as its text and the room around it.
        let buttons = shown
            .iter()
            .enumerate()
            .filter(|(index, span)| {
                span.button && !(*index > 0 && continues_button(shown[index - 1], span))
            })
            .count();
        let width = text + 2.0 * ui.spacing().button_padding.x * buttons as f32;
        let room = ui.available_width();
        if width <= room {
            ui.horizontal(|ui| {
                ui.add_space((room - width) / 2.0);
                rich_spans(ui, spans, heading, reading, messages);
            });
            return;
        }
    }
    ui.horizontal_wrapped(|ui| rich_spans(ui, spans, heading, reading, messages));
}

/// The lines `spans` make, split where a line break ends one; an empty line
/// keeps a space, so it is as tall as the others.
fn broken_lines(spans: &[&RichSpan]) -> Vec<Vec<RichSpan>> {
    let mut lines = vec![Vec::new()];
    for span in spans {
        for (index, piece) in span.text.split('\n').enumerate() {
            if index > 0 {
                lines.push(Vec::new());
            }
            if let Some(line) = lines.last_mut()
                && !piece.is_empty()
            {
                line.push(RichSpan {
                    text: piece.to_owned(),
                    ..(*span).clone()
                });
            }
        }
    }
    for line in &mut lines {
        if line.is_empty() {
            line.push(RichSpan {
                text: " ".to_owned(),
                ..RichSpan::default()
            });
        }
    }
    lines
}

fn rich_spans(
    ui: &mut egui::Ui,
    spans: &[RichSpan],
    heading: Option<u8>,
    reading: Reading,
    messages: &mut Vec<Message>,
) {
    ui.spacing_mut().item_spacing.x = 0.0;
    let shown: Vec<&RichSpan> = spans
        .iter()
        .filter(|span| !span.hidden || reading.show_hidden_text)
        .collect();
    let mut rest = &shown[..];
    while let Some((span, after)) = rest.split_first() {
        rest = after;
        let mut job = span_layout(ui, span, heading, reading);
        if let Some(link) = &span.link
            && drawn_as_button(span, reading)
        {
            // A link the sender drew as a button is one, whatever styles its
            // text has, and still goes through the prompt that says where.
            while let Some((next, after)) = rest.split_first()
                && continues_button(span, next)
            {
                let more = span_layout(ui, next, heading, reading);
                job.append(&more.text, 0.0, more.sections[0].format.clone());
                rest = after;
            }
            let response = ui.add(egui::Button::new(job));
            follow_link(response, link, messages);
        } else if let Some(link) = &span.link {
            let response = ui.add(egui::Link::new(job));
            follow_link(response, link, messages);
        } else {
            // It wraps where the line it is in wraps; a table's cell keeps it
            // whole, as a grid gives an unknown column the least it can.
            selectable_label(ui, egui::Label::new(job));
        }
    }
}

/// Whether `span` is drawn as a button: a link its sender drew as one, while
/// the reader uses the sender's text styles.
fn drawn_as_button(span: &RichSpan, reading: Reading) -> bool {
    span.link.is_some() && span.button && reading.sender_text_styles
}

/// Whether `next` is more of the button `span` starts: the same link, drawn
/// as a button too.
fn continues_button(span: &RichSpan, next: &RichSpan) -> bool {
    next.button && next.link == span.link
}

/// The most of a link's address its tooltip shows. The host comes first, and
/// a tracking address can run to thousands of characters.
const LINK_HOVER_CHARS: usize = 200;

/// A link's address as its tooltip shows it: normalized, with the host in
/// ASCII, so a look-alike in another script shows as such, and cut short.
fn link_hover_text(link: &str) -> String {
    if link.chars().count() <= LINK_HOVER_CHARS {
        return link.to_owned();
    }
    let mut shown: String = link.chars().take(LINK_HOVER_CHARS).collect();
    shown.push('…');
    shown
}

/// What a link does wherever the reader draws one, as text, a button or a
/// picture. Where it goes shows before a click, as a browser shows it, also
/// when Settings open links without asking; a click asks first when they
/// say so; and its menu opens or copies it.
fn follow_link(response: egui::Response, link: &str, messages: &mut Vec<Message>) {
    let response = response.on_hover_text(link_hover_text(link));
    if response.clicked() {
        messages.push(Message::LinkClicked(link.to_owned()));
    }
    response.context_menu(|ui| link_menu(ui, link, messages));
}

/// A link's right-click menu. Opening it still asks first, when Settings say
/// so; copying its address takes the reader nowhere.
fn link_menu(ui: &mut egui::Ui, link: &str, messages: &mut Vec<Message>) {
    if ui.button("Open link…").clicked() {
        messages.push(Message::LinkClicked(link.to_owned()));
        ui.close();
    }
    if ui.button("Copy link").clicked() {
        messages.push(Message::CopyLinkAddress(link.to_owned()));
        ui.close();
    }
}

/// Builds span styling; `TextFormat` allows padded code backgrounds.
fn span_layout(ui: &egui::Ui, span: &RichSpan, heading: Option<u8>, reading: Reading) -> LayoutJob {
    let size = heading.map(heading_size).unwrap_or(theme::BODY_SIZE);
    let scale = theme::text_scale(ui.ctx());
    // What the sender's style makes a run counts as its tags do, unless
    // Settings say to leave it out.
    let styled = if reading.sender_text_styles {
        span.styled
    } else {
        ruston_core::html::rich::SenderStyle::default()
    };
    let (strong, emphasis, struck) = (
        span.strong || styled.strong,
        span.emphasis || styled.emphasis,
        span.struck || styled.struck,
    );
    // egui's bundled faces have no bold, so weight reads as a brighter ink.
    // Text the sender hid, shown when asked for, is set apart in grey.
    let ink = if span.hidden {
        theme::colors(ui).muted
    } else if strong || heading.is_some() {
        ui.visuals().strong_text_color()
    } else {
        ui.visuals().text_color()
    };
    let mut format = egui::TextFormat {
        font_id: if span.code {
            // Slightly smaller monospace aligns with surrounding text.
            FontId::monospace((size - 1.5) * scale)
        } else {
            FontId::proportional(size * scale)
        },
        // A link's colour is left to `Link`, which fills in the placeholder
        // with the hyperlink colour.
        color: if span.link.is_some() {
            Color32::PLACEHOLDER
        } else {
            ink
        },
        italics: emphasis,
        ..Default::default()
    };
    if span.code {
        format.background = theme::colors(ui).code_fill;
        format.expand_bg = CODE_PADDING;
    }
    // Underlined at rest, not only on hover as `Link` does, so a link stands
    // out from the text by more than its colour; a button needs none.
    if span.link.is_some() && !drawn_as_button(span, reading) {
        format.underline = Stroke::new(1.0, Color32::PLACEHOLDER);
    }
    if struck {
        let rule = if span.link.is_some() {
            ui.visuals().hyperlink_color
        } else {
            ink
        };
        format.strikethrough = Stroke::new(1.0, rule);
    }
    LayoutJob::single_section(span.text.clone(), format)
}

fn heading_size(level: u8) -> f32 {
    let [first, second, rest] = theme::BODY_HEADING_SIZES;
    match level {
        1 => first,
        2 => second,
        _ => rest,
    }
}

fn placeholder(ui: &mut egui::Ui, message: &str) {
    ui.centered_and_justified(|ui| {
        ui.label(egui::RichText::new(message).color(theme::colors(ui).muted));
    });
}

pub(super) fn size_label(bytes: u64) -> String {
    const UNIT: f64 = 1024.0;
    // Under a kilobyte, a tenth of one would round a small file to nothing.
    if bytes < 1024 {
        return if bytes == 1 {
            "1 byte".to_owned()
        } else {
            format!("{bytes} bytes")
        };
    }
    let bytes = bytes as f64;
    for (limit, suffix) in [
        (UNIT, "KB"),
        (UNIT * UNIT, "MB"),
        (UNIT * UNIT * UNIT, "GB"),
    ] {
        if bytes < limit * UNIT {
            let value = bytes / limit;
            return if value < 10.0 {
                format!("{value:.1} {suffix}")
            } else {
                format!("{value:.0} {suffix}")
            };
        }
    }
    format!("{:.0} GB", bytes / (UNIT * UNIT * UNIT))
}

fn message_count_label(count: usize) -> String {
    match count {
        0 => "No messages".to_owned(),
        1 => "1 message".to_owned(),
        count => format!("{count} messages"),
    }
}

fn address_label(address: &MailAddress) -> String {
    let name = address.name.as_deref().filter(|name| !name.is_empty());
    match (name, address.address.as_str()) {
        (Some(name), "") => name.to_owned(),
        (Some(name), email) => format!("{name} <{email}>"),
        (None, "") => "(unknown)".to_owned(),
        (None, email) => email.to_owned(),
    }
}

fn recipients_label(recipients: &[MailAddress]) -> String {
    if recipients.is_empty() {
        return "(no recipients)".to_owned();
    }
    recipients
        .iter()
        .map(address_label)
        .collect::<Vec<_>>()
        .join(", ")
}

/// The day and time a message came, in `zone`. A time no date can hold
/// shows nothing.
fn format_message_time(timestamp: i64, zone: &TimeZone) -> String {
    jiff::Timestamp::from_second(timestamp)
        .map(|time| {
            time.to_zoned_datetime(zone.clone())
                .strftime("%b %-d, %Y at %H:%M")
                .to_string()
        })
        .unwrap_or_default()
}

#[cfg(test)]
mod tests;
