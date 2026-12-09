//! The start's clean-up of the wallet: the refresh tokens no account owns any more are
//! deleted while the wallet is open, and then the directories of their accounts
//! (`docs/design/accounts.md` §4.4). Which they are, and what is done with each, is
//! [`unowned_slots`]'s and [`decide`]'s decision; this asks `config.toml`, the disk and the
//! wallet around it.

use std::collections::BTreeSet;
use std::time::Duration;

use super::{remove_account_dir, AccountManager};
use crate::account::secret::{SecretError, Slot};
use crate::account::unowned_token::{decide, unowned_slots, Cleanup, ItemPresence, Version1Owner};
use crate::config::AccountId;

/// How long the manager waits for each answer of the wallet it asks with `changing` held,
/// where an answer needs no unlock: the changes of the accounts wait meanwhile. One that does
/// not come ends the clean-up until the next start.
pub(super) const WALLET_ANSWER: Duration = Duration::from_secs(10);

impl AccountManager {
    /// Deletes every refresh token no account owns any more ([`unowned_slots`]), then its
    /// account's directory, as `Accounts.Remove` would have: under `changing`, so that no
    /// account is added or removed meanwhile. Nothing is touched while `config.toml` is
    /// missing, cannot be read or is poisoned.
    ///
    /// The wallet is never unlocked for it, and shows no prompt: whether an item is there is
    /// asked without an unlock, and a token a locked wallet keeps keeps its directory too, as
    /// the record by which the next start finds it.
    pub async fn remove_unowned_tokens(&self) {
        let _changing = self.changing.lock().await;
        let Some(config) = self.config.current() else { return };
        let mut accounts: BTreeSet<AccountId> = config.accounts.iter().map(|account| account.id.clone()).collect();
        accounts.extend(self.accounts().iter().map(|account| account.id.clone()));
        let version_1 = if !crate::config::migrate::v1_copy(&self.paths.config_file).exists() {
            Version1Owner::OtherConfiguration
        } else if config.accounts.iter().any(|account| account.legacy_token) {
            Version1Owner::MigratedAccount
        } else {
            Version1Owner::Nobody
        };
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
                Cleanup::RemoveDirectory => self.remove_unowned_directory(&slot),
                Cleanup::DeleteToken => match tokio::time::timeout(WALLET_ANSWER, wallet.delete_while_open(&slot)).await {
                    Ok(Ok(())) => {
                        tracing::info!("deleted {token}, which no account in config.toml owns");
                        self.remove_unowned_directory(&slot);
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

    /// Removes the directory of `slot`'s account, which no longer has a token: it was the
    /// record of one, and holds what nothing reads any more. Version 1's item has none.
    fn remove_unowned_directory(&self, slot: &Slot) {
        let Slot::Account(id) = slot else { return };
        let Some(paths) = self.paths.account(id) else { return };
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
