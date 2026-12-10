use super::*;

fn address(text: &str) -> ProxyAddress {
    ProxyAddress::parse(text).unwrap()
}

#[test]
fn system_and_none_are_words_and_anything_else_an_address() {
    assert_eq!(ProxySetting::parse("system", None), Ok(ProxySetting::System));
    assert_eq!(ProxySetting::parse(" none ", None), Ok(ProxySetting::NoProxy));
    let kept = address("socks5://kept.example:1080");
    assert_eq!(ProxySetting::parse("http://proxy.example:3128", Some(&kept)), Ok(ProxySetting::Manual(address("http://proxy.example:3128"))));
    assert_eq!(
        ProxySetting::parse("System", None),
        Err(SettingRefusal::Address(AddressRefusal::NotAnAddress("System".into())))
    );
    assert_eq!(ProxySetting::default(), ProxySetting::System);
}

#[test]
fn manual_takes_the_address_kept() {
    let kept = address("socks5://kept.example:1080");
    assert_eq!(ProxySetting::parse("manual", Some(&kept)), Ok(ProxySetting::Manual(kept)));
    assert_eq!(ProxySetting::parse("manual", None), Err(SettingRefusal::NoAddressKept));
    assert_eq!(
        SettingRefusal::NoAddressKept.to_string(),
        "no proxy address is kept; give one, such as http://proxy.example:3128"
    );
    assert_eq!(SettingRefusal::Address(AddressRefusal::Login).to_string(), AddressRefusal::Login.to_string());
}

#[test]
fn a_choice_and_a_kept_address_are_read_back() {
    let kept = "http://proxy.example:3128";
    for setting in [ProxySetting::System, ProxySetting::NoProxy, ProxySetting::Manual(address(kept))] {
        assert_eq!(ProxySetting::read(setting.choice(), Some(kept)), Some(setting.clone()));
    }
    assert_eq!(ProxySetting::read("system", None), Some(ProxySetting::System));
    assert_eq!(ProxySetting::read("none", Some("not an address")), Some(ProxySetting::NoProxy));
    assert_eq!(ProxySetting::System.choice(), "system");
    assert_eq!(ProxySetting::NoProxy.choice(), "none");
    assert_eq!(ProxySetting::Manual(address(kept)).choice(), "manual");
}

#[test]
fn a_choice_that_cannot_be_read_is_none() {
    assert_eq!(ProxySetting::read("manual", None), None);
    assert_eq!(ProxySetting::read("manual", Some("")), None);
    assert_eq!(ProxySetting::read("manual", Some("ftp://proxy.example:21")), None);
    assert_eq!(ProxySetting::read("http://proxy.example:3128", None), None);
    assert_eq!(ProxySetting::read("System", None), None);
}

#[test]
fn an_address_of_each_scheme_is_kept_as_scheme_host_and_port() {
    assert_eq!(address("http://proxy.example:3128"), ProxyAddress::new(ProxyScheme::Http, "proxy.example".into(), 3128));
    assert_eq!(address("HTTPS://Proxy.Example:443/"), ProxyAddress::new(ProxyScheme::Https, "proxy.example".into(), 443));
    assert_eq!(address(" socks5://10.0.0.1:1080 "), ProxyAddress::new(ProxyScheme::Socks5, "10.0.0.1".into(), 1080));
    assert_eq!(address("socks5://Proxy.Example:80"), ProxyAddress::new(ProxyScheme::Socks5, "proxy.example".into(), 80));
    assert_eq!(address("http://[::1]:8080"), ProxyAddress::new(ProxyScheme::Http, "[::1]".into(), 8080));
    // The scheme's own port, written out, is a port.
    assert_eq!(address("http://proxy.example:80"), ProxyAddress::new(ProxyScheme::Http, "proxy.example".into(), 80));
}

#[test]
fn an_address_is_written_back_as_it_is_kept() {
    for text in ["http://proxy.example:3128", "https://proxy.example:443", "socks5://10.0.0.1:1080", "http://[::1]:8080"] {
        assert_eq!(address(text).to_string(), text);
    }
    assert_eq!(address("HTTP://Proxy.Example:3128/").to_string(), "http://proxy.example:3128");
}

#[test]
fn what_is_not_an_address_is_refused_as_such() {
    for text in ["proxy", "proxy.example:3128", "", "://proxy:1", "1http://proxy:1", "http://:3128", "http://proxy:99999"] {
        assert_eq!(ProxyAddress::parse(text), Err(AddressRefusal::NotAnAddress(text.into())), "{text}");
    }
    assert_eq!(
        AddressRefusal::NotAnAddress("proxy".into()).to_string(),
        r#""proxy" is not a proxy address, such as http://proxy.example:3128"#
    );
}

#[test]
fn a_scheme_other_than_the_three_is_refused() {
    assert_eq!(ProxyAddress::parse("ftp://proxy.example:21"), Err(AddressRefusal::Scheme("ftp".into())));
    assert_eq!(ProxyAddress::parse("SOCKS4://proxy.example:1080"), Err(AddressRefusal::Scheme("socks4".into())));
    assert_eq!(ProxyAddress::parse("socks5h://proxy.example:1080"), Err(AddressRefusal::Scheme("socks5h".into())));
    assert_eq!(
        AddressRefusal::Scheme("ftp".into()).to_string(),
        "ftp:// proxies are not supported: http://, https:// or socks5://"
    );
}

#[test]
fn an_address_without_a_port_is_refused() {
    for text in ["http://proxy.example", "http://proxy.example:", "socks5://proxy.example/", "http://[::1]"] {
        assert_eq!(ProxyAddress::parse(text), Err(AddressRefusal::NoPort(text.into())), "{text}");
    }
    assert_eq!(AddressRefusal::NoPort("http://proxy.example".into()).to_string(), "http://proxy.example has no port, such as :3128");
}

#[test]
fn an_address_with_a_login_is_refused_without_repeating_it() {
    for text in [
        "http://ann:secret@proxy.example:3128",
        "http://ann@proxy.example:3128",
        "socks5://ann:secret@proxy.example:1080",
        "ann:secret@proxy.example:3128",
        "ftp://ann:secret@proxy.example:21",
        "http:///ann:secret@proxy.example:3128",
        "http:/ann:secret@proxy.example:3128",
    ] {
        assert_eq!(ProxyAddress::parse(text), Err(AddressRefusal::Login), "{text}");
    }
    assert_eq!(AddressRefusal::Login.to_string(), "a proxy that asks for a login is not supported");
}

#[test]
fn an_address_with_a_path_is_refused() {
    for text in ["http://proxy.example:3128/x", "http://proxy.example:3128/?a=1", "http://proxy.example:3128#top"] {
        assert_eq!(ProxyAddress::parse(text), Err(AddressRefusal::Path(text.into())), "{text}");
    }
    assert_eq!(
        AddressRefusal::Path("http://proxy.example:3128/x".into()).to_string(),
        "http://proxy.example:3128/x has more than a host and a port"
    );
}

#[test]
fn socks5_hands_the_name_to_the_proxy() {
    assert_eq!(address("socks5://proxy.example:1080").proxy_url(), "socks5h://proxy.example:1080");
    assert_eq!(address("http://proxy.example:3128").proxy_url(), "http://proxy.example:3128");
    assert_eq!(address("https://proxy.example:443").proxy_url(), "https://proxy.example:443");
}
