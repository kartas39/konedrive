use super::*;

fn list(entries: &[&str]) -> Vec<String> {
    entries.iter().map(|entry| (*entry).to_owned()).collect()
}

fn through(scheme: ProxyScheme, host: &str, port: u16) -> SystemProxy {
    SystemProxy::Through(ProxyAddress::new(scheme, host.to_owned(), port))
}

fn url(text: &str) -> Url {
    Url::parse(text).unwrap()
}

#[test]
fn direct_is_direct() {
    assert_eq!(portal_proxy(&list(&["direct://"])), SystemProxy::Direct);
    assert_eq!(portal_proxy(&list(&["direct://", "http://proxy.example:3128"])), SystemProxy::Direct);
}

#[test]
fn the_first_usable_proxy_of_the_list_is_taken() {
    assert_eq!(portal_proxy(&list(&["http://proxy.example:3128", "direct://"])), through(ProxyScheme::Http, "proxy.example", 3128));
    assert_eq!(
        portal_proxy(&list(&["socks4://old.example:1080", "http://ann:pw@login.example:3128", "https://tls.example:8443"])),
        through(ProxyScheme::Https, "tls.example", 8443)
    );
    assert_eq!(portal_proxy(&list(&["socks4a://old.example:1080", "direct://"])), SystemProxy::Direct);
}

#[test]
fn an_entry_without_a_port_takes_its_schemes_own() {
    assert_eq!(portal_proxy(&list(&["http://proxy.example"])), through(ProxyScheme::Http, "proxy.example", 80));
    assert_eq!(portal_proxy(&list(&["https://proxy.example/"])), through(ProxyScheme::Https, "proxy.example", 443));
    assert_eq!(portal_proxy(&list(&["socks5://proxy.example"])), through(ProxyScheme::Socks5, "proxy.example", 1080));
}

#[test]
fn socks_of_any_version_is_taken_as_socks5() {
    assert_eq!(portal_proxy(&list(&["socks://proxy.example:1080"])), through(ProxyScheme::Socks5, "proxy.example", 1080));
    assert_eq!(portal_proxy(&list(&["socks5://[::1]:1081"])), through(ProxyScheme::Socks5, "[::1]", 1081));
}

#[test]
fn a_list_of_nothing_usable_is_unusable_with_its_schemes() {
    assert_eq!(
        portal_proxy(&list(&["socks4://old.example:1080", "http://ann:secret@proxy.example:3128", "ftp://ftp.example:21"])),
        SystemProxy::Unusable(vec!["socks4://".into(), "http:// with a login".into(), "ftp://".into()])
    );
}

#[test]
fn an_empty_list_is_direct() {
    assert_eq!(portal_proxy(&[]), SystemProxy::Direct);
}

#[test]
fn the_environment_names_a_proxy_for_each_scheme() {
    let environment = ProxyEnvironment { https: "http://secure.example:3128".into(), http: "plain.example:8080".into(), ..Default::default() };
    assert_eq!(environment_proxy(&environment, &url("https://graph.microsoft.com/v1.0/me")), through(ProxyScheme::Http, "secure.example", 3128));
    assert_eq!(environment_proxy(&environment, &url("http://127.0.0.1:9/x")), through(ProxyScheme::Http, "plain.example", 8080));
    let socks = ProxyEnvironment { https: "socks5://socks.example:1080".into(), ..Default::default() };
    assert_eq!(environment_proxy(&socks, &url("https://graph.microsoft.com/")), through(ProxyScheme::Socks5, "socks.example", 1080));
}

#[test]
fn no_proxy_hosts_go_direct() {
    let environment = ProxyEnvironment {
        https: "http://proxy.example:3128".into(),
        no: "localhost, .files.example, 10.0.0.0/8".into(),
        ..Default::default()
    };
    assert_eq!(environment_proxy(&environment, &url("https://a.files.example/x")), SystemProxy::Direct);
    assert_eq!(environment_proxy(&environment, &url("https://10.1.2.3/x")), SystemProxy::Direct);
    assert_eq!(environment_proxy(&environment, &url("https://graph.microsoft.com/")), through(ProxyScheme::Http, "proxy.example", 3128));
    let everything = ProxyEnvironment { no: "*".into(), ..environment };
    assert_eq!(environment_proxy(&everything, &url("https://graph.microsoft.com/")), SystemProxy::Direct);
}

#[test]
fn all_proxy_stands_in_for_the_one_not_set() {
    let environment = ProxyEnvironment { all: "http://all.example:3128".into(), http: "http://plain.example:8080".into(), ..Default::default() };
    assert_eq!(environment_proxy(&environment, &url("https://graph.microsoft.com/")), through(ProxyScheme::Http, "all.example", 3128));
    assert_eq!(environment_proxy(&environment, &url("http://graph.microsoft.com/")), through(ProxyScheme::Http, "plain.example", 8080));
}

#[test]
fn an_environment_proxy_with_a_login_is_unusable() {
    let environment = ProxyEnvironment { https: "http://ann:secret@proxy.example:3128".into(), ..Default::default() };
    assert_eq!(environment_proxy(&environment, &url("https://graph.microsoft.com/")), SystemProxy::Unusable(vec!["http:// with a login".into()]));
}

#[test]
fn no_variable_is_direct() {
    assert_eq!(environment_proxy(&ProxyEnvironment::default(), &url("https://graph.microsoft.com/")), SystemProxy::Direct);
}
