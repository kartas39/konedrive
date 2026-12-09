//! Which refresh tokens in the wallet no account owns any more (`docs/design/accounts.md`
//! §4.4): what an adding that failed after storing its token left there, and the token of an
//! account taken out of `config.toml` by hand. Nothing here asks the wallet or the disk; the
//! daemon's start deletes what this finds (`daemon::manager::unowned_tokens`).
//!
//! The wallet is the user's, and another configuration's daemon may keep its accounts' tokens
//! in it too (the trial of `tests/fuse-probe/try-on-host.sh` beside the installed one), so a
//! token is looked for only where this configuration records having made it: account `<id>`'s
//! where `accounts/<id>/` is in its state directory, version 1's where its `config.toml` was
//! migrated from version 1 (`config.toml.v1`).

use std::collections::BTreeSet;

use crate::account::secret::Slot;
use crate::config::AccountId;

/// Whose version 1's item is, by what this configuration records.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Version1Owner {
    /// This `config.toml` was never migrated from version 1 (there is no `config.toml.v1`):
    /// the item, if there is one, is another configuration's.
    OtherConfiguration,
    /// An account's `legacy_token` is set: the item moves into that account at its first load.
    MigratedAccount,
    /// This `config.toml` was migrated, and no account waits for the item any more.
    Nobody,
}

/// The wallet's items no account owns: account `<id>`'s for each of `directories` — the ids of
/// the `accounts/<id>/` this configuration has — that is not one of `accounts`, the accounts
/// `config.toml` has and those the daemon runs; and version 1's when `version_1` says it is
/// nobody's. In the order of `directories`, version 1's last.
pub(crate) fn unowned_slots(directories: &[AccountId], accounts: &BTreeSet<AccountId>, version_1: Version1Owner) -> Vec<Slot> {
    let mut unowned: Vec<Slot> = directories.iter().filter(|id| !accounts.contains(*id)).cloned().map(Slot::Account).collect();
    if version_1 == Version1Owner::Nobody {
        unowned.push(Slot::V1);
    }
    unowned
}

#[cfg(test)]
mod tests;
