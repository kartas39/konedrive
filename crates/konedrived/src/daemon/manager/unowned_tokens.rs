//! The start's clean-up after the accounts that are gone: the refresh tokens no account owns
//! any more are deleted while the wallet is open, then their accounts' folders are given back
//! and their directories removed, as `Accounts.Remove` would have (`docs/design/accounts.md`
//! §4.4). Which they are, and what is done with each, is [`unowned_slots`]'s, [`decide`]'s and
//! [`decide_folder`]'s decision; this asks `config.toml`, the disk and the wallet around it.

use std::collections::BTreeSet;
use std::path::PathBuf;
use std::time::Duration;

use super::{remove_account_dir, AccountManager};
use crate::account::secret::{SecretError, Slot};
use crate::account::unowned_token::{decide, decide_folder, unowned_slots, Cleanup, FolderCleanup, ItemPresence, Version1Owner};
use crate::config::{folder_record, AccountId};

/// How long the manager waits for each answer of the wallet it asks with `changing` held,
/// where an answer needs no unlock: the changes of the accounts wait meanwhile. One that does
/// not come ends the clean-up until the next start.
pub(super) const WALLET_ANSWER: Duration = Duration::from_secs(10);

impl AccountManager {
    /// Deletes every refresh token no account owns any more ([`unowned_slots`]), then gives
    /// its account's folder back and removes its directory, as `Accounts.Remove` would have:
    /// under `changing`, so that no account is added or removed meanwhile. Nothing is touched
    /// while `config.toml` is missing, cannot be read or is poisoned.
    ///
    /// The wallet is never unlocked for it, and shows no prompt: whether an item is there is
    /// asked without an unlock, and a token a locked wallet keeps keeps its directory too, as
    /// the record by which the next start finds it; so does a folder not all given back.
    pub async fn remove_unowned_tokens(&self) {
        let _changing = self.changing.lock().await;
        let Some(config) = self.config.current() else { return };
        let mut accounts: BTreeSet<AccountId> = config.accounts.iter().map(|account| account.id.clone()).collect();
        accounts.extend(self.accounts().iter().map(|account| account.id.clone()));
        let version_1 = if !crate::config::migrate::v1_copy(&self.paths.config_file).exists() {
            Version1Owner::OtherConfiguration
        // An account the daemon runs reads its `legacy_token` from what it loaded: one taken
        // out of the file by hand meanwhile may still move the item into its own.
        } else if config.accounts.iter().chain(self.config.snapshot().accounts.iter()).any(|account| account.legacy_token) {
            Version1Owner::MigratedAccount
        } else {
            Version1Owner::Nobody
        };
        // The folders of the accounts there are, which a gone account's folder may be now.
        let mut folders: Vec<PathBuf> = config.accounts.iter().filter_map(|account| account.root.as_ref().map(|root| root.path.clone())).collect();
        folders.extend(self.folders().into_iter().map(|(_, folder)| folder));
        let wallet = &self.options.wallet;
        for slot in unowned_slots(&self.paths.account_directories(), &accounts, version_1) {
            let token = token_name(&slot);
            let item = match tokio::time::timeout(WALLET_ANSWER, wallet.exists(&slot)).await {
                Ok(Ok(true)) => ItemPresence::Present,
                Ok(Ok(false)) => ItemPresence::Absent,
                Ok(Err(e)) => {
                    tracing::warn!("cannot ask the wallet for {token}, which no account owns: {e}; it is asked again at the next start");
                    ItemPresence::Unknown
                }
                Err(_) => {
                    tracing::warn!("the wallet did not say whether it has {token}, which no account owns; it is asked again at the next start");
                    ItemPresence::Unknown
                }
            };
            match decide(&slot, item) {
                // The wallet does not answer: neither would it for the next one.
                Cleanup::Wait => return,
                Cleanup::Nothing => {}
                Cleanup::RemoveDirectory => self.remove_what_is_left(&slot, &folders).await,
                Cleanup::DeleteToken => match tokio::time::timeout(WALLET_ANSWER, wallet.delete_while_open(&slot)).await {
                    Ok(Ok(())) => {
                        tracing::info!("deleted {token}, which no account in config.toml owns");
                        self.remove_what_is_left(&slot, &folders).await;
                    }
                    Ok(Err(SecretError::Locked)) => {
                        tracing::info!("{token} is owned by no account, and the wallet is locked; it is deleted at a start that finds the wallet open");
                        return;
                    }
                    // This item alone: the wallet would ask the user first, or failed it.
                    Ok(Err(e)) => tracing::warn!("cannot delete {token}, which no account owns: {e}; it is tried again at the next start"),
                    Err(_) => {
                        tracing::warn!("the wallet did not delete {token}, which no account owns, in time; it is tried again at the next start");
                        return;
                    }
                },
            }
        }
    }

    /// What is left of `slot`'s account once it has no token: its folder is given back as its
    /// record there says ([`decide_folder`]; `folders` are those of the accounts there are), then
    /// its directory is removed, which holds what nothing reads any more. A folder not all
    /// given back keeps the directory, as the record by which the next start tries again.
    /// Version 1's item has neither.
    async fn remove_what_is_left(&self, slot: &Slot, folders: &[PathBuf]) {
        let Slot::Account(id) = slot else { return };
        let Some(paths) = self.paths.account(id) else { return };
        let record = folder_record::read(&paths.folder_record);
        let there = match &record {
            Some(record) => {
                let path = record.path.clone();
                let looked = tokio::task::spawn_blocking(move || !matches!(std::fs::symlink_metadata(&path), Err(e) if crate::mount::is_not_there(&e)));
                looked.await.unwrap_or(true)
            }
            None => false,
        };
        match (decide_folder(record.as_ref(), there, folders), &record) {
            (FolderCleanup::GiveBack { baloo }, Some(record)) => {
                let path = record.path.clone();
                let given_back = tokio::task::spawn_blocking(move || crate::mount::give_back_folder(&path)).await.unwrap_or(false);
                let searched = !baloo || (self.options.baloo)().include_again(&record.path).await;
                if !(given_back && searched) {
                    let why = match (given_back, searched) {
                        (false, false) => "a mode cannot be set or a mount lies over it, and Baloo does not answer",
                        (false, true) => "a mode cannot be set or a mount lies over it",
                        _ => "Baloo does not answer",
                    };
                    tracing::warn!(
                        "{}, the folder of the account {id}, which config.toml no longer has, is not all given back: {why}; {} stays, and \
                         the next start tries again",
                        record.path.display(),
                        paths.dir.display()
                    );
                    return;
                }
                tracing::info!("gave {} back, the folder of the account {id}, which config.toml no longer has", record.path.display());
            }
            (FolderCleanup::InUse, Some(record)) => {
                let folder = record.path.display();
                tracing::info!("{folder}, the folder of the account {id}, which config.toml no longer has, is another account's now; it is not touched");
            }
            _ => {}
        }
        if remove_account_dir(&paths.dir) {
            tracing::info!("removed {}, the directory of the account {id}, which config.toml no longer has", paths.dir.display());
        }
    }
}

/// What the journal calls the token of `slot`.
fn token_name(slot: &Slot) -> String {
    match slot {
        Slot::V1 => "the refresh token of version 1".into(),
        Slot::Account(id) => format!("the refresh token of the account {id}"),
    }
}
