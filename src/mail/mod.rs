mod auth;
pub mod demo;
mod model;
mod outgoing;
mod proton;
mod threading;

pub use ruston_core::{AddressInfo, Unsubscribe, Verdict};
use std::collections::HashSet;
use std::sync::Arc;

/// Shared bound for scheduled inspections and their backend requests.
pub(crate) const INSPECTION_CONCURRENCY: usize = 4;

pub use auth::{AuthError, LoginRequest};
pub use model::{
    BlockKind, ConversationDetail, ConversationPage, ConversationSummary, CustomKind,
    FOLDER_LEVELS, Folder, FolderError, IncomingMail, LABEL_COLORS, ListFilter, ListOrder,
    MailAction, MailAddress, MailAttachment, MailFolder, MailMessage, MailboxCounts, MailboxError,
    MessageBody, OwnPlaces, PlaceLook, RichBlock, RichBody, RichSpan, SummaryKind,
    UNREADABLE_NOTICE,
};
pub use outgoing::{
    BodyFormat, OpenDraft, Outgoing, OutgoingKind, Protection, ProtectionCheck, SavedFile,
    SendError, reads_as, validate_attachments,
};
#[cfg(test)]
pub use proton::PromptAnswer;
pub use proton::{ProtonMailService, ResumeOutcome, SignInEvent, SignInOutcome, SignInPrompt};
pub use ruston_core::mail::recipients::{Domains, InternationalDomain, Recipients, recipients};

/// The source of mailbox data for an open mailbox.
#[derive(Clone)]
pub enum MailBackend {
    Proton(Arc<ProtonMailService>),
    /// Local fictional mailbox for UI development; never contacts Proton.
    Demo(demo::DemoMailbox),
}

impl MailBackend {
    /// A bounded metadata-only Inbox check, independent of the displayed folder.
    pub async fn recent_inbox(&self, limit: u32) -> Result<Vec<IncomingMail>, MailboxError> {
        match self {
            Self::Proton(service) => service.recent_inbox(limit).await,
            Self::Demo(service) => Ok(service.recent_inbox(limit, demo::now())),
        }
    }

    /// The IDs of every message in Trash and in Spam, as a check for mail to
    /// delete on its own reads them.
    pub async fn trash_and_spam(&self) -> Result<HashSet<String>, MailboxError> {
        match self {
            Self::Proton(service) => service.trash_and_spam().await,
            Self::Demo(service) => Ok(service.trash_and_spam()),
        }
    }

    /// Deletes for good these messages, which such a check found in Trash
    /// or Spam.
    pub async fn delete_messages(&self, ids: &[String]) -> Result<(), MailboxError> {
        match self {
            Self::Proton(service) => service.delete_messages(ids).await,
            Self::Demo(service) => {
                for id in ids {
                    service.delete_forever(id);
                }
                Ok(())
            }
        }
    }

    /// Has Proton ask the mailing list the message `id` came from to stop
    /// writing, for one that offers [`Unsubscribe::OneClick`].
    pub async fn unsubscribe(&self, id: &str) -> Result<(), MailboxError> {
        match self {
            Self::Proton(service) => service.unsubscribe(id).await,
            Self::Demo(service) => {
                service.unsubscribe(id);
                Ok(())
            }
        }
    }

    pub fn demo() -> Self {
        Self::Demo(demo::DemoMailbox::new())
    }

    /// The account's addresses mail can go out from, in Proton's order: new
    /// mail goes from the first unless another is chosen.
    pub fn addresses(&self) -> Vec<AddressInfo> {
        match self {
            Self::Proton(service) => service.addresses().to_vec(),
            Self::Demo(service) => service.addresses(),
        }
    }

    /// The senders found to have no keys to check their signatures with,
    /// which are not asked about again for a while; the demo has none.
    pub async fn senders_without_keys(&self) -> Vec<String> {
        match self {
            Self::Proton(service) => service.senders_without_keys().await,
            Self::Demo(_) => Vec::new(),
        }
    }

    /// Forgets them, so the next message from one asks Proton again.
    pub async fn forget_senders_without_keys(&self) {
        if let Self::Proton(service) = self {
            service.forget_senders_without_keys().await;
        }
    }

    /// The signature Proton keeps for the address mail goes out `from`, as
    /// plain text: the first address's when none is chosen; empty when it
    /// has none.
    pub fn signature(&self, from: Option<&str>) -> String {
        match self {
            Self::Proton(service) => service.signature(from).to_owned(),
            Self::Demo(service) => service.signature(from).to_owned(),
        }
    }

    pub fn page_size(&self) -> u32 {
        match self {
            Self::Proton(_) => proton::PAGE_SIZE,
            Self::Demo(_) => demo::PAGE_SIZE,
        }
    }

    /// One page of the conversations of `folder` that `filter` shows, in
    /// `order`.
    pub async fn list_conversations(
        &self,
        folder: &Folder,
        filter: ListFilter,
        order: ListOrder,
        page: u32,
        page_size: u32,
    ) -> Result<ConversationPage, MailboxError> {
        match self {
            Self::Proton(service) => {
                service
                    .list_conversations(folder, filter, order, page, page_size)
                    .await
            }
            Self::Demo(service) => {
                service.list_filtered(folder, filter, order, page, page_size, demo::now())
            }
        }
    }

    /// One page of those of the conversations `ids` that `filter` shows, in
    /// `order`, wherever they are: what a label of this device lists.
    pub async fn list_by_id(
        &self,
        ids: &[String],
        filter: ListFilter,
        order: ListOrder,
        page: u32,
        page_size: u32,
    ) -> Result<ConversationPage, MailboxError> {
        match self {
            Self::Proton(service) => {
                service
                    .list_by_id(ids, filter, order, page, page_size)
                    .await
            }
            Self::Demo(service) => {
                Ok(service.list_by_id(ids, filter, order, page, page_size, demo::now()))
            }
        }
    }

    /// Checks whether an ambiguous multi-message conversation is only repeated
    /// inbound mail. Returns `Some(split_rows)` if proven independent inbound messages,
    /// or `None` if grouping should be kept or inspection failed/timed out.
    pub async fn inspect_conversation(
        &self,
        conversation_id: &str,
        folder: &Folder,
    ) -> Result<Option<Vec<ConversationSummary>>, MailboxError> {
        match self {
            Self::Proton(service) => service.inspect_conversation(conversation_id, folder).await,
            Self::Demo(_) => Ok(None),
        }
    }

    /// Sends through the active backend; demo messages remain local.
    pub async fn send(&self, outgoing: &Outgoing) -> Result<(), SendError> {
        match self {
            // Core validates files inside the Proton service's send deadline.
            Self::Proton(service) => service.send(outgoing).await,
            Self::Demo(service) => {
                validate_attachments(&outgoing.attachments).await?;
                service.send(outgoing, demo::now())
            }
        }
    }

    /// Keeps what the message says in Drafts, or writes it over the draft it
    /// continues, and sends nothing: the draft's ID. Its new files join it
    /// through [`Self::attach_to_draft`]. The demo's drafts stay in memory.
    pub async fn save_draft(&self, outgoing: &Outgoing) -> Result<String, SendError> {
        match self {
            Self::Proton(service) => service.save_draft(outgoing).await,
            Self::Demo(service) => service.save_draft(outgoing, demo::now()),
        }
    }

    /// Adds the files at `paths` to the draft `id`, one after another: the
    /// ID of each that joined it, in their order, and what stopped the
    /// rest. The demo keeps no file, and makes the IDs up.
    pub async fn attach_to_draft(
        &self,
        id: &str,
        paths: &[std::path::PathBuf],
    ) -> (Vec<String>, Result<(), SendError>) {
        match self {
            Self::Proton(service) => service.attach_to_draft(id, paths).await,
            Self::Demo(service) => match validate_attachments(paths).await {
                Ok(()) => (service.file_ids(paths.len()), Ok(())),
                Err(error) => (Vec::new(), Err(error)),
            },
        }
    }

    /// Takes the files `attachments` names off the draft `id`, one after
    /// another: how many are gone, and what stopped the rest.
    pub async fn remove_from_draft(
        &self,
        id: &str,
        attachments: &[String],
    ) -> (usize, Result<(), SendError>) {
        match self {
            Self::Proton(service) => service.remove_from_draft(id, attachments).await,
            Self::Demo(_) => (attachments.len(), Ok(())),
        }
    }

    /// Deletes the draft `id` for good.
    pub async fn delete_draft(&self, id: &str) -> Result<(), MailboxError> {
        match self {
            Self::Proton(service) => service.delete_draft(id).await,
            Self::Demo(service) => service
                .delete_draft(id)
                .then_some(())
                .ok_or(MailboxError::Unavailable),
        }
    }

    /// Opens the draft `id` to go on writing it.
    pub async fn open_draft(&self, id: &str) -> Result<OpenDraft, MailboxError> {
        match self {
            Self::Proton(service) => service.open_draft(id).await,
            Self::Demo(service) => service.open_draft(id).ok_or(MailboxError::Unavailable),
        }
    }

    /// Looks up how a new message would be protected for each address. The
    /// demo answers from the address alone and contacts nobody.
    pub async fn protection(&self, addresses: &[String]) -> Vec<ProtectionCheck> {
        match self {
            Self::Proton(service) => service.protection(addresses).await,
            Self::Demo(_) => addresses
                .iter()
                .map(|address| (address.clone(), Ok(demo::protection(address))))
                .collect(),
        }
    }

    /// The folders and labels the account made; the demo has a few.
    pub async fn list_folders(&self) -> Result<OwnPlaces, MailboxError> {
        match self {
            Self::Proton(service) => service.list_folders().await,
            Self::Demo(service) => Ok(service.own_places()),
        }
    }

    /// Makes a folder or a label named `name`: a label in `color`, a folder
    /// inside `inside` or at the top. What the demo makes or changes lasts
    /// until the demo closes.
    pub async fn create_place(
        &self,
        kind: CustomKind,
        name: &str,
        color: Option<[u8; 3]>,
        inside: Option<&Folder>,
    ) -> Result<Folder, FolderError> {
        match self {
            Self::Proton(service) => service.create_place(kind, name, color, inside).await,
            Self::Demo(service) => service.create_place(kind, name, color, inside),
        }
    }

    /// Names `place` `name`, in `color` when one is given: the place as it
    /// is then.
    pub async fn edit_place(
        &self,
        place: &Folder,
        name: &str,
        color: Option<[u8; 3]>,
    ) -> Result<Folder, FolderError> {
        match self {
            Self::Proton(service) => service.edit_place(place, name, color).await,
            Self::Demo(service) => service.edit_place(place, name, color),
        }
    }

    /// Deletes `place`, with the folders inside it: the place deleted.
    pub async fn delete_place(&self, place: &Folder) -> Result<Folder, FolderError> {
        match self {
            Self::Proton(service) => service.delete_place(place).await,
            Self::Demo(service) => service.delete_place(place),
        }
    }

    pub async fn conversation_counts(
        &self,
        folders: &[Folder],
    ) -> Result<MailboxCounts, MailboxError> {
        match self {
            Self::Proton(service) => service.conversation_counts(folders).await,
            Self::Demo(service) => Ok(service.counts()),
        }
    }

    /// Searches one page across every folder for `query`.
    pub async fn search(
        &self,
        query: &str,
        page: u32,
        page_size: u32,
    ) -> Result<ConversationPage, MailboxError> {
        match self {
            Self::Proton(service) => service.search(query, page, page_size).await,
            Self::Demo(service) => service.search_page(query, page, page_size, demo::now()),
        }
    }

    /// Searches this device's index, the one `ruston-cli index` builds,
    /// without changing it, for a search Proton could not answer: `None`
    /// when this device holds none. The demo, never out of reach, has none.
    pub async fn search_local(
        &self,
        query: &str,
    ) -> Result<Option<ConversationPage>, MailboxError> {
        match self {
            Self::Proton(service) => service.search_local(query).await,
            Self::Demo(_) => Ok(None),
        }
    }

    /// Fetches one attachment's contents. The demo mailbox carries no files.
    pub async fn download_attachment(
        &self,
        message_id: &str,
        attachment_id: &str,
    ) -> Result<(String, Vec<u8>), MailboxError> {
        match self {
            Self::Proton(service) => service.download_attachment(message_id, attachment_id).await,
            Self::Demo(_) => Err(MailboxError::Unavailable),
        }
    }

    /// Loads what a mailbox row opens in the reader. `messages` is how many
    /// the row says it holds.
    pub async fn conversation_detail(
        &self,
        kind: SummaryKind,
        id: &str,
        messages: u32,
    ) -> Result<ConversationDetail, MailboxError> {
        match self {
            Self::Proton(service) => match kind {
                SummaryKind::Conversation => service.conversation_detail(id, messages).await,
                SummaryKind::Message => service.message_detail(id).await,
            },
            // Demo rows are always whole conversations.
            Self::Demo(service) => service.conversation_detail(id, demo::now()),
        }
    }
}
