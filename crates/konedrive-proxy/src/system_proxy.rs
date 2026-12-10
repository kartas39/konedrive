//! What the system's settings say for one host ([`SystemProxy`]): the desktop portal's list
//! ([`portal_proxy`]), or, with no portal to ask, the environment's variables
//! ([`environment_proxy`]). Decisions alone: the portal is asked in [`crate::portal`], and the
//! environment is read once, by [`ProxyEnvironment::of_process`].
//!
//! **The portal's list** names proxies best first, in GLib's form: `direct://`,
//! `http://host:port`, `https://…`, `socks://…` (a SOCKS proxy of any version, taken as
//! SOCKS5), `socks5://…`, `socks4://…`. The first that KOneDrive can use is taken; one with a
//! login, or of SOCKS 4, is passed over.
//!
//! **The environment** is read as `reqwest` and curl read it: `HTTPS_PROXY` for an `https://`
//! URL, `HTTP_PROXY` for an `http://` one, `ALL_PROXY` for either when that one is not set,
//! and `NO_PROXY`'s hosts, domains and networks go direct. Each in capitals first, then in
//! small letters. A value without a scheme is an HTTP proxy.
//!
//! **Tested without the rest:**
// test: direct_is_direct
// test: the_first_usable_proxy_of_the_list_is_taken
// test: an_entry_without_a_port_takes_its_schemes_own
// test: socks_of_any_version_is_taken_as_socks5
// test: a_list_of_nothing_usable_is_unusable_with_its_schemes
// test: an_empty_list_is_direct
// test: the_environment_names_a_proxy_for_each_scheme
// test: no_proxy_hosts_go_direct
// test: all_proxy_stands_in_for_the_one_not_set
// test: an_environment_proxy_with_a_login_is_unusable
// test: no_variable_is_direct

use url::Url;

use crate::proxy_setting::{ProxyAddress, ProxyScheme};

/// What the system's settings say for one host.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SystemProxy {
    /// Straight to the host.
    Direct,
    /// Through this proxy.
    Through(ProxyAddress),
    /// The system names proxies, none of which KOneDrive can use: what each one is, for the
    /// log (its scheme, never the entry, which may hold a password).
    Unusable(Vec<String>),
}

/// The portal's list for one URL, best first.
pub fn portal_proxy(uris: &[String]) -> SystemProxy {
    let mut passed_over = Vec::new();
    for uri in uris {
        match system_address(uri) {
            Entry::Direct => return SystemProxy::Direct,
            Entry::Proxy(address) => return SystemProxy::Through(address),
            Entry::Unusable(what) => passed_over.push(what),
        }
    }
    if passed_over.is_empty() {
        SystemProxy::Direct
    } else {
        SystemProxy::Unusable(passed_over)
    }
}

/// The environment's proxy variables, as the process found them: an empty string for one
/// that is not set.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ProxyEnvironment {
    /// `HTTPS_PROXY`.
    pub https: String,
    /// `HTTP_PROXY`.
    pub http: String,
    /// `ALL_PROXY`.
    pub all: String,
    /// `NO_PROXY`.
    pub no: String,
}

impl ProxyEnvironment {
    /// This process's: each variable in capitals, else in small letters.
    pub fn of_process() -> Self {
        let first = |names: [&str; 2]| names.iter().find_map(|name| std::env::var(name).ok()).unwrap_or_default();
        Self {
            https: first(["HTTPS_PROXY", "https_proxy"]),
            http: first(["HTTP_PROXY", "http_proxy"]),
            all: first(["ALL_PROXY", "all_proxy"]),
            no: first(["NO_PROXY", "no_proxy"]),
        }
    }
}

/// What `environment` says for `url`.
pub fn environment_proxy(environment: &ProxyEnvironment, url: &Url) -> SystemProxy {
    use hyper_util::client::proxy::matcher::Matcher;
    let matcher = Matcher::builder()
        .https(environment.https.as_str())
        .http(environment.http.as_str())
        .all(environment.all.as_str())
        .no(environment.no.as_str())
        .build();
    let Ok(uri) = url.as_str().parse::<http::Uri>() else { return SystemProxy::Direct };
    let Some(intercept) = matcher.intercept(&uri) else { return SystemProxy::Direct };
    let scheme = intercept.uri().scheme_str().unwrap_or_default().to_owned();
    if intercept.basic_auth().is_some() || intercept.raw_auth().is_some() {
        return SystemProxy::Unusable(vec![format!("{scheme}:// with a login")]);
    }
    match system_address(&intercept.uri().to_string()) {
        Entry::Direct => SystemProxy::Direct,
        Entry::Proxy(address) => SystemProxy::Through(address),
        Entry::Unusable(what) => SystemProxy::Unusable(vec![what]),
    }
}

/// One entry the system named.
enum Entry {
    Direct,
    Proxy(ProxyAddress),
    /// Not one KOneDrive can use: what it is, without the entry itself.
    Unusable(String),
}

/// One entry of the portal's list, or the environment's proxy: unlike a person's address, a
/// port left out is the scheme's own.
fn system_address(entry: &str) -> Entry {
    let Ok(url) = Url::parse(entry) else { return Entry::Unusable("an unreadable entry".to_owned()) };
    let (scheme, default_port) = match url.scheme() {
        "direct" => return Entry::Direct,
        "http" => (ProxyScheme::Http, 80),
        "https" => (ProxyScheme::Https, 443),
        "socks" | "socks5" | "socks5h" => (ProxyScheme::Socks5, 1080),
        other => return Entry::Unusable(format!("{other}://")),
    };
    if !url.username().is_empty() || url.password().is_some() {
        return Entry::Unusable(format!("{}:// with a login", url.scheme()));
    }
    match url.host() {
        Some(host) if !host.to_string().is_empty() => Entry::Proxy(ProxyAddress::new(scheme, host.to_string(), url.port().unwrap_or(default_port))),
        _ => Entry::Unusable(format!("{}:// with no host", url.scheme())),
    }
}

#[cfg(test)]
mod tests;
