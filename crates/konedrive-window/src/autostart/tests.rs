use super::*;

#[test]
fn the_program_is_quoted_only_when_it_must_be() {
    assert_eq!(exec_argument("/usr/bin/konedrive"), "/usr/bin/konedrive");
    assert_eq!(exec_argument("/opt/my apps/konedrive"), "\"/opt/my apps/konedrive\"");
    assert_eq!(exec_argument("/opt/$x/k"), "\"/opt/\\\\$x/k\"");
    assert_eq!(exec_argument("/opt/a\\b"), "\"/opt/a\\\\\\\\b\"");
    assert_eq!(exec_argument("/opt/100%/k"), "/opt/100%%/k");
}

fn autostart(dir: &tempfile::TempDir) -> Autostart {
    Autostart {
        entry_path: dir.path().join("autostart/org.konedrive.KOneDrive.desktop"),
        program: "/usr/bin/konedrive".into(),
        config: Konedriverc::at(dir.path().join("konedriverc")),
    }
}

#[test]
fn the_first_run_turns_it_on_once() {
    let dir = tempfile::tempdir().unwrap();
    let autostart = autostart(&dir);
    autostart.apply_first_run_default().unwrap();
    assert!(autostart.enabled());
    assert!(std::fs::read_to_string(&autostart.entry_path).unwrap().contains("Exec=/usr/bin/konedrive --background\n"));
    autostart.set_enabled(false).unwrap();
    autostart.apply_first_run_default().unwrap();
    assert!(!autostart.enabled());
}
