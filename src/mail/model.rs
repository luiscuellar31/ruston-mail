use std::collections::HashMap;

use serde::{Deserialize, Serialize};

pub use ruston_core::html::rich::{BlockKind, RichBlock, RichBody, RichSpan};

/// Standard Proton Mail folders supported by Ruston's mailbox view.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum MailFolder {
    Inbox,
    Drafts,
    Sent,
    Starred,
    Archive,
    Spam,
    Trash,
}

impl MailFolder {
    pub const ALL: [Self; 7] = [
        Self::Inbox,
        Self::Drafts,
        Self::Sent,
        Self::Starred,
        Self::Archive,
        Self::Spam,
        Self::Trash,
    ];

    /// Whether mail actually lives in this folder, so a row can be moved back
    /// into it. Starred is a label, and Sent and Drafts describe origin.
    pub fn is_location(self) -> bool {
        matches!(self, Self::Inbox | Self::Archive | Self::Spam | Self::Trash)
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Inbox => "Inbox",
            Self::Drafts => "Drafts",
            Self::Sent => "Sent",
            Self::Starred => "Starred",
            Self::Archive => "Archive",
            Self::Spam => "Spam",
            Self::Trash => "Trash",
        }
    }
}

/// What a place the account made is: somewhere mail lives, or a name mail
/// carries while living somewhere else.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum CustomKind {
    /// A folder: mail is in it, and moving a row elsewhere takes it out.
    Folder,
    /// A label: mail keeps its folder and carries this name as well.
    Label,
    /// A label kept on this device alone: Proton does not know it, and its
    /// ID is never sent there.
    Local,
}

/// A system folder or account-owned folder/label.
/// The Proton layer maps it to a wire identifier.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Folder {
    /// System folders are stored by name, for example `"Inbox"`.
    System(MailFolder),
    Custom {
        id: String,
        name: String,
        kind: CustomKind,
    },
}

impl Folder {
    pub const INBOX: Self = Self::System(MailFolder::Inbox);

    /// A folder the account made.
    pub fn custom(id: impl Into<String>, name: impl Into<String>) -> Self {
        Self::Custom {
            id: id.into(),
            name: name.into(),
            kind: CustomKind::Folder,
        }
    }

    /// A label the account made.
    pub fn label(id: impl Into<String>, name: impl Into<String>) -> Self {
        Self::Custom {
            id: id.into(),
            name: name.into(),
            kind: CustomKind::Label,
        }
    }

    /// A label this device keeps for the account.
    pub fn local(id: impl Into<String>, name: impl Into<String>) -> Self {
        Self::Custom {
            id: id.into(),
            name: name.into(),
            kind: CustomKind::Local,
        }
    }

    /// Whether this is a label only this device keeps.
    pub fn is_local(&self) -> bool {
        self.kind() == Some(CustomKind::Local)
    }

    pub fn name(&self) -> &str {
        match self {
            Self::System(folder) => folder.name(),
            Self::Custom { name, .. } => name,
        }
    }

    /// The system folder this is, if it is one. Rules that only make sense
    /// for Proton's own folders ask through this.
    pub fn system(&self) -> Option<MailFolder> {
        match self {
            Self::System(folder) => Some(*folder),
            Self::Custom { .. } => None,
        }
    }

    /// Trash or Spam: the folders mail is deleted from for good, a row at a
    /// time or all of it.
    pub fn deletes_for_good(&self) -> bool {
        matches!(self.system(), Some(MailFolder::Trash | MailFolder::Spam))
    }

    /// What Proton calls a place the account made. Proton's own folders are
    /// named by the Proton layer instead, so this is `None` for them.
    pub fn custom_id(&self) -> Option<&str> {
        match self {
            Self::System(_) => None,
            Self::Custom { id, .. } => Some(id),
        }
    }

    /// What kind of place the account made this one as; `None` for Proton's
    /// own folders.
    pub fn kind(&self) -> Option<CustomKind> {
        match self {
            Self::System(_) => None,
            Self::Custom { kind, .. } => Some(*kind),
        }
    }

    /// Whether mail actually lives here, so a row can be moved back into it.
    /// A label is a name mail carries, not a place it sits in.
    pub fn is_location(&self) -> bool {
        match self {
            Self::System(folder) => folder.is_location(),
            Self::Custom { kind, .. } => *kind == CustomKind::Folder,
        }
    }
}

/// How many levels Proton lets folders nest: a folder, one inside it, and one
/// inside that.
pub const FOLDER_LEVELS: u8 = 3;

/// The colors Proton takes for a label, as `[r, g, b]`, each with a name to
/// say it by. It refuses any other.
pub const LABEL_COLORS: [([u8; 3], &str); 20] = [
    ([0x80, 0x80, 0xFF], "Purple"),
    ([0xDB, 0x60, 0xD6], "Pink"),
    ([0xEC, 0x3E, 0x7C], "Red"),
    ([0xF7, 0x84, 0x00], "Orange"),
    ([0x93, 0x6D, 0x58], "Brown"),
    ([0x41, 0x5D, 0xF0], "Blue"),
    ([0x17, 0x9F, 0xD9], "Sky blue"),
    ([0x1D, 0xA5, 0x83], "Teal"),
    ([0x3C, 0xBB, 0x3A], "Green"),
    ([0xB4, 0xA4, 0x0E], "Olive"),
    ([0x52, 0x52, 0xCC], "Dark purple"),
    ([0xA8, 0x39, 0xA4], "Dark pink"),
    ([0xBA, 0x1E, 0x55], "Dark red"),
    ([0xC4, 0x48, 0x00], "Dark orange"),
    ([0x54, 0x47, 0x3F], "Dark brown"),
    ([0x27, 0x3E, 0xB2], "Dark blue"),
    ([0x0A, 0x77, 0xA6], "Dark sky blue"),
    ([0x0F, 0x73, 0x5A], "Dark teal"),
    ([0x25, 0x87, 0x23], "Dark green"),
    ([0x80, 0x73, 0x04], "Dark olive"),
];

/// How the sidebar shows a place the account made, kept apart from its
/// [`Folder`], whose equality and saved form name only the place.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PlaceLook {
    /// How many folders a folder sits inside: 0 at the top.
    pub depth: u8,
    /// A label's color, when Proton gives it as `#RRGGBB`.
    pub color: Option<[u8; 3]>,
}

/// The account's own folders and labels, in the order the sidebar lists
/// them, a folder's subfolders right after it, and how each one looks.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct OwnPlaces {
    pub folders: Vec<Folder>,
    /// By custom ID; a place without one looks plain.
    pub looks: HashMap<String, PlaceLook>,
}

impl From<MailFolder> for Folder {
    fn from(folder: MailFolder) -> Self {
        Self::System(folder)
    }
}

/// What a mailbox row opens in the reader.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SummaryKind {
    /// A Proton conversation shown as one thread.
    Conversation,
    /// One message that Ruston shows on its own instead of inside its Proton
    /// conversation.
    Message,
}

/// Inbox metadata used for notification detection without reading bodies.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IncomingMail {
    pub id: String,
    pub time: i64,
    pub unread: bool,
    pub sender: String,
    pub subject: String,
}

/// The conversation metadata shown in the mailbox list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConversationSummary {
    /// Conversation ID, or message ID for `SummaryKind::Message` rows.
    pub id: String,
    pub kind: SummaryKind,
    pub subject: Option<String>,
    /// Senders, or recipients in Sent and Drafts.
    pub correspondents: Option<String>,
    /// Locally available senders and recipients used by mailbox search.
    pub participants: Vec<MailAddress>,
    /// Locally available conversation snippet. `None` when the backend omits it.
    pub preview: Option<String>,
    /// Unix timestamp in seconds.
    pub time: Option<i64>,
    pub unread: bool,
    pub starred: bool,
    pub message_count: u32,
    /// Whether any message carries a file: the list shows a paperclip, and
    /// files are fetched only when someone saves one.
    pub has_attachments: bool,
    /// Proton's IDs of the labels and folders it is filed under, Proton's
    /// own included: the list marks the account's labels among them.
    pub labels: Vec<String>,
}

/// A mail address. Either part may be missing in server data.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MailAddress {
    pub name: Option<String>,
    pub address: String,
}

impl MailAddress {
    /// The display name, falling back to the address. `None` when both are empty.
    pub fn display_name(&self) -> Option<&str> {
        self.name
            .as_deref()
            .filter(|name| !name.is_empty())
            .or((!self.address.is_empty()).then_some(self.address.as_str()))
    }
}

/// What the reader shows in place of a message it could not decrypt.
pub const UNREADABLE_NOTICE: &str = "Ruston Mail could not decrypt this message.";

/// A message body.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MessageBody {
    PlainText(String),
    /// Structure and inline styles taken from an HTML body. Nothing in it
    /// runs scripts or loads remote content.
    Rich(RichBody),
    /// The message downloaded but could not be decrypted, so there is no
    /// body to show.
    Unreadable,
}

impl MessageBody {
    /// The body as plain text, for quoting it in an answer.
    pub fn plain_text(&self) -> String {
        match self {
            Self::PlainText(text) => text.clone(),
            Self::Rich(rich) => rich.plain_text(),
            Self::Unreadable => String::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MailMessage {
    pub id: String,
    /// Proton's ID for the account's address the message belongs to: the
    /// one it reached, or the one it went out from. An answer goes out from
    /// that address unless another is chosen.
    pub address_id: String,
    pub sender: MailAddress,
    pub to: Vec<MailAddress>,
    pub cc: Vec<MailAddress>,
    /// Known only for mail the account sent itself.
    pub bcc: Vec<MailAddress>,
    /// Where a reply goes, as core sends it: the Reply-To addresses the
    /// message asks for, or its sender.
    pub reply_to: Vec<String>,
    /// What Reply all adds as Cc: the other recipients, without the account's
    /// own addresses.
    pub reply_all_cc: Vec<String>,
    /// The message's Reply-To sends replies somewhere other than its sender.
    pub reply_redirected: bool,
    /// Unix timestamp in seconds.
    pub time: Option<i64>,
    /// Whether Proton still counts this message as unread.
    pub unread: bool,
    /// Whether it is a draft: written, and not sent yet.
    pub is_draft: bool,
    /// How to leave the mailing list it came from, if it says so.
    pub unsubscribe: Option<super::Unsubscribe>,
    pub body: MessageBody,
    /// Core's signature verification result for this body, before rendering.
    pub verdict: super::Verdict,
    /// Files the message carries, without their contents: those are fetched
    /// only when someone asks to save one.
    pub attachments: Vec<MailAttachment>,
}

/// A file on a message, or a part of its body, such as a picture some apps
/// place within the text, which can be saved the same way.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MailAttachment {
    pub id: String,
    pub name: String,
    /// Size in bytes, as the server reports it.
    pub size: u64,
    /// Whether it belongs within the body rather than beside it.
    pub inline: bool,
    /// The ID a body names it by, when it shows it as a picture.
    pub content_id: Option<String>,
}

/// A conversation with its messages, as shown in the reader.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConversationDetail {
    pub id: String,
    pub subject: Option<String>,
    pub messages: Vec<MailMessage>,
    /// Folder and label identifiers reported by Proton.
    pub labels: Vec<String>,
}

impl ConversationDetail {
    /// Whether the conversation carries a label the account made.
    #[cfg(test)]
    pub fn carries(&self, label: &Folder) -> bool {
        label
            .custom_id()
            .is_some_and(|id| self.labels.iter().any(|carried| carried == id))
    }

    /// Records a label the conversation was just given or had taken away, so
    /// the reader shows the change without asking the server again.
    pub fn set_label(&mut self, label: &Folder, on: bool) {
        let Some(id) = label.custom_id() else {
            return;
        };
        self.labels.retain(|carried| carried != id);
        if on {
            self.labels.push(id.to_owned());
        }
    }
}

/// Which of a folder's conversations a listing shows.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum ListFilter {
    #[default]
    All,
    /// Only those with a message still unread.
    Unread,
    /// Only those with every message read.
    Read,
    /// Only those that carry a file.
    WithFiles,
}

impl ListFilter {
    /// Whether this filter lists `row`, as its own flags tell: a message of a
    /// conversation split into its messages, as much as a conversation.
    pub fn shows(self, row: &ConversationSummary) -> bool {
        match self {
            Self::All => true,
            Self::Unread => row.unread,
            Self::Read => !row.unread,
            Self::WithFiles => row.has_attachments,
        }
    }
}

/// The order a listing puts a folder's conversations in, by date.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum ListOrder {
    #[default]
    NewestFirst,
    OldestFirst,
}

impl ListOrder {
    /// `time` as a number that is higher the earlier this order lists it, so
    /// whatever keeps rows in order compares these alone, either way round.
    pub fn rank(self, time: i64) -> i64 {
        match self {
            Self::NewestFirst => time,
            // Reversed without the overflow negating the lowest date has.
            Self::OldestFirst => !time,
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct ConversationPage {
    pub conversations: Vec<ConversationSummary>,
    /// Total conversations in the folder, across all pages.
    pub total: u32,
    /// Candidates for progressive thread inspection.
    pub inspect_candidates: Vec<String>,
}

/// Unread conversation counts per folder. A missing folder means unknown.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MailboxCounts {
    unread: HashMap<Folder, u32>,
}

impl MailboxCounts {
    pub fn unread(&self, folder: &Folder) -> Option<u32> {
        self.unread.get(folder).copied()
    }
}

impl FromIterator<(Folder, u32)> for MailboxCounts {
    fn from_iter<I: IntoIterator<Item = (Folder, u32)>>(iter: I) -> Self {
        Self {
            unread: iter.into_iter().collect(),
        }
    }
}

/// A change applied to the selected mailbox row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MailAction {
    /// Relabels the row into a folder; nothing is ever deleted.
    MoveTo(Folder),
    SetUnread(bool),
    SetStarred(bool),
    /// Gives the row a label the account made, or takes it away. The row
    /// stays in whatever folder it is already in.
    SetLabel {
        label: Folder,
        on: bool,
    },
    /// Deletes the row for good from Trash or Spam, once the person has
    /// confirmed it. Nothing brings it back.
    DeleteForever,
}

impl MailAction {
    /// The folder a move sends the row to; `None` for flag changes.
    pub fn destination(&self) -> Option<&Folder> {
        match self {
            Self::MoveTo(folder) => Some(folder),
            // A label leaves the row where it is, so there is nothing to
            // take back, and what is deleted goes nowhere.
            Self::SetUnread(_)
            | Self::SetStarred(_)
            | Self::SetLabel { .. }
            | Self::DeleteForever => None,
        }
    }

    /// Whether the action marks the row read or unread, as an automatic read
    /// of the same row does.
    pub fn changes_read(&self) -> bool {
        matches!(self, Self::SetUnread(_))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MailboxError {
    Connection,
    SessionExpired,
    /// The saved session could not be read or saved, for example because
    /// the system's password storage is locked. Unlocking it is enough, so
    /// the mailbox stays open.
    SessionUnavailable,
    Service,
    Unavailable,
    AttachmentVerificationFailed,
}

/// Why a folder or a label was not made, changed or deleted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FolderError {
    /// Proton refused it and says why: a name already taken, or as many
    /// folders as the plan allows.
    Refused(String),
    Mailbox(MailboxError),
}

impl FolderError {
    pub fn message(&self) -> &str {
        match self {
            Self::Refused(why) => why,
            Self::Mailbox(error) => error.place_message(),
        }
    }
}

/// A session Proton no longer accepts, whatever was being done.
pub(crate) const SESSION_EXPIRED: &str = "Your Proton session has expired. Sign in again.";

/// An attachment whose signature does not check out, whatever was being done.
const ATTACHMENT_UNVERIFIED: &str = "Ruston Mail could not verify the attachment signature.";

/// The saved session can be fixed in place, or replaced by signing in again.
const SESSION_UNAVAILABLE: &str = "Ruston Mail could not access the saved Proton session. \
    Unlock your password storage and try again, or sign in again.";

impl MailboxError {
    pub fn folder_message(self) -> &'static str {
        match self {
            Self::Connection => "Ruston Mail could not connect to Proton.",
            Self::SessionExpired => SESSION_EXPIRED,
            Self::SessionUnavailable => SESSION_UNAVAILABLE,
            Self::Service => "Proton Mail could not load this folder. Try again later.",
            Self::Unavailable => "Ruston Mail could not load this folder. Try again.",
            Self::AttachmentVerificationFailed => ATTACHMENT_UNVERIFIED,
        }
    }

    pub fn conversation_message(self) -> &'static str {
        match self {
            Self::Connection => "Ruston Mail could not connect to load this conversation.",
            Self::SessionExpired => SESSION_EXPIRED,
            Self::SessionUnavailable => SESSION_UNAVAILABLE,
            Self::Service => "Proton Mail could not load this conversation. Try again later.",
            Self::Unavailable => "Ruston Mail could not load this conversation. Try again.",
            Self::AttachmentVerificationFailed => ATTACHMENT_UNVERIFIED,
        }
    }

    /// Why a folder or a label stays as it was.
    pub fn place_message(self) -> &'static str {
        match self {
            Self::Connection => "Ruston Mail could not connect to Proton.",
            Self::SessionExpired => SESSION_EXPIRED,
            Self::SessionUnavailable => SESSION_UNAVAILABLE,
            Self::Service => "Proton Mail could not make this change. Try again later.",
            Self::Unavailable => "Ruston Mail could not make this change. Try again.",
            Self::AttachmentVerificationFailed => ATTACHMENT_UNVERIFIED,
        }
    }

    pub fn action_message(self) -> &'static str {
        match self {
            Self::Connection => "Ruston Mail could not connect to update this conversation.",
            Self::SessionExpired => SESSION_EXPIRED,
            Self::SessionUnavailable => SESSION_UNAVAILABLE,
            Self::Service => "Proton Mail could not update this conversation. Try again later.",
            Self::Unavailable => "Ruston Mail could not update this conversation. Try again.",
            Self::AttachmentVerificationFailed => ATTACHMENT_UNVERIFIED,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn system_folder_uses_its_name_in_settings() {
        let stored: Folder = serde_json::from_str("\"Archive\"").unwrap();

        assert_eq!(stored, Folder::System(MailFolder::Archive));
        assert_eq!(stored.name(), "Archive");
    }

    #[test]
    fn a_custom_folder_survives_a_round_trip() {
        let folder = Folder::custom("kZ9", "Invoices");

        let text = serde_json::to_string(&folder).unwrap();
        assert_eq!(serde_json::from_str::<Folder>(&text).unwrap(), folder);

        assert_eq!(folder.name(), "Invoices");
        assert_eq!(folder.system(), None);
        // A folder someone made is somewhere mail lives, so a move can be
        // taken back into it, unlike Starred or Sent.
        assert!(folder.is_location());
        assert!(!Folder::System(MailFolder::Starred).is_location());
        assert!(Folder::INBOX.is_location());
    }

    #[test]
    fn a_label_survives_a_round_trip_and_is_not_a_location() {
        let label = Folder::label("wN2", "Receipts");

        let text = serde_json::to_string(&label).unwrap();
        assert_eq!(serde_json::from_str::<Folder>(&text).unwrap(), label);

        assert_eq!(label.name(), "Receipts");
        assert_eq!(label.kind(), Some(CustomKind::Label));
        // Mail keeps its folder while carrying a label, so a row that leaves
        // the folder it sits in cannot be put back through the label view.
        assert!(!label.is_location());
    }

    #[test]
    fn a_custom_folder_requires_its_kind_in_settings() {
        let incomplete = r#"{"id": "kZ9", "name": "Invoices"}"#;
        assert!(serde_json::from_str::<Folder>(incomplete).is_err());
    }

    #[test]
    fn a_conversation_remembers_the_labels_it_carries() {
        let receipts = Folder::label("wN2", "Receipts");
        let mut detail = ConversationDetail {
            id: "c".to_owned(),
            subject: None,
            messages: Vec::new(),
            labels: vec!["0".to_owned()],
        };

        assert!(!detail.carries(&receipts));
        detail.set_label(&receipts, true);
        assert!(detail.carries(&receipts));

        // Giving the same label again records it once, not twice.
        detail.set_label(&receipts, true);
        assert_eq!(detail.labels.iter().filter(|id| *id == "wN2").count(), 1);

        detail.set_label(&receipts, false);
        assert!(!detail.carries(&receipts));
        // Proton's own folders are named in the Proton layer, so asking about
        // one here answers no rather than guessing at an identifier.
        assert!(!detail.carries(&Folder::INBOX));
        // Through all of it the folder the mail sits in is left alone.
        assert_eq!(detail.labels, ["0"]);
    }

    #[test]
    fn a_label_change_is_not_a_move() {
        let action = MailAction::SetLabel {
            label: Folder::label("wN2", "Receipts"),
            on: true,
        };

        // Nothing left its folder, so there is nothing to take back.
        assert_eq!(action.destination(), None);
    }

    fn spans(text: &str) -> Vec<RichSpan> {
        vec![RichSpan {
            text: text.to_owned(),
            ..RichSpan::default()
        }]
    }

    #[test]
    fn plain_text_covers_both_body_kinds() {
        let rich = MessageBody::Rich(RichBody {
            blocks: vec![RichBlock {
                kind: BlockKind::Paragraph(spans("Hi")),
                quote_depth: 0,
                hidden: false,
                centered: false,
                joined: false,
            }],
            ..RichBody::default()
        });

        assert_eq!(MessageBody::PlainText("Hi".into()).plain_text(), "Hi");
        assert_eq!(rich.plain_text(), "Hi\n");
        assert_eq!(RichBody::default().plain_text(), "");
    }
}
