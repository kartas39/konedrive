//! File history and restoration through the account's own drive.
// test: a_cloud_only_file_lists_versions_without_opening_it
// test: restore_checks_the_cloud_revision_and_schedules_a_listing
// test: restore_refuses_unsent_changes_and_a_replaced_selection
// test: a_restored_version_reaches_the_mount_through_the_normal_listing
// test: an_unconfirmed_restore_holds_a_concurrent_edit_across_restart_until_review
// test: a_deleted_cloud_file_can_be_reviewed_and_its_local_edit_leaves_the_hold

use std::{path::Path, sync::Arc};

use konedrive_dbus::rows::{FileHistory, FileVersion};
use konedrive_graph::drive::{DriveError, WriteError};
use konedrive_tree::{FileSyncState, ItemKind, OneDriveItemReference, RemoteRevision, RestoreOutcome, TreeError};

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
        let current_etag = match drive.item_in_drive(&drive_id, item_id).await {
            Ok(item) if item.id == item_id => Some(item.e_tag.unwrap_or_default()),
            Ok(_) => return Err(history_changed()),
            Err(DriveError::NotFound) if pending.is_some() => None,
            Err(error) => return Err(history_error(error)),
        };
        let versions = if current_etag.is_some() {
            drive.versions(&drive_id, item_id).await.map_err(history_error)?
        } else {
            Vec::new()
        };

        let store = self.tree_store().ok_or(SyncError::NoRoot)?;
        let id = item_id.to_owned();
        let observed = current_etag.clone();
        let hold = store.read_items(move |items| items.version_restore_hold(&id, observed.as_deref())).await.map_err(store_error)?;
        let (restore_blocked, restore_hold) = match (current_etag.as_deref(), hold.as_deref()) {
            (None, Some("")) => ("Waiting for a fresh listing to confirm the OneDrive file is gone.", ""),
            (None, Some(token)) => ("This file is gone from OneDrive. Clear the restore hold to resume syncing after the deletion is reconciled.", token),
            (None, None) => return Err(history_error(DriveError::NotFound)),
            (_, Some("")) => ("Waiting for sync to reconcile the OneDrive revision.", ""),
            (Some(""), Some(_)) => ("OneDrive did not provide the current revision. Reload version history before clearing the restore hold.", ""),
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
            etag: current_etag.unwrap_or_default(),
            restore_blocked: restore_blocked.into(),
            versions: versions.into_iter().map(|version| FileVersion {
                modified_by: version.modified_by().unwrap_or_default().into(),
                id: version.id,
                modified_at: version.last_modified_date_time.unwrap_or_default(),
                size: version.size.unwrap_or(-1),
            }).collect(),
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
        let outcome = match &result {
            Ok(()) => Some(RestoreOutcome::Confirmed),
            Err(WriteError::Transient(_) | WriteError::Throttled { .. }) => None,
            Err(_) => Some(RestoreOutcome::Refused),
        };
        if let Some(outcome) = outcome {
            let id = item_id.to_owned();
            parts.store.call(move |store| store.finish_version_restore(&id, outcome)).await.map_err(store_error)?;
        }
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
        let revision = match self.drive().ok_or(SyncError::NotSignedIn)?.item_in_drive(&graph_drive, item_id).await {
            Ok(current) if !etag.is_empty() && current.id == item_id && current.e_tag.as_deref() == Some(etag) => RemoteRevision::Present(etag.to_owned()),
            Err(DriveError::NotFound) if etag.is_empty() => RemoteRevision::Removed,
            Ok(_) | Err(DriveError::NotFound) => return Err(history_changed()),
            Err(error) => return Err(history_error(error)),
        };
        if files.version_restore_at(path).await? != Some((row, remote)) {
            return Err(history_changed());
        }
        let id = item_id.to_owned();
        let reviewed = RestoreOutcome::Reviewed { token: token.to_owned(), revision };
        if !parts.store.call(move |store| store.finish_version_restore(&id, reviewed)).await.map_err(store_error)? {
            return Err(history_changed());
        }
        poll.refresh();
        Ok(())
    }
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
