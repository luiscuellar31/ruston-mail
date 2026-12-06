//! The files a message carries, listed after its body as a file manager shows
//! files: a line that counts them and adds up their size, then a chip for
//! each, with an icon for its kind, its name and its size. Choosing a chip
//! saves its file in Downloads; the folder at its end is Save as….

use eframe::egui::{self, Color32, CornerRadius, Sense, Stroke, WidgetInfo, WidgetType};

use super::{AttachmentSaves, size_label};
use crate::app::Message;
use crate::mail::MailAttachment;
use crate::ui::theme::{self, Icon};
use crate::ui::widgets::detail;

/// The widest a chip grows: a longer name is cut short, and shown whole
/// while the pointer rests on it.
const CHIP_MOST_WIDTH: f32 = 340.0;
/// The room around a chip's content, across and down.
const CHIP_MARGIN: egui::Vec2 = egui::vec2(10.0, 7.0);
/// The gap between a chip's icon, name and size.
const CHIP_GAP: f32 = 8.0;
/// The side of the tile a file's mark is drawn on, before the text scale.
const TILE_SIZE: f32 = 24.0;
const TILE_CORNER_RADIUS: u8 = 5;
/// The share of its tile a file's mark takes.
const MARK_SHARE: f32 = 0.6;

/// Lists `files`, those attached first and then the parts of the body, which
/// save alike; `saves` says which one is being saved, or failed to be.
pub(super) fn files(
    ui: &mut egui::Ui,
    message_id: &str,
    files: &[MailAttachment],
    saves: AttachmentSaves<'_>,
    messages: &mut Vec<Message>,
) {
    if files.is_empty() {
        return;
    }
    let (inline, attached): (Vec<_>, Vec<_>) = files.iter().partition(|file| file.inline);
    let failed = saves
        .failed
        .filter(|(message, _, _)| *message == message_id);
    ui.add_space(12.0);
    summary(ui, files);
    // One file is saved at a time.
    ui.add_enabled_ui(saves.saving.is_none(), |ui| {
        for (group, caption) in [(attached, None), (inline, Some("In the message"))] {
            if group.is_empty() {
                continue;
            }
            if let Some(caption) = caption {
                detail(ui, caption);
            }
            ui.horizontal_wrapped(|ui| {
                for file in group {
                    let state = ChipState {
                        saving: saves.saving == Some((message_id, file.id.as_str())),
                        failed: failed.is_some_and(|(_, id, _)| id == file.id),
                    };
                    chip(ui, message_id, file, state, messages);
                }
            });
        }
    });
    // A failed save is told under the files, naming its own, rather than
    // above every conversation opened after it.
    if let Some((_, id, error)) = failed
        && let Some(file) = files.iter().find(|file| file.id == id)
    {
        ui.label(
            egui::RichText::new(format!("{}: {}", file.name, error.message()))
                .color(theme::colors(ui).danger),
        );
    }
}

/// The line over the files: a paperclip, how many there are and their size.
fn summary(ui: &mut egui::Ui, files: &[MailAttachment]) {
    let total = files
        .iter()
        .fold(0_u64, |total, file| total.saturating_add(file.size));
    let count = match files.len() {
        1 => "1 attachment".to_owned(),
        count => format!("{count} attachments"),
    };
    ui.horizontal(|ui| {
        let height = ui.text_style_height(&egui::TextStyle::Small);
        let (clip, _) = ui.allocate_exact_size(egui::vec2(6.0, height), Sense::hover());
        theme::paint_clip(ui.painter(), clip.center(), theme::colors(ui).muted);
        detail(ui, &format!("{count} · {}", size_label(total)));
    });
}

/// What a chip shows besides its file.
#[derive(Clone, Copy)]
struct ChipState {
    /// Its file is being saved.
    saving: bool,
    /// Its file's last save failed.
    failed: bool,
}

/// One file: its icon, name and size, which save it in Downloads, and a
/// folder at its end for Save as….
fn chip(
    ui: &mut egui::Ui,
    message_id: &str,
    file: &MailAttachment,
    state: ChipState,
    messages: &mut Vec<Message>,
) {
    let colors = theme::colors(ui);
    let kind = FileKind::of(&file.name);
    let tile_size = theme::text_size(ui, TILE_SIZE);
    let size_text = if state.saving {
        "Saving…".to_owned()
    } else {
        size_label(file.size)
    };
    let size = ui.painter().layout_no_wrap(
        size_text,
        egui::FontId::proportional(theme::text_size(ui, theme::CAPTION_SIZE)),
        colors.muted,
    );
    let height = tile_size + 2.0 * CHIP_MARGIN.y;
    let folder_width = height;
    let around_name =
        CHIP_MARGIN.x + tile_size + 2.0 * CHIP_GAP + size.size().x + CHIP_MARGIN.x + folder_width;
    // The row's whole width, so a chip that does not fit what is left of a
    // row goes to the next rather than shrink.
    let most = ui.max_rect().width().min(CHIP_MOST_WIDTH);
    let name = theme::truncated_galley(
        ui.painter(),
        &file.name,
        egui::FontId::proportional(theme::text_size(ui, theme::ROW_TEXT_SIZE)),
        colors.text,
        (most - around_name).max(tile_size),
    );
    let (rect, _) = ui.allocate_exact_size(
        egui::vec2(around_name + name.size().x, height),
        Sense::hover(),
    );
    let id = ui.id().with(("attachment", &file.id));
    let save_rect = rect.with_max_x(rect.right() - folder_width);
    let folder_rect = rect.with_min_x(save_rect.right());
    let save = ui.interact(save_rect, id.with("save"), Sense::click());
    let save_as = ui.interact(folder_rect, id.with("save as"), Sense::click());

    let painter = ui.painter();
    let radius = theme::WIDGET_CORNER_RADIUS;
    let enabled = ui.is_enabled();
    for (part, response, corners) in [
        (
            save_rect,
            &save,
            CornerRadius {
                nw: radius,
                sw: radius,
                ..CornerRadius::ZERO
            },
        ),
        (
            folder_rect,
            &save_as,
            CornerRadius {
                ne: radius,
                se: radius,
                ..CornerRadius::ZERO
            },
        ),
    ] {
        if enabled && response.hovered() {
            painter.rect_filled(part, corners, colors.row_hover);
        }
    }
    let border = if state.failed {
        colors.danger
    } else if enabled && (save.hovered() || save_as.hovered()) {
        colors.control_border
    } else {
        colors.border
    };
    painter.rect_stroke(
        rect,
        CornerRadius::same(radius),
        Stroke::new(1.0, border),
        egui::StrokeKind::Inside,
    );
    painter.vline(
        folder_rect.left(),
        rect.y_range().shrink(CHIP_MARGIN.y),
        Stroke::new(1.0, colors.border),
    );

    let tile = egui::Rect::from_min_size(
        egui::pos2(
            rect.left() + CHIP_MARGIN.x,
            rect.center().y - tile_size / 2.0,
        ),
        egui::Vec2::splat(tile_size),
    );
    painter.rect_filled(tile, CornerRadius::same(TILE_CORNER_RADIUS), kind.tile());
    egui::Image::new(kind.icon().source())
        .tint(kind.mark())
        .paint_at(
            ui,
            egui::Rect::from_center_size(tile.center(), tile.size() * MARK_SHARE),
        );
    let name_at = egui::pos2(
        tile.right() + CHIP_GAP,
        rect.center().y - name.size().y / 2.0,
    );
    let size_at = egui::pos2(
        name_at.x + name.size().x + CHIP_GAP,
        rect.center().y - size.size().y / 2.0,
    );
    let cut_short = name.elided;
    painter.galley(name_at, name, colors.text);
    painter.galley(size_at, size, colors.muted);
    let folder = if enabled && save_as.hovered() {
        colors.text
    } else {
        colors.muted
    };
    egui::Image::new(Icon::Folder.source())
        .tint(folder)
        .paint_at(
            ui,
            egui::Rect::from_center_size(folder_rect.center(), egui::Vec2::splat(theme::ICON_SIZE)),
        );

    save.widget_info(|| {
        WidgetInfo::labeled(
            WidgetType::Button,
            enabled,
            format!("Save {}, {}", file.name, size_label(file.size)),
        )
    });
    save_as.widget_info(|| {
        WidgetInfo::labeled(
            WidgetType::Button,
            enabled,
            format!("Save {} as…", file.name),
        )
    });
    let save = save.on_hover_text(if cut_short {
        format!("{}\nSave in Downloads", file.name)
    } else {
        "Save in Downloads".to_owned()
    });
    let save_as = save_as.on_hover_text("Save as…");
    if save.clicked() {
        messages.push(Message::SaveAttachment {
            message_id: message_id.to_owned(),
            attachment_id: file.id.clone(),
        });
    }
    if save_as.clicked() {
        messages.push(Message::SaveAttachmentAs {
            message_id: message_id.to_owned(),
            attachment_id: file.id.clone(),
            name: file.name.clone(),
        });
    }
}

/// What a file is, as its name's extension says, for its icon.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum FileKind {
    Pdf,
    Image,
    Archive,
    Text,
    Spreadsheet,
    Slides,
    Audio,
    Video,
    Other,
}

impl FileKind {
    #[cfg(test)]
    pub(super) const ALL: [Self; 9] = [
        Self::Pdf,
        Self::Image,
        Self::Archive,
        Self::Text,
        Self::Spreadsheet,
        Self::Slides,
        Self::Audio,
        Self::Video,
        Self::Other,
    ];

    /// The kind `name` says, in any case; one with no extension is `Other`.
    pub(super) fn of(name: &str) -> Self {
        let Some((_, extension)) = name.rsplit_once('.') else {
            return Self::Other;
        };
        match extension.to_ascii_lowercase().as_str() {
            "pdf" => Self::Pdf,
            "png" | "jpg" | "jpeg" | "gif" | "webp" | "heic" | "heif" | "avif" | "bmp" | "tif"
            | "tiff" | "svg" => Self::Image,
            "zip" | "rar" | "7z" | "tar" | "gz" | "tgz" | "bz2" | "xz" | "zst" => Self::Archive,
            "txt" | "md" | "rtf" | "doc" | "docx" | "odt" | "pages" => Self::Text,
            "xls" | "xlsx" | "ods" | "csv" | "tsv" | "numbers" => Self::Spreadsheet,
            "ppt" | "pptx" | "odp" | "key" => Self::Slides,
            "mp3" | "m4a" | "aac" | "wav" | "flac" | "ogg" | "oga" | "opus" => Self::Audio,
            "mp4" | "m4v" | "mov" | "avi" | "mkv" | "webm" => Self::Video,
            _ => Self::Other,
        }
    }

    fn icon(self) -> Icon {
        match self {
            Self::Pdf => Icon::FilePdf,
            Self::Image => Icon::FileImage,
            Self::Archive => Icon::FileArchive,
            Self::Text => Icon::FileText,
            Self::Spreadsheet => Icon::FileSpreadsheet,
            Self::Slides => Icon::FileSlides,
            Self::Audio => Icon::FileAudio,
            Self::Video => Icon::FileVideo,
            Self::Other => Icon::File,
        }
    }

    /// The color of the tile its mark is drawn on, the same in both themes.
    pub(super) fn tile(self) -> Color32 {
        match self {
            Self::Pdf => Color32::from_rgb(0xD9, 0x48, 0x2B),
            Self::Image => Color32::from_rgb(0xDD, 0xDE, 0xE4),
            Self::Archive => Color32::from_rgb(0x9C, 0x6B, 0x10),
            Self::Text => Color32::from_rgb(0x2F, 0x6B, 0xD6),
            Self::Spreadsheet => Color32::from_rgb(0x1E, 0x87, 0x4B),
            Self::Slides => Color32::from_rgb(0xCC, 0x5A, 0x22),
            Self::Audio => Color32::from_rgb(0xC2, 0x3A, 0x75),
            Self::Video => Color32::from_rgb(0x13, 0x7C, 0x8B),
            Self::Other => Color32::from_rgb(0x6B, 0x70, 0x83),
        }
    }

    /// The color of its mark: white, but dark on a picture's light tile.
    pub(super) fn mark(self) -> Color32 {
        match self {
            Self::Image => Color32::from_rgb(0x3A, 0x3C, 0x48),
            _ => Color32::WHITE,
        }
    }
}
