use std::sync::Arc;

use serde_json::json;
use wiremock::matchers::{header, method, path, query_param};
use wiremock::{Mock, MockServer, Request, ResponseTemplate};

use super::*;
use crate::token::StaticToken;

fn client(server: &MockServer) -> DriveClient {
    DriveClient::new(Url::parse(&format!("{}/", server.uri())).unwrap(), Arc::new(StaticToken::new("T"))).unwrap()
}

#[tokio::test]
async fn versions_follow_graph_pages_in_order_and_allow_missing_metadata() {
    let server = MockServer::start().await;
    let route = "/drives/D/items/F/versions";
    let next = format!("{}{route}?cursor=2", server.uri());
    Mock::given(method("GET")).and(path(route)).and(header("authorization", "Bearer T"))
        .and(query_param("cursor", "2"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"value": [{"id": "1.0"}]})))
        .with_priority(1).expect(1).mount(&server).await;
    Mock::given(method("GET")).and(path(route)).and(header("authorization", "Bearer T"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "value": [{"id": "2.0", "size": 20, "lastModifiedDateTime": "2026-03-01T10:00:00Z",
                "lastModifiedBy": {"application": {"displayName": "Excel"}}}],
            "@odata.nextLink": next
        }))).with_priority(2).expect(1).mount(&server).await;

    let versions = client(&server).versions("D", "F").await.unwrap();
    assert_eq!(versions.iter().map(|version| version.id.as_str()).collect::<Vec<_>>(), ["2.0", "1.0"]);
    assert_eq!(versions[0].modified_by(), Some("Excel"));
    assert_eq!(versions[0].size, Some(20));
    assert_eq!(versions[1].size, None);
    assert_eq!(versions[1].modified_by(), None);
}

#[tokio::test]
async fn versions_refuse_a_next_link_to_another_host() {
    let server = MockServer::start().await;
    Mock::given(method("GET")).and(path("/drives/D/items/F/versions"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "value": [], "@odata.nextLink": "https://example.test/versions"
        }))).expect(1).mount(&server).await;
    assert!(matches!(client(&server).versions("D", "F").await, Err(DriveError::Failed(_))));
}

#[tokio::test]
async fn restore_posts_once_with_the_expected_revision_and_explicit_empty_body() {
    for (status, changed) in [(204, false), (408, false), (412, true), (503, false)] {
        let server = MockServer::start().await;
        Mock::given(method("POST")).and(path("/drives/D/items/F/versions/1.0/restoreVersion"))
            .and(header("authorization", "Bearer T")).and(header("if-match", "\"old\""))
            .and(header("content-type", "application/json"))
            .respond_with(move |request: &Request| {
                let lengths: Vec<_> = request.headers.get_all("content-length").iter().collect();
                if lengths == ["0"] && request.body.is_empty() {
                    ResponseTemplate::new(status)
                } else {
                    ResponseTemplate::new(411)
                }
            }).expect(1).mount(&server).await;
        let outcome = client(&server).restore_version("D", "F", "1.0", "\"old\"").await;
        assert_eq!(outcome.is_ok(), status == 204, "{outcome:?}");
        assert_eq!(matches!(outcome, Err(WriteError::Changed)), changed);
        if status == 408 {
            assert!(matches!(outcome, Err(WriteError::Transient(_))));
        }
        if status == 503 {
            assert!(matches!(outcome, Err(WriteError::Throttled { .. })));
        }
    }
}
