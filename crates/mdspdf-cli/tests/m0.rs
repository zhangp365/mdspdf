use lopdf::{Document, Object, Stream, dictionary};
#[cfg(feature = "test-hooks")]
use std::time::Duration;
use std::{fs, path::Path, process::Command};

fn pdf(path: &Path, labels: &[&str]) {
    let mut doc = Document::with_version("1.7");
    let pages = doc.new_object_id();
    let font = doc.add_object(
        dictionary! { "Type" => "Font", "Subtype" => "Type1", "BaseFont" => "Helvetica" },
    );
    let resources = doc.add_object(dictionary! { "Font" => dictionary! { "F1" => font } });
    let mut kids = Vec::new();
    for label in labels {
        let content = doc.add_object(Stream::new(
            dictionary! {},
            format!("BT /F1 12 Tf 30 700 Td ({label}) Tj ET").into_bytes(),
        ));
        let page = doc.add_object(dictionary! { "Type" => "Page", "Parent" => pages, "MediaBox" => vec![0.into(), 0.into(), 595.into(), 842.into()], "Resources" => resources, "Contents" => content });
        kids.push(Object::Reference(page));
    }
    doc.objects.insert(
        pages,
        Object::Dictionary(
            dictionary! { "Type" => "Pages", "Kids" => kids, "Count" => labels.len() as i64 },
        ),
    );
    let catalog = doc.add_object(dictionary! { "Type" => "Catalog", "Pages" => pages });
    doc.trailer.set("Root", catalog);
    doc.save(path).unwrap();
}

#[test]
fn merge_order_rotation_and_transaction() {
    let dir = tempfile::tempdir().unwrap();
    let a = dir.path().join("中文 空格 a.pdf");
    let b = dir.path().join("b.pdf");
    let merged = dir.path().join("merged.pdf");
    let rotated = dir.path().join("rotated.pdf");
    pdf(&a, &["page A", "page B"]);
    pdf(&b, &["page C"]);
    let original = fs::read(&a).unwrap();
    let result = Command::new(env!("CARGO_BIN_EXE_mdspdf"))
        .arg("merge")
        .args([&a, &b])
        .arg("-o")
        .arg(&merged)
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let doc = Document::load(&merged).unwrap();
    assert_eq!(doc.get_pages().len(), 3);
    for (number, expected) in [(1, "page A"), (2, "page B"), (3, "page C")] {
        assert!(doc.extract_text(&[number]).unwrap().contains(expected));
    }
    let result = Command::new(env!("CARGO_BIN_EXE_mdspdf"))
        .arg("rotate")
        .arg(&merged)
        .args(["--degrees", "90", "-o"])
        .arg(&rotated)
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let doc = Document::load(&rotated).unwrap();
    for id in doc.get_pages().values() {
        assert_eq!(
            doc.get_dictionary(*id)
                .unwrap()
                .get(b"Rotate")
                .unwrap()
                .as_i64()
                .unwrap(),
            90
        );
    }
    let before = fs::read(&merged).unwrap();
    let failed = Command::new(env!("CARGO_BIN_EXE_mdspdf"))
        .arg("merge")
        .args([&a, &b])
        .arg("-o")
        .arg(&merged)
        .output()
        .unwrap();
    assert_eq!(failed.status.code(), Some(2));
    assert_eq!(fs::read(&merged).unwrap(), before);
    assert_eq!(fs::read(&a).unwrap(), original);
    let invalid = dir.path().join("invalid.pdf");
    fs::write(&invalid, b"invalid PDF").unwrap();
    let missing = dir.path().join("failed.pdf");
    let failed = Command::new(env!("CARGO_BIN_EXE_mdspdf"))
        .arg("merge")
        .args([&a, &invalid])
        .arg("-o")
        .arg(&missing)
        .output()
        .unwrap();
    assert!(!failed.status.success());
    assert!(!missing.exists());
    assert!(!fs::read_dir(dir.path()).unwrap().any(|e| {
        e.unwrap()
            .file_name()
            .to_string_lossy()
            .starts_with(".mdspdf-")
    }));
}

#[cfg(feature = "test-hooks")]
#[test]
fn cpp_exceptions_stay_inside_abi_and_next_call_succeeds() {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("valid.pdf");
    pdf(&input, &["valid after exception"]);
    for unknown in [false, true] {
        let destination = dir.path().join("never-committed.pdf");
        {
            let output =
                mdspdf_core::Output::prepare(&destination, std::slice::from_ref(&input)).unwrap();
            assert!(engine_qpdf::inject_exception(unknown).is_err());
            assert_eq!(fs::metadata(output.path()).unwrap().len(), 0);
        }
        assert!(!destination.exists());
        assert_eq!(engine_qpdf::page_count(&input).unwrap(), 1);
    }
}

#[cfg(feature = "test-hooks")]
#[test]
fn timeout_terminates_worker_and_descendant() {
    let dir = tempfile::tempdir().unwrap();
    let pid_file = dir.path().join("pids");
    let request = dir.path().join("sleep.json");
    fs::write(&request, serde_json::to_vec(&serde_json::json!({"Sleep": {"milliseconds": 30_000, "pid_file": pid_file, "descendant": true}})).unwrap()).unwrap();
    let result = mdspdf_core::run(
        Path::new(env!("CARGO_BIN_EXE_mdspdf")),
        &["__worker".into(), request.into_os_string()],
        mdspdf_core::Budget::after(Duration::from_secs(10)),
    );
    assert!(
        matches!(result, Err(mdspdf_core::ProcessError::Timeout)),
        "{result:?}"
    );
    let pids = fs::read_to_string(pid_file).expect("工作进程已运行到派生子进程");
    for pid in pids.split_whitespace() {
        #[cfg(windows)]
        {
            let result = Command::new("tasklist")
                .args(["/FI", &format!("PID eq {pid}"), "/FO", "CSV", "/NH"])
                .output()
                .unwrap();
            assert!(!String::from_utf8_lossy(&result.stdout).contains(&format!("\"{pid}\"")));
        }
        #[cfg(target_os = "linux")]
        {
            let limit = std::time::Instant::now() + Duration::from_secs(1);
            while let Ok(stat) = fs::read_to_string(format!("/proc/{pid}/stat")) {
                if stat.split(") ").nth(1).unwrap().starts_with('Z') {
                    break;
                }
                assert!(
                    std::time::Instant::now() < limit,
                    "派生进程 {pid} 仍在运行：{stat}"
                );
                std::thread::sleep(Duration::from_millis(10));
            }
        }
        #[cfg(target_os = "macos")]
        {
            let limit = std::time::Instant::now() + Duration::from_secs(1);
            loop {
                let output = Command::new("ps")
                    .args(["-o", "state=", "-p", pid])
                    .output()
                    .unwrap();
                let state = String::from_utf8_lossy(&output.stdout).trim().to_owned();
                if !output.status.success() || state.is_empty() || state.starts_with('Z') {
                    break;
                }
                assert!(
                    std::time::Instant::now() < limit,
                    "派生进程 {pid} 仍在运行：{state}"
                );
                std::thread::sleep(Duration::from_millis(10));
            }
        }
    }
}

#[cfg(feature = "test-hooks")]
#[test]
fn isolated_worker_strips_env_and_blocks_child_spawn() {
    assert!(std::env::var_os("CARGO_MANIFEST_DIR").is_some());
    let dir = tempfile::tempdir().unwrap();
    let request = dir.path().join("probe.json");
    let response = dir.path().join("response.json");
    fs::write(
        &request,
        serde_json::to_vec(&serde_json::json!({
            "ProbeIsolation": {"secret_env": "CARGO_MANIFEST_DIR"}
        }))
        .unwrap(),
    )
    .unwrap();
    mdspdf_core::run_worker(
        Path::new(env!("CARGO_BIN_EXE_mdspdf")),
        &[
            "__worker".into(),
            request.into_os_string(),
            response.as_os_str().to_owned(),
        ],
        mdspdf_core::Budget::after(Duration::from_secs(10)),
        mdspdf_core::WorkerPolicy::strict(),
    )
    .unwrap();
    let payload: serde_json::Value = serde_json::from_slice(&fs::read(&response).unwrap()).unwrap();
    let report = &payload["Ok"];
    assert_eq!(report["has_secret_env"], serde_json::json!(false));
    if cfg!(windows) || report["sandbox_applied"] == serde_json::json!(true) {
        assert_eq!(report["spawn_blocked"], serde_json::json!(true));
    }
    if cfg!(unix) && report["sandbox_applied"] == serde_json::json!(true) {
        assert_eq!(report["network_blocked"], serde_json::json!(true));
    }
}

#[cfg(target_os = "macos")]
#[test]
fn guard_rejects_direct_external_invocation() {
    let output = Command::new(env!("CARGO_BIN_EXE_mdspdf"))
        .args([
            "__guard",
            "--parent",
            &std::process::id().to_string(),
            "--",
            "/bin/sh",
            "-c",
            "echo pwned",
        ])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(2));
    assert!(!String::from_utf8_lossy(&output.stdout).contains("pwned"));
}
