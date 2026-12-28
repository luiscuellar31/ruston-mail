//! What Proton sends about mail, and the values its API uses.

pub mod conversation;
pub mod enums;
pub mod label;
pub mod message;

pub use conversation::{Conversation, ConversationLabel, conversations_of};
pub use enums::MimeType;
pub use label::Label;
pub use message::{Attachment, Message, MessageMetadata, Recipient, Unsubscribe};
