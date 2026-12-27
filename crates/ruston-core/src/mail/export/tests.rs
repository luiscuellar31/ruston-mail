use super::*;
use crate::model::message::{MessageMetadata, Recipient};
use mail_parser::{MessageParser, MimeHeaders};

fn message() -> FullMessage {
    FullMessage {
        meta: MessageMetadata {
            subject: "Café résumé".into(),
            sender: Recipient {
                name: "Alícia".into(),
                address: "alice@example.test".into(),
                ..Default::default()
            },
            to_list: vec![Recipient::new("bob@example.test")],
            time: 1_700_000_000,
            ..Default::default()
        },
        body: "first\nsecond".into(),
        mime_type: "text/plain".into(),
        verdict: crate::crypto::Verdict::Verified,
        attachments: vec![],
        reply_tos: vec![],
        unsubscribe: None,
    }
}

#[test]
fn distinct_message_ids_have_distinct_filenames() {
    assert_ne!(export_filename("a+b"), export_filename("a/b"));
    assert!(!export_filename("a/b").contains('/'));
}

#[test]
fn subject_cannot_inject_a_second_header() {
    let mut full = message();
    full.meta.subject = "Hello\r\nBcc: attacker@example.test".into();
    full.meta.sender.name = "Alice\r\nX-Injected: yes".into();
    let eml = EmlWriter::new(Vec::new(), &full, None)
        .unwrap()
        .finish()
        .unwrap();
    assert!(!eml.windows(6).any(|window| window == b"\r\nBcc:"));
    assert!(!eml.windows(13).any(|window| window == b"\r\nX-Injected:"));
    let parsed = MessageParser::default().parse(&eml).unwrap();
    assert_eq!(parsed.subject(), Some("Hello  Bcc: attacker@example.test"));
    assert_eq!(
        parsed.from().unwrap().first().unwrap().name.as_deref(),
        Some("Alice  X-Injected: yes")
    );
}

#[test]
fn an_export_keeps_what_places_it_in_its_conversation() {
    let mut full = message();
    full.meta.external_id = Some("<answer@mail.example.test>".into());
    full.reply_tos = vec![Recipient::new("replies@example.test")];
    let original = "In-Reply-To: <parent@mail.example.test>\r\n\
                    References: <root@mail.example.test> <parent@mail.example.test>\r\n";
    let eml = EmlWriter::new(Vec::new(), &full, Some(original))
        .unwrap()
        .finish()
        .unwrap();

    let parsed = MessageParser::default().parse(&eml).unwrap();
    assert_eq!(parsed.message_id(), Some("answer@mail.example.test"));
    assert_eq!(
        parsed.in_reply_to().as_text_list().unwrap(),
        ["parent@mail.example.test"]
    );
    assert_eq!(
        parsed.references().as_text_list().unwrap(),
        ["root@mail.example.test", "parent@mail.example.test"]
    );
    assert_eq!(
        parsed
            .reply_to()
            .unwrap()
            .first()
            .unwrap()
            .address
            .as_deref(),
        Some("replies@example.test")
    );
}

#[test]
fn an_export_leaves_out_ids_it_cannot_write_safely() {
    let mut full = message();
    full.meta.external_id = Some("evil@example.test>\r\nBcc: attacker@example.test".into());
    // Proton names the sender when the message set no Reply-To.
    full.reply_tos = vec![full.meta.sender.clone()];
    let original = "References: <root@example.test> <réponse@example.test>\r\n";
    let eml = EmlWriter::new(Vec::new(), &full, Some(original))
        .unwrap()
        .finish()
        .unwrap();

    assert!(!eml.windows(6).any(|window| window == b"\r\nBcc:"));
    let parsed = MessageParser::default().parse(&eml).unwrap();
    assert_eq!(parsed.message_id(), None);
    assert_eq!(
        parsed.references().as_text_list().unwrap(),
        ["root@example.test"]
    );
    assert!(parsed.reply_to().is_none(), "the sender is not repeated");
}

#[test]
fn eml_round_trips_unicode_headers_body_and_attachment() {
    let mut full = message();
    let attachment = Attachment {
        name: "résumé très long 2026.pdf".into(),
        mime_type: Some("application/pdf".into()),
        ..Default::default()
    };
    full.attachments.push(attachment.clone());
    let bytes: Vec<u8> = (0..200).map(|value| value as u8).collect();
    let mut writer = EmlWriter::new(Vec::new(), &full, None).unwrap();
    writer.attachment(&attachment, &bytes).unwrap();
    let eml = writer.finish().unwrap();

    let parsed = MessageParser::default().parse(&eml).unwrap();
    assert_eq!(parsed.subject(), Some("Café résumé"));
    assert_eq!(
        parsed.from().unwrap().first().unwrap().name.as_deref(),
        Some("Alícia")
    );
    assert_eq!(parsed.body_text(0).as_deref(), Some("first\r\nsecond"));
    assert_eq!(parsed.attachment_count(), 1);
    let attached = parsed.attachment(0).unwrap();
    assert_eq!(
        attached.attachment_name(),
        Some("résumé très long 2026.pdf")
    );
    assert_eq!(attached.contents(), bytes);
}

#[test]
fn base64_lines_hold_76_characters_and_text_ends_lines_with_crlf() {
    let mut bytes = Vec::new();
    write_base64_bytes(&mut bytes, &[0u8; 200]).unwrap();
    let lines: Vec<usize> = String::from_utf8(bytes)
        .unwrap()
        .split_terminator("\r\n")
        .map(str::len)
        .collect();
    // 200 bytes: three lines of 57, then 29.
    assert_eq!(lines, [76, 76, 76, 40]);

    let mut text = Vec::new();
    write_base64_text(&mut text, "a\rb\nc\r\nd").unwrap();
    let encoded = String::from_utf8(text).unwrap();
    let decoded = STANDARD.decode(encoded.trim_end()).unwrap();
    assert_eq!(decoded, b"a\r\nb\r\nc\r\nd");
}

#[test]
fn eml_without_attachments_has_a_single_text_part() {
    let eml = EmlWriter::new(Vec::new(), &message(), None)
        .unwrap()
        .finish()
        .unwrap();
    let parsed = MessageParser::default().parse(&eml).unwrap();
    assert_eq!(parsed.body_text(0).as_deref(), Some("first\r\nsecond"));
    assert_eq!(parsed.attachment_count(), 0);
}

#[test]
fn existing_export_is_not_overwritten() {
    let dir = std::env::temp_dir().join(format!(
        "ruston-export-test-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir(&dir).unwrap();
    let path = dir.join(export_filename("a+b"));
    std::fs::write(&path, b"existing").unwrap();
    assert_eq!(
        create_private(&path).unwrap_err().kind(),
        std::io::ErrorKind::AlreadyExists
    );
    assert_eq!(std::fs::read(&path).unwrap(), b"existing");
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn placing_an_export_never_replaces_what_is_there() {
    let dir = std::env::temp_dir().join(format!(
        "ruston-export-place-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir(&dir).unwrap();
    let temp = dir.join(".message.eml.tmp");
    let path = dir.join("message.eml");

    std::fs::write(&temp, b"first").unwrap();
    let first = place_export(&temp, &path).unwrap();
    std::fs::remove_file(&temp).unwrap();
    std::fs::write(&temp, b"second").unwrap();
    let second = place_export(&temp, &path).unwrap();
    // A dangling symbolic link is a name already taken, not a target.
    #[cfg(unix)]
    let through_link = {
        let link = dir.join("link.eml");
        std::os::unix::fs::symlink(dir.join("missing.eml"), &link).unwrap();
        place_export(&temp, &link).unwrap()
    };
    let kept = std::fs::read(&path).unwrap();
    let missing_created = dir.join("missing.eml").exists();
    std::fs::remove_dir_all(dir).unwrap();

    assert!(first);
    assert!(!second);
    assert_eq!(kept, b"first");
    #[cfg(unix)]
    assert!(!through_link);
    assert!(!missing_created);
}

#[test]
fn invalid_address_and_mime_type_cannot_inject_headers() {
    let mut full = message();
    full.meta.sender.address = "alice@example.test\r\nBcc: attacker@example.test".into();
    assert!(EmlWriter::new(Vec::new(), &full, None).is_err());

    let mut full = message();
    let attachment = Attachment {
        name: "report.pdf".into(),
        mime_type: Some("application/pdf\r\nX-Injected: yes".into()),
        ..Default::default()
    };
    full.attachments.push(attachment.clone());
    let mut writer = EmlWriter::new(Vec::new(), &full, None).unwrap();
    writer.attachment(&attachment, b"file").unwrap();
    let eml = writer.finish().unwrap();
    assert!(!eml.windows(13).any(|window| window == b"\r\nX-Injected:"));
    assert!(
        eml.windows(b"Content-Type: application/octet-stream".len())
            .any(|window| window == b"Content-Type: application/octet-stream")
    );
}

#[test]
fn the_date_header_is_the_message_s_time_in_utc() {
    let date_of = |time: i64| {
        let mut full = message();
        full.meta.time = time;
        let eml = EmlWriter::new(Vec::new(), &full, None)
            .unwrap()
            .finish()
            .unwrap();
        let text = String::from_utf8_lossy(&eml).into_owned();
        text.lines()
            .find_map(|line| line.strip_prefix("Date: ").map(str::to_owned))
            .unwrap()
    };
    assert_eq!(date_of(1_700_000_000), "Tue, 14 Nov 2023 22:13:20 +0000");
    // A day of one digit is written as one.
    assert_eq!(date_of(1_701_388_800), "Fri, 1 Dec 2023 00:00:00 +0000");
    assert_eq!(date_of(-1), "Wed, 31 Dec 1969 23:59:59 +0000");
    // A time no date can hold is written as the epoch.
    for beyond in [i64::MAX, i64::MIN] {
        assert_eq!(date_of(beyond), "Thu, 1 Jan 1970 00:00:00 +0000");
    }
}
