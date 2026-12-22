//! Fictional in-memory mailbox with reserved `example.*` addresses.
//! It never touches Proton, the network, the keychain or disk.

use std::collections::HashSet;
use std::sync::{Arc, Mutex, MutexGuard};

use ruston_core::model::enums::message_flag;
use ruston_core::{AddressInfo, Quote};

use super::outgoing::{OpenDraft, Outgoing, OutgoingKind, SendError};
use super::{
    ConversationDetail, ConversationPage, ConversationSummary, CustomKind, Folder, FolderError,
    IncomingMail, ListFilter, ListOrder, MailAddress, MailFolder, MailMessage, MailboxCounts,
    MailboxError, MessageBody, OwnPlaces, PlaceLook, SummaryKind, Unsubscribe,
};

mod fixtures;

use fixtures::fixtures;

/// Small enough that the demo Inbox needs several pages.
pub const PAGE_SIZE: u32 = 10;

/// How many messages the fictional mailbox accepts in one run.
const SEND_LIMIT: usize = 5;
const MINUTE: i64 = 60;
const HOUR: i64 = 60 * MINUTE;
const DAY: i64 = 24 * HOUR;

/// Time between consecutive messages in a generated thread.
const THREAD_GAP: i64 = 3 * HOUR + 17 * MINUTE;

const DEMO_USER_NAME: &str = "Demo User";
const DEMO_USER_ADDRESS: &str = "demo@example.com";
/// What the fictional account's Proton settings sign mail from its first
/// address with; the other has none.
const DEMO_SIGNATURE: &str = "Demo User\nSent from the Ruston Mail demo";

/// The fictional account's addresses, each with the ID Proton would give
/// it, in the order Proton lists them: new mail goes from the first unless
/// another is chosen. Like many Proton accounts, it has its name under a
/// second domain.
const DEMO_ADDRESSES: [(&str, &str); 2] = [
    ("demo-address-1", DEMO_USER_ADDRESS),
    ("demo-address-2", "demo@example.org"),
];

/// What joins a conversation's correspondents in [`Fixture::correspondents`].
const CORRESPONDENT_SEPARATOR: &str = ", ";

/// The ID of the folder the demo account made.
const RECEIPTS: &str = "demo-receipts";
/// The IDs of the labels the demo account made.
const WORK: &str = "demo-work";
const FAMILY: &str = "demo-family";
const TRAVEL: &str = "demo-travel";
/// The demo account's labels: ID, name and color.
const OWN_LABELS: [(&str, &str, [u8; 3]); 3] = [
    (WORK, "Work", [0x80, 0x80, 0xFF]),
    (FAMILY, "Family", [0x1D, 0xA5, 0x83]),
    (TRAVEL, "Travel", [0xF7, 0x84, 0x00]),
];

struct Fixture {
    /// One of Proton's folders, or the one the demo account made.
    folder: Folder,
    /// The IDs of the demo account's labels it carries.
    labels: Vec<String>,
    /// Whether the demo user sent the original conversation.
    outgoing: bool,
    /// Senders, or recipients in Sent and Drafts, joined by
    /// [`CORRESPONDENT_SEPARATOR`]. Empty means unknown.
    correspondents: String,
    subject: String,
    /// Seconds before now.
    age: i64,
    unread: bool,
    starred: bool,
    /// Message bodies, oldest first. The length is the conversation count.
    bodies: Vec<String>,
    /// Whether the bodies are HTML rather than plain text.
    html: bool,
    /// Replaces the generated recipients of every message.
    to: Vec<String>,
    /// Written in this run rather than shipped with the demo.
    composed: bool,
    /// Which of [`DEMO_ADDRESSES`] the demo user writes from and is
    /// written to at.
    address: usize,
    /// Deleted for good: listed, found, counted and opened nowhere. It keeps
    /// its place, which the IDs of the others are made of.
    deleted: bool,
    /// How to leave the mailing list its messages came from.
    unsubscribe: Option<Unsubscribe>,
}

/// Process-local mutable state for the offline mailbox.
#[derive(Clone)]
pub struct DemoMailbox {
    fixtures: Arc<Mutex<Vec<Fixture>>>,
    /// The folders and labels of the demo account as they are now, and how
    /// many were made since the demo opened.
    places: Arc<Mutex<(OwnPlaces, usize)>>,
    /// How many files its drafts were given, to tell them apart by ID.
    files: Arc<std::sync::atomic::AtomicUsize>,
}

impl Default for DemoMailbox {
    fn default() -> Self {
        Self::new()
    }
}

impl DemoMailbox {
    pub fn new() -> Self {
        Self {
            fixtures: Arc::new(Mutex::new(fixtures())),
            places: Arc::new(Mutex::new((own_places(), 0))),
            files: Arc::default(),
        }
    }

    /// The demo account's folders and labels, held for one operation.
    fn places(&self) -> MutexGuard<'_, (OwnPlaces, usize)> {
        self.places.lock().expect("demo places lock poisoned")
    }

    /// The folders and labels of the demo account, as the sidebar lists
    /// them: its folders, each with those inside it, then its labels.
    pub fn own_places(&self) -> OwnPlaces {
        self.places().0.clone()
    }

    /// Whether the demo account has `place`, as a folder or as a label.
    fn owns(&self, place: &Folder, kind: CustomKind) -> bool {
        place.kind() == Some(kind) && self.places().0.folders.contains(place)
    }

    /// Makes a folder or a label named `name`, unless a folder or a label
    /// has the name, as Proton refuses it: a label in `color`, after the
    /// others, and a folder after those inside `inside`, or after the other
    /// folders.
    pub fn create_place(
        &self,
        kind: CustomKind,
        name: &str,
        color: Option<[u8; 3]>,
        inside: Option<&Folder>,
    ) -> Result<Folder, FolderError> {
        let mut own = self.places();
        let (places, made) = &mut *own;
        refuse_taken(places, name, None)?;
        let is_folder = |place: &Folder| place.kind() == Some(CustomKind::Folder);
        let (at, depth, word) = match (kind, inside) {
            (CustomKind::Label, _) => (places.folders.len(), 0, "label"),
            (CustomKind::Folder, None) => {
                let folders = places.folders.iter().take_while(|place| is_folder(place));
                (folders.count(), 0, "folder")
            }
            (CustomKind::Folder, Some(parent)) => {
                let all = with_what_is_inside(places, parent)
                    .ok_or(FolderError::Mailbox(MailboxError::Unavailable))?;
                (all.end, depth_of(places, parent) + 1, "folder")
            }
            // A label of this device is the app's to keep, not a mailbox's.
            (CustomKind::Local, _) => {
                return Err(FolderError::Mailbox(MailboxError::Unavailable));
            }
        };
        *made += 1;
        let id = format!("demo-{word}-{made}");
        let place = Folder::Custom {
            id: id.clone(),
            name: name.to_owned(),
            kind,
        };
        places.folders.insert(at, place.clone());
        places.looks.insert(id, PlaceLook { depth, color });
        Ok(place)
    }

    /// Names `place` `name`, in `color` when one is given, unless another
    /// folder or label has the name. Its mail stays in it.
    pub fn edit_place(
        &self,
        place: &Folder,
        name: &str,
        color: Option<[u8; 3]>,
    ) -> Result<Folder, FolderError> {
        let Folder::Custom { id, kind, .. } = place else {
            return Err(FolderError::Mailbox(MailboxError::Unavailable));
        };
        let renamed = Folder::Custom {
            id: id.clone(),
            name: name.to_owned(),
            kind: *kind,
        };
        {
            let mut own = self.places();
            let places = &mut own.0;
            refuse_taken(places, name, Some(id))?;
            let listed = places
                .folders
                .iter_mut()
                .find(|listed| listed.custom_id() == Some(id))
                .ok_or(FolderError::Mailbox(MailboxError::Unavailable))?;
            *listed = renamed.clone();
            if let Some(color) = color {
                places.looks.entry(id.clone()).or_default().color = Some(color);
            }
        }
        for fixture in self.lock().iter_mut() {
            if fixture.folder.custom_id() == Some(id) {
                fixture.folder = renamed.clone();
            }
        }
        Ok(renamed)
    }

    /// Deletes `place`, with the folders inside it. One already gone is
    /// deleted again without a word, as Proton takes it. A folder's mail
    /// stays, in no folder, where a search finds it, as Proton leaves it.
    pub fn delete_place(&self, place: &Folder) -> Result<Folder, FolderError> {
        let mut own = self.places();
        let places = &mut own.0;
        if let Some(gone) = with_what_is_inside(places, place) {
            for place in places.folders.drain(gone).collect::<Vec<_>>() {
                if let Some(id) = place.custom_id() {
                    places.looks.remove(id);
                }
            }
        }
        Ok(place.clone())
    }

    /// The fictional mail, held for one operation.
    fn lock(&self) -> MutexGuard<'_, Vec<Fixture>> {
        self.fixtures.lock().expect("demo mailbox lock poisoned")
    }

    /// The newest of the Inbox, as a check for new mail reads it.
    pub fn recent_inbox(&self, limit: u32, now: i64) -> Vec<IncomingMail> {
        let newest_first = ListOrder::NewestFirst;
        list_from(
            &self.lock(),
            &Folder::INBOX,
            |_, _| true,
            newest_first,
            0,
            limit,
            now,
        )
        .conversations
        .into_iter()
        .map(|row| IncomingMail {
            id: row.id,
            time: row.time.unwrap_or_default(),
            unread: row.unread,
            sender: row.correspondents.unwrap_or_default(),
            subject: row.subject.unwrap_or_default(),
        })
        .collect()
    }

    /// Every conversation of `folder`, a page at a time, as tests list them.
    #[cfg(test)]
    pub fn list_conversations(
        &self,
        folder: &Folder,
        page: u32,
        page_size: u32,
        now: i64,
    ) -> Result<ConversationPage, MailboxError> {
        let (all, newest_first) = (ListFilter::All, ListOrder::NewestFirst);
        self.list_filtered(folder, all, newest_first, page, page_size, now)
    }

    /// One page of the conversations of `folder` that `filter` shows, in
    /// `order`.
    pub fn list_filtered(
        &self,
        folder: &Folder,
        filter: ListFilter,
        order: ListOrder,
        page: u32,
        page_size: u32,
        now: i64,
    ) -> Result<ConversationPage, MailboxError> {
        let fixtures = self.lock();
        let shows = |_: usize, fixture: &Fixture| filtered_in(fixture, filter);
        Ok(list_from(
            &fixtures, folder, shows, order, page, page_size, now,
        ))
    }

    /// One page of those of the conversations `ids` that `filter` shows, in
    /// `order`, wherever they are: what a label of this device lists.
    pub fn list_by_id(
        &self,
        ids: &[String],
        filter: ListFilter,
        order: ListOrder,
        page: u32,
        page_size: u32,
        now: i64,
    ) -> ConversationPage {
        let fixtures = self.lock();
        let matching = fixtures
            .iter()
            .enumerate()
            .filter(|(index, fixture)| {
                !fixture.deleted
                    && ids.contains(&conversation_id(*index))
                    && filtered_in(fixture, filter)
            })
            .collect();
        page_of(matching, order, page, page_size, now)
    }

    /// The signature the fictional account's Proton settings give the
    /// address mail goes out `from`, the first one's when none is chosen.
    pub fn signature(&self, from: Option<&str>) -> &'static str {
        if from.is_none_or(|email| email == DEMO_USER_ADDRESS) {
            DEMO_SIGNATURE
        } else {
            ""
        }
    }

    /// The fictional account's addresses, in the order Proton lists them.
    pub fn addresses(&self) -> Vec<AddressInfo> {
        DEMO_ADDRESSES
            .iter()
            .map(|(id, email)| AddressInfo {
                id: (*id).to_owned(),
                email: (*email).to_owned(),
                can_send: true,
            })
            .collect()
    }

    /// Searches every folder, the way the server does for a real account.
    #[cfg(test)]
    pub fn search(
        &self,
        query: &str,
        limit: u32,
        now: i64,
    ) -> Result<ConversationPage, MailboxError> {
        self.search_page(query, 0, limit, now)
    }

    pub fn search_page(
        &self,
        query: &str,
        page: u32,
        page_size: u32,
        now: i64,
    ) -> Result<ConversationPage, MailboxError> {
        let fixtures = self.lock();
        Ok(search_from(&fixtures, query, page, page_size, now))
    }

    pub fn counts(&self) -> MailboxCounts {
        let places = self.own_places().folders;
        counts_from(&self.lock(), places)
    }

    pub fn conversation_detail(
        &self,
        id: &str,
        now: i64,
    ) -> Result<ConversationDetail, MailboxError> {
        let fixtures = self.lock();
        detail_from(&fixtures, id, now).ok_or(MailboxError::Unavailable)
    }

    /// The first `page_size` conversations of `folder` that `filter` shows,
    /// in `order`, with the counts, after a change. A conversation `listed`
    /// already stays listed, as a Proton account's would until the list is
    /// loaded again.
    pub fn snapshot(
        &self,
        folder: &Folder,
        (filter, order): (ListFilter, ListOrder),
        listed: impl Fn(&str) -> bool,
        page_size: u32,
        now: i64,
    ) -> (ConversationPage, MailboxCounts) {
        let places = self.own_places().folders;
        let fixtures = self.lock();
        let shows = |index: usize, fixture: &Fixture| {
            filtered_in(fixture, filter) || listed(&conversation_id(index))
        };
        (
            list_from(&fixtures, folder, shows, order, 0, page_size, now),
            counts_from(&fixtures, places),
        )
    }

    /// Stores a sent message locally, subject to the demo cap.
    pub fn send(&self, outgoing: &Outgoing, now: i64) -> Result<(), SendError> {
        self.write(outgoing, now, MailFolder::Sent).map(drop)
    }

    /// Keeps a message in the fictional Drafts, or writes the draft it
    /// continues, under the same cap: the draft's ID.
    pub fn save_draft(&self, outgoing: &Outgoing, now: i64) -> Result<String, SendError> {
        self.write(outgoing, now, MailFolder::Drafts)
    }

    /// Deletes the draft `id` for good; says whether it was one.
    pub fn delete_draft(&self, id: &str) -> bool {
        let mut fixtures = self.lock();
        let index = draft_at(&fixtures, id)
            .and_then(|_| message_place(id))
            .map(|(index, _)| index);
        if let Some(index) = index {
            fixtures[index].deleted = true;
        }
        index.is_some()
    }

    /// Made-up IDs for `count` files a draft takes; the demo keeps none.
    pub fn file_ids(&self, count: usize) -> Vec<String> {
        let first = self
            .files
            .fetch_add(count, std::sync::atomic::Ordering::Relaxed);
        (first..first + count)
            .map(|file| format!("demo-file-{file}"))
            .collect()
    }

    /// The draft `id` names, the newest message of a conversation in
    /// Drafts, to go on writing it.
    pub fn open_draft(&self, id: &str) -> Option<OpenDraft> {
        let fixtures = self.lock();
        let fixture = draft_at(&fixtures, id)?;
        let text = fixture.bodies.last()?;
        Some(OpenDraft {
            id: id.to_owned(),
            from: Some(DEMO_ADDRESSES[fixture.address].1.to_owned()),
            to: correspondent_addresses(fixture)
                .map(|person| person.address)
                .collect(),
            subject: fixture.subject.clone(),
            text: if fixture.html {
                ruston_core::html::rich::parse(text).plain_text()
            } else {
                text.clone()
            },
            html: fixture.html.then(|| text.clone()),
            ..OpenDraft::default()
        })
    }

    /// Stores what `outgoing` writes in `folder`: in the draft it continues,
    /// which moves there, or as a new conversation. The ID of the message
    /// written.
    fn write(
        &self,
        outgoing: &Outgoing,
        now: i64,
        folder: MailFolder,
    ) -> Result<String, SendError> {
        let mut fixtures = self.lock();
        // An answer quotes the original under its text, as core writes it.
        let answered = answered_message(&fixtures, &outgoing.kind, now);
        let body = match (&answered, outgoing.kind.quote()) {
            (Some(parent), Quote::Original) => {
                format!("{}\n\n{}", outgoing.wire_body(), parent.quoted)
            }
            _ => outgoing.wire_body(),
        };
        if let Some(id) = &outgoing.draft {
            let index = draft_at(&fixtures, id)
                .and_then(|_| message_place(id))
                .map(|(index, _)| index)
                .ok_or(SendError::Mailbox(MailboxError::Unavailable))?;
            let fixture = &mut fixtures[index];
            let everyone = everyone(Vec::new(), outgoing);
            fixture.folder = folder.into();
            fixture.correspondents = everyone.join(CORRESPONDENT_SEPARATOR);
            fixture.to = everyone;
            // Core wrote an answer's subject when it was first saved.
            if matches!(outgoing.kind, OutgoingKind::New) {
                fixture.subject = outgoing.subject.clone();
            }
            fixture.html = outgoing.is_html();
            fixture.age = 0;
            if let Some(held) = fixture.bodies.last_mut() {
                *held = body;
            }
            return Ok(id.clone());
        }
        if fixtures.iter().filter(|fixture| fixture.composed).count() >= SEND_LIMIT {
            return Err(SendError::DemoLimitReached);
        }

        // Mirror core's subject and reply-recipient behavior: a reply goes to
        // the recipients typed, or to whom it asks when none were; kept as
        // a draft, to those typed alone.
        let named_nobody = folder != MailFolder::Drafts
            && outgoing.to.is_empty()
            && outgoing.cc.is_empty()
            && outgoing.bcc.is_empty();
        let (prefix, back_to) = match (&outgoing.kind, &answered) {
            (OutgoingKind::Reply { .. }, Some(parent)) if named_nobody => {
                ("Re: ", parent.reply_to.clone())
            }
            (OutgoingKind::Reply { .. }, _) => ("Re: ", Vec::new()),
            (OutgoingKind::Forward { .. }, _) => ("Fw: ", Vec::new()),
            (OutgoingKind::New, _) => ("", Vec::new()),
        };

        let everyone = everyone(back_to, outgoing);
        fixtures.push(Fixture {
            folder: folder.into(),
            labels: Vec::new(),
            outgoing: true,
            correspondents: everyone.join(CORRESPONDENT_SEPARATOR),
            subject: answered.as_ref().map_or_else(
                || outgoing.subject.clone(),
                |parent| with_prefix(prefix, &parent.subject),
            ),
            age: 0,
            unread: false,
            starred: false,
            // What would have gone on the wire, so choosing HTML shows in the
            // demo what choosing HTML does.
            bodies: vec![body],
            html: outgoing.is_html(),
            to: everyone,
            composed: true,
            // Core sends from the first address unless another is chosen.
            address: DEMO_ADDRESSES
                .iter()
                .position(|(_, email)| outgoing.from.as_deref() == Some(*email))
                .unwrap_or_default(),
            deleted: false,
            unsubscribe: None,
        });

        Ok(message_id(fixtures.len() - 1, 0))
    }

    /// [`Self::send`] at the fictional mailbox's own clock.
    #[cfg(test)]
    pub fn send_now(&self, outgoing: &Outgoing) -> Result<(), SendError> {
        self.send(outgoing, tests::NOW)
    }

    pub fn set_unread(&self, id: &str, unread: bool) -> bool {
        self.update(id, |fixture| fixture.unread = unread)
    }

    pub fn set_starred(&self, id: &str, starred: bool) -> bool {
        self.update(id, |fixture| fixture.starred = starred)
    }

    /// Moves a row to one of Proton's folders or to the one the demo account
    /// made. A label is not a place to move to, so that changes nothing.
    pub fn move_to(&self, id: &str, folder: &Folder) -> bool {
        let own = self.owns(folder, CustomKind::Folder);
        if folder.system().is_none() && !own {
            return false;
        }

        self.update(id, |fixture| fixture.folder = folder.clone())
    }

    /// Deletes a row for good.
    pub fn delete_forever(&self, id: &str) -> bool {
        self.update(id, |fixture| fixture.deleted = true)
    }

    /// The rows in Trash and in Spam, each standing for one message, as a
    /// check for mail to delete on its own reads them.
    pub fn trash_and_spam(&self) -> HashSet<String> {
        self.lock()
            .iter()
            .enumerate()
            .filter(|(_, fixture)| !fixture.deleted && fixture.folder.deletes_for_good())
            .map(|(index, _)| conversation_id(index))
            .collect()
    }

    /// Leaves the mailing list the message `id` came from.
    pub fn unsubscribe(&self, id: &str) {
        if let Some((index, _)) = message_place(id) {
            self.update(&conversation_id(index), |fixture| {
                fixture.unsubscribe = Some(Unsubscribe::Done);
            });
        }
    }

    /// Deletes everything in `folder` for good.
    pub fn empty(&self, folder: &Folder) {
        for fixture in self
            .lock()
            .iter_mut()
            .filter(|fixture| fixture.folder == *folder)
        {
            fixture.deleted = true;
        }
    }

    /// Gives a row one of the demo account's labels, or takes it away.
    pub fn set_label(&self, id: &str, label: &Folder, on: bool) -> bool {
        let Some(label) = label
            .custom_id()
            .filter(|_| self.owns(label, CustomKind::Label))
        else {
            return false;
        };

        self.update(id, |fixture| {
            fixture.labels.retain(|carried| carried != label);
            if on {
                fixture.labels.push(label.to_owned());
            }
        })
    }

    fn update(&self, id: &str, update: impl FnOnce(&mut Fixture)) -> bool {
        let Some(index) = fixture_index(id) else {
            return false;
        };
        let mut fixtures = self.lock();
        let Some(fixture) = fixtures.get_mut(index).filter(|fixture| !fixture.deleted) else {
            return false;
        };

        update(fixture);
        true
    }
}

impl Fixture {
    fn message_count(&self) -> usize {
        self.bodies.len()
    }
}

/// Plain content used by previews and search, never HTML tags.
fn body_text(fixture: &Fixture, body: &str) -> String {
    if !fixture.html {
        return body.to_owned();
    }
    ruston_core::html::rich::parse(body).plain_text()
}

/// Matching rows across the whole demo mailbox, newest first.
fn search_from(
    fixtures: &[Fixture],
    query: &str,
    page: u32,
    page_size: u32,
    now: i64,
) -> ConversationPage {
    let query = query.trim().to_lowercase();
    let matching = fixtures
        .iter()
        .enumerate()
        .filter(|(_, fixture)| matches_query(fixture, &query))
        .collect();
    page_of(matching, ListOrder::NewestFirst, page, page_size, now)
}

/// The same places the mailbox search looks: who wrote it, what it is about,
/// and what it says.
fn matches_query(fixture: &Fixture, query: &str) -> bool {
    if query.is_empty() || fixture.deleted {
        return false;
    }

    [
        fixture.subject.to_owned(),
        fixture.correspondents.to_owned(),
    ]
    .into_iter()
    .chain(fixture.bodies.iter().map(|body| body_text(fixture, body)))
    .any(|value| value.to_lowercase().contains(query))
}

/// The folder and labels the demo account made, as the sidebar lists them.
pub fn own_places() -> OwnPlaces {
    let mut places = OwnPlaces {
        folders: vec![receipts()],
        ..OwnPlaces::default()
    };
    for (id, name, color) in OWN_LABELS {
        places.folders.push(Folder::label(id, name));
        let look = PlaceLook {
            color: Some(color),
            ..PlaceLook::default()
        };
        places.looks.insert(id.to_owned(), look);
    }
    places
}

/// The folder the demo account made.
fn receipts() -> Folder {
    Folder::custom(RECEIPTS, "Receipts")
}

/// How many folders `place` sits inside.
fn depth_of(places: &OwnPlaces, place: &Folder) -> u8 {
    let look = place.custom_id().and_then(|id| places.looks.get(id));
    look.map_or(0, |look| look.depth)
}

/// Where `place` is listed, with the folders inside it, which come right
/// after it.
fn with_what_is_inside(places: &OwnPlaces, place: &Folder) -> Option<std::ops::Range<usize>> {
    let at = places.folders.iter().position(|listed| listed == place)?;
    let depth = depth_of(places, place);
    let inside = places.folders[at + 1..]
        .iter()
        .take_while(|listed| {
            listed.kind() == Some(CustomKind::Folder) && depth_of(places, listed) > depth
        })
        .count();
    Some(at..at + 1 + inside)
}

/// Refuses `name` when a folder or a label other than `but` has it, in the
/// words Proton refuses it with.
fn refuse_taken(places: &OwnPlaces, name: &str, but: Option<&String>) -> Result<(), FolderError> {
    let taken = places.folders.iter().any(|place| {
        place.custom_id() != but.map(String::as_str) && place.name().eq_ignore_ascii_case(name)
    });
    if taken {
        return Err(FolderError::Refused(
            "A label or folder with this name already exists".to_owned(),
        ));
    }
    Ok(())
}

/// Whether `folder` lists the row: the folder it is in, Starred for a starred
/// one, or a label it carries.
fn in_folder(fixture: &Fixture, folder: &Folder) -> bool {
    if fixture.deleted {
        return false;
    }
    if folder.kind() == Some(CustomKind::Label) {
        return folder
            .custom_id()
            .is_some_and(|label| fixture.labels.iter().any(|carried| carried == label));
    }

    fixture.folder == *folder || (folder.system() == Some(MailFolder::Starred) && fixture.starred)
}

/// The IDs of what the demo account made that the row is filed under, as
/// Proton lists them: its labels, and its folder when it is in that one.
fn own_ids(fixture: &Fixture) -> Vec<String> {
    let folder = fixture.folder.custom_id().map(str::to_owned);
    fixture.labels.iter().cloned().chain(folder).collect()
}

/// Whether `filter` shows the row. The fictional mailbox carries no files,
/// so nothing passes the filter that asks for them.
fn filtered_in(fixture: &Fixture, filter: ListFilter) -> bool {
    match filter {
        ListFilter::All => true,
        ListFilter::Unread => fixture.unread,
        ListFilter::Read => !fixture.unread,
        ListFilter::WithFiles => false,
    }
}

/// Page `page` of the conversations of `folder` that `shows` lets through,
/// given each one's place in the mailbox, in `order`.
fn list_from(
    fixtures: &[Fixture],
    folder: &Folder,
    shows: impl Fn(usize, &Fixture) -> bool,
    order: ListOrder,
    page: u32,
    page_size: u32,
    now: i64,
) -> ConversationPage {
    let matching = fixtures
        .iter()
        .enumerate()
        .filter(|(index, fixture)| in_folder(fixture, folder) && shows(*index, fixture))
        .collect();
    page_of(matching, order, page, page_size, now)
}

/// Page `page` of the `matching` conversations, by their places in the
/// mailbox, in `order`.
fn page_of(
    mut matching: Vec<(usize, &Fixture)>,
    order: ListOrder,
    page: u32,
    page_size: u32,
    now: i64,
) -> ConversationPage {
    matching.sort_by_key(|(_, fixture)| std::cmp::Reverse(order.rank(now - fixture.age)));
    let total = matching.len() as u32;
    let conversations = matching
        .into_iter()
        .skip((page as usize).saturating_mul(page_size as usize))
        .take(page_size as usize)
        .map(|(index, fixture)| summary(index, fixture, now))
        .collect();

    ConversationPage {
        conversations,
        total,
        inspect_candidates: Vec::new(),
    }
}

/// How many unread rows each of Proton's folders and of `places` lists.
fn counts_from(fixtures: &[Fixture], places: Vec<Folder>) -> MailboxCounts {
    MailFolder::ALL
        .into_iter()
        .map(Folder::System)
        .chain(places)
        .map(|folder| {
            let unread = fixtures
                .iter()
                .filter(|fixture| fixture.unread && in_folder(fixture, &folder))
                .count();
            (folder, unread as u32)
        })
        .collect()
}

fn detail_from(fixtures: &[Fixture], id: &str, now: i64) -> Option<ConversationDetail> {
    detail_at(fixtures, fixture_index(id)?, now)
}

/// Everyone a message reaches, each once: `first`, then whom it names.
fn everyone(first: Vec<String>, outgoing: &Outgoing) -> Vec<String> {
    let mut everyone: Vec<String> = Vec::new();
    for address in first
        .into_iter()
        .chain(outgoing.to.iter().cloned())
        .chain(outgoing.cc.iter().cloned())
        .chain(outgoing.bcc.iter().cloned())
    {
        if !everyone
            .iter()
            .any(|known| known.eq_ignore_ascii_case(&address))
        {
            everyone.push(address);
        }
    }
    everyone
}

/// The conversation in Drafts whose newest message `id` names: a draft.
fn draft_at<'a>(fixtures: &'a [Fixture], id: &str) -> Option<&'a Fixture> {
    let (index, position) = message_place(id)?;
    fixtures.get(index).filter(|fixture| {
        !fixture.deleted
            && fixture.folder.system() == Some(MailFolder::Drafts)
            && position + 1 == fixture.message_count()
    })
}

/// The conversation at `index` in the mailbox, with its messages.
fn detail_at(fixtures: &[Fixture], index: usize, now: i64) -> Option<ConversationDetail> {
    let fixture = fixtures.get(index).filter(|fixture| !fixture.deleted)?;
    let participants: Vec<MailAddress> = correspondent_addresses(fixture).collect();
    let count = fixture.message_count();
    let messages = (0..count)
        .map(|position| message(fixture, &participants, index, position, count, now))
        .collect();

    Some(ConversationDetail {
        id: conversation_id(index),
        subject: non_empty(&fixture.subject),
        messages,
        labels: own_ids(fixture),
    })
}

/// The message an answer is answering, as the fictional mailbox sees it.
struct Answered {
    /// Where core would send a reply.
    reply_to: Vec<String>,
    subject: String,
    quoted: String,
}

/// Finds the message being answered and works out how it is quoted.
fn answered_message(fixtures: &[Fixture], kind: &OutgoingKind, now: i64) -> Option<Answered> {
    let message_id = match kind {
        OutgoingKind::New => return None,
        OutgoingKind::Reply { message_id, .. } | OutgoingKind::Forward { message_id, .. } => {
            message_id
        }
    };
    let (index, position) = message_place(message_id)?;
    let detail = detail_at(fixtures, index, now)?;
    let message = detail.messages.get(position)?;

    Some(Answered {
        subject: detail.subject.clone().unwrap_or_default(),
        quoted: message
            .body
            .plain_text()
            .lines()
            .map(|line| format!("> {line}"))
            .collect::<Vec<_>>()
            .join("\n"),
        reply_to: message.reply_to.clone(),
    })
}

/// The ID of the conversation at `index` in the mailbox.
fn conversation_id(index: usize) -> String {
    format!("demo-{index}")
}

/// The place in the mailbox that [`conversation_id`] names.
fn fixture_index(id: &str) -> Option<usize> {
    id.strip_prefix("demo-")?.parse().ok()
}

/// The ID of the message at `position` in the conversation at `index`.
fn message_id(index: usize, position: usize) -> String {
    format!("demo-{index}-{position}")
}

/// The conversation and the place in it that [`message_id`] names.
fn message_place(id: &str) -> Option<(usize, usize)> {
    let rest = id.strip_prefix("demo-")?;
    let (index, position) = rest.split_once('-')?;

    Some((index.parse().ok()?, position.parse().ok()?))
}

/// Adds the prefix unless the subject already carries it.
fn with_prefix(prefix: &str, subject: &str) -> String {
    if prefix.is_empty() || subject.starts_with(prefix) {
        return subject.to_owned();
    }

    format!("{prefix}{subject}")
}

/// Fictional protection: the demo treats Proton's own domains as encrypted
/// and every other address as unencrypted, so both states can be seen.
pub fn protection(address: &str) -> super::Protection {
    let domain = address.rsplit('@').next().unwrap_or_default();
    let proton = ["proton.me", "protonmail.com", "pm.me"]
        .iter()
        .any(|known| domain.eq_ignore_ascii_case(known));
    if proton {
        super::Protection::EndToEnd
    } else {
        super::Protection::Unencrypted
    }
}

#[cfg(not(test))]
pub fn now() -> i64 {
    use std::time::{SystemTime, UNIX_EPOCH};

    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| {
            i64::try_from(elapsed.as_secs()).unwrap_or(i64::MAX)
        })
}

/// Tests read the fictional mailbox at one fixed instant, so every listing of
/// a row, and the reader stamp taken from it, agrees however long they run.
#[cfg(test)]
pub fn now() -> i64 {
    tests::NOW
}

fn summary(index: usize, fixture: &Fixture, now: i64) -> ConversationSummary {
    ConversationSummary {
        id: conversation_id(index),
        kind: SummaryKind::Conversation,
        subject: non_empty(&fixture.subject),
        correspondents: non_empty(&fixture.correspondents),
        participants: fixture_participants(fixture),
        preview: fixture
            .bodies
            .last()
            .and_then(|body| non_empty(&preview(&body_text(fixture, body)))),
        time: Some(now - fixture.age),
        unread: fixture.unread,
        starred: fixture.starred,
        message_count: u32::try_from(fixture.message_count()).unwrap_or(u32::MAX),
        // The fictional mailbox carries no files.
        has_attachments: false,
        labels: own_ids(fixture),
    }
}

/// The addresses of `fixture`'s correspondents.
fn correspondent_addresses(fixture: &Fixture) -> impl Iterator<Item = MailAddress> + '_ {
    fixture
        .correspondents
        .split(CORRESPONDENT_SEPARATOR)
        .filter(|participant| !participant.is_empty())
        .map(participant_address)
}

fn fixture_participants(fixture: &Fixture) -> Vec<MailAddress> {
    std::iter::once(demo_user(fixture))
        .chain(correspondent_addresses(fixture))
        .chain(
            fixture
                .to
                .iter()
                .map(|address| participant_address(address)),
        )
        .collect()
}

fn preview(body: &str) -> String {
    body.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(200)
        .collect()
}

fn message(
    fixture: &Fixture,
    participants: &[MailAddress],
    index: usize,
    position: usize,
    count: usize,
    now: i64,
) -> MailMessage {
    let newer = count - 1 - position;
    // Messages alternate between the demo user and the other participants;
    // the newest one is the demo user's only in Sent and Drafts.
    let from_demo_user = newer.is_multiple_of(2) == fixture.outgoing;

    let (sender, mut recipients) = if from_demo_user {
        (demo_user(fixture), participants.to_vec())
    } else {
        let sender = if participants.is_empty() {
            MailAddress::default()
        } else {
            participants[(position / 2) % participants.len()].clone()
        };
        let recipients = std::iter::once(demo_user(fixture))
            .chain(
                participants
                    .iter()
                    .filter(|participant| **participant != sender)
                    .cloned(),
            )
            .collect();
        (sender, recipients)
    };
    if !fixture.to.is_empty() {
        recipients = fixture
            .to
            .iter()
            .map(|address| participant_address(address))
            .collect();
    }

    // The fictional mail sets no Reply-To, and answers come from core's rule
    // as the Proton adapter's do, told by the flags Proton would set: the
    // demo user sent it, received it, or only wrote it, as a draft.
    let flags = if !from_demo_user {
        message_flag::RECEIVED
    } else if fixture.folder.system() == Some(MailFolder::Drafts) && newer == 0 {
        0
    } else {
        message_flag::SENT
    };
    let core_recipient = |person: &MailAddress| ruston_core::Recipient {
        address: person.address.clone(),
        ..ruston_core::Recipient::default()
    };
    let meta = ruston_core::MessageMetadata {
        flags,
        sender: core_recipient(&sender),
        to_list: recipients.iter().map(core_recipient).collect(),
        ..ruston_core::MessageMetadata::default()
    };
    let own: Vec<String> = DEMO_ADDRESSES
        .iter()
        .map(|(_, email)| (*email).to_owned())
        .collect();
    let reply = ruston_core::reply_recipients(&meta, &[], &own);
    MailMessage {
        id: message_id(index, position),
        address_id: DEMO_ADDRESSES[fixture.address].0.to_owned(),
        verdict: super::Verdict::Unverified,
        reply_to: reply.to,
        reply_all_cc: reply.cc,
        reply_redirected: false,
        sender,
        // The fictional mail goes to its people directly, never as a copy.
        to: recipients,
        cc: Vec::new(),
        bcc: Vec::new(),
        time: Some(now - fixture.age - newer as i64 * THREAD_GAP),
        // An unread conversation's newest message is the one not read yet.
        unread: fixture.unread && newer == 0 && !from_demo_user,
        is_draft: fixture.folder.system() == Some(MailFolder::Drafts) && newer == 0,
        unsubscribe: fixture.unsubscribe.clone().filter(|_| !from_demo_user),
        body: if fixture.html {
            MessageBody::Rich(ruston_core::html::rich::parse(&fixture.bodies[position]))
        } else {
            MessageBody::PlainText(fixture.bodies[position].to_owned())
        },
        attachments: Vec::new(),
    }
}

/// The demo user, at the address `fixture` involves.
fn demo_user(fixture: &Fixture) -> MailAddress {
    MailAddress {
        name: Some(DEMO_USER_NAME.to_owned()),
        address: DEMO_ADDRESSES[fixture.address].1.to_owned(),
    }
}

/// A bare address has no display name; a name gets an invented
/// `first.last@example.com` address.
fn participant_address(participant: &str) -> MailAddress {
    if participant.contains('@') {
        return MailAddress {
            name: None,
            address: participant.to_owned(),
        };
    }

    let local_part = participant
        .split_whitespace()
        .map(|word| {
            word.chars()
                .filter(|c| c.is_ascii_alphanumeric() || *c == '-')
                .collect::<String>()
                .to_ascii_lowercase()
        })
        .filter(|word| !word.is_empty())
        .collect::<Vec<_>>()
        .join(".");

    MailAddress {
        name: Some(participant.to_owned()),
        address: format!("{local_part}@example.com"),
    }
}

fn non_empty(value: &str) -> Option<String> {
    (!value.is_empty()).then(|| value.to_owned())
}

#[cfg(test)]
mod tests;
