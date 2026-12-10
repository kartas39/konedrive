//! Version restores that have reached Graph. One small record per outstanding POST,
//! kept in the folder's metadata so stopping the poller or daemon preserves the hold.

use rusqlite::{Connection, Transaction};
use serde::{Deserialize, Serialize};

use crate::{meta, Change, DriveId, Item, ItemReader, ListingId, LocalItemId, OneDriveItemId, OneDriveItemReference, TreeError, TreeStore};

#[derive(Serialize, Deserialize)]
struct Hold {
    item: String,
    row: i64,
    before: String,
    token: String,
    release: Release,
    #[serde(default)]
    confirmed: bool,
    #[serde(default)]
    listed: Option<ListingSample>,
}

#[derive(Serialize, Deserialize)]
struct ListingSample {
    listing: u64,
    revision: RemoteRevision,
    complete: bool,
}

#[derive(Serialize, Deserialize)]
enum Release {
    AwaitingAnswer,
    AfterConfirmation {
        listing: u64,
        observed: Option<RemoteRevision>,
        #[serde(default)]
        reviewable: bool,
    },
    AfterReview {
        listing: u64,
        etag: String,
        #[serde(default)]
        removing: Option<bool>,
        #[serde(default)]
        from_listing: bool,
        #[serde(default)]
        observed: Option<RemoteRevision>,
    },
    AfterReviewRemoved {
        listing: u64,
        #[serde(default)]
        removing: Option<bool>,
    },
    UseLive { listing: u64, etag: String, removing: bool },
    FollowLive,
    NeedsReview,
}

/// The post-confirmation state of this Graph item, read in the verified account.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum RemoteRevision {
    Present(String),
    Removed,
}

/// Recovery information that survives unlinking the local file.
pub struct VersionRestore {
    pub id: String,
    pub remote: OneDriveItemReference,
    pub row: LocalItemId,
    pub path: Option<std::path::PathBuf>,
    pub removing: bool,
    pub confirmed: bool,
    /// The revision the local sync view currently holds.
    pub cached: Option<RemoteRevision>,
    /// An actual observation made by a completed listing since the confirmation.
    pub listed: Option<RemoteRevision>,
}

impl Hold {
    fn is_reviewable(&self) -> bool {
        !matches!(self.release, Release::AfterConfirmation { reviewable: false, .. } | Release::FollowLive | Release::UseLive { .. })
    }

    fn is_confirmed(&self) -> bool {
        self.confirmed || matches!(self.release, Release::AfterConfirmation { .. })
    }

    fn reopen(&mut self, listing: u64) {
        self.release = if self.is_confirmed() {
            Release::AfterConfirmation { listing, observed: None, reviewable: true }
        } else {
            Release::AwaitingAnswer
        };
    }

    fn review_token(&self, revision: &RemoteRevision, removing: bool) -> &str {
        match &self.release {
            Release::AfterConfirmation { reviewable: false, .. } | Release::UseLive { .. } => "",
            Release::AfterReview { etag, removing: Some(expected), .. }
                if matches!(revision, RemoteRevision::Present(reviewed) if reviewed == etag) && removing == *expected => "",
            Release::AfterReviewRemoved { removing: Some(expected), .. }
                if revision == &RemoteRevision::Removed && removing == *expected => "",
            _ => &self.token,
        }
    }
}

impl RemoteRevision {
    pub fn from_change(change: &Change) -> Option<Self> {
        match change {
            Change::Upsert(row) => row.etag.as_ref().filter(|etag| !etag.is_empty()).map(|etag| Self::Present(etag.clone())),
            Change::Delete(_) => Some(Self::Removed),
            Change::Root(_) => None,
        }
    }

    fn matches_row(&self, row: Option<&Item>) -> bool {
        let present = row.filter(|row| row.onedrive.is_some());
        match self {
            Self::Present(etag) => !etag.is_empty() && present.is_some_and(|row| row.onedrive_etag.as_ref() == Some(etag)),
            Self::Removed => present.is_none(),
        }
    }
}

fn is_queued_removal(item: &Item) -> bool {
    item.local.is_none() && item.onedrive.is_some() && item.unsent_since.is_some()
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

fn restore_reference(conn: &Connection, item: &str) -> Result<OneDriveItemReference, TreeError> {
    let drive_id = meta::get(conn, meta::DRIVE_ID)?.and_then(DriveId::new)
        .ok_or_else(|| TreeError::Refused("cannot identify the drive of a pending restore".into()))?;
    Ok(OneDriveItemReference { drive_id, item_id: OneDriveItemId::new(item) })
}

/// A folder's store lists exactly one drive. A replacement can take over its binding.
fn bound_item(conn: &Connection, item: &str) -> Result<Option<Item>, TreeError> {
    crate::item_store::find_bound_item(conn, &restore_reference(conn, item)?)
}

impl ItemReader<'_> {
    pub fn version_restore_items(&self) -> Result<Vec<LocalItemId>, TreeError> {
        let mut rows = Vec::new();
        for hold in holds(self.conn())?.into_iter().filter(|hold| !matches!(hold.release, Release::FollowLive)) {
            rows.push(LocalItemId::new(hold.row));
            if let Some(owner) = bound_item(self.conn(), &hold.item)? {
                rows.push(owner.local_item_id);
            }
        }
        Ok(rows)
    }

    pub fn confirmed_restores(&self, listing: ListingId) -> Result<Vec<(String, String)>, TreeError> {
        Ok(holds(self.conn())?.into_iter().filter_map(|hold| match hold.release {
            Release::AfterConfirmation { listing: after, .. }
            | Release::AfterReview { listing: after, from_listing: true, .. } if listing.as_u64() > after => Some((hold.item, hold.token)),
            _ => None,
        }).collect())
    }

    pub fn live_restore_checks(&self, listing: ListingId, final_page: bool, changes: &[Change]) -> Result<Vec<String>, TreeError> {
        Ok(holds(self.conn())?.into_iter().filter_map(|hold| match hold.release {
            Release::UseLive { listing: after, .. } if final_page && listing.as_u64() > after => Some(hold.item),
            Release::FollowLive if final_page || changes.iter().any(|change| change.id() == hold.item || matches!(change, Change::Delete(_))) => Some(hold.item),
            _ => None,
        }).collect())
    }

    pub fn version_restores_to_review(&self) -> Result<Vec<VersionRestore>, TreeError> {
        holds(self.conn())?.into_iter().filter(Hold::is_reviewable).map(|hold| self.describe_restore(hold)).collect()
    }

    pub fn version_restore_to_review(&self, id: &str) -> Result<Option<VersionRestore>, TreeError> {
        holds(self.conn())?.into_iter().find(|hold| hold.token == id && hold.is_reviewable())
            .map(|hold| self.describe_restore(hold)).transpose()
    }

    fn describe_restore(&self, hold: Hold) -> Result<VersionRestore, TreeError> {
        let remote = restore_reference(self.conn(), &hold.item)?;
        let bound = crate::item_store::find_bound_item(self.conn(), &remote)?;
        let row = bound.as_ref().map_or_else(|| LocalItemId::new(hold.row), |item| item.local_item_id);
        let removing = bound.as_ref().is_some_and(is_queued_removal);
        let path = match self.find_path(row)? {
            Some(path) => Some(path),
            None => match self.find_synced_path(row) {
                Err(TreeError::Refused(_)) => None,
                found => found?,
            },
        };
        let confirmed = hold.is_confirmed();
        let cached = match bound.as_ref().filter(|item| item.onedrive.is_some()) {
            Some(row) => row.onedrive_etag.as_ref().filter(|etag| !etag.is_empty()).map(|etag| RemoteRevision::Present(etag.clone())),
            None => Some(RemoteRevision::Removed),
        };
        let listed = hold.listed.filter(|sample| sample.complete && sample.revision.matches_row(bound.as_ref())).map(|sample| sample.revision);
        Ok(VersionRestore { id: hold.token, remote, row, path, removing, confirmed, cached, listed })
    }

    /// Find a hold by its binding or by the original row if the binding was lost.
    pub fn version_restore_for(&self, row: &Item) -> Result<Option<OneDriveItemReference>, TreeError> {
        let pending: Vec<_> = holds(self.conn())?.into_iter().filter(|hold| !matches!(hold.release, Release::FollowLive)).collect();
        let by_binding = row.onedrive_item.as_ref().and_then(|binding| {
            pending.iter().find(|hold| binding.item_id.as_str() == hold.item)
        });
        let hold = by_binding.or_else(|| pending.iter().find(|hold| hold.row == row.local_item_id.as_i64()));
        hold.map(|hold| restore_reference(self.conn(), &hold.item)).transpose()
    }

    /// The token for reviewing this hold. An empty token means reconciliation is pending.
    pub fn version_restore_hold(&self, item: &str, revision: &RemoteRevision) -> Result<Option<String>, TreeError> {
        let Some(hold) = holds(self.conn())?.into_iter().find(|hold| hold.item == item && !matches!(hold.release, Release::FollowLive)) else {
            return Ok(None);
        };
        let removing = bound_item(self.conn(), item)?.as_ref().is_some_and(is_queued_removal);
        Ok(Some(hold.review_token(revision, removing).to_owned()))
    }

    pub fn version_restore_details(&self, item: &str) -> Result<Option<VersionRestore>, TreeError> {
        holds(self.conn())?.into_iter().find(|hold| hold.item == item && !matches!(hold.release, Release::FollowLive))
            .map(|hold| self.describe_restore(hold)).transpose()
    }

}

impl TreeStore {
    /// Record the intent before sending. A crash or lost reply leaves it unconfirmed.
    pub fn begin_version_restore(&mut self, row: LocalItemId, item: &str, before: &str) -> Result<bool, TreeError> {
        let tx = self.conn.transaction()?;
        let mut pending = holds(&tx)?;
        if pending.iter().any(|hold| hold.item == item && !matches!(hold.release, Release::FollowLive)) || !bound_item(&tx, item)?.is_some_and(|owner| owner.local_item_id == row && owner.onedrive.is_some() && owner.onedrive_etag.as_deref() == Some(before)) {
            return Ok(false);
        }
        let token = tx.query_row("SELECT lower(hex(randomblob(16)))", [], |row| row.get(0))?;
        pending.retain(|hold| hold.item != item);
        pending.push(Hold { item: item.into(), row: row.as_i64(), before: before.into(), token, release: Release::AwaitingAnswer, confirmed: false, listed: None });
        save(&tx, &pending)?;
        tx.commit()?;
        Ok(true)
    }

    /// Keep the live observation only for the request it was made for.
    pub fn observe_confirmed_restore(&mut self, item: &str, token: &str, listing: ListingId, revision: Option<RemoteRevision>) -> Result<(), TreeError> {
        let tx = self.conn.transaction()?;
        let mut pending = holds(&tx)?;
        if let Some(hold) = pending.iter_mut().find(|hold| hold.item == item && hold.token == token) {
            match &mut hold.release {
                Release::AfterConfirmation { listing: after, observed, .. }
                | Release::AfterReview { listing: after, from_listing: true, observed, .. } if listing.as_u64() > *after => {
                    *observed = revision;
                    save(&tx, &pending)?;
                }
                _ => {}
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
            RestoreOutcome::Confirmed => {
                pending[index].confirmed = true;
                pending[index].listed = None;
                pending[index].release = Release::AfterConfirmation { listing, observed: None, reviewable: false };
            }
            RestoreOutcome::Reviewed { token, revision, removing, from_listing } => {
                let hold = &mut pending[index];
                let row = bound_item(&tx, item)?;
                if hold.token != token || !hold.is_reviewable() || row.as_ref().is_some_and(is_queued_removal) != removing {
                    return Ok(false);
                }
                if from_listing && !(hold.is_confirmed() && hold.listed.as_ref().is_some_and(|sample| {
                    sample.complete && sample.revision == revision && revision.matches_row(row.as_ref())
                })) {
                    return Ok(false);
                }
                hold.confirmed = hold.is_confirmed();
                hold.release = match revision {
                    RemoteRevision::Present(etag) => Release::AfterReview { listing, etag, removing: Some(removing), from_listing, observed: None },
                    RemoteRevision::Removed => Release::AfterReviewRemoved { listing, removing: Some(removing) },
                };
            }
            RestoreOutcome::UseLive { token, etag, removing } => {
                let hold = &mut pending[index];
                if hold.token != token || !hold.is_confirmed() || !hold.is_reviewable() || etag.is_empty()
                    || !bound_item(&tx, item)?.as_ref().is_some_and(|row| can_adopt_live(row, removing)) {
                    return Ok(false);
                }
                hold.confirmed = true;
                hold.release = Release::UseLive { listing, etag, removing };
            }
            RestoreOutcome::Replace { token, etag } => {
                let hold = &mut pending[index];
                if hold.token != token || !hold.is_confirmed() || !hold.is_reviewable()
                    || !bound_item(&tx, item)?.is_some_and(|row| row.local.is_some() && row.unsent_since.is_none()) {
                    return Ok(false);
                }
                hold.before = etag;
                hold.release = Release::AwaitingAnswer;
                hold.confirmed = false;
                hold.listed = None;
            }
            RestoreOutcome::ReplacementRefused => {
                pending[index].confirmed = true;
                pending[index].reopen(listing);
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
    Reviewed { token: String, revision: RemoteRevision, removing: bool, from_listing: bool },
    UseLive { token: String, etag: String, removing: bool },
    Replace { token: String, etag: String },
    ReplacementRefused,
}

fn can_adopt_live(row: &Item, removing: bool) -> bool {
    is_queued_removal(row) == removing && (removing || row.unsent_since.is_none())
}

/// A candidate for review must have been supplied by this enumeration, not only
/// retained in the rows from before the restore or read from an unfinished page.
pub(crate) fn record_listed<'a>(tx: &Transaction<'_>, listing: ListingId, changes: impl Iterator<Item = (&'a Change, bool)>) -> Result<(), TreeError> {
    let mut pending = holds(tx)?;
    if !pending.iter().any(|hold| hold.is_confirmed() || matches!(hold.release, Release::FollowLive)) {
        return Ok(());
    }
    let listing = listing.as_u64();
    let mut dirty = false;
    for (change, written) in changes {
        if let Some(hold) = pending.iter_mut().find(|hold| {
            hold.item == change.id() && (matches!(hold.release, Release::FollowLive) || written && hold.is_confirmed())
        }) {
            if matches!(hold.release, Release::AfterConfirmation { listing: after, .. } if listing <= after) {
                continue;
            }
            hold.listed = RemoteRevision::from_change(change).map(|revision| ListingSample { listing, revision, complete: false });
            dirty = true;
        }
    }
    if dirty { save(tx, &pending)?; }
    Ok(())
}

/// Check a reviewed removal before the listing consumes the cloud binding and
/// its queued deletion. With no cloud binding left, there is nothing to send.
pub(crate) fn recheck_removals(tx: &Transaction<'_>, listing: ListingId) -> Result<(), TreeError> {
    let mut pending = holds(tx)?;
    let listing = listing.as_u64();
    let mut dirty = false;
    for hold in &mut pending {
        let Release::AfterReviewRemoved { listing: after, removing: Some(expected) } = hold.release else { continue };
        if listing > after && bound_item(tx, &hold.item)?.is_some_and(|row| row.onedrive.is_some() && is_queued_removal(&row) != expected) {
            hold.reopen(listing);
            dirty = true;
        }
    }
    if dirty { save(tx, &pending)?; }
    Ok(())
}

/// Part of the final delta-page transaction. A saved next link retains the original
/// enumeration ID. An unconfirmed POST can only be released by explicit review.
pub(crate) fn reconcile(tx: &Transaction<'_>, listing: ListingId, full: bool, live_checked: &[&Change]) -> Result<(), TreeError> {
    let mut pending = holds(tx)?;
    let listing = listing.as_u64();
    let mut dirty = false;
    let mut remaining = Vec::new();
    for mut hold in pending.drain(..) {
        if let Some(sample) = hold.listed.as_mut().filter(|sample| sample.listing == listing) {
            sample.complete = true;
            dirty = true;
        }
        let checked = || live_checked.iter().find(|change| change.id() == hold.item).and_then(|change| RemoteRevision::from_change(change));
        let listed_now = hold.listed.as_ref().filter(|sample| sample.listing == listing).map(|sample| &sample.revision);
        let eligible = match &mut hold.release {
            Release::AfterConfirmation { listing: after, observed, reviewable } if listing > *after => {
                let row = bound_item(tx, &hold.item)?;
                let matches = observed.as_ref().is_some_and(|revision| {
                    !matches!(revision, RemoteRevision::Present(etag) if *etag == hold.before)
                        && revision.matches_row(row.as_ref())
                });
                if !matches && !*reviewable {
                    *reviewable = true;
                    dirty = true;
                }
                matches
            }
            Release::AfterReview { listing: after, etag, removing, from_listing, observed } if listing > *after => {
                let row = bound_item(tx, &hold.item)?;
                let revision = RemoteRevision::Present(etag.clone());
                let live_not_contradictory = !*from_listing || matches!(observed, Some(RemoteRevision::Present(live)) if live.is_empty() || live == etag);
                let matches = *removing == Some(row.as_ref().is_some_and(is_queued_removal))
                    && live_not_contradictory && revision.matches_row(row.as_ref());
                if !matches { hold.reopen(listing); dirty = true; }
                matches
            }
            Release::AfterReviewRemoved { listing: after, removing } if listing > *after => {
                let row = bound_item(tx, &hold.item)?;
                // A verified cloud absence consumes the queued deletion itself.
                let matches = removing.is_some() && RemoteRevision::Removed.matches_row(row.as_ref());
                if !matches { hold.reopen(listing); dirty = true; }
                matches
            }
            Release::UseLive { listing: after, etag, removing } if listing > *after => {
                let revision = RemoteRevision::Present(etag.clone());
                let verified = checked();
                let mut row = bound_item(tx, &hold.item)?;
                let matches = match row.as_mut() {
                    Some(row) if verified.as_ref() == Some(&revision) && revision.matches_row(Some(row)) && can_adopt_live(row, *removing) => {
                        if *removing {
                            row.synced_place = None;
                            row.synced_content = None;
                            crate::item_store::write_restore_row(tx, row)?;
                        }
                        let agreed = listed_now == Some(&revision);
                        hold.confirmed = false;
                        hold.listed = None;
                        hold.release = Release::FollowLive;
                        agreed
                    }
                    // An inconclusive read leaves the choice pending. If the
                    // approved revision or removal state changed, only another
                    // explicit decision may let the queued deletion proceed.
                    _ if verified.is_none() => false,
                    _ => {
                        hold.release = Release::NeedsReview;
                        dirty = true;
                        false
                    }
                };
                dirty |= verified.is_some();
                matches
            }
            Release::FollowLive => {
                if full && hold.listed.as_ref().is_some_and(|sample| sample.listing != listing) {
                    hold.listed = None;
                    dirty = true;
                }
                hold.listed.as_ref().is_some_and(|sample| sample.complete && checked().as_ref() == Some(&sample.revision))
            }
            _ => false,
        };
        if eligible { dirty = true; } else { remaining.push(hold); }
    }
    if dirty { save(tx, &remaining)?; }
    Ok(())
}
