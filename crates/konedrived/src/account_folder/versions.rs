//! File history and restoration through the account's own drive.
// test: a_cloud_only_file_lists_versions_without_opening_it
// test: restore_checks_the_cloud_revision_and_schedules_a_listing
// test: restore_refuses_unsent_changes_and_a_replaced_selection
// test: a_restored_version_reaches_the_mount_through_the_normal_listing
// test: an_unconfirmed_restore_holds_a_concurrent_edit_across_restart_until_review
// test: a_deleted_cloud_file_can_be_reviewed_and_its_local_edit_leaves_the_hold
// test: an_unlinked_file_can_be_reviewed_by_hold_id_and_deleted_in_onedrive
// test: a_new_queued_deletion_reopens_a_review_even_if_the_etag_is_the_same
// test: a_confirmed_restore_without_live_etags_can_recover_from_a_completed_listing
// test: replacing_a_disputed_restore_requires_an_actual_version_and_the_reviewed_live_etag

use std::{path::Path, sync::Arc};

use konedrive_dbus::rows::{FileHistory, FileVersion, RestoreHold, RestoreReview};
use konedrive_graph::drive::{DriveClient, DriveError, DriveItemVersion, WriteError};
use konedrive_tree::{FileSyncState, ItemKind, OneDriveItemReference, RemoteRevision, RestoreOutcome, TreeError, VersionRestore};

use crate::config::Mode;
use crate::mount::{FilesRefusal, ItemMount, ItemPathStatus};
use crate::sync_parts::running_steps::StepClass;

use super::{SyncError, SyncService};

const OTHER_DRIVE: &str = "The signed-in OneDrive does not match this file's drive.";

impl SyncService {
    pub(crate) async fn versions(&self, path: &Path) -> Result<FileHistory, SyncError> {
        let mount = self.require_mount()?;
        let files = mount.files_interface();
        let pending = files.version_restore_at(path).await?;
        let local = if pending.is_none() { Some(version_file(&mount, path).await?) } else { None };
        let remote = pending.as_ref().map(|(_, remote)| remote)
            .or_else(|| local.as_ref().map(|status| &status.onedrive_item))
            .ok_or_else(history_changed)?;
        let drive = self.drive().ok_or(SyncError::NotSignedIn)?;
        let drive_id = self.version_drive_id(remote)?;
        let item_id = remote.item_id.as_str();
        let revision = read_revision(&drive, &drive_id, item_id).await?;
        let current_etag = match &revision {
            RemoteRevision::Present(etag) => Some(etag.as_str()),
            RemoteRevision::Removed => None,
        };
        let versions = if current_etag.is_some() {
            drive.versions(&drive_id, item_id).await.map_err(history_error)?
        } else {
            Vec::new()
        };

        let store = self.tree_store().ok_or(SyncError::NoRoot)?;
        let id = item_id.to_owned();
        let wanted = revision.clone();
        let (details, hold) = store.read_items(move |items| {
            Ok((items.version_restore_details(&id)?, items.version_restore_hold(&id, &wanted)?))
        }).await.map_err(store_error)?;
        let kind = details.as_ref().map(|hold| review_kind(hold, &revision));
        let hold = hold.as_deref();
        let needs_issues = hold.is_some_and(|token| !token.is_empty())
            && (matches!(kind, Some("listing" | "mismatch" | "unavailable")) || details.as_ref().is_some_and(|hold| hold.removing));
        let (restore_blocked, restore_hold) = match (current_etag, hold) {
            _ if needs_issues => ("Sync is holding this file. Review the restore in Issues or run konedrivectl sync upload-queue.", ""),
            (None, Some("")) => ("Waiting for a fresh listing to confirm the OneDrive file is gone.", ""),
            (None, Some(token)) => ("This file is gone from OneDrive. Clear the restore hold to resume syncing after the deletion is reconciled.", token),
            (None, None) => return Err(history_error(DriveError::NotFound)),
            (_, Some("")) => ("Waiting for sync to reconcile the OneDrive revision.", ""),
            (Some(""), Some(_)) => ("OneDrive did not provide the current revision. Reload version history before clearing the restore hold.", ""),
            (_, Some(token)) if kind == Some("confirmed") => ("OneDrive confirmed the restore, but sync has not reconciled it. Review the current revision before clearing the hold.", token),
            (_, Some(token)) => ("OneDrive did not confirm the restore. Check the version history before clearing the restore hold.", token),
            (Some(etag), None) => (local.as_ref().map_or_else(
                || Some("Reload version history to see the file's current sync state."),
                |status| self.restore_obstacle(&mount, status, etag),
            ).unwrap_or_default(), ""),
        };
        Ok(FileHistory {
            restore_hold: restore_hold.into(),
            drive_id,
            item_id: item_id.into(),
            etag: current_etag.unwrap_or_default().into(),
            restore_blocked: restore_blocked.into(),
            versions: versions.into_iter().map(describe_version).collect(),
        })
    }

    /// Compare the account's live ID with the normalized binding on disk, but use
    /// Graph's original spelling when addressing the drive.
    fn version_drive_id(&self, remote: &OneDriveItemReference) -> Result<String, SyncError> {
        let drive_id = self.account().snapshot().live_drive;
        if drive_id.is_empty() {
            return Err(SyncError::NotSignedIn);
        }
        if remote.drive_id != drive_id {
            return Err(SyncError::Io(OTHER_DRIVE.into()));
        }
        Ok(drive_id)
    }

    fn restore_obstacle(&self, mount: &ItemMount, local: &ItemPathStatus, etag: &str) -> Option<&'static str> {
        let account = self.account().snapshot();
        if account.mode != Mode::ReadWrite || !mount.access_mode_switch().is_read_write() {
            return Some("Enable read-write access for this account to restore a version.");
        }
        if local.onedrive_item.drive_id != account.live_drive {
            return Some(OTHER_DRIVE);
        }
        if local.is_open_for_writing || local.has_unsent_change || local.sync_state == Some(FileSyncState::ModifiedHere) {
            return Some("Close the file and let its local changes finish uploading before restoring a version.");
        }
        if etag.is_empty() {
            return Some("OneDrive did not provide the file's current revision. Reload version history before restoring.");
        }
        None
    }

    pub(crate) async fn restore_version(&self, path: &Path, drive_id: &str, item_id: &str, etag: &str, version_id: &str) -> Result<(), SyncError> {
        if matches!(version_id, "" | "." | "..") {
            return Err(SyncError::InvalidArgs("Select a version from this file's version history.".into()));
        }
        // Keep this mount and its access mode while the request runs. A stop signals the
        // current sync before waiting for this lock, so the final check can see it too.
        let _folder = self.folder.read().await;
        let view = self.view();
        let stop = view.running().cloned();
        let (Some(parts), Some(poll), Some(holds), Some(stop)) =
            (view.parts.as_ref(), view.poll, view.sending_holds, stop)
        else {
            return Err(SyncError::Io("Resume syncing this folder before restoring a version.".into()));
        };
        let mount = &parts.mount;
        let local = version_file(mount, path).await?;
        check_selection(&local, drive_id, item_id)?;
        if let Some(why) = self.restore_obstacle(mount, &local, etag) {
            return Err(SyncError::Io(why.into()));
        }
        let graph_drive_id = self.version_drive_id(&local.onedrive_item)?;
        let _reservation = parts.running_steps.reserve_restore(local.item, local.onedrive_item, Arc::clone(&parts.sync_plan_wake))
            .ok_or_else(|| SyncError::Io("Wait for this file's current sync operation before restoring a version.".into()))?;

        let drive = self.drive().ok_or(SyncError::NotSignedIn)?;
        let current = drive.item_in_drive(&graph_drive_id, item_id).await.map_err(history_error)?;
        if current.e_tag.as_deref() != Some(etag) {
            return Err(history_changed());
        }
        // A program could have saved, renamed or replaced the file during the Graph read.
        let checked = version_file(mount, path).await?;
        check_selection(&checked, drive_id, item_id)?;
        if checked.item != local.item {
            return Err(history_changed());
        }
        if let Some(why) = self.restore_obstacle(mount, &checked, etag) {
            return Err(SyncError::Io(why.into()));
        }
        if stop.is_cancelled() || holds.is_held(StepClass::Metadata, self.clock.now()) {
            return Err(SyncError::Io("Restore is waiting for sync to be available. Check the account's sync status and try again.".into()));
        }

        let row = checked.item;
        let (id, before) = (item_id.to_owned(), etag.to_owned());
        if !parts.store.call(move |store| store.begin_version_restore(row, &id, &before)).await.map_err(store_error)? {
            poll.refresh();
            return Err(SyncError::Io("Wait for sync to reconcile this file or check its version history for an outstanding restore.".into()));
        }
        if stop.is_cancelled() || holds.is_held(StepClass::Metadata, self.clock.now()) {
            let id = item_id.to_owned();
            parts.store.call(move |store| store.finish_version_restore(&id, RestoreOutcome::Refused)).await.map_err(store_error)?;
            return Err(SyncError::Io("Resume syncing before restoring this version.".into()));
        }
        let result = drive.restore_version(&graph_drive_id, item_id, version_id, etag).await;
        record_restore_reply(&parts.store, item_id, &result, RestoreOutcome::Refused).await?;
        poll.refresh();
        result.map_err(restore_error)
    }

    /// Accept the revision or removal the user saw. A fresh enumeration must still
    /// reconcile it before any pending local edit can run.
    pub(crate) async fn clear_restore_hold(&self, path: &Path, drive_id: &str, item_id: &str, etag: &str, token: &str) -> Result<(), SyncError> {
        let _folder = self.folder.read().await;
        let view = self.view();
        let (Some(parts), Some(poll)) = (view.parts, view.poll) else {
            return Err(SyncError::Io("Resume syncing this folder before clearing a restore hold.".into()));
        };
        let files = parts.mount.files_interface();
        let (row, remote) = files.version_restore_at(path).await?.ok_or_else(history_changed)?;
        if remote.drive_id != drive_id || remote.item_id.as_str() != item_id || token.is_empty() {
            return Err(history_changed());
        }
        let graph_drive = self.version_drive_id(&remote)?;
        let _reservation = parts.running_steps.reserve_restore(row, remote.clone(), Arc::clone(&parts.sync_plan_wake))
            .ok_or_else(|| SyncError::Io("Wait for this file's current operation to finish.".into()))?;
        let drive = self.drive().ok_or(SyncError::NotSignedIn)?;
        let live = read_revision(&drive, &graph_drive, item_id).await?;
        let id = item_id.to_owned();
        let lookup = id.clone();
        let hold = parts.store.read_items(move |items| items.version_restore_details(&lookup)).await.map_err(store_error)?
            .filter(|hold| hold.id == token && !hold.removing).ok_or_else(hold_changed)?;
        let (revision, from_listing) = reviewed_revision(&hold, live, etag)?;
        if from_listing || files.version_restore_at(path).await? != Some((row, remote)) {
            return Err(history_changed());
        }
        let reviewed = RestoreOutcome::Reviewed { token: token.to_owned(), revision, removing: false, from_listing };
        if !parts.store.call(move |store| store.finish_version_restore(&id, reviewed)).await.map_err(store_error)? {
            return Err(history_changed());
        }
        poll.refresh();
        Ok(())
    }

    /// Outstanding restores belong to an account even when the file is absent locally.
    pub(crate) async fn list_restore_holds(&self) -> Result<Vec<RestoreHold>, SyncError> {
        let view = self.view();
        let (Some(record), Some(parts)) = (view.record, view.parts) else { return Ok(Vec::new()) };
        let folder = record.root.path;
        let store = parts.store;
        let holds = store.read_items(|items| items.version_restores_to_review()).await.map_err(store_error)?;
        Ok(holds.into_iter().map(|hold| {
            let path = restore_path(&folder, &hold);
            RestoreHold { id: hold.id, path, removing: hold.removing }
        }).collect())
    }

    pub(crate) async fn review_restore_hold(&self, id: &str) -> Result<RestoreReview, SyncError> {
        let (folder, store) = {
            let _folder = self.folder.read().await;
            (self.require_record()?.root.path, self.tree_store().ok_or_else(|| self.sync_not_running())?)
        };
        let id = id.to_owned();
        let selection = id.clone();
        let hold = store.read_items(move |items| items.version_restore_to_review(&selection)).await.map_err(store_error)?
            .ok_or_else(hold_changed)?;
        let drive = self.drive().ok_or(SyncError::NotSignedIn)?;
        let drive_id = self.version_drive_id(&hold.remote)?;
        let item_id = hold.remote.item_id.as_str();
        let live = read_revision(&drive, &drive_id, item_id).await?;
        let versions = if matches!(live, RemoteRevision::Present(_)) {
            drive.versions(&drive_id, item_id).await.map_err(history_error)?.into_iter().map(describe_version).collect()
        } else {
            Vec::new()
        };

        let item = item_id.to_owned();
        let observed = live.clone();
        let review = store.read_items(move |items| {
            let Some(hold) = items.version_restore_to_review(&id)? else { return Ok(None) };
            let kind = review_kind(&hold, &observed);
            let revision = review_revision(&hold, observed);
            let token = items.version_restore_hold(&item, &revision)?;
            Ok(token.map(|token| (hold, kind, revision, token)))
        }).await.map_err(store_error)?;
        let Some((hold, kind, revision, token)) = review else { return Err(hold_changed()) };
        let etag = match revision {
            RemoteRevision::Present(etag) => etag,
            RemoteRevision::Removed => String::new(),
        };
        if token.is_empty() {
            return Err(SyncError::Io("This hold has already been reviewed and is waiting for a fresh listing.".into()));
        }
        Ok(RestoreReview { path: restore_path(&folder, &hold), etag, removing: hold.removing, versions, kind: kind.into() })
    }

    pub(crate) async fn clear_restore_hold_by_id(&self, id: &str, etag: &str, removing: bool) -> Result<(), SyncError> {
        let _folder = self.folder.read().await;
        let view = self.view();
        let (Some(parts), Some(poll)) = (view.parts, view.poll) else {
            return Err(SyncError::Io("Resume syncing this folder before clearing a restore hold.".into()));
        };
        let selection = id.to_owned();
        let hold = parts.store.read_items(move |items| items.version_restore_to_review(&selection)).await.map_err(store_error)?
            .filter(|hold| hold.removing == removing).ok_or_else(hold_changed)?;
        let drive_id = self.version_drive_id(&hold.remote)?;
        let _reservation = parts.running_steps.reserve_restore(hold.row, hold.remote.clone(), Arc::clone(&parts.sync_plan_wake))
            .ok_or_else(|| SyncError::Io("Wait for this file's current operation to finish.".into()))?;
        let item_id = hold.remote.item_id.as_str();
        let drive = self.drive().ok_or(SyncError::NotSignedIn)?;
        let live = read_revision(&drive, &drive_id, item_id).await?;
        let (revision, from_listing) = reviewed_revision(&hold, live, etag)?;
        let item = item_id.to_owned();
        let reviewed = RestoreOutcome::Reviewed { token: hold.id, revision, removing, from_listing };
        if !parts.store.call(move |store| store.finish_version_restore(&item, reviewed)).await.map_err(store_error)? {
            return Err(hold_changed());
        }
        poll.refresh();
        Ok(())
    }

    /// Explicitly prefer the live copy over a contradictory listing. The poller
    /// must still fetch the exact approved revision before a step can run.
    pub(crate) async fn use_live_restore_copy(&self, id: &str, etag: &str, removing: bool) -> Result<(), SyncError> {
        let _folder = self.folder.read().await;
        let view = self.view();
        let (Some(parts), Some(poll)) = (view.parts, view.poll) else {
            return Err(SyncError::Io("Resume syncing this folder before resolving a restore hold.".into()));
        };
        let selection = id.to_owned();
        let hold = parts.store.read_items(move |items| items.version_restore_to_review(&selection)).await.map_err(store_error)?
            .filter(|hold| hold.confirmed && hold.removing == removing).ok_or_else(hold_changed)?;
        let drive_id = self.version_drive_id(&hold.remote)?;
        let _reservation = parts.running_steps.reserve_restore(hold.row, hold.remote.clone(), Arc::clone(&parts.sync_plan_wake))
            .ok_or_else(|| SyncError::Io("Wait for this file's current operation to finish.".into()))?;
        let item = hold.remote.item_id.as_str();
        let drive = self.drive().ok_or(SyncError::NotSignedIn)?;
        require_mismatched_live_revision(&drive, &drive_id, item, etag, &hold).await?;
        let item = item.to_owned();
        let outcome = RestoreOutcome::UseLive { token: hold.id, etag: etag.to_owned(), removing };
        if !parts.store.call(move |store| store.finish_version_restore(&item, outcome)).await.map_err(store_error)? {
            return Err(SyncError::Io("The file or hold changed, or local edits are still queued. To keep local edits before using the OneDrive copy, move the edited file outside the sync folder, then review again and cancel the queued deletion.".into()));
        }
        poll.refresh();
        Ok(())
    }

    /// The chosen ID names actual retained content, not the eTag in the listing.
    pub(crate) async fn restore_held_version(&self, id: &str, etag: &str, version_id: &str) -> Result<(), SyncError> {
        if matches!(version_id, "" | "." | "..") {
            return Err(SyncError::InvalidArgs("Select a version from this file's version history.".into()));
        }
        let _folder = self.folder.read().await;
        let view = self.view();
        let stop = view.running().cloned();
        let (Some(parts), Some(poll), Some(holds), Some(stop)) = (view.parts, view.poll, view.sending_holds, stop) else {
            return Err(SyncError::Io("Resume syncing this folder before restoring a version.".into()));
        };
        if self.account().snapshot().mode != Mode::ReadWrite || !parts.mount.access_mode_switch().is_read_write() {
            return Err(SyncError::Io("Enable read-write access for this account to restore a version.".into()));
        }
        let selection = id.to_owned();
        let hold = parts.store.read_items(move |items| items.version_restore_to_review(&selection)).await.map_err(store_error)?
            .filter(|hold| hold.confirmed && !hold.removing).ok_or_else(hold_changed)?;
        let drive_id = self.version_drive_id(&hold.remote)?;
        let _reservation = parts.running_steps.reserve_restore(hold.row, hold.remote.clone(), Arc::clone(&parts.sync_plan_wake))
            .ok_or_else(|| SyncError::Io("Wait for this file's current operation to finish.".into()))?;
        let item = hold.remote.item_id.as_str();
        let drive = self.drive().ok_or(SyncError::NotSignedIn)?;
        if !drive.versions(&drive_id, item).await.map_err(history_error)?.iter().any(|version| version.id == version_id) {
            return Err(SyncError::Io("The selected version is no longer available. Review the hold again.".into()));
        }
        require_mismatched_live_revision(&drive, &drive_id, item, etag, &hold).await?;
        let selected = item.to_owned();
        let outcome = RestoreOutcome::Replace { token: hold.id, etag: etag.to_owned() };
        if !parts.store.call(move |store| store.finish_version_restore(&selected, outcome)).await.map_err(store_error)? {
            return Err(SyncError::Io("The file or hold changed, or local edits are still queued. Review the hold again.".into()));
        }
        let result = if stop.is_cancelled() || holds.is_held(StepClass::Metadata, self.clock.now()) {
            let item = item.to_owned();
            parts.store.call(move |store| store.finish_version_restore(&item, RestoreOutcome::ReplacementRefused)).await.map_err(store_error)?;
            return Err(SyncError::Io("Restore is waiting for sync to be available. Check the account's sync status and try again.".into()));
        } else {
            drive.restore_version(&drive_id, item, version_id, etag).await
        };
        record_restore_reply(&parts.store, item, &result, RestoreOutcome::ReplacementRefused).await?;
        poll.refresh();
        result.map_err(restore_error)
    }

}

fn restore_path(folder: &Path, hold: &VersionRestore) -> String {
    hold.path.as_ref().map_or_else(
        || hold.remote.item_id.as_str().to_owned(),
        |path| folder.join(path).to_string_lossy().into_owned(),
    )
}

fn describe_version(version: DriveItemVersion) -> FileVersion {
    FileVersion {
        modified_by: version.modified_by().unwrap_or_default().into(),
        id: version.id,
        modified_at: version.last_modified_date_time.unwrap_or_default(),
        size: version.size.unwrap_or(-1),
    }
}

async fn record_restore_reply(store: &konedrive_tree::Store, item: &str, result: &Result<(), WriteError>, refused: RestoreOutcome) -> Result<(), SyncError> {
    let outcome = match result {
        Ok(()) => RestoreOutcome::Confirmed,
        Err(WriteError::Transient(_) | WriteError::Throttled { .. }) => return Ok(()),
        Err(_) => refused,
    };
    let item = item.to_owned();
    store.call(move |store| store.finish_version_restore(&item, outcome)).await.map_err(store_error)?;
    Ok(())
}

async fn read_revision(drive: &DriveClient, drive_id: &str, item_id: &str) -> Result<RemoteRevision, SyncError> {
    match drive.item_in_drive(drive_id, item_id).await {
        Ok(item) if item.id == item_id && item.deleted.is_none() => Ok(RemoteRevision::Present(item.e_tag.unwrap_or_default())),
        Ok(item) if item.id == item_id => Ok(RemoteRevision::Removed),
        Ok(_) => Err(hold_changed()),
        Err(DriveError::NotFound) => Ok(RemoteRevision::Removed),
        Err(error) => Err(history_error(error)),
    }
}

fn review_kind(hold: &VersionRestore, live: &RemoteRevision) -> &'static str {
    match live {
        RemoteRevision::Present(etag) if etag.is_empty() => {
            if hold.confirmed && matches!(hold.listed, Some(RemoteRevision::Present(_))) { "listing" } else { "unavailable" }
        }
        _ if !hold.confirmed => "unconfirmed",
        RemoteRevision::Removed => "removed",
        _ if hold.cached.as_ref() != Some(live) => "mismatch",
        _ => "confirmed",
    }
}

fn review_revision(hold: &VersionRestore, live: RemoteRevision) -> RemoteRevision {
    if review_kind(hold, &live) == "listing" {
        return hold.listed.clone().unwrap_or(live);
    }
    live
}

fn reviewed_revision(hold: &VersionRestore, live: RemoteRevision, approved: &str) -> Result<(RemoteRevision, bool), SyncError> {
    let kind = review_kind(hold, &live);
    if kind == "mismatch" {
        return Err(SyncError::Io("The live OneDrive revision disagrees with sync. Review the restore in Issues or with konedrivectl sync review-restore-hold.".into()));
    }
    let revision = review_revision(hold, live);
    match &revision {
        RemoteRevision::Present(etag) if !etag.is_empty() && etag == approved => Ok((revision, kind == "listing")),
        RemoteRevision::Removed if approved.is_empty() => Ok((revision, false)),
        _ => Err(hold_changed()),
    }
}

async fn require_mismatched_live_revision(drive: &DriveClient, drive_id: &str, item: &str, etag: &str, hold: &VersionRestore) -> Result<(), SyncError> {
    let live = read_revision(drive, drive_id, item).await?;
    if etag.is_empty() || live != RemoteRevision::Present(etag.to_owned()) || review_kind(hold, &live) != "mismatch" {
        return Err(hold_changed());
    }
    Ok(())
}

fn hold_changed() -> SyncError {
    SyncError::Io("The restore hold or the file changed. Review the hold again before clearing it.".into())
}

fn store_error(error: TreeError) -> SyncError {
    SyncError::Store(error.to_string())
}

fn check_selection(local: &ItemPathStatus, drive_id: &str, item_id: &str) -> Result<(), SyncError> {
    if local.onedrive_item.drive_id != drive_id || local.onedrive_item.item_id.as_str() != item_id {
        return Err(history_changed());
    }
    Ok(())
}

fn history_changed() -> SyncError {
    SyncError::Io("The file changed since its version history was read. Reload the history before restoring.".into())
}

fn restore_error(error: WriteError) -> SyncError {
    match error {
        WriteError::Changed => history_changed(),
        WriteError::NotFound => SyncError::Io("The file or selected version is no longer available. Reload the version history.".into()),
        WriteError::SignedOut => SyncError::NotSignedIn,
        WriteError::Throttled { .. } | WriteError::Transient(_) => SyncError::Io(
            "OneDrive did not confirm the restore. Sync for this file is held. Review its version history, then clear the restore hold.".into(),
        ),
        other => SyncError::Io(format!("Could not restore the version in OneDrive ({other}).")),
    }
}

async fn version_file(mount: &ItemMount, path: &Path) -> Result<ItemPathStatus, SyncError> {
    let local = match mount.files_interface().find_path_status(path).await {
        Err(FilesRefusal::NotInOneDrive) => return Err(SyncError::Io("Version history is available for files already in OneDrive.".into())),
        result => result?,
    };
    if local.kind != ItemKind::File || local.sync_state.is_none() {
        return Err(SyncError::Io("Version history is available for files already in OneDrive.".into()));
    }
    Ok(local)
}

fn history_error(error: DriveError) -> SyncError {
    match error {
        DriveError::SignedOut => SyncError::NotSignedIn,
        DriveError::Transient(detail) => SyncError::Unreachable(detail.message),
        DriveError::NotFound => SyncError::Io("This file is no longer available in OneDrive.".into()),
        other => SyncError::Io(format!("Could not read the file's version history from OneDrive ({other}).")),
    }
}

#[cfg(test)]
mod tests;
