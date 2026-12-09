//! The window around the pages: which page shows ([`shows`], [`resolve`]), its title, the
//! sidebar's switcher and the texts of the dialogs.

use slint::Color;

use crate::account_connection::UnsentPurpose;
use crate::account_list::AccountList;
use crate::account_record::AccountRecord;
use crate::account_status::{icon, plural, AccountStatus};
use crate::{data_size, AccountEntry};

pub const SIGN_IN: &str = "signIn";
pub const STATUS: &str = "status";
pub const ISSUES: &str = "issues";
pub const ONEDRIVE_SETTINGS: &str = "oneDriveSettings";
pub const SETTINGS: &str = "settings";

/// The dialog that asks how a OneDrive being added syncs, before its sign-in.
pub const MODE_CHOICE: &str = "modeChoice";
/// The dialog that adds a OneDrive with an app registration of the user's own.
pub const OWN_APPLICATION: &str = "ownApplication";
/// The dialog that changes the app registration of the account shown.
pub const APP_REGISTRATION: &str = "appRegistration";
/// The window's own dialog where an account's folder is typed, when the desktop has no dialog
/// to pick it with; for Use Another Folder, the second.
pub const TYPED_FOLDER: &str = "typedFolder";
pub const TYPED_ANOTHER_FOLDER: &str = "typedAnotherFolder";

/// What there is to show: the service, an account chosen, a folder of it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Presence {
    pub has_service: bool,
    pub has_account: bool,
    pub has_folder: bool,
}

impl Presence {
    pub fn of(list: &AccountList) -> Self {
        let current = list.current();
        Self {
            has_service: list.service_available,
            has_account: current.is_some(),
            has_folder: current.is_some_and(|record| !record.folder.path.is_empty()),
        }
    }
}

/// Whether the page `name` has something to show: with no account, adding one; with no
/// service, Status; with no folder, Status and OneDrive Settings.
pub fn shows(name: &str, presence: Presence) -> bool {
    match name {
        SIGN_IN => presence.has_service,
        STATUS => !presence.has_service || presence.has_account,
        ISSUES => presence.has_service && presence.has_folder,
        ONEDRIVE_SETTINGS => presence.has_service && presence.has_account,
        SETTINGS => true,
        _ => false,
    }
}

/// The page shown for `name`: it, or when it has nothing to show the account's Status, or with
/// no account adding one. `None` for a name that is no page.
pub fn resolve(name: &str, presence: Presence) -> Option<&'static str> {
    let page = [SIGN_IN, STATUS, ISSUES, ONEDRIVE_SETTINGS, SETTINGS].into_iter().find(|page| *page == name)?;
    if shows(page, presence) {
        return Some(page);
    }
    Some(if presence.has_service && !presence.has_account { SIGN_IN } else { STATUS })
}

/// The title of a page; a per-account page names the account too when there are several,
/// since a narrow window hides the switcher.
pub fn title(page: &str, list: &AccountList) -> String {
    let title = match page {
        SIGN_IN => return "Add OneDrive".to_owned(),
        SETTINGS => return "Settings".to_owned(),
        STATUS => "Status",
        ISSUES => "Issues",
        _ => "OneDrive Settings",
    };
    match list.current() {
        Some(record) if list.records().len() > 1 => format!("{title} · {}", record.label()),
        _ => title.to_owned(),
    }
}

/// The colours an avatar may have.
const AVATAR_COLORS: [(u8, u8, u8); 8] = [
    (0xe9, 0x3a, 0x9a),
    (0x9b, 0x59, 0xb6),
    (0x3d, 0xae, 0xe9),
    (0x16, 0xa0, 0x85),
    (0x27, 0xae, 0x60),
    (0xf6, 0x74, 0x00),
    (0xda, 0x44, 0x53),
    (0x1d, 0x99, 0xf3),
];

/// The letters of an avatar and its colour: the first letters of the first and the last word,
/// on a colour of the name's own.
pub fn avatar(name: &str) -> (String, Color) {
    let words: Vec<&str> = name.split_whitespace().collect();
    let first = |word: &&str| word.chars().next().into_iter().flat_map(char::to_uppercase);
    let initials: String = match words.as_slice() {
        [] => String::new(),
        [only] => first(only).collect(),
        [one, .., last] => first(one).chain(first(last)).collect(),
    };
    // FNV-1a: the same name has the same colour every time.
    let hash = name.bytes().fold(0x811c_9dc5_u32, |hash, byte| (hash ^ u32::from(byte)).wrapping_mul(0x0100_0193));
    let (red, green, blue) = AVATAR_COLORS[hash as usize % AVATAR_COLORS.len()];
    (initials, Color::from_rgb_u8(red, green, blue))
}

/// The accounts of the switcher's menu, each with its state's icon.
pub fn accounts(list: &AccountList, now: i64) -> Vec<AccountEntry> {
    list.records()
        .iter()
        .map(|record| {
            let (initial, color) = avatar(record.label());
            AccountEntry {
                label: record.label().into(),
                email: record.account.email.as_str().into(),
                icon: icon(AccountStatus::of(record, now).state).into(),
                initial: initial.into(),
                color,
            }
        })
        .collect()
}

/// Unpin All's question.
pub fn unpin_question(record: &AccountRecord) -> String {
    let size = data_size::text(record.folder.pinned_bytes);
    if record.folder.pinned_count == 1 {
        format!("1 item ({size}) is no longer always kept on this device. Its files stay downloaded until you free up space.")
    } else {
        format!(
            "{} items ({size}) are no longer always kept on this device. Their files stay downloaded until you free up space.",
            record.folder.pinned_count
        )
    }
}

/// A question whose answer leaves the folder behind: first how many changes made here are not
/// uploaded, then the question.
fn unsent_first(record: &AccountRecord, question: String) -> String {
    let unsent = record.unsent.get(&UnsentPurpose::Prompt).copied().unwrap_or(0);
    if unsent == 0 {
        return question;
    }
    let first = plural(
        unsent,
        "1 change made here is not uploaded yet: it stays on this device only, as a plain file.",
        "%1 changes made here are not uploaded yet: they stay on this device only, as plain files.",
    );
    format!("{first}\n\n{question}")
}

/// The title and the text of a dialog asked about `record`.
pub fn dialog_texts(kind: &str, record: Option<&AccountRecord>, journal: &str) -> (String, String) {
    match (kind, record) {
        ("serviceLog", _) => (
            "KOneDrive Service Log".to_owned(),
            if journal.is_empty() { "Reading the log…".to_owned() } else { journal.to_owned() },
        ),
        ("freeUp", _) => (
            "Free Up Space?".to_owned(),
            "Every downloaded file in the folder that is not open right now becomes online-only again, except what is always kept \
             on this device and what waits to upload. Nothing is deleted from OneDrive; a file downloads again when you open it."
                .to_owned(),
        ),
        ("unpinAll", Some(record)) => ("Unpin All?".to_owned(), unpin_question(record)),
        (MODE_CHOICE, _) => ("Add OneDrive".to_owned(), "How should this OneDrive sync?".to_owned()),
        (OWN_APPLICATION, _) => (
            "Add OneDrive with Own Application".to_owned(),
            "Sign in with an app registration of your own in Microsoft Entra, for example one your organization made. This OneDrive \
             keeps it until you change it on its OneDrive Settings page; your other OneDrives are not affected."
                .to_owned(),
        ),
        (APP_REGISTRATION, _) => (
            "Change App Registration".to_owned(),
            "Sign in again with another app registration, to this same OneDrive: its folder, its files and its changes not yet \
             uploaded stay as they are. Leave the Application (client) ID empty to go back to KOneDrive's own."
                .to_owned(),
        ),
        (TYPED_FOLDER | TYPED_ANOTHER_FOLDER, _) => (
            crate::app::FOLDER_DIALOG_TITLE.to_owned(),
            "The desktop has no folder chooser: its FileChooser portal is missing or does not answer. Type the full path of an \
             empty folder instead."
                .to_owned(),
        ),
        ("rename", _) => {
            ("Rename".to_owned(), "The name KOneDrive shows for this OneDrive, in the sidebar, the tray and Places.".to_owned())
        }
        ("anotherFolder", Some(record)) => {
            let question = if record.folder.path.is_empty() {
                String::new()
            } else {
                format!(
                    "You choose an empty folder, and your OneDrive moves there: files download again when you open them. KOneDrive \
                     stops syncing {} and leaves the files downloaded so far, and your own, there as plain files. Until you choose \
                     a folder, nothing changes.",
                    record.folder.path
                )
            };
            ("Use Another Folder?".to_owned(), unsent_first(record, question))
        }
        ("disconnect", Some(record)) => {
            let question = if record.folder.path.is_empty() {
                "KOneDrive signs out of this account and forgets it on this device. Nothing in OneDrive is deleted.".to_owned()
            } else {
                format!(
                    "KOneDrive stops syncing {} and signs out of the account. The files downloaded so far, and your own, stay there as \
                     plain files; the rest are only in OneDrive. Nothing in OneDrive is deleted.",
                    record.folder.path
                )
            };
            (format!("Disconnect {}?", record.label()), unsent_first(record, question))
        }
        _ => (String::new(), String::new()),
    }
}

/// The foot of the sidebar's link: to KOneDrive's releases, saying when a newer one is out.
pub fn release_text(newer: &str) -> String {
    if newer.is_empty() {
        "KOneDrive on GitHub".to_owned()
    } else {
        format!("New version available: {newer}")
    }
}

#[cfg(test)]
mod tests;
