//! What the terminal interface reads from a Proton account or from the
//! offline demo, through the same calls, and the changes it makes to a
//! conversation; opened once for the whole session. It returns core's types;
//! how they look is the interface's business.

use crate::demo::{self, DemoSession};
use futures::StreamExt;
use ruston_core::mail::attachments::save_under_free_name;
use ruston_core::mail::read::search_window;
use ruston_core::model::conversations_of;
use ruston_core::model::enums::{label_ids, label_type};
use ruston_core::{
    AddressInfo, Client, Conversation, ConversationMessage, DraftContent, Error, Label, LabelCount,
    ListOptions, MessageMetadata, Quote, Recipient, RecipientProtection, Result, SearchOpts,
    SendOptions,
};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// How many conversations a page of the list holds.
pub(crate) const PAGE_SIZE: u32 = 50;

/// How many messages a search of the local index lists at most.
const LOCAL_LIMIT: u32 = 200;

/// How many recipients' keys are looked up at once, as the desktop does.
const PROTECTION_LOOKUPS: usize = 4;

/// The system folders the desktop shows, in its order.
const SYSTEM_FOLDERS: [(&str, &str); 7] = [
    (label_ids::INBOX, "Inbox"),
    (label_ids::DRAFTS, "Drafts"),
    (label_ids::SENT, "Sent"),
    (label_ids::STARRED, "Starred"),
    (label_ids::ARCHIVE, "Archive"),
    (label_ids::SPAM, "Spam"),
    (label_ids::TRASH, "Trash"),
];

#[derive(Clone)]
pub(crate) enum Mailbox {
    /// A signed-in account, shared by every task the interface runs.
    Proton(Arc<Client>),
    /// The offline demo's fictional mail, as this session has changed it.
    Demo(Arc<DemoSession>),
}

/// A change the interface makes to a conversation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Change {
    /// Star it, or take its star away.
    Star(bool),
    /// Mark it read, or unread in the place it is listed in.
    Read(bool),
    /// Move it to the folder with this label ID, such as Archive or Trash.
    Move(String),
    /// Put the label with this ID on it.
    Label(String),
    /// Take the label with this ID off it.
    Unlabel(String),
    /// Delete it forever from the place it is listed in, Trash or Spam.
    Delete,
}

/// What a message answers, if anything. Core writes an answer's subject and
/// quotes the original under its text, unless told to leave it out.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum OutgoingKind {
    New,
    /// A reply to the message `message_id`, with `everyone` to all it
    /// reached as well as its sender.
    Reply {
        message_id: String,
        everyone: bool,
        quote: Quote,
    },
    /// The message `message_id` passed on, with its files but those whose
    /// IDs are in `leave_out`.
    Forward {
        message_id: String,
        quote: Quote,
        leave_out: Vec<String>,
    },
}

impl OutgoingKind {
    /// Whether the original goes under the text; a new message answers
    /// nothing.
    pub(crate) fn quote(&self) -> Quote {
        match self {
            Self::New => Quote::default(),
            Self::Reply { quote, .. } | Self::Forward { quote, .. } => *quote,
        }
    }
}

/// A message ready to leave, or to be saved in Drafts, as plain text: from
/// the account's primary address, or for an answer, from the address the
/// original reached.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Outgoing {
    pub(crate) kind: OutgoingKind,
    pub(crate) to: Vec<String>,
    pub(crate) cc: Vec<String>,
    pub(crate) bcc: Vec<String>,
    pub(crate) subject: String,
    pub(crate) body: String,
    /// Files of this computer it carries.
    pub(crate) attachments: Vec<PathBuf>,
    /// The ID of the draft in Proton it was opened from, which it is written
    /// over, from that draft's own address; what the draft answers stays
    /// with it there.
    pub(crate) draft: Option<String>,
    /// Whether `body` is HTML: that of a draft written as HTML, whose text
    /// was left as it opened.
    pub(crate) html: bool,
}

impl Outgoing {
    /// Everyone it goes to, each once whatever the case of their address,
    /// To before Cc before Bcc.
    pub(crate) fn recipients(&self) -> Vec<String> {
        let mut seen = HashSet::new();
        self.to
            .iter()
            .chain(&self.cc)
            .chain(&self.bcc)
            .filter(|address| seen.insert(address.to_ascii_lowercase()))
            .cloned()
            .collect()
    }
}

/// Why a message did not go, or may not have.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum SendFailure {
    /// Proton may have taken it, but that could not be confirmed.
    Unconfirmed,
    /// It was not sent, for this reason.
    Failed(String),
}

/// A place to list mail from: a system folder, or one of the account's own
/// folders or labels.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Place {
    /// The label ID that lists it.
    pub(crate) id: String,
    pub(crate) name: String,
    /// The names of the folders it sits in, then its own, joined by `/`, as
    /// Proton gives them; a system folder's is its name.
    pub(crate) path: String,
    /// How many folders of the account's own it sits under.
    pub(crate) depth: usize,
    pub(crate) kind: PlaceKind,
    /// How many of its conversations are unread.
    pub(crate) unread: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PlaceKind {
    System,
    Folder,
    Label,
}

impl Mailbox {
    /// The offline demo, as its fixtures start.
    pub(crate) fn demo() -> Self {
        Self::Demo(Arc::new(DemoSession::new()))
    }

    /// Whose mail it is, for the status bar.
    pub(crate) fn account(&self) -> String {
        match self {
            Self::Proton(_) => self.sender(),
            Self::Demo(_) => format!("{} (demo)", demo::DEMO_EMAIL),
        }
    }

    /// The address a new message goes from: the account's primary one,
    /// which core sends from when told no other.
    pub(crate) fn sender(&self) -> String {
        match self {
            Self::Proton(client) => client.primary_email().unwrap_or("(unknown)").to_owned(),
            Self::Demo(_) => demo::DEMO_EMAIL.to_owned(),
        }
    }

    /// Every address of the account: a reply leaves them out of whom it
    /// goes to, and goes from the one the original reached when mail can go
    /// out from it.
    pub(crate) fn own_addresses(&self) -> Vec<AddressInfo> {
        match self {
            Self::Proton(client) => client.addresses(),
            Self::Demo(_) => demo::demo_addresses(),
        }
    }

    /// The system folders, then the account's folders and labels, each with
    /// how many of its conversations are unread.
    pub(crate) async fn places(&self) -> Result<Vec<Place>> {
        let (folders, labels, counts) = match self {
            Self::Proton(client) => tokio::try_join!(
                client.list_folders(),
                client.list_labels(),
                client.conversation_counts()
            )?,
            Self::Demo(session) => {
                let (folders, labels) = demo::demo_labels()
                    .into_iter()
                    .partition(|label| label.label_type == label_type::MESSAGE_FOLDER);
                (folders, labels, session.counts())
            }
        };
        Ok(places(folders, labels, &counts))
    }

    /// Page `page` of the conversations in the place with label ID `id`,
    /// newest first, with how many there are in all.
    pub(crate) async fn conversations(
        &self,
        id: &str,
        page: u32,
    ) -> Result<(u32, Vec<Conversation>)> {
        match self {
            Self::Proton(client) => {
                client
                    .list_conversations(id, page, PAGE_SIZE, ListOptions::default())
                    .await
            }
            Self::Demo(session) => Ok(session.conversations(id, page, PAGE_SIZE)),
        }
    }

    /// Page `page` of the conversations Proton's search finds for `opts`, its
    /// folder named by label ID, newest first, with how many there are in
    /// all; the demo finds them as its `conversations search` does.
    pub(crate) async fn search(
        &self,
        opts: &SearchOpts,
        page: u32,
    ) -> Result<(u32, Vec<Conversation>)> {
        match self {
            Self::Proton(client) => {
                client
                    .search_conversations_page(opts, page, PAGE_SIZE)
                    .await
            }
            Self::Demo(session) => session.search(opts, page, PAGE_SIZE),
        }
    }

    /// The conversations of the messages that the words of `opts` find in
    /// the local index `ruston-cli index` builds, best matches first, with
    /// how many there are: a search that needs no connection. The index
    /// finds by words alone, so the filters of `opts` narrow all it finds,
    /// by each message's sender, recipients, time and labels. The demo looks
    /// in its messages, as its `search` does.
    pub(crate) async fn search_local(&self, opts: &SearchOpts) -> Result<(u32, Vec<Conversation>)> {
        let window = search_window(opts.after.as_deref(), opts.before.as_deref())?;
        // All mail holds every message.
        let label = opts
            .folder
            .as_deref()
            .filter(|label| *label != label_ids::ALL_MAIL);
        let narrowing = Narrowing {
            from: opts.from.clone(),
            to: opts.to.clone(),
            window,
            label: label.map(str::to_owned),
        };
        let words = opts.keyword.clone().unwrap_or_default();
        // What the filters keep may rank below the best matches a list
        // holds, so the index is read on until it has a list of them.
        let messages = match self {
            Self::Proton(client) => {
                // SQLite, which may first bring an older index up to date.
                let client = Arc::clone(client);
                tokio::task::spawn_blocking(move || {
                    client.search_local(&words, LOCAL_LIMIT, |message| narrowing.keeps(message))
                })
                .await
                .map_err(|error| Error::Other(format!("local search stopped: {error}")))??
            }
            Self::Demo(_) => {
                let mut found = demo::search_local(&words, u32::MAX);
                found.retain(|message| narrowing.keeps(message));
                found.truncate(LOCAL_LIMIT as usize);
                found
            }
        };
        let conversations = conversations_of(messages);
        Ok((conversations.len() as u32, conversations))
    }

    /// Downloads the attachment `attachment_id` of the message `message_id`,
    /// which must verify when it is signed, and saves it in `folder` under
    /// its name made safe, never over a file or through a link already
    /// there; returns where it landed. The demo saves a stand-in, as its
    /// `attachments download` does.
    pub(crate) async fn save_attachment(
        &self,
        message_id: &str,
        attachment_id: &str,
        folder: &Path,
    ) -> Result<PathBuf> {
        let (name, contents) = match self {
            Self::Proton(client) => {
                client
                    .download_attachment(message_id, attachment_id)
                    .await?
            }
            Self::Demo(session) => session.download_attachment(message_id, attachment_id)?,
        };
        let folder = folder.to_owned();
        tokio::task::spawn_blocking(move || save_under_free_name(&folder, &name, &contents))
            .await
            .map_err(|error| Error::Other(format!("saving stopped: {error}")))?
            .map_err(Error::from)
    }

    /// The conversation `id` with its messages, oldest first, each opened
    /// or said to be unreadable. Reading it does not mark it read.
    pub(crate) async fn conversation(
        &self,
        id: &str,
    ) -> Result<(Conversation, Vec<ConversationMessage>)> {
        match self {
            Self::Proton(client) => client.read_conversation_each(id).await,
            Self::Demo(session) => session.conversation(id),
        }
    }

    /// How Proton would protect a message to each of `addresses`, in their
    /// order: the key lookup sending makes, a few at a time. The demo
    /// encrypts end to end for Proton's own domains alone.
    pub(crate) async fn protection(
        &self,
        addresses: &[String],
    ) -> Vec<(String, std::result::Result<RecipientProtection, String>)> {
        match self {
            Self::Proton(client) => {
                // Built before the await, so the future is plainly `Send`.
                let lookups: Vec<_> = addresses
                    .iter()
                    .map(|address| async move {
                        let protection = client
                            .recipient_protection(address)
                            .await
                            .map_err(|error| error.to_string());
                        (address.clone(), protection)
                    })
                    .collect();
                futures::stream::iter(lookups)
                    .buffered(PROTECTION_LOOKUPS)
                    .collect()
                    .await
            }
            Self::Demo(_) => addresses
                .iter()
                .map(|address| (address.clone(), Ok(demo::protection(address))))
                .collect(),
        }
    }

    /// Sends `outgoing` as plain text: a new message from the account's
    /// primary address, an answer through core's `reply` or `forward`, and a
    /// draft opened from Proton as that same draft, which stays in Drafts
    /// when it does not go. The demo keeps it until the interface closes.
    pub(crate) async fn send(&self, outgoing: &Outgoing) -> std::result::Result<(), SendFailure> {
        match self {
            Self::Proton(client) => {
                let options = send_options(outgoing);
                let sent = match (&outgoing.draft, &outgoing.kind) {
                    (Some(id), _) => client.send_draft(id, &options).await,
                    (None, OutgoingKind::New) => client.send(&options).await,
                    (
                        None,
                        OutgoingKind::Reply {
                            message_id,
                            everyone,
                            ..
                        },
                    ) => client.reply(message_id, *everyone, &options).await,
                    (None, OutgoingKind::Forward { message_id, .. }) => {
                        client.forward(message_id, &options).await
                    }
                };
                match sent {
                    Ok(_) => Ok(()),
                    Err(Error::SendUnconfirmed { .. }) => Err(SendFailure::Unconfirmed),
                    Err(error) => Err(SendFailure::Failed(error.to_string())),
                }
            }
            Self::Demo(session) => session
                .keep(outgoing, true)
                .map_err(|error| SendFailure::Failed(error.to_string())),
        }
    }

    /// Saves `outgoing` in Drafts and sends nothing: a new message, or an
    /// answer as core's `reply` or `forward` would send it, as a new draft,
    /// and a draft opened from Proton over that same draft. The demo keeps
    /// it until the interface closes.
    pub(crate) async fn save(&self, outgoing: &Outgoing) -> Result<()> {
        match self {
            Self::Proton(client) => {
                let options = send_options(outgoing);
                let saved = match (&outgoing.draft, &outgoing.kind) {
                    (Some(id), _) => return client.update_draft(id, &options).await,
                    (None, OutgoingKind::New) => client.save_draft(&options).await,
                    (
                        None,
                        OutgoingKind::Reply {
                            message_id,
                            everyone,
                            ..
                        },
                    ) => {
                        client
                            .save_reply_draft(message_id, *everyone, &options)
                            .await
                    }
                    (None, OutgoingKind::Forward { message_id, .. }) => {
                        client.save_forward_draft(message_id, &options).await
                    }
                };
                saved.map(drop)
            }
            Self::Demo(session) => session.keep(outgoing, false),
        }
    }

    /// Opens the draft `id` to go on writing it; any other message is
    /// refused.
    pub(crate) async fn draft(&self, id: &str) -> Result<DraftContent> {
        match self {
            Self::Proton(client) => client.draft_content(id).await,
            Self::Demo(session) => session.draft(id),
        }
    }

    /// Adds the file at `file` to the draft `id`, whose content stays as it
    /// is, and returns the attachment ID the draft gives it.
    pub(crate) async fn attach_to_draft(&self, id: &str, file: &Path) -> Result<String> {
        match self {
            Self::Proton(client) => client
                .attach_to_draft(id, &[file.to_owned()])
                .await?
                .pop()
                .ok_or_else(|| Error::Other("Proton named no attachment".to_owned())),
            Self::Demo(session) => session.attach_to_draft(id, file),
        }
    }

    /// Takes the files `attachments` names by ID off the draft `id`, for
    /// good, leaving its content as it is. Any other message is refused,
    /// and so is a file the draft does not hold.
    pub(crate) async fn remove_from_draft(&self, id: &str, attachments: &[String]) -> Result<()> {
        match self {
            Self::Proton(client) => client.remove_draft_attachments(id, attachments).await,
            Self::Demo(session) => session.remove_from_draft(id, attachments),
        }
    }

    /// Waits until no token refresh is under way, so quitting cuts none
    /// short and loses the session; the demo has none.
    pub(crate) async fn settle(&self) {
        if let Self::Proton(client) = self {
            client.settle().await;
        }
    }

    /// Makes `change` to the conversations `ids`, listed in the place
    /// `place`, all in one request; deleting forever only from Trash or
    /// Spam. The demo keeps it until the interface closes.
    pub(crate) async fn change(&self, ids: &[String], place: &str, change: &Change) -> Result<()> {
        if *change == Change::Delete {
            only_thrown_away(place)?;
        }
        match self {
            Self::Proton(client) => match change {
                Change::Star(starred) => client.star_conversations(ids, *starred).await,
                Change::Read(read) => client.mark_conversations_read(ids, *read, place).await,
                Change::Move(folder) => client.move_conversations(ids, folder).await,
                Change::Label(label) => client.label_conversations(ids, label).await,
                Change::Unlabel(label) => client.unlabel_conversations(ids, label).await,
                Change::Delete => client.delete_conversations(ids, place).await,
            },
            Self::Demo(session) => {
                for id in ids {
                    session.change(id, place, change);
                }
                Ok(())
            }
        }
    }

    /// Deletes forever everything in the place `place`, which must be Trash
    /// or Spam. The demo keeps it until the interface closes.
    pub(crate) async fn empty(&self, place: &str) -> Result<()> {
        only_thrown_away(place)?;
        match self {
            Self::Proton(client) => client.empty_folder(place).await,
            Self::Demo(session) => {
                session.empty(place);
                Ok(())
            }
        }
    }
}

/// What core takes to send `outgoing`, or to save it.
fn send_options(outgoing: &Outgoing) -> SendOptions {
    SendOptions {
        to: outgoing.to.clone(),
        cc: outgoing.cc.clone(),
        bcc: outgoing.bcc.clone(),
        subject: outgoing.subject.clone(),
        body: outgoing.body.clone(),
        html: outgoing.html,
        attachments: outgoing.attachments.clone(),
        quote: outgoing.kind.quote(),
        leave_out: match &outgoing.kind {
            OutgoingKind::Forward { leave_out, .. } => leave_out.clone(),
            OutgoingKind::New | OutgoingKind::Reply { .. } => Vec::new(),
        },
        ..SendOptions::default()
    }
}

/// Whether mail in the place with label ID `id` can be deleted forever: only
/// in Trash and Spam, which hold mail already thrown away, as `messages
/// empty` empties only them.
pub(crate) fn deletes_forever(id: &str) -> bool {
    id == label_ids::TRASH || id == label_ids::SPAM
}

/// Refuses to delete mail forever from anywhere but Trash and Spam, which
/// the interface never asks for.
fn only_thrown_away(place: &str) -> Result<()> {
    if deletes_forever(place) {
        Ok(())
    } else {
        Err(Error::Other(
            "only mail in Trash or Spam is deleted forever".into(),
        ))
    }
}

/// Whether any of `people` has `words` in their address or name, whatever
/// the case, as a search of the local index, or of the demo, matches a
/// sender or a recipient.
pub(crate) fn someone_matches<'a>(
    people: impl IntoIterator<Item = &'a Recipient>,
    words: &str,
) -> bool {
    let words = words.to_lowercase();
    people.into_iter().any(|person| {
        person.address.to_lowercase().contains(&words)
            || person.name.to_lowercase().contains(&words)
    })
}

/// Whether `time` falls on the days a search covers, as `search_window`
/// gives them.
pub(crate) fn within((begin, end): (Option<i64>, Option<i64>), time: i64) -> bool {
    begin.is_none_or(|begin| time >= begin) && end.is_none_or(|end| time <= end)
}

/// What a local search keeps of what its words find: the filters of its
/// options that the index cannot apply, by each message's sender,
/// recipients, time and labels.
struct Narrowing {
    from: Option<String>,
    to: Option<String>,
    window: (Option<i64>, Option<i64>),
    label: Option<String>,
}

impl Narrowing {
    fn keeps(&self, message: &MessageMetadata) -> bool {
        let recipients = message.to_list.iter().chain(&message.cc_list);
        self.from
            .as_deref()
            .is_none_or(|from| someone_matches([&message.sender], from))
            && self
                .to
                .as_deref()
                .is_none_or(|to| someone_matches(recipients.chain(&message.bcc_list), to))
            && within(self.window, message.time)
            && self
                .label
                .as_deref()
                .is_none_or(|label| message.label_ids.iter().any(|id| id == label))
    }
}

/// The places to list: the system folders, then the account's folders in
/// the order of their paths, a level at a time, so each sits right under
/// its parent, then its labels as Proton orders them.
fn places(mut folders: Vec<Label>, labels: Vec<Label>, counts: &[LabelCount]) -> Vec<Place> {
    let unread = |id: &str| {
        counts
            .iter()
            .find(|count| count.label_id == id)
            .map_or(0, |count| count.unread)
    };
    // By levels, not as text: "Taxes 2" sorts before "Taxes/2024" as text,
    // and would come between "Taxes" and its child.
    folders.sort_by(|a, b| a.path.split('/').cmp(b.path.split('/')));
    let system = SYSTEM_FOLDERS.iter().map(|(id, name)| Place {
        id: (*id).to_owned(),
        name: (*name).to_owned(),
        path: (*name).to_owned(),
        depth: 0,
        kind: PlaceKind::System,
        unread: unread(id),
    });
    let folders = folders.into_iter().map(|folder| Place {
        unread: unread(&folder.id),
        depth: folder.path.matches('/').count(),
        id: folder.id,
        name: folder.name,
        path: folder.path,
        kind: PlaceKind::Folder,
    });
    let labels = labels.into_iter().map(|label| Place {
        unread: unread(&label.id),
        depth: 0,
        id: label.id,
        name: label.name,
        path: label.path,
        kind: PlaceKind::Label,
    });
    system.chain(folders).chain(labels).collect()
}

#[cfg(test)]
mod tests;
