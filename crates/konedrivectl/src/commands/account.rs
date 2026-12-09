use std::time::Duration;

use anyhow::{anyhow, bail, Context as _};
use konedrive_dbus::accounts::AccountProxy;
use konedrive_dbus::Refusal;
use konedrivectl::choice::{choose, Source};
use konedrivectl::text::accounts::{account_list_text, removed_text};
use konedrivectl::text::formats::warning_text;
use konedrivectl::text::refusals::{explain_account_error, explain_sync_error, AccountAction, Context, SyncAction};
use konedrivectl::text::status::{
    decide_read_only_asked, mode_shown_text, read_only_asked_text, registration_shown_text, ALREADY_ON_REGISTRATION,
    REGISTRATION_CHANGED, SWITCH_CANCELLED,
};

use super::browser::{open_browser, spawn_browser};
use super::login::SIGN_IN_WAIT;
use crate::cli::AccountCmd;
use crate::daemon::Daemon;
use crate::{read, wait};

pub(crate) async fn account(daemon: &Daemon, option: Option<&str>, command: AccountCmd) -> anyhow::Result<()> {
    match command {
        AccountCmd::Mode { mode, force } => return account_mode(daemon, option, mode.as_deref(), force).await,
        AccountCmd::AppRegistration { client_id, tenant, konedrive } => {
            let asked = match (client_id, konedrive) {
                (Some(client_id), _) => Some((client_id, tenant.unwrap_or_default())),
                (None, true) => Some((String::new(), String::new())),
                (None, false) => None,
            };
            return app_registration(daemon, option, asked).await;
        }
        AccountCmd::List => {
            let mut rows = Vec::new();
            for path in daemon.manager.list().await? {
                match read::account_row(daemon, &path).await {
                    Ok(row) => rows.push(row),
                    // Removed while this ran.
                    Err(e) if Refusal::says_gone(&e) => {}
                    Err(e) => return Err(e.into()),
                }
            }
            print!("{}", account_list_text(&rows));
            let trouble = daemon.manager.last_error().await?;
            if !trouble.is_empty() {
                eprintln!("{}", warning_text(&trouble));
            }
        }
        AccountCmd::Add { mode, client_id, tenant } => {
            return super::add::add(daemon, &mode, client_id.as_deref(), tenant.as_deref()).await;
        }
        AccountCmd::Rename { named, label } => {
            let accounts = daemon.accounts().await?;
            daemon.check_loaded(&accounts).await?;
            let target = choose(&accounts, Some((&named, Source::Argument)))?;
            let proxy = daemon.account(&target.path).await?;
            let result = proxy.set_label(&label).await;
            let action = AccountAction::Rename(&target.label, &label);
            result.map_err(|e| anyhow!(explain_account_error(action, &e)))?;
            println!("Renamed {} to {}.", target.label, label.trim());
        }
        AccountCmd::Remove { named, yes } => {
            let accounts = daemon.accounts().await?;
            daemon.check_loaded(&accounts).await?;
            let target = choose(&accounts, Some((&named, Source::Argument)))?;
            let sync = daemon.sync(&target.path).await?;
            let folder = sync.folder.path().await.unwrap_or_default();
            // Never refused for what is unsent: the user is told what stays only here, and may leave it.
            super::sync::folder::warn_of_unsent_changes(&sync, yes).await?;
            // Without the answer limit: answered once the account's folder is forgotten.
            let result = daemon.unlimited_manager().await?.remove(&target.path.as_ref()).await;
            if let Err(error) = result {
                let source = sync.folder.source().await.unwrap_or_default();
                let context = Context { root: &folder, source: &source, ..Default::default() };
                let action = SyncAction::Remove(&target.label);
                bail!("{}", explain_sync_error(action, &error, context));
            }
            print!("{}", removed_text(&target.label, &folder));
        }
    }
    Ok(())
}

/// `account mode` (`docs/design/writes.md` §2): the chosen account's mode, or a switch. A switch to
/// read-write opens the sign-in the daemon answers with, as `login` does, and waits until the
/// account is read-write or says why it is not.
async fn account_mode(daemon: &Daemon, option: Option<&str>, mode: Option<&str>, force: bool) -> anyhow::Result<()> {
    let chosen = daemon.chosen(option).await?;
    let (label, tag, prefix) = (chosen.account.label.clone(), chosen.tag(), chosen.prefix());
    let proxy = daemon.account(&chosen.account.path).await?;
    let Some(mode) = mode else {
        print!("{}", mode_shown_text(&tag, &prefix, &proxy.mode().await?, crate::read::read_only_wish(&proxy).await?, &proxy.last_error().await?));
        return Ok(());
    };
    // Read before the call: read-write asked of an account that waits to switch cancels the switch.
    let was_switching = proxy.read_only_wanted().await?;
    let result = proxy.set_mode(mode, force).await;
    let url = result.map_err(|e| anyhow!(explain_account_error(AccountAction::SetMode(&label, mode, &prefix), &e)))?;
    if mode == "read-only" {
        // Not refused while changes are unsent: the account says whether it switched or waits.
        // Uncached, as `login`'s: what the account says now, not what it said before the call.
        let after = AccountProxy::builder(&daemon.connection)
            .path(chosen.account.path.clone())?
            .cache_properties(zbus::proxy::CacheProperties::No)
            .build()
            .await?;
        let asked = decide_read_only_asked(&after.mode().await?, crate::read::read_only_wish(&after).await?);
        print!("{}", read_only_asked_text(&tag, &prefix, asked));
        return Ok(());
    }
    if url.is_empty() {
        println!("{tag}{}", if was_switching { SWITCH_CANCELLED } else { "Already read-write." });
        return Ok(());
    }
    if open_browser() {
        println!(
            "Opening the Microsoft sign-in page in your browser, to allow konedrive to change the files \
             of {label} in OneDrive. If it does not open, visit:\n\n  {url}\n"
        );
        spawn_browser(&url);
    } else {
        println!(
            "To allow konedrive to change the files of {label} in OneDrive, sign in on the Microsoft \
             sign-in page. Open this address in a browser:\n\n  {url}\n"
        );
    }
    // Uncached, as `login`'s: the wait polls `Mode` directly.
    let wait_proxy = AccountProxy::builder(&daemon.connection)
        .path(chosen.account.path.clone())?
        .cache_properties(zbus::proxy::CacheProperties::No)
        .build()
        .await?;
    tokio::select! {
        result = tokio::time::timeout(Duration::from_secs(6 * 60), wait::wait_for_read_write(&wait_proxy)) => {
            result.context("timed out")??;
        }
        _ = tokio::signal::ctrl_c() => {
            proxy.cancel_sign_in().await?;
            bail!("cancelled; {label} stays read-only");
        }
    }
    println!("{tag}Read-write: the folder's files can be changed.");
    Ok(())
}

/// `account app-registration` (`docs/design/accounts.md` §8.1): the app registration the chosen
/// account signs in with, or a change to `asked`, a client ID and a tenant, two empty strings
/// for KOneDrive's own. A change opens the sign-in the daemon answers with, as `login` does,
/// and waits until the account has the new registration or says why it has not.
async fn app_registration(daemon: &Daemon, option: Option<&str>, asked: Option<(String, String)>) -> anyhow::Result<()> {
    let chosen = daemon.chosen(option).await?;
    let (label, tag) = (chosen.account.label.clone(), chosen.tag());
    // Uncached: the wait polls `ClientId`, `Tenant` and `LastError` directly.
    let proxy = AccountProxy::builder(&daemon.connection)
        .path(chosen.account.path.clone())?
        .cache_properties(zbus::proxy::CacheProperties::No)
        .build()
        .await?;
    let before = (proxy.client_id().await?, proxy.tenant().await?);
    let Some((client_id, tenant)) = asked else {
        print!("{}", registration_shown_text(&tag, &before.0, &before.1));
        return Ok(());
    };
    let result = proxy.set_app_registration(&client_id, &tenant).await;
    let url = result.map_err(|e| anyhow!(explain_account_error(AccountAction::SetAppRegistration(&label), &e)))?;
    if url.is_empty() {
        println!("{tag}{ALREADY_ON_REGISTRATION}");
        return Ok(());
    }
    if open_browser() {
        println!(
            "Opening the Microsoft sign-in page in your browser, to sign {label} in with the new app registration. \
             If it does not open, visit:\n\n  {url}\n"
        );
        spawn_browser(&url);
    } else {
        println!(
            "To change the app registration of {label}, sign in on the Microsoft sign-in page. Open this address \
             in a browser:\n\n  {url}\n"
        );
    }
    tokio::select! {
        result = tokio::time::timeout(SIGN_IN_WAIT, wait::wait_for_app_registration(&proxy, &before)) => {
            result.context("timed out")??;
        }
        _ = tokio::signal::ctrl_c() => {
            proxy.cancel_sign_in().await?;
            bail!("cancelled; {label} keeps its app registration");
        }
    }
    println!("{tag}{REGISTRATION_CHANGED}");
    Ok(())
}
