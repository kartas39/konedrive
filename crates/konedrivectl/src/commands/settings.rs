use anyhow::anyhow;
use konedrivectl::text::refusals::{explain_account_error, AccountAction};
use konedrivectl::text::settings::{on_battery_text, on_metered_text};

use crate::cli::SettingsCmd;
use crate::daemon::Daemon;

/// `settings`: the manager's `PauseOnMetered` and `OnBattery`, one pair for every account.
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
    }
    Ok(())
}
