//! The check for a newer release (`docs/design/accounts.md` §13): while it is on
//! (`Accounts.CheckVersions`), GitHub's latest release of KOneDrive is asked once a day, and an
//! hour later again when it did not answer ([`run`]), through the service's client and so
//! through the proxy set. A release newer than the running service is `Accounts.NewerRelease`
//! ([`newer`]); the window tells it, `konedrivectl status` says it.
//!
//! **State owned:** none; what was found is the accounts manager's.
//!
//! **Tested without the rest:**
// test: githubs_answer_is_read
// test: only_a_newer_release_is_said
// test: github_is_asked_only_while_the_check_is_on

use std::time::Duration;

use konedrive_proxy::http_client::HttpClient;
use tokio::sync::watch;
use url::Url;

use crate::daemon::build_version::BuildVersion;

/// Where GitHub says which release is the latest.
pub const LATEST_RELEASE: &str = "https://api.github.com/repos/kartas39/konedrive/releases/latest";
const DAY: Duration = Duration::from_secs(24 * 60 * 60);
const RETRY: Duration = Duration::from_secs(60 * 60);
const ASK_LIMIT: Duration = Duration::from_secs(30);

/// The latest release: its tag and its page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LatestRelease {
    pub tag: String,
    pub page: String,
}

/// A release newer than the running service: its version as the window shows it, and its
/// page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewerRelease {
    pub version: String,
    pub page: String,
}

/// GitHub's answer, read; `None` for one that is not a release with an https page.
pub fn read(answer: &[u8]) -> Option<LatestRelease> {
    let release: serde_json::Value = serde_json::from_slice(answer).ok()?;
    let tag = release.get("tag_name")?.as_str()?.to_owned();
    let page = release.get("html_url")?.as_str()?.to_owned();
    let https = Url::parse(&page).is_ok_and(|url| url.scheme() == "https");
    (!tag.is_empty() && https).then_some(LatestRelease { tag, page })
}

/// `latest`, when it is newer than `running`.
pub fn newer(running: BuildVersion, latest: LatestRelease) -> Option<NewerRelease> {
    let version = BuildVersion::parse(&latest.tag).filter(|version| running.is_older_than(version))?;
    Some(NewerRelease { version: version.to_string(), page: latest.page })
}

async fn ask(http: &HttpClient, url: &Url) -> Option<LatestRelease> {
    let client = match http.client_for(url).await {
        Ok(client) => client,
        Err(error) => {
            tracing::debug!("no question about the latest release: {}", error.without_url());
            return None;
        }
    };
    let answer = client.get(url.clone()).header("Accept", "application/vnd.github+json").timeout(ASK_LIMIT).send().await;
    let answer = match answer {
        Ok(answer) if answer.status() == reqwest::StatusCode::OK => answer,
        Ok(answer) => {
            tracing::debug!("no answer about the latest release: {}", answer.status());
            return None;
        }
        Err(error) => {
            tracing::debug!("no answer about the latest release: {}", error.without_url());
            return None;
        }
    };
    read(&answer.bytes().await.ok()?)
}

/// `newer` in `found`, which is told only of a change.
fn say(found: &watch::Sender<Option<NewerRelease>>, newer: Option<NewerRelease>) {
    found.send_if_modified(|said| {
        let changed = *said != newer;
        *said = newer;
        changed
    });
}

/// Asks `url` through `http` while `enabled` says so: once a day, an hour later after no
/// answer, at once when turned on again. What it found for `running` goes to `found`, which is
/// emptied while the check is off. Ends when `enabled` has no sender left.
pub async fn run(url: Url, http: HttpClient, running: BuildVersion, mut enabled: watch::Receiver<bool>, found: watch::Sender<Option<NewerRelease>>) {
    loop {
        while !*enabled.borrow_and_update() {
            say(&found, None);
            if enabled.changed().await.is_err() {
                return;
            }
        }
        let answer = ask(&http, &url).await;
        let wait = if answer.is_some() { DAY } else { RETRY };
        if let Some(latest) = answer {
            say(&found, newer(running, latest));
        }
        tokio::select! {
            () = tokio::time::sleep(wait) => {}
            changed = enabled.changed() => {
                if changed.is_err() {
                    return;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests;
