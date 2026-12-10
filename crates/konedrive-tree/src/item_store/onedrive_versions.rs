//! What a listing of OneDrive says of an item, written into its row: its OneDrive version
//! (place, and for a file content), the eTag and the placement. Nothing else of a row is
//! written here: not the local version, not what the two sides agreed on, not whether the
//! content is on disk. What then differs between the sides is the plan's to act on.
//!
//! This module answers for the writing of one page. Beside it, each with its own state:
//! what a listing says of one item and what becomes of it (`listed_change`); the listing
//! under way, from its beginning to its end (`listing_under_way`); and what OneDrive
//! confirmed to a step, with the count of confirmations (`confirmed_onedrive_version`).
//!
//! **One entry**, [`ItemStore::write_listed_changes`]: the changes of one page of a
//! listing, with the link that follows the page, in one transaction. The changes come in
//! any order, and are written in an order of the entry's own, in which no statement is
//! refused by the schema whatever the page holds:
//!
//! 1. Of several changes of one item, the last counts.
//! 2. The root. Row 1 is bound to it; a row that had its reference first, as a parent named
//!    before the root came, goes, and what is in it is in row 1. A root no row can be is
//!    refused like any other item: one with no id, or with the id of a file or of an item
//!    the folder shows.
//! 3. Every item the page says OneDrive has, each by itself: the row that has its item id
//!    and the row that has its parent's are found; what becomes of the change is decided
//!    from them (`listed_change`); and only for a change that is written a row is made
//!    for the parent when it has none (its first mention, with the binding alone) and for
//!    the item when it has none, and one statement writes the OneDrive columns of the
//!    item's row. The parent has a row and is a directory when that statement runs, which
//!    is all the schema asks of it. No index asks for one item per name in OneDrive, so
//!    two rows may say one place between two statements and between two pages, and a
//!    directory may be below what is below it.
//! 4. Every item the page says is gone, after all of the above: its row has no OneDrive
//!    version from then on, and neither has what the rows say OneDrive has below it, which
//!    a listing does not always name. What the same page moved out of a directory is not
//!    below it any more when this runs, and what it moved into it is; a change that was
//!    left ([`ListedChangeOutcome::Outdated`]) moved nothing, so its item is below still,
//!    and the removal is then not written (below).
//! 5. A row left with its binding and nothing else, that no row names as its parent, goes.
//!    Such a row names no parent itself, so no row that goes holds another.
//!
//! **What this relies on.** A page that names an item as there, in a directory the same
//! listing says is gone, and never names that item gone, is not written rightly when it
//! is given a second time: the removed directory's row went at the first writing, so the
//! second finds the item a new parent and keeps its version. A delta of a personal
//! account was seen to name every item below a removed directory as gone, one moved into
//! it within the same delta too, so no such page was seen; a large directory and
//! OneDrive for Business were not measured. Should one come, nothing of the user's is
//! lost: the rows say OneDrive has an item below a directory that has no version, while
//! no listing is under way, which the sync plan answers with a full listing.
//!
//! **What becomes of each change is answered** ([`ListedChangeOutcome`]): written; left,
//! because it may be older than what OneDrive confirmed; or refused, for the one item and
//! with its reason ([`ListedChangeRefusal`]), the rest of the page being written.
//!
//! **The guard against an outdated listing.** The store counts confirmations
//! ([`ItemStore::confirmation_count`]); a step that OneDrive confirmed something to writes
//! what was confirmed, with its eTag, and the row is stamped with the next count, in one
//! statement (`confirmed_onedrive_version`). A cycle reads the count when a fetch begins
//! and gives it with every page of that fetch. What a page says of a row stamped later may
//! be older than what was confirmed: it is taken only when it is what was confirmed, and
//! otherwise the row is left and the item is answered, to be read again from OneDrive. A
//! row whose removal was confirmed has no version on either side; it stays until a listing
//! ends that began at its stamp or after, so that no page fetched before the removal finds
//! the binding free and makes the item again. Nor does such a page put an item into a
//! directory whose removal was confirmed since its fetch began: what it says of an item in
//! that directory is left too, no row is made for it, and the item and the directory are
//! both answered.
//!
//! **A call takes nothing through a row it leaves to be read again.** What a page says of
//! the items below a directory stops at a row stamped later, at any depth.
//!
//! - *A removal is written whole or not at all.* When the walk down from an item listed
//!   gone meets such a row, nothing of the removal is written — not the item's own
//!   version, nothing below it — the change is [`ListedChangeOutcome::Outdated`], and the
//!   item and the rows that were met are answered. So every row is as it was, and the
//!   listing asked again after a stop names the removal again and writes it. Read again,
//!   the removed item is given back as gone, with what was read of the rows met.
//! - *A full listing's end* leaves an unseen row stamped after the listing began, answers
//!   it, and leaves what the rows say is below it with its OneDrive version until that row
//!   was read: gone, and its removal takes what is below; or somewhere, and the listing's
//!   end then takes what it did not see below it.
//!
//! **A listing, from its beginning to its end** is the store's to keep
//! (`listing_under_way`): a full listing (the first one, and after OneDrive asks to start
//! over) and a listing of changes are each begun by a call, which gives the listing's id;
//! every page is given with that id, and a page of another listing than the one under way
//! is refused whole. The store keeps, of the listing under way: its id; the count it began
//! at; the link to its next page, from which a stopped listing goes on; and that it is a
//! full one, each row whose version a page writes being marked as seen by it.
//!
//! **The link is written last.** A call that leaves something to read again writes no
//! link and ends no listing: the caller reads those items again and gives what it read
//! with the same link, and only a call that leaves nothing writes the link. A stop in
//! between loses nothing: the store has the link it had, and what is asked from it again
//! names the items again. With a [`ListingLink::DeltaLink`] the listing then ends: a full
//! listing takes what it did not see, as if listed gone, and the rows of removals
//! confirmed before the listing began go. Both are bounded by the count the listing began
//! at, not by the count of the call that ends it: a listing that was resumed, or whose
//! last call brings what was read again, has pages older than that call.

use crate::step_memory::{
    forget_mismatched_item, forget_mismatched_item_listed_changed, forget_taken_names_onedrive_lacks, forget_temporary_name_unless_at, forget_temporary_names_of_items_onedrive_lacks,
};
// test: a_stale_directory_deletion_cannot_erase_a_live_restore_descendant

use std::collections::{HashMap, HashSet};
use std::ffi::OsString;

use rusqlite::Transaction;

use super::bindings::{bind_root, make_onedrive_item};
use super::item_row::{clear_onedrive_version, clear_onedrive_versions_below, clear_onedrive_versions_unseen, delete_rows_of_binding_alone, find_bound_item, list_left_below_in_onedrive, set_onedrive_etag, set_onedrive_version};
use super::{refuse, ItemStore};
use crate::model::{Change, ContentVersion, DriveId, Item, ItemKind, ItemPlace, ItemVersion, Kind, LocalItemId, OneDriveItemId, OneDriveItemReference, Row};
use crate::{meta, TreeError};

/// What OneDrive confirmed of an item to a step, written into its row; the count of
/// confirmations.
mod confirmed_onedrive_version;
/// What a listing says of one item, and what becomes of it.
mod listed_change;
/// The listing under way, from its beginning to its end; what ends a page.
mod listing_under_way;

pub use confirmed_onedrive_version::ConfirmedOneDriveVersion;
pub(crate) use confirmed_onedrive_version::confirm_onedrive_version as confirm_onedrive_version_of_item;
pub(super) use confirmed_onedrive_version::{confirm_onedrive_version, read_confirmation_count};
pub use listed_change::{ListedChangeOutcome, ListedChangeRefusal};
use listed_change::{decide_listed_item, decide_listed_removal, decide_listed_root, is_listed_parent_outdated, ListedItem};
pub(crate) use listing_under_way::latest_listing_id;
pub use listing_under_way::{ListingId, ListingKind, ListingLink, ListingUnderWay};
use listing_under_way::{decide_page_end, LeftToReadAgain, PageEnd, PageProgress};

impl ItemStore<'_> {
    /// Writes what one page of the listing `listing` says into the rows, in one
    /// transaction: all of it or nothing. See the module for the order it writes in.
    ///
    /// `listing` is the id the store gave when the listing began
    /// ([`begin_full_listing`](Self::begin_full_listing),
    /// [`begin_delta_listing`](Self::begin_delta_listing)), or that of the listing found
    /// under way after a stop ([`find_listing_under_way`](Self::find_listing_under_way))
    /// when the page was asked by the next link kept of it.
    /// `fetch_began_at_count` is the count of confirmations
    /// ([`confirmation_count`](Self::confirmation_count)) the caller read when the fetch
    /// that brought the page began. `link` is what followed the page.
    ///
    /// The answer says what became of each change, and which items are to be read again
    /// from OneDrive because something was confirmed of them since the fetch began
    /// ([`ListedPageOutcome`]).
    ///
    /// **The order the caller keeps.** When the answer names no item to read again, the
    /// link is written with the page: a [`NextLink`](ListingLink::NextLink) as where the
    /// listing goes on, a [`DeltaLink`](ListingLink::DeltaLink) as the delta link, and
    /// with it the listing ends. When it names some, **the link is not written and the
    /// listing has not ended**: the caller reads each of those items again from OneDrive
    /// and calls again, with what it read as the changes (an item OneDrive has, or one
    /// that is gone), the count that reading began at, and the same link. An item answered
    /// may be a directory the page said is gone, whose removal was not written because a
    /// row below it is among those answered: it is read like any other, and given back as
    /// gone. Every item
    /// answered is given back so, as there or as gone: one that is not is answered again
    /// by the next call that reaches it, and a full listing does not end while it did not
    /// see such an item. The caller asks nothing from the link before a call has written
    /// it. If the reading fails or the daemon stops in between, nothing is lost: the store
    /// has the link it had before, the listing is asked from it again, and it names those
    /// items again.
    ///
    /// Refused, with nothing written: in a store that does not know its drive; when
    /// `listing` is not the listing under way — none is, or the store gave that one up for
    /// a later one; when `fetch_began_at_count` is a count the store has not reached; and
    /// when it is before the count the listing began at.
    pub fn write_listed_changes(&mut self, listing: ListingId, changes: &[Change], fetch_began_at_count: u64, link: &ListingLink) -> Result<ListedPageOutcome, TreeError> {
        self.write(|tx| write_listed_changes(tx, listing, changes, fetch_began_at_count, link))
    }

    /// The point reads here take precedence over a contradictory listing only for
    /// a file whose confirmed restore was explicitly resolved using the live copy.
    pub fn write_restore_checked_page(&mut self, listing: ListingId, changes: &[Change], fetch_began_at_count: u64, link: &ListingLink, checks: RestorePageChecks<'_>) -> Result<ListedPageOutcome, TreeError> {
        self.write(|tx| write_restore_checked_page(tx, listing, changes, fetch_began_at_count, link, checks))
    }
}

/// Point reads added to a listing page for an explicitly resolved restore.
pub struct RestorePageChecks<'a> {
    pub verified: &'a [Change],
    pub unchecked: &'a [String],
    /// False for a retry built from point reads rather than the delta response.
    pub from_delta: bool,
}

/// What became of one page of a listing given to the store
/// ([`ItemStore::write_listed_changes`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ListedPageOutcome {
    /// What became of each change, in the order they were given. Of several changes of one
    /// item the last counts, and each of them has its outcome.
    pub changes: Vec<ListedChangeOutcome>,
    /// The items to read again from OneDrive: those of the changes that are
    /// [`Outdated`](ListedChangeOutcome::Outdated) — among them a removal that was not
    /// written because its walk met a row stamped later — and the items no change names:
    /// the rows such a walk met, the directory a change names its item into when that
    /// directory's removal was confirmed after the fetch began, and those a full listing
    /// that ends did not see though something was confirmed of them since it began.
    pub outdated_items: Vec<OneDriveItemId>,
}

impl ListedPageOutcome {
    /// Whether the page's link was written, and with a
    /// [`DeltaLink`](ListingLink::DeltaLink) the listing ended: only when nothing is left to
    /// read again.
    pub fn is_link_written(&self) -> bool {
        self.outdated_items.is_empty()
    }
}

/// A listing's folder is a directory, and its file a file.
fn item_kind_of(kind: Kind) -> ItemKind {
    match kind {
        Kind::File => ItemKind::File,
        Kind::Folder => ItemKind::Directory,
    }
}

/// What a listing's row says OneDrive has of an item, in the store's own types. A time
/// OneDrive gave is whole seconds; a file it gives no hash for is told by its cTag alone.
fn listed_item_of(row: &Row) -> ListedItem {
    let kind = item_kind_of(row.kind);
    let content = (kind == ItemKind::File).then(|| ContentVersion::Hashed { size: row.size, mtime: row.mtime, mtime_nsec: 0, hash: row.quickxor.clone(), ctag: row.ctag.clone() });
    ListedItem { item_id: row.id.clone(), parent_id: row.parent_id.clone().unwrap_or_default(), kind, name: OsString::from(&row.name), content, etag: row.etag.clone(), mime: row.mime.clone().filter(|_| kind == ItemKind::File), placement: row.placement }
}

/// The row of `item` says OneDrive has what `listed` says: a change that was decided to be
/// written. `row` and `parent_row` are the rows that have the item's id and its parent's;
/// one that is not there is made here, with the binding and the kind alone, the parent's
/// first, so that a parent has its row before its child whichever the page names first.
/// `seen_in_full_listing`: the id of the full listing under way, when one is.
fn write_listed_item(tx: &Transaction<'_>, listed: &ListedItem, row: Option<&Item>, parent_row: Option<&Item>, drive_id: &DriveId, seen_in_full_listing: Option<u64>) -> Result<(), TreeError> {
    let reference = |item_id: &str| OneDriveItemReference { drive_id: drive_id.clone(), item_id: OneDriveItemId::new(item_id) };
    let directory = match parent_row {
        Some(parent_row) => parent_row.local_item_id,
        None => make_onedrive_item(tx, &reference(&listed.parent_id), ItemKind::Directory)?,
    };
    let item = match row {
        Some(row) => row.local_item_id,
        None => make_onedrive_item(tx, &reference(&listed.item_id), listed.kind)?,
    };
    let place = ItemPlace { parent_local_item_id: directory, name: listed.name.clone() };
    let place_before = row.and_then(|row| row.onedrive.as_ref()).and_then(|onedrive| onedrive.place.as_ref());
    // What the steps remember of what OneDrive has is void where this answer of OneDrive
    // says otherwise, in the page's transaction. (A name found taken: the schema's
    // triggers, as the place is written.)
    // OneDrive has the item at another place than the row said: a temporary name a step
    // remembered of it is not the name it is under, unless it is that very place.
    if row.is_some() && place_before != Some(&place) {
        forget_temporary_name_unless_at(tx, item, &place)?;
    }
    // An item an upload of this folder left that has another content now is another
    // client's.
    let ctag = match &listed.content {
        Some(ContentVersion::Hashed { ctag, .. }) => ctag.as_deref(),
        Some(ContentVersion::ChangedHere { .. }) | None => None,
    };
    forget_mismatched_item_listed_changed(tx, &reference(&listed.item_id), ctag, listed.etag.as_deref())?;
    let onedrive = ItemVersion { place: Some(place), content: listed.content.clone() };
    set_onedrive_version(tx, item, &onedrive, listed.etag.as_deref(), listed.mime.as_deref(), listed.placement, seen_in_full_listing)
}

/// [`ItemStore::write_listed_changes`], inside the caller's transaction, which is dropped
/// on any error. The only place of the module that holds what a listing hands over
/// ([`Change`] and its row): each is taken apart here into the item's id, its kind, its
/// version, eTag and placement.
pub(crate) fn write_listed_changes(tx: &Transaction<'_>, listing: ListingId, changes: &[Change], fetch_began_at_count: u64, link: &ListingLink) -> Result<ListedPageOutcome, TreeError> {
    let checks = RestorePageChecks { verified: &[], unchecked: &[], from_delta: true };
    write_restore_checked_page(tx, listing, changes, fetch_began_at_count, link, checks)
}

fn write_restore_checked_page(tx: &Transaction<'_>, listing: ListingId, listed: &[Change], fetch_began_at_count: u64, link: &ListingLink, checks: RestorePageChecks<'_>) -> Result<ListedPageOutcome, TreeError> {
    let RestorePageChecks { verified: live, unchecked, from_delta } = checks;
    let unchecked: HashSet<&str> = unchecked.iter().map(String::as_str).collect();
    let changes = || listed.iter().filter(|change| !unchecked.contains(change.id())).chain(live).enumerate();
    let Some(drive_id) = meta::get(tx, meta::DRIVE_ID)?.and_then(DriveId::new) else {
        return Err(refuse("the store does not know its drive: a listing is not written".to_owned()));
    };
    let listing = ListingUnderWay::find_of_page(tx, listing, fetch_began_at_count)?;
    let full_listing = listing.full_listing().map(ListingId::as_u64);
    crate::version_restores::recheck_removals(tx, listing.id)?;
    // The row that has an item id of OneDrive: none has the empty text for one.
    let find_row = |item_id: &str| -> Result<Option<Item>, TreeError> {
        if item_id.is_empty() {
            return Ok(None);
        }
        find_bound_item(tx, &OneDriveItemReference { drive_id: drive_id.clone(), item_id: OneDriveItemId::new(item_id) })
    };

    if let Some(full_listing) = full_listing {
        for item in &unchecked {
            if let Some(row) = find_row(item)? {
                super::item_row::set_seen_in_full_listing(tx, row.local_item_id, full_listing)?;
            }
        }
    }

    let left = |items: &[OneDriveItemId]| if items.is_empty() { LeftToReadAgain::Nothing } else { LeftToReadAgain::Something };

    // Of several changes of one item, the last counts.
    let mut last_change_of = HashMap::new();
    for (at, change) in changes() {
        last_change_of.insert(change.id(), at);
    }
    let counted = || changes().filter(|(at, change)| last_change_of.get(change.id()) == Some(at));
    let mut outcomes = vec![ListedChangeOutcome::Written; listed.len() + live.len()];
    let mut outdated_items = Vec::new();

    for (at, change) in counted() {
        let Change::Root(listed_root) = change else { continue };
        outcomes[at] = decide_listed_root(&listed_root.id, find_row(&listed_root.id)?.as_ref());
        match outcomes[at] {
            ListedChangeOutcome::Written => {
                bind_root(tx, &OneDriveItemReference { drive_id: drive_id.clone(), item_id: OneDriveItemId::new(&listed_root.id) })?;
                set_onedrive_etag(tx, LocalItemId::ROOT, listed_root.etag.as_deref())?;
            }
            outcome => tracing::warn!("what the listing says of the root of the drive, {:?}, is not written: {outcome:?}", listed_root.id),
        }
    }

    for (at, change) in counted() {
        let Change::Upsert(listed_row) = change else { continue };
        let listed = listed_item_of(listed_row);
        let (row, parent_row) = (find_row(&listed.item_id)?, find_row(&listed.parent_id)?);
        outcomes[at] = decide_listed_item(&listed, row.as_ref(), parent_row.as_ref(), fetch_began_at_count);
        match outcomes[at] {
            ListedChangeOutcome::Written => write_listed_item(tx, &listed, row.as_ref(), parent_row.as_ref(), &drive_id, full_listing)?,
            ListedChangeOutcome::Outdated => {
                outdated_items.push(OneDriveItemId::new(&listed.item_id));
                // The directory it is said to be in, when that is what the page is older
                // than: read again, it is given back as gone, or as where OneDrive has it.
                if parent_row.as_ref().is_some_and(|parent| is_listed_parent_outdated(parent, fetch_began_at_count)) {
                    outdated_items.push(OneDriveItemId::new(&listed.parent_id));
                }
            }
            ListedChangeOutcome::Refused(refusal) => tracing::warn!("what the listing says of the item {:?} is not written: {refusal:?}", listed.item_id),
        }
    }

    // A recursive deletion cannot contradict a verified live descendant or
    // erase one whose check failed. Walk from the protected files after applying
    // the upserts: a verified move out really does leave the old directory free.
    let mut protected_ancestors = HashSet::new();
    if changes().any(|(_, change)| matches!(change, Change::Delete(_))) {
        let protected = live.iter().filter_map(|change| match change {
            Change::Upsert(row) => Some(row.id.as_str()),
            _ => None,
        }).chain(unchecked.iter().copied());
        for id in protected {
            let mut row = find_row(id)?;
            while let Some(parent) = row.and_then(|row| row.onedrive?.place.map(|place| place.parent_local_item_id)) {
                if !protected_ancestors.insert(parent) {
                    break;
                }
                row = super::item_row::find_item(tx, parent)?;
            }
        }
    }

    for (at, change) in counted() {
        let Change::Delete(item_id) = change else { continue };
        let row = find_row(item_id)?;
        if row.as_ref().is_some_and(|row| row.local_item_id != LocalItemId::ROOT && protected_ancestors.contains(&row.local_item_id)) {
            outcomes[at] = ListedChangeOutcome::Outdated;
            outdated_items.push(OneDriveItemId::new(item_id));
            continue;
        }
        // A removal takes what the rows say OneDrive has below the item, which a listing
        // does not always name: it is written whole, or, when a row below is left to be
        // read again, not at all.
        let left_below = match &row {
            Some(row) => list_left_below_in_onedrive(tx, row.local_item_id, fetch_began_at_count)?,
            None => Vec::new(),
        };
        outcomes[at] = decide_listed_removal(item_id, row.as_ref(), fetch_began_at_count, left(&left_below));
        // OneDrive does not have the item: when an upload of this folder left it, nothing
        // is left to remove.
        if outcomes[at] == ListedChangeOutcome::Written && !item_id.is_empty() {
            forget_mismatched_item(tx, &OneDriveItemReference { drive_id: drive_id.clone(), item_id: OneDriveItemId::new(item_id) })?;
        }
        match (outcomes[at], row) {
            (ListedChangeOutcome::Written, Some(row)) => {
                clear_onedrive_versions_below(tx, row.local_item_id)?;
                if row.onedrive.is_some() {
                    clear_onedrive_version(tx, row.local_item_id)?;
                }
            }
            // An item the client never knew, or forgot already, has no row to write.
            (ListedChangeOutcome::Written, None) => {}
            (ListedChangeOutcome::Outdated, _) => {
                outdated_items.push(OneDriveItemId::new(item_id));
                outdated_items.extend(left_below);
            }
            (ListedChangeOutcome::Refused(refusal), _) => tracing::warn!("that the listing says the item {item_id:?} is gone is not written: {refusal:?}"),
        }
    }

    // What ends the page: the link is written last, and only when nothing is left to read
    // again. A full listing that ends takes what it did not see first; what was confirmed
    // of that since the listing began is to be read again too.
    let mut end = decide_page_end(listing.kind, link, PageProgress::Changes, left(&outdated_items));
    if let (PageEnd::FullListingSweeps, Some(full_listing)) = (end, full_listing) {
        outdated_items.extend(clear_onedrive_versions_unseen(tx, full_listing, listing.began_at_count)?);
        end = decide_page_end(listing.kind, link, PageProgress::ChangesAndSweep, left(&outdated_items));
    }
    // What the page and the sweep wrote that OneDrive does not have is under no temporary
    // name any more.
    forget_temporary_names_of_items_onedrive_lacks(tx)?;
    // A listing that ends is OneDrive's whole answer: a name found taken that no row has an
    // item under is taken no more. (A row that left the name or was joined at it forgot the
    // taken name as it was written: the schema's triggers.)
    if end == PageEnd::ListingEnds {
        forget_taken_names_onedrive_lacks(tx)?;
    }
    delete_rows_of_binding_alone(tx, listing.binding_alone_left_after_count(end))?;
    if from_delta {
        let mut recorded = HashSet::new();
        let actual_listing = listed.iter().rev().filter_map(|change| {
            if !recorded.insert(change.id()) {
                return None;
            }
            let written = last_change_of.get(change.id()).is_some_and(|at| outcomes[*at] == ListedChangeOutcome::Written);
            (written || unchecked.contains(change.id())).then_some((change, written))
        });
        crate::version_restores::record_listed(tx, listing.id, actual_listing)?;
    }

    if end == PageEnd::ListingEnds {
        let written_live: Vec<_> = live.iter().filter(|change| {
            outcomes[last_change_of[change.id()]] == ListedChangeOutcome::Written
        }).collect();
        crate::version_restores::reconcile(tx, listing.id, full_listing.is_some(), &written_live)?;
    }
    listing.write_page_end(tx, end, link)?;
    let mut answered = HashSet::new();
    outdated_items.retain(|id| answered.insert(id.clone()));

    // Each change of an item has the outcome of the last one of it.
    let changes = changes().map(|(at, change)| outcomes[last_change_of.get(change.id()).copied().unwrap_or(at)]).collect();
    Ok(ListedPageOutcome { changes, outdated_items })
}

#[cfg(test)]
mod tests;
