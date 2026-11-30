mod common;

use std::process::Command;

fn installer() -> Command {
    Command::new(format!("{}/scripts/install.sh", env!("CARGO_MANIFEST_DIR")))
}

fn assert_success(output: &std::process::Output) {
    assert!(
        output.status.success(),
        "stdout: {}\nstderr: {}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
#[test]
fn downloads_and_verifies_a_prebuilt_binary() {
    let releases = common::release_archive("0.1.0", env!("CARGO_BIN_EXE_tmux-leap"));
    let installation = tempfile::tempdir().unwrap();
    let binary = installation.path().join("bin/tmux-leap");

    let output = installer()
        .arg("download")
        .env("TMUX_LEAP_BIN", &binary)
        .env(
            "TMUX_LEAP_RELEASE_BASE_URL",
            format!("file://{}", releases.path().display()),
        )
        .output()
        .unwrap();
    assert_success(&output);

    let version = Command::new(&binary).arg("--version").output().unwrap();
    assert_success(&version);
    assert_eq!(
        String::from_utf8(version.stdout).unwrap(),
        "tmux-leap 0.1.0\n"
    );
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
#[test]
fn rejects_a_binary_with_an_invalid_checksum() {
    let releases = common::release_archive("0.1.0", env!("CARGO_BIN_EXE_tmux-leap"));
    let installation = tempfile::tempdir().unwrap();
    let binary = installation.path().join("bin/tmux-leap");
    let archive = releases
        .path()
        .join("v0.1.0/tmux-leap-v0.1.0-x86_64-unknown-linux-gnu.tar.gz");
    std::fs::write(&archive, corrupted_archive(&archive)).unwrap();

    let output = installer()
        .arg("download")
        .env("LC_ALL", "C")
        .env("TMUX_LEAP_BIN", &binary)
        .env(
            "TMUX_LEAP_RELEASE_BASE_URL",
            format!("file://{}", releases.path().display()),
        )
        .output()
        .unwrap();
    assert!(!output.status.success());
    assert!(!binary.exists());
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
fn corrupted_archive(path: &std::path::Path) -> Vec<u8> {
    let mut bytes = std::fs::read(path).unwrap();
    bytes.push(0);
    bytes
}

#[test]
fn builds_a_binary_from_source() {
    let installation = tempfile::tempdir().unwrap();
    let binary = installation.path().join("bin/tmux-leap");
    let target = installation.path().join("target");

    let output = installer()
        .arg("build")
        .env("CARGO_TARGET_DIR", &target)
        .env("TMUX_LEAP_BIN", &binary)
        .output()
        .unwrap();
    assert_success(&output);

    let version = Command::new(&binary).arg("--version").output().unwrap();
    assert_success(&version);
    assert_eq!(
        String::from_utf8(version.stdout).unwrap(),
        "tmux-leap 0.1.0\n"
    );
}
