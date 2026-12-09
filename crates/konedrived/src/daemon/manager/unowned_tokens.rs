//! The start's clean-up after the accounts that are gone: the refresh tokens no account owns
//! any more are deleted while the wallet is open, then their accounts' folders are given back
//! and their directories removed, as `Accounts.Remove` would have (`docs/design/accounts.md`
//! §4.4). Which they are, and what is done with each, is [`unowned_slots`]'s, [`decide`]'s and
//! [`decide_folder`]'s decision; this asks `config.toml`, the disk and the wallet around it.

use std::collections::BTreeSet;
use std::os::unix::fs::MetadataExt;
use std::path::PathBuf;
use std::time::Duration;

use super::{remove_account_dir, AccountManager};
use crate::account::secret::{SecretError, Slot};
use crate::account::unowned_token::{decide, decide_folder, unowned_slots, AtPath, Cleanup, FolderCleanup, ItemPresence, Recorded, Version1Owner};
use crate::config::{folder_record, AccountId, RootConfig};

/// How long the manager waits for each answer of the wallet it asks with `changing` held,
/// where an answer needs no unlock: the changes of the accounts wait meanwhile. One that does
/// not come ends the clean-up until the next start.
pub(super) const WALLET_ANSWER: Duration = Duration::from_secs(10);

/// How long the clean-up waits to learn what stands at a gone account's folder, with
/// `changing` and every registration held: a mount there that no longer answers keeps it no
/// longer. What is not learned in time waits for the next start.
const FOLDER_ANSWER: Duration = Duration::from_secs(10);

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
        // The folders `config.toml` records, which a gone account's folder may be now.
        let folders: Vec<PathBuf> = config.accounts.iter().filter_map(|account| account.root.as_ref().map(|root| root.path.clone())).collect();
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

    /// What is left of `slot`'s account once it has no token: its folder is seen to as its
    /// record there says ([`decide_folder`]), then its directory is removed, which holds what
    /// nothing reads any more. Anything not done keeps the directory, as the record by which the
    /// next start tries again. No folder is registered meanwhile: the folders of the accounts
    /// there are — those the daemon runs, and `in_config`, those `config.toml` has — are what
    /// a gone account's folder may be now. Version 1's item has neither.
    async fn remove_what_is_left(&self, slot: &Slot, in_config: &[PathBuf]) {
        let Slot::Account(id) = slot else { return };
        let Some(paths) = self.paths.account(id) else { return };
        let record = folder_record::read(&paths.folder_record);
        let held = self.registry.hold_registrations().await;
        let mut folders = held.folders.clone();
        folders.extend_from_slice(in_config);
        // The folder is compared with the others as they resolve: a path spelled another way
        // may name one of them.
        let (resolved, at_path, folders) = match &record {
            Ok(Some(record)) => look_at(record, folders).await,
            Ok(None) => (None, AtPath::NotIt, folders),
            Err(e) => {
                tracing::warn!("{e}");
                (None, AtPath::Unreadable, folders)
            }
        };
        let recorded = match (&record, &resolved) {
            (Ok(Some(_)), Some(resolved)) => Recorded::Folder(resolved),
            (Ok(None), _) => Recorded::Nothing,
            _ => Recorded::Unreadable,
        };
        let left = format!("the folder of the account {id}, which config.toml no longer has");
        let done = match (decide_folder(recorded, at_path, &folders), record.as_ref().ok().and_then(Option::as_ref)) {
            (FolderCleanup::GiveBack { baloo }, Some(record)) => {
                let path = record.path.clone();
                let given_back = tokio::task::spawn_blocking(move || crate::mount::give_back_folder(&path)).await.unwrap_or(false);
                let searched = self.include_in_baloo(record, baloo).await;
                if given_back && searched {
                    tracing::info!("gave {} back, {left}", record.path.display());
                } else if !given_back {
                    tracing::warn!("cannot give {} back, {left}: a mode cannot be set, or a mount lies over it", record.path.display());
                }
                given_back && searched
            }
            (FolderCleanup::Elsewhere { baloo }, Some(record)) => {
                tracing::info!("{} is not {left} any more; its modes are not touched", record.path.display());
                self.include_in_baloo(record, baloo).await
            }
            (FolderCleanup::InUse, Some(record)) => {
                tracing::info!("{}, {left}, is another account's now; it is not touched", record.path.display());
                true
            }
            (FolderCleanup::Unreachable, _) => false,
            _ => true,
        };
        drop(held);
        if !done {
            tracing::warn!("{} stays, and the next start sees to {left} again", paths.dir.display());
            return;
        }
        if remove_account_dir(&paths.dir) {
            tracing::info!("removed {}, the directory of the account {id}, which config.toml no longer has", paths.dir.display());
        }
    }

    /// Takes Baloo's exclusion of `record`'s folder off where this daemon added it (`baloo`);
    /// whether that is settled.
    async fn include_in_baloo(&self, record: &RootConfig, baloo: bool) -> bool {
        if !baloo || (self.options.baloo)().include_again(&record.path).await {
            return true;
        }
        tracing::warn!("Baloo does not answer whether it may index {} again", record.path.display());
        false
    }
}

/// What stands at the path of `record`'s folder, once a stale mount is taken off it — a daemon
/// that died may have left one on a folder `config.toml` no longer records, which the tidy step
/// does not see — with `record` and `folders` as they resolve: a path through a symbolic link
/// or `..` is the path it leads to, and a folder that is the same directory as `record`'s is
/// its path. In [`FOLDER_ANSWER`] at most: what is not learned by then is
/// [`AtPath::Unreadable`], with no record to compare.
async fn look_at(record: &RootConfig, folders: Vec<PathBuf>) -> (Option<RootConfig>, AtPath, Vec<PathBuf>) {
    let (unresolved, shown) = (folders.clone(), record.path.display().to_string());
    let record = record.clone();
    let looked = tokio::task::spawn_blocking(move || {
        crate::mount::unmount_stale_mount(&record.path);
        let at_path = match crate::folder::root::is_recorded_folder(&record.path, &record.id) {
            Ok(true) => AtPath::TheFolder,
            Ok(false) => AtPath::NotIt,
            Err(e) => {
                tracing::warn!("cannot tell what is at {}: {e}", record.path.display());
                AtPath::Unreadable
            }
        };
        let resolve = |path: &PathBuf| std::fs::canonicalize(path).unwrap_or_else(|_| path.clone());
        let identity = |path: &PathBuf| std::fs::metadata(path).ok().map(|metadata| (metadata.dev(), metadata.ino()));
        let path = resolve(&record.path);
        let here = identity(&record.path);
        let folders = folders.iter().map(|folder| if here.is_some() && identity(folder) == here { path.clone() } else { resolve(folder) }).collect();
        (Some(RootConfig { path, ..record }), at_path, folders)
    });
    match tokio::time::timeout(FOLDER_ANSWER, looked).await {
        Ok(Ok(looked)) => looked,
        Ok(Err(_)) => (None, AtPath::Unreadable, unresolved),
        Err(_) => {
            tracing::warn!("what is at {shown} did not answer in time");
            (None, AtPath::Unreadable, unresolved)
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
