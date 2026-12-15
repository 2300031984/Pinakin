//! End-to-end: `pinakin shot` against a mock Screenshot portal on a private bus.

mod support;

use std::path::{Path, PathBuf};
use std::process::Output;

use support::{MockPortal, PrivateBus, Reply, TINY_PNG};

async fn run_shot(bus: &PrivateBus, dir: &Path) -> Output {
    tokio::process::Command::new(env!("CARGO_BIN_EXE_pinakin"))
        .args(["shot", "--dir"])
        .arg(dir)
        .env("DBUS_SESSION_BUS_ADDRESS", &bus.address)
        .output()
        .await
        .unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn shot_saves_screenshot_and_prints_path() {
    let bus = PrivateBus::start();
    let tmp = tempfile::tempdir().unwrap();
    let portal_dir = tmp.path().join("portal");
    std::fs::create_dir(&portal_dir).unwrap();
    let out_dir = tmp.path().join("shots");
    let portal = MockPortal::start(&bus, Reply::Success, &portal_dir).await;

    let out = run_shot(&bus, &out_dir).await;

    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "shot failed: {stderr}");
    let stdout = String::from_utf8(out.stdout).unwrap();
    let printed = PathBuf::from(stdout.trim_end());
    assert_eq!(stdout.lines().count(), 1, "stdout should be just the path: {stdout:?}");

    // Saved into the requested folder with a timestamped name.
    assert_eq!(printed.parent().unwrap(), out_dir);
    let name = printed.file_name().unwrap().to_str().unwrap();
    assert!(name.starts_with("pinakin-") && name.ends_with(".png"), "{name}");
    assert_eq!(std::fs::read(&printed).unwrap(), TINY_PNG);

    // The portal's own copy was moved, not left behind.
    assert_eq!(std::fs::read_dir(&portal_dir).unwrap().count(), 0);

    // Exactly one non-interactive request was made.
    let calls = portal.calls.lock().unwrap().clone();
    assert_eq!(calls, vec![(String::new(), Some(false))]);
}

#[tokio::test(flavor = "multi_thread")]
async fn two_shots_in_a_row_get_distinct_files() {
    let bus = PrivateBus::start();
    let tmp = tempfile::tempdir().unwrap();
    let out_dir = tmp.path().join("shots");
    let _portal = MockPortal::start(&bus, Reply::Success, tmp.path()).await;

    let a = run_shot(&bus, &out_dir).await;
    let b = run_shot(&bus, &out_dir).await;

    assert!(a.status.success() && b.status.success());
    assert_ne!(a.stdout, b.stdout);
    assert_eq!(std::fs::read_dir(&out_dir).unwrap().count(), 2);
}

#[tokio::test(flavor = "multi_thread")]
async fn portal_denial_is_reported_with_code() {
    let bus = PrivateBus::start();
    let tmp = tempfile::tempdir().unwrap();
    let out_dir = tmp.path().join("shots");
    let _portal = MockPortal::start(&bus, Reply::Code(2), tmp.path()).await;

    let out = run_shot(&bus, &out_dir).await;

    assert!(!out.status.success());
    assert!(out.stdout.is_empty());
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("[portal_denied]"), "{stderr}");
    assert!(!out_dir.exists(), "nothing should be written on denial");
}

#[tokio::test(flavor = "multi_thread")]
async fn portal_cancel_is_reported_with_code() {
    let bus = PrivateBus::start();
    let tmp = tempfile::tempdir().unwrap();
    let _portal = MockPortal::start(&bus, Reply::Code(1), tmp.path()).await;

    let out = run_shot(&bus, &tmp.path().join("shots")).await;

    assert!(!out.status.success());
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("[portal_cancelled]"), "{stderr}");
}

#[tokio::test(flavor = "multi_thread")]
async fn missing_portal_is_reported_with_code() {
    let bus = PrivateBus::start(); // no mock portal on this bus
    let tmp = tempfile::tempdir().unwrap();

    let out = run_shot(&bus, &tmp.path().join("shots")).await;

    assert!(!out.status.success());
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("[portal_unavailable]"), "{stderr}");
}
