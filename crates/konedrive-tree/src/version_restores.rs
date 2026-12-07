//! Version restores that have reached Graph. One small record per outstanding POST,
//! kept in the folder's metadata so stopping the poller or daemon preserves the hold.

use rusqlite::{Connection, Transaction};
use serde::{Deserialize, Serialize};

use crate::{meta, DriveId, Item, ItemReader, ListingId, LocalItemId, OneDriveItemId, OneDriveItemReference, TreeError, TreeStore};

#[derive(Serialize, Deserialize)]
struct Hold {
    item: String,
    row: i64,
    before: String,
    token: String,
    release: Release,
}

#[derive(Serialize, Deserialize)]
enum Release {
    AwaitingAnswer,
    AfterConfirmation { listing: u64, observed: Option<RemoteRevision> },
    AfterReview { listing: u64, etag: String },
}

/// The post-confirmation state of this Graph item, read in the verified account.
#[derive(Serialize, Deserialize)]
pub enum RemoteRevision {
    Present(String),
    Removed,
}

fn holds(conn: &Connection) -> Result<Vec<Hold>, TreeError> {
    let Some(value) = meta::get(conn, meta::VERSION_RESTORES)? else { return Ok(Vec::new()) };
    serde_json::from_str(&value).map_err(|error| TreeError::Refused(format!("unreadable version restore record: {error}").into()))
}

fn save(conn: &Connection, pending: &[Hold]) -> Result<(), TreeError> {
    if pending.is_empty() {
        return meta::set(conn, meta::VERSION_RESTORES, None);
    }
    let value = serde_json::to_string(pending).map_err(|error| TreeError::Refused(error.to_string().into()))?;
    meta::set(conn, meta::VERSION_RESTORES, Some(&value))
}

/// A folder's store lists exactly one drive. A replacement can take over its binding.
fn bound_item(conn: &Connection, item: &str) -> Result<Option<Item>, TreeError> {
    let drive_id = meta::get(conn, meta::DRIVE_ID)?.and_then(DriveId::new)
        .ok_or_else(|| TreeError::Refused("cannot identify the drive of a pending restore".into()))?;
    crate::item_store::find_bound_item(conn, &OneDriveItemReference { drive_id, item_id: OneDriveItemId::new(item) })
}

impl ItemReader<'_> {
    pub fn version_restore_items(&self) -> Result<Vec<LocalItemId>, TreeError> {
        let mut rows = Vec::new();
        for hold in holds(self.conn())? {
            rows.push(LocalItemId::new(hold.row));
            if let Some(owner) = bound_item(self.conn(), &hold.item)? {
                rows.push(owner.local_item_id);
            }
        }
        Ok(rows)
    }

    pub fn confirmed_restores(&self, listing: ListingId) -> Result<Vec<(String, String)>, TreeError> {
        Ok(holds(self.conn())?.into_iter().filter_map(|hold| match hold.release {
            Release::AfterConfirmation { listing: after, .. } if listing.as_u64() > after => Some((hold.item, hold.token)),
            _ => None,
        }).collect())
    }

    /// None for ordinary sync, an empty token for a confirmed POST, otherwise the
    /// token of the specific hold the user can acknowledge after checking history.
    pub fn version_restore_hold(&self, item: &str, current_etag: &str) -> Result<Option<String>, TreeError> {
        Ok(holds(self.conn())?.into_iter().find(|hold| hold.item == item).map(|hold| match hold.release {
            Release::AfterConfirmation { .. } => String::new(),
            Release::AfterReview { etag, .. } if etag == current_etag => String::new(),
            _ => hold.token,
        }))
    }
}

impl TreeStore {
    /// Record the intent before sending. A crash or lost reply leaves it unconfirmed.
    pub fn begin_version_restore(&mut self, row: LocalItemId, item: &str, before: &str) -> Result<bool, TreeError> {
        let tx = self.conn.transaction()?;
        let mut pending = holds(&tx)?;
        if pending.iter().any(|hold| hold.item == item) || !bound_item(&tx, item)?.is_some_and(|owner| owner.local_item_id == row && owner.onedrive.is_some() && owner.onedrive_etag.as_deref() == Some(before)) {
            return Ok(false);
        }
        let token = tx.query_row("SELECT lower(hex(randomblob(16)))", [], |row| row.get(0))?;
        pending.push(Hold { item: item.into(), row: row.as_i64(), before: before.into(), token, release: Release::AwaitingAnswer });
        save(&tx, &pending)?;
        tx.commit()?;
        Ok(true)
    }

    /// Keep the live observation only for the request it was made for.
    pub fn observe_confirmed_restore(&mut self, item: &str, token: &str, revision: RemoteRevision) -> Result<(), TreeError> {
        let tx = self.conn.transaction()?;
        let mut pending = holds(&tx)?;
        if let Some(hold) = pending.iter_mut().find(|hold| hold.item == item && hold.token == token) {
            if let Release::AfterConfirmation { observed, .. } = &mut hold.release {
                *observed = Some(revision);
                save(&tx, &pending)?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    /// Record a definitive Graph response, or explicit review of this particular hold.
    pub fn finish_version_restore(&mut self, item: &str, outcome: RestoreOutcome) -> Result<bool, TreeError> {
        let tx = self.conn.transaction()?;
        let mut pending = holds(&tx)?;
        let Some(index) = pending.iter().position(|hold| hold.item == item) else { return Ok(false) };
        let listing = crate::item_store::latest_listing_id(&tx)?.as_u64();
        match outcome {
            RestoreOutcome::Refused => { pending.remove(index); }
            RestoreOutcome::Confirmed => pending[index].release = Release::AfterConfirmation { listing, observed: None },
            RestoreOutcome::Reviewed { token, etag } => {
                if pending[index].token != token || matches!(pending[index].release, Release::AfterConfirmation { .. }) {
                    return Ok(false);
                }
                pending[index].release = Release::AfterReview { listing, etag };
            }
        }
        save(&tx, &pending)?;
        tx.commit()?;
        Ok(true)
    }
}

pub enum RestoreOutcome {
    Refused,
    Confirmed,
    Reviewed { token: String, etag: String },
}

/// Part of the final delta-page transaction. A saved next link retains the original
/// enumeration ID. An unconfirmed POST can only be released by explicit review.
pub(crate) fn reconcile(tx: &Transaction<'_>, listing: ListingId) -> Result<(), TreeError> {
    let pending = holds(tx)?;
    let count = pending.len();
    let mut remaining = Vec::new();
    for hold in pending {
        let eligible = match &hold.release {
            Release::AfterConfirmation { listing: after, observed: Some(revision) } if listing.as_u64() > *after => {
                match (revision, bound_item(tx, &hold.item)?.filter(|row| row.onedrive.is_some())) {
                    (RemoteRevision::Removed, None) => true,
                    (RemoteRevision::Present(etag), Some(row)) => !etag.is_empty() && *etag != hold.before && row.onedrive_etag.as_ref() == Some(etag),
                    _ => false,
                }
            }
            Release::AfterReview { listing: after, etag } if listing.as_u64() > *after => {
                bound_item(tx, &hold.item)?.is_some_and(|row| row.onedrive.is_some() && row.onedrive_etag.as_ref() == Some(etag))
            }
            _ => false,
        };
        if !eligible { remaining.push(hold); }
    }
    if remaining.len() != count { save(tx, &remaining)?; }
    Ok(())
}
