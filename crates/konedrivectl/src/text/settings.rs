//! `settings`: what every account does on a metered connection and on battery, the proxy it
//! connects through, and the check for a new version.

/// `settings on-metered`'s answer.
pub fn on_metered_text(pause: bool) -> &'static str {
    if pause {
        "On a metered connection: pause."
    } else {
        "On a metered connection: sync as usual."
    }
}

/// `settings on-battery`'s answer, for `sync`, `power-saver` or `pause`.
pub fn on_battery_text(choice: &str) -> String {
    match choice {
        "sync" => "On battery: sync as usual.".to_owned(),
        "power-saver" => "On battery: pause in power-saver mode.".to_owned(),
        "pause" => "On battery: pause.".to_owned(),
        other => format!("On battery: {other}."),
    }
}

/// `settings check-versions`' answer.
pub fn check_versions_text(on: bool) -> &'static str {
    if on {
        "Check for new versions: on."
    } else {
        "Check for new versions: off."
    }
}

/// `settings proxy`'s answer, for `Accounts.Proxy` (`system`, `none` or `manual`) and the
/// address `Accounts.ProxyAddress` keeps (empty for none): the proxy gone through, and the
/// address kept for later when it is not.
pub fn proxy_text(proxy: &str, address: &str) -> String {
    let shown = match proxy {
        "system" => "Proxy: the system's settings.".to_owned(),
        "none" => "Proxy: none.".to_owned(),
        "manual" => format!("Proxy: {address}"),
        other => format!("Proxy: {other}."),
    };
    match proxy {
        "manual" => shown,
        _ if address.is_empty() => shown,
        _ => format!("{shown}\nManual proxy, kept for later: {address}"),
    }
}
