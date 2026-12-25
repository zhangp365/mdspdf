mod common;
use common::*;
#[cfg(unix)]
use std::os::unix::fs::PermissionsExt;
use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Output},
    thread,
    time::Duration,
};

fn assert_no_staging_entries(dir: &Path) {
    for entry in fs::read_dir(dir).unwrap() {
        let name = entry.unwrap().file_name().to_string_lossy().into_owned();
        assert!(!name.starts_with(".mdspdf-"), "发现残留暂存项：{name}");
    }
}

#[test]
fn concurrent_normal_operations_produce_valid_outputs_without_staging_leftovers() {
    let dir = tempfile::tempdir().unwrap();
    let base_pdf = dir.path().join("base.pdf");
    let img_pdf = dir.path().join("images.pdf");
    let pw_file = dir.path().join("pw.txt");
    pdf(&base_pdf, 3, false);
    images::readable_fixture(&img_pdf);
    fs::write(&pw_file, "m3-normal-secret\n").unwrap();

    let handles: Vec<thread::JoinHandle<Output>> = (0..5usize)
        .map(|idx| {
            let base = base_pdf.clone();
            let img = img_pdf.clone();
            let pw = pw_file.clone();
            let out_root: PathBuf = dir.path().to_path_buf();
            thread::spawn(move || run_mixed_worker(idx, &base, &img, &pw, &out_root))
        })
        .collect();

    for (idx, handle) in handles.into_iter().enumerate() {
        let out = handle.join().unwrap();
        assert!(
            out.status.success(),
            "normal worker {idx} failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        let json: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
        assert_eq!(json["status"], "ok", "normal worker {idx}: {json}");
    }
    thread::sleep(Duration::from_millis(20));
    assert_no_staging_entries(dir.path());
}

#[test]
fn version_outputs_release_version_target_triple_and_commit() {
    let out = Command::new(env!("CARGO_BIN_EXE_mdspdf"))
        .arg("--version")
        .output()
        .unwrap();
    assert!(out.status.success());
    let text = String::from_utf8(out.stdout).unwrap();
    let first = text.lines().next().unwrap();
    assert!(
        first.starts_with(&format!("mdspdf {} (", env!("CARGO_PKG_VERSION"))),
        "{first}"
    );
    let expected_triple = if cfg!(windows) {
        "x86_64-pc-windows-msvc"
    } else if cfg!(target_os = "macos") {
        "aarch64-apple-darwin"
    } else if cfg!(target_arch = "aarch64") {
        "aarch64-unknown-linux-gnu"
    } else {
        "x86_64-unknown-linux-gnu"
    };
    assert!(first.contains(expected_triple), "{first}");
    assert!(first.ends_with(')'), "{first}");
}

#[cfg(feature = "test-hooks")]
fn run_failure_case(
    input: &Path,
    target: &Path,
    label: &str,
    envs: &[(&str, &str)],
    expected_exit: i32,
    expected_code: &str,
) {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_mdspdf"));
    cmd.args(["rotate", "--degrees", "90", "--force", "--json"])
        .arg(input)
        .arg("-o")
        .arg(target);
    if label == "timeout" {
        cmd.args(["--timeout-seconds", "1"]);
    }
    for (k, v) in envs {
        cmd.env(k, v);
    }
    let out = cmd.output().unwrap();
    assert_eq!(out.status.code(), Some(expected_exit), "{label}");
    let json: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(json["error"]["code"], expected_code, "{label}: {json}");
    assert_eq!(fs::read(target).unwrap(), b"original-target", "{label}");
    assert_no_staging_entries(target.parent().unwrap());
}

#[cfg(feature = "test-hooks")]
#[test]
fn write_failure_injection_cleans_staged_file_and_dir_without_clobbering() {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("in.pdf");
    pdf(&input, 3, false);

    let existing = dir.path().join("existing.pdf");
    fs::write(&existing, b"keep-original-bytes").unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_mdspdf"))
        .args(["rotate", "--degrees", "90", "--force", "--json"])
        .arg(&input)
        .arg("-o")
        .arg(&existing)
        .env("MDSPDF_TEST_FAIL_COMMIT", "ENOSPC")
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(5));
    let report: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(report["error"]["code"], "output_write_failed");
    assert_eq!(report["outputs"], serde_json::json!([]));
    assert_eq!(fs::read(&existing).unwrap(), b"keep-original-bytes");
    assert_no_staging_entries(dir.path());

    let parts = dir.path().join("parts");
    let split_out = Command::new(env!("CARGO_BIN_EXE_mdspdf"))
        .args(["split", "--json"])
        .arg(&input)
        .arg("-o")
        .arg(&parts)
        .env("MDSPDF_TEST_FAIL_COMMIT", "ENOSPC")
        .output()
        .unwrap();
    assert_eq!(split_out.status.code(), Some(5));
    let split_report: serde_json::Value = serde_json::from_slice(&split_out.stdout).unwrap();
    assert_eq!(split_report["error"]["code"], "output_write_failed");
    assert!(!parts.exists());
    assert_no_staging_entries(dir.path());
}

#[cfg(feature = "test-hooks")]
#[test]
fn failure_modes_clean_staging_and_preserve_existing_target() {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("in.pdf");
    pdf(&input, 2, false);
    let target = dir.path().join("target.pdf");
    fs::write(&target, b"original-target").unwrap();

    run_failure_case(
        &input,
        &target,
        "timeout",
        &[("MDSPDF_TEST_WORKER_SLEEP_MS", "30000")],
        6,
        "resource_limit",
    );
    run_failure_case(
        &input,
        &target,
        "cancel",
        &[
            ("MDSPDF_TEST_WORKER_SLEEP_MS", "30000"),
            ("MDSPDF_TEST_CANCEL_AFTER_MS", "150"),
        ],
        130,
        "interrupted",
    );
    run_failure_case(
        &input,
        &target,
        "cpp_exception",
        &[("MDSPDF_TEST_WORKER_CPP_EXCEPTION", "1")],
        5,
        "engine_failed",
    );
    run_failure_case(
        &input,
        &target,
        "worker_panic",
        &[("MDSPDF_TEST_WORKER_PANIC", "1")],
        1,
        "internal_error",
    );

    let panic_out = Command::new(env!("CARGO_BIN_EXE_mdspdf"))
        .args(["__panic", "--json"])
        .output()
        .unwrap();
    assert_eq!(panic_out.status.code(), Some(1));
    let panic_json: serde_json::Value = serde_json::from_slice(&panic_out.stdout).unwrap();
    assert_eq!(panic_json["error"]["code"], "internal_error");

    let next = dir.path().join("after-failures.pdf");
    report(
        &[
            "rotate".as_ref(),
            input.as_os_str(),
            "--degrees".as_ref(),
            "90".as_ref(),
            "-o".as_ref(),
            next.as_os_str(),
        ],
        0,
    );
    assert!(next.exists());
    assert_no_staging_entries(dir.path());
}

#[cfg(unix)]
#[test]
fn readonly_output_directory_fails_cleanly() {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("in.pdf");
    pdf(&input, 1, false);
    let ro_dir = dir.path().join("readonly");
    fs::create_dir(&ro_dir).unwrap();
    let existing = ro_dir.join("keep.pdf");
    fs::write(&existing, b"keep-ro").unwrap();
    fs::set_permissions(&ro_dir, fs::Permissions::from_mode(0o555)).unwrap();

    let uid = String::from_utf8(Command::new("id").arg("-u").output().unwrap().stdout).unwrap();
    if uid.trim() != "0" {
        let out = Command::new(env!("CARGO_BIN_EXE_mdspdf"))
            .args(["rotate", "--degrees", "90", "--json"])
            .arg(&input)
            .arg("-o")
            .arg(ro_dir.join("new.pdf"))
            .output()
            .unwrap();
        assert!(!out.status.success());
        assert!(!ro_dir.join("new.pdf").exists());
        assert_eq!(fs::read(&existing).unwrap(), b"keep-ro");
        assert_no_staging_entries(&ro_dir);
    }
    fs::set_permissions(&ro_dir, fs::Permissions::from_mode(0o755)).unwrap();
}

fn run_mixed_worker(idx: usize, base: &Path, img: &Path, pw: &Path, out_root: &Path) -> Output {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_mdspdf"));
    match idx % 5 {
        0 => {
            cmd.arg(base)
                .arg("-o")
                .arg(out_root.join(format!("c-{idx}.md")));
        }
        1 => {
            cmd.arg("merge")
                .arg(base)
                .arg(base)
                .arg("-o")
                .arg(out_root.join(format!("m-{idx}.pdf")));
        }
        2 => {
            cmd.arg("split")
                .arg(base)
                .arg("-o")
                .arg(out_root.join(format!("s-{idx}")));
        }
        3 => {
            cmd.arg("encrypt")
                .arg(base)
                .arg("--password-file")
                .arg(pw)
                .arg("-o")
                .arg(out_root.join(format!("e-{idx}.pdf")));
        }
        _ => {
            cmd.arg("extract-images")
                .arg(img)
                .arg("-o")
                .arg(out_root.join(format!("i-{idx}")));
        }
    }
    cmd.arg("--json").output().unwrap()
}

#[cfg(feature = "test-hooks")]
#[test]
fn concurrent_mixed_operations_and_one_cancelled_instance_succeed_cleanly() {
    let dir = tempfile::tempdir().unwrap();
    let base_pdf = dir.path().join("base.pdf");
    let img_pdf = dir.path().join("images.pdf");
    let pw_file = dir.path().join("pw.txt");
    pdf(&base_pdf, 3, false);
    images::readable_fixture(&img_pdf);
    fs::write(&pw_file, "m3-secret\n").unwrap();

    let cancelled_target = dir.path().join("cancelled.pdf");
    fs::write(&cancelled_target, b"stay-intact").unwrap();
    let cancel_handle = thread::spawn({
        let input = base_pdf.clone();
        let target = cancelled_target.clone();
        move || {
            Command::new(env!("CARGO_BIN_EXE_mdspdf"))
                .args(["rotate", "--degrees", "90", "--force", "--json"])
                .arg(&input)
                .arg("-o")
                .arg(&target)
                .env("MDSPDF_TEST_WORKER_SLEEP_MS", "30000")
                .env("MDSPDF_TEST_CANCEL_AFTER_MS", "150")
                .output()
                .unwrap()
        }
    });

    let handles: Vec<thread::JoinHandle<Output>> = (0..8usize)
        .map(|idx| {
            let base = base_pdf.clone();
            let img = img_pdf.clone();
            let pw = pw_file.clone();
            let out_root: PathBuf = dir.path().to_path_buf();
            thread::spawn(move || run_mixed_worker(idx, &base, &img, &pw, &out_root))
        })
        .collect();

    let cancel_out = cancel_handle.join().unwrap();
    assert_eq!(cancel_out.status.code(), Some(130));
    assert_eq!(fs::read(&cancelled_target).unwrap(), b"stay-intact");

    for (idx, handle) in handles.into_iter().enumerate() {
        let out = handle.join().unwrap();
        assert!(
            out.status.success(),
            "worker {idx} failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        let json: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
        assert_eq!(json["status"], "ok", "worker {idx}: {json}");
    }
    thread::sleep(Duration::from_millis(50));
    assert_no_staging_entries(dir.path());
}
