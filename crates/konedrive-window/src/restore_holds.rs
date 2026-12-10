//! Restore holds on Issues. A review belongs to one account and one request; only
//! the revision in that review can be approved.

use std::time::{Duration, Instant};

use konedrive_dbus::rows::{RestoreHold, RestoreReview};

use crate::account_connection::AccountCall;
use crate::account_record::Effects;

const RELOAD: Duration = Duration::from_secs(5);

#[derive(Debug, Clone, PartialEq)]
pub enum Recovery {
    Clear,
    UseLive,
    Replace(usize),
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct RestoreHolds {
    pub rows: Vec<RestoreHold>,
    pub review: Option<RestoreReview>,
    pub selected: String,
    pub message: String,
    pub failed: bool,
    pub busy: bool,
    request: u64,
    reload_at: Option<Instant>,
}

impl RestoreHolds {
    pub fn load(&mut self, now: Instant) -> Effects {
        if self.reload_at.is_some_and(|at| now < at) {
            return Effects::none();
        }
        self.reload_at = Some(now + RELOAD);
        Effects::call(AccountCall::RestoreHolds)
    }

    pub fn close(&mut self) {
        self.request += 1;
        self.selected.clear();
        self.review = None;
    }

    pub fn reset(&mut self) {
        self.close();
        self.rows.clear();
        self.message.clear();
        self.failed = false;
        self.busy = false;
        self.reload_at = None;
    }

    pub fn read(&mut self, id: &str) -> Effects {
        if self.busy || !self.rows.iter().any(|row| row.id == id) {
            return Effects::none();
        }
        self.close();
        self.message.clear();
        self.failed = false;
        self.selected = id.to_owned();
        Effects::call(AccountCall::ReviewRestoreHold { id: id.to_owned(), request: self.request })
    }

    pub fn reviewed(&mut self, request: u64, result: Result<RestoreReview, String>) {
        if request == self.request {
            match result {
                Ok(review) => self.review = Some(review),
                Err(error) => {
                    self.close();
                    self.message = error;
                    self.failed = true;
                }
            }
        }
    }

    pub fn recover(&mut self, action: Recovery, read_write: bool) -> Effects {
        let Some(review) = self.review.as_ref() else { return Effects::none() };
        let id = self.selected.clone();
        let etag = review.etag.clone();
        let removing = review.removing;
        let mismatch = review.kind == "mismatch" && !etag.is_empty();
        let call = match action {
            Recovery::Clear if matches!(review.kind.as_str(), "unconfirmed" | "confirmed" | "listing" | "removed") => {
                AccountCall::ClearRestoreHold { id, etag, removing }
            }
            Recovery::UseLive if mismatch => AccountCall::UseLiveRestoreCopy { id, etag, removing },
            Recovery::Replace(index) if mismatch && !removing && read_write => {
                let Some(version) = review.versions.get(index) else { return Effects::none() };
                AccountCall::RestoreHeldVersion { id, etag, version: version.id.clone() }
            }
            _ => return Effects::none(),
        };
        self.close();
        self.busy = true;
        self.message = "Resolving the restore hold…".to_owned();
        self.failed = false;
        Effects::call(call)
    }

    pub fn recovered(&mut self, result: Result<(), String>) {
        self.busy = false;
        self.failed = result.is_err();
        self.message = result.err().unwrap_or_else(|| "Sync will check OneDrive again before releasing the file.".to_owned());
        self.reload_at = None;
    }
}

#[cfg(test)]
mod tests;
