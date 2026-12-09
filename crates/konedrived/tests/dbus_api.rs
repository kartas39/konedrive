//! `org.konedrive.Account` over a private test bus, on the account object the manager
//! exports (`/org/konedrive/Accounts/<id>`); the client id is `Accounts`'s.

mod common;

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use common::*;
use futures_util::{Stream, StreamExt};
use konedrive_dbus::accounts::{AccountProxy, AccountsProxy};
use konedrive_dbus::testing::TestBus;
use konedrive_dbus::ACCOUNT_INTERFACE_NAME;
use konedrived::account::secret::Slot;
use konedrived::account::testing::MemoryWallet;
use konedrived::config::AccountId;
use wiremock::MockServer;

const XML: &str = include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../dbus/org.konedrive.Account.xml"));

struct Setup {
    manager: AccountsProxy<'static>,
    proxy: AccountProxy<'static>,
    id: String,
    wallet: Arc<MemoryWallet>,
    client: zbus::Connection,
    _daemon: konedrived::daemon::startup::Daemon,
    _server: MockServer,
    _dir: tempfile::TempDir,
    _bus: TestBus,
}

/// A daemon with one account, `Personal`, and Microsoft played by wiremock.
async fn setup(sign_in_timeout: Duration) -> Setup {
    let bus = TestBus::start();
    let server = MockServer::start().await;
    mock_microsoft(&server).await;
    let dir = tempfile::tempdir().unwrap();
    let wallet = Arc::new(MemoryWallet::default());
    let daemon = start_daemon(&bus, dir.path(), endpoints(&server), wallet.clone(), sign_in_timeout).await;
    let client = bus.connect().await;
    let manager = AccountsProxy::new(&client).await.unwrap();
    let path = daemon.manager.add("Personal", &daemon.connection).await.unwrap().path.clone();
    let id = path.as_str().rsplit('/').next().unwrap().to_owned();
    let proxy = AccountProxy::new(&client, path).await.unwrap();
    Setup { manager, proxy, id, wallet, client, _daemon: daemon, _server: server, _dir: dir, _bus: bus }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn exposes_initial_properties() {
    let s = setup(Duration::from_secs(5)).await;
    assert_eq!(s.proxy.state().await.unwrap(), "signed-out");
    assert_eq!(s.proxy.last_error().await.unwrap(), "");
    assert_eq!((s.proxy.read_only_wanted().await.unwrap(), s.proxy.unsent_before_read_only().await.unwrap()), (false, 0));
    assert_eq!(s.proxy.quota_total().await.unwrap(), 0);
    assert_eq!(s.proxy.id().await.unwrap(), s.id);
    assert_eq!(s.proxy.label().await.unwrap(), "Personal");
    assert_eq!(s.proxy.mode().await.unwrap(), "read-only");
    assert_eq!((s.proxy.client_id().await.unwrap(), s.proxy.tenant().await.unwrap()), (String::new(), String::new()));
}

/// The daemon's build, as `konedrivectl --version` and the window read it.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn exposes_its_build() {
    let s = setup(Duration::from_secs(5)).await;
    assert_eq!(s.manager.version().await.unwrap(), konedrive_dbus::version::VERSION);
    assert_eq!(s.manager.commit().await.unwrap(), konedrive_dbus::version::COMMIT);
    assert!(s.manager.version().await.unwrap().starts_with(env!("CARGO_PKG_VERSION")));
}

/// `SetAppRegistration` refuses what is not a registration `InvalidArgs`, answers no sign-in
/// for the registration the account has already, and refuses `Failed` an account whose drive
/// is not known and cannot be learned: this one has never signed in.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn set_app_registration_refuses_before_any_sign_in() {
    let s = setup(Duration::from_secs(5)).await;
    let refused = |result: zbus::Result<String>| match result {
        Err(zbus::Error::MethodError(name, message, _)) => (name.as_str().to_owned(), message.unwrap_or_default()),
        other => panic!("{other:?}"),
    };
    for (client_id, tenant, said) in [
        ("abc", "", konedrived::config::INVALID_CLIENT_ID),
        (CLIENT_ID, "a?b", konedrived::config::INVALID_TENANT),
        ("", "organizations", konedrived::config::TENANT_WITHOUT_CLIENT_ID),
    ] {
        let (name, message) = refused(s.proxy.set_app_registration(client_id, tenant).await);
        assert_eq!((name.as_str(), message.as_str()), ("org.freedesktop.DBus.Error.InvalidArgs", said));
    }
    assert_eq!(s.proxy.set_app_registration("", " common ").await.unwrap(), "", "konedrive's own already");
    let (name, message) = refused(s.proxy.set_app_registration(CLIENT_ID, "consumers").await);
    assert_eq!(name, "org.freedesktop.DBus.Error.Failed");
    assert!(message.starts_with("This account's OneDrive drive is not known yet"), "{message}");
    assert_eq!((s.proxy.client_id().await.unwrap(), s.proxy.last_error().await.unwrap()), (String::new(), String::new()));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn sign_in_and_out_over_dbus() {
    let s = setup(Duration::from_secs(10)).await;
    let proxy = &s.proxy;
    let url = proxy.begin_sign_in().await.unwrap();
    eventually("signing-in", || async move { proxy.state().await.unwrap() == "signing-in" }).await;

    assert_eq!(simulate_browser(&url, "code=good-code").await.status(), 200);
    eventually("quota", || async move { proxy.quota_total().await.unwrap() == 5368709120 }).await;
    assert_eq!(proxy.state().await.unwrap(), "signed-in");
    assert_eq!(proxy.display_name().await.unwrap(), "Test User");
    assert_eq!(proxy.email().await.unwrap(), "test@outlook.com");
    assert_eq!(proxy.quota_used().await.unwrap(), 1073741824);
    let item = Slot::Account(AccountId::new(s.id.clone()));
    assert_eq!(s.wallet.current(&item).as_deref(), Some("RT1"));
    assert_eq!(s.wallet.label(&item).as_deref(), Some("KOneDrive: test@outlook.com"));

    proxy.sign_out().await.unwrap();
    eventually("signed-out", || async move { proxy.state().await.unwrap() == "signed-out" }).await;
    assert_eq!(proxy.display_name().await.unwrap(), "");
    assert_eq!(s.wallet.current(&item), None);
}

/// The properties of `Account`, as their names and values, that the next `PropertiesChanged`
/// of `Account` saying `property` is `value` carries; those before it are passed over.
async fn next_carrying(changes: &mut (impl Stream<Item = zbus::fdo::PropertiesChanged> + Unpin), property: &str, value: zbus::zvariant::Value<'_>) -> BTreeMap<String, zbus::zvariant::OwnedValue> {
    loop {
        let signal = tokio::time::timeout(Duration::from_secs(10), changes.next()).await.expect("a PropertiesChanged within 10 s").expect("the bus goes on");
        let args = signal.args().unwrap();
        if args.interface_name.as_str() == ACCOUNT_INTERFACE_NAME && args.changed_properties.get(property) == Some(&value) {
            return args.changed_properties.iter().map(|(name, value)| (name.to_string(), value.try_to_owned().unwrap())).collect();
        }
    }
}

/// Every one of `together` is in `carried`, with the value the daemon answers now.
async fn assert_carried(properties: &zbus::fdo::PropertiesProxy<'_>, carried: &BTreeMap<String, zbus::zvariant::OwnedValue>, together: &[&str]) {
    let interface = zbus::names::InterfaceName::from_static_str(ACCOUNT_INTERFACE_NAME).unwrap();
    let answered = properties.get_all(interface).await.unwrap();
    for name in together {
        assert_eq!(carried.get(*name), answered.get(*name), "{name} in {:?}", carried.keys().collect::<Vec<_>>());
    }
}

/// One change of the account's state is one `PropertiesChanged`, carrying every property it
/// changed with the value the daemon answers: a client never reads `signed-out` with the
/// name of the account that signed out, nor a name without its email, nor half a quota
/// (#363). Changes that come close together may go out as one; one is never split.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_change_of_the_account_is_one_properties_changed() {
    let s = setup(Duration::from_secs(10)).await;
    let properties = zbus::fdo::PropertiesProxy::builder(&s.client)
        .destination(konedrive_dbus::SERVICE_NAME)
        .unwrap()
        .path(s.proxy.inner().path().to_owned())
        .unwrap()
        .build()
        .await
        .unwrap();
    let mut changes = properties.receive_properties_changed().await.unwrap();

    let url = s.proxy.begin_sign_in().await.unwrap();
    assert_eq!(simulate_browser(&url, "code=good-code").await.status(), 200);
    // The profile is one change, and the quota read after it another.
    let named = next_carrying(&mut changes, "DisplayName", "Test User".into()).await;
    assert_carried(&properties, &named, &["DisplayName", "Email"]).await;
    let quota = match named.contains_key("QuotaTotal") {
        true => named,
        false => next_carrying(&mut changes, "QuotaTotal", 5368709120u64.into()).await,
    };
    assert_carried(&properties, &quota, &["QuotaTotal", "QuotaUsed"]).await;

    s.proxy.sign_out().await.unwrap();
    let signed_out = next_carrying(&mut changes, "State", "signed-out".into()).await;
    assert_carried(&properties, &signed_out, &["State", "DisplayName", "Email", "QuotaTotal", "QuotaUsed"]).await;
    assert_eq!(s.proxy.display_name().await.unwrap(), "", "the cache took the name with the state");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn introspection_matches_the_checked_in_xml() {
    let s = setup(Duration::from_secs(5)).await;
    let live = introspect(&s.client, s.proxy.inner().path().as_str()).await;
    assert_eq!(signature_lines(&live, ACCOUNT_INTERFACE_NAME), signature_lines(XML, ACCOUNT_INTERFACE_NAME));
}
