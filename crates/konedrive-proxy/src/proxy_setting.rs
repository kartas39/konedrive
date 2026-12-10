//! The person's choice of proxy ([`ProxySetting`]), and the one address of their own it may
//! name ([`ProxyAddress`]): what `Accounts.SetProxy` takes, and what `config.toml`'s `proxy`
//! and `proxy_address` keep and `Accounts.Proxy` and `Accounts.ProxyAddress` say.
//!
//! **State owned:** none. A setting is made by [`ProxySetting::parse`] from what a person
//! asked, refused with the reason when KOneDrive cannot use it ([`SettingRefusal`]), or by
//! [`ProxySetting::read`] from a choice and an address kept. An address is made by
//! [`ProxyAddress::parse`] alone; the system's own entries are read in
//! [`crate::system_proxy`].
//!
//! **Tested without the rest:**
// test: system_and_none_are_words_and_anything_else_an_address
// test: manual_takes_the_address_kept
// test: a_choice_and_a_kept_address_are_read_back
// test: a_choice_that_cannot_be_read_is_none
// test: an_address_of_each_scheme_is_kept_as_scheme_host_and_port
// test: an_address_is_written_back_as_it_is_kept
// test: what_is_not_an_address_is_refused_as_such
// test: a_scheme_other_than_the_three_is_refused
// test: an_address_without_a_port_is_refused
// test: an_address_with_a_login_is_refused_without_repeating_it
// test: an_address_with_a_path_is_refused
// test: socks5_hands_the_name_to_the_proxy

use std::fmt;

use url::Url;

/// The person's choice: one of three, for every account and for the window alike.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum ProxySetting {
    /// What the system's settings say for each host (`crate::system_proxy`). A `config.toml`
    /// without the key means this.
    #[default]
    System,
    /// Every connection goes direct.
    NoProxy,
    /// Every connection goes through this proxy.
    Manual(ProxyAddress),
}

impl ProxySetting {
    /// What a person asked for (`Accounts.SetProxy`): `system`, `none`, `manual` for the
    /// address `kept`, or an address of its own ([`ProxyAddress::parse`]). Spaces around it
    /// are dropped.
    pub fn parse(asked: &str, kept: Option<&ProxyAddress>) -> Result<Self, SettingRefusal> {
        match asked.trim() {
            "system" => Ok(Self::System),
            "none" => Ok(Self::NoProxy),
            "manual" => kept.cloned().map(Self::Manual).ok_or(SettingRefusal::NoAddressKept),
            address => ProxyAddress::parse(address).map(Self::Manual).map_err(SettingRefusal::Address),
        }
    }

    /// The setting a choice ([`choice`](Self::choice)) and the address kept make, as
    /// `config.toml` and the bus give them; `None` for a choice of another word, or `manual`
    /// with no address that can be used.
    pub fn read(choice: &str, kept: Option<&str>) -> Option<Self> {
        match choice {
            "system" => Some(Self::System),
            "none" => Some(Self::NoProxy),
            "manual" => kept.and_then(|kept| ProxyAddress::parse(kept).ok()).map(Self::Manual),
            _ => None,
        }
    }

    /// The choice without its address, as `config.toml`'s `proxy` and `Accounts.Proxy` say
    /// it: `system`, `none` or `manual`.
    pub fn choice(&self) -> &'static str {
        match self {
            Self::System => "system",
            Self::NoProxy => "none",
            Self::Manual(_) => "manual",
        }
    }
}

/// Why a setting asked for was refused. Its text is the refusal's reason on the bus, as
/// `konedrivectl` and the window show it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SettingRefusal {
    /// `manual`, with no address kept to go through.
    NoAddressKept,
    /// An address that cannot be used.
    Address(AddressRefusal),
}

impl fmt::Display for SettingRefusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoAddressKept => f.write_str("no proxy address is kept; give one, such as http://proxy.example:3128"),
            Self::Address(refusal) => refusal.fmt(f),
        }
    }
}

/// What kind of proxy an address names.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ProxyScheme {
    /// An HTTP proxy: a `CONNECT` tunnel for an `https://` URL, the request itself for an
    /// `http://` one.
    Http,
    /// The same, reached over TLS.
    Https,
    /// SOCKS version 5. It is given the host's name, and resolves it itself.
    Socks5,
}

impl ProxyScheme {
    fn as_str(self) -> &'static str {
        match self {
            Self::Http => "http",
            Self::Https => "https",
            Self::Socks5 => "socks5",
        }
    }
}

/// One proxy: its kind, its host and its port. Never a login: a proxy that asks for one is
/// not supported.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ProxyAddress {
    scheme: ProxyScheme,
    /// As a URL writes it: a name, an IPv4 address, or an IPv6 address in brackets.
    host: String,
    port: u16,
}

impl ProxyAddress {
    /// An address a person gave: `http://`, `https://` or `socks5://`, a host and a port, and
    /// nothing after them. Spaces around it are dropped.
    pub fn parse(text: &str) -> Result<Self, AddressRefusal> {
        let text = text.trim();
        // A login is refused before anything else, so that no refusal repeats it. A proxy's
        // address has no `@` anywhere but in one.
        if text.contains('@') {
            return Err(AddressRefusal::Login);
        }
        let not_an_address = || AddressRefusal::NotAnAddress(text.to_owned());
        let Some((scheme, rest)) = text.split_once("://") else { return Err(not_an_address()) };
        let scheme_shaped = scheme.starts_with(|c: char| c.is_ascii_alphabetic())
            && scheme.chars().all(|c| c.is_ascii_alphanumeric() || "+-.".contains(c));
        if !scheme_shaped {
            return Err(not_an_address());
        }
        let scheme = match scheme.to_ascii_lowercase().as_str() {
            "http" => ProxyScheme::Http,
            "https" => ProxyScheme::Https,
            "socks5" => ProxyScheme::Socks5,
            other => return Err(AddressRefusal::Scheme(other.to_owned())),
        };
        // The host and the port are read as an `http://` URL's: `url` reads a `socks5://`
        // one's host as opaque text, without IDNA or lower case.
        let url = Url::parse(&format!("http://{rest}")).map_err(|_| not_an_address())?;
        let host = match url.host() {
            Some(host) if !host.to_string().is_empty() => host.to_string(),
            _ => return Err(not_an_address()),
        };
        // `url` leaves out a port that is `http`'s own (`:80`), so whether one was written
        // is read from the text.
        let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
        let port_written = authority.rsplit_once(':').is_some_and(|(_, port)| !port.is_empty() && port.bytes().all(|b| b.is_ascii_digit()));
        let Some(port) = url.port_or_known_default().filter(|_| port_written) else {
            return Err(AddressRefusal::NoPort(text.to_owned()));
        };
        if !matches!(url.path(), "" | "/") || url.query().is_some() || url.fragment().is_some() {
            return Err(AddressRefusal::Path(text.to_owned()));
        }
        Ok(Self { scheme, host, port })
    }

    /// An address the system named, read in [`crate::system_proxy`].
    pub(crate) fn new(scheme: ProxyScheme, host: String, port: u16) -> Self {
        Self { scheme, host, port }
    }

    /// The URL `reqwest` is given for this proxy: for SOCKS5, the form that hands the host's
    /// name to the proxy (`socks5h`), as GLib's and the browsers' SOCKS5 do.
    pub(crate) fn proxy_url(&self) -> String {
        let scheme = match self.scheme {
            ProxyScheme::Socks5 => "socks5h",
            other => other.as_str(),
        };
        format!("{scheme}://{}:{}", self.host, self.port)
    }
}

impl fmt::Display for ProxyAddress {
    /// `scheme://host:port`.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}://{}:{}", self.scheme.as_str(), self.host, self.port)
    }
}

/// Why an address was refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AddressRefusal {
    /// No `scheme://` and a host: the text as given.
    NotAnAddress(String),
    /// A scheme other than `http`, `https` and `socks5`.
    Scheme(String),
    /// No port after the host: the text as given.
    NoPort(String),
    /// A user name or a password. The text is not kept: it may hold a password.
    Login,
    /// Something after the host and the port: the text as given.
    Path(String),
}

impl fmt::Display for AddressRefusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotAnAddress(given) => write!(f, "{given:?} is not a proxy address, such as http://proxy.example:3128"),
            Self::Scheme(scheme) => write!(f, "{scheme}:// proxies are not supported: http://, https:// or socks5://"),
            Self::NoPort(given) => write!(f, "{given} has no port, such as :3128"),
            Self::Login => f.write_str("a proxy that asks for a login is not supported"),
            Self::Path(given) => write!(f, "{given} has more than a host and a port"),
        }
    }
}

#[cfg(test)]
mod tests;
