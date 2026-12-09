//! The start's clean-up of the wallet: the refresh tokens no account owns any more are
//! deleted, while the wallet is open (`docs/design/accounts.md` §4.4). Which they are is
//! [`unowned_slots`]'s decision; this asks `config.toml`, the disk and the wallet around it.

use std::collections::BTreeSet;
use std::time::Duration;

use super::AccountManager;
use crate::account::secret::{SecretError, Slot};
use crate::account::unowned_token::{unowned_slots, Version1Owner};
use crate::config::AccountId;

/// How long the manager waits for each answer of the wallet it asks with `changing` held,
/// where an answer needs no unlock: the changes of the accounts wait meanwhile. One that does
/// not come ends the clean-up until the next start.
pub(super) const WALLET_ANSWER: Duration = Duration::from_secs(10);

impl AccountManager {
    /// Deletes every refresh token no account owns any more ([`unowned_slots`]), under
    /// `changing`, so that no account is added or removed meanwhile. Nothing is touched while
    /// `config.toml` is missing, cannot be read or is poisoned.
    ///
    /// The wallet is never unlocked for it: whether an item is there is asked without an
    /// unlock, and a locked wallet keeps the token until the next start. The directory
    /// `accounts/<id>/` stays: it holds the store of an account that may have been taken out
    /// of `config.toml` by mistake.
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
            match tokio::time::timeout(WALLET_ANSWER, wallet.exists(&slot)).await {
                Ok(Ok(false)) => continue,
                Ok(Ok(true)) => {}
                Ok(Err(e)) => {
                    tracing::warn!("cannot ask the wallet for {token}, which no account owns: {e}; it is asked again at the next start");
                    return;
                }
                Err(_) => {
                    tracing::warn!("the wallet did not say whether it has {token}, which no account owns; it is asked again at the next start");
                    return;
                }
            }
            match tokio::time::timeout(WALLET_ANSWER, wallet.delete_while_open(&slot)).await {
                Ok(Ok(())) => tracing::info!("deleted {token}, which no account in config.toml owns"),
                Ok(Err(SecretError::Locked)) => {
                    tracing::info!(
                        "{token} is owned by no account, and the wallet is locked or would ask before deleting it; it is deleted \
                         at a start that finds the wallet open"
                    );
                    return;
                }
                Ok(Err(e)) => tracing::warn!("cannot delete {token}, which no account owns: {e}; it is tried again at the next start"),
                Err(_) => {
                    tracing::warn!("the wallet did not delete {token}, which no account owns, in time; it is tried again at the next start");
                    return;
                }
            }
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
