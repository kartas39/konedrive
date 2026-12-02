//! The public Microsoft registration bundled in this build. Release packaging can
//! replace these defaults once for every installation; config.toml still overrides them.

use konedrive_graph::oauth::Tenant;

/// KOneDrive's existing personal-account registration. A public client ID is not a secret.
pub const DEFAULT_CLIENT_ID: &str = "384b100c-c384-4a68-99b2-17a596bb66b9";

/// Preserve the existing personal sign-in until the maintainer enables organizational
/// accounts on the registration; a configured build can then select `Common`.
pub const DEFAULT_OAUTH_TENANT: Tenant = Tenant::Consumers;
