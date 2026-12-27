use super::*;
use crate::ui::test_support::{click_events, shape_text_rect, text_rect, visible_text_rect};

#[test]
fn every_shortcut_key_stays_inside_its_section() {
    let context = egui::Context::default();
    theme::install(&context);
    let output = context.run_ui(
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(720.0, 4000.0),
            )),
            ..Default::default()
        },
        |ui| {
            page(
                ui,
                SettingsSection::Keyboard,
                &mut Settings::default(),
                &mut Vec::new(),
                facts(None, &[]),
            )
        },
    );
    let lefts: Vec<(String, f32)> = SHORTCUTS
        .iter()
        .map(|(label, _)| {
            let rect = output
                .shapes
                .iter()
                .find_map(|shape| shape_text_rect(&shape.shape, label))
                .unwrap_or(egui::Rect::NOTHING);
            (label.to_string(), rect.left())
        })
        .collect();
    let keyboard = output
        .shapes
        .iter()
        .find_map(|shape| shape_text_rect(&shape.shape, "Keyboard"))
        .map(|rect| rect.left());
    output.drop_without_applying_deltas();

    let keyboard = keyboard.expect("the Keyboard section is drawn");
    for (label, left) in lefts {
        assert!(
            left >= keyboard - 0.5,
            "{label} starts at {left}, left of its section at {keyboard}"
        );
    }
}

/// What the page of `section` draws, 720 points wide.
/// What a page shows besides its choices: notices at `notices`, and
/// `proton_signatures`; notifications off, no update found and no sender
/// without keys.
fn facts<'a>(notices: Option<&'a Path>, proton_signatures: &'a [(String, String)]) -> Facts<'a> {
    Facts {
        notification_status: super::super::notifications::Status::Off,
        third_party_notices: notices,
        update_status: None,
        proton_signatures,
        senders_without_keys: &[],
    }
}

fn drawn(section: SettingsSection) -> Vec<egui::epaint::ClippedShape> {
    drawn_with(section, Settings::default(), &[])
}

/// `section` as `settings` and the addresses' `proton_signatures` show it.
fn drawn_with(
    section: SettingsSection,
    mut settings: Settings,
    proton_signatures: &[(String, String)],
) -> Vec<egui::epaint::ClippedShape> {
    let context = egui::Context::default();
    theme::install(&context);
    let output = context.run_ui(
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(720.0, 4000.0),
            )),
            ..Default::default()
        },
        |ui| {
            page(
                ui,
                section,
                &mut settings,
                &mut Vec::new(),
                facts(
                    Some(Path::new("THIRD_PARTY_NOTICES.txt")),
                    proton_signatures,
                ),
            )
        },
    );
    let shapes = output.shapes.clone();
    output.drop_without_applying_deltas();
    shapes
}

#[test]
fn each_section_shows_alone_under_its_own_title() {
    for section in SettingsSection::ALL {
        let shapes = drawn(section);
        for other in SettingsSection::ALL {
            assert_eq!(
                visible_text_rect(&shapes, title(other)).is_some(),
                other == section,
                "{other:?} on the page of {section:?}"
            );
        }
    }
}

#[test]
fn about_is_the_last_settings_section() {
    assert_eq!(SettingsSection::ALL.last(), Some(&SettingsSection::About));
    let shapes = drawn(SettingsSection::About);
    let about = text_rect(&shapes, "About");
    for label in [
        concat!("Ruston Mail ", env!("CARGO_PKG_VERSION")),
        "Source code",
        "Third-party notices",
    ] {
        assert!(text_rect(&shapes, label).top() > about.top(), "{label}");
    }
}

#[test]
fn advanced_choices_have_a_section_after_the_everyday_ones() {
    use SettingsSection::{About, Advanced, Keyboard};
    const CHOICES: [&str; 3] = [
        "Check recipient encryption while writing",
        "Accept international domain names",
        "Search this device when Proton cannot be reached",
    ];
    assert_eq!(SettingsSection::ALL[4..], [Advanced, Keyboard, About]);
    for section in SettingsSection::ALL {
        let shapes = drawn(section);
        for choice in CHOICES {
            assert_eq!(
                visible_text_rect(&shapes, choice).is_some(),
                section == Advanced,
                "{choice} on the page of {section:?}"
            );
        }
    }
}

#[test]
fn deleting_from_trash_and_spam_on_its_own_is_chosen_under_general() {
    let shapes = drawn(SettingsSection::General);
    let general = text_rect(&shapes, "General");
    for label in ["Delete mail in Trash and Spam", "Never"] {
        assert!(
            text_rect(&shapes, label).top() > general.bottom(),
            "{label}"
        );
    }
    assert!(
        visible_text_rect(
            &drawn(SettingsSection::Advanced),
            "Delete mail in Trash and Spam"
        )
        .is_none()
    );

    let current = Settings::default();
    let mut draft = current.clone();
    draft.accounts.set_delete_after(Some(DeleteAfter::Week));
    assert!(matches!(
        preference_changes(&current, &draft).as_slice(),
        [Message::SetDeleteAfter(Some(DeleteAfter::Week))]
    ));
}

#[test]
fn saving_drafts_when_closing_is_offered_under_writing_and_off_by_default() {
    let shapes = drawn(SettingsSection::Writing);
    let writing = text_rect(&shapes, "Writing");
    assert!(text_rect(&shapes, "Always save drafts when closing").top() > writing.bottom());
    assert!(!Settings::default().save_drafts_on_close);
    // Settings saved before the choice existed keep it off.
    let saved = serde_json::to_value(Settings::default()).map(|mut saved| {
        saved
            .as_object_mut()
            .unwrap()
            .remove("save_drafts_on_close");
        saved
    });
    let read: Settings = serde_json::from_value(saved.unwrap()).unwrap();
    assert!(!read.save_drafts_on_close);
}

#[test]
fn the_signature_is_chosen_under_writing_and_none_by_default() {
    let shapes = drawn(SettingsSection::Writing);
    let writing = text_rect(&shapes, "Writing");
    for label in ["Signature", "None", "Ruston Mail's", "Proton's"] {
        assert!(
            text_rect(&shapes, label).top() > writing.bottom(),
            "{label}"
        );
    }
    assert!(
        visible_text_rect(
            &shapes,
            "Nothing is added to what you write. Applies to the account open now."
        )
        .is_some()
    );
    assert!(visible_text_rect(&drawn(SettingsSection::General), "Signature").is_none());

    let current = Settings::default();
    let mut draft = current.clone();
    draft.accounts.set_sign_with(Some(SignWith::Proton));
    assert!(matches!(
        preference_changes(&current, &draft).as_slice(),
        [Message::SetSignWith(Some(SignWith::Proton))]
    ));
    let mut draft = current.clone();
    draft.accounts.set_signature("Alex".into());
    assert!(matches!(
        preference_changes(&current, &draft).as_slice(),
        [Message::SetSignature(signature)] if signature == "Alex"
    ));
}

#[test]
fn protons_signature_shows_as_each_address_has_it() {
    let mut settings = Settings::default();
    settings.accounts.set_sign_with(Some(SignWith::Proton));
    let signatures = [
        ("me@example.com".to_owned(), "Me\nCEO".to_owned()),
        ("alias@example.com".to_owned(), String::new()),
    ];
    let shapes = drawn_with(SettingsSection::Writing, settings, &signatures);
    for shown in [
        "me@example.com",
        "Me\nCEO",
        "alias@example.com",
        "No signature in Proton.",
    ] {
        assert!(visible_text_rect(&shapes, shown).is_some(), "{shown}");
    }

    // Ruston Mail's own shows its box instead, and what it is for.
    let mut settings = Settings::default();
    settings.accounts.set_sign_with(Some(SignWith::Own));
    let shapes = drawn_with(SettingsSection::Writing, settings, &signatures);
    assert!(visible_text_rect(&shapes, "me@example.com").is_none());
    assert!(
        visible_text_rect(
            &shapes,
            "Added below a blank line in new messages, replies and forwards, where you can change or remove it before sending. Applies to the account open now."
        )
        .is_some()
    );
}

#[test]
fn senders_without_keys_are_listed_under_advanced_with_a_way_to_ask_again() {
    let none = drawn(SettingsSection::Advanced);
    assert!(visible_text_rect(&none, "None remembered now.").is_some());
    assert!(visible_text_rect(&none, "Ask again").is_none());

    let senders = ["ann@example.com".to_owned(), "zed@example.org".to_owned()];
    let context = egui::Context::default();
    theme::install(&context);
    let frame = |events: Vec<egui::Event>| {
        let mut messages = Vec::new();
        let output = context.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(720.0, 4000.0),
                )),
                events,
                ..Default::default()
            },
            |ui| {
                let facts = Facts {
                    senders_without_keys: &senders,
                    ..facts(None, &[])
                };
                page(
                    ui,
                    SettingsSection::Advanced,
                    &mut Settings::default(),
                    &mut messages,
                    facts,
                );
            },
        );
        let shapes = output.shapes.clone();
        output.drop_without_applying_deltas();
        (shapes, messages)
    };

    let (shapes, _) = frame(Vec::new());
    for sender in &senders {
        assert!(visible_text_rect(&shapes, sender).is_some(), "{sender}");
    }
    let ask = visible_text_rect(&shapes, "Ask again").expect("a way to ask again");
    let (_, asked) = frame(click_events(ask.center(), egui::PointerButton::Primary));
    assert!(matches!(
        asked.as_slice(),
        [Message::ForgetSendersWithoutKeys]
    ));
}

#[test]
fn how_long_notices_stay_is_chosen_under_general() {
    let shapes = drawn(SettingsSection::General);
    let general = text_rect(&shapes, "General");
    for label in ["Notice duration", "5 seconds"] {
        assert!(
            text_rect(&shapes, label).top() > general.bottom(),
            "{label}"
        );
    }
    assert!(visible_text_rect(&drawn(SettingsSection::Advanced), "Notice duration").is_none());
    assert_eq!(
        (MIN_NOTICE_SECONDS..=MAX_NOTICE_SECONDS)
            .map(seconds_label)
            .collect::<Vec<_>>(),
        [
            "3 seconds",
            "4 seconds",
            "5 seconds",
            "6 seconds",
            "7 seconds",
            "8 seconds",
            "9 seconds",
            "10 seconds"
        ]
    );
}

#[test]
fn about_fits_both_themes_and_its_buttons_ask_for_what_they_name() {
    for appearance in [Appearance::Dark, Appearance::Light] {
        for width in [240.0, 720.0] {
            let context = egui::Context::default();
            theme::install(&context);
            theme::apply(&context, appearance);
            let viewport = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(width, 480.0));
            let mut messages = Vec::new();
            let mut card = egui::Rect::NOTHING;
            let mut draw = |events| {
                context.run_ui(
                    egui::RawInput {
                        screen_rect: Some(viewport),
                        events,
                        ..Default::default()
                    },
                    |ui| {
                        card = about(
                            ui,
                            &mut Settings::default(),
                            &mut messages,
                            Some(Path::new("THIRD_PARTY_NOTICES.txt")),
                            None,
                        )
                        .rect;
                    },
                )
            };
            draw(Vec::new()).drop_without_applying_deltas();
            let output = draw(Vec::new());
            let buttons = ["Source code", "Third-party notices"]
                .map(|label| text_rect(&output.shapes, label));
            for clipped in &output.shapes {
                if let egui::epaint::Shape::Text(text) = &clipped.shape {
                    assert!(
                        viewport
                            .contains_rect(egui::Rect::from_min_size(text.pos, text.galley.size()))
                    );
                }
            }
            output.drop_without_applying_deltas();
            for button in buttons {
                assert!(viewport.contains_rect(button));
                for pressed in [true, false] {
                    draw(vec![
                        egui::Event::PointerMoved(button.center()),
                        egui::Event::PointerButton {
                            pos: button.center(),
                            button: egui::PointerButton::Primary,
                            pressed,
                            modifiers: Default::default(),
                        },
                    ])
                    .drop_without_applying_deltas();
                }
            }
            assert!(viewport.contains_rect(card));
            assert!(matches!(
                messages.as_slice(),
                [Message::OpenSourceCode, Message::OpenThirdPartyNotices]
            ));
        }
    }
}

#[test]
fn about_offers_no_notices_the_app_did_not_come_with() {
    let context = egui::Context::default();
    theme::install(&context);
    let draw = || {
        context.run_ui(egui::RawInput::default(), |ui| {
            about(ui, &mut Settings::default(), &mut Vec::new(), None, None);
        })
    };
    draw().drop_without_applying_deltas();
    let output = draw();
    let drawn = |label| {
        output
            .shapes
            .iter()
            .any(|shape| shape_text_rect(&shape.shape, label).is_some())
    };
    let (source, notices) = (drawn("Source code"), drawn("Third-party notices"));
    output.drop_without_applying_deltas();

    assert!(source);
    assert!(!notices);
}

#[test]
fn keyboard_turns_the_single_keys_off_in_the_copy_the_page_edits() {
    let context = egui::Context::default();
    theme::install(&context);
    let mut settings = Settings::default();
    let mut draw = |events| {
        context.run_ui(
            egui::RawInput {
                events,
                ..Default::default()
            },
            |ui| keyboard(ui, &mut settings),
        )
    };
    draw(Vec::new()).drop_without_applying_deltas();
    let output = draw(Vec::new());
    let checkbox = text_rect(&output.shapes, "Single-key shortcuts");
    output.drop_without_applying_deltas();
    for pressed in [true, false] {
        draw(vec![
            egui::Event::PointerMoved(checkbox.center()),
            egui::Event::PointerButton {
                pos: checkbox.center(),
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: Default::default(),
            },
        ])
        .drop_without_applying_deltas();
    }
    assert!(!settings.single_key_shortcuts);
}

#[test]
fn about_offers_to_check_for_updates_and_says_what_the_last_check_found() {
    let newer = crate::releases::Version::parse("999.0.0").unwrap();
    let lines = [
        "Checking for updates…",
        "You have the latest version.",
        "Could not check for updates.",
        "Ruston Mail 999.0.0 is available.",
    ];
    for (status, said) in [
        (None, None),
        (Some(UpdateStatus::Checking), Some(lines[0])),
        (Some(UpdateStatus::Latest), Some(lines[1])),
        (Some(UpdateStatus::Failed), Some(lines[2])),
        (Some(UpdateStatus::Available(newer)), Some(lines[3])),
    ] {
        let context = egui::Context::default();
        theme::install(&context);
        let mut settings = Settings::default();
        let mut messages = Vec::new();
        let mut draw = |events| {
            context.run_ui(
                egui::RawInput {
                    events,
                    ..Default::default()
                },
                |ui| {
                    about(ui, &mut settings, &mut messages, None, status);
                },
            )
        };
        draw(Vec::new()).drop_without_applying_deltas();
        let output = draw(Vec::new());
        let drawn = |label| {
            output
                .shapes
                .iter()
                .any(|shape| shape_text_rect(&shape.shape, label).is_some())
        };
        for line in lines {
            assert_eq!(drawn(line), said == Some(line), "{line} for {status:?}");
        }
        let checkbox = text_rect(&output.shapes, "Check for updates");
        let download = drawn("Download").then(|| text_rect(&output.shapes, "Download"));
        output.drop_without_applying_deltas();
        assert_eq!(download.is_some(), said == Some(lines[3]));

        // The box turns checking on in the copy the page edits; Download
        // asks for the release's page.
        for target in [Some(checkbox), download].into_iter().flatten() {
            for pressed in [true, false] {
                draw(vec![
                    egui::Event::PointerMoved(target.center()),
                    egui::Event::PointerButton {
                        pos: target.center(),
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: Default::default(),
                    },
                ])
                .drop_without_applying_deltas();
            }
        }
        assert!(settings.check_for_updates);
        match download {
            Some(_) => assert!(matches!(messages.as_slice(), [Message::OpenReleasePage])),
            None => assert!(messages.is_empty()),
        }
    }
}

#[test]
fn a_choice_made_in_settings_is_asked_for_at_once() {
    let (mut app, _) = App::boot(true, Settings::default());
    let _ = app.update(Message::ShowSettings(true));
    let context = egui::Context::default();
    theme::install(&context);
    let frame = |app: &App, events| {
        let mut messages = Vec::new();
        let output = context.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(720.0, 2000.0),
                )),
                events,
                ..Default::default()
            },
            |ui| {
                let status = super::super::notifications::Status::Off;
                show(ui, app, &mut messages, status, false);
            },
        );
        let checkbox = text_rect(&output.shapes, "Ask before opening a link");
        output.drop_without_applying_deltas();
        (messages, checkbox)
    };
    frame(&app, Vec::new());
    let (untouched, checkbox) = frame(&app, Vec::new());
    assert!(untouched.is_empty());

    let click = click_events(checkbox.center(), egui::PointerButton::Primary);
    let (asked, _) = frame(&app, click);
    assert!(matches!(asked[..], [Message::SetConfirmLinks(false)]));
    for message in asked {
        let _ = app.update(message);
    }
    assert!(!app.settings().confirm_links);
    // Applied, nothing is left to ask for.
    assert!(frame(&app, Vec::new()).0.is_empty());
}

#[test]
fn a_card_fills_the_page_however_little_it_says() {
    // Left to size itself a card stops at its longest line, which made
    // the settings read as a column with an empty panel beside it.
    let context = egui::Context::default();
    let mut card = 0.0;
    let mut page = 0.0;

    context
        .run_ui(egui::RawInput::default(), |ui| {
            ui.set_width(900.0);
            page = ui.available_width();
            card = section(ui, "Reading", |ui| {
                ui.label("short");
            })
            .rect
            .width();
        })
        .drop_without_applying_deltas();

    assert!(
        (card - page).abs() <= 1.0,
        "a card {card} wide on a page {page} wide"
    );
}

#[test]
fn only_the_preferences_changed_in_the_window_are_asked_for() {
    let current = Settings::default();
    let mut draft = current.clone();
    draft.window.width += 100.0;
    draft.panels.sidebar += 0.1;
    draft
        .accounts
        .set_folder(crate::mail::Folder::System(MailFolder::Spam));
    assert!(preference_changes(&current, &draft).is_empty());

    draft.confirm_links = false;
    draft.zoom = 1.15;
    draft.text_scale = 1.3;
    draft.show_unread_badge = false;
    draft.desktop_notifications = false;
    draft.appearance = Appearance::Light;
    draft.system_font = true;
    draft.check_recipient_protection = false;
    draft.save_drafts_on_close = true;
    draft.accept_international_domains = true;
    draft.search_device_offline = true;
    draft.show_hidden_text = true;
    draft.sender_text_styles = false;
    draft.data_tables = false;
    draft.show_inline_images = false;
    draft.check_for_updates = true;
    draft.notice_seconds = 8;
    draft.single_key_shortcuts = false;
    draft.graphics = Graphics::OpenGl;
    let changes = preference_changes(&current, &draft);
    assert_eq!(changes.len(), 19);
    assert!(
        changes
            .iter()
            .any(|message| matches!(message, Message::SetGraphics(Graphics::OpenGl)))
    );
    assert!(
        changes
            .iter()
            .any(|message| matches!(message, Message::SetSaveDraftsOnClose(true)))
    );
    assert!(
        changes
            .iter()
            .any(|message| matches!(message, Message::SetSingleKeyShortcuts(false)))
    );
    assert!(
        changes
            .iter()
            .any(|message| matches!(message, Message::SetCheckForUpdates(true)))
    );
    assert!(
        changes
            .iter()
            .any(|message| matches!(message, Message::SetNoticeSeconds(8)))
    );
    assert!(
        changes
            .iter()
            .any(|message| matches!(message, Message::SetSearchDeviceOffline(true)))
    );
    assert!(
        changes
            .iter()
            .any(|message| matches!(message, Message::SetCheckRecipientProtection(false)))
    );
    assert!(
        changes
            .iter()
            .any(|message| matches!(message, Message::SetAcceptInternationalDomains(true)))
    );
    assert!(
        changes
            .iter()
            .any(|message| matches!(message, Message::SetConfirmLinks(false)))
    );
    assert!(
        changes
            .iter()
            .any(|message| matches!(message, Message::SetZoom(zoom) if *zoom == 1.15))
    );
    assert!(
        changes
            .iter()
            .any(|message| matches!(message, Message::SetTextScale(scale) if *scale == 1.3))
    );
    assert!(
        changes
            .iter()
            .any(|message| matches!(message, Message::SetShowUnreadBadge(false)))
    );
    assert!(
        changes
            .iter()
            .any(|message| matches!(message, Message::SetDesktopNotifications(false)))
    );
    assert!(
        changes
            .iter()
            .any(|message| matches!(message, Message::SetAppearance(Appearance::Light)))
    );
    assert!(
        changes
            .iter()
            .any(|message| matches!(message, Message::SetSystemFont(true)))
    );
}

#[test]
fn following_the_system_and_choosing_a_scheme_again_reach_apply() {
    let dark = Settings::default();
    let mut light = Settings::default();
    light.appearance = Appearance::Light;
    let mut following = Settings::default();
    following.follow_system_appearance = true;
    assert!(matches!(
        preference_changes(&dark, &following)[..],
        [Message::SetFollowSystemAppearance(true)]
    ));
    assert!(matches!(
        preference_changes(&following, &dark)[..],
        [Message::SetAppearance(Appearance::Dark)]
    ));
    assert!(matches!(
        preference_changes(&following, &light)[..],
        [Message::SetAppearance(Appearance::Light)]
    ));
    assert!(preference_changes(&following, &following).is_empty());
    // A scheme changed while following still keeps following.
    let mut following_light = light.clone();
    following_light.follow_system_appearance = true;
    assert!(matches!(
        preference_changes(&dark, &following_light)[..],
        [
            Message::SetAppearance(Appearance::Light),
            Message::SetFollowSystemAppearance(true)
        ]
    ));
}

#[test]
fn the_theme_offers_the_system_s_and_both_schemes_on_every_system() {
    let shapes = drawn(SettingsSection::Appearance);
    for label in ["System", "Dark", "Light"] {
        assert!(visible_text_rect(&shapes, label).is_some(), "{label}");
    }
}

#[test]
fn graphics_are_offered_only_where_there_is_a_choice() {
    let shapes = drawn(SettingsSection::Advanced);
    for label in ["Graphics", "Automatic"] {
        assert_eq!(
            visible_text_rect(&shapes, label).is_some(),
            cfg!(any(target_os = "macos", target_os = "windows")),
            "{label}"
        );
    }
}

#[test]
fn zoom_steps_move_between_the_offered_levels() {
    assert_eq!(zoom_step(1.0, ZoomStep::In), 1.15);
    assert_eq!(zoom_step(1.0, ZoomStep::Out), 0.9);
    assert_eq!(zoom_step(1.5, ZoomStep::Reset), 1.0);
    // Either end stays put.
    assert_eq!(zoom_step(0.9, ZoomStep::Out), 0.9);
    assert_eq!(zoom_step(1.75, ZoomStep::In), 1.75);
    // A level from an older file joins the nearest offered one.
    assert_eq!(zoom_step(1.05, ZoomStep::In), 1.15);
    assert_eq!(zoom_step(1.05, ZoomStep::Out), 1.0);
}

#[test]
fn the_appearance_and_general_choices_show_their_whole_text_at_every_text_size() {
    for scale in TEXT_SCALES {
        let context = egui::Context::default();
        theme::install(&context);
        theme::set_text_scale(&context, scale);
        // The longest of each choice's labels.
        let mut settings = Settings::default();
        settings.notice_seconds = MAX_NOTICE_SECONDS;
        settings.text_scale = scale;
        let output = context.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(720.0, 4000.0),
                )),
                ..Default::default()
            },
            |ui| {
                for section in [SettingsSection::Appearance, SettingsSection::General] {
                    page(
                        ui,
                        section,
                        &mut settings,
                        &mut Vec::new(),
                        facts(None, &[]),
                    );
                }
            },
        );
        let shapes = output.shapes.clone();
        output.drop_without_applying_deltas();

        for label in [
            "Interface scale",
            "Text size",
            &percent_label(scale),
            "Where I left off",
            "10 seconds",
        ] {
            assert!(
                visible_text_rect(&shapes, label).is_some(),
                "{scale}: {label} is cut short"
            );
        }
    }
}

#[test]
fn every_offered_zoom_is_one_the_settings_would_keep() {
    // The panel must not offer a scale that loading clamps away, and the
    // scale a fresh install starts at has to be one of the choices.
    for step in ZOOM_STEPS {
        assert!(
            (crate::settings::MIN_ZOOM..=crate::settings::MAX_ZOOM).contains(&step),
            "{step} is outside what the settings keep"
        );
    }
    assert!(
        ZOOM_STEPS.contains(&Settings::default().zoom),
        "the scale everyone starts at has no button"
    );
}

/// The places of the widgets of `role` that a frame told screen readers of.
fn announced(output: &egui::FullOutput, role: egui::accesskit::Role) -> Vec<egui::Rect> {
    output
        .platform_output
        .accesskit_update
        .iter()
        .flat_map(|update| &update.nodes)
        .filter(|(_, node)| node.role() == role)
        .filter_map(|(_, node)| node.bounds())
        .map(|bounds| {
            egui::Rect::from_min_max(
                egui::pos2(bounds.x0 as f32, bounds.y0 as f32),
                egui::pos2(bounds.x1 as f32, bounds.y1 as f32),
            )
        })
        .collect()
}

#[test]
fn back_to_mail_ends_where_the_page_above_it_does() {
    let context = egui::Context::default();
    theme::install(&context);
    context.enable_accesskit();
    let (mut app, _) = App::boot(true, Settings::default());
    let _ = app.update(Message::ShowSettings(true));
    let mut page = egui::Rect::NOTHING;
    let output = context.run_ui(egui::RawInput::default(), |ui| {
        page = show(
            ui,
            &app,
            &mut Vec::new(),
            super::super::notifications::Status::Off,
            false,
        );
    });
    let buttons = announced(&output, egui::accesskit::Role::Button);
    output.drop_without_applying_deltas();
    // The page's own buttons come above it: the last is the one at its foot.
    let back = buttons.last().expect("Settings offers the way back");
    assert!(back.top() >= page.bottom(), "{back:?} under {page:?}");
    assert_eq!(back.right(), page.right());
}

#[test]
fn the_lists_of_a_section_are_one_width() {
    let context = egui::Context::default();
    theme::install(&context);
    context.enable_accesskit();
    for section in [SettingsSection::Appearance, SettingsSection::General] {
        let output = context.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(720.0, 4000.0),
                )),
                ..Default::default()
            },
            |ui| {
                page(
                    ui,
                    section,
                    &mut Settings::default(),
                    &mut Vec::new(),
                    facts(None, &[]),
                )
            },
        );
        let lists = announced(&output, egui::accesskit::Role::ComboBox);
        output.drop_without_applying_deltas();
        assert!(lists.len() > 1, "{section:?} lists {lists:?}");
        for list in &lists {
            assert_eq!(list.width(), lists[0].width(), "{section:?}: {lists:?}");
        }
    }
}
