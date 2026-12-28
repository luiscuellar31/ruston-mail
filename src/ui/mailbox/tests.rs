//! Tests of the mailbox pane: folders, the conversation list, search and the undo notice.

use jiff::civil::date;
use jiff::tz::TimeZone;

use super::*;
use crate::mail::{ConversationDetail, ConversationPage, MailboxError, SummaryKind};
use crate::settings::Settings;
use crate::test_support::summary;
use crate::ui::test_support::{click_events, shape_text_rect, text_rect, visible_text_rect};

fn mailbox_frame(
    context: &egui::Context,
    app: &App,
    state: &mut UiState,
    size: egui::Vec2,
    input: egui::RawInput,
) -> (Vec<Message>, Vec<egui::epaint::ClippedShape>) {
    let mut messages = Vec::new();
    let output = context.run_ui(
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
            ..input
        },
        |root| show(root, app, state, &mut messages),
    );
    let shapes = output.shapes.clone();
    output.drop_without_applying_deltas();
    (messages, shapes)
}

#[test]
fn screen_readers_hear_the_search_field_by_its_name() {
    let (app, _) = App::boot(true, Settings::default());
    let context = egui::Context::default();
    theme::install(&context);
    context.enable_accesskit();
    let mut state = UiState::default();
    let output = context.run_ui(
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1100.0, 700.0),
            )),
            ..Default::default()
        },
        |root| show(root, &app, &mut state, &mut Vec::new()),
    );
    let names = widgets::text_field_names(&output);
    output.drop_without_applying_deltas();

    assert!(
        names.iter().any(|heard| heard == "Search mail"),
        "{names:?}"
    );
}

#[test]
fn search_stays_above_visible_conversations_in_wide_and_compact_mailboxes() {
    for (size, zoom) in [
        (egui::vec2(1500.0, 950.0), 1.0),
        (egui::vec2(469.0, 400.0), 1.75),
    ] {
        for query in ["", "p"] {
            let context = egui::Context::default();
            theme::install(&context);
            context.set_zoom_factor(zoom);
            let (mut app, _) = App::boot(true, Settings::default());
            let _ = app.update(Message::ConversationsLoaded(
                1,
                Ok(pagination_page(0, 50, 120)),
            ));
            let _ = app.update(Message::SearchChanged(query.into()));
            assert_eq!(app.mailbox().unwrap().visible_count(), 50);
            let mut state = UiState::default();
            let mut shapes = Vec::new();
            for _ in 0..3 {
                (_, shapes) = mailbox_frame(&context, &app, &mut state, size, Default::default());
            }
            let search = visible_text_rect(
                &shapes,
                if query.is_empty() {
                    "Search mail…"
                } else {
                    query
                },
            )
            .expect("search must be visible");
            let refresh = refresh_icon(&shapes);
            assert!(
                search.top() - refresh.bottom() < ROW_HEIGHT,
                "search consumed the pane height: {search:?} in {size:?}"
            );
            let first_row =
                visible_text_rect(&shapes, "p0").expect("loaded mail must be visible below search");
            assert!(first_row.top() > search.bottom());
            assert!(first_row.bottom() <= size.y);
            if !query.is_empty() {
                let clear = visible_text_rect(&shapes, "Clear").expect("Clear must remain visible");
                assert!(clear.center().y < first_row.top());
            }
            let position = first_row.center();
            let (messages, _) = mailbox_frame(
                &context,
                &app,
                &mut state,
                size,
                egui::RawInput {
                    events: click_events(position, egui::PointerButton::Primary),
                    ..Default::default()
                },
            );
            assert!(
                messages.iter().any(|message| {
                    matches!(message, Message::SelectConversation(id) if id == "p0")
                }),
                "visible mail must remain selectable"
            );
        }
    }
}

#[test]
fn typing_a_search_leaves_the_list_where_it_was() {
    for (size, zoom) in [
        (egui::vec2(1100.0, 700.0), 1.0),
        (egui::vec2(469.0, 400.0), 1.75),
    ] {
        let drawn = |query: &str| {
            let context = egui::Context::default();
            theme::install(&context);
            context.set_zoom_factor(zoom);
            let (mut app, _) = App::boot(true, Settings::default());
            let _ = app.update(Message::ConversationsLoaded(
                1,
                Ok(pagination_page(0, 50, 120)),
            ));
            let _ = app.update(Message::SearchChanged(query.into()));
            let mut state = UiState::default();
            let mut shapes = Vec::new();
            for _ in 0..3 {
                (_, shapes) = mailbox_frame(&context, &app, &mut state, size, Default::default());
            }
            shapes
        };

        let first_row = |shapes: &[egui::epaint::ClippedShape]| {
            visible_text_rect(shapes, "p0")
                .expect("the first row is in view")
                .top()
        };
        let searching = drawn("p");
        assert_eq!(first_row(&drawn("")), first_row(&searching), "at {size:?}");
        if zoom == 1.0 {
            let scope = search_scope_label(None, false, 50);
            let whole = searching.iter().any(|clipped| {
                matches!(&clipped.shape, egui::Shape::Text(text)
                    if text.galley.text() == scope && !text.galley.elided)
            });
            assert!(
                whole,
                "the scope fits its line beside a list of the usual width"
            );
        }
    }
}

#[test]
fn while_signing_out_the_sidebar_says_so_and_cannot_sign_out_again() {
    let context = egui::Context::default();
    theme::install(&context);
    let (mut app, _) = App::boot(true, Settings::default());
    app.set_auth_state(AuthState::SigningOut);
    let mut state = UiState::default();
    let mut messages = Vec::new();
    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1500.0, 950.0));

    let mut label = None;
    for _ in 0..3 {
        let output = context.run_ui(
            egui::RawInput {
                screen_rect: Some(screen),
                ..Default::default()
            },
            |root| show(root, &app, &mut state, &mut messages),
        );
        label = visible_text_rect(&output.shapes, "Signing out…");
        output.drop_without_applying_deltas();
    }
    let position = label.expect("the sidebar says it is signing out").center();
    context
        .run_ui(
            egui::RawInput {
                screen_rect: Some(screen),
                events: click_events(position, egui::PointerButton::Primary),
                ..Default::default()
            },
            |root| show(root, &app, &mut state, &mut messages),
        )
        .drop_without_applying_deltas();

    assert!(
        !messages
            .iter()
            .any(|message| matches!(message, Message::Logout)),
        "a sign-out under way must not start another"
    );
}

/// Whether a chevron is drawn on `text`'s line, right after it.
fn chevron_after(shapes: &[egui::epaint::ClippedShape], text: egui::Rect) -> bool {
    shapes.iter().any(|clipped| match &clipped.shape {
        egui::Shape::Path(path) => {
            path.points.len() == 3
                && path.points.iter().all(|point| {
                    point.x > text.right()
                        && point.x < text.right() + 24.0
                        && text.y_range().contains(point.y)
                })
        }
        _ => false,
    })
}

#[test]
fn the_address_opens_the_accounts_to_switch_to_or_add() {
    let context = egui::Context::default();
    theme::install(&context);
    let app = App::signed_in_to(&["alex@proton.me", "sam@proton.me"]);
    let mut state = UiState::default();
    let mut frame = |events: Vec<egui::Event>| {
        mailbox_frame(
            &context,
            &app,
            &mut state,
            egui::vec2(1100.0, 700.0),
            egui::RawInput {
                events,
                ..Default::default()
            },
        )
    };
    let click = |pos| click_events(pos, egui::PointerButton::Primary);

    // The sidebar settles over a few frames, as the others' tests wait for.
    let _ = frame(Vec::new());
    let _ = frame(Vec::new());
    let (_, shapes) = frame(Vec::new());
    let open = visible_text_rect(&shapes, "sam@proton.me").expect("the open account");
    assert!(visible_text_rect(&shapes, "alex@proton.me").is_none());
    // egui's fonts have no chevron glyph, so one is painted after it.
    assert!(
        chevron_after(&shapes, open),
        "the address shows it opens a menu"
    );
    let _ = frame(click(open.center()));
    let (_, shapes) = frame(Vec::new());
    assert!(visible_text_rect(&shapes, "Add account").is_some());
    let other = visible_text_rect(&shapes, "alex@proton.me").expect("the other account");
    let (asked, _) = frame(click(other.center()));
    assert!(
        asked.iter().any(|message| matches!(
            message,
            Message::SwitchAccount(profile) if profile == "ruston"
        )),
        "choosing the other account switches to it"
    );
}

#[test]
fn folders_scroll_independently_while_account_actions_remain_accessible() {
    let context = egui::Context::default();
    theme::install(&context);
    let (mut app, _) = App::boot(true, Settings::default());
    let _ = app.update(Message::FoldersLoaded(
        1,
        Ok(crate::mail::OwnPlaces {
            folders: (0..30)
                .map(|n| Folder::label(format!("label-{n}"), format!("Label {n}")))
                .collect(),
            ..Default::default()
        }),
    ));
    let size = egui::vec2(410.0, 240.0);
    let mut scroll_id = egui::Id::NULL;
    let mut messages = Vec::new();
    for _ in 0..2 {
        context
            .run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
                    ..Default::default()
                },
                |root| {
                    egui::CentralPanel::default().show(root, |ui| {
                        let scroll = sidebar(
                            ui,
                            &app,
                            app.mailbox().unwrap(),
                            SidebarPlace::Column,
                            &mut messages,
                        );
                        scroll_id = scroll.id;
                        assert!(scroll.content_size.y > scroll.inner_rect.height());
                        assert!(scroll.content_size.x <= scroll.inner_rect.width() + 1.0);
                    });
                },
            )
            .drop_without_applying_deltas();
    }
    scrolled_to(100_000.0).store(&context, scroll_id);
    let mut button = None;
    let mut exit_button = None;
    for _ in 0..3 {
        let output = context.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
                ..Default::default()
            },
            |root| {
                egui::CentralPanel::default().show(root, |ui| {
                    sidebar(
                        ui,
                        &app,
                        app.mailbox().unwrap(),
                        SidebarPlace::Column,
                        &mut messages,
                    );
                });
            },
        );
        button = visible_text_rect(&output.shapes, "Settings");
        exit_button = visible_text_rect(&output.shapes, "Exit demo");
        output.drop_without_applying_deltas();
    }
    assert!(
        exit_button.is_some(),
        "sign-out must be reachable after scrolling settles"
    );
    let position = button
        .expect("Settings must be reachable at the end of the sidebar")
        .center();
    context
        .run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
                events: click_events(position, egui::PointerButton::Primary),
                ..Default::default()
            },
            |root| {
                egui::CentralPanel::default().show(root, |ui| {
                    sidebar(
                        ui,
                        &app,
                        app.mailbox().unwrap(),
                        SidebarPlace::Column,
                        &mut messages,
                    );
                });
            },
        )
        .drop_without_applying_deltas();
    assert!(
        messages
            .iter()
            .any(|message| matches!(message, Message::ShowSettings(true)))
    );
}

#[test]
fn an_account_block_that_cannot_fit_stops_asking_for_frames() {
    use std::time::Duration;

    let context = egui::Context::default();
    theme::install(&context);
    let (app, _) = App::boot(true, Settings::default());
    // Lower than the account block, as a short window at a large zoom is.
    let size = egui::vec2(410.0, 60.0);
    let mut delays = Vec::new();
    for second in 0..5 {
        let output = context.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
                // Time goes on, so the scroll bar's fade finishes.
                time: Some(f64::from(second)),
                ..Default::default()
            },
            |root| {
                egui::CentralPanel::default().show(root, |ui| {
                    sidebar(
                        ui,
                        &app,
                        app.mailbox().unwrap(),
                        SidebarPlace::Column,
                        &mut Vec::new(),
                    );
                });
            },
        );
        delays.push(output.viewport_output[&egui::ViewportId::ROOT].repaint_delay);
        output.drop_without_applying_deltas();
    }
    // The first frames measure the block; once its height holds, nothing
    // is left to draw again.
    assert_eq!(delays.last(), Some(&Duration::MAX), "{delays:?}");
}

#[test]
fn the_accounts_own_folders_and_labels_come_under_headings() {
    let context = egui::Context::default();
    theme::install(&context);
    let draw = |places: Vec<Folder>| {
        let (mut app, _) = App::boot(true, Settings::default());
        let _ = app.update(Message::FoldersLoaded(
            1,
            Ok(crate::mail::OwnPlaces {
                folders: places,
                ..Default::default()
            }),
        ));
        let output = context.run_ui(egui::RawInput::default(), |root| {
            egui::CentralPanel::default().show(root, |ui| {
                sidebar_content(
                    ui,
                    &app,
                    app.mailbox().unwrap(),
                    SidebarPlace::Column,
                    &mut Vec::new(),
                );
            });
        });
        let shapes = output.shapes.clone();
        output.drop_without_applying_deltas();
        shapes
    };

    let shapes = draw(vec![
        Folder::custom("f1", "Invoices"),
        Folder::label("l1", "Travel"),
    ]);
    let order =
        ["Trash", "FOLDERS", "Invoices", "LABELS", "Travel"].map(|text| text_rect(&shapes, text));
    for pair in order.windows(2) {
        assert!(pair[0].bottom() <= pair[1].top(), "{order:?}");
    }

    // Without any, each heading stays, for its button to make the first.
    let shapes = draw(Vec::new());
    assert!(visible_text_rect(&shapes, "FOLDERS").is_some());
    assert!(visible_text_rect(&shapes, "LABELS").is_some());
}

#[test]
fn the_folders_heading_ends_in_the_button_that_makes_one() {
    let context = egui::Context::default();
    theme::install(&context);
    context.enable_accesskit();
    let (mut app, _) = App::boot(true, Settings::default());
    let _ = app.update(Message::FoldersLoaded(
        1,
        Ok(crate::mail::demo::own_places()),
    ));
    let mut state = UiState::default();
    // Tall enough to show the account's folders without scrolling, with
    // larger text too.
    let size = egui::vec2(1100.0, 1000.0);
    for scale in [1.0, 1.5] {
        theme::set_text_scale(&context, scale);
        accessible_frame(&context, &app, &mut state, size, None);
        let (_, buttons) = accessible_frame(&context, &app, &mut state, size, None);
        let place = |name: &str| {
            buttons
                .iter()
                .find(|(label, ..)| label == name)
                .map(|&(_, rect, _)| rect)
                .unwrap_or_else(|| panic!("no button named {name}: {buttons:?}"))
        };
        // Between the last of Proton's folders and the first of the
        // account's, touching neither.
        let (trash, new, receipts) = (place("Trash"), place("New folder"), place("Receipts"));
        assert!(
            trash.bottom() <= new.top() && new.bottom() <= receipts.top(),
            "at {scale}: {trash:?} {new:?} {receipts:?}"
        );
        // Under the button that folds the sidebar, both ending where the
        // places do.
        let fold = place("Hide sidebar");
        assert_eq!(
            (new.left(), new.right()),
            (fold.left(), fold.right()),
            "at {scale}"
        );
        assert_eq!(new.right(), receipts.right(), "at {scale}");

        let (messages, _) = accessible_frame(&context, &app, &mut state, size, Some(new.center()));
        assert!(
            matches!(
                messages.as_slice(),
                [Message::NewFolder(NewFolderFor::Itself)]
            ),
            "at {scale}: the button did not ask for a folder"
        );

        // The labels' heading ends in its own, between the last folder and
        // the first label, under the folders'.
        let (label, work) = (place("New label"), place("Work"));
        assert!(
            receipts.bottom() <= label.top() && label.bottom() <= work.top(),
            "at {scale}: {receipts:?} {label:?} {work:?}"
        );
        assert_eq!(
            (label.left(), label.right()),
            (new.left(), new.right()),
            "at {scale}"
        );
        let (messages, _) =
            accessible_frame(&context, &app, &mut state, size, Some(label.center()));
        assert!(
            matches!(messages.as_slice(), [Message::NewLabel]),
            "at {scale}: the button did not ask for a label"
        );
    }
}

/// A frame of the dialog that names `app`'s new folder after `events`: what
/// it asks for, and what it draws. A dialog is measured on its first frame
/// and shown on the next.
fn new_folder_frame(
    context: &egui::Context,
    app: &App,
    events: Vec<egui::Event>,
) -> (Vec<Message>, Vec<egui::epaint::ClippedShape>) {
    let mut messages = Vec::new();
    let output = context.run_ui(
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(700.0, 500.0),
            )),
            events,
            ..Default::default()
        },
        |ui| place_dialog(ui.ctx(), app.place_dialog().unwrap(), &mut messages),
    );
    let shapes = output.shapes.clone();
    output.drop_without_applying_deltas();
    (messages, shapes)
}

#[test]
fn a_new_folder_is_named_and_made_from_the_keyboard() {
    let context = egui::Context::default();
    theme::install(&context);
    let (mut app, _) = App::boot(true, Settings::default());
    let _ = app.update(Message::NewFolder(NewFolderFor::Itself));
    let key = |key| egui::Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::default(),
    };

    // It opens with the field ready, and what is typed goes into the name.
    new_folder_frame(&context, &app, Vec::new());
    let (messages, _) = new_folder_frame(&context, &app, vec![egui::Event::Text("Taxes".into())]);
    assert!(
        matches!(messages.as_slice(), [Message::PlaceName(name)] if name == "Taxes"),
        "the field did not take the name"
    );
    for message in messages {
        let _ = app.update(message);
    }

    // Enter makes it.
    let (messages, _) = new_folder_frame(&context, &app, vec![key(egui::Key::Enter)]);
    assert!(matches!(messages.as_slice(), [Message::ConfirmPlace]));

    // Escape gives it up.
    let (messages, _) = new_folder_frame(&context, &app, vec![key(egui::Key::Escape)]);
    assert!(
        messages
            .iter()
            .any(|message| matches!(message, Message::CancelPlace)),
        "Escape did not give the folder up"
    );
}

#[test]
fn a_new_folder_says_what_it_is_for_and_why_it_was_not_made() {
    let context = egui::Context::default();
    theme::install(&context);
    let (mut app, _) = App::boot(true, Settings::default());
    let _ = app.update(Message::ConversationsLoaded(
        1,
        Ok(pagination_page(0, 3, 3)),
    ));

    let _ = app.update(Message::NewFolder(NewFolderFor::Itself));
    new_folder_frame(&context, &app, Vec::new());
    let (_, shapes) = new_folder_frame(&context, &app, Vec::new());
    assert!(visible_text_rect(&shapes, "New folder").is_some());
    assert!(visible_text_rect(&shapes, "Create").is_some());

    // A name already taken, as the demo's own folder's is.
    let _ = app.update(Message::PlaceName("Receipts".into()));
    let _ = app.update(Message::ConfirmPlace);
    new_folder_frame(&context, &app, Vec::new());
    let (_, shapes) = new_folder_frame(&context, &app, Vec::new());
    assert!(
        visible_text_rect(&shapes, "A label or folder with this name already exists").is_some(),
        "the reason is not told"
    );
    let _ = app.update(Message::CancelPlace);

    // Made for a row, it says the row goes there.
    let row = app.mailbox().unwrap().conversations()[0].id.clone();
    let _ = app.update(Message::NewFolder(NewFolderFor::Row(row)));
    new_folder_frame(&context, &app, Vec::new());
    let (_, shapes) = new_folder_frame(&context, &app, Vec::new());
    assert!(visible_text_rect(&shapes, "Move to a new folder").is_some());
    assert!(visible_text_rect(&shapes, "Create and move").is_some());
}

/// A frame of `app`'s dialog of a folder or a label after `events`: what it
/// asks for, and the name, place and choice of each color it offers.
fn place_colors_frame(
    context: &egui::Context,
    app: &App,
    events: Vec<egui::Event>,
) -> (Vec<Message>, Vec<(String, egui::Rect, bool)>) {
    let mut messages = Vec::new();
    let output = context.run_ui(
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(700.0, 500.0),
            )),
            events,
            ..Default::default()
        },
        |ui| place_dialog(ui.ctx(), app.place_dialog().unwrap(), &mut messages),
    );
    let mut colors: Vec<(String, egui::Rect, bool)> = output
        .platform_output
        .accesskit_update
        .iter()
        .flat_map(|update| &update.nodes)
        .filter(|(_, node)| node.role() == egui::accesskit::Role::RadioButton)
        .filter_map(|(_, node)| {
            let bounds = node.bounds()?;
            let rect = egui::Rect::from_min_max(
                egui::pos2(bounds.x0 as f32, bounds.y0 as f32),
                egui::pos2(bounds.x1 as f32, bounds.y1 as f32),
            );
            let chosen = node.toggled() == Some(egui::accesskit::Toggled::True);
            Some((node.label()?.to_owned(), rect, chosen))
        })
        .collect();
    output.drop_without_applying_deltas();
    // As they are read: a row at a time, from its left.
    colors.sort_by(|(_, a, _), (_, b, _)| {
        (a.top(), a.left())
            .partial_cmp(&(b.top(), b.left()))
            .unwrap()
    });
    (messages, colors)
}

#[test]
fn a_label_is_named_and_given_one_of_the_colors_proton_takes() {
    let context = egui::Context::default();
    theme::install(&context);
    context.enable_accesskit();
    let (mut app, _) = App::boot(true, Settings::default());
    let _ = app.update(Message::NewLabel);
    new_folder_frame(&context, &app, Vec::new());
    let (_, shapes) = new_folder_frame(&context, &app, Vec::new());
    assert!(visible_text_rect(&shapes, "New label").is_some());

    // Every color by its name, in two rows of ten, the first one chosen.
    let (_, colors) = place_colors_frame(&context, &app, Vec::new());
    let names: Vec<&str> = colors.iter().map(|(name, ..)| name.as_str()).collect();
    let all: Vec<&str> = LABEL_COLORS.iter().map(|(_, name)| *name).collect();
    assert_eq!(names, all);
    let chosen: Vec<&str> = colors
        .iter()
        .filter(|(.., chosen)| *chosen)
        .map(|(name, ..)| name.as_str())
        .collect();
    assert_eq!(chosen, ["Purple"]);
    let (first, second) = colors.split_at(10);
    for row in [first, second] {
        assert!(
            row.iter().all(|(_, dot, _)| dot.top() == row[0].1.top()),
            "{row:?}"
        );
    }
    assert!(first[0].1.bottom() <= second[0].1.top());
    assert_eq!(first[0].1.left(), second[0].1.left(), "dark under light");

    // A click chooses another, which the next frame shows chosen.
    let teal = colors.iter().find(|(name, ..)| name == "Teal").unwrap().1;
    let click = click_events(teal.center(), egui::PointerButton::Primary);
    let (messages, _) = place_colors_frame(&context, &app, click);
    let [Message::PlaceColor(color)] = messages.as_slice() else {
        panic!("the color was not chosen");
    };
    assert_eq!(*color, LABEL_COLORS[7].0);
    let _ = app.update(Message::PlaceColor(*color));
    place_colors_frame(&context, &app, Vec::new());
    let (_, colors) = place_colors_frame(&context, &app, Vec::new());
    let chosen: Vec<_> = colors.iter().filter(|(.., chosen)| *chosen).collect();
    assert!(
        matches!(chosen.as_slice(), [(name, ..)] if name == "Teal"),
        "{chosen:?}"
    );

    // A folder is asked for no color.
    let _ = app.update(Message::CancelPlace);
    let _ = app.update(Message::NewFolder(NewFolderFor::Itself));
    place_colors_frame(&context, &app, Vec::new());
    let (_, colors) = place_colors_frame(&context, &app, Vec::new());
    assert!(colors.is_empty(), "{colors:?}");
}

#[test]
fn deleting_a_folder_says_what_goes_with_it_and_waits_for_a_click() {
    let context = egui::Context::default();
    theme::install(&context);
    let (mut app, _) = App::boot(true, Settings::default());
    let _ = app.update(Message::FoldersLoaded(
        1,
        Ok(crate::mail::demo::own_places()),
    ));
    let receipts = app.folders()[0].clone();
    let _ = app.update(Message::NewFolderInside(receipts.clone()));
    let _ = app.update(Message::PlaceName("2026".into()));
    let _ = app.update(Message::ConfirmPlace);

    let _ = app.update(Message::DeletePlace(receipts));
    new_folder_frame(&context, &app, Vec::new());
    let (_, shapes) = new_folder_frame(&context, &app, Vec::new());
    assert!(visible_text_rect(&shapes, "Delete Receipts?").is_some());
    let detail = format!("{FOLDER_DELETION} The folder inside it is deleted with it.");
    assert!(
        visible_text_rect(&shapes, &detail).is_some(),
        "it does not say what goes with the folder"
    );

    // Enter deletes nothing: only its button does.
    let enter = egui::Event::Key {
        key: egui::Key::Enter,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::default(),
    };
    let (messages, shapes) = new_folder_frame(&context, &app, vec![enter]);
    assert!(messages.is_empty(), "Enter asked for something");
    let delete = visible_text_rect(&shapes, "Delete").expect("the button that deletes");
    let click = click_events(delete.center(), egui::PointerButton::Primary);
    let (messages, _) = new_folder_frame(&context, &app, click);
    assert!(matches!(messages.as_slice(), [Message::ConfirmPlace]));

    // A label says what happens to the mail that carries it.
    let _ = app.update(Message::CancelPlace);
    let work = app
        .folders()
        .iter()
        .find(|place| place.name() == "Work")
        .cloned()
        .unwrap();
    let _ = app.update(Message::DeletePlace(work));
    new_folder_frame(&context, &app, Vec::new());
    let (_, shapes) = new_folder_frame(&context, &app, Vec::new());
    assert!(visible_text_rect(&shapes, "Delete Work?").is_some());
    assert!(visible_text_rect(&shapes, &deletion_detail(false, 0)).is_some());
}

/// A frame of the menu of `place` after `events`: what it asks for, and
/// what it draws.
fn place_menu_frame(
    context: &egui::Context,
    app: &App,
    place: &Folder,
    events: Vec<egui::Event>,
) -> (Vec<Message>, Vec<egui::epaint::ClippedShape>) {
    let mut messages = Vec::new();
    let output = context.run_ui(
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(400.0, 300.0),
            )),
            events,
            ..Default::default()
        },
        |ui| place_menu(ui, app, place, &mut messages),
    );
    let shapes = output.shapes.clone();
    output.drop_without_applying_deltas();
    (messages, shapes)
}

#[test]
fn a_place_of_the_accounts_own_offers_what_can_be_done_with_it() {
    let context = egui::Context::default();
    theme::install(&context);
    let (mut app, _) = App::boot(true, Settings::default());
    let (receipts, deep, work) = (
        Folder::custom("f1", "Receipts"),
        Folder::custom("f3", "March"),
        Folder::label("l1", "Work"),
    );
    let looks = [(
        "f3".to_owned(),
        PlaceLook {
            depth: 2,
            color: None,
        },
    )]
    .into();
    let _ = app.update(Message::FoldersLoaded(
        1,
        Ok(crate::mail::OwnPlaces {
            folders: vec![receipts.clone(), deep.clone(), work.clone()],
            looks,
        }),
    ));
    let offered = |app: &App, place: &Folder| {
        let (_, shapes) = place_menu_frame(&context, app, place, Vec::new());
        ["New folder inside…", "Rename…", "Edit…", "Delete…"]
            .into_iter()
            .filter(|text| visible_text_rect(&shapes, text).is_some())
            .collect::<Vec<_>>()
    };
    assert_eq!(
        offered(&app, &receipts),
        ["New folder inside…", "Rename…", "Delete…"]
    );
    // Proton takes no folder inside one of the third level, nor in a label.
    assert_eq!(offered(&app, &deep), ["Rename…", "Delete…"]);
    assert_eq!(offered(&app, &work), ["Edit…", "Delete…"]);

    // Each asks for what it says, of that place.
    let (_, shapes) = place_menu_frame(&context, &app, &receipts, Vec::new());
    let asked = |text: &str| {
        let item = visible_text_rect(&shapes, text).unwrap();
        let click = click_events(item.center(), egui::PointerButton::Primary);
        place_menu_frame(&context, &app, &receipts, click).0
    };
    assert!(matches!(
        asked("New folder inside…").as_slice(),
        [Message::NewFolderInside(place)] if *place == receipts
    ));
    assert!(matches!(
        asked("Rename…").as_slice(),
        [Message::EditPlace(place)] if *place == receipts
    ));
    assert!(matches!(
        asked("Delete…").as_slice(),
        [Message::DeletePlace(place)] if *place == receipts
    ));
}

#[test]
fn the_list_of_an_own_place_carries_the_button_of_its_menu() {
    let context = egui::Context::default();
    theme::install(&context);
    context.enable_accesskit();
    let (mut app, _) = App::boot(true, Settings::default());
    let _ = app.update(Message::FoldersLoaded(
        1,
        Ok(crate::mail::demo::own_places()),
    ));
    let mut state = UiState::default();
    let size = egui::vec2(1100.0, 1000.0);
    let mut named = |app: &App| {
        accessible_frame(&context, app, &mut state, size, None);
        let (_, buttons) = accessible_frame(&context, app, &mut state, size, None);
        let place = |name: &str| {
            buttons
                .iter()
                .find(|(label, ..)| label == name)
                .map(|&(_, rect, _)| rect)
        };
        (
            place("Folder options"),
            place("Label options"),
            place("Refresh"),
        )
    };

    // Proton's own folders have nothing to rename or delete.
    let (folder, label, _) = named(&app);
    assert_eq!((folder, label), (None, None));

    let receipts = app.folders()[0].clone();
    let _ = app.update(Message::SelectFolder(receipts));
    let (folder, label, refresh) = named(&app);
    let (folder, refresh) = (folder.expect("the folder's button"), refresh.unwrap());
    assert_eq!(label, None);
    // Beside Refresh, on its line, without touching it.
    assert!(folder.right() <= refresh.left(), "{folder:?} {refresh:?}");
    assert_eq!(folder.center().y, refresh.center().y);

    let work = app.folders()[1].clone();
    let _ = app.update(Message::SelectFolder(work));
    let (folder, label, _) = named(&app);
    assert!(folder.is_none() && label.is_some());
}

#[test]
fn labels_of_this_device_come_under_a_heading_of_their_own_with_its_button() {
    let context = egui::Context::default();
    theme::install(&context);
    context.enable_accesskit();
    let (mut app, _) = App::boot(true, Settings::default());
    let _ = app.update(Message::FoldersLoaded(
        1,
        Ok(crate::mail::demo::own_places()),
    ));
    let mut state = UiState::default();
    let size = egui::vec2(1100.0, 1000.0);
    let named = |buttons: &[(String, egui::Rect, bool)], name: &str| {
        buttons
            .iter()
            .find(|(label, ..)| label == name)
            .unwrap_or_else(|| panic!("no {name}"))
            .1
    };

    // Without any, the heading stays, for its button to make the first.
    accessible_frame(&context, &app, &mut state, size, None);
    let (_, buttons) = accessible_frame(&context, &app, &mut state, size, None);
    let new = named(&buttons, "New label on this device");
    assert!(named(&buttons, "Travel").bottom() <= new.top());
    assert_eq!(new.right(), named(&buttons, "New label").right());
    let (messages, _) = accessible_frame(&context, &app, &mut state, size, Some(new.center()));
    assert!(
        matches!(messages.as_slice(), [Message::NewLocalLabel]),
        "the button did not ask for a label of this device"
    );

    for message in [
        Message::NewLocalLabel,
        Message::PlaceName("Bills".into()),
        Message::ConfirmPlace,
    ] {
        let _ = app.update(message);
    }
    accessible_frame(&context, &app, &mut state, size, None);
    let (_, buttons) = accessible_frame(&context, &app, &mut state, size, None);
    let bills = named(&buttons, "Bills");
    assert!(named(&buttons, "New label on this device").bottom() <= bills.top());
    let (messages, _) = accessible_frame(&context, &app, &mut state, size, Some(bills.center()));
    assert!(
        matches!(messages.as_slice(), [Message::SelectFolder(label)] if label.is_local()),
        "the label did not open"
    );
}

#[test]
fn a_label_of_this_device_says_in_its_dialog_where_it_is_kept() {
    let context = egui::Context::default();
    theme::install(&context);
    context.enable_accesskit();
    let (mut app, _) = App::boot(true, Settings::default());
    let _ = app.update(Message::NewLocalLabel);
    new_folder_frame(&context, &app, Vec::new());
    let (_, shapes) = new_folder_frame(&context, &app, Vec::new());
    assert!(visible_text_rect(&shapes, "New label on this device").is_some());
    assert!(visible_text_rect(&shapes, LOCAL_LABEL_NOTE).is_some());
    let (_, colors) = place_colors_frame(&context, &app, Vec::new());
    assert_eq!(colors.len(), LABEL_COLORS.len());

    // One of Proton's says no such thing.
    let _ = app.update(Message::CancelPlace);
    let _ = app.update(Message::NewLabel);
    new_folder_frame(&context, &app, Vec::new());
    let (_, shapes) = new_folder_frame(&context, &app, Vec::new());
    assert!(visible_text_rect(&shapes, "New label").is_some());
    assert!(visible_text_rect(&shapes, LOCAL_LABEL_NOTE).is_none());
}

#[test]
fn a_row_carries_the_labels_of_this_device_given_to_its_conversation() {
    let (mut app, _) = App::boot(true, Settings::default());
    let page = crate::mail::demo::DemoMailbox::new().list_conversations(
        &Folder::INBOX,
        0,
        50,
        crate::mail::demo::now(),
    );
    let _ = app.update(Message::ConversationsLoaded(1, page));
    for message in [
        Message::NewLocalLabel,
        Message::PlaceName("Bills".into()),
        Message::ConfirmPlace,
    ] {
        let _ = app.update(message);
    }
    let bills = app.folders().last().cloned().expect("the label made");
    let rows = app.mailbox().unwrap().conversations().to_vec();
    let given = crate::mail::MailAction::SetLabel {
        label: bills.clone(),
        on: true,
    };
    let _ = app.update(Message::ApplyRowAction(rows[1].id.clone(), given));

    let labels = row_labels(&app);
    assert!(labels.iter().any(|label| label.name == "Bills"));
    let mailbox = app.mailbox().unwrap();
    let marked = with_local_labels(mailbox, &rows[1], &labels);
    assert_eq!(
        marked.labels.last().map(String::as_str),
        bills.custom_id(),
        "its marks and its menu read the label"
    );
    // Any other row is read as it came.
    let plain = with_local_labels(mailbox, &rows[0], &labels);
    assert!(matches!(plain, std::borrow::Cow::Borrowed(_)));
}

#[test]
fn compact_navigation_and_settings_fit_both_themes_at_high_zoom() {
    for appearance in [
        crate::settings::Appearance::Dark,
        crate::settings::Appearance::Light,
    ] {
        for zoom in [1.5, 1.75, 2.0] {
            let context = egui::Context::default();
            theme::install(&context);
            theme::apply(&context, appearance);
            let mut preferences = Settings::default();
            preferences.zoom = zoom;
            preferences.appearance = appearance;
            let (mut app, _) = App::boot(true, preferences);
            let _ = app.update(Message::SearchChanged("needle".into()));
            context
                .run_ui(
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            egui::vec2(820.0, 480.0),
                        )),
                        ..Default::default()
                    },
                    |_| {},
                )
                .drop_without_applying_deltas();
            context.set_zoom_factor(zoom);
            let size = egui::vec2(820.0, 480.0) / zoom;
            let window = egui::Rect::from_min_size(egui::Pos2::ZERO, size);
            let mut state = UiState::default();
            for view in [CompactView::Mail, CompactView::Folders] {
                state.compact_view = view;
                for frame in 0..3 {
                    let (messages, shapes) =
                        mailbox_frame(&context, &app, &mut state, size, Default::default());
                    assert!(
                        !messages
                            .iter()
                            .any(|message| matches!(message, Message::PanelsResized(_)))
                    );
                    if frame < 2 {
                        continue; // Let egui settle the measured bottom panel height.
                    }
                    for label in ["Folders", "Mail", "Reader"] {
                        assert!(
                            window.contains_rect(
                                visible_text_rect(&shapes, label).unwrap_or_else(|| panic!(
                                    "{label} not visible at zoom {zoom}"
                                ))
                            ),
                            "{label} clipped at zoom {zoom}"
                        );
                    }
                    if view == CompactView::Folders {
                        for label in ["Settings", "Exit demo"] {
                            assert!(
                                window.contains_rect(
                                    visible_text_rect(&shapes, label).unwrap_or_else(|| panic!(
                                        "{label} not visible at zoom {zoom}"
                                    ))
                                ),
                                "{label} clipped at zoom {zoom}"
                            );
                        }
                    } else {
                        assert!(
                            window.contains_rect(
                                visible_text_rect(&shapes, "Clear")
                                    .expect("search clear action must fit in the compact pane")
                            )
                        );
                    }
                    assert!(
                        !messages
                            .iter()
                            .any(|message| matches!(message, Message::PanelsResized(_)))
                    );
                }
            }
            let _ = app.update(Message::ShowSettings(true));
            for _ in 0..3 {
                let (_, shapes) =
                    mailbox_frame(&context, &app, &mut state, size, Default::default());
                assert!(
                    window.contains_rect(visible_text_rect(&shapes, "Back to mail").unwrap()),
                    "Back to mail clipped at zoom {zoom}"
                );
            }
        }
    }
}

#[test]
fn switching_between_compact_and_columns_keeps_the_list_offset_and_split_ratios() {
    let context = egui::Context::default();
    theme::install(&context);
    let (mut app, _) = App::boot(true, Settings::default());
    let _ = app.update(Message::ConversationsLoaded(
        1,
        Ok(pagination_page(0, 50, 120)),
    ));
    let mut state = UiState::default();
    let wide = egui::vec2(1100.0, 700.0);
    for _ in 0..3 {
        mailbox_frame(&context, &app, &mut state, wide, Default::default());
    }
    set_list_offset(&context, &state, 500.0);
    mailbox_frame(&context, &app, &mut state, wide, Default::default());
    let before = state.conversation_scroll.as_ref().unwrap();
    let (scroll_id, offset) = (before.scroll_id, before.offset);
    let ratios = app.panels();
    let sidebar_before =
        egui::containers::panel::PanelState::load(&context, panel_id(SIDEBAR_PANEL_ID))
            .unwrap()
            .outer_rect
            .width();
    for size in [egui::vec2(410.0, 240.0), wide] {
        for _ in 0..3 {
            mailbox_frame(&context, &app, &mut state, size, Default::default());
            let after = state.conversation_scroll.as_ref().unwrap();
            assert_eq!(after.scroll_id, scroll_id);
            assert_eq!(after.offset, offset);
            assert_eq!(app.panels(), ratios);
        }
    }
    let sidebar_after =
        egui::containers::panel::PanelState::load(&context, panel_id(SIDEBAR_PANEL_ID))
            .unwrap()
            .outer_rect
            .width();
    assert_eq!(sidebar_before, sidebar_after);
}

#[test]
fn an_empty_reader_gives_way_to_the_list_in_a_narrow_window() {
    let context = egui::Context::default();
    theme::install(&context);
    // The demo has none of these rows to mark as read.
    let mut settings = Settings::default();
    settings.mark_read_on_open = false;
    let (mut app, _) = App::boot(true, settings);
    let _ = app.update(Message::ConversationsLoaded(
        1,
        Ok(pagination_page(0, 50, 120)),
    ));
    let mut state = UiState::default();
    // The list's width after a few frames, with the resizes they ask for
    // applied, as the window does.
    let mut list = |app: &mut App, width: f32| {
        for _ in 0..4 {
            let size = egui::vec2(width, 700.0);
            let (messages, _) = mailbox_frame(&context, app, &mut state, size, Default::default());
            for message in messages {
                if matches!(message, Message::PanelsResized(_)) {
                    let _ = app.update(message);
                }
            }
        }
        egui::containers::panel::PanelState::load(&context, panel_id(CONVERSATION_PANEL_ID))
            .expect("the list is drawn")
            .size()
            .x
    };

    let wide = list(&mut app, 1100.0);
    assert_eq!(
        list(&mut app, 860.0),
        wide,
        "nothing is open, so the list keeps its width"
    );
    let _ = app.update(Message::SelectConversation("p0".into()));
    let beside_mail = list(&mut app, 860.0);
    assert!(
        beside_mail < wide - 50.0,
        "the reader needs its room: {beside_mail}"
    );
    let _ = app.update(Message::SelectFolder(Folder::System(MailFolder::Archive)));
    assert_eq!(
        list(&mut app, 860.0),
        wide,
        "the list goes back to its width"
    );
}

#[test]
fn folding_the_sidebar_gives_its_room_to_the_reader_and_unfolding_takes_it_back() {
    let context = egui::Context::default();
    theme::install(&context);
    let (mut app, _) = App::boot(true, Settings::default());
    let _ = app.update(Message::ConversationsLoaded(
        1,
        Ok(pagination_page(0, 50, 120)),
    ));
    let mut state = UiState::default();
    let wide = egui::vec2(1100.0, 700.0);
    // A few frames, with the resizes they ask for applied, as the window does.
    let mut frames = |app: &mut App| {
        for _ in 0..3 {
            let (messages, _) = mailbox_frame(&context, app, &mut state, wide, Default::default());
            for message in messages {
                if matches!(message, Message::PanelsResized(_)) {
                    let _ = app.update(message);
                }
            }
        }
    };
    let width = |id: &str| {
        egui::containers::panel::PanelState::load(&context, panel_id(id))
            .map(|panel| panel.outer_rect.width())
    };

    frames(&mut app);
    let (sidebar, list, ratios) = (
        width(SIDEBAR_PANEL_ID),
        width(CONVERSATION_PANEL_ID),
        app.panels(),
    );

    let _ = app.update(Message::FoldSidebar(true));
    frames(&mut app);
    assert_eq!(width(RAIL_PANEL_ID), Some(rail_width(1.0)));
    assert_eq!(
        width(CONVERSATION_PANEL_ID),
        list,
        "the list keeps its width"
    );
    assert_eq!(
        app.panels().sidebar,
        ratios.sidebar,
        "the sidebar's share waits"
    );

    let _ = app.update(Message::FoldSidebar(false));
    frames(&mut app);
    assert_eq!(width(SIDEBAR_PANEL_ID), sidebar);
    assert_eq!(width(CONVERSATION_PANEL_ID), list);
    // The shares come back to within what a whole point of width rounds.
    let back = app.panels();
    assert!((back.sidebar - ratios.sidebar).abs() <= PANEL_RATIO_TOLERANCE);
    assert!((back.conversations - ratios.conversations).abs() <= PANEL_RATIO_TOLERANCE);
}

/// What a frame of the mailbox in `size` asks for after a click at
/// `click`, and the name, place and choice of everything a screen reader
/// can press in it.
fn accessible_frame(
    context: &egui::Context,
    app: &App,
    state: &mut UiState,
    size: egui::Vec2,
    click: Option<egui::Pos2>,
) -> (Vec<Message>, Vec<(String, egui::Rect, bool)>) {
    let events = click.map_or_else(Vec::new, |pos| {
        click_events(pos, egui::PointerButton::Primary)
    });
    let mut messages = Vec::new();
    let output = context.run_ui(
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
            events,
            ..Default::default()
        },
        |root| show(root, app, state, &mut messages),
    );
    let buttons = output
        .platform_output
        .accesskit_update
        .iter()
        .flat_map(|update| &update.nodes)
        .filter(|(_, node)| node.role() == egui::accesskit::Role::Button)
        .filter_map(|(_, node)| {
            let bounds = node.bounds()?;
            let rect = egui::Rect::from_min_max(
                egui::pos2(bounds.x0 as f32, bounds.y0 as f32),
                egui::pos2(bounds.x1 as f32, bounds.y1 as f32),
            );
            let chosen = node.toggled() == Some(egui::accesskit::Toggled::True);
            Some((node.label()?.to_owned(), rect, chosen))
        })
        .collect();
    output.drop_without_applying_deltas();
    (messages, buttons)
}

#[test]
fn the_folded_sidebar_names_each_icon_and_goes_where_the_sidebar_does() {
    let context = egui::Context::default();
    theme::install(&context);
    context.enable_accesskit();
    let (mut app, _) = App::boot(true, Settings::default());
    let _ = app.update(Message::ConversationsLoaded(
        1,
        Ok(pagination_page(0, 50, 120)),
    ));
    let _ = app.update(Message::CountsLoaded(
        crate::test_support::OPENING_COUNTS,
        Ok(crate::mail::demo::DemoMailbox::new().counts()),
    ));
    let mut state = UiState::default();
    let wide = egui::vec2(1100.0, 700.0);
    let mut frame = |app: &App, click| accessible_frame(&context, app, &mut state, wide, click);

    // Unfolded, the sidebar offers to fold, once it has settled.
    for _ in 0..2 {
        let _ = frame(&app, None);
    }
    let (_, buttons) = frame(&app, None);
    let hide = buttons
        .iter()
        .find(|(name, _, _)| name == "Hide sidebar")
        .expect("the sidebar offers to fold")
        .1;
    let (asked, _) = frame(&app, Some(hide.center()));
    assert!(matches!(asked.as_slice(), [Message::FoldSidebar(true)]));

    let _ = app.update(Message::FoldSidebar(true));
    for _ in 0..2 {
        let _ = frame(&app, None);
    }
    let (_, buttons) = frame(&app, None);
    let named = |wanted: &str| {
        buttons
            .iter()
            .find(|(name, _, _)| name == wanted)
            .unwrap_or_else(|| panic!("no {wanted} in {buttons:?}"))
            .clone()
    };
    let unread = crate::mail::demo::DemoMailbox::new()
        .counts()
        .unread(&Folder::INBOX)
        .unwrap();
    let (_, inbox, chosen) = named(&format!("Inbox, {unread} unread"));
    assert!(chosen, "the open folder shows as chosen");
    assert!(inbox.width() < 60.0, "an icon, not a row: {inbox:?}");
    for (name, expected) in [
        ("Show sidebar", Message::FoldSidebar(false)),
        ("New message", Message::OpenCompose),
        (
            "Drafts",
            Message::SelectFolder(Folder::System(MailFolder::Drafts)),
        ),
        ("Settings", Message::ShowSettings(true)),
    ] {
        let (_, rect, _) = named(name);
        let (asked, _) = frame(&app, Some(rect.center()));
        // The list's new share, which this test does not apply, is asked for
        // again on each frame.
        let asked: Vec<Message> = asked
            .into_iter()
            .filter(|message| !matches!(message, Message::PanelsResized(_)))
            .collect();
        assert_eq!(asked.len(), 1, "{name}: {}", asked.len());
        assert_eq!(
            std::mem::discriminant(&asked[0]),
            std::mem::discriminant(&expected),
            "{name}"
        );
        if let (Message::SelectFolder(folder), Message::SelectFolder(wanted)) =
            (&asked[0], &expected)
        {
            assert_eq!(folder, wanted);
        }
        if let (Message::FoldSidebar(folded), Message::FoldSidebar(wanted)) = (&asked[0], &expected)
        {
            assert_eq!(folded, wanted);
        }
    }
    // The demo has no folders or labels of its own, so neither menu shows.
    assert!(
        buttons
            .iter()
            .all(|(name, _, _)| name != "Folders" && name != "Labels")
    );
}

#[test]
fn settings_list_their_sections_where_the_folders_were() {
    let context = egui::Context::default();
    theme::install(&context);
    context.enable_accesskit();
    let (mut app, _) = App::boot(true, Settings::default());
    let _ = app.update(Message::ShowSettings(true));
    let mut state = UiState::default();

    // Beside the page, unfolded and folded, then above it in one column.
    for (folded, size) in [
        (false, egui::vec2(1100.0, 700.0)),
        (true, egui::vec2(1100.0, 700.0)),
        (false, egui::vec2(480.0, 700.0)),
    ] {
        let _ = app.update(Message::FoldSidebar(folded));
        let mut frame = |click| accessible_frame(&context, &app, &mut state, size, click);
        for _ in 0..2 {
            let _ = frame(None);
        }
        let (_, buttons) = frame(None);
        let at = format!("{size:?}, folded: {folded}");
        let names: Vec<&str> = buttons.iter().map(|(name, _, _)| name.as_str()).collect();
        assert!(
            !names.iter().any(|name| name.starts_with("Inbox")) && !names.contains(&"New message"),
            "the folders show beside Settings at {at}: {names:?}"
        );
        for section in SettingsSection::ALL {
            let title = settings::title(section);
            let chosen = buttons
                .iter()
                .filter(|(name, _, _)| name == title)
                .map(|(_, _, chosen)| *chosen)
                .collect::<Vec<_>>();
            // One button each: one column's way to the reader has a name
            // of its own.
            assert_eq!(
                chosen,
                [section == SettingsSection::Reading],
                "{title} at {at}: {names:?}"
            );
        }
        let keyboard = buttons
            .iter()
            .find(|(name, _, _)| name == "Keyboard")
            .unwrap()
            .1;
        let (asked, _) = frame(Some(keyboard.center()));
        assert!(
            asked.iter().any(|message| matches!(
                message,
                Message::ShowSettingsSection(SettingsSection::Keyboard)
            )),
            "{at}"
        );
        // The way back to the mailbox, where New message was, beside the
        // one at the foot of the page.
        let backs: Vec<egui::Rect> = buttons
            .iter()
            .filter(|(name, _, _)| name == "Back to mail")
            .map(|(_, rect, _)| *rect)
            .collect();
        assert_eq!(backs.len(), if size.x > 1000.0 { 2 } else { 1 }, "{at}");
        let (asked, _) = frame(Some(backs[0].center()));
        assert!(
            asked
                .iter()
                .any(|message| matches!(message, Message::ShowSettings(false))),
            "{at}"
        );
    }
}

#[test]
fn the_button_that_folds_the_sidebar_is_drawn_whole() {
    let context = egui::Context::default();
    theme::install(&context);
    context.enable_accesskit();
    let (app, _) = App::boot(true, Settings::default());
    let mut state = UiState::default();
    for scale in [1.0, 1.5] {
        theme::set_text_scale(&context, scale);
        let mut frame = || {
            context.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1100.0, 700.0),
                    )),
                    ..Default::default()
                },
                |root| show(root, &app, &mut state, &mut Vec::new()),
            )
        };
        frame().drop_without_applying_deltas();
        let output = frame();
        let named = |name: &str| {
            output
                .platform_output
                .accesskit_update
                .iter()
                .flat_map(|update| &update.nodes)
                .find(|(_, node)| node.label() == Some(name))
                .and_then(|(_, node)| node.bounds())
                .map(|bounds| {
                    egui::Rect::from_min_max(
                        egui::pos2(bounds.x0 as f32, bounds.y0 as f32),
                        egui::pos2(bounds.x1 as f32, bounds.y1 as f32),
                    )
                })
        };
        let button = named("Hide sidebar").expect("the sidebar offers to fold");
        // It ends where the places under it do.
        let place = named("Drafts").expect("the sidebar lists its places");
        assert_eq!(button.right(), place.right(), "at {scale}");
        // Its frame and its icon, each whole inside what it is clipped to.
        let drawn: Vec<_> = output
            .shapes
            .iter()
            .map(|clipped| (clipped.shape.visual_bounding_rect(), clipped.clip_rect))
            .filter(|(rect, _)| rect.is_positive() && button.expand(2.0).contains_rect(*rect))
            .collect();
        output.drop_without_applying_deltas();
        assert!(!drawn.is_empty(), "nothing drawn for {button:?}");
        for (rect, clip) in drawn {
            assert!(
                clip.expand(0.01).contains_rect(rect),
                "at {scale}: {rect:?} cut by {clip:?}"
            );
        }
    }
}

#[test]
fn the_filter_button_lines_up_with_the_search_field_and_refresh() {
    let context = egui::Context::default();
    theme::install(&context);
    context.enable_accesskit();
    let (mut app, _) = App::boot(true, Settings::default());
    let _ = app.update(Message::ConversationsLoaded(
        1,
        Ok(pagination_page(0, 50, 120)),
    ));
    for scale in [1.0, 1.5] {
        theme::set_text_scale(&context, scale);
        // Three columns, and one column showing the list.
        for size in [egui::vec2(1100.0, 700.0), egui::vec2(480.0, 700.0)] {
            let mut state = UiState::default();
            let mut frame = || {
                context.run_ui(
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
                        ..Default::default()
                    },
                    |root| show(root, &app, &mut state, &mut Vec::new()),
                )
            };
            frame().drop_without_applying_deltas();
            let output = frame();
            let bounds = |name: &str| {
                output
                    .platform_output
                    .accesskit_update
                    .iter()
                    .flat_map(|update| &update.nodes)
                    .find(|(_, node)| node.label() == Some(name))
                    .and_then(|(_, node)| node.bounds())
                    .map(|bounds| {
                        egui::Rect::from_min_max(
                            egui::pos2(bounds.x0 as f32, bounds.y0 as f32),
                            egui::pos2(bounds.x1 as f32, bounds.y1 as f32),
                        )
                    })
                    .unwrap_or_else(|| panic!("no {name} at {size:?}"))
            };
            let (field, filter, refresh) =
                (bounds("Search mail"), bounds("Filter"), bounds("Refresh"));
            output.drop_without_applying_deltas();
            let at = format!("{size:?} at {scale}");
            let near = |a: f32, b: f32| (a - b).abs() < 0.5;
            // Edge to edge with the field, beside it.
            assert!(
                near(filter.top(), field.top()),
                "{at}: {filter:?} {field:?}"
            );
            assert!(
                near(filter.bottom(), field.bottom()),
                "{at}: {filter:?} {field:?}"
            );
            // Under Refresh, ending where it ends, and the field keeps its
            // room.
            assert!(
                near(filter.right(), refresh.right()),
                "{at}: {filter:?} {refresh:?}"
            );
            assert!(refresh.bottom() <= filter.top(), "{at}: {refresh:?}");
            assert!(field.width() >= MIN_SEARCH_WIDTH, "{at}: {field:?}");
        }
    }
}

#[test]
fn the_folded_sidebar_keeps_each_icon_on_its_row_and_in_its_middle() {
    let context = egui::Context::default();
    theme::install(&context);
    context.enable_accesskit();
    let (mut app, _) = App::boot(true, Settings::default());
    let _ = app.update(Message::CountsLoaded(
        crate::test_support::OPENING_COUNTS,
        Ok(crate::mail::demo::DemoMailbox::new().counts()),
    ));
    let mut state = UiState::default();
    let size = egui::vec2(1100.0, 700.0);
    for scale in [1.0, 1.5] {
        theme::set_text_scale(&context, scale);
        // The mailbox, then Settings, which list other places.
        for settings in [false, true] {
            let _ = app.update(Message::ShowSettings(settings));
            let mut places = |folded: bool| {
                let _ = app.update(Message::FoldSidebar(folded));
                let mut buttons = Vec::new();
                for _ in 0..3 {
                    buttons = accessible_frame(&context, &app, &mut state, size, None).1;
                }
                // The sidebar's own places, above its foot.
                buttons
                    .into_iter()
                    .filter(|(name, rect, _)| {
                        rect.right() < 240.0 && !matches!(name.as_str(), "Settings" | "Exit demo")
                    })
                    .map(|(name, rect, _)| {
                        let name = if name == "Hide sidebar" {
                            "Show sidebar".into()
                        } else {
                            name
                        };
                        (name, rect)
                    })
                    .collect::<Vec<_>>()
            };
            let (unfolded, folded) = (places(false), places(true));
            let at = format!("at {scale}, Settings: {settings}");
            assert!(folded.len() >= 8, "{at}: {folded:?}");
            let middle = rail_width(scale) / 2.0;
            // Within half a point, which egui's rounding to whole points can
            // take from an odd room to share.
            let near = |a: f32, b: f32| (a - b).abs() <= 0.51;
            for (name, rect) in &folded {
                let row = unfolded
                    .iter()
                    .find(|(unfolded, _)| unfolded == name)
                    .unwrap_or_else(|| panic!("{at}: no {name} unfolded"))
                    .1;
                assert!(
                    near(rect.center().y, row.center().y),
                    "{at}: {name} at {rect:?}, its row at {row:?}"
                );
                assert!(near(rect.width(), rect.height()), "{at}: {name} {rect:?}");
                assert!(near(rect.center().x, middle), "{at}: {name} {rect:?}");
            }
        }
    }
}

#[test]
fn the_opening_skeleton_stands_where_the_mailbox_will() {
    let context = egui::Context::default();
    theme::install(&context);
    context.enable_accesskit();
    let (mut app, _) = App::boot(true, Settings::default());
    let raw = |size: egui::Vec2| egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
        ..Default::default()
    };
    let node_top = |output: &egui::FullOutput, wanted: &dyn Fn(&str) -> bool| {
        output
            .platform_output
            .accesskit_update
            .iter()
            .flat_map(|update| &update.nodes)
            .filter(|(_, node)| node.label().is_some_and(wanted))
            .filter_map(|(_, node)| node.bounds())
            .map(|bounds| bounds.y0 as f32)
            .reduce(f32::min)
    };
    for scale in [1.0, 1.5] {
        theme::set_text_scale(&context, scale);
        for size in [egui::vec2(1100.0, 700.0), egui::vec2(480.0, 700.0)] {
            let at = format!("{size:?} at {scale}");
            // Opening: where the skeleton's rows and the sidebar's bars are.
            let mut opening = None;
            let mut bars = Vec::new();
            for _ in 0..3 {
                let output = context.run_ui(raw(size), |root| show_opening(root, &app));
                opening = node_top(&output, &|name| name == "Loading conversations");
                bars = output
                    .shapes
                    .iter()
                    .filter_map(|clipped| match &clipped.shape {
                        egui::Shape::Rect(rect) if rect.rect.right() < 240.0 => Some(rect.rect),
                        _ => None,
                    })
                    .collect();
                output.drop_without_applying_deltas();
            }
            // Loaded: where the list's rows and the sidebar's places are.
            let _ = app.update(Message::ConversationsLoaded(
                1,
                Ok(pagination_page(0, 50, 120)),
            ));
            let mut state = UiState::default();
            let mut loaded = None;
            let mut places = Vec::new();
            for _ in 0..3 {
                let output = context.run_ui(raw(size), |root| {
                    show(root, &app, &mut state, &mut Vec::new())
                });
                loaded = node_top(&output, &|name| name.starts_with("Test sender, p0"));
                places = accessible_frame_places(&output);
                output.drop_without_applying_deltas();
            }
            let (opening, loaded) = (opening.expect(&at), loaded.expect(&at));
            assert!(
                (opening - loaded).abs() < 0.5,
                "{at}: rows open at {opening}, the list's at {loaded}"
            );
            // Beside the list, the sidebar's bars where its places will be.
            if size.x > 1000.0 {
                let new_message = places
                    .iter()
                    .find(|(name, _)| name == "New message")
                    .unwrap()
                    .1;
                assert!(
                    bars.iter()
                        .any(|bar| (bar.top() - new_message.top()).abs() < 0.5
                            && (bar.height() - new_message.height()).abs() < 0.5),
                    "{at}: no bar for {new_message:?} in {bars:?}"
                );
                let inbox = places
                    .iter()
                    .find(|(name, _)| name.starts_with("Inbox"))
                    .unwrap()
                    .1;
                assert!(
                    bars.iter()
                        .any(|bar| (bar.center().y - inbox.center().y).abs() < 0.5),
                    "{at}: no bar on {inbox:?} in {bars:?}"
                );
            }
            app = App::boot(true, Settings::default()).0;
        }
    }
}

#[test]
fn a_folded_sidebar_opens_with_skeletons_where_its_icons_will_be() {
    let context = egui::Context::default();
    theme::install(&context);
    context.enable_accesskit();
    let size = egui::vec2(1100.0, 700.0);
    let raw = || egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
        ..Default::default()
    };
    for scale in [1.0, 1.5] {
        theme::set_text_scale(&context, scale);
        let (mut app, _) = App::boot(true, Settings::default());
        let _ = app.update(Message::FoldSidebar(true));
        let strip = rail_width(scale);
        let mut marks = Vec::new();
        for _ in 0..3 {
            let output = context.run_ui(raw(), |root| show_opening(root, &app));
            marks = output
                .shapes
                .iter()
                .filter_map(|clipped| match &clipped.shape {
                    // Not the strip's own background, as tall as the window.
                    egui::Shape::Rect(rect)
                        if rect.rect.right() < strip && rect.rect.height() < strip =>
                    {
                        Some(rect.rect)
                    }
                    _ => None,
                })
                .collect::<Vec<_>>();
            output.drop_without_applying_deltas();
        }
        let _ = app.update(Message::ConversationsLoaded(
            1,
            Ok(pagination_page(0, 5, 5)),
        ));
        let mut state = UiState::default();
        let mut buttons = Vec::new();
        for _ in 0..3 {
            let output =
                context.run_ui(raw(), |root| show(root, &app, &mut state, &mut Vec::new()));
            buttons = accessible_frame_places(&output);
            output.drop_without_applying_deltas();
        }

        // The way to unfold it, New message and Proton's folders; Settings,
        // at the foot, is left out as the unfolded sidebar's foot is.
        let icons: Vec<_> = buttons
            .into_iter()
            .filter(|(name, rect)| rect.right() <= strip && name != "Settings")
            .collect();
        assert_eq!(
            icons.len(),
            2 + MailFolder::ALL.len(),
            "at {scale}: {icons:?}"
        );
        for (name, icon) in &icons {
            assert!(
                marks
                    .iter()
                    .any(|mark| (mark.center() - icon.center()).length() < 0.5),
                "at {scale}: no skeleton on {name} {icon:?} in {marks:?}"
            );
        }
        assert_eq!(marks.len(), icons.len(), "at {scale}: {marks:?}");
    }
}

/// Every named button of a frame, with where it is.
fn accessible_frame_places(output: &egui::FullOutput) -> Vec<(String, egui::Rect)> {
    output
        .platform_output
        .accesskit_update
        .iter()
        .flat_map(|update| &update.nodes)
        .filter(|(_, node)| node.role() == egui::accesskit::Role::Button)
        .filter_map(|(_, node)| {
            let bounds = node.bounds()?;
            let rect = egui::Rect::from_min_max(
                egui::pos2(bounds.x0 as f32, bounds.y0 as f32),
                egui::pos2(bounds.x1 as f32, bounds.y1 as f32),
            );
            Some((node.label()?.to_owned(), rect))
        })
        .collect()
}

#[test]
fn one_column_never_offers_to_fold_the_sidebar() {
    let context = egui::Context::default();
    theme::install(&context);
    context.enable_accesskit();
    let (mut app, _) = App::boot(true, Settings::default());
    let _ = app.update(Message::FoldSidebar(true));
    let mut state = UiState {
        compact_view: CompactView::Folders,
        ..UiState::default()
    };
    let narrow = egui::vec2(480.0, 700.0);
    let mut buttons = Vec::new();
    for _ in 0..3 {
        buttons = accessible_frame(&context, &app, &mut state, narrow, None).1;
    }
    // One column shows the whole sidebar, folded or not, with no way to fold it.
    let names: Vec<&str> = buttons.iter().map(|(name, _, _)| name.as_str()).collect();
    assert!(names.contains(&"New message"), "{names:?}");
    assert!(!names.contains(&"Hide sidebar") && !names.contains(&"Show sidebar"));
}

#[test]
fn enter_in_the_search_field_searches_all_mail() {
    let context = egui::Context::default();
    theme::install(&context);
    let (mut app, _) = App::boot(true, Settings::default());
    let _ = app.update(Message::ConversationsLoaded(
        1,
        Ok(pagination_page(0, 5, 5)),
    ));
    let _ = app.update(Message::SearchChanged("invoice".into()));
    let mut state = UiState::default();
    let size = egui::vec2(1100.0, 700.0);
    let enter = || egui::RawInput {
        events: vec![egui::Event::Key {
            key: egui::Key::Enter,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        }],
        ..Default::default()
    };
    let submitted = |messages: &[Message]| {
        messages
            .iter()
            .any(|message| matches!(message, Message::SearchSubmitted))
    };

    mailbox_frame(&context, &app, &mut state, size, Default::default());
    let (messages, _) = mailbox_frame(&context, &app, &mut state, size, enter());
    assert!(
        !submitted(&messages),
        "Enter outside the field is not a search"
    );

    context.memory_mut(|memory| memory.request_focus(egui::Id::unique("mail-search")));
    mailbox_frame(&context, &app, &mut state, size, Default::default());
    let (messages, _) = mailbox_frame(&context, &app, &mut state, size, enter());
    assert!(submitted(&messages), "Enter in the field searches all mail");
}

#[test]
fn high_zoom_uses_the_available_width_without_overwriting_panel_preferences() {
    let context = egui::Context::default();
    theme::install(&context);
    let (app, _) = App::boot(true, Settings::default());
    let mut state = UiState::default();
    let mut messages = Vec::new();
    let window = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(820.0, 480.0) / 1.75);
    for _ in 0..3 {
        messages.clear();
        context
            .run_ui(
                egui::RawInput {
                    screen_rect: Some(window),
                    ..Default::default()
                },
                |root| show(root, &app, &mut state, &mut messages),
            )
            .drop_without_applying_deltas();
    }
    assert!(
        egui::containers::panel::PanelState::load(&context, panel_id(CONVERSATION_PANEL_ID))
            .is_none(),
        "three columns must not be forced into a narrow viewport"
    );
    assert!(
        !messages
            .iter()
            .any(|message| matches!(message, Message::PanelsResized(_))),
        "a temporary compact layout must not overwrite saved split ratios"
    );
}

#[test]
fn a_conversation_chosen_while_writing_shows_under_the_folded_draft() {
    let (mut app, _) = App::boot(true, Settings::default());
    let _ = app.update(Message::OpenCompose);
    let _ = app.update(Message::ComposeChanged(
        crate::app::ComposeField::Subject,
        "Plans".into(),
    ));
    let draw = |app: &App| {
        let context = egui::Context::default();
        theme::install(&context);
        let mut state = UiState::default();
        let mut shapes = Vec::new();
        for _ in 0..2 {
            (_, shapes) = mailbox_frame(
                &context,
                app,
                &mut state,
                egui::vec2(1100.0, 700.0),
                Default::default(),
            );
        }
        shapes
    };
    assert!(visible_text_rect(&draw(&app), "To").is_some(), "writing");

    let _ = app.update(Message::SelectConversation("demo-0".into()));
    let shapes = draw(&app);

    assert!(visible_text_rect(&shapes, "Draft: Plans").is_some());
    assert!(visible_text_rect(&shapes, "Continue writing").is_some());
    assert!(
        visible_text_rect(&shapes, "To").is_none(),
        "the composer is folded away"
    );
}

#[test]
fn one_column_says_why_an_action_failed_over_the_list() {
    let mut mailbox = pagination_mailbox(false);
    let start = mailbox
        .start_action(crate::mail::MailAction::SetStarred(true), 50)
        .unwrap();
    mailbox.finish_action(&start.send.unwrap(), Err(MailboxError::Connection));
    let said = MailboxError::Connection.action_message();
    let (app, _) = App::boot(true, Settings::default());
    let context = egui::Context::default();
    theme::install(&context);

    let output = context.run_ui(egui::RawInput::default(), |ui| {
        ui.set_width(320.0);
        compact_mail(ui, &app, &mailbox, &mut UiState::default(), &mut Vec::new());
    });
    let error = visible_text_rect(&output.shapes, said).expect("the reason is in view");
    let title = text_rect(&output.shapes, "Inbox");
    output.drop_without_applying_deltas();

    assert!(error.bottom() <= title.top(), "{error:?} then {title:?}");
}

#[test]
fn what_the_server_found_is_titled_as_search_results() {
    let context = egui::Context::default();
    theme::install(&context);
    let titled = |search: bool, title: &str| {
        let (texts, _) = pane_frame(&context, &pagination_mailbox(search), None);
        texts.iter().any(|(text, _)| text == title)
    };

    assert!(titled(true, "Search results"));
    assert!(!titled(true, "Inbox"), "the results come from every folder");
    assert!(titled(false, "Inbox"));
    assert!(!titled(false, "Search results"));
}

#[test]
fn a_long_folder_name_is_shortened_beside_refresh_without_widening_the_list() {
    let context = egui::Context::default();
    theme::install(&context);
    let (mut app, _) = App::boot(true, Settings::default());
    let name = "Receipts from every trip we took together across three continents";
    let folder = Folder::custom("trips", name);
    let _ = app.update(Message::FoldersLoaded(
        1,
        Ok(crate::mail::OwnPlaces {
            folders: vec![folder.clone()],
            ..Default::default()
        }),
    ));
    let _ = app.update(Message::SelectFolder(folder));
    let mut state = UiState::default();
    let mut asked = Vec::new();
    let mut shapes = Vec::new();
    for _ in 0..3 {
        let (messages, drawn) = mailbox_frame(
            &context,
            &app,
            &mut state,
            egui::vec2(1100.0, 700.0),
            egui::RawInput::default(),
        );
        asked.extend(messages);
        shapes = drawn;
    }

    assert!(
        !asked
            .iter()
            .any(|message| matches!(message, Message::PanelsResized(_))),
        "the name must not widen the list"
    );
    let refresh = refresh_icon(&shapes);
    let title = text_rect(&shapes, name);
    assert!(
        title.right() <= refresh.left(),
        "{title:?} runs into {refresh:?}"
    );
}

fn pagination_row(id: &str, time: i64) -> ConversationSummary {
    ConversationSummary {
        time: Some(time),
        subject: Some(id.to_owned()),
        correspondents: Some("Test sender".into()),
        ..summary(id)
    }
}

fn pagination_page(start: i64, count: i64, total: u32) -> ConversationPage {
    ConversationPage {
        conversations: (start..start + count)
            .map(|n| pagination_row(&format!("p{n}"), 1000 - n))
            .collect(),
        total,
        inspect_candidates: Vec::new(),
    }
}

/// The list's Refresh button, by its icon: the one that ends above Filter.
fn refresh_icon(shapes: &[egui::epaint::ClippedShape]) -> egui::Rect {
    let filter = visible_text_rect(shapes, "Filter").expect("the list's Filter");
    shapes
        .iter()
        .filter_map(|clipped| match &clipped.shape {
            egui::epaint::Shape::Rect(rect) if rect.brush.is_some() => Some(rect.rect),
            _ => None,
        })
        .filter(|icon| {
            icon.bottom() <= filter.top() && (icon.center().x - filter.center().x).abs() < 40.0
        })
        .max_by(|a, b| a.bottom().total_cmp(&b.bottom()))
        .expect("Refresh's icon above Filter")
}

#[test]
fn refresh_is_an_icon_that_says_its_name_and_asks_for_the_list_again() {
    let context = egui::Context::default();
    theme::install(&context);
    context.enable_accesskit();
    let (mut app, _) = App::boot(true, Settings::default());
    let _ = app.update(Message::ConversationsLoaded(
        1,
        Ok(pagination_page(0, 50, 120)),
    ));
    let mut state = UiState::default();
    let size = egui::vec2(1100.0, 700.0);
    let named = |app: &App, state: &mut UiState, name: &str| {
        let mut found = false;
        for _ in 0..2 {
            let output = context.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
                    ..Default::default()
                },
                |root| show(root, app, state, &mut Vec::new()),
            );
            let update = output.platform_output.accesskit_update.iter();
            found = update
                .flat_map(|update| &update.nodes)
                .any(|(_, node)| node.label() == Some(name));
            output.drop_without_applying_deltas();
        }
        found
    };
    // No words on it: an icon, named for a screen reader and on hover.
    let (_, shapes) = mailbox_frame(&context, &app, &mut state, size, Default::default());
    assert!(visible_text_rect(&shapes, "Refresh").is_none());
    assert!(named(&app, &mut state, "Refresh"));

    let icon = refresh_icon(&shapes);
    let click = egui::RawInput {
        events: click_events(icon.center(), egui::PointerButton::Primary),
        ..Default::default()
    };
    let (asked, _) = mailbox_frame(&context, &app, &mut state, size, click);
    assert!(matches!(asked.as_slice(), [Message::RefreshMailbox]));

    // Asked for, the refresh shows in its name until the list is back.
    let _ = app.update(Message::RefreshMailbox);
    assert!(named(&app, &mut state, "Refreshing…"));
}

/// Draws the list pane 320 pt wide, with a click at `click`, and answers
/// with its texts and what it asked for.
fn pane_frame(
    context: &egui::Context,
    mailbox: &Mailbox,
    click: Option<egui::Pos2>,
) -> (Vec<(String, egui::Rect)>, Vec<Message>) {
    let events = click.map_or_else(Vec::new, |pos| {
        click_events(pos, egui::PointerButton::Primary)
    });
    let mut messages = Vec::new();
    let (app, _) = App::boot(true, Settings::default());
    let output = context.run_ui(
        egui::RawInput {
            events,
            ..Default::default()
        },
        |ui| {
            ui.set_width(320.0);
            conversation_pane(ui, &app, mailbox, &mut UiState::default(), &mut messages);
        },
    );
    let texts = output
        .shapes
        .iter()
        .filter_map(|clipped| match &clipped.shape {
            // A centered galley is placed by its middle, so its rows
            // are offset from `pos`.
            egui::epaint::Shape::Text(text) => Some((
                text.galley.text().to_owned(),
                text.galley.rect.translate(text.pos.to_vec2()),
            )),
            _ => None,
        })
        .collect();
    output.drop_without_applying_deltas();
    (texts, messages)
}

fn rect_of(texts: &[(String, egui::Rect)], wanted: &str) -> egui::Rect {
    texts
        .iter()
        .find(|(text, _)| text == wanted)
        .map(|(_, rect)| *rect)
        .unwrap_or_else(|| panic!("missing {wanted}: {texts:?}"))
}

#[test]
fn an_empty_list_centers_its_message_and_what_can_be_done() {
    let (mut mailbox, first) = Mailbox::open(Folder::INBOX, 50, 1, 2);
    mailbox.finish_page(first.id, Err(MailboxError::Connection));
    let context = egui::Context::default();
    theme::install(&context);

    let (texts, _) = pane_frame(&context, &mailbox, None);
    let message = rect_of(&texts, MailboxError::Connection.folder_message());
    let action = rect_of(&texts, "Try again");
    assert!(
        (message.center().x - action.center().x).abs() <= 1.0,
        "{message:?} and {action:?} should share a center"
    );

    let (_, asked) = pane_frame(&context, &mailbox, Some(action.center()));
    assert!(matches!(asked.as_slice(), [Message::RefreshMailbox]));
}

#[test]
fn the_filter_menu_chooses_what_the_list_shows_and_its_order() {
    let context = egui::Context::default();
    theme::install(&context);
    let (mut mailbox, first) = Mailbox::open(Folder::INBOX, 50, 1, 2);
    mailbox.finish_page(first.id, Ok(ConversationPage::default()));

    let (texts, _) = pane_frame(&context, &mailbox, None);
    let filter = rect_of(&texts, "Filter");
    // Beside the search field, it leaves the title its room beside Refresh.
    let search = rect_of(&texts, "Search mail…");
    assert!((filter.center().y - search.center().y).abs() <= 2.0);
    assert!(search.right() < filter.left());

    // Opens the menu and clicks `choice` in it: what that asks for.
    let choose = |choice: &str| {
        let _ = pane_frame(&context, &mailbox, Some(filter.center()));
        let (texts, _) = pane_frame(&context, &mailbox, None);
        for offered in [
            "All",
            "Unread",
            "Read",
            "With attachments",
            "Newest first",
            "Oldest first",
        ] {
            rect_of(&texts, offered);
        }
        let (_, asked) = pane_frame(&context, &mailbox, Some(rect_of(&texts, choice).center()));
        // Chosen, the menu is gone.
        let (texts, _) = pane_frame(&context, &mailbox, None);
        assert!(texts.iter().all(|(text, _)| text != "Oldest first"));
        asked
    };
    assert!(matches!(
        choose("Read").as_slice(),
        [Message::ShowOnly(ListFilter::Read)]
    ));
    assert!(matches!(
        choose("With attachments").as_slice(),
        [Message::ShowOnly(ListFilter::WithFiles)]
    ));
    assert!(matches!(
        choose("Oldest first").as_slice(),
        [Message::SortBy(ListOrder::OldestFirst)]
    ));

    // An empty list says which mail the folder has none of.
    for (shown, nothing) in [
        (ListFilter::Unread, "No unread conversations in Inbox."),
        (ListFilter::Read, "No read conversations in Inbox."),
        (
            ListFilter::WithFiles,
            "No conversations with attachments in Inbox.",
        ),
    ] {
        let request = mailbox.show_only(shown, 3).unwrap();
        mailbox.finish_page(request.id, Ok(ConversationPage::default()));
        let (texts, _) = pane_frame(&context, &mailbox, None);
        rect_of(&texts, nothing);
    }
}

#[test]
fn a_search_that_fails_over_rows_says_so_and_tries_the_search_again() {
    let (mut mailbox, first) = Mailbox::open(Folder::INBOX, 50, 1, 2);
    mailbox.finish_page(first.id, Ok(pagination_page(0, 3, 3)));
    mailbox.set_search_query("p1".into());
    let search = mailbox.start_search(3).unwrap();
    mailbox.finish_search(&search, Err(MailboxError::Service));
    let context = egui::Context::default();
    theme::install(&context);

    let (texts, _) = pane_frame(&context, &mailbox, None);
    rect_of(&texts, "p1");
    let line = rect_of(&texts, "The search failed.");
    let action = rect_of(&texts, "Try again");
    assert!(line.right() < action.left(), "the action follows the line");

    let (_, asked) = pane_frame(&context, &mailbox, Some(action.center()));
    assert!(matches!(asked.as_slice(), [Message::SearchSubmitted]));
}

#[test]
fn the_search_text_starts_where_the_rows_text_does() {
    let (mut mailbox, first) = Mailbox::open(Folder::INBOX, 50, 1, 2);
    mailbox.finish_page(first.id, Ok(pagination_page(0, 3, 3)));
    let context = egui::Context::default();
    theme::install(&context);
    let (app, _) = App::boot(true, Settings::default());
    let output = context.run_ui(egui::RawInput::default(), |ui| {
        ui.set_width(320.0);
        conversation_pane(ui, &app, &mailbox, &mut UiState::default(), &mut Vec::new());
    });
    let left_of = |wanted: &str| {
        output
            .shapes
            .iter()
            .find_map(|clipped| match &clipped.shape {
                egui::epaint::Shape::Text(text) if text.galley.text() == wanted => Some(text.pos.x),
                _ => None,
            })
            .unwrap_or_else(|| panic!("missing {wanted}"))
    };

    let (search, row) = (left_of("Search mail…"), left_of("p0"));
    output.drop_without_applying_deltas();

    assert!(
        (search - row).abs() <= 0.5,
        "search at {search}, rows at {row}"
    );
}

fn pagination_mailbox(search: bool) -> Mailbox {
    let (mut mailbox, first) = Mailbox::open(Folder::INBOX, 50, 1, 2);
    mailbox.finish_page(first.id, Ok(pagination_page(0, 50, 120)));
    if search {
        mailbox.set_search_query("needle".into());
        let request = mailbox.start_search(3).unwrap();
        mailbox.finish_search(&request, Ok(pagination_page(0, 50, 120)));
    }
    let open = mailbox.start_conversation_load("p40".into(), 9).unwrap();
    mailbox.finish_conversation(
        &open,
        Ok(ConversationDetail {
            id: "p40".into(),
            subject: None,
            messages: Vec::new(),
            labels: Vec::new(),
        }),
    );
    mailbox
}

struct ListFrame {
    messages: Vec<Message>,
    button: Option<egui::Pos2>,
    subjects: std::collections::HashMap<String, f32>,
    offset: f32,
}

fn pagination_frame(
    context: &egui::Context,
    mailbox: &Mailbox,
    state: &mut UiState,
    input: egui::RawInput,
) -> ListFrame {
    let mut messages = Vec::new();
    let output = context.run_ui(
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(320.0, 480.0),
            )),
            ..input
        },
        |ui| conversation_list(ui, mailbox, &[], &[], state, &mut messages),
    );
    let mut button = None;
    let mut subjects = std::collections::HashMap::new();
    for clipped in &output.shapes {
        if let egui::epaint::Shape::Text(text) = &clipped.shape {
            if text.galley.text() == "Load more" {
                button = Some(text.pos + text.galley.size() * 0.5);
            }
            subjects.insert(text.galley.text().to_owned(), text.pos.y);
        }
    }
    output.drop_without_applying_deltas();
    ListFrame {
        messages,
        button,
        subjects,
        offset: state.conversation_scroll.as_ref().unwrap().offset,
    }
}

fn pagination_view(mailbox: &Mailbox) -> (egui::Context, UiState, ListFrame) {
    let context = egui::Context::default();
    theme::install(&context);
    context.all_styles_mut(|style| style.scroll_animation = egui::style::ScrollAnimation::none());
    let mut state = UiState::default();
    pagination_frame(&context, mailbox, &mut state, Default::default());
    set_list_offset(&context, &state, 100_000.0);
    pagination_frame(&context, mailbox, &mut state, Default::default());
    let frame = pagination_frame(&context, mailbox, &mut state, Default::default());
    (context, state, frame)
}

fn set_list_offset(context: &egui::Context, state: &UiState, offset: f32) {
    let id = state.conversation_scroll.as_ref().unwrap().scroll_id;
    scrolled_to(offset).store(context, id);
}

/// The state of a scroll area `offset` down. egui lets only a scroll area
/// set one, so one is drawn at that offset apart from the test's window.
fn scrolled_to(offset: f32) -> egui::scroll_area::State {
    let apart = egui::Context::default();
    let view = egui::vec2(100.0, 100.0);
    let mut id = egui::Id::NULL;
    apart
        .run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, view)),
                ..Default::default()
            },
            |ui| {
                id = egui::ScrollArea::vertical()
                    .vertical_scroll_offset(offset)
                    .show(ui, |ui| ui.allocate_space(egui::vec2(1.0, offset + view.y)))
                    .id;
            },
        )
        .drop_without_applying_deltas();
    egui::scroll_area::State::load(&apart, id).unwrap()
}

#[test]
fn another_folder_or_a_search_opens_at_the_top_of_its_list() {
    for search in [false, true] {
        let mut mailbox = pagination_mailbox(false);
        let (context, mut state, scrolled) = pagination_view(&mailbox);
        assert!(scrolled.offset > 0.0, "the folder was scrolled down");

        if search {
            mailbox.set_search_query("needle".into());
            let request = mailbox.start_search(10).unwrap();
            mailbox.finish_search(&request, Ok(pagination_page(0, 50, 120)));
        } else {
            let request = mailbox
                .select_folder(Folder::System(crate::mail::MailFolder::Archive), 10)
                .unwrap();
            mailbox.finish_page(request.id, Ok(pagination_page(0, 50, 120)));
        }
        let frame = pagination_frame(&context, &mailbox, &mut state, Default::default());
        assert_eq!(frame.offset, 0.0, "search: {search}");
    }
}

#[test]
fn another_filter_or_order_opens_at_the_top_of_its_list() {
    for by_order in [false, true] {
        let mut mailbox = pagination_mailbox(false);
        let (context, mut state, scrolled) = pagination_view(&mailbox);
        assert!(scrolled.offset > 0.0, "the folder was scrolled down");

        let request = if by_order {
            mailbox.sort_by(ListOrder::OldestFirst, 10).unwrap()
        } else {
            mailbox.show_only(ListFilter::Unread, 10).unwrap()
        };
        // Another listing: other rows of the same folder.
        mailbox.finish_page(request.id, Ok(pagination_page(200, 50, 120)));
        let frame = pagination_frame(&context, &mailbox, &mut state, Default::default());
        assert_eq!(frame.offset, 0.0, "by order: {by_order}");
    }

    // With every row of a folder loaded, the other order lists the same rows
    // the other way round: it does not follow the row that was on top.
    let (mut mailbox, first) = Mailbox::open(Folder::INBOX, 50, 1, 2);
    mailbox.finish_page(first.id, Ok(pagination_page(0, 40, 40)));
    let (context, mut state, scrolled) = pagination_view(&mailbox);
    assert!(scrolled.offset > 0.0, "the folder was scrolled down");
    let request = mailbox.sort_by(ListOrder::OldestFirst, 10).unwrap();
    let mut oldest_first = pagination_page(0, 40, 40);
    oldest_first.conversations.reverse();
    mailbox.finish_page(request.id, Ok(oldest_first));
    let frame = pagination_frame(&context, &mailbox, &mut state, Default::default());
    assert_eq!(frame.offset, 0.0);
}

#[test]
fn load_more_keeps_reader_and_viewport_while_waiting_and_after_success_or_failure() {
    for search in [false, true] {
        for failed in [false, true] {
            let mut mailbox = pagination_mailbox(search);
            let reader = mailbox.reader_state().clone();
            let (context, mut state, before) = pagination_view(&mailbox);
            let button = before.button.unwrap();
            // In the middle of the list, 320 pt wide here, under its rows.
            assert!((button.x - 160.0).abs() <= 1.0, "Load more at {button:?}");
            for pressed in [true, false] {
                let frame = pagination_frame(
                    &context,
                    &mailbox,
                    &mut state,
                    egui::RawInput {
                        events: vec![
                            egui::Event::PointerMoved(button),
                            egui::Event::PointerButton {
                                pos: button,
                                button: egui::PointerButton::Primary,
                                pressed,
                                modifiers: Default::default(),
                            },
                        ],
                        ..Default::default()
                    },
                );
                assert!(
                    frame
                        .messages
                        .iter()
                        .all(|message| matches!(message, Message::LoadMoreConversations))
                );
                if !pressed {
                    assert_eq!(frame.messages.len(), 1);
                }
            }
            let result = if failed {
                Err(MailboxError::Connection)
            } else {
                Ok(pagination_page(50, 50, 100))
            };
            if search {
                let next = mailbox.load_more_search(10).unwrap();
                let waiting = pagination_frame(&context, &mailbox, &mut state, Default::default());
                assert_eq!(waiting.offset, before.offset);
                assert_eq!(mailbox.reader_state(), &reader);
                mailbox.finish_search(&next, result);
            } else {
                let next = mailbox.load_more(10).unwrap();
                let waiting = pagination_frame(&context, &mailbox, &mut state, Default::default());
                assert_eq!(waiting.offset, before.offset);
                assert_eq!(mailbox.reader_state(), &reader);
                mailbox.finish_page(next.id, result);
            }
            let after = pagination_frame(&context, &mailbox, &mut state, Default::default());
            assert_eq!(after.offset, before.offset);
            assert_eq!(after.subjects["p44"], before.subjects["p44"]);
            assert_eq!(mailbox.reader_state(), &reader);
            assert_eq!(mailbox.has_more(), failed);
        }
    }
}

#[test]
fn interleaved_pages_and_refreshes_keep_the_first_visible_row_in_place() {
    for refreshing in [false, true] {
        let mut mailbox = pagination_mailbox(false);
        let (context, mut state, frame) = pagination_view(&mailbox);
        set_list_offset(&context, &state, frame.offset - 17.25);
        let before = pagination_frame(&context, &mailbox, &mut state, Default::default());
        let request = if refreshing {
            mailbox.refresh(10)
        } else {
            mailbox.load_more(10)
        }
        .unwrap();
        let mut page = if refreshing {
            pagination_page(0, 49, 120)
        } else {
            pagination_page(50, 1, 120)
        };
        page.conversations
            .insert(0, pagination_row("overlap", 1001));
        mailbox.finish_page(request.id, Ok(page));
        let after = pagination_frame(&context, &mailbox, &mut state, Default::default());
        assert_eq!(after.offset, before.offset + row_pitch(1.0));
        assert_eq!(after.subjects["p44"], before.subjects["p44"]);
        assert_eq!(mailbox.selected_conversation(), Some("p40"));
    }
}

#[test]
fn background_split_keeps_the_next_visible_row_when_the_first_is_replaced() {
    let mut mailbox = pagination_mailbox(false);
    let (context, mut state, before) = pagination_view(&mailbox);
    mailbox.split_conversation(
        &Folder::INBOX,
        "p44",
        vec![
            pagination_row("split-a", 1002),
            pagination_row("split-b", 1001),
        ],
    );
    let after = pagination_frame(&context, &mailbox, &mut state, Default::default());
    assert_eq!(after.subjects["p45"], before.subjects["p45"]);
    assert_eq!(mailbox.selected_conversation(), Some("p40"));
}

#[test]
fn a_keyboard_step_scrolls_the_list_only_as_far_as_the_row() {
    let mailbox = pagination_mailbox(false);
    let context = egui::Context::default();
    theme::install(&context);
    context.all_styles_mut(|style| style.scroll_animation = egui::style::ScrollAnimation::none());
    let mut state = UiState::default();
    // The scroll lands on the pass after the request, and the rows are
    // drawn where it left them on the one after that.
    let mut reveal = |row: &str| {
        state.reveal_conversation = Some(row.into());
        for _ in 0..2 {
            pagination_frame(&context, &mailbox, &mut state, Default::default());
        }
        pagination_frame(&context, &mailbox, &mut state, Default::default())
    };

    // A row already in view leaves the list where it is.
    assert_eq!(reveal("p5").offset, 0.0);
    // One below the view comes up to its bottom edge, not to the middle.
    let below = reveal("p9");
    assert!(below.offset > 0.0);
    assert!(
        below.subjects["p9"] > 480.0 * 0.75,
        "p9 was scrolled to {}",
        below.subjects["p9"]
    );
}

#[test]
fn explicit_navigation_takes_precedence_over_the_saved_viewport() {
    let mut mailbox = pagination_mailbox(false);
    let (context, mut state, _) = pagination_view(&mailbox);
    let next = mailbox.load_more(10).unwrap();
    mailbox.finish_page(
        next.id,
        Ok(ConversationPage {
            conversations: vec![pagination_row("overlap", 1001)],
            total: 120,
            inspect_candidates: Vec::new(),
        }),
    );
    state.reveal_conversation = Some("overlap".into());
    pagination_frame(&context, &mailbox, &mut state, Default::default());
    let after = pagination_frame(&context, &mailbox, &mut state, Default::default());
    assert_eq!(after.offset, 0.0);
    assert!(state.reveal_conversation.is_none());
}

#[test]
fn saved_viewport_does_not_apply_to_another_folder_or_search() {
    let mut mailbox = pagination_mailbox(false);
    let (context, state, _) = pagination_view(&mailbox);
    let saved = state.conversation_scroll.unwrap();
    mailbox.set_search_query("p4".into());
    assert!(
        saved
            .offset_after_update(&mailbox, saved.scroll_id)
            .is_none()
    );
    mailbox.set_search_query(String::new());
    mailbox.select_folder(Folder::System(MailFolder::Sent), 10);
    assert!(
        saved
            .offset_after_update(&mailbox, saved.scroll_id)
            .is_none()
    );
    drop(context);
}

fn inspected_page_members(parent: i64) -> Vec<ConversationSummary> {
    [0, 1]
        .map(|offset| ConversationSummary {
            kind: SummaryKind::Message,
            ..pagination_row(&format!("m{parent}-{offset}"), 1000 - parent - offset)
        })
        .into_iter()
        .collect()
}

#[test]
fn startup_inspection_keeps_an_untouched_list_at_the_top() {
    let mut mailbox = pagination_mailbox(false);
    let context = egui::Context::default();
    theme::install(&context);
    let mut state = UiState::default();
    let before = pagination_frame(&context, &mailbox, &mut state, Default::default());
    mailbox.split_conversation(&Folder::INBOX, "p0", inspected_page_members(0));
    let after = pagination_frame(&context, &mailbox, &mut state, Default::default());
    assert_eq!(before.offset, 0.0);
    assert_eq!(after.offset, 0.0);
    assert!(after.subjects.contains_key("m0-0"));
}

#[test]
fn a_new_mailbox_view_starts_at_the_top_even_with_old_native_scroll_state() {
    let mailbox = pagination_mailbox(false);
    let (context, mut state, before) = pagination_view(&mailbox);
    assert!(before.offset > 0.0);
    state.conversation_scroll = None;
    let fresh = pagination_frame(&context, &mailbox, &mut state, Default::default());
    assert_eq!(fresh.offset, 0.0);
    assert!(fresh.subjects.contains_key("p0"));
}

#[test]
fn first_inspection_keeps_its_conversation_at_the_same_position_in_a_scrolled_list() {
    let mut mailbox = pagination_mailbox(false);
    let (context, mut state, before) = pagination_view(&mailbox);
    mailbox.split_conversation(&Folder::INBOX, "p44", inspected_page_members(44));
    let after = pagination_frame(&context, &mailbox, &mut state, Default::default());
    assert_eq!(after.offset, before.offset);
    assert_eq!(after.subjects["m44-0"], before.subjects["p44"]);
}

#[test]
fn repeated_refresh_and_reinspection_keep_top_middle_and_bottom_without_duplicates() {
    for parent in [0, 20, 45] {
        let mut mailbox = pagination_mailbox(false);
        let id = format!("p{parent}");
        mailbox.split_conversation(&Folder::INBOX, &id, inspected_page_members(parent));
        let (context, mut state, _) = pagination_view(&mailbox);
        set_list_offset(&context, &state, parent as f32 * row_pitch(1.0));
        let before = pagination_frame(&context, &mailbox, &mut state, Default::default());
        for request in 20..24 {
            let refresh = mailbox.refresh(request).unwrap();
            let waiting = pagination_frame(&context, &mailbox, &mut state, Default::default());
            assert_eq!(waiting.offset, before.offset);
            let mut page = pagination_page(0, 50, 120);
            page.conversations[parent as usize].unread = request % 2 == 0;
            page.conversations[parent as usize].starred = request % 2 != 0;
            mailbox.finish_page(refresh.id, Ok(page));
            let refreshed = pagination_frame(&context, &mailbox, &mut state, Default::default());
            assert_eq!(refreshed.offset, before.offset);
            mailbox.split_conversation(&Folder::INBOX, &id, inspected_page_members(parent));
            let after = pagination_frame(&context, &mailbox, &mut state, Default::default());
            assert_eq!(after.offset, before.offset);
            assert_eq!(
                after.subjects[&format!("m{parent}-0")],
                before.subjects[&format!("m{parent}-0")]
            );
            assert_eq!(mailbox.visible_count(), 51);
            assert_eq!(
                mailbox
                    .visible_conversations()
                    .map(|row| &row.id)
                    .collect::<std::collections::HashSet<_>>()
                    .len(),
                51
            );
        }
    }
}

#[test]
fn changed_group_retains_the_original_message_anchor_until_reinspection() {
    let mut mailbox = pagination_mailbox(false);
    mailbox.split_conversation(&Folder::INBOX, "p20", inspected_page_members(20));
    let (context, mut state, _) = pagination_view(&mailbox);
    set_list_offset(&context, &state, 21.0 * row_pitch(1.0));
    let before = pagination_frame(&context, &mailbox, &mut state, Default::default());
    let refresh = mailbox.refresh(20).unwrap();
    let mut page = pagination_page(0, 50, 120);
    page.conversations[20].message_count += 1;
    mailbox.finish_page(refresh.id, Ok(page));
    pagination_frame(&context, &mailbox, &mut state, Default::default());
    pagination_frame(&context, &mailbox, &mut state, Default::default());
    mailbox.split_conversation(&Folder::INBOX, "p20", inspected_page_members(20));
    let after = pagination_frame(&context, &mailbox, &mut state, Default::default());
    assert_eq!(after.offset, before.offset);
    assert_eq!(after.subjects["m20-1"], before.subjects["m20-1"]);
}

#[test]
fn settings_button_is_neutral_and_soft_violet_while_settings_is_open() {
    fn rects(shape: &egui::epaint::Shape, found: &mut Vec<(Color32, Stroke)>) {
        match shape {
            egui::epaint::Shape::Rect(rect) => found.push((rect.fill, rect.stroke)),
            egui::epaint::Shape::Vec(shapes) => {
                for shape in shapes {
                    rects(shape, found);
                }
            }
            _ => {}
        }
    }

    for appearance in [
        crate::settings::Appearance::Dark,
        crate::settings::Appearance::Light,
    ] {
        for selected in [false, true] {
            let context = egui::Context::default();
            theme::install(&context);
            theme::apply(&context, appearance);
            let render = |input| {
                let mut button = egui::Rect::NOTHING;
                // At rest, under the pointer and pressed.
                let mut expected = [Color32::PLACEHOLDER; 3];
                let output = context.run_ui(input, |ui| {
                    ui.set_width(240.0);
                    let widgets = &ui.visuals().widgets;
                    expected = if selected {
                        [theme::colors(ui).accent_soft; 3]
                    } else {
                        [
                            widgets.inactive.weak_bg_fill,
                            widgets.hovered.weak_bg_fill,
                            widgets.active.weak_bg_fill,
                        ]
                    };
                    button = settings_button(ui, selected).rect;
                });
                let mut found = Vec::new();
                for clipped in &output.shapes {
                    rects(&clipped.shape, &mut found);
                }
                output.drop_without_applying_deltas();
                // No violet outline, which read as a focus ring.
                assert!(
                    found
                        .iter()
                        .all(|(_, stroke)| stroke.color != theme::ACCENT),
                    "{appearance:?}, {selected}"
                );
                (button, found, expected)
            };

            let (button, idle, expected) = render(egui::RawInput::default());
            assert!(
                idle.iter().any(|(fill, _)| *fill == expected[0]),
                "{appearance:?}, {selected}"
            );
            let position = button.center();
            let hover = || egui::RawInput {
                events: vec![egui::Event::PointerMoved(position)],
                ..Default::default()
            };
            render(hover());
            let (_, hovered, _) = render(hover());
            assert!(
                hovered.iter().any(|(fill, _)| *fill == expected[1]),
                "{appearance:?}, {selected}"
            );

            render(egui::RawInput {
                events: vec![egui::Event::PointerButton {
                    pos: position,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::default(),
                }],
                ..Default::default()
            });
            let (_, pressed, _) = render(egui::RawInput::default());
            assert!(
                pressed.iter().any(|(fill, _)| *fill == expected[2]),
                "{appearance:?}, {selected}"
            );
        }
    }
}

#[test]
fn settings_replaces_mail_panes_and_preserves_their_split() {
    fn contains_text(shape: &egui::epaint::Shape, text: &str) -> bool {
        match shape {
            egui::epaint::Shape::Text(label) => label.galley.text() == text,
            egui::epaint::Shape::Vec(shapes) => {
                shapes.iter().any(|shape| contains_text(shape, text))
            }
            _ => false,
        }
    }

    let (mut app, _) = App::boot(true, Settings::default());
    let _ = app.update(Message::ShowSettings(true));
    let mut state = UiState::default();
    let mut messages = Vec::new();
    let original_split = app.panels().conversations;
    let context = egui::Context::default();
    theme::install(&context);
    let output = context.run_ui(
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(820.0, 480.0),
            )),
            ..Default::default()
        },
        |root| {
            show(root, &app, &mut state, &mut messages);
        },
    );
    assert!(
        output
            .shapes
            .iter()
            .any(|clipped| { contains_text(&clipped.shape, "Back to mail") })
    );
    assert!(messages.iter().all(|message| {
        !matches!(message, Message::PanelsResized(panels) if panels.conversations != original_split)
    }));
    output.drop_without_applying_deltas();
}

#[test]
fn a_right_click_on_a_row_offers_its_actions_without_opening_it() {
    let (mut app, _) = App::boot(true, Settings::default());
    let _ = app.update(Message::ConversationsLoaded(
        1,
        Ok(ConversationPage {
            conversations: vec![
                pagination_row("demo-3", 1000),
                pagination_row("demo-4", 900),
            ],
            total: 2,
            inspect_candidates: Vec::new(),
        }),
    ));
    let context = egui::Context::default();
    theme::install(&context);
    let mut state = UiState::default();
    let size = egui::vec2(1100.0, 700.0);
    let mut frame = |events: Vec<egui::Event>| {
        mailbox_frame(
            &context,
            &app,
            &mut state,
            size,
            egui::RawInput {
                events,
                ..Default::default()
            },
        )
    };
    let click = click_events;

    let (_, shapes) = frame(Vec::new());
    let row = visible_text_rect(&shapes, "demo-4").expect("the second row");
    let (asked, _) = frame(click(row.center(), egui::PointerButton::Secondary));
    assert!(asked.is_empty(), "a right click opens nothing");
    let mut shapes = Vec::new();
    for _ in 0..3 {
        shapes = frame(Vec::new()).1;
    }
    for item in [
        "Archive",
        "Move to Spam",
        "Delete (move to Trash)",
        "Mark as unread",
        "Add star",
    ] {
        assert!(
            visible_text_rect(&shapes, item).is_some(),
            "{item} is missing"
        );
    }
    assert!(
        shapes.iter().any(|clipped| matches!(&clipped.shape,
                egui::epaint::Shape::Rect(rect)
                    if rect.stroke.color == theme::ACCENT && rect.rect.contains(row.center()))),
        "the row the menu belongs to is outlined"
    );

    // The sidebar has an Archive too; the menu is drawn above it, last.
    let archive = shapes
        .iter()
        .rev()
        .find_map(|clipped| crate::ui::test_support::shape_text_rect(&clipped.shape, "Archive"))
        .unwrap();
    let (asked, _) = frame(click(archive.center(), egui::PointerButton::Primary));
    assert!(
        matches!(
            asked.as_slice(),
            [Message::ApplyRowAction(id, crate::mail::MailAction::MoveTo(to))]
                if id == "demo-4" && *to == Folder::System(MailFolder::Archive)
        ),
        "Archive should act on the row that was clicked"
    );
}

#[test]
fn the_compact_reader_opens_only_with_a_conversation_to_read() {
    let (mut app, _) = App::boot(true, Settings::default());
    let _ = app.update(Message::ConversationsLoaded(
        1,
        Ok(ConversationPage {
            conversations: vec![pagination_row("demo-3", 1000)],
            total: 1,
            inspect_candidates: Vec::new(),
        }),
    ));
    let context = egui::Context::default();
    theme::install(&context);
    let size = egui::vec2(469.0, 700.0);
    let mut state = UiState {
        compact_view: CompactView::Reader,
        ..Default::default()
    };

    mailbox_frame(&context, &app, &mut state, size, Default::default());
    assert_eq!(state.compact_view, CompactView::Mail, "nothing to read");

    let _ = app.update(Message::SelectConversation("demo-3".into()));
    state.compact_view = CompactView::Reader;
    mailbox_frame(&context, &app, &mut state, size, Default::default());
    assert_eq!(state.compact_view, CompactView::Reader);
}

#[test]
fn the_offer_to_undo_sits_under_the_list_it_was_made_from() {
    let (mut app, _) = App::boot(true, Settings::default());
    let _ = app.update(Message::ConversationsLoaded(
        1,
        Ok(ConversationPage {
            conversations: vec![
                pagination_row("demo-3", 1000),
                pagination_row("demo-4", 900),
            ],
            total: 2,
            inspect_candidates: Vec::new(),
        }),
    ));
    let _ = app.update(Message::SelectConversation("demo-3".into()));
    let _ = app.update(Message::ApplyAction(crate::mail::MailAction::MoveTo(
        Folder::System(MailFolder::Archive),
    )));
    let context = egui::Context::default();
    theme::install(&context);
    let mut state = UiState::default();
    let size = egui::vec2(1100.0, 700.0);
    let mut shapes = Vec::new();
    for _ in 0..3 {
        (_, shapes) = mailbox_frame(&context, &app, &mut state, size, Default::default());
    }

    let notice = visible_text_rect(&shapes, "Moved to Archive.").expect("an offer to undo");
    let list = refresh_icon(&shapes);
    let search = visible_text_rect(&shapes, "Search mail…").expect("the list's search");
    // Between the list's left edge, near its search text, and its Refresh.
    assert!(
        search.left() - 40.0 < notice.left() && notice.right() < list.right() + 20.0,
        "the notice at {notice:?} leaves the list column"
    );
}

#[test]
fn undo_answers_while_the_list_refreshes() {
    let (mut app, _) = App::boot(true, Settings::default());
    let _ = app.update(Message::ConversationsLoaded(
        1,
        Ok(ConversationPage {
            conversations: vec![pagination_row("demo-3", 1000)],
            total: 1,
            inspect_candidates: Vec::new(),
        }),
    ));
    let _ = app.update(Message::SelectConversation("demo-3".into()));
    let _ = app.update(Message::ApplyAction(crate::mail::MailAction::MoveTo(
        Folder::System(MailFolder::Archive),
    )));
    let _ = app.update(Message::RefreshMailbox);
    assert!(matches!(
        app.mailbox().unwrap().status(),
        ListStatus::Refreshing(_)
    ));
    let context = egui::Context::default();
    theme::install(&context);
    let mut state = UiState::default();
    let size = egui::vec2(1100.0, 700.0);
    let mut shapes = Vec::new();
    for _ in 0..3 {
        (_, shapes) = mailbox_frame(&context, &app, &mut state, size, Default::default());
    }
    let undo = visible_text_rect(&shapes, "Undo")
        .expect("the offer's Undo")
        .center();

    let click = egui::RawInput {
        events: click_events(undo, egui::PointerButton::Primary),
        ..Default::default()
    };
    let (asked, _) = mailbox_frame(&context, &app, &mut state, size, click);
    assert!(
        asked
            .iter()
            .any(|message| matches!(message, Message::UndoMove)),
        "Undo waited for the refresh"
    );
}

#[test]
fn an_offer_to_undo_stays_on_screen_while_settings_is_open() {
    let (mut app, _) = App::boot(true, Settings::default());
    // A row the demo account has, so the demo can move it.
    let _ = app.update(Message::ConversationsLoaded(
        1,
        Ok(ConversationPage {
            conversations: vec![pagination_row("demo-3", 1000)],
            total: 1,
            inspect_candidates: Vec::new(),
        }),
    ));
    let _ = app.update(Message::SelectConversation("demo-3".into()));
    let _ = app.update(Message::ApplyAction(crate::mail::MailAction::MoveTo(
        Folder::System(MailFolder::Archive),
    )));
    assert!(app.mailbox().unwrap().undo().is_some());
    let _ = app.update(Message::ShowSettings(true));

    // Wide and compact windows. A new area shows from its second frame.
    for size in [egui::vec2(1100.0, 700.0), egui::vec2(469.0, 700.0)] {
        let context = egui::Context::default();
        theme::install(&context);
        let mut state = UiState::default();
        let mut shapes = Vec::new();
        for _ in 0..3 {
            (_, shapes) = mailbox_frame(&context, &app, &mut state, size, Default::default());
        }
        assert!(
            visible_text_rect(&shapes, "Moved to Archive.").is_some(),
            "no offer to undo at {size:?}"
        );
    }
}

#[test]
fn new_message_text_is_centered_in_its_button() {
    let context = egui::Context::default();
    let mut centers = (0.0, 0.0);

    context
        .run_ui(egui::RawInput::default(), |ui| {
            ui.set_width(240.0);
            let button = new_message_button(ui);
            centers = (
                button.response.rect.center().x,
                button
                    .rect(egui::IdSalt::new(NEW_MESSAGE_LABEL_ID))
                    .expect("new message label")
                    .center()
                    .x,
            );
        })
        .drop_without_applying_deltas();

    assert!((centers.0 - centers.1).abs() <= 0.5);
}

#[test]
fn selected_folder_name_gets_an_extra_text_pass() {
    fn text_shapes(shape: &egui::epaint::Shape) -> usize {
        match shape {
            egui::epaint::Shape::Text(_) => 1,
            egui::epaint::Shape::Vec(shapes) => shapes.iter().map(text_shapes).sum(),
            _ => 0,
        }
    }

    let render = |selected| {
        let current = if selected {
            Folder::INBOX
        } else {
            Folder::System(MailFolder::Drafts)
        };
        let (mailbox, _) = Mailbox::open(current, 50, 1, 2);
        let context = egui::Context::default();
        let mut output = context.run_ui(egui::RawInput::default(), |ui| {
            ui.set_width(240.0);
            folder_button(
                ui,
                &mailbox,
                Some(mailbox.folder()),
                Folder::INBOX,
                crate::mail::PlaceLook::default(),
                &mut Vec::new(),
            );
        });
        let count = output
            .shapes
            .iter()
            .map(|shape| text_shapes(&shape.shape))
            .sum::<usize>();
        output.textures_delta.clear();
        count
    };

    assert_eq!(render(true), render(false) + 1);
}

/// The fills of every rectangle in one pass's shapes.
fn rect_fills(output: &egui::FullOutput) -> Vec<(Color32, Stroke)> {
    fn collect(shape: &egui::epaint::Shape, found: &mut Vec<(Color32, Stroke)>) {
        match shape {
            egui::epaint::Shape::Rect(rect) => found.push((rect.fill, rect.stroke)),
            egui::epaint::Shape::Vec(shapes) => {
                for shape in shapes {
                    collect(shape, found);
                }
            }
            _ => {}
        }
    }
    let mut found = Vec::new();
    for clipped in &output.shapes {
        collect(&clipped.shape, &mut found);
    }
    found
}

#[test]
fn a_folder_under_the_pointer_takes_a_quiet_tint() {
    for appearance in [
        crate::settings::Appearance::Dark,
        crate::settings::Appearance::Light,
    ] {
        let context = egui::Context::default();
        theme::install(&context);
        theme::apply(&context, appearance);
        let (mailbox, _) = Mailbox::open(Folder::INBOX, 50, 1, 2);
        let drafts = Folder::System(MailFolder::Drafts);
        let render = |input| {
            let mut place = egui::Rect::NOTHING;
            let mut tint = Color32::PLACEHOLDER;
            let output = context.run_ui(input, |ui| {
                ui.set_width(240.0);
                tint = theme::colors(ui).sidebar_hover;
                folder_button(
                    ui,
                    &mailbox,
                    Some(mailbox.folder()),
                    drafts.clone(),
                    crate::mail::PlaceLook::default(),
                    &mut Vec::new(),
                );
                place = ui.min_rect();
            });
            let fills = rect_fills(&output);
            output.drop_without_applying_deltas();
            (place, fills, tint)
        };

        let (place, fills, tint) = render(egui::RawInput::default());
        assert!(
            !fills.iter().any(|(fill, _)| *fill == tint),
            "{appearance:?}"
        );
        let hover = || egui::RawInput {
            events: vec![egui::Event::PointerMoved(place.center())],
            ..Default::default()
        };
        render(hover());
        let (_, fills, _) = render(hover());
        assert!(
            fills
                .iter()
                .any(|(fill, stroke)| *fill == tint && stroke.is_empty()),
            "{appearance:?}: {fills:?}"
        );
    }
}

#[test]
fn an_open_settings_page_leaves_no_folder_marked_as_chosen() {
    let context = egui::Context::default();
    theme::install(&context);
    let (mailbox, _) = Mailbox::open(Folder::INBOX, 50, 1, 2);
    let render = |current| {
        let mut soft = Color32::PLACEHOLDER;
        let output = context.run_ui(egui::RawInput::default(), |ui| {
            ui.set_width(240.0);
            soft = theme::colors(ui).accent_soft;
            folder_button(
                ui,
                &mailbox,
                current,
                Folder::INBOX,
                crate::mail::PlaceLook::default(),
                &mut Vec::new(),
            );
        });
        let marked = rect_fills(&output).iter().any(|(fill, _)| *fill == soft);
        output.drop_without_applying_deltas();
        marked
    };

    assert!(render(Some(mailbox.folder())));
    assert!(!render(None));
}

#[test]
fn search_scope_says_what_the_list_is_showing() {
    let narrowing = search_scope_label(None, false, 50);
    assert!(narrowing.contains("50 loaded conversations"));
    assert!(narrowing.contains("Enter"));
    assert!(search_scope_label(None, false, 1).contains("1 loaded conversation "));
    let found = search_scope_label(Some("invoice"), false, 50);
    assert!(found.contains("invoice"));
    assert!(!found.contains("Enter"));
    // Results from this device's index say so.
    let on_device = search_scope_label(Some("invoice"), true, 50);
    assert!(
        on_device.contains("this device's search index"),
        "{on_device}"
    );
    assert!(on_device.contains("invoice"));
    assert!(device_index_label(DeviceIndex::Missing).contains("no search index"));
    assert!(device_index_label(DeviceIndex::Unreadable).contains("could not be read"));
}

#[test]
fn times_are_formatted_relative_to_now() {
    let utc = |y, m, d, h, min| {
        date(y, m, d)
            .at(h, min, 0, 0)
            .to_zoned_datetime(TimeZone::UTC)
            .unwrap()
    };
    let now = utc(2026, 9, 11, 18, 0);
    let at = |y, m, d, h, min| utc(y, m, d, h, min).timestamp().as_second();
    assert_eq!(format_time(at(2026, 9, 11, 9, 5), &now), "09:05");
    assert_eq!(format_time(at(2026, 9, 10, 23, 59), &now), "Yesterday");
    assert_eq!(format_time(at(2026, 9, 10, 0, 0), &now), "Yesterday");
    assert_eq!(format_time(at(2026, 9, 9, 23, 59), &now), "Sep 9");
    assert_eq!(format_time(at(2026, 3, 2, 9, 5), &now), "Mar 2");
    assert_eq!(format_time(at(2025, 12, 31, 9, 5), &now), "2025-12-31");
    // Yesterday wins over last year's date on the first of January.
    let new_year = utc(2027, 1, 1, 8, 0);
    assert_eq!(format_time(at(2026, 12, 31, 22, 0), &new_year), "Yesterday");

    // The day is the reader's own: late on the 10th in UTC is already the
    // 11th two hours to the east.
    let now_east = now.with_time_zone(jiff::tz::offset(2).to_time_zone());
    assert_eq!(format_time(at(2026, 9, 10, 23, 30), &now_east), "01:30");
    assert_eq!(format_time(at(2026, 9, 9, 23, 30), &now_east), "Yesterday");
    // A time no date can hold shows nothing.
    assert_eq!(format_time(i64::MAX, &now), "");
}

#[test]
fn a_bottom_notice_expires_and_a_new_one_gets_its_own_time() {
    let moved = |row_id: &str| crate::app::MovedRow {
        row_id: row_id.into(),
        kind: crate::mail::SummaryKind::Conversation,
        from: Folder::INBOX,
        row: None,
    };
    let offer = crate::app::UndoMove {
        rows: vec![moved("first")],
        to: Folder::System(MailFolder::Trash),
    };
    let undo = BottomNotice::Undo(Box::new(offer.clone()));
    let mut state = UiState::default();
    let remaining = |state: &mut UiState, notice: &BottomNotice, now| {
        notice_remaining(
            state,
            notice,
            now,
            Pointer::Away,
            std::time::Duration::from_secs(6),
        )
    };

    assert_eq!(
        remaining(&mut state, &undo, 10.0),
        Some(std::time::Duration::from_secs(6))
    );
    assert_eq!(
        remaining(&mut state, &undo, 15.0),
        Some(std::time::Duration::from_secs(1))
    );
    assert_eq!(remaining(&mut state, &undo, 16.0), None);

    let next = BottomNotice::Undo(Box::new(crate::app::UndoMove {
        rows: vec![moved("second")],
        ..offer
    }));
    assert_eq!(
        remaining(&mut state, &next, 16.0),
        Some(std::time::Duration::from_secs(6))
    );
    let sent = BottomNotice::Confirmation(Notice::Sent);
    assert_eq!(
        remaining(&mut state, &sent, 17.0),
        Some(std::time::Duration::from_secs(6))
    );
}

#[test]
fn mail_deleted_on_its_own_is_told_with_how_much_went() {
    let (mailbox, _) = Mailbox::open(Folder::INBOX, 50, 1, 2);
    let context = egui::Context::default();
    theme::install(&context);
    let shown = |notice: Notice| {
        let notice = BottomNotice::Confirmation(notice);
        let output = context.run_ui(egui::RawInput::default(), |ui| {
            notice_content(ui, &notice, &mailbox, &mut Vec::new());
        });
        let shapes = output.shapes.clone();
        output.drop_without_applying_deltas();
        shapes
    };

    text_rect(
        &shown(Notice::AutoDeleted(1)),
        "Automatically deleted 1 message from Trash and Spam.",
    );
    text_rect(
        &shown(Notice::AutoDeleted(12)),
        "Automatically deleted 12 messages from Trash and Spam.",
    );
    text_rect(
        &shown(Notice::AutoDeleteFailed),
        "Not all the mail due to go from Trash and Spam could be deleted. The next check tries again.",
    );
}

#[test]
fn a_saved_file_is_confirmed_with_a_way_to_show_it() {
    let path = std::path::PathBuf::from("/tmp/report.pdf");
    let notice = BottomNotice::Confirmation(Notice::Saved(path.clone()));
    let (mailbox, _) = Mailbox::open(Folder::INBOX, 50, 1, 2);
    let context = egui::Context::default();
    theme::install(&context);
    let frame = |events: Vec<egui::Event>| {
        let mut messages = Vec::new();
        let output = context.run_ui(
            egui::RawInput {
                events,
                ..Default::default()
            },
            |ui| notice_content(ui, &notice, &mailbox, &mut messages),
        );
        let shapes = output.shapes.clone();
        output.drop_without_applying_deltas();
        (shapes, messages)
    };

    let (shapes, _) = frame(Vec::new());
    text_rect(&shapes, "Saved report.pdf.");
    let reveal = text_rect(&shapes, REVEAL_LABEL).center();
    let (_, asked) = frame(click_events(reveal, egui::PointerButton::Primary));

    assert!(matches!(
        asked.as_slice(),
        [Message::RevealAttachment(shown)] if *shown == path
    ));
}

#[test]
fn a_newer_release_is_announced_with_a_way_to_its_page() {
    let version = crate::releases::Version::parse("999.0.0").unwrap();
    let notice = BottomNotice::Confirmation(Notice::UpdateAvailable(version));
    let (mailbox, _) = Mailbox::open(Folder::INBOX, 50, 1, 2);
    let context = egui::Context::default();
    theme::install(&context);
    let frame = |events: Vec<egui::Event>| {
        let mut messages = Vec::new();
        let output = context.run_ui(
            egui::RawInput {
                events,
                ..Default::default()
            },
            |ui| notice_content(ui, &notice, &mailbox, &mut messages),
        );
        let shapes = output.shapes.clone();
        output.drop_without_applying_deltas();
        (shapes, messages)
    };

    let (shapes, _) = frame(Vec::new());
    text_rect(&shapes, "Ruston Mail 999.0.0 is available.");
    let download = text_rect(&shapes, "Download").center();
    let (_, asked) = frame(click_events(download, egui::PointerButton::Primary));

    assert!(matches!(asked.as_slice(), [Message::OpenReleasePage]));
}

#[tokio::test]
async fn a_sent_message_is_confirmed_at_the_foot_while_the_pointer_rests_there() {
    let (mut app, _) = App::boot(true, Settings::default());
    let _ = app.update(Message::OpenCompose);
    for (field, value) in [
        (crate::app::ComposeField::To, "ana@example.org"),
        (crate::app::ComposeField::Subject, "Plans"),
        (crate::app::ComposeField::Body, "See you there"),
    ] {
        let _ = app.update(Message::ComposeChanged(field, value.into()));
    }
    for effect in app.update(Message::Send).into_iter() {
        if let crate::app::Effect::Future(sending) = effect {
            let sent = sending.await;
            let _ = app.update(sent);
        }
    }
    assert_eq!(app.notice(), Some(&Notice::Sent));

    let context = egui::Context::default();
    theme::install(&context);
    let mut state = UiState::default();
    let size = egui::vec2(1100.0, 700.0);
    let at = |time: f64, events: Vec<egui::Event>| egui::RawInput {
        time: Some(time),
        events,
        ..Default::default()
    };
    let mut shapes = Vec::new();
    for _ in 0..2 {
        (_, shapes) = mailbox_frame(&context, &app, &mut state, size, at(1.0, Vec::new()));
    }
    let notice = visible_text_rect(&shapes, "Message sent.").expect("a confirmation");

    // Past its own time, the pointer on it keeps it.
    let rest = vec![egui::Event::PointerMoved(notice.center())];
    let (asked, shapes) = mailbox_frame(&context, &app, &mut state, size, at(9.0, rest));
    assert!(
        !asked
            .iter()
            .any(|message| matches!(message, Message::DismissNotice(_)))
    );
    assert!(visible_text_rect(&shapes, "Message sent.").is_some());

    let away = vec![egui::Event::PointerGone];
    let (asked, _) = mailbox_frame(&context, &app, &mut state, size, at(16.0, away));
    assert!(
        asked
            .iter()
            .any(|message| matches!(message, Message::DismissNotice(Notice::Sent)))
    );
}

#[test]
fn a_bottom_notice_keeps_within_its_list_or_the_window_however_narrow() {
    let (mut app, _) = App::boot(true, Settings::default());
    // A newer release with a long number: the widest notice whose words are
    // the app's own.
    let _ = app.update(Message::SetCheckForUpdates(true));
    let _ = app.update(Message::UpdatesChecked(crate::releases::Version::parse(
        "10.20.300",
    )));
    let words = "Ruston Mail 10.20.300 is available.";
    let context = egui::Context::default();
    theme::install(&context);
    // Three narrow columns, one column, and the smallest window at the
    // largest zoom.
    for size in [
        egui::vec2(700.0, 600.0),
        egui::vec2(560.0, 600.0),
        egui::vec2(240.0, 210.0),
    ] {
        let mut state = UiState::default();
        let mut shapes = Vec::new();
        for _ in 0..3 {
            (_, shapes) =
                mailbox_frame(&context, &app, &mut state, size, egui::RawInput::default());
        }
        let notice = context
            .memory(|memory| memory.area_rect(egui::Id::unique("bottom-notice")))
            .expect("the notice is drawn");
        let room = if compact_layout(size.x, MIN_PANEL_WIDTH) {
            egui::Rect::from_min_size(egui::Pos2::ZERO, size)
        } else {
            egui::containers::panel::PanelState::load(&context, panel_id(CONVERSATION_PANEL_ID))
                .expect("the list is drawn")
                .outer_rect
        };
        assert!(
            notice.left() >= room.left() && notice.right() <= room.right(),
            "at {size:?} the notice spans {:?}, past {:?}",
            notice.x_range(),
            room.x_range()
        );
        assert!(
            visible_text_rect(&shapes, words).is_some(),
            "at {size:?} its words are cut off"
        );
    }
}

#[test]
fn a_bottom_notice_over_settings_leaves_its_buttons_uncovered() {
    let (mut app, _) = App::boot(true, Settings::default());
    let _ = app.update(Message::SetCheckForUpdates(true));
    let _ = app.update(Message::UpdatesChecked(crate::releases::Version::parse(
        "10.20.300",
    )));
    let _ = app.update(Message::ShowSettings(true));
    let context = egui::Context::default();
    theme::install(&context);
    // Wide, three narrow columns, one column, the smallest window, and that
    // at the largest zoom.
    for size in [
        egui::vec2(1100.0, 700.0),
        egui::vec2(700.0, 600.0),
        egui::vec2(560.0, 600.0),
        egui::vec2(480.0, 420.0),
        egui::vec2(240.0, 210.0),
    ] {
        let mut state = UiState::default();
        let mut shapes = Vec::new();
        for _ in 0..3 {
            (_, shapes) =
                mailbox_frame(&context, &app, &mut state, size, egui::RawInput::default());
        }
        let notice = context
            .memory(|memory| memory.area_rect(egui::Id::unique("bottom-notice")))
            .expect("the notice is drawn");
        assert!(
            notice.left() >= 0.0 && notice.right() <= size.x,
            "at {size:?} the notice spans {:?}",
            notice.x_range()
        );
        let button = visible_text_rect(&shapes, "Back to mail")
            .unwrap_or_else(|| panic!("at {size:?} Back to mail is not drawn"));
        assert!(
            !button.intersects(notice),
            "at {size:?} the notice {notice:?} covers {button:?}"
        );
    }
}

#[test]
fn a_bottom_notice_stays_while_the_pointer_rests_on_it() {
    let sent = BottomNotice::Confirmation(Notice::Sent);
    let mut state = UiState::default();
    let lasts = std::time::Duration::from_secs(6);
    notice_remaining(&mut state, &sent, 1.0, Pointer::Away, lasts);

    // Past its own time, it is still there to be read.
    assert_eq!(
        notice_remaining(&mut state, &sent, 9.0, Pointer::OnNotice, lasts),
        Some(lasts)
    );
    // Once the pointer leaves, its time runs again from then.
    assert_eq!(
        notice_remaining(&mut state, &sent, 14.0, Pointer::Away, lasts),
        Some(std::time::Duration::from_secs(1))
    );
    assert_eq!(
        notice_remaining(&mut state, &sent, 15.0, Pointer::Away, lasts),
        None
    );
}

#[test]
fn a_bottom_notice_stays_as_long_as_settings_say() {
    let (mut app, _) = App::boot(true, Settings::default());
    let _ = app.update(Message::SetCheckForUpdates(true));
    let _ = app.update(Message::UpdatesChecked(crate::releases::Version::parse(
        "10.20.300",
    )));
    // Whether the notice is still there `after` seconds from when it showed.
    let stays = |app: &App, after: f64| {
        let context = egui::Context::default();
        theme::install(&context);
        let mut state = UiState::default();
        let size = egui::vec2(1100.0, 700.0);
        let at = |time| egui::RawInput {
            time: Some(time),
            ..Default::default()
        };
        let _ = mailbox_frame(&context, app, &mut state, size, at(1.0));
        let (asked, _) = mailbox_frame(&context, app, &mut state, size, at(1.0 + after));
        !asked
            .iter()
            .any(|message| matches!(message, Message::DismissNotice(_)))
    };

    // Five seconds, unless Settings say otherwise.
    assert!(stays(&app, 4.9));
    assert!(!stays(&app, 5.0));
    let _ = app.update(Message::SetNoticeSeconds(8));
    assert!(stays(&app, 7.9));
    assert!(!stays(&app, 8.0));
}

#[test]
fn a_notice_centers_its_words_on_its_button_or_puts_the_button_below_them() {
    let (mut app, _) = App::boot(true, Settings::default());
    let _ = app.update(Message::SetCheckForUpdates(true));
    let _ = app.update(Message::UpdatesChecked(crate::releases::Version::parse(
        "10.20.300",
    )));
    let words = "Ruston Mail 10.20.300 is available.";
    let context = egui::Context::default();
    theme::install(&context);
    // Room for the words and the button on one line, and the smallest window
    // at the largest zoom, where the words wrap.
    for (size, one_line) in [
        (egui::vec2(1100.0, 700.0), true),
        (egui::vec2(240.0, 210.0), false),
    ] {
        let mut state = UiState::default();
        let mut shapes = Vec::new();
        for _ in 0..3 {
            (_, shapes) =
                mailbox_frame(&context, &app, &mut state, size, egui::RawInput::default());
        }
        let text = visible_text_rect(&shapes, words).expect("the words are drawn");
        let button = visible_text_rect(&shapes, "Download").expect("the button is drawn");
        if one_line {
            assert!(
                (text.center().y - button.center().y).abs() <= 0.5,
                "at {size:?} the words {text:?} sit off the button's {button:?}"
            );
        } else {
            assert!(
                button.top() > text.bottom(),
                "at {size:?} the button {button:?} sits beside the words' last line {text:?}"
            );
        }
    }

    // The offer to undo, with the same line.
    let mut app = two_demo_rows();
    let _ = app.update(Message::SelectThrough("demo-3".into()));
    let _ = app.update(Message::SelectThrough("demo-4".into()));
    let _ = app.update(Message::ApplyAction(crate::mail::MailAction::MoveTo(
        Folder::System(MailFolder::Trash),
    )));
    let mut state = UiState::default();
    let mut shapes = Vec::new();
    for _ in 0..3 {
        (_, shapes) = mailbox_frame(
            &context,
            &app,
            &mut state,
            egui::vec2(1100.0, 700.0),
            Default::default(),
        );
    }
    let text = visible_text_rect(&shapes, "Moved 2 conversations to Trash.").expect("the offer");
    let button = visible_text_rect(&shapes, "Undo").expect("its button");
    assert!(
        (text.center().y - button.center().y).abs() <= 0.5,
        "the offer {text:?} sits off its button {button:?}"
    );
}

#[test]
fn a_long_folder_name_stays_on_one_row() {
    // Account folder names truncate rather than changing row height.
    let (mailbox, _) = Mailbox::open(Folder::INBOX, 50, 1, 2);
    let label = Folder::label(
        "kZ9",
        "A label whose name runs far past anything the sidebar is wide enough for",
    );
    let context = egui::Context::default();
    let mut used = egui::Rect::NOTHING;

    context
        .run_ui(egui::RawInput::default(), |ui| {
            ui.set_width(200.0);
            folder_button(
                ui,
                &mailbox,
                Some(mailbox.folder()),
                label.clone(),
                crate::mail::PlaceLook::default(),
                &mut Vec::new(),
            );
            used = ui.min_rect();
        })
        .drop_without_applying_deltas();

    assert_eq!(used.height(), FOLDER_HEIGHT, "the folder took extra rows");
    assert!(
        used.width() <= 200.0,
        "the sidebar grew to {} for one folder name",
        used.width()
    );
}

#[test]
fn a_row_is_exactly_the_height_the_list_places_it_at() {
    // Rendered and virtualized row heights must match.
    let conversation = ConversationSummary {
        subject: Some("A subject".into()),
        correspondents: Some("Alex Rivera".into()),
        time: Some(1_700_000_000),
        unread: true,
        starred: true,
        message_count: 3,
        has_attachments: true,
        ..summary("row")
    };
    let now = ZonedDateTime::now();
    // At every text size, since the row grows with its text.
    for scale in crate::settings::TEXT_SCALES {
        let context = egui::Context::default();
        theme::install(&context);
        theme::set_text_scale(&context, scale);
        let mut height = 0.0;
        context
            .run_ui(egui::RawInput::default(), |ui| {
                ui.set_width(320.0);
                height = conversation_row(ui, &conversation, &[], true, &now)
                    .rect
                    .height();
            })
            .drop_without_applying_deltas();

        assert_eq!(height, row_height(scale), "{scale}");
    }
    assert_eq!(row_height(1.0), ROW_HEIGHT);
}

#[test]
fn a_row_keeps_its_sender_above_its_subject_and_clear_of_its_time() {
    let name = "A sender whose name runs on and on, well past the time";
    let now = ZonedDateTime::now();
    // A full date, and the longest word the time column shows.
    let yesterday = now.timestamp().as_second() - 86_400;
    // At every text size, the lines keep apart and inside the row.
    for (timestamp, scale) in [1_700_000_000, yesterday]
        .into_iter()
        .flat_map(|timestamp| crate::settings::TEXT_SCALES.map(|scale| (timestamp, scale)))
    {
        let mut conversation = pagination_row("A subject", timestamp);
        conversation.correspondents = Some(name.into());
        let context = egui::Context::default();
        theme::install(&context);
        theme::set_text_scale(&context, scale);
        let mut row = egui::Rect::NOTHING;
        let output = context.run_ui(egui::RawInput::default(), |ui| {
            ui.set_width(320.0);
            row = conversation_row(ui, &conversation, &[], false, &now).rect;
        });
        let shapes = output.shapes.clone();
        output.drop_without_applying_deltas();

        let sender = visible_text_rect(&shapes, name).expect("the sender line");
        let subject = visible_text_rect(&shapes, "A subject").expect("the subject line");
        let time = visible_text_rect(&shapes, &format_time(timestamp, &now)).expect("the time");
        assert!(
            sender.bottom() <= subject.top(),
            "{scale}: {sender:?} {subject:?}"
        );
        assert!(
            row.top() <= sender.top() && subject.bottom() <= row.bottom(),
            "{scale}: {sender:?} {subject:?} outside {row:?}"
        );
        assert_eq!(sender.left(), subject.left());
        assert!(
            sender.right() <= time.left(),
            "{scale}: {sender:?} runs into {time:?}"
        );
    }
}

#[test]
fn unread_rows_are_brighter_than_rows_already_read() {
    let now = ZonedDateTime::now();
    for appearance in [
        crate::settings::Appearance::Dark,
        crate::settings::Appearance::Light,
    ] {
        let context = egui::Context::default();
        theme::install(&context);
        theme::apply(&context, appearance);
        let render = |unread: bool| {
            let conversation = ConversationSummary {
                subject: Some("Lunch on Friday".into()),
                correspondents: Some("Alex Rivera".into()),
                unread,
                ..summary("row")
            };
            let mut palette = (
                Color32::TRANSPARENT,
                Color32::TRANSPARENT,
                Color32::TRANSPARENT,
            );
            let output = context.run_ui(egui::RawInput::default(), |ui| {
                ui.set_width(320.0);
                conversation_row(ui, &conversation, &[], false, &now);
                palette = (
                    ui.visuals().strong_text_color(),
                    ui.visuals().text_color(),
                    theme::colors(ui).muted,
                );
            });
            let color_of = |line: &str| {
                output
                    .shapes
                    .iter()
                    .find_map(|clipped| match &clipped.shape {
                        egui::epaint::Shape::Text(text) if text.galley.text() == line => {
                            Some(text.galley.job.sections[0].format.color)
                        }
                        _ => None,
                    })
                    .unwrap_or_else(|| panic!("missing {line}"))
            };
            let lines = (color_of("Alex Rivera"), color_of("Lunch on Friday"));
            output.drop_without_applying_deltas();
            (lines, palette)
        };

        let ((sender, subject), (strong, normal, muted)) = render(true);
        assert_eq!(
            (sender, subject),
            (strong, normal),
            "unread, {appearance:?}"
        );
        let ((sender, subject), _) = render(false);
        assert_eq!((sender, subject), (normal, muted), "read, {appearance:?}");
        assert_ne!(strong, normal, "{appearance:?}");
    }
}

#[test]
fn a_row_marks_the_account_labels_it_carries_in_their_colors() {
    let colors = [
        Color32::from_rgb(0x3b, 0x82, 0xf6),
        Color32::from_rgb(0x22, 0xc5, 0x5e),
        Color32::from_rgb(0xf5, 0x9e, 0x0b),
        Color32::from_rgb(0xef, 0x44, 0x44),
        Color32::from_rgb(0x8b, 0x5c, 0xf6),
    ];
    let names = ["Work", "Family", "Travel", "Urgent", "Later"];
    let labels: Vec<RowLabel> = names
        .iter()
        .zip(colors)
        .map(|(name, color)| RowLabel {
            id: name,
            name,
            color,
            carried_by: &[],
        })
        .collect();
    let context = egui::Context::default();
    theme::install(&context);
    context.enable_accesskit();
    let now = ZonedDateTime::now();
    // The dots a row with `carried` draws, left to right, what the list
    // shows of its subject, the row's height, and what a screen reader hears.
    let render = |carried: &[&str]| {
        let conversation = ConversationSummary {
            subject: Some("Minutes of the planning meeting and the next steps".into()),
            starred: true,
            message_count: 7,
            labels: carried.iter().map(|id| (*id).to_owned()).collect(),
            ..pagination_row("row", 0)
        };
        let mut height = 0.0;
        let output = context.run_ui(egui::RawInput::default(), |ui| {
            ui.set_width(320.0);
            height = conversation_row(ui, &conversation, &labels, false, &now)
                .rect
                .height();
        });
        let mut dots: Vec<(f32, Color32)> = Vec::new();
        let mut subject = egui::Rect::NOTHING;
        let mut more = None;
        for clipped in &output.shapes {
            match &clipped.shape {
                egui::epaint::Shape::Circle(circle) if colors.contains(&circle.fill) => {
                    dots.push((circle.center.x, circle.fill));
                }
                egui::epaint::Shape::Text(text) => {
                    let rect = text.galley.rect.translate(text.pos.to_vec2());
                    let shown = text.galley.text();
                    if shown.starts_with("Minutes") {
                        subject = rect;
                    } else if shown.starts_with('+') {
                        more = Some((shown.to_owned(), rect));
                    }
                }
                _ => {}
            }
        }
        dots.sort_by(|a, b| a.0.total_cmp(&b.0));
        let heard = output
            .platform_output
            .accesskit_update
            .iter()
            .flat_map(|update| &update.nodes)
            .find_map(|(_, node)| {
                node.label()
                    .filter(|label| label.contains("Test sender"))
                    .map(str::to_owned)
            })
            .unwrap_or_default();
        output.drop_without_applying_deltas();
        (dots, subject, more, height, heard)
    };

    // Proton's own labels and folders get no dot; the account's come in the
    // sidebar's order, whatever order Proton gave them in.
    let (dots, subject, more, height, heard) = render(&["Travel", "0", "Work"]);
    let drawn: Vec<Color32> = dots.iter().map(|(_, color)| *color).collect();
    assert_eq!(drawn, [colors[0], colors[2]]);
    assert!(more.is_none());
    assert!(
        subject.right() < dots[0].0 - LABEL_DOT_RADIUS,
        "{subject:?} runs under {dots:?}"
    );
    assert_eq!(height, row_height(1.0), "the row keeps its height");
    assert!(heard.ends_with("labeled Work, Travel"), "{heard}");

    // Past three, the rest are counted.
    let (dots, _, more, _, _) = render(&names);
    assert_eq!(dots.len(), ROW_LABEL_DOTS);
    let (count, count_rect) = more.expect("the labels past three are counted");
    assert_eq!(count, "+2");
    assert!(dots[ROW_LABEL_DOTS - 1].0 < count_rect.left());

    // Without the account's labels the row is drawn as before.
    let (dots, subject, _, _, _) = render(&["0", "10"]);
    let (_, plain, _, _, _) = render(&[]);
    assert!(dots.is_empty());
    assert_eq!(subject, plain);
}

#[test]
fn a_row_tells_screen_readers_its_state_and_keeps_the_arrow() {
    let conversation = ConversationSummary {
        subject: Some("Lunch on Friday".into()),
        correspondents: Some("Alex Rivera".into()),
        unread: true,
        starred: true,
        message_count: 3,
        has_attachments: true,
        ..summary("row")
    };
    let context = egui::Context::default();
    theme::install(&context);
    context.enable_accesskit();
    let now = ZonedDateTime::now();
    let render = |input| {
        let mut rect = egui::Rect::NOTHING;
        let output = context.run_ui(input, |ui| {
            ui.set_width(320.0);
            rect = conversation_row(ui, &conversation, &[], true, &now).rect;
        });
        let node = output
            .platform_output
            .accesskit_update
            .iter()
            .flat_map(|update| &update.nodes)
            .find_map(|(_, node)| {
                node.label()
                    .filter(|label| label.contains("Alex Rivera"))
                    .map(|label| (label.to_owned(), node.toggled()))
            });
        let cursor = output.platform_output.cursor_icon;
        output.drop_without_applying_deltas();
        (rect, node, cursor)
    };

    let (rect, node, _) = render(egui::RawInput::default());
    assert_eq!(
        node,
        Some((
            "Unread, Alex Rivera, Lunch on Friday, starred, 3 messages, attachment".into(),
            // egui reports a selected widget as toggled on.
            Some(egui::accesskit::Toggled::True)
        ))
    );
    let hover = || egui::RawInput {
        events: vec![egui::Event::PointerMoved(rect.center())],
        ..Default::default()
    };
    render(hover());
    let (_, _, cursor) = render(hover());
    assert_eq!(cursor, egui::CursorIcon::Default, "a row is not a link");
}

#[test]
fn a_skeleton_row_matches_the_real_row_height() {
    egui::__run_test_ui(|ui| {
        ui.set_width(320.0);
        let response = skeleton_conversation_row(ui, 0, Color32::GRAY);
        assert_eq!(response.rect.height(), ROW_HEIGHT);
        assert!(!response.sense.senses_click());
    });
}

#[test]
fn long_correspondents_cannot_widen_the_conversation_pane() {
    let conversation = ConversationSummary {
        subject: Some("A subject that also needs to stay bounded".into()),
        correspondents: Some("A very long correspondent name that must be truncated".into()),
        unread: true,
        ..summary("long-row")
    };
    let context = egui::Context::default();
    let now = ZonedDateTime::now();
    let render = |input| {
        let mut result = (egui::Rect::NOTHING, false);
        context
            .run_ui(input, |ui| {
                ui.set_width(280.0);
                let response = conversation_row(ui, &conversation, &[], false, &now);
                result = (response.rect, response.clicked());
            })
            .drop_without_applying_deltas();
        result
    };

    let (rect, _) = render(egui::RawInput::default());
    assert_eq!(rect.width(), 280.0);
    let position = rect.center();
    let pointer = |pressed| egui::Event::PointerButton {
        pos: position,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::default(),
    };
    render(egui::RawInput {
        events: vec![egui::Event::PointerMoved(position), pointer(true)],
        ..Default::default()
    });
    let (_, clicked) = render(egui::RawInput {
        events: vec![egui::Event::PointerMoved(position), pointer(false)],
        ..Default::default()
    });

    assert!(clicked);
}

#[test]
fn subfolders_sit_under_their_parent_and_labels_wear_their_color() {
    let context = egui::Context::default();
    theme::install(&context);
    let (mut app, _) = App::boot(true, Settings::default());
    let color = [0, 102, 204];
    let looks = [
        ("taxes", crate::mail::PlaceLook::default()),
        (
            "taxes-2024",
            crate::mail::PlaceLook {
                depth: 1,
                color: None,
            },
        ),
        (
            "work",
            crate::mail::PlaceLook {
                depth: 0,
                color: Some(color),
            },
        ),
    ]
    .into_iter()
    .map(|(id, look)| (id.to_owned(), look))
    .collect();
    let _ = app.update(Message::FoldersLoaded(
        1,
        Ok(crate::mail::OwnPlaces {
            folders: vec![
                Folder::custom("taxes", "Taxes"),
                Folder::custom("taxes-2024", "2024"),
                Folder::label("work", "Work"),
            ],
            looks,
        }),
    ));

    let output = context.run_ui(egui::RawInput::default(), |root| {
        egui::CentralPanel::default().show(root, |ui| {
            sidebar_content(
                ui,
                &app,
                app.mailbox().unwrap(),
                SidebarPlace::Column,
                &mut Vec::new(),
            );
        });
    });
    let shapes = output.shapes.clone();
    output.drop_without_applying_deltas();

    let parent = crate::ui::test_support::text_rect(&shapes, "Taxes");
    let child = crate::ui::test_support::text_rect(&shapes, "2024");
    assert!(
        child.left() >= parent.left() + SUBFOLDER_INDENT - 0.5,
        "{child:?} is not indented under {parent:?}"
    );
    assert!(
        child.top() > parent.top(),
        "the subfolder comes after its parent"
    );
    assert_eq!(
        label_color(app.place_look(&Folder::label("work", "Work"))),
        egui::Color32::from_rgb(color[0], color[1], color[2])
    );
    assert_eq!(
        label_color(crate::mail::PlaceLook::default()),
        theme::ACCENT
    );
}

/// The demo listing "demo-3" and "demo-4". Opening one leaves it unread, so
/// the demo keeps this listing instead of its own.
fn two_demo_rows() -> App {
    let mut settings = Settings::default();
    settings.mark_read_on_open = false;
    let (mut app, _) = App::boot(true, settings);
    let _ = app.update(Message::ConversationsLoaded(
        1,
        Ok(ConversationPage {
            conversations: vec![
                pagination_row("demo-3", 1000),
                pagination_row("demo-4", 900),
            ],
            total: 2,
            inspect_candidates: Vec::new(),
        }),
    ));
    app
}

/// A click at `pos` with `modifiers` held, as the window reports it: egui
/// keeps the keys held from the last change it was told of.
fn click_with(
    pos: egui::Pos2,
    button: egui::PointerButton,
    modifiers: egui::Modifiers,
) -> egui::RawInput {
    let press = |pressed| egui::Event::PointerButton {
        pos,
        button,
        pressed,
        modifiers,
    };
    egui::RawInput {
        events: vec![
            egui::Event::ModifiersChanged(modifiers),
            egui::Event::PointerMoved(pos),
            press(true),
            press(false),
        ],
        ..Default::default()
    }
}

#[test]
fn command_and_shift_clicks_choose_a_row_together_with_others() {
    let app = two_demo_rows();
    let context = egui::Context::default();
    theme::install(&context);
    let mut state = UiState::default();
    let size = egui::vec2(1100.0, 700.0);
    let mut frame = |input| mailbox_frame(&context, &app, &mut state, size, input);
    let (_, shapes) = frame(Default::default());
    let row = visible_text_rect(&shapes, "demo-4").expect("the second row");

    let command = egui::Modifiers {
        command: true,
        ..Default::default()
    };
    let (asked, _) = frame(click_with(
        row.center(),
        egui::PointerButton::Primary,
        command,
    ));
    assert!(matches!(asked.as_slice(), [Message::ToggleSelected(id)] if id == "demo-4"));
    let shift = egui::Modifiers {
        shift: true,
        ..Default::default()
    };
    let (asked, _) = frame(click_with(
        row.center(),
        egui::PointerButton::Primary,
        shift,
    ));
    assert!(matches!(asked.as_slice(), [Message::SelectThrough(id)] if id == "demo-4"));
    let (asked, _) = frame(click_with(
        row.center(),
        egui::PointerButton::Primary,
        egui::Modifiers::NONE,
    ));
    assert!(matches!(asked.as_slice(), [Message::SelectConversation(id)] if id == "demo-4"));
}

#[test]
fn rows_chosen_together_are_highlighted_and_their_menu_acts_on_all() {
    let mut app = two_demo_rows();
    let _ = app.update(Message::SelectThrough("demo-3".into()));
    let _ = app.update(Message::SelectThrough("demo-4".into()));
    let context = egui::Context::default();
    theme::install(&context);
    let mut state = UiState::default();
    let size = egui::vec2(1100.0, 700.0);
    let mut frame = |input| mailbox_frame(&context, &app, &mut state, size, input);
    let (_, shapes) = frame(Default::default());

    for id in ["demo-3", "demo-4"] {
        let row = visible_text_rect(&shapes, id).expect("a row chosen");
        let highlighted = shapes.iter().any(|clipped| {
            matches!(&clipped.shape, egui::epaint::Shape::Rect(rect)
                if rect.rect.contains(row.center()) && rect.fill != Color32::TRANSPARENT)
        });
        assert!(highlighted, "{id} is not highlighted");
    }
    assert!(
        visible_text_rect(&shapes, "2 conversations selected").is_some(),
        "the reader says how many are chosen"
    );

    let row = visible_text_rect(&shapes, "demo-4").unwrap();
    let (asked, _) = frame(click_with(
        row.center(),
        egui::PointerButton::Secondary,
        egui::Modifiers::NONE,
    ));
    assert!(asked.is_empty(), "a right click chooses nothing");
    let mut shapes = Vec::new();
    for _ in 0..3 {
        shapes = frame(Default::default()).1;
    }
    // The reader has an Archive too; the menu is drawn above it, last.
    let archive = shapes
        .iter()
        .rev()
        .find_map(|clipped| crate::ui::test_support::shape_text_rect(&clipped.shape, "Archive"))
        .expect("the menu offers Archive");
    let (asked, _) = frame(click_with(
        archive.center(),
        egui::PointerButton::Primary,
        egui::Modifiers::NONE,
    ));
    assert!(
        matches!(
            asked.as_slice(),
            [Message::ApplyAction(crate::mail::MailAction::MoveTo(to))]
                if *to == Folder::System(MailFolder::Archive)
        ),
        "the menu of a row chosen with others acts on all of them"
    );
}

/// The demo listing "demo-3", and "demo-4" with the label Work, in an
/// account that made a folder, Receipts, and two labels, Work and Travel.
fn rows_beside_the_accounts_places() -> App {
    let mut settings = Settings::default();
    settings.mark_read_on_open = false;
    let (mut app, _) = App::boot(true, settings);
    let mut labelled = pagination_row("demo-4", 900);
    labelled.labels = vec!["work".into()];
    let _ = app.update(Message::ConversationsLoaded(
        1,
        Ok(ConversationPage {
            conversations: vec![pagination_row("demo-3", 1000), labelled],
            total: 2,
            inspect_candidates: Vec::new(),
        }),
    ));
    let _ = app.update(Message::FoldersLoaded(
        1,
        Ok(crate::mail::OwnPlaces {
            folders: vec![
                Folder::custom("receipts", "Receipts"),
                Folder::label("work", "Work"),
                Folder::label("travel", "Travel"),
            ],
            ..Default::default()
        }),
    ));
    app
}

/// Where the last shape showing `text` was drawn: a menu's, drawn above the
/// sidebar and the reader, which may show the same words.
fn last_text_rect(shapes: &[egui::epaint::ClippedShape], text: &str) -> Option<egui::Rect> {
    shapes
        .iter()
        .rev()
        .find_map(|clipped| crate::ui::test_support::shape_text_rect(&clipped.shape, text))
}

/// A plain click of `button` at `pos`, then the frames a menu it opens takes
/// to show: measured on the first, drawn on the next. What the last one drew.
fn click_and_settle(
    frame: &mut impl FnMut(egui::RawInput) -> (Vec<Message>, Vec<egui::epaint::ClippedShape>),
    pos: egui::Pos2,
    button: egui::PointerButton,
) -> Vec<egui::epaint::ClippedShape> {
    frame(click_with(pos, button, egui::Modifiers::NONE));
    let mut shapes = Vec::new();
    for _ in 0..3 {
        shapes = frame(Default::default()).1;
    }
    shapes
}

#[test]
fn a_rows_menu_moves_it_into_a_folder_and_switches_its_labels() {
    let app = rows_beside_the_accounts_places();
    let context = egui::Context::default();
    theme::install(&context);
    let mut state = UiState::default();
    let size = egui::vec2(1100.0, 700.0);
    let mut frame = |input| mailbox_frame(&context, &app, &mut state, size, input);
    let primary = egui::PointerButton::Primary;
    let secondary = egui::PointerButton::Secondary;
    let (_, shapes) = frame(Default::default());
    let row = visible_text_rect(&shapes, "demo-4").expect("the second row");

    let shapes = click_and_settle(&mut frame, row.center(), secondary);
    let move_to = last_text_rect(&shapes, "Move to…").expect("the menu offers Move to…");
    let shapes = click_and_settle(&mut frame, move_to.center(), primary);
    let receipts = last_text_rect(&shapes, "Receipts").expect("Move to… lists the folders");
    assert!(
        receipts.left() > move_to.right(),
        "it opens beside the menu"
    );
    let (asked, _) = frame(click_with(
        receipts.center(),
        primary,
        egui::Modifiers::NONE,
    ));
    assert!(
        matches!(
            asked.as_slice(),
            [Message::ApplyRowAction(id, crate::mail::MailAction::MoveTo(to))]
                if id == "demo-4" && *to == Folder::custom("receipts", "Receipts")
        ),
        "the row moves without being opened"
    );
    // The menu closes behind the click.
    frame(Default::default());

    let shapes = click_and_settle(&mut frame, row.center(), secondary);
    let labels = last_text_rect(&shapes, "Labels").expect("the menu offers the labels");
    let shapes = click_and_settle(&mut frame, labels.center(), primary);
    assert!(last_text_rect(&shapes, "Travel").is_some());
    // The row carries Work, so its box is checked and a click takes it off.
    let work = last_text_rect(&shapes, "Work").expect("Labels lists the labels");
    let (asked, _) = frame(click_with(work.center(), primary, egui::Modifiers::NONE));
    assert!(
        matches!(
            asked.as_slice(),
            [Message::ApplyRowAction(id, crate::mail::MailAction::SetLabel { label, on: false })]
                if id == "demo-4" && *label == Folder::label("work", "Work")
        ),
        "the label comes off that row"
    );
}

#[test]
fn the_menu_of_rows_chosen_together_moves_all_into_a_folder_and_labels_none() {
    let mut app = rows_beside_the_accounts_places();
    let _ = app.update(Message::SelectThrough("demo-3".into()));
    let _ = app.update(Message::SelectThrough("demo-4".into()));
    let context = egui::Context::default();
    theme::install(&context);
    let mut state = UiState::default();
    let size = egui::vec2(1100.0, 700.0);
    let mut frame = |input| mailbox_frame(&context, &app, &mut state, size, input);
    let primary = egui::PointerButton::Primary;
    let named = |shapes: &[egui::epaint::ClippedShape], text| {
        shapes
            .iter()
            .filter(|clipped| {
                crate::ui::test_support::shape_text_rect(&clipped.shape, text).is_some()
            })
            .count()
    };
    let (_, shapes) = frame(Default::default());
    let row = visible_text_rect(&shapes, "demo-4").expect("a row chosen");
    let headings = named(&shapes, "Labels");

    let shapes = click_and_settle(&mut frame, row.center(), egui::PointerButton::Secondary);
    // Labels are applied one conversation at a time, as in the reader: the
    // sidebar's heading is the only one.
    assert_eq!(named(&shapes, "Labels"), headings);
    let move_to = last_text_rect(&shapes, "Move to…").expect("the menu offers Move to…");
    let shapes = click_and_settle(&mut frame, move_to.center(), primary);
    let receipts = last_text_rect(&shapes, "Receipts").expect("Move to… lists the folders");
    let (asked, _) = frame(click_with(
        receipts.center(),
        primary,
        egui::Modifiers::NONE,
    ));

    assert!(
        matches!(
            asked.as_slice(),
            [Message::ApplyAction(crate::mail::MailAction::MoveTo(to))]
                if *to == Folder::custom("receipts", "Receipts")
        ),
        "all the rows chosen move"
    );
}

/// A drag of the main button from `from` to `to`: pressed at `from`, moved
/// there in steps, held over `to` for a frame and let go there. What the last
/// frame asked for, and what was drawn while the drag was held over `to`.
fn drag(
    frame: &mut impl FnMut(egui::RawInput) -> (Vec<Message>, Vec<egui::epaint::ClippedShape>),
    from: egui::Pos2,
    to: egui::Pos2,
) -> (Vec<Message>, Vec<egui::epaint::ClippedShape>) {
    let button = |pos, pressed| egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    let input = |events| egui::RawInput {
        events,
        ..Default::default()
    };
    frame(input(vec![
        egui::Event::PointerMoved(from),
        button(from, true),
    ]));
    for step in 1..=8 {
        let pos = from.lerp(to, step as f32 / 8.0);
        frame(input(vec![egui::Event::PointerMoved(pos)]));
    }
    let (_, held) = frame(input(Vec::new()));
    let (asked, _) = frame(input(vec![button(to, false)]));
    (asked, held)
}

#[test]
fn a_row_dragged_onto_a_folder_moves_there_as_its_menu_would() {
    let app = rows_beside_the_accounts_places();
    let context = egui::Context::default();
    theme::install(&context);
    let mut state = UiState::default();
    let size = egui::vec2(1100.0, 700.0);
    let mut frame = |input| mailbox_frame(&context, &app, &mut state, size, input);
    let (_, shapes) = frame(Default::default());
    let row = visible_text_rect(&shapes, "demo-4").expect("the second row");
    let receipts = visible_text_rect(&shapes, "Receipts").expect("the account's folder");

    let (asked, held) = drag(&mut frame, row.center(), receipts.center());

    // The row goes on its own, without being opened, by the menu's way.
    assert!(
        matches!(
            asked.as_slice(),
            [Message::ApplyRowAction(id, crate::mail::MailAction::MoveTo(to))]
                if id == "demo-4" && *to == Folder::custom("receipts", "Receipts")
        ),
        "asked for {} messages",
        asked.len()
    );
    assert!(visible_text_rect(&held, "Move 1 conversation").is_some());
    // Once let go, nothing is carried any more.
    let (_, after) = frame(Default::default());
    assert!(visible_text_rect(&after, "Move 1 conversation").is_none());
}

#[test]
fn rows_chosen_together_go_together_and_only_where_their_menu_offers() {
    let mut app = rows_beside_the_accounts_places();
    let _ = app.update(Message::SelectThrough("demo-3".into()));
    let _ = app.update(Message::SelectThrough("demo-4".into()));
    let context = egui::Context::default();
    theme::install(&context);
    let mut state = UiState::default();
    let size = egui::vec2(1100.0, 700.0);
    let mut frame = |input| mailbox_frame(&context, &app, &mut state, size, input);
    let (_, shapes) = frame(Default::default());
    let row = visible_text_rect(&shapes, "demo-4").expect("a row chosen");
    let place = |name| visible_text_rect(&shapes, name).expect("a place of the sidebar");

    let (asked, held) = drag(&mut frame, row.center(), place("Archive").center());
    assert!(
        matches!(
            asked.as_slice(),
            [Message::ApplyAction(crate::mail::MailAction::MoveTo(to))]
                if *to == Folder::System(MailFolder::Archive)
        ),
        "asked for {} messages",
        asked.len()
    );
    assert!(visible_text_rect(&held, "Move 2 conversations").is_some());

    // Where they already are, a label, and Drafts take nothing.
    for name in ["Inbox", "Work", "Drafts"] {
        let (asked, _) = drag(&mut frame, row.center(), place(name).center());
        assert!(asked.is_empty(), "{name} took {} messages", asked.len());
    }
}

#[test]
fn a_row_dragged_onto_the_folded_sidebar_moves_to_the_place_of_that_icon() {
    let mut app = rows_beside_the_accounts_places();
    let _ = app.update(Message::FoldSidebar(true));
    let context = egui::Context::default();
    theme::install(&context);
    context.enable_accesskit();
    let mut state = UiState::default();
    let size = egui::vec2(1100.0, 700.0);
    let (_, buttons) = accessible_frame(&context, &app, &mut state, size, None);
    let archive = buttons
        .iter()
        .find(|(name, _, _)| name == "Archive")
        .map(|(_, rect, _)| *rect)
        .expect("the folded sidebar's Archive");
    let mut frame = |input| mailbox_frame(&context, &app, &mut state, size, input);
    let (_, shapes) = frame(Default::default());
    let row = visible_text_rect(&shapes, "demo-3").expect("the first row");

    let (asked, _) = drag(&mut frame, row.center(), archive.center());

    assert!(
        matches!(
            asked.as_slice(),
            [Message::ApplyRowAction(id, crate::mail::MailAction::MoveTo(to))]
                if id == "demo-3" && *to == Folder::System(MailFolder::Archive)
        ),
        "asked for {} messages",
        asked.len()
    );
}

/// The demo with two rows of its own listed in Trash.
fn rows_in_trash() -> App {
    let (mut app, _) = App::boot(true, Settings::default());
    let _ = app.update(Message::SelectFolder(Folder::System(MailFolder::Trash)));
    let request = app
        .mailbox()
        .and_then(|mailbox| mailbox.status().request_in_flight())
        .expect("Trash is asked for");
    let _ = app.update(Message::ConversationsLoaded(
        request,
        Ok(ConversationPage {
            conversations: vec![
                pagination_row("demo-3", 1000),
                pagination_row("demo-4", 900),
            ],
            total: 2,
            inspect_candidates: Vec::new(),
        }),
    ));
    app
}

#[test]
fn trash_offers_to_delete_a_row_for_good_and_to_empty_it() {
    let app = rows_in_trash();
    let context = egui::Context::default();
    theme::install(&context);
    let mut state = UiState::default();
    let size = egui::vec2(1100.0, 700.0);
    let mut frame = |input| mailbox_frame(&context, &app, &mut state, size, input);
    let primary = egui::PointerButton::Primary;
    let (_, shapes) = frame(Default::default());

    let empty = visible_text_rect(&shapes, "Empty Trash").expect("Trash can be emptied");
    let (asked, _) = frame(click_with(empty.center(), primary, egui::Modifiers::NONE));
    assert!(matches!(asked.as_slice(), [Message::EmptyFolder]));

    let row = visible_text_rect(&shapes, "demo-4").expect("a row in Trash");
    let shapes = click_and_settle(&mut frame, row.center(), egui::PointerButton::Secondary);
    let delete = last_text_rect(&shapes, "Delete permanently").expect("its menu offers it");
    let (asked, _) = frame(click_with(delete.center(), primary, egui::Modifiers::NONE));
    assert!(
        matches!(
            asked.as_slice(),
            [Message::ApplyRowAction(id, crate::mail::MailAction::DeleteForever)] if id == "demo-4"
        ),
        "asked for {} messages",
        asked.len()
    );
}

#[test]
fn an_empty_trash_has_nothing_to_empty() {
    let (mut app, _) = App::boot(true, Settings::default());
    let _ = app.update(Message::SelectFolder(Folder::System(MailFolder::Trash)));
    let request = app
        .mailbox()
        .and_then(|mailbox| mailbox.status().request_in_flight())
        .expect("Trash is asked for");
    let _ = app.update(Message::ConversationsLoaded(
        request,
        Ok(ConversationPage {
            conversations: Vec::new(),
            total: 0,
            inspect_candidates: Vec::new(),
        }),
    ));
    let context = egui::Context::default();
    theme::install(&context);
    let mut state = UiState::default();
    let size = egui::vec2(1100.0, 700.0);
    let mut frame = |input| mailbox_frame(&context, &app, &mut state, size, input);
    let (_, shapes) = frame(Default::default());

    let empty = visible_text_rect(&shapes, "Empty Trash").expect("where it always is");
    let (asked, _) = frame(click_with(
        empty.center(),
        egui::PointerButton::Primary,
        egui::Modifiers::NONE,
    ));
    assert!(asked.is_empty(), "nothing to empty, nothing asked");
}

#[test]
fn the_inbox_offers_no_way_to_delete_for_good() {
    let app = rows_beside_the_accounts_places();
    let context = egui::Context::default();
    theme::install(&context);
    let mut state = UiState::default();
    let size = egui::vec2(1100.0, 700.0);
    let mut frame = |input| mailbox_frame(&context, &app, &mut state, size, input);
    let (_, shapes) = frame(Default::default());
    assert!(visible_text_rect(&shapes, "Empty Inbox").is_none());

    let row = visible_text_rect(&shapes, "demo-4").expect("a row");
    let shapes = click_and_settle(&mut frame, row.center(), egui::PointerButton::Secondary);
    assert!(
        last_text_rect(&shapes, "Move to…").is_some(),
        "the menu is open"
    );
    assert!(last_text_rect(&shapes, "Delete permanently").is_none());
}

#[test]
fn trash_and_spam_say_when_mail_there_goes_on_its_own() {
    use crate::auto_delete::DeleteAfter;

    let mut app = rows_in_trash();
    let context = egui::Context::default();
    theme::install(&context);
    let mut state = UiState::default();
    let size = egui::vec2(1100.0, 700.0);
    let mut shown = |app: &App, input| mailbox_frame(&context, app, &mut state, size, input);
    let a_week = "Mail that stays here for a week is deleted automatically.";

    let (_, shapes) = shown(&app, Default::default());
    assert!(
        visible_text_rect(&shapes, a_week).is_none(),
        "off, it says nothing"
    );

    let _ = app.update(Message::SetDeleteAfter(Some(DeleteAfter::Week)));
    let _ = app.update(Message::ConfirmDeletion);
    let (_, shapes) = shown(&app, Default::default());
    assert!(visible_text_rect(&shapes, a_week).is_some());
    let change = visible_text_rect(&shapes, "Change").expect("the way to the choice");
    // The link carries on the line of the words before it, so its text ends
    // the space it is laid out in, which starts where that line does.
    let (asked, _) = shown(
        &app,
        click_with(
            egui::pos2(change.right() - 4.0, change.center().y),
            egui::PointerButton::Primary,
            egui::Modifiers::NONE,
        ),
    );
    assert!(matches!(
        asked.as_slice(),
        [
            Message::ShowSettingsSection(SettingsSection::General),
            Message::ShowSettings(true)
        ]
    ));

    let _ = app.update(Message::SetDeleteAfter(Some(DeleteAfter::Month)));
    let (_, shapes) = shown(&app, Default::default());
    assert!(
        visible_text_rect(
            &shapes,
            "Mail that stays here for a month is deleted automatically."
        )
        .is_some()
    );

    let a_month = "Mail that stays here for a month is deleted automatically.";
    let asked = |app: &App| {
        app.mailbox()
            .and_then(|mailbox| mailbox.status().request_in_flight())
            .expect("a list asked for")
    };
    let one_row = |id: &str| {
        Ok(ConversationPage {
            conversations: vec![pagination_row(id, 1000)],
            total: 1,
            inspect_candidates: Vec::new(),
        })
    };
    let _ = app.update(Message::SelectFolder(Folder::System(MailFolder::Spam)));
    let _ = app.update(Message::ConversationsLoaded(asked(&app), one_row("demo-5")));
    let (_, shapes) = shown(&app, Default::default());
    assert!(visible_text_rect(&shapes, a_month).is_some(), "Spam too");

    let _ = app.update(Message::SearchChanged("invoice".into()));
    let _ = app.update(Message::SearchSubmitted);
    let search = crate::app::SearchRequest {
        id: asked(&app),
        query: "invoice".into(),
        page: 0,
        page_size: crate::mail::demo::PAGE_SIZE,
    };
    let _ = app.update(Message::SearchLoaded(search, one_row("demo-6")));
    let (_, shapes) = shown(&app, Default::default());
    assert!(visible_text_rect(&shapes, "Search results").is_some());
    assert!(
        visible_text_rect(&shapes, a_month).is_none(),
        "search results come from any folder"
    );

    let _ = app.update(Message::SelectFolder(Folder::INBOX));
    let (_, shapes) = shown(&app, Default::default());
    assert!(visible_text_rect(&shapes, a_month).is_none());
}

#[test]
fn an_offer_to_undo_a_move_of_several_rows_says_how_many() {
    let mut app = two_demo_rows();
    let _ = app.update(Message::SelectThrough("demo-3".into()));
    let _ = app.update(Message::SelectThrough("demo-4".into()));
    let _ = app.update(Message::ApplyAction(crate::mail::MailAction::MoveTo(
        Folder::System(MailFolder::Archive),
    )));
    let context = egui::Context::default();
    theme::install(&context);
    let mut state = UiState::default();
    let size = egui::vec2(1100.0, 700.0);
    let mut shapes = Vec::new();
    for _ in 0..3 {
        (_, shapes) = mailbox_frame(&context, &app, &mut state, size, Default::default());
    }

    assert!(
        visible_text_rect(&shapes, "Moved 2 conversations to Archive.").is_some(),
        "the offer says how many it puts back"
    );
}

#[test]
fn one_column_can_show_the_rows_chosen_together() {
    let mut app = two_demo_rows();
    let _ = app.update(Message::SelectThrough("demo-3".into()));
    let _ = app.update(Message::SelectThrough("demo-4".into()));
    let context = egui::Context::default();
    theme::install(&context);
    let mut state = UiState {
        compact_view: CompactView::Reader,
        ..UiState::default()
    };
    let size = egui::vec2(480.0, 640.0);
    let mut shapes = Vec::new();
    for _ in 0..2 {
        (_, shapes) = mailbox_frame(&context, &app, &mut state, size, Default::default());
    }

    assert_eq!(
        state.compact_view,
        CompactView::Reader,
        "the tab stays open"
    );
    assert!(visible_text_rect(&shapes, "2 conversations selected").is_some());
}

#[test]
fn a_key_let_go_with_the_button_still_counts_for_the_click() {
    let app = two_demo_rows();
    let context = egui::Context::default();
    theme::install(&context);
    let mut state = UiState::default();
    let size = egui::vec2(1100.0, 700.0);
    let mut frame = |input| mailbox_frame(&context, &app, &mut state, size, input);
    let (_, shapes) = frame(Default::default());
    let row = visible_text_rect(&shapes, "demo-4").expect("the second row");

    // Command goes up in the same pass as the button: the click was made
    // with it held all the same.
    let command = egui::Modifiers {
        command: true,
        ..Default::default()
    };
    let mut input = click_with(row.center(), egui::PointerButton::Primary, command);
    input
        .events
        .push(egui::Event::ModifiersChanged(egui::Modifiers::NONE));
    let (asked, _) = frame(input);

    assert!(matches!(asked.as_slice(), [Message::ToggleSelected(id)] if id == "demo-4"));
}

#[test]
fn the_chosen_place_is_bold_only_in_the_typeface_with_one_weight() {
    let context = egui::Context::default();
    theme::install(&context);
    let drawn = |context: &egui::Context| {
        let output = context.run_ui(egui::RawInput::default(), |ui| {
            place_button(ui, theme::Icon::Inbox, None, "Inbox", Some(5), true);
        });
        let names = output
            .shapes
            .iter()
            .filter(|shape| shape_text_rect(&shape.shape, "Inbox").is_some())
            .count();
        output.drop_without_applying_deltas();
        names
    };

    // The bundled face has one weight: a second pass reads as bold.
    assert_eq!(drawn(&context), 2);
    // The system's, already heavier, would only smear: one pass.
    crate::ui::fonts::mark_applied(&context, crate::ui::fonts::Typeface::System);
    assert_eq!(drawn(&context), 1);
}

/// The place of the widget of `role` a screen reader calls `name` in a
/// frame of the mailbox, in a window of the default size.
fn announced_place(
    context: &egui::Context,
    app: &App,
    role: egui::accesskit::Role,
    name: &str,
) -> egui::Rect {
    let mut state = UiState::default();
    let mut frame = || {
        context.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1100.0, 700.0),
                )),
                ..Default::default()
            },
            |root| show(root, app, &mut state, &mut Vec::new()),
        )
    };
    frame().drop_without_applying_deltas();
    let output = frame();
    let place = output
        .platform_output
        .accesskit_update
        .iter()
        .flat_map(|update| &update.nodes)
        .filter(|(_, node)| node.role() == role)
        .find(|(_, node)| node.label().or(node.value()) == Some(name))
        .and_then(|(_, node)| node.bounds())
        .map(|bounds| {
            egui::Rect::from_min_max(
                egui::pos2(bounds.x0 as f32, bounds.y0 as f32),
                egui::pos2(bounds.x1 as f32, bounds.y1 as f32),
            )
        });
    output.drop_without_applying_deltas();
    place.unwrap_or_else(|| panic!("no {role:?} named {name:?}"))
}

#[test]
fn every_pane_puts_its_title_on_the_line_of_the_sidebars() {
    use egui::accesskit::Role;
    let context = egui::Context::default();
    theme::install(&context);
    context.enable_accesskit();
    for scale in [1.0, 1.5] {
        theme::set_text_scale(&context, scale);
        let (mut app, _) = App::boot(true, Settings::default());
        let page = crate::mail::demo::DemoMailbox::new()
            .list_conversations(
                &Folder::INBOX,
                0,
                crate::mail::demo::PAGE_SIZE,
                crate::mail::demo::now(),
            )
            .unwrap();
        let opened = page.conversations[0].clone();
        let _ = app.update(Message::ConversationsLoaded(1, Ok(page)));
        let on_the_line = |app: &App, title: &str| {
            let name = announced_place(&context, app, Role::Label, "Ruston Mail");
            let pane = announced_place(&context, app, Role::Label, title);
            // Each of one line, whatever the row it is centered in.
            assert!(
                (pane.center().y - name.center().y).abs() < 0.5,
                "at {scale}: {title:?} at {pane:?}, the sidebar's at {name:?}"
            );
        };
        on_the_line(&app, "Inbox");
        let _ = app.update(Message::SelectConversation(opened.id.clone()));
        // A subject may take two lines: its first is the one on the line.
        let subject = opened.subject.as_deref().unwrap();
        let name = announced_place(&context, &app, Role::Label, "Ruston Mail");
        let pane = announced_place(&context, &app, Role::Label, subject);
        assert!(
            (pane.top() - name.top()).abs() < 0.5,
            "at {scale}: the subject at {pane:?}, the sidebar's title at {name:?}"
        );
        let _ = app.update(Message::OpenCompose);
        on_the_line(&app, "New message");
        // Its buttons are centered on it.
        let title = announced_place(&context, &app, Role::Label, "New message");
        let send = announced_place(&context, &app, Role::Button, "Send");
        assert!(
            (send.center().y - title.center().y).abs() < 0.5,
            "at {scale}: Send at {send:?}, its title at {title:?}"
        );
        let _ = app.update(Message::ShowSettings(true));
        on_the_line(&app, "Settings");
    }
}
