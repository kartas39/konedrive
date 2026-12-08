use super::*;

fn version(text: &str) -> Option<BuildVersion> {
    BuildVersion::parse(text)
}

#[test]
fn githubs_answer_is_read() {
    let answer = br#"{"tag_name": "v0.3.0", "html_url": "https://github.com/kartas39/konedrive/releases/tag/v0.3.0", "body": "x"}"#;
    assert_eq!(
        read(answer),
        Some(LatestRelease { tag: "v0.3.0".into(), page: "https://github.com/kartas39/konedrive/releases/tag/v0.3.0".into() })
    );
    assert_eq!(read(br#"{"tag_name": "v0.3.0", "html_url": "http://example.com"}"#), None);
    assert_eq!(read(br#"{"message": "Not Found"}"#), None);
    assert_eq!(read(b"not json"), None);
}

#[test]
fn a_newer_release_is_notified_once() {
    assert_eq!(find(version("0.2.4"), version("0.2.5"), None), Finding::NewerNotNotified);
    assert_eq!(find(version("0.2.4"), version("0.2.5"), version("0.2.5")), Finding::NewerNotified);
    assert_eq!(find(version("0.2.4"), version("0.2.6"), version("0.2.5")), Finding::NewerNotNotified);
    assert_eq!(find(version("0.2.5-dev.3"), version("0.2.5"), None), Finding::NewerNotNotified);
    assert_eq!(find(version("0.2.5"), version("0.2.5"), None), Finding::NotNewer);
    assert_eq!(find(None, version("0.2.5"), None), Finding::NotNewer);
}

static FOUND: std::sync::Mutex<Vec<LatestRelease>> = std::sync::Mutex::new(Vec::new());

fn found(release: LatestRelease) {
    FOUND.lock().unwrap().push(release);
}

/// GitHub is asked, as KOneDrive of its version, only once the check is turned on; its answer
/// goes on.
#[tokio::test]
async fn github_is_asked_only_while_the_check_is_on() {
    use wiremock::matchers::{header, method, path};
    let server = wiremock::MockServer::start().await;
    wiremock::Mock::given(method("GET"))
        .and(path("/releases/latest"))
        .and(header("User-Agent", "KOneDrive/0.2.4"))
        .respond_with(wiremock::ResponseTemplate::new(200).set_body_string(
            r#"{"tag_name": "v0.2.5", "html_url": "https://github.com/kartas39/konedrive/releases/tag/v0.2.5"}"#,
        ))
        .mount(&server)
        .await;
    let (enabled, receiver) = tokio::sync::watch::channel(false);
    let check = tokio::spawn(run(format!("{}/releases/latest", server.uri()), "0.2.4".into(), receiver, found));

    tokio::time::sleep(std::time::Duration::from_millis(200)).await;
    assert!(server.received_requests().await.unwrap().is_empty());

    enabled.send(true).unwrap();
    for _ in 0..200 {
        if !FOUND.lock().unwrap().is_empty() {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    assert_eq!(
        *FOUND.lock().unwrap(),
        [LatestRelease { tag: "v0.2.5".into(), page: "https://github.com/kartas39/konedrive/releases/tag/v0.2.5".into() }]
    );
    check.abort();
}
