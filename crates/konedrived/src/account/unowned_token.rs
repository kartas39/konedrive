//! Which refresh tokens in the wallet no account owns any more, and what is done with each
//! (`docs/design/accounts.md` §4.4): what an adding that failed after storing its token left
//! there, and the token of an account taken out of `config.toml` by hand, each with the
//! account's folder and directory. Nothing here asks the wallet or the disk; the daemon's start
//! does what this decides (`daemon::manager::unowned_tokens`).
//!
//! The wallet is the user's, and another configuration's daemon may keep its accounts' tokens
//! in it too (the trial of `tests/fuse-probe/try-on-host.sh` beside the installed one), so a
//! token is looked for only where this configuration records having made it: account `<id>`'s
//! where `accounts/<id>/` is in its state directory, version 1's where its `config.toml` was
//! migrated from version 1 (`config.toml.v1`).

use std::collections::BTreeSet;
use std::path::PathBuf;

use crate::account::secret::Slot;
use crate::config::{AccountId, RootConfig};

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

/// What the wallet says of an item no account owns, asked without unlocking it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ItemPresence {
    Present,
    Absent,
    /// The wallet gave no answer, or an error.
    Unknown,
}

/// What the start does with an item no account owns.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Cleanup {
    /// The token is deleted while the wallet is open; then an account's folder is seen to
    /// ([`decide_folder`]) and its directory goes. A token the wallet keeps keeps the
    /// directory too: it is the record by which the next start finds the token.
    DeleteToken,
    /// No token is left of the account: its folder is seen to, and its directory goes.
    RemoveDirectory,
    /// No token is left of version 1, which has no directory.
    Nothing,
    /// The wallet did not say: everything stays for the next start.
    Wait,
}

/// What is done with `slot`'s item, which no account owns, when the wallet says `item` of it.
pub(crate) fn decide(slot: &Slot, item: ItemPresence) -> Cleanup {
    match (item, slot) {
        (ItemPresence::Present, _) => Cleanup::DeleteToken,
        (ItemPresence::Absent, Slot::Account(_)) => Cleanup::RemoveDirectory,
        (ItemPresence::Absent, Slot::V1) => Cleanup::Nothing,
        (ItemPresence::Unknown, _) => Cleanup::Wait,
    }
}

/// What is done with the folder of an account gone from `config.toml`, once no token of it is
/// left and before its directory goes: what a Forget of it would have done, as far as the
/// account's own record of its folder tells (`crate::config::folder_record`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FolderCleanup {
    /// The directory records no folder: the account had none, or went before its folder was
    /// recorded there. Nothing is known to give back; the directory goes.
    Unknown,
    /// The folder is, holds or lies in one an account `config.toml` has: that account's now, and
    /// not touched. The directory goes.
    InUse,
    /// Nothing is at its path any more: nothing to give back. The directory goes.
    Gone,
    /// Given back as a Forget leaves it: a stale mount taken off, the write bits given back, and
    /// Baloo's exclusion taken off where this daemon added it (`baloo`). The directory goes only
    /// once all of it is done; until then it is the record by which the next start tries again.
    GiveBack { baloo: bool },
}

/// What is done with the folder `record` names, the record of an account gone from
/// `config.toml`: `there` says whether anything is at its path, and `folders` are the folders of
/// the accounts `config.toml` has and of those the daemon runs.
pub(crate) fn decide_folder(record: Option<&RootConfig>, there: bool, folders: &[PathBuf]) -> FolderCleanup {
    let Some(record) = record else { return FolderCleanup::Unknown };
    if folders.iter().any(|folder| folder.starts_with(&record.path) || record.path.starts_with(folder)) {
        return FolderCleanup::InUse;
    }
    if !there {
        return FolderCleanup::Gone;
    }
    FolderCleanup::GiveBack { baloo: record.baloo_excluded }
}

#[cfg(test)]
mod tests;
