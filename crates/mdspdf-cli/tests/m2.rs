mod common;
#[cfg(feature = "test-hooks")]
use common::*;
use std::fs;
#[cfg(feature = "test-hooks")]
use std::process::Command;

#[cfg(feature = "test-hooks")]
#[test]
fn cancellation_preserves_destination_and_other_instance() {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("in.pdf");
    let output = dir.path().join("existing.pdf");
    pdf(&input, 3, false);
    fs::write(&output, b"keep me").unwrap();
    let mut slow = Command::new(env!("CARGO_BIN_EXE_mdspdf"))
        .args(["rotate", "--degrees", "90", "--force", "--json"])
        .arg(&input)
        .arg("-o")
        .arg(&output)
        .env("MDSPDF_TEST_CANCEL_AFTER_MS", "200")
        .env("MDSPDF_TEST_WORKER_SLEEP_MS", "30000")
        .stdout(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    let info = report(&[input.as_os_str()], 0);
    assert_eq!(info["pages"], 3);
    assert_eq!(slow.wait().unwrap().code(), Some(130));
    let mut stdout = String::new();
    use std::io::Read;
    slow.stdout
        .take()
        .unwrap()
        .read_to_string(&mut stdout)
        .unwrap();
    let json: serde_json::Value = serde_json::from_str(&stdout).unwrap();
    assert_eq!(json["error"]["code"], "interrupted");
    assert_eq!(fs::read(output).unwrap(), b"keep me");
    assert!(fs::read_dir(dir.path()).unwrap().all(|e| {
        !e.unwrap()
            .file_name()
            .to_string_lossy()
            .starts_with(".mdspdf-")
    }));
}

#[cfg(feature = "test-hooks")]
#[test]
fn cancellation_during_pandoc() {
    let dir = tempfile::tempdir().unwrap();
    let fake = dir.path().join(if cfg!(windows) {
        "pandoc.exe"
    } else {
        "pandoc"
    });
    fs::copy(env!("CARGO_BIN_EXE_mdspdf"), fake).unwrap();
    let input = dir.path().join("in.md");
    let output = dir.path().join("out.docx");
    fs::write(&input, "# Test").unwrap();
    let result = Command::new(env!("CARGO_BIN_EXE_mdspdf"))
        .arg(&input)
        .arg("-o")
        .arg(&output)
        .arg("--json")
        .env("PATH", dir.path())
        .env("MDSPDF_TEST_PANDOC_VERSION", "3.10")
        .env("MDSPDF_TEST_PANDOC_SLEEP_MS", "30000")
        .env("MDSPDF_TEST_CANCEL_AFTER_MS", "500")
        .output()
        .unwrap();
    assert_eq!(result.status.code(), Some(130));
    assert!(!output.exists());
}

#[test]
fn directory_quota_is_checked_before_publish() {
    let dir = tempfile::tempdir().unwrap();
    let destination = dir.path().join("out");
    let staged = mdspdf_core::DirectoryOutput::prepare(&destination).unwrap();
    let file = fs::File::create(staged.path().join("large")).unwrap();
    file.set_len(mdspdf_core::MAX_OUTPUT_BYTES + 1).unwrap();
    drop(file);
    assert!(matches!(
        staged.commit(),
        Err(mdspdf_core::OutputError::OutputTooLarge(_))
    ));
    assert!(!destination.exists());
}
