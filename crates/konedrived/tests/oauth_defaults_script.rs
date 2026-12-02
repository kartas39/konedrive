//! A maintainer's shared OAuth settings reach Source0 and never rewrite the checkout.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const CLIENT: &str = "0f8fad5b-d9cb-469f-a165-70867728950e";
const DEFAULTS: &str = "crates/konedrived/src/config/oauth_defaults.rs";

fn repository() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn helper(args: &[&str]) -> Output {
    Command::new("sh").arg(repository().join("scripts/oauth-defaults.sh")).args(args).output().unwrap()
}

fn success(output: Output) -> Output {
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    output
}

#[test]
fn a_shared_registration_defaults_to_common_and_can_select_another_audience() {
    let dir = tempfile::tempdir().unwrap();
    let target = dir.path().join(DEFAULTS);
    std::fs::create_dir_all(target.parent().unwrap()).unwrap();
    std::fs::write(&target, "original defaults").unwrap();
    for (argument, variant) in [(None, "Common"), (Some("consumers"), "Consumers"), (Some("organizations"), "Organizations")] {
        let mut args = vec!["write", dir.path().to_str().unwrap(), CLIENT];
        if let Some(argument) = argument { args.push(argument); }
        success(helper(&args));
        let written = std::fs::read_to_string(&target).unwrap();
        assert!(written.contains(&format!("DEFAULT_CLIENT_ID: &str = \"{CLIENT}\"")));
        assert!(written.contains(&format!("DEFAULT_OAUTH_TENANT: Tenant = Tenant::{variant}")));
    }
}

#[test]
fn invalid_registration_settings_never_overwrite_defaults() {
    let dir = tempfile::tempdir().unwrap();
    let target = dir.path().join(DEFAULTS);
    std::fs::create_dir_all(target.parent().unwrap()).unwrap();
    std::fs::write(&target, "original defaults").unwrap();
    let injected = format!("{CLIENT}\ninvalid");
    for (client, tenant) in [("", "common"), ("not-a-guid", "common"), (injected.as_str(), "common"), (CLIENT, "unknown"), (CLIENT, "common\nConsumers")] {
        assert!(!helper(&["write", dir.path().to_str().unwrap(), client, tenant]).status.success());
        assert_eq!(std::fs::read_to_string(&target).unwrap(), "original defaults");
    }
    assert!(!helper(&["write", "/nonexistent-source-tree", CLIENT]).status.success());
}

#[test]
fn the_source_archive_carries_the_shared_defaults_without_changing_the_checkout() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    for file in ["scripts/build-rpm.sh", "scripts/version.sh", "scripts/oauth-defaults.sh", "packaging/rpm/konedrive.spec", "Cargo.toml", "Cargo.lock", DEFAULTS] {
        let target = root.join(file);
        std::fs::create_dir_all(target.parent().unwrap()).unwrap();
        std::fs::copy(repository().join(file), target).unwrap();
    }
    success(Command::new("git").args(["init", "--quiet"]).current_dir(root).output().unwrap());
    success(Command::new("git").args(["add", "."]).current_dir(root).output().unwrap());
    success(Command::new("git").args(["-c", "user.name=Test", "-c", "user.email=test@example.invalid", "commit", "--quiet", "-m", "test sources"])
        .current_dir(root).output().unwrap());
    // Vendoring is outside this test: stand in for it without network or a crate download.
    let bin = root.join("test-bin");
    std::fs::create_dir(&bin).unwrap();
    let cargo = bin.join("cargo");
    std::fs::write(&cargo, "#!/bin/sh\n[ \"$1\" = vendor ] || exit 1\nmkdir crates-io\nprintf '[source.crates-io]\\n'\n").unwrap();
    std::fs::set_permissions(&cargo, std::fs::Permissions::from_mode(0o755)).unwrap();
    let original = std::fs::read(root.join(DEFAULTS)).unwrap();
    let output = Command::new("sh").arg(root.join("scripts/build-rpm.sh")).arg("--sources-only")
        .env("PATH", format!("{}:{}", bin.display(), std::env::var("PATH").unwrap()))
        .env("KONEDRIVE_CLIENT_ID", CLIENT).env("KONEDRIVE_OAUTH_TENANT", "common")
        .current_dir(root).output().unwrap();
    success(output);
    let archives: Vec<_> = std::fs::read_dir(root.join("target/rpm/SOURCES")).unwrap().map(|p| p.unwrap().path())
        .filter(|p| !p.file_name().unwrap().to_string_lossy().contains("-vendor")).collect();
    assert_eq!(archives.len(), 1);
    let archive_root = archives[0].file_name().unwrap().to_str().unwrap().trim_end_matches(".tar.gz");
    let extracted = success(Command::new("tar").arg("-xOf").arg(&archives[0]).arg(format!("{archive_root}/{DEFAULTS}")).output().unwrap());
    let text = String::from_utf8(extracted.stdout).unwrap();
    assert!(text.contains(CLIENT) && text.contains("Tenant::Common"), "{text}");
    assert_eq!(std::fs::read(root.join(DEFAULTS)).unwrap(), original);
}
