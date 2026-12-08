use super::*;

const OWN: &str = "0f8fad5b-d9cb-469f-a165-70867728950e";

fn typed(client_id: &str, tenant: &str) -> AppRegistration {
    AppRegistration { client_id: client_id.to_owned(), tenant: tenant.to_owned() }
}

/// An add needs a client ID of the GUID form, any case, trimmed, and a tenant of letters,
/// digits, "." and "-", or none.
#[test]
fn an_add_takes_a_guid_and_a_tenant_of_the_daemons_letters() {
    assert_eq!(check(&typed("", ""), None), Check::default());
    assert!(check(&typed(&format!(" {} ", OWN.to_uppercase()), " contoso.onmicrosoft.com "), None).ready);
    assert!(check(&typed(OWN, ""), None).ready);

    let wrong = check(&typed("0f8fad5b-d9cb-469f-a165", ""), None);
    assert_eq!(wrong.client_id_problem, "An Application (client) ID looks like 00000000-0000-0000-0000-000000000000.");
    assert!(!wrong.ready);
    assert!(!check(&typed("0f8fad5b-d9cb-469f-a165-70867728950g", ""), None).ready);

    let tenant = check(&typed(OWN, "contoso/onmicrosoft"), None);
    assert_eq!(tenant.tenant_problem, "A Directory (tenant) ID is a GUID, a domain such as contoso.onmicrosoft.com, organizations or consumers.");
    assert!(!tenant.ready);
    // A tenant alone is no registration: nothing to say, nothing to sign in with.
    assert_eq!(check(&typed("", "consumers"), None), Check::default());
}

/// A change goes to another registration than the one the account has, KOneDrive's own with
/// the client ID left empty, which takes no tenant.
#[test]
fn a_change_takes_another_registration_or_konedrives_own() {
    let konedrive = AppRegistration::default();
    let own = typed(OWN, "contoso.onmicrosoft.com");
    assert!(!check(&typed("", ""), Some(&konedrive)).ready);
    assert!(check(&typed("", ""), Some(&own)).ready);
    assert!(!check(&typed(OWN, " contoso.onmicrosoft.com"), Some(&own)).ready);
    assert!(check(&typed(OWN, "organizations"), Some(&own)).ready);
    // "common" is kept as nothing.
    assert!(!check(&typed(OWN, "Common"), Some(&typed(OWN, ""))).ready);

    let tenant_alone = check(&typed("", "contoso.onmicrosoft.com"), Some(&own));
    assert_eq!(tenant_alone.tenant_problem, "KOneDrive's own app registration takes no Directory (tenant) ID.");
    assert!(!tenant_alone.ready);
    assert!(check(&typed("", "common"), Some(&own)).ready);
}

#[test]
fn the_line_names_konedrives_own_or_the_users_with_its_tenant() {
    assert_eq!(line(&AppRegistration::default()), "KOneDrive's own");
    assert_eq!(line(&typed(OWN, "")), format!("Your own: {OWN}, tenant common (any organization and personal accounts)"));
    assert_eq!(line(&typed(OWN, "consumers")), format!("Your own: {OWN}, tenant consumers"));
}
