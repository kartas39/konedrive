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
