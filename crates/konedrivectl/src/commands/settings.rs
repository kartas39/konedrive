use anyhow::anyhow;
use konedrivectl::text::refusals::{explain_account_error, AccountAction};
use konedrivectl::text::settings::{check_versions_text, on_battery_text, on_metered_text, proxy_text};

use crate::cli::SettingsCmd;
use crate::daemon::Daemon;

/// `settings`: the manager's `PauseOnMetered`, `OnBattery`, `Proxy` and `CheckVersions`, one of
/// each for every account.
pub(crate) async fn settings(daemon: &Daemon, command: SettingsCmd) -> anyhow::Result<()> {
    let manager = &daemon.manager;
    match command {
        SettingsCmd::OnMetered { choice: None } => println!("{}", on_metered_text(manager.pause_on_metered().await?)),
        SettingsCmd::OnMetered { choice: Some(choice) } => {
            let pause = choice == "pause";
            manager.set_pause_on_metered(pause).await.map_err(|e| anyhow!(explain_account_error(AccountAction::Settings, &e)))?;
            println!("{}", on_metered_text(pause));
        }
        SettingsCmd::OnBattery { choice: None } => println!("{}", on_battery_text(&manager.on_battery().await?)),
        SettingsCmd::OnBattery { choice: Some(choice) } => {
            manager.set_on_battery(&choice).await.map_err(|e| anyhow!(explain_account_error(AccountAction::Settings, &e)))?;
            println!("{}", on_battery_text(&choice));
        }
        SettingsCmd::Proxy { proxy } => {
            if let Some(proxy) = proxy {
                manager.set_proxy(&proxy).await.map_err(|e| anyhow!(explain_account_error(AccountAction::Settings, &e)))?;
            }
            // As the daemon keeps it: an address given is written back in its own form.
            println!("{}", proxy_text(&manager.proxy().await?, &manager.proxy_address().await?));
        }
        SettingsCmd::CheckVersions { choice: None } => println!("{}", check_versions_text(manager.check_versions().await?)),
        SettingsCmd::CheckVersions { choice: Some(choice) } => {
            let on = choice == "on";
            manager.set_check_versions(on).await.map_err(|e| anyhow!(explain_account_error(AccountAction::Settings, &e)))?;
            println!("{}", check_versions_text(on));
        }
    }
    Ok(())
}
