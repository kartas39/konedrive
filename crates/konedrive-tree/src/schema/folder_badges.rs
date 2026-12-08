//! Materialized counts for folder badges. A row change adjusts only its ancestors;
//! moving a directory carries its already-counted subtree to the new ancestors.
// test: folder_badge_counts_follow_moves_and_changes_at_any_depth
// test: a_store_of_version_31_backfills_folder_badges_in_place

use std::collections::BTreeMap;

use konedrive_fs::TEMPORARY_NAME_PREFIX;
use rusqlite::Connection;

use crate::item_store::{unsent, unsent_columns};
use crate::model::{ItemKind, NOT_ON_DISK};
use crate::{ItemReader, LocalItemId, TreeError, TreeStore};

const COUNTS: [&str; 4] = ["badge_online", "badge_unsent", "badge_blocked", "badge_downloading"];

/// What the item itself contributes, in the order of the four counts. A row with
/// no local parent contributes only if it is later shown again.
fn contributions(row: &str) -> [String; 4] {
    let file = format!("{row}kind = '{}' AND {row}onedrive_item_id IS NOT NULL", ItemKind::File.as_str());
    let unsent = format!(
        "({} AND {row}badge_plan != 2 AND NOT ({row}onedrive_item_id IS NULL AND ({row}is_name_ignored != 0 OR {row}is_below_ignored_directory != 0)))",
        unsent(row)
    );
    [
        format!("({file} AND {row}content_presence = '{NOT_ON_DISK}')"),
        unsent.clone(),
        format!("({unsent} AND ({row}badge_refused OR {row}badge_plan = 1))"),
        format!("({file} AND {row}badge_downloads > 0)"),
    ]
}

/// A temporary exchange name hides its whole subtree from the mount. Its row
/// still keeps what is below it, ready to be added back when it is visible.
fn shown_under_parent(row: &str) -> String {
    format!(
        "({row}local_parent_id IS NOT NULL AND substr(CAST({row}local_name AS BLOB), 1, {}) != CAST('{TEMPORARY_NAME_PREFIX}' AS BLOB))",
        TEMPORARY_NAME_PREFIX.len()
    )
}

fn adjust_ancestors(row: &str, sign: &str, values: &[String; 4], when: &str) -> String {
    let set = COUNTS.iter().zip(values).map(|(count, value)| format!("{count} = {count} {sign} ({value})")).collect::<Vec<_>>().join(", ");
    format!(
        "UPDATE items SET {set} WHERE local_item_id IN (
             WITH RECURSIVE above(id) AS (
                 SELECT {row}local_parent_id WHERE {shown} AND ({when})
                 UNION ALL
                 SELECT i.local_parent_id FROM items i JOIN above a ON i.local_item_id = a.id
                    WHERE {parent_shown}
             ) SELECT id FROM above
         );",
        shown = shown_under_parent(row),
        parent_shown = shown_under_parent("i."),
    )
}

fn install_triggers(conn: &Connection) -> rusqlite::Result<()> {
    let old = contributions("OLD.");
    let new = contributions("NEW.");
    let changed = old.iter().zip(&new).map(|(old, new)| format!("{old} != {new}")).collect::<Vec<_>>().join(" OR ");
    let parent_changed = format!("OLD.local_parent_id IS NOT NEW.local_parent_id OR {} != {}", shown_under_parent("OLD."), shown_under_parent("NEW."));
    let moved = |row: &str, own: &[String; 4]| {
        std::array::from_fn(|i| format!("{} + CASE WHEN {parent_changed} THEN {row}{} ELSE 0 END", own[i], COUNTS[i]))
    };
    conn.execute_batch(&format!(
        "CREATE TRIGGER items_badges_insert AFTER INSERT ON items BEGIN {insert} END;
         CREATE TRIGGER items_badges_delete AFTER DELETE ON items BEGIN {delete} END;
         CREATE TRIGGER items_badges_update AFTER UPDATE OF {columns}, content_presence, onedrive_item_id,
             is_name_ignored, is_below_ignored_directory, badge_plan, badge_refused, badge_downloads ON items
             WHEN {parent_changed} OR {changed}
             BEGIN {subtract} {add} END;

         CREATE TRIGGER memory_badges_insert AFTER INSERT ON step_memory BEGIN
             UPDATE items SET badge_refused = (NEW.refusal_reason IS NOT NULL) WHERE local_item_id = NEW.local_item_id;
         END;
         CREATE TRIGGER memory_badges_update AFTER UPDATE OF refusal_reason ON step_memory
             WHEN OLD.refusal_reason IS NOT NEW.refusal_reason BEGIN
             UPDATE items SET badge_refused = (NEW.refusal_reason IS NOT NULL) WHERE local_item_id = NEW.local_item_id;
         END;
         CREATE TRIGGER memory_badges_delete AFTER DELETE ON step_memory
             WHEN OLD.refusal_reason IS NOT NULL BEGIN
             UPDATE items SET badge_refused = 0 WHERE local_item_id = OLD.local_item_id;
         END;",
        columns = unsent_columns(),
        insert = adjust_ancestors("NEW.", "+", &new, &new.join(" OR ")),
        delete = adjust_ancestors("OLD.", "-", &old, &old.join(" OR ")),
        subtract = adjust_ancestors("OLD.", "-", &moved("OLD.", &old), "1"),
        add = adjust_ancestors("NEW.", "+", &moved("NEW.", &new), "1"),
    ))
}

/// Shared by a new store and the in-place upgrade of an older store.
pub(super) fn install(conn: &Connection, backfill: bool) -> rusqlite::Result<()> {
    for name in COUNTS.into_iter().chain(["badge_refused", "badge_plan", "badge_downloads"]) {
        conn.execute_batch(&format!("ALTER TABLE items ADD COLUMN {name} INTEGER NOT NULL DEFAULT 0 CHECK ({name} >= 0);"))?;
    }
    conn.execute_batch(
        "CREATE INDEX items_badge_plan ON items(local_item_id) WHERE badge_plan != 0;
         CREATE INDEX items_badge_downloads ON items(local_item_id) WHERE badge_downloads != 0;"
    )?;
    if backfill {
        conn.execute_batch(
            "UPDATE items SET badge_refused = 1 WHERE local_item_id IN
                 (SELECT local_item_id FROM step_memory WHERE refusal_reason IS NOT NULL);"
        )?;
        let [online, unsent, blocked, _] = contributions("i.");
        conn.execute_batch(&format!(
            "WITH RECURSIVE above(id, online, unsent, blocked) AS (
                 SELECT i.local_parent_id, {online}, {unsent}, {blocked} FROM items i
                     WHERE {shown} AND ({online} OR {unsent})
                 UNION ALL
                 SELECT i.local_parent_id, a.online, a.unsent, a.blocked
                     FROM above a JOIN items i ON i.local_item_id = a.id WHERE {shown}
             ), counts AS (
                 SELECT id, sum(online) online, sum(unsent) unsent, sum(blocked) blocked FROM above GROUP BY id
             )
             UPDATE items SET badge_online = counts.online, badge_unsent = counts.unsent, badge_blocked = counts.blocked
                 FROM counts WHERE local_item_id = counts.id;",
            shown = shown_under_parent("i."),
        ))?;
    }
    install_triggers(conn)
}


/// Descendants of a directory, counted in the same transaction as changes to their rows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FolderBadgeCounts {
    pub online_only: i64,
    pub unsent: i64,
    pub blocked: i64,
    pub downloading: i64,
}

/// Only exceptional upload answers are projected onto the rows. The normal case is
/// determined by the local and synced versions and does not wait for a plan.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FolderBadgePlanMark {
    Blocked = 1,
    Excluded = 2,
}

impl ItemReader<'_> {
    /// Reads the materialized counts by the directory's key, without enumerating its contents.
    pub fn folder_badge_counts(&self, directory: LocalItemId) -> Result<FolderBadgeCounts, TreeError> {
        Ok(self.conn().prepare_cached(
            "SELECT badge_online, badge_unsent, badge_blocked, badge_downloading FROM items WHERE local_item_id = ?1"
        )?.query_row([directory.as_i64()], |row| Ok(FolderBadgeCounts {
            online_only: row.get(0)?,
            unsent: row.get(1)?,
            blocked: row.get(2)?,
            downloading: row.get(3)?,
        }))?)
    }
}

impl TreeStore {
    /// Replaces the last plan's exceptional marks and returns the items whose mark changed.
    pub fn set_folder_badge_plan(&mut self, marks: BTreeMap<LocalItemId, FolderBadgePlanMark>) -> Result<Vec<LocalItemId>, TreeError> {
        let tx = self.conn.transaction()?;
        let mut changed = Vec::new();
        {
            let mut select = tx.prepare_cached("SELECT local_item_id, badge_plan FROM items WHERE badge_plan != 0")?;
            let old = select.query_map([], |row| Ok((LocalItemId::new(row.get(0)?), row.get::<_, i64>(1)?)))?
                .collect::<Result<BTreeMap<_, _>, _>>()?;
            let mut update = tx.prepare_cached("UPDATE items SET badge_plan = ?2 WHERE local_item_id = ?1")?;
            for &item in old.keys() {
                if !marks.contains_key(&item) {
                    update.execute((item.as_i64(), 0))?;
                    changed.push(item);
                }
            }
            for (item, mark) in marks {
                if old.get(&item) != Some(&(mark as i64)) && update.execute((item.as_i64(), mark as i64))? != 0 {
                    changed.push(item);
                }
            }
        }
        tx.commit()?;
        Ok(changed)
    }

    /// Tracks distinct whole-file downloads; two revisions of the same item may overlap.
    pub fn adjust_folder_badge_downloads(&mut self, item: LocalItemId, delta: i64) -> Result<(), TreeError> {
        self.conn.prepare_cached("UPDATE items SET badge_downloads = max(0, badge_downloads + ?2) WHERE local_item_id = ?1")?
            .execute((item.as_i64(), delta))?;
        Ok(())
    }
}

/// A previous daemon's plan and downloads do not survive its process. The two
/// partial indexes make clearing these projections cheap after a clean stop too.
pub(super) fn clear_transient(conn: &Connection) -> Result<(), TreeError> {
    let tx = conn.unchecked_transaction()?;
    tx.execute_batch(
        "UPDATE items SET badge_plan = 0 WHERE badge_plan != 0;
         UPDATE items SET badge_downloads = 0 WHERE badge_downloads != 0;"
    )?;
    tx.commit()?;
    Ok(())
}
