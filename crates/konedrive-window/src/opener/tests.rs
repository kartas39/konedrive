use super::*;

#[test]
fn a_path_becomes_a_file_uri() {
    assert_eq!(file_uri("/home/u/My File#1.txt").as_deref(), Some("file:///home/u/My%20File%231.txt"));
    assert_eq!(file_uri("relative"), None);
}

static SHOWN: std::sync::Mutex<Vec<(Vec<String>, String)>> = std::sync::Mutex::new(Vec::new());

/// The file manager's `ShowItems`.
struct FakeFileManager;

#[zbus::interface(name = "org.freedesktop.FileManager1")]
impl FakeFileManager {
    fn show_items(&self, uris: Vec<String>, startup_id: String) {
        SHOWN.lock().unwrap().push((uris, startup_id));
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_file_manager_shows_the_file_with_the_token() {
    let bus = konedrive_dbus::testing::TestBus::start();
    let _manager = bus
        .builder()
        .serve_at("/org/freedesktop/FileManager1", FakeFileManager)
        .unwrap()
        .name("org.freedesktop.FileManager1")
        .unwrap()
        .build()
        .await
        .unwrap();
    show_items(&bus.connect().await, &["/home/u/OneDrive/a b.txt".into()], Some("token-1")).await.unwrap();
    assert_eq!(*SHOWN.lock().unwrap(), [(vec!["file:///home/u/OneDrive/a%20b.txt".to_owned()], "token-1".to_owned())]);
}
