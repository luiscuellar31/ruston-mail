//! Conversations dragged from the list onto a place of the sidebar, which
//! moves them there as the rows' Move to does.

use eframe::egui::{self, Stroke};

use crate::app::{Mailbox, Message};
use crate::mail::{ConversationSummary, Folder, MailAction};
use crate::ui::{reader, theme};

/// What a drag from the list holds: the row taken, whether the others chosen
/// with it go too, how many go, and where they can go.
pub(super) struct Dragged {
    row: String,
    together: bool,
    count: usize,
    targets: Vec<Folder>,
}

impl Dragged {
    /// A drag of `row`: with the rows chosen together when it is one of them,
    /// as its menu acts on them, else on its own.
    fn of(mailbox: &Mailbox, row: &ConversationSummary, places: &[Folder]) -> Self {
        let together = mailbox.selected_together(&row.id);
        let (location, count) = if together {
            (mailbox.selection_location(), mailbox.selected_rows().len())
        } else {
            (mailbox.location_of(&row.id), 1)
        };
        Self {
            row: row.id.clone(),
            together,
            count,
            targets: reader::move_targets(location, mailbox.folder(), places),
        }
    }

    /// The move to `folder`, by the way the rows' menu asks for it.
    fn move_to(&self, folder: &Folder) -> Message {
        let action = MailAction::MoveTo(folder.clone());
        if self.together {
            Message::ApplyAction(action)
        } else {
            Message::ApplyRowAction(self.row.clone(), action)
        }
    }
}

/// Takes `row` along when its row, `response`, starts being dragged, while
/// the list takes actions.
pub(super) fn drag_from(
    response: &egui::Response,
    mailbox: &Mailbox,
    row: &ConversationSummary,
    places: &[Folder],
) {
    if response.drag_started() && mailbox.takes_actions() {
        response.dnd_set_drag_payload(Dragged::of(mailbox, row, places));
    }
}

/// Lets the place of `folder`, `response`, take conversations dragged onto
/// it: outlined while they are held over it and can go there, and moved
/// there when let go.
pub(super) fn drop_on(
    ui: &egui::Ui,
    response: &egui::Response,
    folder: &Folder,
    messages: &mut Vec<Message>,
) {
    let Some(dragged) = response.dnd_hover_payload::<Dragged>() else {
        return;
    };
    if !dragged.targets.contains(folder) {
        ui.ctx().set_cursor_icon(egui::CursorIcon::NoDrop);
        return;
    }
    ui.painter().rect_stroke(
        response.rect,
        ui.style().interact(response).corner_radius,
        Stroke::new(1.5, theme::ACCENT),
        egui::StrokeKind::Inside,
    );
    if response.dnd_release_payload::<Dragged>().is_some() {
        messages.push(dragged.move_to(folder));
    }
}

/// Says beside the pointer what a drag from the list moves.
pub(super) fn show_dragged(context: &egui::Context) {
    let Some(dragged) = egui::DragAndDrop::payload::<Dragged>(context) else {
        return;
    };
    let Some(pointer) = context.pointer_latest_pos() else {
        return;
    };
    let text = if dragged.count == 1 {
        "Move 1 conversation".to_owned()
    } else {
        format!("Move {} conversations", dragged.count)
    };
    egui::Area::new(egui::Id::unique("dragged-conversations"))
        .order(egui::Order::Tooltip)
        .fixed_pos(pointer + egui::vec2(14.0, 14.0))
        .interactable(false)
        .show(context, |ui| {
            egui::Frame::popup(ui.style()).show(ui, |ui| ui.label(text));
        });
}
