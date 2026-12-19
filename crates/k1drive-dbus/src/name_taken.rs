//! What holds a name that cannot be given here: [`NameTaken`], the detail of `ActivityLog`'s
//! `name-taken-in-onedrive` event.
//!
//! The daemon decides it as it refuses the make or the rename (`k1drived`'s
//! `mount::item_write_operations`) and sends it as its **code**: the reason the folder does not
//! show the item under that name, as `Folder.Skipped()` spells it, or `onenote`; in a folder shared
//! with the account behind a key, `in-shared-folder: <reason>`. A client shows the words
//! `k1drive-text` has for it.

use std::fmt;

/// The item the cloud has under a name asked for here, which the folder does not show under it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NameTaken {
    /// The name is asked for in the account's own files.
    ByItem { reason: String },
    /// It is asked for in a folder shared with the account, and the item is the owner's.
    ByOwnersItem { reason: String },
}

const IN_SHARED_FOLDER: &str = "in-shared-folder: ";

impl NameTaken {
    /// What `code` spells ([`fmt::Display`]).
    pub fn parse(code: &str) -> Self {
        match code.strip_prefix(IN_SHARED_FOLDER) {
            Some(reason) => Self::ByOwnersItem { reason: reason.to_owned() },
            None => Self::ByItem { reason: code.to_owned() },
        }
    }
}

/// The code as it is sent.
impl fmt::Display for NameTaken {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::ByItem { reason } => f.write_str(reason),
            Self::ByOwnersItem { reason } => write!(f, "{IN_SHARED_FOLDER}{reason}"),
        }
    }
}

#[cfg(test)]
mod tests;
