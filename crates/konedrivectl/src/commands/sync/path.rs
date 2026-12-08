//! The `sync` commands that take a path: `Files` finds the account by it.

use anyhow::{bail, Context as _};
use konedrive_dbus::accounts::FilesProxy;
use konedrivectl::text::files::{folders_unread_text, free_text, menu_text, pin_text, unpin_text, DOWNLOADED, FREED_UP, PLAIN_PREFIX};
use konedrivectl::text::formats::warning_text;

use super::explain::{absolute_str, explained_paths, fail_if_holders_unhealthy, PathAction};
use crate::cli::PathCmd;
use crate::commands::browser::{open_browser, spawn_browser};
use crate::daemon::Daemon;

pub(super) async fn path_command(daemon: &Daemon, command: PathCmd) -> anyhow::Result<()> {
    match command {
        PathCmd::Hydrate { path } => {
            let call = async |files: &FilesProxy<'_>, paths: &[&str]| files.hydrate(paths[0]).await;
            change(daemon, PathAction::Hydrate, &[path], call, |(), _| DOWNLOADED.to_owned()).await
        }
        PathCmd::Dehydrate { path } => {
            let call = async |files: &FilesProxy<'_>, paths: &[&str]| files.dehydrate(paths[0]).await;
            change(daemon, PathAction::Dehydrate, &[path], call, |(), _| FREED_UP.to_owned()).await
        }
        PathCmd::Pin { paths } => {
            let call = async |files: &FilesProxy<'_>, paths: &[&str]| files.pin(paths).await;
            change(daemon, PathAction::Pin, &paths, call, pin_text).await
        }
        PathCmd::Unpin { paths } => {
            let call = async |files: &FilesProxy<'_>, paths: &[&str]| files.unpin(paths).await;
            change(daemon, PathAction::Unpin, &paths, call, |unpinned, _| unpin_text(unpinned)).await
        }
        PathCmd::Free { paths } => {
            let call = async |files: &FilesProxy<'_>, paths: &[&str]| files.free_up(paths).await;
            change(daemon, PathAction::Free, &paths, call, |freed, _| free_text(&freed)).await
        }
        PathCmd::State { path } => {
            let files = FilesProxy::new(&daemon.connection).await?;
            println!("{}", files.item_state(&absolute_str(&path)?).await?);
            Ok(())
        }
        PathCmd::Menu { paths } => {
            let paths = paths.iter().map(|path| absolute_str(path)).collect::<anyhow::Result<Vec<String>>>()?;
            let refs: Vec<&str> = paths.iter().map(String::as_str).collect();
            let files = FilesProxy::new(&daemon.connection).await?;
            print!("{}", menu_text(&files.menu(&refs).await?));
            Ok(())
        }
        PathCmd::Open { path, print } => {
            let absolute = absolute_str(&path)?;
            let files = FilesProxy::new(&daemon.connection).await?;
            let result = files.web_url(&absolute).await;
            let url = explained_paths(daemon, PathAction::Open, std::slice::from_ref(&absolute), result).await?;
            println!("{url}");
            // Only an address of the web is handed to the opener, whatever answered.
            if !print && open_browser() && url.starts_with("https://") {
                spawn_browser(&url);
            }
            Ok(())
        }
        PathCmd::Versions { path } => {
            let path = absolute_str(&path)?;
            let files = daemon.unlimited_files().await?;
            let history = files.versions(&path).await.context("Could not read version history")?;
            print!("{}", konedrivectl::text::files::version_history_text(&history.versions));
            if !history.restore_blocked.is_empty() {
                eprintln!("{}", history.restore_blocked);
            }
            if !history.restore_hold.is_empty() {
                eprintln!("Use konedrivectl sync clear-restore-hold {path:?} after checking the history.");
            }
            Ok(())
        }
        PathCmd::ClearRestoreHold { path } => {
            let path = absolute_str(&path)?;
            let files = daemon.unlimited_files().await?;
            let history = files.versions(&path).await.context("Could not read version history")?;
            if history.restore_hold.is_empty() {
                bail!("No restore hold can be cleared through this path. {}", history.restore_blocked);
            }
            let prompt = if history.etag.is_empty() {
                format!("OneDrive no longer has {path:?}. Clear the restore hold after sync confirms the deletion?")
            } else {
                eprint!("{}", konedrivectl::text::files::version_history_text(&history.versions));
                format!("Clear the restore hold for {path:?} and resume sync with the current OneDrive revision {:?}?", history.etag)
            };
            eprintln!("If OneDrive did not confirm the restore, it may still complete later. Clearing the hold accepts the reviewed state; it does not confirm the restore has finished.");
            confirm_version_action(&prompt, "Rerun clear-restore-hold and answer the prompt to clear the hold.")?;
            files.clear_restore_hold(&path, &history.drive_id, &history.item_id, &history.etag, &history.restore_hold).await
                .context("Could not clear the restore hold")?;
            println!("Sync will resume after a fresh listing reconciles the OneDrive change.");
            Ok(())
        }
        PathCmd::RestoreVersion { path, version_id, yes } => restore_version(daemon, &path, &version_id, yes).await,
    }
}

async fn restore_version(daemon: &Daemon, path: &str, version_id: &str, yes: bool) -> anyhow::Result<()> {
    use std::io::IsTerminal as _;
    use konedrivectl::text::folder::{NO_TERMINAL_TO_ASK, QUESTION_NOT_ANSWERED};

    if !yes && !std::io::stdin().is_terminal() {
        bail!("{NO_TERMINAL_TO_ASK}");
    }
    let path = absolute_str(path)?;
    let files = daemon.unlimited_files().await?;
    let history = files.versions(&path).await.context("Could not read version history")?;
    if !history.restore_blocked.is_empty() {
        bail!("{}", history.restore_blocked);
    }
    if !history.versions.iter().any(|version| version.id == version_id) {
        bail!("Version {version_id:?} is not in this file's version history.");
    }
    if !yes {
        confirm_version_action(&format!("Restore version {version_id:?} of {path:?} in OneDrive? The current version will stay in history."), QUESTION_NOT_ANSWERED)?;
    }
    files.restore_version(&path, &history.drive_id, &history.item_id, &history.etag, version_id).await
        .context("Could not confirm the requested restore")?;
    println!("Restored version {version_id:?} in OneDrive. The local file will update through sync.");
    Ok(())
}

pub(super) fn confirm_version_action(prompt: &str, not_answered: &str) -> anyhow::Result<()> {
    use std::io::Write as _;
    use konedrivectl::text::folder::{decide_unsent_answer, UnsentAnswer, NOTHING_CHANGED};

    eprint!("{prompt} [y/N] ");
    std::io::stderr().flush().context("cannot write the question")?;
    let mut line = String::new();
    let read = std::io::stdin().read_line(&mut line).context("cannot read the answer")?;
    match decide_unsent_answer((read != 0).then_some(line.as_str())) {
        UnsentAnswer::GoOn => Ok(()),
        UnsentAnswer::NotAnswered => bail!("{not_answered}"),
        UnsentAnswer::Declined => Err(crate::Declined(NOTHING_CHANGED).into()),
    }
}

/// The one sequence of the commands that change what is here, by path: the paths `given`
/// are made absolute, `call` is made with them, a refusal is explained against the folder
/// that holds the path it is about, what was done is said (`said`, which is given how a
/// command suggested about these paths starts), and the command fails after all when a
/// folder that holds one of the paths needs attention. Once the call went through, what was
/// done is always said.
async fn change<T>(
    daemon: &Daemon,
    action: PathAction,
    given: &[String],
    call: impl AsyncFnOnce(&FilesProxy<'static>, &[&str]) -> zbus::Result<T>,
    said: impl FnOnce(T, &str) -> String,
) -> anyhow::Result<()> {
    let paths = given.iter().map(|path| absolute_str(path)).collect::<anyhow::Result<Vec<String>>>()?;
    let refs: Vec<&str> = paths.iter().map(String::as_str).collect();
    // Without the answer limit: a download is answered when the file is here, and a folder
    // kept or freed up when every file in it was gone through.
    let files = daemon.unlimited_files().await?;
    let result = call(&files, &refs).await;
    let done = explained_paths(daemon, action, &paths, result).await?;
    // The call went through: what was done is said whatever happens next. The folders are
    // read only for the account a suggested command names and for the check afterwards; if
    // they cannot be read, the command still succeeded, and says so with a warning.
    let folders = match daemon.folders().await {
        Ok(folders) => folders,
        Err(error) => {
            println!("{}", said(done, PLAIN_PREFIX));
            eprintln!("{}", warning_text(&folders_unread_text(&error.to_string())));
            return Ok(());
        }
    };
    // A command suggested about the paths (`sync transfers`) is one account's: the one the
    // paths are in, if they are in one.
    let mut holders: Vec<_> = paths.iter().filter_map(|path| folders.holder(path)).collect();
    holders.dedup_by(|a, b| a.root == b.root);
    let one = match holders.as_slice() {
        [one] => Some(*one),
        _ => None,
    };
    println!("{}", said(done, &folders.prefix(one)));
    fail_if_holders_unhealthy(&folders, &paths).await
}
