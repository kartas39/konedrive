use std::collections::BTreeSet;

use super::*;

fn id(text: &str) -> AccountId {
    AccountId::new(text)
}

fn accounts(ids: &[&str]) -> BTreeSet<AccountId> {
    ids.iter().map(|text| id(text)).collect()
}

/// A token whose account `config.toml` has, or the daemon runs, is never touched.
#[test]
fn an_accounts_own_token_is_owned() {
    let directories = [id("0123456789ab"), id("ba9876543210")];
    assert_eq!(unowned_slots(&directories, &accounts(&["0123456789ab", "ba9876543210"]), Version1Owner::OtherConfiguration), []);
}

/// The directory of an account that is in no list: its token is nobody's.
#[test]
fn a_directory_whose_account_is_gone_names_an_unowned_token() {
    let directories = [id("0123456789ab"), id("ba9876543210")];
    assert_eq!(
        unowned_slots(&directories, &accounts(&["0123456789ab"]), Version1Owner::OtherConfiguration),
        [Slot::Account(id("ba9876543210"))]
    );
}

/// Version 1's item where this configuration was never migrated: another configuration's.
#[test]
fn version_1s_token_of_another_configuration_is_not_looked_for() {
    assert_eq!(unowned_slots(&[], &accounts(&[]), Version1Owner::OtherConfiguration), []);
}

/// Version 1's item while an account's `legacy_token` is set: it moves into that account.
#[test]
fn version_1s_token_waiting_for_its_account_is_owned() {
    assert_eq!(unowned_slots(&[], &accounts(&["0123456789ab"]), Version1Owner::MigratedAccount), []);
}

/// Version 1's item where this configuration was migrated and no account waits for it.
#[test]
fn version_1s_token_no_account_waits_for_is_unowned() {
    let directories = [id("ba9876543210")];
    assert_eq!(
        unowned_slots(&directories, &accounts(&[]), Version1Owner::Nobody),
        [Slot::Account(id("ba9876543210")), Slot::V1]
    );
}
