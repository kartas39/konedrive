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
use crate::mount::item_fixture::{DiskMarksRead, ItemFixture};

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

#[test]
fn a_confirmed_hold_can_accept_verified_removal_before_sync_sees_it() {
    let hold = konedrive_tree::VersionRestore {
        id: "hold".into(),
        remote: konedrive_tree::OneDriveItemReference {
            drive_id: konedrive_tree::DriveId::new("drive").unwrap(),
            item_id: konedrive_tree::OneDriveItemId::new("notes"),
        },
        row: konedrive_tree::LocalItemId::ROOT,
        path: None,
        removing: false,
        confirmed: true,
        cached: Some(RemoteRevision::Present("old-etag".into())),
        listed: None,
    };
    assert_eq!(super::review_kind(&hold, &RemoteRevision::Removed), "removed");
    assert!(super::reviewed_revision(&hold, RemoteRevision::Removed, "").is_ok());
    assert!(super::reviewed_revision(&hold, RemoteRevision::Removed, "old-etag").is_err());
    assert!(super::reviewed_revision(&hold, RemoteRevision::Present("new-etag".into()), "new-etag").is_err());
}

#[test]
fn a_deleted_cloud_file_can_be_reviewed_and_its_local_edit_leaves_the_hold() {
    let fixture = ItemFixture::new();
    let file = fixture.show_onedrive_file("notes.txt", b"before");
    let row = file.local_item_id;
    fixture.land_copy(row, b"before");
    let remote = file.onedrive_item.unwrap();
    let (drive_id, item_id) = (remote.drive_id.as_str(), remote.item_id.as_str());
    fixture.runtime().block_on(async {
        let graph = fixture.start_fake_onedrive().await;
        let before = file.onedrive_etag.unwrap();
        let held_id = item_id.to_owned();
        assert!(fixture.write_rows(move |store| store.begin_version_restore(row, &held_id, &before)));
        fixture.change_file_here(row, b"my local edit");
        graph.with(|cloud| cloud.trash(item_id));

        let (service, _) = make_service_with_drive(&fixture, graph.client());
        parts(&service).account.state().update(|state| {
            state.mode = Mode::ReadWrite;
            state.live_drive = drive_id.into();
        });
        stage_running_sync(&service, &fixture, graph.client()).await;
        crate::sync_tasks::tests::wait_until("the deletion is listed", ||
            fixture.find_item(row).is_some_and(|item| item.onedrive.is_none())).await;

        // Also exercise the binding-free path while the original local edit remains.
        fixture.write_rows(move |store| store.item_store().give_up_binding(row, false));
        fixture.write_disk_marks("notes.txt", &DiskMarksRead { onedrive_item_id: None, is_whole: true, ctag: None });
        assert!(fixture.find_item(row).unwrap().onedrive_item.is_none());

        let local_path = fixture.disk_path("notes.txt");
        let menu = service.menu_part(std::slice::from_ref(&local_path)).await;
        let actions = crate::account_folder::menu::decide(
            &[local_path.to_str().unwrap().to_owned()], &[(vec![0], menu)], false,
        );
        assert_eq!(actions.version_history_path.as_deref(), local_path.to_str());
        let status = Arc::new(std::sync::atomic::AtomicU16::new(404));
        let answer = Arc::clone(&status);
        Mock::given(method("GET")).and(wiremock::matchers::path_regex(r"^/drives/[^/]+/items/notes\.txt$"))
            .respond_with(move |_: &wiremock::Request| ResponseTemplate::new(answer.load(Ordering::SeqCst)))
            .expect(6).mount(&graph.server).await;
        let history = service.versions(&local_path).await.unwrap();
        assert_eq!(history.item_id, item_id);
        assert!(history.etag.is_empty());
        assert!(history.versions.is_empty());
        assert!(!history.restore_hold.is_empty(), "a listing alone cannot clear an unconfirmed hold");
        assert_eq!(fixture.read_disk_file("notes.txt").unwrap(), b"my local edit");
        assert!(service.clear_restore_hold(&local_path, drive_id, item_id, "", "stale-token").await.is_err());
        assert!(service.clear_restore_hold(&local_path, drive_id, item_id, "stale-etag", &history.restore_hold).await.is_err());

        // A later permissions failure cannot be acknowledged as a deletion.
        status.store(403, Ordering::SeqCst);
        assert!(service.versions(&local_path).await.is_err());
        assert!(service.clear_restore_hold(&local_path, drive_id, item_id, "", &history.restore_hold).await.is_err());
        status.store(404, Ordering::SeqCst);
        service.clear_restore_hold(&local_path, drive_id, item_id, "", &history.restore_hold).await.unwrap();
        let held_id = item_id.to_owned();
        crate::sync_tasks::tests::wait_until("a fresh listing releases the reviewed deletion", ||
            fixture.read_rows({
                let id = held_id.clone();
                move |items| items.version_restore_hold(&id, &RemoteRevision::Removed)
            }).is_none()).await;
        assert_eq!(fixture.read_disk_file("notes.txt").unwrap(), b"my local edit");
        end_running_sync(&service).await;
    });
}

#[test]
fn an_unlinked_file_can_be_reviewed_by_hold_id_and_deleted_in_onedrive() {
    let fixture = ItemFixture::new();
    let file = fixture.show_onedrive_file("notes.txt", b"before");
    let row = file.local_item_id;
    fixture.land_copy(row, b"before");
    let remote = file.onedrive_item.unwrap();
    let item_id = remote.item_id.as_str();
    fixture.runtime().block_on(async {
        let graph = fixture.start_fake_onedrive().await;
        let etag = file.onedrive_etag.unwrap();
        let cloud_etag = etag.clone();
        let item = item_id.to_owned();
        assert!(fixture.write_rows(move |store| store.begin_version_restore(row, &item, &etag)));
        assert!(fixture.remove_here(row).unwrap().local.is_none());

        Mock::given(method("GET")).and(wiremock::matchers::path_regex(r"^/drives/[^/]+/items/notes\.txt$"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({"id":item_id, "eTag":cloud_etag})))
            .mount(&graph.server).await;
        Mock::given(method("GET")).and(wiremock::matchers::path_regex(r"^/drives/[^/]+/items/notes\.txt/versions$"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({"value":[{"id":"1.0"}]})))
            .expect(1).mount(&graph.server).await;

        let (service, _) = make_service_with_drive(&fixture, graph.client());
        parts(&service).account.state().update(|state| {
            state.mode = Mode::ReadWrite;
            state.live_drive = remote.drive_id.as_str().into();
        });
        stage_running_sync(&service, &fixture, graph.client()).await;
        let sending = service.view().sending_holds.unwrap();
        crate::sync_tasks::tests::wait_until("the first listing is complete", || !sending.is_held(StepClass::Metadata, service.clock.now())).await;

        let path = fixture.disk_path("notes.txt");
        assert!(!path.exists());
        assert!(service.versions(&path).await.is_err());
        assert!(graph.with(|cloud| cloud.item(item_id).is_some()));
        let mut holds = service.list_restore_holds().await.unwrap();
        assert_eq!(holds.len(), 1);
        let hold = holds.pop().unwrap();
        assert_eq!(hold.path, path.to_str().unwrap());
        assert!(hold.removing);

        let review = service.review_restore_hold(&hold.id).await.unwrap();
        assert!(review.removing);
        assert_eq!(review.versions[0].id, "1.0");
        assert!(service.clear_restore_hold_by_id(&hold.id, &review.etag, false).await.is_err());
        assert!(service.clear_restore_hold_by_id(&hold.id, "old-revision", true).await.is_err());
        assert!(graph.with(|cloud| cloud.item(item_id).is_some()));
        service.clear_restore_hold_by_id(&hold.id, &review.etag, review.removing).await.unwrap();

        crate::sync_tasks::tests::wait_until("ordinary sync sends the queued deletion", || graph.with(|cloud| cloud.item(item_id).is_none())).await;
        assert!(service.list_restore_holds().await.unwrap().is_empty());
        assert!(!path.exists());
        end_running_sync(&service).await;
    });
}

#[test]
fn a_new_queued_deletion_reopens_a_review_even_if_the_etag_is_the_same() {
    let fixture = ItemFixture::new();
    let file = fixture.show_onedrive_file("notes.txt", b"before");
    let row = file.local_item_id;
    let etag = file.onedrive_etag.unwrap();
    let expected = etag.clone();
    fixture.write_rows(move |store| store.begin_version_restore(row, "notes.txt", &expected));
    let token = fixture.read_rows(|reader| reader.version_restores_to_review()).remove(0).id;
    let reviewed = RestoreOutcome::Reviewed {
        token: token.clone(), revision: RemoteRevision::Present(etag.clone()), removing: false, from_listing: false,
    };
    assert!(fixture.write_rows(move |store| store.finish_version_restore("notes.txt", reviewed)));

    assert!(fixture.remove_here(row).unwrap().local.is_none());
    let revision = RemoteRevision::Present(etag.clone());
    assert_eq!(fixture.read_rows(move |reader| reader.version_restore_hold("notes.txt", &revision)), Some(token.clone()));
    fixture.write_listing(Vec::new());
    assert!(fixture.read_rows(|reader| reader.version_restore_items()).contains(&row));
    let hold = fixture.read_rows(|reader| reader.version_restores_to_review()).remove(0);
    assert!(hold.removing);
    assert_eq!(hold.id, token);

    let reviewed = RestoreOutcome::Reviewed {
        token, revision: RemoteRevision::Present(etag), removing: true, from_listing: false,
    };
    assert!(fixture.write_rows(move |store| store.finish_version_restore("notes.txt", reviewed)));
    fixture.write_listing(Vec::new());
    assert!(fixture.read_rows(|reader| reader.version_restore_items()).is_empty());
}

#[test]
fn a_confirmed_restore_without_live_etags_can_recover_from_a_completed_listing() {
    use konedrive_tree::ListingLink;

    let fixture = ItemFixture::new();
    let file = fixture.show_onedrive_file("notes.txt", b"before");
    let row = file.local_item_id;
    let remote = file.onedrive_item.unwrap();
    let before = file.onedrive_etag.unwrap();
    fixture.write_rows(move |store| {
        assert!(store.begin_version_restore(row, "notes.txt", &before)?);
        store.finish_version_restore("notes.txt", RestoreOutcome::Confirmed)
    });
    let revised = fixture.list_onedrive_file("notes.txt", b"restored");
    let expected = revised.onedrive_etag.unwrap();

    fixture.runtime().block_on(async {
        let graph = MockServer::start().await;
        let item = format!("/drives/{}/items/notes.txt", remote.drive_id.as_str());
        Mock::given(method("GET")).and(path(&item))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({"id": "notes.txt"})))
            .mount(&graph).await;
        Mock::given(method("GET")).and(path(format!("{item}/versions")))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({"value": [{"id":"1.0"}]})))
            .mount(&graph).await;

        let (first_service, _) = stage(&fixture, client(&graph), Mode::ReadWrite);
        let id = first_service.list_restore_holds().await.unwrap().remove(0).id;
        end(&first_service).await;
        let (resumed, _) = stage(&fixture, client(&graph), Mode::ReadWrite);
        assert_eq!(resumed.list_restore_holds().await.unwrap()[0].id, id);
        let review = resumed.review_restore_hold(&id).await.unwrap();
        assert_eq!((review.kind.as_str(), review.etag.as_str()), ("listing", expected.as_str()));
        resumed.clear_restore_hold_by_id(&id, &expected, false).await.unwrap();
        assert!(resumed.review_restore_hold(&id).await.unwrap_err().to_string().contains("already been reviewed"));

        let token = id.clone();
        fixture.write_rows(move |store| {
            let listing = store.item_store().begin_delta_listing()?;
            store.observe_confirmed_restore("notes.txt", &token, listing.id, Some(RemoteRevision::Present("contradictory".into())))?;
            store.item_store().write_listed_changes(listing.id, &[], listing.began_at_count, &ListingLink::DeltaLink("later".into()))
        });
        assert!(fixture.read_rows(|reader| reader.version_restore_items()).contains(&row));
        resumed.clear_restore_hold_by_id(&id, &expected, false).await.unwrap();

        fixture.write_rows(move |store| {
            let listing = store.item_store().begin_delta_listing()?;
            store.observe_confirmed_restore("notes.txt", &id, listing.id, Some(RemoteRevision::Present(String::new())))?;
            store.item_store().write_listed_changes(listing.id, &[], listing.began_at_count, &ListingLink::DeltaLink("latest".into()))
        });
        assert!(fixture.read_rows(|reader| reader.version_restore_items()).is_empty());
        end(&resumed).await;
    });
}

#[test]
fn replacing_a_disputed_restore_requires_an_actual_version_and_the_reviewed_live_etag() {
    let fixture = ItemFixture::new();
    let file = fixture.show_onedrive_file("notes.txt", b"before");
    let row = file.local_item_id;
    let remote = file.onedrive_item.unwrap();
    let before = file.onedrive_etag.unwrap();
    fixture.write_rows(move |store| {
        assert!(store.begin_version_restore(row, "notes.txt", &before)?);
        store.finish_version_restore("notes.txt", RestoreOutcome::Confirmed)
    });
    fixture.write_listing(Vec::new());

    fixture.runtime().block_on(async {
        let graph = MockServer::start().await;
        let item = format!("/drives/{}/items/notes.txt", remote.drive_id.as_str());
        Mock::given(method("GET")).and(path(&item))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({"id":"notes.txt","eTag":"B"})))
            .mount(&graph).await;
        Mock::given(method("GET")).and(path(format!("{item}/versions")))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({"value": [{"id":"1.0"}]})))
            .mount(&graph).await;
        Mock::given(method("POST")).and(path(format!("{item}/versions/1.0/restoreVersion"))).and(header("if-match", "B"))
            .respond_with(ResponseTemplate::new(204)).expect(1).mount(&graph).await;
        let (service, _) = stage(&fixture, client(&graph), Mode::ReadWrite);

        let id = service.list_restore_holds().await.unwrap().remove(0).id;
        let review = service.review_restore_hold(&id).await.unwrap();
        assert_eq!((review.kind.as_str(), review.etag.as_str()), ("mismatch", "B"));
        assert!(service.clear_restore_hold_by_id(&id, "B", false).await.is_err());
        assert!(service.restore_held_version(&id, "B", "A").await.is_err(), "a listing eTag is not a version ID");
        assert!(service.restore_held_version(&id, "stale", "1.0").await.is_err());
        service.restore_held_version(&id, "B", "1.0").await.unwrap();
        assert!(fixture.read_rows(|reader| reader.version_restore_items()).contains(&row));
        end(&service).await;
    });
}
