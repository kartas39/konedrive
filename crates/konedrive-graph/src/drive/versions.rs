//! A file's retained versions and native restoration in Microsoft Graph.
// test: versions_follow_graph_pages_in_order_and_allow_missing_metadata
// test: versions_refuse_a_next_link_to_another_host
// test: restore_posts_once_with_the_expected_revision_and_explicit_empty_body

use std::collections::HashSet;

use serde::Deserialize;
use url::Url;

use reqwest::header;

use super::{DriveClient, DriveError, WriteError};
use super::send::{Auth, Throttle};

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DriveItemVersion {
    pub id: String,
    pub last_modified_date_time: Option<String>,
    last_modified_by: Option<IdentitySet>,
    pub size: Option<i64>,
}

impl DriveItemVersion {
    pub fn modified_by(&self) -> Option<&str> {
        let identities = self.last_modified_by.as_ref()?;
        [&identities.user, &identities.application, &identities.device]
            .into_iter()
            .filter_map(|identity| identity.as_ref()?.display_name.as_deref())
            .find(|name| !name.is_empty())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
struct IdentitySet {
    user: Option<Identity>,
    application: Option<Identity>,
    device: Option<Identity>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Identity {
    display_name: Option<String>,
}

#[derive(Deserialize)]
struct Page {
    value: Vec<DriveItemVersion>,
    #[serde(rename = "@odata.nextLink")]
    next_link: Option<String>,
}

impl DriveClient {
    /// Returns the retained versions in the order Graph provides, newest first.
    pub async fn versions(&self, drive_id: &str, item_id: &str) -> Result<Vec<DriveItemVersion>, DriveError> {
        let mut url = self.item_in_drive_url(drive_id, item_id, &["versions"])?;
        let mut versions = Vec::new();
        let mut seen = HashSet::new();
        loop {
            if !seen.insert(url.clone()) {
                return Err(DriveError::Failed("Graph repeated a link while listing file versions".into()));
            }
            let page: Page = self.get_json(url).await?;
            versions.extend(page.value);
            let Some(link) = page.next_link else { return Ok(versions) };
            url = self.same_host(&link)?;
        }
    }

    /// Makes the selected contents current by creating a new version. The caller checks
    /// the item revision first, as Graph does not document enforcement of If-Match here.
    /// Graph can return 411 for this empty POST unless its length is explicit.
    pub async fn restore_version(&self, drive_id: &str, item_id: &str, version_id: &str, etag: &str) -> Result<(), WriteError> {
        let url = self.item_in_drive_url(drive_id, item_id, &["versions", version_id, "restoreVersion"])?;
        let response = self.send(Auth::Account, Throttle::Return, || self.content.post(url.clone())
            .timeout(std::time::Duration::from_secs(60))
            .header(header::CONTENT_TYPE, "application/json")
            .header(header::CONTENT_LENGTH, "0")
            .header(header::IF_MATCH, etag)
            .body(Vec::new())).await?;
        if response.status() == reqwest::StatusCode::NO_CONTENT {
            Ok(())
        } else if response.status().is_success() || response.status() == reqwest::StatusCode::REQUEST_TIMEOUT {
            Err(WriteError::Transient(format!("Graph returned unexpected status {}", response.status()).into()))
        } else {
            Err(super::write::error_from(response).await)
        }
    }

    pub(super) fn item_in_drive_url(&self, drive_id: &str, item_id: &str, tail: &[&str]) -> Result<Url, DriveError> {
        let mut url = self.route("drives/")?;
        url.path_segments_mut()
            .map_err(|()| DriveError::Failed("the Graph base URL cannot take a path".into()))?
            .pop_if_empty()
            .extend([drive_id, "items", item_id])
            .extend(tail.iter().copied());
        Ok(url)
    }
}

#[cfg(test)]
mod tests;
