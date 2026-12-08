//! Whether a folder picked can be an account's folder: [`check`], and why not in the window's
//! words ([`refusal`]).

use std::path::Path;

use crate::folder_text;

/// What a folder picked is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FolderCheck {
    /// Not there yet, or an empty directory: it can be the account's folder.
    Free,
    /// Something is in it, or it is a file or a link, not a directory.
    NotEmpty,
    /// It is another account's folder.
    AnotherAccountsFolder,
    /// It is inside another account's folder.
    InsideAnotherAccountsFolder,
}

/// `path` without `.`, `..`, doubled and trailing slashes, as Qt's `QDir::cleanPath` writes it.
pub fn clean(path: &str) -> String {
    let absolute = path.starts_with('/');
    let mut parts: Vec<&str> = Vec::new();
    for part in path.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                if parts.last().is_some_and(|last| *last != "..") {
                    parts.pop();
                } else if !absolute {
                    parts.push("..");
                }
            }
            part => parts.push(part),
        }
    }
    let joined = parts.join("/");
    match (absolute, joined.is_empty()) {
        (true, _) => format!("/{joined}"),
        (false, true) => ".".to_owned(),
        (false, false) => joined,
    }
}

/// What `path` is, against the folders other accounts have (`taken`).
pub fn check(path: &str, taken: &[String]) -> FolderCheck {
    let folder = clean(path);
    for other in taken {
        let other = clean(other);
        if folder == other {
            return FolderCheck::AnotherAccountsFolder;
        }
        if folder.starts_with(&format!("{}/", other.trim_end_matches('/'))) {
            return FolderCheck::InsideAnotherAccountsFolder;
        }
    }
    let path = Path::new(&folder);
    let Ok(metadata) = path.symlink_metadata() else { return FolderCheck::Free };
    if !metadata.is_dir() {
        return FolderCheck::NotEmpty;
    }
    match path.read_dir().map(|mut entries| entries.next().is_none()) {
        Ok(true) => FolderCheck::Free,
        _ => FolderCheck::NotEmpty,
    }
}

/// Why `path` cannot be an account's folder; empty for a folder that can.
pub fn refusal(check: FolderCheck, path: &str, home: &str) -> String {
    let folder = folder_text::text(path, home);
    match check {
        FolderCheck::Free => String::new(),
        FolderCheck::NotEmpty => format!("{folder} is not an empty folder. Choose an empty folder for your OneDrive."),
        FolderCheck::AnotherAccountsFolder => format!("{folder} is already the folder of another OneDrive. Choose another folder."),
        FolderCheck::InsideAnotherAccountsFolder => {
            format!("{folder} is inside the folder of another OneDrive. Choose a folder outside it.")
        }
    }
}

#[cfg(test)]
mod tests;
