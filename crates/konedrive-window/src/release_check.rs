//! The check for a newer release: once a day, GitHub's latest release of KOneDrive, an hour
//! later again when it did not answer ([`run`]); what it means for the running build
//! ([`find`]).

use std::time::Duration;

use crate::build_version::BuildVersion;

pub const LATEST_RELEASE: &str = "https://api.github.com/repos/kartas39/konedrive/releases/latest";
const DAY: Duration = Duration::from_secs(24 * 60 * 60);
const RETRY: Duration = Duration::from_secs(60 * 60);
const ASK_LIMIT: Duration = Duration::from_secs(30);

/// The address asked: `KONEDRIVE_LATEST_RELEASE_URL` when set, for tests.
pub fn latest_release_url() -> String {
    std::env::var("KONEDRIVE_LATEST_RELEASE_URL").ok().filter(|url| !url.is_empty()).unwrap_or_else(|| LATEST_RELEASE.to_owned())
}

/// The latest release: its tag and its page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LatestRelease {
    pub tag: String,
    pub page: String,
}

/// GitHub's answer, read; `None` for one that is not a release with an https page.
pub fn read(answer: &[u8]) -> Option<LatestRelease> {
    let release: serde_json::Value = serde_json::from_slice(answer).ok()?;
    let tag = release.get("tag_name")?.as_str()?.to_owned();
    let page = release.get("html_url")?.as_str()?.to_owned();
    let https = url::Url::parse(&page).is_ok_and(|url| url.scheme() == "https");
    (!tag.is_empty() && https).then_some(LatestRelease { tag, page })
}

/// What the latest release means for the running build.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Finding {
    NotNewer,
    /// Newer, and already notified.
    NewerNotified,
    NewerNotNotified,
}

pub fn find(running: Option<BuildVersion>, latest: Option<BuildVersion>, notified: Option<BuildVersion>) -> Finding {
    match (running, latest) {
        (Some(running), Some(latest)) if running.is_older_than(&latest) => {
            if notified.is_some_and(|notified| !notified.is_older_than(&latest)) {
                Finding::NewerNotified
            } else {
                Finding::NewerNotNotified
            }
        }
        _ => Finding::NotNewer,
    }
}

async fn ask(client: &reqwest::Client, url: &str) -> Option<LatestRelease> {
    // GitHub refuses a request without a User-Agent.
    let answer = client.get(url).header("Accept", "application/vnd.github+json").send().await;
    let answer = match answer {
        Ok(answer) if answer.status() == reqwest::StatusCode::OK => answer,
        Ok(answer) => {
            tracing::debug!("no answer about the latest release: {}", answer.status());
            return None;
        }
        Err(error) => {
            tracing::debug!("no answer about the latest release: {error}");
            return None;
        }
    };
    read(&answer.bytes().await.ok()?)
}

/// Asks `url` while `enabled` says so: once a day, an hour later after no answer, at once when
/// turned on again. Each answer goes to `found`.
pub async fn run(url: String, running: String, mut enabled: tokio::sync::watch::Receiver<bool>, found: fn(LatestRelease)) {
    let Ok(client) = reqwest::Client::builder().timeout(ASK_LIMIT).user_agent(format!("KOneDrive/{running}")).build() else {
        return;
    };
    loop {
        while !*enabled.borrow_and_update() {
            if enabled.changed().await.is_err() {
                return;
            }
        }
        let answer = ask(&client, &url).await;
        let wait = if answer.is_some() { DAY } else { RETRY };
        if let Some(release) = answer {
            found(release);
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
