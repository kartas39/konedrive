//! Exercises the native version commands over the session bus.

mod common;

use std::sync::{Arc, Mutex};

use konedrive_dbus::{rows::{FileHistory, FileVersion}, testing::TestBus, ACCOUNTS_PATH, SERVICE_NAME};

#[derive(Clone, Default)]
struct Files {
    calls: Arc<Mutex<Vec<Vec<String>>>>,
    hold: String,
    removed: bool,
}

#[zbus::interface(name = "org.konedrive.Files")]
impl Files {
    fn versions(&self, path: &str) -> FileHistory {
        self.calls.lock().unwrap().push(vec!["versions".into(), path.into()]);
        FileHistory {
            drive_id: "D".into(),
            item_id: "F".into(),
            etag: if self.removed { String::new() } else { "revision".into() },
            restore_hold: self.hold.clone(),
            restore_blocked: String::new(),
            versions: if self.removed { Vec::new() } else { vec![
                FileVersion { id: "2.0".into(), modified_at: "2026-03-01T10:00:00Z".into(), modified_by: "Ada".into(), size: 12 },
                FileVersion { id: "1.0".into(), modified_at: String::new(), modified_by: String::new(), size: -1 },
            ] },
        }
    }

    fn clear_restore_hold(&self, path: &str, drive_id: &str, item_id: &str, etag: &str, token: &str) {
        let call = ["clear", path, drive_id, item_id, etag, token].map(str::to_owned);
        self.calls.lock().unwrap().push(call.to_vec());
    }

    fn restore_version(&self, path: &str, drive_id: &str, item_id: &str, etag: &str, version_id: &str) {
        let call = ["restore", path, drive_id, item_id, etag, version_id].map(str::to_owned);
        self.calls.lock().unwrap().push(call.to_vec());
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn version_commands_show_history_and_send_the_selected_version_after_confirmation() {
    let files = Files::default();
    let bus = TestBus::start();
    let _daemon = bus.builder().serve_at(ACCOUNTS_PATH, files.clone()).unwrap().name(SERVICE_NAME).unwrap().build().await.unwrap();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("notes.txt");
    std::fs::write(&path, "").unwrap();
    let shown = path.to_str().unwrap();
    let (listed, declined, missing, restored) = tokio::task::spawn_blocking({
        let address = bus.address().to_owned();
        let path = shown.to_owned();
        move || (
            common::run(&address, &["sync", "versions", &path]),
            common::run(&address, &["sync", "restore-version", &path, "1.0"]),
            common::run(&address, &["sync", "restore-version", &path, "missing", "--yes"]),
            common::run(&address, &["sync", "restore-version", &path, "1.0", "--yes"]),
        )
    }).await.unwrap();
    assert!(listed.status.success(), "{listed:?}");
    assert_eq!(common::out_text(&listed), "Version\tModified\tModified by\tBytes\n2.0\t2026-03-01T10:00:00Z\tAda\t12\n1.0\t—\t—\t—\n");
    assert!(!declined.status.success());
    assert!(common::err_text(&declined).contains("--yes"));
    assert!(!missing.status.success());
    assert!(common::err_text(&missing).contains("not in this file's version history"));
    assert!(restored.status.success(), "{restored:?}");
    assert!(common::out_text(&restored).contains("Restored version \"1.0\" in OneDrive"));
    assert_eq!(*files.calls.lock().unwrap(), vec![
        vec!["versions", shown],
        vec!["versions", shown],
        vec!["versions", shown],
        vec!["restore", shown, "D", "F", "revision", "1.0"],
    ]);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn clearing_a_restore_hold_requires_an_explicit_answer_after_displaying_history() {
    use std::{io::Write, process::Stdio};
    let files = Files { hold: "pending".into(), removed: true, ..Files::default() };
    let bus = TestBus::start();
    let _daemon = bus.builder().serve_at(ACCOUNTS_PATH, files.clone()).unwrap().name(SERVICE_NAME).unwrap().build().await.unwrap();
    let path = tempfile::NamedTempFile::new().unwrap();
    let shown = path.path().to_str().unwrap();
    let address = bus.address().to_owned();
    let target = shown.to_owned();
    tokio::task::spawn_blocking(move || {
        for (answer, cleared) in [("", false), ("n\n", false), ("y\n", true)] {
            let mut child = common::command(&address, &["sync", "clear-restore-hold", &target], &[])
                .stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap();
            child.stdin.take().unwrap().write_all(answer.as_bytes()).unwrap();
            let output = child.wait_with_output().unwrap();
            let prompt = common::err_text(&output);
            assert!(prompt.contains("OneDrive no longer has"));
            if answer.is_empty() {
                assert!(prompt.contains("Rerun clear-restore-hold and answer the prompt"));
                assert!(!prompt.contains("--yes"));
            }
            assert_eq!(output.status.success(), cleared);
        }
    }).await.unwrap();
    assert_eq!(*files.calls.lock().unwrap(), vec![
        vec!["versions", shown], vec!["versions", shown], vec!["versions", shown],
        vec!["clear", shown, "D", "F", "", "pending"],
    ]);
}
