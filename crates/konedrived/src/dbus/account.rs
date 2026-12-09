use std::sync::Arc;

use tokio::task::JoinHandle;
use zbus::object_server::InterfaceRef;
use zbus::zvariant::ObjectPath;
use zbus::{interface, Connection};

use crate::account::{AccountService, UserCode};
use crate::account::state::AccountSnapshot;
use crate::dbus::fault::Result;
#[cfg(feature = "dev-tools")]
use crate::dbus::token_export::TokenExport;

/// A sign-in with a device code as the bus answers it: the code, where to enter it and how many
/// seconds it works for; empty strings and 0 when no sign-in was started.
fn told(code: Option<UserCode>) -> (String, String, u32) {
    code.map_or_else(Default::default, |code| (code.code, code.verification_uri, code.expires_in))
}

pub(crate) struct Account {
    service: Arc<AccountService>,
}

#[interface(name = "org.konedrive.Account")]
impl Account {
    async fn begin_sign_in(&self) -> Result<String> {
        Ok(self.service.begin_sign_in().await?)
    }

    /// `BeginSignIn` with a device code: the code to enter, where, and how many seconds it
    /// works for.
    #[zbus(out_args("user_code", "verification_uri", "expires_in"))]
    async fn begin_sign_in_with_device_code(&self) -> Result<(String, String, u32)> {
        Ok(told(Some(self.service.begin_sign_in_with_device_code().await?)))
    }

    async fn cancel_sign_in(&self) {
        self.service.cancel_sign_in().await;
    }

    async fn sign_out(&self) -> Result<()> {
        Ok(self.service.sign_out().await?)
    }

    async fn refresh_info(&self) {
        let service = Arc::clone(&self.service);
        tokio::spawn(async move { service.refresh_account_info().await });
    }

    /// The rules of a label (`konedrive_dbus::LABEL_RULE`); `InvalidArgs` otherwise.
    async fn set_label(&self, label: &str) -> Result<()> {
        Ok(self.service.set_label(label)?)
    }

    /// Switches the account's mode (`docs/design/accounts.md` §10); the URL of the sign-in the switch
    /// needs, empty when it needs none.
    #[zbus(out_args("sign_in_url"))]
    async fn set_mode(&self, mode: &str, force: bool) -> Result<String> {
        Ok(self.service.set_mode(mode, force).await?)
    }

    /// Changes the account's app registration (`docs/design/accounts.md` §8.1): the URL of the
    /// sign-in with it, empty for the registration the account has already.
    #[zbus(out_args("sign_in_url"))]
    async fn set_app_registration(&self, client_id: &str, tenant: &str) -> Result<String> {
        Ok(self.service.set_app_registration(client_id, tenant).await?)
    }

    /// `SetMode`, whose sign-in is with a device code: as `BeginSignInWithDeviceCode`
    /// answers, all empty and 0 when the switch needs no sign-in.
    #[zbus(out_args("user_code", "verification_uri", "expires_in"))]
    async fn set_mode_with_device_code(&self, mode: &str, force: bool) -> Result<(String, String, u32)> {
        Ok(told(self.service.set_mode_with_device_code(mode, force).await?))
    }

    /// `SetAppRegistration`, whose sign-in is with a device code: as
    /// `BeginSignInWithDeviceCode` answers, all empty and 0 for the registration the account
    /// has already.
    #[zbus(out_args("user_code", "verification_uri", "expires_in"))]
    async fn set_app_registration_with_device_code(&self, client_id: &str, tenant: &str) -> Result<(String, String, u32)> {
        Ok(told(self.service.set_app_registration_with_device_code(client_id, tenant).await?))
    }

    #[zbus(property)]
    async fn id(&self) -> String {
        self.service.id().to_string()
    }

    #[zbus(property)]
    async fn label(&self) -> String {
        self.service.state().get().label
    }

    /// The client ID of the account's own app registration; empty for konedrive's.
    #[zbus(property)]
    async fn client_id(&self) -> String {
        self.service.state().get().registration.own_client_id().to_owned()
    }

    /// The tenant its own app registration signs in at, as stored; empty for `common`.
    #[zbus(property)]
    async fn tenant(&self) -> String {
        self.service.state().get().registration.tenant().as_stored().to_owned()
    }

    /// The mode the account runs in (`docs/design/accounts.md` §10), not only the one `config.toml` asks
    /// for: `LastError` says why the two differ.
    #[zbus(property)]
    async fn mode(&self) -> String {
        self.service.mode().as_str().to_owned()
    }

    #[zbus(property)]
    async fn state(&self) -> String {
        self.service.state().get().state.as_str().to_owned()
    }

    #[zbus(property)]
    async fn last_error(&self) -> String {
        self.service.state().get().published_error()
    }

    /// The user asked for read-only while changes were unsent: the account is read-write
    /// still, sends them, and switches by itself when none is left.
    #[zbus(property)]
    async fn read_only_wanted(&self) -> bool {
        self.service.state().get().read_only_wish.is_some()
    }

    /// While `ReadOnlyWanted`: how many changes are still to send before the switch. 0 otherwise.
    #[zbus(property)]
    async fn unsent_before_read_only(&self) -> u64 {
        self.service.state().get().read_only_wish.map_or(0, |wish| wish.unsent)
    }

    #[zbus(property)]
    async fn display_name(&self) -> String {
        self.service.state().get().display_name
    }

    #[zbus(property)]
    async fn email(&self) -> String {
        self.service.state().get().email
    }

    #[zbus(property)]
    async fn quota_used(&self) -> u64 {
        self.service.state().get().quota.used
    }

    #[zbus(property)]
    async fn quota_total(&self) -> u64 {
        self.service.state().get().quota.total
    }

    /// Graph's `quota.remaining` as last read, less what went up since (`crate::account::quota`).
    #[zbus(property)]
    async fn quota_remaining(&self) -> u64 {
        self.service.state().get().quota.remaining
    }

    /// Graph's `quota.state` as last read: `normal`, `nearing`, `critical`, `exceeded`.
    #[zbus(property)]
    async fn quota_state(&self) -> String {
        self.service.state().get().quota.state
    }
}

/// Serves one account's `Account` (and, in a development build, `TokenExport`) at `path`, and turns its state changes into
/// `PropertiesChanged`; the task that sends them, to stop when the account goes.
///
/// At startup this runs before the bus name is claimed (`crate::daemon::startup::serve`), and
/// after the session was restored from the wallet: a D-Bus-activated client's first call is
/// never answered from stale, pre-restore state.
pub(crate) async fn export(connection: &Connection, path: &ObjectPath<'_>, service: Arc<AccountService>) -> zbus::Result<JoinHandle<()>> {
    // Captured before the interface is on the bus (not inside the task): otherwise a state
    // change landing in between would be absorbed into this baseline instead of being
    // emitted as a PropertiesChanged signal.
    let mut changes = service.state().subscribe();
    let mut previous = changes.borrow_and_update().clone();
    let server = connection.object_server();
    server.at(path, Account { service: Arc::clone(&service) }).await?;
    #[cfg(feature = "dev-tools")]
    server.at(path, TokenExport { service: Arc::clone(&service) }).await?;
    let iface = server.interface::<_, Account>(path).await?;
    Ok(tokio::spawn(async move {
        while changes.changed().await.is_ok() {
            let current = changes.borrow_and_update().clone();
            if let Err(e) = emit_changes(&iface, &previous, &current).await {
                tracing::warn!("cannot emit PropertiesChanged: {e}");
            }
            previous = current;
        }
    }))
}

/// Takes one account's `Account` and `TokenExport` off the bus (`Accounts.Remove`).
pub(crate) async fn unexport(connection: &Connection, path: &ObjectPath<'_>, partly: bool) -> zbus::Result<()> {
    use crate::dbus::export::{all_taken_off, take_off};
    all_taken_off([
        #[cfg(feature = "dev-tools")]
        take_off::<TokenExport>(connection, path, partly).await,
        take_off::<Account>(connection, path, partly).await,
    ])
}

async fn emit_changes(
    iface: &InterfaceRef<Account>,
    old: &AccountSnapshot,
    new: &AccountSnapshot,
) -> zbus::Result<()> {
    let emitter = iface.signal_emitter();
    let account = iface.get().await;
    if old.state != new.state {
        account.state_changed(emitter).await?;
    }
    if old.published_error() != new.published_error() {
        account.last_error_changed(emitter).await?;
    }
    if old.read_only_wish.is_some() != new.read_only_wish.is_some() {
        account.read_only_wanted_changed(emitter).await?;
    }
    if old.read_only_wish.map_or(0, |wish| wish.unsent) != new.read_only_wish.map_or(0, |wish| wish.unsent) {
        account.unsent_before_read_only_changed(emitter).await?;
    }
    if old.label != new.label {
        account.label_changed(emitter).await?;
    }
    if old.display_name != new.display_name {
        account.display_name_changed(emitter).await?;
    }
    if old.email != new.email {
        account.email_changed(emitter).await?;
    }
    if old.quota.used != new.quota.used {
        account.quota_used_changed(emitter).await?;
    }
    if old.quota.total != new.quota.total {
        account.quota_total_changed(emitter).await?;
    }
    if old.quota.remaining != new.quota.remaining {
        account.quota_remaining_changed(emitter).await?;
    }
    if old.quota.state != new.quota.state {
        account.quota_state_changed(emitter).await?;
    }
    if old.mode != new.mode {
        account.mode_changed(emitter).await?;
    }
    if old.registration.own_client_id() != new.registration.own_client_id() {
        account.client_id_changed(emitter).await?;
    }
    if old.registration.tenant() != new.registration.tenant() {
        account.tenant_changed(emitter).await?;
    }
    Ok(())
}
