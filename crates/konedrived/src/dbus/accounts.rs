use std::sync::Arc;

use zbus::object_server::SignalEmitter;
use zbus::zvariant::{ObjectPath, OwnedObjectPath};
use zbus::{interface, Connection};

use crate::config::{AppRegistration, Mode};
use crate::dbus::fault::Fault;
use konedrive_dbus::Refusal;
use crate::daemon::manager::AccountManager;

/// `org.konedrive.Accounts` (`dbus/org.konedrive.Accounts.xml`).
pub struct Accounts {
    pub(crate) manager: Arc<AccountManager>,
}

/// What a sign-in for a new account is asked for: the app registration `client_id` at
/// `tenant`, and `mode`. Refused `InvalidArgs` for what is no registration or no mode.
fn new_account(client_id: &str, tenant: &str, mode: &str) -> Result<(AppRegistration, Mode), Fault> {
    let registration = AppRegistration::parse(client_id, tenant).map_err(|why| Fault::refused(Refusal::InvalidArgs, why))?;
    let mode = Mode::parse(mode)
        .ok_or_else(|| Fault::refused(Refusal::InvalidArgs, format!("{mode:?} is not a mode: read-only or read-write")))?;
    Ok((registration, mode))
}

#[interface(name = "org.konedrive.Accounts")]
impl Accounts {
    /// A new account by signing in with the app registration `client_id` at `tenant`, two
    /// empty strings for konedrive's own, in `mode`, `read-only` or `read-write`: the
    /// sign-in's number and the URL to open. How it ends:
    /// [`sign_in_finished`](Self::sign_in_finished).
    #[zbus(out_args("sign_in", "url"))]
    async fn sign_in(
        &self,
        client_id: &str,
        tenant: &str,
        mode: &str,
        #[zbus(connection)] connection: &Connection,
    ) -> Result<(u32, String), Fault> {
        let (registration, mode) = new_account(client_id, tenant, mode)?;
        Ok(self.manager.sign_in(connection, registration, mode).await?)
    }

    /// [`sign_in`](Self::sign_in) with a device code: the sign-in's number, the code to enter,
    /// where, and how many seconds it works for. It ends as `sign_in`'s does.
    #[zbus(out_args("sign_in", "user_code", "verification_uri", "expires_in"))]
    async fn sign_in_with_device_code(
        &self,
        client_id: &str,
        tenant: &str,
        mode: &str,
        #[zbus(connection)] connection: &Connection,
    ) -> Result<(u32, String, String, u32), Fault> {
        let (registration, mode) = new_account(client_id, tenant, mode)?;
        let (number, code) = self.manager.sign_in_with_device_code(connection, registration, mode).await?;
        Ok((number, code.code, code.verification_uri, code.expires_in))
    }

    /// Cancels the sign-in `sign_in`: whether this call ended it. `false` for a number
    /// that is not under way, a sign-in whose account is being made included.
    #[zbus(out_args("cancelled"))]
    async fn cancel_sign_in(&self, sign_in: u32) -> bool {
        self.manager.cancel_sign_in(sign_in).await
    }

    /// How the sign-in `sign_in` ended (`konedrive_dbus::sign_in`), once for each: the
    /// account it made, or the one that has the drive already; `/` otherwise.
    #[zbus(signal)]
    pub async fn sign_in_finished(emitter: &SignalEmitter<'_>, sign_in: u32, outcome: &str, message: &str, account: ObjectPath<'_>) -> zbus::Result<()>;

    async fn remove(
        &self,
        account: ObjectPath<'_>,
        #[zbus(connection)] connection: &Connection,
        #[zbus(signal_emitter)] emitter: SignalEmitter<'_>,
    ) -> Result<(), Fault> {
        self.manager.remove(&account, connection).await?;
        self.list_changed(&emitter).await?;
        Ok(())
    }

    /// Whether every account holds back on a metered connection; written to `config.toml`.
    async fn set_pause_on_metered(&self, on: bool, #[zbus(signal_emitter)] emitter: SignalEmitter<'_>) -> Result<(), Fault> {
        self.manager.set_pause_on_metered(on).await?;
        self.pause_on_metered_changed(&emitter).await?;
        Ok(())
    }

    /// What every account does on battery: `sync`, `power-saver` or `pause`; refused
    /// `InvalidArgs` otherwise. Written to `config.toml`.
    async fn set_on_battery(&self, choice: &str, #[zbus(signal_emitter)] emitter: SignalEmitter<'_>) -> Result<(), Fault> {
        self.manager.set_on_battery(choice).await?;
        self.on_battery_changed(&emitter).await?;
        Ok(())
    }

    /// Which proxy every connection goes through: `system`, `none`, `manual` for the address
    /// kept, or an address, which is kept from then on; refused `InvalidArgs` with the reason
    /// otherwise. Written to `config.toml`, and taken at once.
    async fn set_proxy(&self, proxy: &str, #[zbus(signal_emitter)] emitter: SignalEmitter<'_>) -> Result<(), Fault> {
        self.manager.set_proxy(proxy).await?;
        self.proxy_changed(&emitter).await?;
        self.proxy_address_changed(&emitter).await?;
        Ok(())
    }

    /// Whether the service asks GitHub once a day for a newer release: written to
    /// `config.toml`, and taken at once. Turned off, `NewerRelease` is emptied.
    async fn set_check_versions(&self, on: bool, #[zbus(signal_emitter)] emitter: SignalEmitter<'_>) -> Result<(), Fault> {
        self.manager.set_check_versions(on).await?;
        self.check_versions_changed(&emitter).await?;
        Ok(())
    }

    #[zbus(property)]
    async fn list(&self) -> Vec<OwnedObjectPath> {
        self.manager.paths()
    }

    #[zbus(property)]
    async fn pause_on_metered(&self) -> bool {
        self.manager.hold_settings().pause_on_metered
    }

    #[zbus(property)]
    async fn on_battery(&self) -> String {
        self.manager.hold_settings().on_battery.as_str().to_owned()
    }

    /// `system`, `none` or `manual`.
    #[zbus(property)]
    async fn proxy(&self) -> String {
        self.manager.proxy().setting().choice().to_owned()
    }

    /// The manual proxy's address, kept while `Proxy` is `system` or `none` too; empty when
    /// none was given.
    #[zbus(property)]
    async fn proxy_address(&self) -> String {
        self.manager.kept_proxy_address().map(|address| address.to_string()).unwrap_or_default()
    }

    #[zbus(property)]
    async fn check_versions(&self) -> bool {
        self.manager.check_versions()
    }

    /// A release newer than the running service: its version and its page; both empty when
    /// there is none, or the check is off.
    #[zbus(property)]
    async fn newer_release(&self) -> (String, String) {
        self.manager.newer_release().map(|newer| (newer.version, newer.page)).unwrap_or_default()
    }

    #[zbus(property)]
    async fn last_error(&self) -> String {
        self.manager.config.last_error()
    }

    /// This build's version (`konedrive_dbus::version`).
    #[zbus(property(emits_changed_signal = "const"))]
    async fn version(&self) -> String {
        konedrive_dbus::version::VERSION.to_owned()
    }

    /// The full hash of this build's commit, or `unknown`.
    #[zbus(property(emits_changed_signal = "const"))]
    async fn commit(&self) -> String {
        konedrive_dbus::version::COMMIT.to_owned()
    }
}
