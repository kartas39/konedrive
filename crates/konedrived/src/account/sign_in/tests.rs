use super::*;
use crate::config::Tenant;

const OLD: &str = "11111111-2222-3333-4444-555555555555";

/// A top-level client ID not moved yet stays with the accounts that signed in with it, and
/// leaves the file; the new account keeps the registration it signed in with.
#[test]
fn a_new_account_leaves_the_top_level_client_id_to_the_accounts_before_it() {
    let before = AccountConfig::new(AccountId::new("3f9a1c0e5b7d"), "Personal", Origin::Added);
    let mut config = Config { old_client_id: Some(OLD.into()), accounts: vec![before], ..Config::default() };
    let drive = DriveId::new("D2").unwrap();

    let new = claim_new(&mut config, &drive, Some("ann@contoso.com"), &AppRegistration::KOneDrive, &[]).unwrap();

    assert_eq!(config.old_client_id, None);
    let old = AppRegistration::Own { client_id: OLD.into(), tenant: Tenant::Common };
    assert_eq!(config.app_registration(&AccountId::new("3f9a1c0e5b7d")), old);
    assert_eq!(config.app_registration(&new.id), AppRegistration::KOneDrive);
}
