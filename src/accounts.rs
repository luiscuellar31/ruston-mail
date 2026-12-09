//! The accounts the desktop signs in to. Each keeps its session in core under
//! a profile of its own, and one is open at a time.

use ruston_core::DEFAULT_SESSION_PROFILE;
use serde::{Deserialize, Serialize};

use crate::auto_delete::DeleteAfter;
use crate::mail::Folder;

/// The most accounts there can be.
pub const MAX_ACCOUNTS: usize = 5;

/// Which signature ends what an account writes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SignWith {
    /// The text written for it in Settings.
    Own,
    /// The one Proton keeps for the address it goes out from.
    Proton,
}

/// One account: the session profile it signs in under and, once it has
/// signed in, its address.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Account {
    pub profile: String,
    #[serde(default)]
    pub address: Option<String>,
    /// The last folder read in this account; none for its Inbox.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    folder: Option<Folder>,
    /// How long mail stays in this account's Trash and Spam before Ruston
    /// Mail deletes it for good; none when it never does.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    delete_after: Option<DeleteAfter>,
    /// Which signature ends what this account writes; none when nothing
    /// does.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    sign_with: Option<SignWith>,
    /// The text written for it in Settings, as it was typed, kept whichever
    /// signature is chosen.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    signature: String,
}

/// The accounts, in the order they were added, and the profile of the one
/// open now. The first account's profile is the CLI's default, `ruston`, so a
/// sign-in in one app is resumed by the other; the others' are `ruston-2` to
/// `ruston-5`, which the CLI reaches with `--profile`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Accounts {
    list: Vec<Account>,
    active: String,
}

impl Default for Accounts {
    fn default() -> Self {
        Self {
            list: vec![Account {
                profile: DEFAULT_SESSION_PROFILE.to_owned(),
                address: None,
                folder: None,
                delete_after: None,
                sign_with: None,
                signature: String::new(),
            }],
            active: DEFAULT_SESSION_PROFILE.to_owned(),
        }
    }
}

/// The profile of the account in `slot`, from 0.
fn profile_at(slot: usize) -> String {
    if slot == 0 {
        DEFAULT_SESSION_PROFILE.to_owned()
    } else {
        format!("{DEFAULT_SESSION_PROFILE}-{}", slot + 1)
    }
}

impl Accounts {
    /// The accounts, in the order they were added.
    pub fn all(&self) -> &[Account] {
        &self.list
    }

    /// The profile of the account open now.
    pub fn active_profile(&self) -> &str {
        &self.active
    }

    /// The account whose session is saved under `profile`, if one is.
    pub fn get(&self, profile: &str) -> Option<&Account> {
        self.list.iter().find(|account| account.profile == profile)
    }

    /// The account under `profile`, to change.
    fn get_mut(&mut self, profile: &str) -> Option<&mut Account> {
        self.list
            .iter_mut()
            .find(|account| account.profile == profile)
    }

    /// The last folder read in the open account, its Inbox until another is.
    pub fn folder(&self) -> Folder {
        self.get(&self.active)
            .and_then(|account| account.folder.clone())
            .unwrap_or(Folder::INBOX)
    }

    /// Notes `folder` as the last one read in the open account. A label of
    /// this device is noted as the Inbox: a version from before there were
    /// any could not read settings that named one, and would start without
    /// them all.
    pub fn set_folder(&mut self, folder: Folder) {
        let active = self.active.clone();
        if let Some(account) = self.get_mut(&active) {
            let kept = folder != Folder::INBOX && !folder.is_local();
            account.folder = kept.then_some(folder);
        }
    }

    /// How long mail stays in the open account's Trash and Spam before it is
    /// deleted for good; none when it never is.
    pub fn delete_after(&self) -> Option<DeleteAfter> {
        self.get(&self.active)
            .and_then(|account| account.delete_after)
    }

    /// Lets mail stay `after` in the open account's Trash and Spam; none
    /// keeps it there.
    pub fn set_delete_after(&mut self, after: Option<DeleteAfter>) {
        let active = self.active.clone();
        if let Some(account) = self.get_mut(&active) {
            account.delete_after = after;
        }
    }

    /// Which signature ends what the open account writes; none when
    /// nothing does.
    pub fn sign_with(&self) -> Option<SignWith> {
        self.get(&self.active).and_then(|account| account.sign_with)
    }

    /// Ends what the open account writes with the signature `sign_with`
    /// names; none ends it with nothing.
    pub fn set_sign_with(&mut self, sign_with: Option<SignWith>) {
        let active = self.active.clone();
        if let Some(account) = self.get_mut(&active) {
            account.sign_with = sign_with;
        }
    }

    /// The text written in Settings for the open account to sign with.
    pub fn signature(&self) -> &str {
        self.get(&self.active)
            .map_or("", |account| account.signature.as_str())
    }

    /// Keeps `signature` as the text the open account signs with.
    pub fn set_signature(&mut self, signature: String) {
        let active = self.active.clone();
        if let Some(account) = self.get_mut(&active) {
            account.signature = signature;
        }
    }

    /// The profile a new account signs in under: the first slot no account
    /// takes, none once there are [`MAX_ACCOUNTS`].
    pub fn free_profile(&self) -> Option<String> {
        (0..MAX_ACCOUNTS)
            .map(profile_at)
            .find(|profile| self.get(profile).is_none())
    }

    /// Opens the account under `profile`; false when there is none.
    pub fn open(&mut self, profile: &str) -> bool {
        let known = self.get(profile).is_some();
        if known {
            self.active = profile.to_owned();
        }
        known
    }

    /// Notes that `profile` signed in, as `address` when one is given, and
    /// opens it, adding it when it is a free slot's; with no address, the
    /// one it had stays. Another address there is another account, which
    /// starts in its own Inbox, deleting nothing on its own and with no
    /// signature.
    pub fn signed_in(&mut self, profile: &str, address: Option<&str>) {
        if self.get(profile).is_none() {
            if self.free_profile().as_deref() != Some(profile) {
                return;
            }
            self.list.push(Account {
                profile: profile.to_owned(),
                address: None,
                folder: None,
                delete_after: None,
                sign_with: None,
                signature: String::new(),
            });
        }
        if let Some(account) = self.get_mut(profile)
            && let Some(address) = address
        {
            if account
                .address
                .as_deref()
                .is_some_and(|known| !known.eq_ignore_ascii_case(address))
            {
                account.folder = None;
                account.delete_after = None;
                account.sign_with = None;
                account.signature.clear();
            }
            account.address = Some(address.to_owned());
        }
        self.active = profile.to_owned();
    }

    /// Forgets the account under `profile`. When it was open, the first left
    /// is; with none left, the list starts again with the first slot's.
    pub fn remove(&mut self, profile: &str) {
        self.list.retain(|account| account.profile != profile);
        match self.list.first() {
            None => *self = Self::default(),
            Some(first) if self.active == profile => self.active = first.profile.clone(),
            Some(_) => {}
        }
    }

    /// What a damaged or hand-edited file could break: a profile none of
    /// the slots has, one listed twice, so more accounts than allowed, or an
    /// open one that is not listed.
    pub(crate) fn sanitized(self) -> Self {
        let slots: Vec<String> = (0..MAX_ACCOUNTS).map(profile_at).collect();
        let mut list: Vec<Account> = Vec::new();
        for account in self.list {
            if slots.contains(&account.profile)
                && list.iter().all(|kept| kept.profile != account.profile)
            {
                list.push(account);
            }
        }
        let Some(first) = list.first() else {
            return Self::default();
        };
        let active = if list.iter().any(|account| account.profile == self.active) {
            self.active
        } else {
            first.profile.clone()
        };
        Self { list, active }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn account(profile: &str, address: Option<&str>) -> Account {
        Account {
            profile: profile.to_owned(),
            address: address.map(str::to_owned),
            folder: None,
            delete_after: None,
            sign_with: None,
            signature: String::new(),
        }
    }

    #[test]
    fn the_first_account_shares_the_clis_default_profile() {
        let accounts = Accounts::default();
        assert_eq!(accounts.active_profile(), "ruston");
        assert_eq!(accounts.list, [account("ruston", None)]);
        assert_eq!(
            (0..MAX_ACCOUNTS).map(profile_at).collect::<Vec<_>>(),
            ["ruston", "ruston-2", "ruston-3", "ruston-4", "ruston-5"]
        );
    }

    #[test]
    fn the_open_account_keeps_the_address_it_signed_in_as() {
        let mut accounts = Accounts::default();
        accounts.signed_in("ruston", Some("alex@proton.me"));
        // A session that names none leaves the one known.
        accounts.signed_in("ruston", None);
        assert_eq!(accounts.list, [account("ruston", Some("alex@proton.me"))]);
    }

    #[test]
    fn new_accounts_take_the_free_slots_up_to_five_and_open() {
        let mut accounts = Accounts::default();
        accounts.signed_in("ruston", Some("alex@proton.me"));
        for (slot, address) in [
            "sam@proton.me",
            "kim@proton.me",
            "lee@proton.me",
            "max@proton.me",
        ]
        .into_iter()
        .enumerate()
        {
            let profile = accounts.free_profile().unwrap();
            assert_eq!(profile, format!("ruston-{}", slot + 2));
            accounts.signed_in(&profile, Some(address));
            assert_eq!(accounts.active_profile(), profile);
        }
        assert_eq!(accounts.all().len(), MAX_ACCOUNTS);
        assert_eq!(accounts.free_profile(), None);
        // A profile that no free slot gives is not added.
        accounts.signed_in("ruston-9", Some("nine@proton.me"));
        assert_eq!(accounts.all().len(), MAX_ACCOUNTS);
        assert_eq!(accounts.active_profile(), "ruston-5");

        assert!(accounts.open("ruston-2"));
        assert_eq!(accounts.active_profile(), "ruston-2");
        assert!(!accounts.open("ruston-9"));
        assert_eq!(accounts.active_profile(), "ruston-2");
    }

    #[test]
    fn each_account_keeps_its_last_folder_until_another_signs_in_there() {
        let archive = Folder::System(crate::mail::MailFolder::Archive);
        let invoices = Folder::custom("kZ9", "Invoices");
        let mut accounts = Accounts::default();
        accounts.signed_in("ruston", Some("alex@proton.me"));
        assert_eq!(accounts.folder(), Folder::INBOX);
        accounts.set_folder(invoices.clone());
        accounts.signed_in("ruston-2", Some("sam@proton.me"));
        assert_eq!(accounts.folder(), Folder::INBOX);
        accounts.set_folder(archive.clone());

        assert!(accounts.open("ruston"));
        assert_eq!(accounts.folder(), invoices);
        // Signing in again, as the same address, keeps it.
        accounts.signed_in("ruston", Some("ALEX@proton.me"));
        accounts.signed_in("ruston", None);
        assert_eq!(accounts.folder(), invoices);
        // Another account there must not have this one's folder asked for.
        accounts.signed_in("ruston", Some("kim@proton.me"));
        assert_eq!(accounts.folder(), Folder::INBOX);
        assert!(accounts.open("ruston-2"));
        assert_eq!(accounts.folder(), archive);

        // The Inbox is no folder of its own.
        accounts.set_folder(Folder::INBOX);
        assert_eq!(accounts.get("ruston-2").unwrap().folder, None);
        // Nor is a label of this device, which older settings cannot name.
        accounts.set_folder(archive);
        accounts.set_folder(Folder::local("local-1", "Bills"));
        assert_eq!(accounts.get("ruston-2").unwrap().folder, None);
    }

    #[test]
    fn each_account_deletes_on_its_own_only_once_it_chose_to() {
        let mut accounts = Accounts::default();
        accounts.signed_in("ruston", Some("alex@proton.me"));
        assert_eq!(accounts.delete_after(), None);
        accounts.set_delete_after(Some(DeleteAfter::Week));
        accounts.signed_in("ruston-2", Some("sam@proton.me"));
        assert_eq!(accounts.delete_after(), None);

        assert!(accounts.open("ruston"));
        assert_eq!(accounts.delete_after(), Some(DeleteAfter::Week));
        // The same address keeps the choice; another one there is another
        // account, which never chose it.
        accounts.signed_in("ruston", Some("ALEX@proton.me"));
        assert_eq!(accounts.delete_after(), Some(DeleteAfter::Week));
        accounts.signed_in("ruston", Some("kim@proton.me"));
        assert_eq!(accounts.delete_after(), None);

        // Kept by name, and left out when there is none, as before it existed.
        accounts.set_delete_after(Some(DeleteAfter::Month));
        let written = serde_json::to_value(&accounts).unwrap();
        assert_eq!(written["list"][0]["delete_after"], "month");
        assert!(written["list"][1].get("delete_after").is_none());
        let older: Accounts = serde_json::from_value(serde_json::json!({
            "list": [{ "profile": "ruston", "address": "alex@proton.me" }],
            "active": "ruston",
        }))
        .unwrap();
        assert_eq!(older.delete_after(), None);
    }

    #[test]
    fn each_account_chooses_its_own_signature() {
        let mut accounts = Accounts::default();
        accounts.signed_in("ruston", Some("alex@proton.me"));
        assert_eq!((accounts.sign_with(), accounts.signature()), (None, ""));
        accounts.set_signature("Alex\nSent from my desk".into());
        assert_eq!(accounts.sign_with(), None, "typing chooses nothing");
        accounts.set_sign_with(Some(SignWith::Own));
        accounts.signed_in("ruston-2", Some("sam@proton.me"));
        assert_eq!((accounts.sign_with(), accounts.signature()), (None, ""));

        assert!(accounts.open("ruston"));
        assert_eq!(accounts.sign_with(), Some(SignWith::Own));
        // Proton's keeps the text for later.
        accounts.set_sign_with(Some(SignWith::Proton));
        assert_eq!(accounts.signature(), "Alex\nSent from my desk");
        // Another address under the profile is another account.
        accounts.signed_in("ruston", Some("kim@proton.me"));
        assert_eq!((accounts.sign_with(), accounts.signature()), (None, ""));

        // Kept by name and as typed, and left out when there is none, as
        // before they existed.
        accounts.set_sign_with(Some(SignWith::Own));
        accounts.set_signature("Kim".into());
        let written = serde_json::to_value(&accounts).unwrap();
        assert_eq!(written["list"][0]["sign_with"], "own");
        assert_eq!(written["list"][0]["signature"], "Kim");
        assert!(written["list"][1].get("sign_with").is_none());
        assert!(written["list"][1].get("signature").is_none());
        let older: Accounts = serde_json::from_value(serde_json::json!({
            "list": [{ "profile": "ruston", "address": "alex@proton.me" }],
            "active": "ruston",
        }))
        .unwrap();
        assert_eq!((older.sign_with(), older.signature()), (None, ""));
    }

    #[test]
    fn removing_the_open_account_opens_the_first_left_or_starts_again() {
        let mut accounts = Accounts::default();
        accounts.signed_in("ruston", Some("alex@proton.me"));
        accounts.signed_in("ruston-2", Some("sam@proton.me"));
        accounts.signed_in("ruston-3", Some("kim@proton.me"));
        accounts.remove("ruston-2");
        assert_eq!(accounts.active_profile(), "ruston-3");
        accounts.remove("ruston-3");
        assert_eq!(accounts.active_profile(), "ruston");
        // A free slot is taken again by the next account added.
        assert_eq!(accounts.free_profile().as_deref(), Some("ruston-2"));
        accounts.remove("ruston");
        assert_eq!(accounts, Accounts::default());
    }

    #[test]
    fn a_damaged_list_keeps_only_known_profiles_once_and_an_open_one() {
        let damaged = Accounts {
            list: vec![
                account("ruston-3", Some("sam@proton.me")),
                account("../elsewhere", None),
                account("ruston-3", Some("again@proton.me")),
                account("ruston-9", None),
                account("ruston", Some("alex@proton.me")),
            ],
            active: "ruston-9".to_owned(),
        };
        let kept = damaged.sanitized();
        assert_eq!(
            kept.list,
            [
                account("ruston-3", Some("sam@proton.me")),
                account("ruston", Some("alex@proton.me")),
            ]
        );
        assert_eq!(kept.active_profile(), "ruston-3");

        let nothing_usable = Accounts {
            list: vec![account("default", None)],
            active: "default".to_owned(),
        };
        assert_eq!(nothing_usable.sanitized(), Accounts::default());
    }
}
