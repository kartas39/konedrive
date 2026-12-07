use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use konedrive_graph::{drive::DriveClient, token::StaticToken};
use serde_json::json;
use wiremock::matchers::{body_bytes, header, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

use super::*;
use crate::account_folder::{
    folder::View,
    staged_folder::{end_running_sync, make_kept_parts, make_service_with_drive, publish_running_view, stage_running_sync},
    testing::parts,
};
use crate::mount::item_fixture::ItemFixture;

fn client(server: &MockServer) -> DriveClient {
    DriveClient::new(url::Url::parse(&format!("{}/", server.uri())).unwrap(), Arc::new(StaticToken::new("T"))).unwrap()
}

fn stage(fixture: &ItemFixture, drive: DriveClient, mode: Mode) -> (Arc<SyncService>, Arc<AtomicUsize>) {
    let (service, _) = make_service_with_drive(fixture, drive);
    let kept = make_kept_parts(fixture);
    parts(&service).account.state().update(|state| {
        state.mode = mode;
        state.live_drive = fixture.drive_id().as_str().into();
    });
    if mode == Mode::ReadWrite {
        kept.mount.switch_to_read_write().unwrap();
        fixture.sending_holds.set_listing_ended();
    }
    let cycles = publish_running_view(&service, fixture, kept);
    (service, cycles)
}

async fn end(service: &SyncService) {
    let view = service.view.send_replace(View::default());
    tokio::task::spawn_blocking(move || drop(view)).await.unwrap();
}

#[test]
fn a_cloud_only_file_lists_versions_without_opening_it() {
    let fixture = ItemFixture::new();
    let file = fixture.show_onedrive_file("notes.txt", b"cloud");
    let remote = file.onedrive_item.unwrap();
    let route = format!("/drives/{}/items/{}", remote.drive_id.as_str(), remote.item_id.as_str());
    fixture.runtime().block_on(async {
        let graph = MockServer::start().await;
        Mock::given(method("GET")).and(path(&route))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({"id": remote.item_id.as_str(), "eTag": "current"})))
            .expect(1).mount(&graph).await;
        Mock::given(method("GET")).and(path(format!("{route}/versions")))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({"value": [
                {"id": "2.0", "size": 5, "lastModifiedBy": {"user": {"displayName": "Ada"}}},
                {"id": "1.0"}
            ]}))).expect(1).mount(&graph).await;
        let (service, _) = stage(&fixture, client(&graph), Mode::ReadOnly);
        let history = service.versions(&fixture.disk_path("notes.txt")).await.unwrap();
        assert_eq!(history.item_id, remote.item_id.as_str());
        assert_eq!(history.etag, "current");
        assert!(history.restore_blocked.contains("read-write"));
        assert_eq!(history.versions[0].modified_by, "Ada");
        assert_eq!(history.versions[1].size, -1);
        let refusal = service.restore_version(&fixture.disk_path("notes.txt"), &history.drive_id, &history.item_id, &history.etag, "1.0").await.unwrap_err();
        assert!(refusal.to_string().contains("read-write"));
        assert_eq!(graph.received_requests().await.unwrap().len(), 2);
        assert!(!fixture.disk_path("notes.txt").exists());
        end(&service).await;
    });
}

#[test]
fn restore_checks_the_cloud_revision_and_schedules_a_listing() {
    let fixture = ItemFixture::new();
    let file = fixture.show_onedrive_file("notes.txt", b"cloud");
    let etag = file.onedrive_etag.unwrap();
    let remote = file.onedrive_item.unwrap();
    let (drive_id, item_id) = (remote.drive_id.as_str(), remote.item_id.as_str());
    let graph_drive_id = drive_id.to_ascii_uppercase();
    let route = format!("/drives/{graph_drive_id}/items/{item_id}");
    fixture.runtime().block_on(async {
        let graph = MockServer::start().await;
        Mock::given(method("GET")).and(path(&route))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({"id": item_id, "eTag": &etag})))
            .expect(2).mount(&graph).await;
        Mock::given(method("POST")).and(path(format!("{route}/versions/1.0/restoreVersion"))).and(header("if-match", etag.as_str()))
            .respond_with(ResponseTemplate::new(204)).expect(1).mount(&graph).await;
        let (service, cycles) = stage(&fixture, client(&graph), Mode::ReadWrite);
        parts(&service).account.state().update(|state| state.live_drive.clone_from(&graph_drive_id));
        let path = fixture.disk_path("notes.txt");
        let stale = service.restore_version(&path, drive_id, item_id, "stale", "1.0").await.unwrap_err();
        assert!(stale.to_string().contains("Reload"));
        service.restore_version(&path, drive_id, item_id, &etag, "1.0").await.unwrap();
        tokio::time::timeout(Duration::from_secs(2), async {
            while cycles.load(Ordering::SeqCst) == 0 {
                tokio::task::yield_now().await;
            }
        }).await.unwrap();
        assert_eq!(cycles.load(Ordering::SeqCst), 1);
        assert_eq!(graph.received_requests().await.unwrap().len(), 3);
        end(&service).await;
    });
}

#[test]
fn restore_refuses_unsent_changes_and_a_replaced_selection() {
    let fixture = ItemFixture::new();
    let file = fixture.show_onedrive_file("notes.txt", b"cloud");
    fixture.land_copy(file.local_item_id, b"cloud");
    fixture.change_file_here(file.local_item_id, b"unsent");
    let remote = file.onedrive_item.unwrap();
    fixture.runtime().block_on(async {
        let graph = MockServer::start().await;
        let (service, _) = stage(&fixture, client(&graph), Mode::ReadWrite);
        let path = fixture.disk_path("notes.txt");
        let drive = remote.drive_id.as_str();
        let stale = service.restore_version(&path, drive, "the-former-item", "current", "1.0").await.unwrap_err();
        assert!(stale.to_string().contains("Reload"));
        let dirty = service.restore_version(&path, drive, remote.item_id.as_str(), "current", "1.0").await.unwrap_err();
        assert!(dirty.to_string().contains("local changes"));
        assert!(graph.received_requests().await.unwrap().is_empty());
        assert_eq!(std::fs::read(path).unwrap(), b"unsent");
        end(&service).await;
    });
}

#[test]
fn a_restored_version_reaches_the_mount_through_the_normal_listing() {
    let fixture = ItemFixture::new();
    let file = fixture.show_onedrive_file("notes.txt", b"before");
    let local_id = file.local_item_id;
    fixture.land_copy(local_id, b"before");
    let remote = file.onedrive_item.unwrap();
    let (drive_id, item_id) = (remote.drive_id.as_str(), remote.item_id.as_str());
    let route = format!("/drives/{drive_id}/items/{item_id}");
    fixture.runtime().block_on(async {
        let graph = fixture.start_fake_onedrive().await;
        let etag = graph.with(|cloud| cloud.item(item_id).unwrap().etag.clone());
        Mock::given(method("GET")).and(path(&route))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({"id": item_id, "eTag": &etag})))
            .expect(1).mount(&graph.server).await;
        let cloud = Arc::clone(&graph.cloud);
        let restored_id = item_id.to_owned();
        Mock::given(method("POST")).and(path(format!("{route}/versions/1.0/restoreVersion")))
            .and(header("content-length", "0")).and(body_bytes(Vec::new()))
            .respond_with(move |_: &wiremock::Request| {
                cloud.lock().unwrap().edit(&restored_id, b"restored content");
                ResponseTemplate::new(204)
            }).expect(1).mount(&graph.server).await;
        let (service, _clock) = make_service_with_drive(&fixture, graph.client());
        parts(&service).account.state().update(|state| {
            state.mode = Mode::ReadWrite;
            state.live_drive = drive_id.into();
        });
        stage_running_sync(&service, &fixture, graph.client()).await;
        let holds = service.view().sending_holds.unwrap();
        crate::sync_tasks::tests::wait_until("sending is available", || !holds.is_held(StepClass::Metadata, service.clock.now())).await;
        let file_path = fixture.disk_path("notes.txt");
        assert_eq!(std::fs::read(&file_path).unwrap(), b"before");
        service.restore_version(&file_path, drive_id, item_id, &etag, "1.0").await.unwrap();

        let new_etag = graph.with(|cloud| cloud.item(item_id).unwrap().etag.clone());
        crate::sync_tasks::tests::wait_until("the mount has the remote restore and discards the old clean copy", || {
            fixture.find_item(local_id).is_some_and(|item| {
                item.onedrive_etag.as_deref() == Some(&new_etag) && item.file_sync_state() == Some(FileSyncState::RemoteOnly)
            })
        }).await;
        assert!(!file_path.exists());
        assert_eq!(graph.with(|cloud| cloud.item(item_id).unwrap().content.clone()), b"restored content");
        end_running_sync(&service).await;
    });
}

#[test]
fn an_unconfirmed_restore_holds_a_concurrent_edit_across_restart_until_review() {
    let fixture = ItemFixture::new();
    let file = fixture.show_onedrive_file("notes.txt", b"before");
    let row = file.local_item_id;
    fixture.land_copy(row, b"before");
    let remote = file.onedrive_item.unwrap();
    let (drive_id, item_id) = (remote.drive_id.as_str(), remote.item_id.as_str());
    let route = format!("/drives/{drive_id}/items/{item_id}");
    fixture.runtime().block_on(async {
        let graph = fixture.start_fake_onedrive().await;
        let cloud = Arc::clone(&graph.cloud);
        let id = item_id.to_owned();
        Mock::given(method("GET")).and(path(&route)).respond_with(move |_: &wiremock::Request| {
            let etag = cloud.lock().unwrap().item(&id).unwrap().etag.clone();
            ResponseTemplate::new(200).set_body_json(json!({"id": id, "eTag": etag}))
        }).mount(&graph.server).await;
        Mock::given(method("GET")).and(path(format!("{route}/versions")))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({"value": [{"id":"1.0"}]}))).mount(&graph.server).await;
        let posted = Arc::new(tokio::sync::Notify::new());
        let reached = posted.clone();
        Mock::given(method("POST")).and(path(format!("{route}/versions/1.0/restoreVersion")))
            .respond_with(move |_: &wiremock::Request| {
                reached.notify_one();
                ResponseTemplate::new(408).set_delay(Duration::from_millis(100))
            }).expect(1).mount(&graph.server).await;
        let (service, _) = stage(&fixture, graph.client(), Mode::ReadWrite);
        let path = fixture.disk_path("notes.txt");
        let before = file.onedrive_etag.unwrap();
        let (result, ()) = tokio::join!(service.restore_version(&path, drive_id, item_id, &before, "1.0"), async {
            posted.notified().await;
            fixture.change_file_here(row, b"my local edit");
        });
        assert!(result.unwrap_err().to_string().contains("did not confirm"));
        end(&service).await;

        // A new poller lists an unrelated edit on this very item. Neither a fresh
        // commit nor a changed eTag is proof of what happened to the timed-out POST.
        graph.with(|cloud| cloud.edit(item_id, b"another remote edit"));
        let (resumed, _) = make_service_with_drive(&fixture, graph.client());
        parts(&resumed).account.state().update(|state| {
            state.mode = Mode::ReadWrite;
            state.live_drive = drive_id.into();
        });
        stage_running_sync(&resumed, &fixture, graph.client()).await;
        let etag = graph.with(|cloud| cloud.item(item_id).unwrap().etag.clone());
        crate::sync_tasks::tests::wait_until("the later revision was listed", ||
            fixture.find_item(row).unwrap().onedrive_etag.as_ref() == Some(&etag)).await;
        let history = resumed.versions(&path).await.unwrap();
        assert!(!history.restore_hold.is_empty());
        assert_eq!(fixture.read_disk_file("notes.txt").unwrap(), b"my local edit");
        assert!(resumed.clear_restore_hold(&path, drive_id, item_id, &before, &history.restore_hold).await.is_err());
        assert!(resumed.clear_restore_hold(&path, drive_id, item_id, &etag, "another-restore").await.is_err());
        resumed.clear_restore_hold(&path, drive_id, item_id, &etag, &history.restore_hold).await.unwrap();
        crate::sync_tasks::tests::wait_until("conflict handling preserved the local edit", ||
            std::fs::read_dir(fixture.folder()).unwrap().flatten().any(|entry|
                entry.path() != path && std::fs::read(entry.path()).is_ok_and(|bytes| bytes == b"my local edit"))).await;
        assert_eq!(graph.with(|cloud| cloud.item(item_id).unwrap().content.clone()), b"another remote edit");
        end_running_sync(&resumed).await;
    });
}
