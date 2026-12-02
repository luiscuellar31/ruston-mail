//! The mail client: it signs in or resumes a saved session, keeps the
//! account's unlocked keys, and offers the mail operations its submodules
//! define.

pub mod attachments;
pub mod contacts;
pub mod drafts;
pub mod export;
pub mod filters;
mod login;
pub mod organize;
pub mod read;
pub mod recipients;
pub mod send;
pub mod sync;
#[cfg(test)]
mod test_support;

pub use login::{LoginOptions, LoginPrompts, MailboxPasswordPrompt};

use crate::api;
use crate::cache::CacheIdentity;
use crate::crypto::keys::{AddressKeys, KeyStore};
use crate::error::{Error, Result};
use crate::model::enums::key_flag;
use crate::session::ProfileStorage;
use crate::transport::HttpClient;
use std::collections::{HashMap, VecDeque};
use std::time::{Duration, Instant};
use tokio::sync::Mutex;

const SENDER_KEY_CACHE_CAPACITY: usize = 256;
/// How long a sender's keys, or that they have none, are reused before
/// Proton is asked again, so a key marked compromised during a long session
/// stops verifying and one published meanwhile starts.
const SENDER_KEY_CACHE_TTL: Duration = Duration::from_secs(10 * 60);
#[derive(Default)]
struct SenderKeyCache {
    /// Each sender's keys, none for a sender Proton has none for, and when
    /// they were fetched.
    entries: HashMap<String, (Instant, Vec<String>)>,
    recency: VecDeque<String>,
}

impl SenderKeyCache {
    fn get(&mut self, key: &str, now: Instant) -> Option<Vec<String>> {
        let (fetched, keys) = self.entries.get(key)?;
        let expired = now.saturating_duration_since(*fetched) >= SENDER_KEY_CACHE_TTL;
        let value = (!expired).then(|| keys.clone());
        if let Some(index) = self.recency.iter().position(|cached| cached == key) {
            self.recency.remove(index);
        }
        if expired {
            self.entries.remove(key);
        } else {
            self.recency.push_back(key.to_owned());
        }
        value
    }

    fn insert(&mut self, key: String, value: Vec<String>, now: Instant) {
        if let Some(index) = self.recency.iter().position(|cached| cached == &key) {
            self.recency.remove(index);
        } else if self.entries.len() == SENDER_KEY_CACHE_CAPACITY
            && let Some(oldest) = self.recency.pop_front()
        {
            self.entries.remove(&oldest);
        }
        self.recency.push_back(key.clone());
        self.entries.insert(key, (now, value));
    }

    /// The senders found to have no keys, while that still holds at `now`.
    fn without_keys(&self, now: Instant) -> Vec<String> {
        let mut senders: Vec<String> = self
            .entries
            .iter()
            .filter(|(_, (fetched, keys))| {
                keys.is_empty() && now.saturating_duration_since(*fetched) < SENDER_KEY_CACHE_TTL
            })
            .map(|(sender, _)| sender.clone())
            .collect();
        senders.sort_unstable();
        senders
    }

    /// Forgets the senders found to have no keys, so they are asked about
    /// again.
    fn forget_without_keys(&mut self) {
        self.entries.retain(|_, (_, keys)| !keys.is_empty());
        let entries = &self.entries;
        self.recency.retain(|sender| entries.contains_key(sender));
    }
}

/// A signed-in Proton Mail account, with its unlocked keys, through which
/// every mail operation goes.
pub struct Client {
    http: HttpClient,
    keys: KeyStore,
    /// What each address's settings said about mail from it when the
    /// session opened, by address ID: the name it goes out under and its
    /// signature.
    address_settings: HashMap<String, api::keys::AddressSettings>,
    /// Where the session it runs on is saved.
    storage: ProfileStorage,
    session_uid: String,
    cache_identity: CacheIdentity,
    sender_cache: Mutex<SenderKeyCache>,
}

impl Client {
    pub(crate) fn http(&self) -> &HttpClient {
        &self.http
    }
    pub(crate) fn keys(&self) -> &KeyStore {
        &self.keys
    }

    /// The name mail from `address` goes out under, as Proton's own apps
    /// send it: the display name the address's settings give it.
    pub(crate) fn sender_name(&self, address: &AddressKeys) -> &str {
        self.address_settings
            .get(&address.address_id)
            .map_or("", |settings| settings.display_name.as_str())
    }

    /// The signature Proton's own apps add to mail from the address
    /// `address_id`, as plain text: each of its lines under the last, links
    /// followed by their address, formatting and pictures left out. Empty
    /// where none is set.
    pub fn signature(&self, address_id: &str) -> String {
        let Some(settings) = self.address_settings.get(address_id) else {
            return String::new();
        };
        // Proton's editor writes each line as a block, which text would part
        // with a blank line.
        crate::html::to_text(&settings.signature)
            .lines()
            .filter(|line| !line.trim().is_empty())
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// The email of the account's primary address, which new mail is sent
    /// from unless another is chosen; the first address when mail can go out
    /// from none, which still names the account.
    pub fn primary_email(&self) -> Option<&str> {
        self.keys
            .primary_address()
            .or_else(|| self.keys.addresses.first())
            .map(|a| a.email.as_str())
    }

    /// The ID of the Proton account this client is signed in to. It stays the
    /// same from one session to the next, so it tells a later sign-in to the
    /// same account from one to another.
    pub fn user_id(&self) -> &str {
        self.cache_identity.user_id()
    }

    /// The armored public keys that check `email`'s signatures, kept for a
    /// while once fetched, none included: a sender without keys is not asked
    /// about again meanwhile. Keys Proton marks as compromised are left out,
    /// and a lookup that fails is never kept.
    pub(crate) async fn sender_pubkeys(&self, email: &str) -> Result<Vec<String>> {
        let key = email.to_ascii_lowercase();
        if let Some(keys) = self.sender_cache.lock().await.get(&key, Instant::now()) {
            return Ok(keys);
        }
        let pubs: Vec<String> = api::keys::get_all_public_keys(&self.http, email)
            .await?
            .keys
            .into_iter()
            .filter(|k| key_flag::can_verify(k.flags))
            .map(|k| k.public_key)
            .collect();
        self.sender_cache
            .lock()
            .await
            .insert(key, pubs.clone(), Instant::now());
        Ok(pubs)
    }

    /// The senders, in lowercase, that Proton was found to have no keys for
    /// to check their signatures, which are not asked about again for a
    /// while.
    pub async fn senders_without_keys(&self) -> Vec<String> {
        self.sender_cache.lock().await.without_keys(Instant::now())
    }

    /// Forgets which senders were found to have no keys, so the next message
    /// from one asks Proton again.
    pub async fn forget_senders_without_keys(&self) {
        self.sender_cache.lock().await.forget_without_keys();
    }
}

/// Runs blocking work, such as decrypting or reaching the credential store,
/// on Tokio's blocking pool so it holds no async worker; without a runtime it
/// runs where it is.
pub(crate) async fn off_thread<T: Send + 'static>(
    work: impl FnOnce() -> Result<T> + Send + 'static,
) -> Result<T> {
    if tokio::runtime::Handle::try_current().is_ok() {
        tokio::task::spawn_blocking(work)
            .await
            .map_err(|error| Error::Other(format!("blocking worker failed: {error}")))?
    } else {
        work()
    }
}

#[cfg(test)]
mod tests;
