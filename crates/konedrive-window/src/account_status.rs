//! What the window and the tray say of one account, decided from its record and the time:
//! [`AccountStatus`]. The daemon decides the state and its reason (`Folder.Overall`); the reason
//! chooses the words here, and nothing is worked out from the other properties.

use konedrive_dbus::overall::State;

use crate::account_record::{AccountRecord, READ_ONLY};
use crate::time_text;

/// What the head of Status offers to do.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Action {
    /// Nothing: the folder syncs, or waits by itself.
    #[default]
    None,
    /// The service is not running: start it.
    StartService,
    /// A sign-in waits in the browser: it can be given up.
    CancelSignIn,
    /// Signed out: sign in again.
    SignIn,
    /// No folder yet: choose where the OneDrive appears.
    ChooseFolder,
    /// The folder's syncing stopped on an error: a Refresh brings it up again.
    TryAgain,
    /// Paused by the user: resume.
    Resume,
    /// Holding back by itself: sync anyway.
    SyncAnyway,
}

/// What is said of one account now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AccountStatus {
    pub state: State,
    /// The tray's line.
    pub text: String,
    /// Why the account needs attention, where the line does not say it.
    pub attention: String,
    /// The head of Status: its headline, the sentence under it and its button.
    pub headline: String,
    pub detail: String,
    pub action: Action,
    /// The trouble that does not stop the folder, under the head.
    pub trouble_line: String,
    /// What Issues lists, in one line.
    pub issues_line: String,
    /// The check of the folder on disk while it runs.
    pub scan_line: String,
    /// The words say how long ago: they change with the clock.
    pub ages: bool,
}

/// The Fluent icon of a state, in the window.
pub fn icon(state: State) -> &'static str {
    match state {
        State::Ok => "cloud_checkmark",
        State::Syncing => "arrow_sync",
        State::Warning => "cloud_error",
        State::Paused => "pause",
        State::Offline => "cloud_off",
    }
}

/// "40 s", "2 min", "1 h": how long something takes.
fn duration_text(seconds: u32) -> String {
    match seconds {
        0..=59 => format!("{seconds} s"),
        60..=3_599 => format!("{} min", seconds / 60),
        _ => format!("{} h", seconds / 3_600),
    }
}

/// A sentence of the daemon's, which starts in lower case, as a sentence of its own.
fn sentence(text: &str) -> String {
    let mut chars = text.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => String::new(),
    }
}

/// Why the account holds back by itself (`Folder.HeldBack`), in words.
pub fn held_back_text(reason: &str) -> &'static str {
    match reason {
        "metered" => "Paused: metered connection",
        "on-battery" => "Paused: on battery",
        "power-saver" => "Paused: power-saver mode",
        _ => "Paused by itself",
    }
}

/// `one` for 1, else `many` with the count in place of `%1`.
pub fn plural(count: u64, one: &str, many: &str) -> String {
    if count == 1 {
        one.to_owned()
    } else {
        many.replace("%1", &count.to_string())
    }
}

/// "what · when".
fn joined(first: &str, second: &str) -> String {
    format!("{first} · {second}")
}

impl AccountStatus {
    /// What is said of `record` at `now` (unix seconds).
    pub fn of(record: &AccountRecord, now: i64) -> Self {
        let folder = &record.folder;
        let queue = &record.queue;
        let mut status = Self {
            state: State::parse(&folder.overall_state).unwrap_or(State::Offline),
            text: String::new(),
            attention: String::new(),
            headline: String::new(),
            detail: String::new(),
            action: Action::None,
            trouble_line: String::new(),
            issues_line: String::new(),
            scan_line: String::new(),
            ages: false,
        };
        let downloads = record.transfers.downloads.len() as u64;
        let uploads = record.transfers.uploads.len() as u64;
        let pending = u64::from(queue.pending_count);
        // While the notification socket is up, changes arrive as they happen: "live" says more
        // than when the last poll ran, and nothing on the line ages.
        let live = folder.live_changes == "connected";
        let (checked_text, freshness) = if live {
            ("live".to_owned(), "Changes from OneDrive arrive as they happen".to_owned())
        } else if folder.last_checked > 0 {
            let ago = time_text::ago(folder.last_checked, now);
            (format!("checked {ago}"), format!("Checked {ago}"))
        } else {
            (String::new(), String::new())
        };
        let trouble = sentence(&folder.trouble);
        let reason = folder.overall_reason.as_str();

        if !record.available() {
            // The one state that is the window's to say: no daemon can say it is not running.
            status.state = State::Offline;
            status.headline = "The KOneDrive service is not running".to_owned();
            status.text = status.headline.clone();
            status.detail = "Until it runs, the folder shows only the files already downloaded, and nothing syncs.".to_owned();
            status.action = Action::StartService;
        } else if reason == "signing-in" {
            status.headline = "Signing in…".to_owned();
            status.text = status.headline.clone();
            status.detail = "Finish signing in in your browser.".to_owned();
            status.action = Action::CancelSignIn;
        } else if reason == "signed-out" {
            status.headline = "Signed out of OneDrive".to_owned();
            status.text = status.headline.clone();
            status.detail = "Sign in again to go on syncing. The files already on this device stay.".to_owned();
            status.action = Action::SignIn;
        } else if reason == "no-folder" {
            status.headline = "No OneDrive folder yet".to_owned();
            status.text = status.headline.clone();
            status.detail =
                "Choose an empty folder: your OneDrive shows up in it, and files download when you open them.".to_owned();
            status.action = Action::ChooseFolder;
        } else if reason == "starting" {
            status.headline = "Starting…".to_owned();
            status.text = status.headline.clone();
        } else if reason == "stopped" {
            // Folder.Trouble is then everything the folder stopped on, shown as it is.
            status.text = if folder.trouble.is_empty() { "Syncing has stopped".to_owned() } else { folder.trouble.clone() };
            status.headline = "Syncing stopped".to_owned();
            status.detail = trouble.clone();
            status.action = Action::TryAgain;
        } else {
            let listing = reason == "listing";
            let throttled = reason == "throttled";
            let held_back = folder.held_back.as_str();
            // What the folder is doing: the head's, with no count; the tray's line counts what
            // moves, since nothing else there does.
            let (doing, counted) = if folder.paused {
                let paused = if folder.paused_until > 0 {
                    format!("Paused until {}", time_text::text(folder.paused_until, now))
                } else {
                    "Paused until you resume".to_owned()
                };
                (paused.clone(), paused)
            } else if !held_back.is_empty() {
                (held_back_text(held_back).to_owned(), held_back_text(held_back).to_owned())
            } else if downloads + uploads > 0 {
                ("Syncing".to_owned(), plural(downloads + uploads, "Syncing 1 file", "Syncing %1 files"))
            } else if pending > 0 {
                (
                    "Changes will upload shortly".to_owned(),
                    plural(pending, "1 change will upload shortly", "%1 changes will upload shortly"),
                )
            } else {
                ("Up to date".to_owned(), "Up to date".to_owned())
            };
            let doing_checked = if checked_text.is_empty() { doing.clone() } else { joined(&doing, &checked_text) };
            let counted_checked = if checked_text.is_empty() { counted.clone() } else { joined(&counted, &checked_text) };
            let retry_after = record.transfers.retry_after;

            // The tray's line: the trouble that does not stop the folder first, whatever the
            // reason is.
            status.text = if throttled {
                if retry_after > 0 {
                    format!("OneDrive asked to wait: {} left", duration_text(retry_after))
                } else {
                    "OneDrive asked to wait".to_owned()
                }
            } else if listing {
                format!("Getting your OneDrive ready: {} items so far", folder.items_listed)
            } else if !trouble.is_empty() {
                if checked_text.is_empty() {
                    trouble.clone()
                } else {
                    joined(&trouble, &checked_text)
                }
            } else {
                counted_checked
            };
            if !listing && !throttled && !checked_text.is_empty() {
                status.ages = !live;
            }

            // The head of Status, by the reason.
            let needs_attention = ["conflicts", "quota-full", "too-big", "blocked", "not-updated", "trouble"].contains(&reason);
            if throttled {
                status.headline = "OneDrive asked to wait".to_owned();
                status.detail = if retry_after > 0 { format!("{} left", duration_text(retry_after)) } else { String::new() };
            } else if listing {
                status.headline = "Getting your OneDrive ready".to_owned();
                status.detail = plural(folder.items_listed, "1 item so far", "%1 items so far");
            } else if reason == "unreachable" {
                status.headline = "Can't reach OneDrive".to_owned();
                status.detail = if trouble.is_empty() { freshness.clone() } else { trouble.clone() };
            } else if needs_attention {
                // What needs the user is the line under the head; the button is what ends a
                // pause, which the folder may be in too.
                status.headline = "Needs your attention".to_owned();
                status.detail = doing_checked;
                if folder.paused {
                    status.action = Action::Resume;
                } else if !held_back.is_empty() {
                    status.action = Action::SyncAnyway;
                }
            } else if folder.paused {
                status.headline = doing;
                status.detail = "Nothing syncs in the background. Files still download when you open them, and changes made \
                                 here wait."
                    .to_owned();
                status.action = Action::Resume;
            } else if !held_back.is_empty() {
                status.headline = doing;
                status.detail =
                    "Nothing syncs in the background, as set in Settings. Files still download when you open them.".to_owned();
                status.action = Action::SyncAnyway;
            } else {
                status.headline = doing;
                status.detail = freshness;
            }
            // Unreachable says its trouble under the headline already.
            if reason != "unreachable" {
                status.trouble_line = trouble;
            }
            // Changes made here are not uploaded: the account is read-only, or two-way with a
            // folder that runs read-only for now.
            let read_only = if record.account.mode == READ_ONLY {
                "Read-only"
            } else if !folder.writable {
                "Read-only for now"
            } else {
                ""
            };
            if !read_only.is_empty() {
                status.detail = if status.detail.is_empty() { read_only.to_owned() } else { joined(read_only, &status.detail) };
            }

            // Why the account needs attention, where the line does not say it.
            status.attention = match reason {
                "conflicts" => plural(
                    u64::from(record.conflict_count),
                    "Kept both versions of 1 file changed here and in OneDrive",
                    "Kept both versions of %1 files changed here and in OneDrive",
                ),
                "quota-full" => plural(
                    u64::from(queue.space_waiting_count),
                    "OneDrive is full: 1 file waits for space",
                    "OneDrive is full: %1 files wait for space",
                ),
                "too-big" => plural(
                    u64::from(queue.too_big_count),
                    "1 file is too big for the space left in OneDrive",
                    "%1 files are too big for the space left in OneDrive",
                ),
                "blocked" => plural(u64::from(queue.blocked_count), "1 change can't upload", "%1 changes can't upload"),
                "not-updated" => folder.not_updated.clone(),
                _ => String::new(),
            };
        }

        // What Issues lists that needs the user, for a folder there is.
        if record.available() && !folder.path.is_empty() {
            let mut issues = Vec::new();
            if queue.quota_full {
                issues.push(plural(
                    u64::from(queue.space_waiting_count),
                    "OneDrive is full: 1 file waits for space",
                    "OneDrive is full: %1 files wait for space",
                ));
            }
            if queue.too_big_count > 0 {
                issues.push(plural(
                    u64::from(queue.too_big_count),
                    "1 file is too big for the space left in OneDrive",
                    "%1 files are too big for the space left in OneDrive",
                ));
            }
            if queue.blocked_count > 0 {
                issues.push(plural(u64::from(queue.blocked_count), "1 change can't upload", "%1 changes can't upload"));
            }
            if record.conflict_count > 0 {
                issues.push(plural(u64::from(record.conflict_count), "Kept both versions of 1 file", "Kept both versions of %1 files"));
            }
            status.issues_line = issues.join(" · ");
        }

        // The check of the folder on disk at the start of its sync, while it runs.
        if record.scan.state == "running" {
            let why = if record.scan.reason == "start" { "as syncing started".to_owned() } else { record.scan.reason.clone() };
            status.scan_line = format!("Checking local files — started {}, {why}", time_text::ago(record.scan.started, now));
            status.ages = true;
        }
        status
    }
}

#[cfg(test)]
mod tests;
