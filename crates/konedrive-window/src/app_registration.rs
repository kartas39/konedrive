//! An app registration of the user's own in Microsoft Entra, as the window asks for one and
//! shows it ([`AppRegistration`]): its Application (client) ID and its Directory (tenant) ID
//! checked by the daemon's rules as they are typed ([`check`]), and the line OneDrive Settings
//! shows ([`line()`]). Pure.

/// An app registration: its client ID, empty for KOneDrive's own; and its tenant, empty for
/// `common`. As an account has it (`Account.ClientId`, `Account.Tenant`), or as it is typed.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AppRegistration {
    pub client_id: String,
    pub tenant: String,
}

/// What the dialog says of what is typed in it: why the client ID or the tenant cannot be one,
/// and whether Sign In… can be pressed.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Check {
    pub client_id_problem: &'static str,
    pub tenant_problem: &'static str,
    pub ready: bool,
}

/// `typed` for adding a OneDrive (`has` is `None`), or for changing the registration the account
/// `has`. Both are trimmed first, as the daemon trims them. A problem is said only for what is
/// typed: an add with nothing typed is not ready, and says nothing.
pub fn check(typed: &AppRegistration, has: Option<&AppRegistration>) -> Check {
    let client_id = typed.client_id.trim();
    let tenant = typed.tenant.trim();
    let client_id_problem =
        if client_id.is_empty() || is_guid(client_id) { "" } else { "An Application (client) ID looks like 00000000-0000-0000-0000-000000000000." };
    let tenant_problem = if !tenant.bytes().all(|byte| byte.is_ascii_alphanumeric() || byte == b'.' || byte == b'-') {
        "A Directory (tenant) ID is a GUID, a domain such as contoso.onmicrosoft.com, organizations or consumers."
    } else if has.is_some() && client_id.is_empty() && !stored_tenant(tenant).is_empty() {
        // Only a change can leave the client ID empty: KOneDrive's own.
        "KOneDrive's own app registration takes no Directory (tenant) ID."
    } else {
        ""
    };
    let ready = client_id_problem.is_empty()
        && tenant_problem.is_empty()
        && match has {
            None => !client_id.is_empty(),
            Some(has) => client_id != has.client_id || stored_tenant(tenant) != has.tenant,
        };
    Check { client_id_problem, tenant_problem, ready }
}

/// A GUID in its canonical form, `00000000-0000-0000-0000-000000000000`, in any case.
fn is_guid(text: &str) -> bool {
    let groups: Vec<&str> = text.split('-').collect();
    groups.len() == 5
        && groups.iter().zip([8, 4, 4, 4, 12]).all(|(group, length)| group.len() == length && group.bytes().all(|byte| byte.is_ascii_hexdigit()))
}

/// The tenant as the daemon keeps it: empty for `common`, in any case.
fn stored_tenant(tenant: &str) -> &str {
    if tenant.eq_ignore_ascii_case("common") {
        ""
    } else {
        tenant
    }
}

/// What OneDrive Settings says under App registration, for the registration an account `has`.
pub fn line(has: &AppRegistration) -> String {
    if has.client_id.is_empty() {
        "KOneDrive's own".to_owned()
    } else if has.tenant.is_empty() {
        format!("Your own: {}, tenant common (any organization and personal accounts)", has.client_id)
    } else {
        format!("Your own: {}, tenant {}", has.client_id, has.tenant)
    }
}

/// What the wait for a sign-in with an app registration of the user's own adds: what to do when
/// Microsoft refuses it.
pub const OWN_REGISTRATION_HINT: &str = "If Microsoft shows an error instead of its sign-in, the app registration does not fit: see \
                                         “Your own app registration” in the user guide, then Cancel.";

#[cfg(test)]
mod tests;
