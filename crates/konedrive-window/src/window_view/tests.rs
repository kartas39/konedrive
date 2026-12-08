use zbus::zvariant::{OwnedObjectPath, Value};

use super::*;
use crate::daemon_connection::DaemonEvent;
use crate::properties::testing::of;

const FIRST: &str = "/org/konedrive/Accounts/aaaaaaaaaaaa";
const SECOND: &str = "/org/konedrive/Accounts/bbbbbbbbbbbb";

fn list(paths: &[&str]) -> AccountList {
    let mut list = AccountList::new(String::new(), "1", "c");
    let paths: Vec<OwnedObjectPath> = paths.iter().map(|path| OwnedObjectPath::try_from(*path).unwrap()).collect();
    list.apply_daemon(DaemonEvent::Fetched(Ok(of([("List", Value::from(paths))]))));
    list
}

const fn presence(has_service: bool, has_account: bool, has_folder: bool) -> Presence {
    Presence { has_service, has_account, has_folder }
}

#[test]
fn a_page_with_nothing_to_show_gives_way() {
    // No service: its Status, and Settings.
    let none = presence(false, false, false);
    assert_eq!(resolve(STATUS, none), Some(STATUS));
    assert_eq!(resolve(SIGN_IN, none), Some(STATUS));
    assert_eq!(resolve(ISSUES, none), Some(STATUS));
    assert_eq!(resolve(SETTINGS, none), Some(SETTINGS));
    // No account: adding one.
    let empty = presence(true, false, false);
    assert_eq!(resolve(STATUS, empty), Some(SIGN_IN));
    assert_eq!(resolve(ONEDRIVE_SETTINGS, empty), Some(SIGN_IN));
    // No folder: Status and OneDrive Settings, not Issues.
    let no_folder = presence(true, true, false);
    assert_eq!(resolve(ISSUES, no_folder), Some(STATUS));
    assert_eq!(resolve(ONEDRIVE_SETTINGS, no_folder), Some(ONEDRIVE_SETTINGS));
    assert_eq!(resolve(ISSUES, presence(true, true, true)), Some(ISSUES));
    assert_eq!(resolve("elsewhere", no_folder), None);
}

#[test]
fn a_page_names_the_account_when_there_are_several() {
    let one = list(&[FIRST]);
    assert_eq!(title(STATUS, &one), "Status");
    let two = list(&[FIRST, SECOND]);
    assert_eq!(title(ISSUES, &two), "Issues · aaaaaaaaaaaa");
    assert_eq!(title(SETTINGS, &two), "Settings");
    assert_eq!(title(SIGN_IN, &two), "Add OneDrive");
}

#[test]
fn an_avatar_has_the_first_letters_and_a_colour_of_its_own() {
    assert_eq!(avatar("work").0, "W");
    assert_eq!(avatar("Anna Maria Berg").0, "AB");
    assert_eq!(avatar("").0, "");
    assert_eq!(avatar("Work").1, avatar("Work").1);
}

#[test]
fn a_question_that_leaves_the_folder_says_first_what_is_not_uploaded() {
    let mut list = list(&[FIRST]);
    let record = list.record_mut(FIRST).unwrap();
    record.folder.path = "/home/u/OneDrive".into();
    record.unsent.insert(UnsentPurpose::Prompt, 1);
    let (title, text) = dialog_texts("disconnect", list.record(FIRST), "");
    assert_eq!(title, "Disconnect aaaaaaaaaaaa?");
    assert!(text.starts_with("1 change made here is not uploaded yet: it stays on this device only, as a plain file.\n\nKOneDrive stops syncing /home/u/OneDrive and signs out"));
    let record = list.record_mut(FIRST).unwrap();
    record.folder.path.clear();
    record.unsent.clear();
    let (_, text) = dialog_texts("disconnect", list.record(FIRST), "");
    assert_eq!(text, "KOneDrive signs out of this account and forgets it on this device. Nothing in OneDrive is deleted.");
    assert_eq!(dialog_texts("serviceLog", None, "").1, "Reading the log…");
}

#[test]
fn unpin_all_says_how_much_stays_downloaded() {
    let mut list = list(&[FIRST]);
    let record = list.record_mut(FIRST).unwrap();
    record.folder.pinned_count = 2;
    record.folder.pinned_bytes = 2048;
    assert_eq!(
        unpin_question(list.record(FIRST).unwrap()),
        "2 items (2.00 KiB) are no longer always kept on this device. Their files stay downloaded until you free up space."
    );
}

#[test]
fn the_release_link_says_when_a_newer_one_is_out() {
    assert_eq!(release_text(""), "KOneDrive on GitHub");
    assert_eq!(release_text("0.3.0"), "New version available: 0.3.0");
}
