//! What Issues shows of the account chosen: [`data`] and its lists. Can't Upload, by what can
//! be done about each reason; Kept Both Versions; Can't Be Shown in the Folder.

use slint::{ModelRc, SharedString, VecModel};

use crate::account_record::{AccountRecord, READ_WRITE};
use crate::status_view::upload_reason_text;
use crate::{data_size, folder_text, time_text, ConflictRow, FileRow, IssuesData, PerFileRow, ReasonRow, RestoreHoldRow, RestoreReviewData};

/// How many entries of Can't Be Shown in the Folder are listed; the rest are counted.
pub const SKIPPED_SHOWN: usize = 200;

/// "and 3 more", or nothing.
fn more(total: usize, shown: usize) -> String {
    if total > shown {
        format!("and {} more", total - shown)
    } else {
        String::new()
    }
}

/// Issues' texts.
pub fn data(record: Option<&AccountRecord>) -> IssuesData {
    let Some(record) = record else { return IssuesData { nothing: true, ..IssuesData::default() } };
    IssuesData {
        sync_error: record.sync_error.as_str().into(),
        nothing: !cant_upload(Some(record)) && record.conflict_count == 0 && record.folder.skipped_count == 0 && record.restore_holds.rows.is_empty() && record.restore_holds.selected.is_empty() && record.restore_holds.message.is_empty(),
        conflicts_more: more(record.conflicts_total, record.conflicts.len()).into(),
        skipped_more: more(record.skipped.len(), SKIPPED_SHOWN).into(),
    }
}

/// Whether anything is listed under Can't Upload.
pub fn cant_upload(record: Option<&AccountRecord>) -> bool {
    record.is_some_and(|record| record.not_uploaded.summary.iter().any(|row| row.group != "waiting"))
}

/// The reasons one action fixes, each a line with its buttons.
pub fn one_action(record: Option<&AccountRecord>) -> Vec<ReasonRow> {
    let Some(record) = record else { return Vec::new() };
    record
        .not_uploaded
        .summary
        .iter()
        .filter(|row| row.group == "one-action")
        .map(|row| {
            let why = upload_reason_text(&row.reason);
            ReasonRow {
                text: if row.count == 1 { format!("1 change: {why}") } else { format!("{} changes: {why}", row.count) }.into(),
                size: if row.bytes > 0 { data_size::text(row.bytes) } else { String::new() }.into(),
                space: ["quota-exceeded", "waiting-for-space", "too-big"].contains(&row.reason.as_str()),
                forbidden: row.reason == "forbidden",
            }
        })
        .collect()
}

/// The reasons whose files each need something: their files listed once a reason is opened.
pub fn per_file(record: Option<&AccountRecord>) -> Vec<PerFileRow> {
    let Some(record) = record else { return Vec::new() };
    let not_uploaded = &record.not_uploaded;
    not_uploaded
        .summary
        .iter()
        .filter(|row| row.group == "per-file")
        .map(|row| {
            let open = not_uploaded.shown.contains(&row.reason);
            let files = not_uploaded.files.get(&row.reason).filter(|_| open);
            let rows: Vec<FileRow> = files
                .map(|files| {
                    files
                        .items
                        .iter()
                        .map(|item| FileRow {
                            path: item.path.as_str().into(),
                            // The service's own words for a refused one.
                            why: if item.reason != row.reason { upload_reason_text(&item.reason) } else { "Show in folder".to_owned() }
                                .into(),
                        })
                        .collect()
                })
                .unwrap_or_default();
            let total = files.map_or(0, |files| files.total as usize);
            let why = upload_reason_text(&row.reason);
            PerFileRow {
                reason: row.reason.as_str().into(),
                text: if row.count == 1 { format!("1 file: {why}") } else { format!("{} files: {why}", row.count) }.into(),
                open,
                more: more(total, rows.len()).into(),
                files: ModelRc::new(VecModel::from(rows)),
            }
        })
        .collect()
}

/// The files whose both versions were kept.
pub fn conflicts(record: Option<&AccountRecord>, now: i64) -> Vec<ConflictRow> {
    let Some(record) = record else { return Vec::new() };
    record
        .conflicts
        .iter()
        .map(|row| ConflictRow {
            name: folder_text::name(&row.original).into(),
            folder: format!("In {}", folder_text::parent(&row.original)).into(),
            copy: format!(
                "Changed here and in OneDrive: OneDrive's version keeps the name, yours is {}",
                folder_text::name(&row.kept)
            )
            .into(),
            kept: format!("Kept {}", time_text::text(row.at, now)).into(),
            original_path: row.original.as_str().into(),
            copy_path: row.kept.as_str().into(),
        })
        .collect()
}

/// The holds can be reviewed by ID even if the file no longer has a local path.
pub fn restore_holds(record: Option<&AccountRecord>) -> Vec<RestoreHoldRow> {
    let Some(record) = record else { return Vec::new() };
    record.restore_holds.rows.iter().map(|hold| RestoreHoldRow {
        id: hold.id.as_str().into(),
        path: hold.path.as_str().into(),
        removing: hold.removing,
    }).collect()
}

pub fn restore_review(record: Option<&AccountRecord>) -> RestoreReviewData {
    let Some(record) = record else { return RestoreReviewData::default() };
    let holds = &record.restore_holds;
    let mut data = RestoreReviewData {
        selected: holds.selected.as_str().into(),
        busy: holds.busy,
        message: holds.message.as_str().into(),
        failed: holds.failed,
        ..RestoreReviewData::default()
    };
    let Some(review) = &holds.review else { return data };
    let mismatch = review.kind == "mismatch" && !review.etag.is_empty();
    let removing = review.removing;
    let summary = match review.kind.as_str() {
        "mismatch" => "OneDrive's live revision disagrees with sync. This file is still on hold.",
        "unavailable" => "OneDrive did not identify a revision to review. Try again after sync checks OneDrive.",
        _ if review.etag.is_empty() => "OneDrive no longer has this file. Sync will continue after a fresh listing confirms it is gone.",
        _ if removing => "Clearing the hold lets sync send the queued deletion to OneDrive.",
        _ => "Sync will continue after a fresh listing confirms the reviewed OneDrive revision.",
    };
    let warning = match review.kind.as_str() {
        "unconfirmed" => "OneDrive may still apply the restore later. Clearing the hold does not confirm that the restore finished.",
        "listing" => "OneDrive did not return a revision for this file. The revision shown is from a completed sync listing.",
        "mismatch" if removing => "Using the OneDrive copy cancels the queued deletion.",
        "mismatch" => "Move any unsynced local edits out of this folder before using the live copy.",
        _ => "",
    };
    data.ready = true;
    data.path = review.path.as_str().into();
    data.summary = summary.into();
    data.warning = warning.into();
    data.can_clear = matches!(review.kind.as_str(), "unconfirmed" | "confirmed" | "listing" | "removed");
    data.can_use_live = mismatch;
    data.can_replace = mismatch && !removing && record.account.mode == READ_WRITE && !review.versions.is_empty();
    data
}

pub fn restore_versions(record: Option<&AccountRecord>) -> Vec<SharedString> {
    let Some(review) = record.and_then(|record| record.restore_holds.review.as_ref()) else { return Vec::new() };
    review.versions.iter().map(|version| {
        let mut details = vec![version.id.clone()];
        details.extend([&version.modified_at, &version.modified_by].into_iter().filter(|value| !value.is_empty()).cloned());
        if let Ok(size) = u64::try_from(version.size) {
            details.push(data_size::text(size));
        }
        SharedString::from(details.join(" · "))
    }).collect()
}

/// What OneDrive has that the folder can't show, the first [`SKIPPED_SHOWN`] of it.
pub fn skipped(record: Option<&AccountRecord>) -> Vec<FileRow> {
    let Some(record) = record else { return Vec::new() };
    record
        .skipped
        .iter()
        .take(SKIPPED_SHOWN)
        .map(|row| FileRow { path: row.path.as_str().into(), why: row.why.as_str().into() })
        .collect()
}

/// One count per thing that changes what Can't Upload lists: a full OneDrive and the files too
/// big for it change reasons, not the pending count.
pub fn counts(record: &AccountRecord) -> [u64; 5] {
    let queue = &record.queue;
    [
        u64::from(queue.pending_count),
        u64::from(queue.blocked_count),
        u64::from(queue.quota_full),
        u64::from(queue.space_waiting_count),
        u64::from(queue.too_big_count),
    ]
}

/// The number on Issues in the sidebar: both versions kept, and the changes that need the user
/// to go up.
pub fn badge(record: Option<&AccountRecord>) -> i32 {
    record.map_or(0, |record| (record.conflict_count + record.queue.blocked_count) as i32 + record.restore_holds.rows.len() as i32)
}

#[cfg(test)]
mod tests;
