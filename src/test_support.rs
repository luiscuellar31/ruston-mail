//! Helpers the desktop's tests share.

use std::path::PathBuf;

use crate::app::RequestId;
use crate::mail::{
    ConversationSummary, Folder, MailAddress, MailFolder, MailMessage, MessageBody, SummaryKind,
    Verdict,
};

/// One of Proton's own folders, as a place to list from.
pub(crate) fn sys(folder: MailFolder) -> Folder {
    Folder::System(folder)
}

/// An empty folder of its own for one test, named after `label`.
pub(crate) fn scratch_folder(label: &str) -> PathBuf {
    let folder = std::env::temp_dir().join(format!("ruston-{label}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).expect("a scratch folder");
    folder
}

/// A row of a list, `id`, with nothing said of it: one message, read, with
/// no subject, sender, date, star, file or label. A test names what it needs
/// over it.
pub(crate) fn summary(id: &str) -> ConversationSummary {
    ConversationSummary {
        id: id.to_owned(),
        kind: SummaryKind::Conversation,
        subject: None,
        correspondents: None,
        participants: Vec::new(),
        preview: None,
        time: None,
        unread: false,
        starred: false,
        message_count: 1,
        has_attachments: false,
        labels: Vec::new(),
    }
}

/// A message, `id`, with nothing said of it: read, undated, from and to
/// nobody, with no words, files or checked signature. A test names what it
/// needs over it.
pub(crate) fn message(id: &str) -> MailMessage {
    MailMessage {
        is_draft: false,
        id: id.to_owned(),
        address_id: String::new(),
        sender: MailAddress::default(),
        to: Vec::new(),
        cc: Vec::new(),
        bcc: Vec::new(),
        reply_to: Vec::new(),
        reply_all_cc: Vec::new(),
        reply_redirected: false,
        time: None,
        unread: false,
        unsubscribe: None,
        body: MessageBody::PlainText(String::new()),
        verdict: Verdict::Unverified,
        attachments: Vec::new(),
    }
}

/// The requests a mailbox opens with in the tests, at boot and in their
/// `open` helpers: its first page, then its counts.
pub(crate) const OPENING_PAGE: RequestId = 1;
pub(crate) const OPENING_COUNTS: RequestId = 2;
/// A request ID no test issues: a reply to it answers nothing pending.
pub(crate) const NEVER_ISSUED: RequestId = 99;
