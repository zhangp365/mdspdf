use anyhow::Result;
use mdspdf_core::{Failure, PageNumber, PageSelection};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    fs,
    path::{Path, PathBuf},
};

#[derive(Serialize, Deserialize)]
pub enum Request {
    Task(Task),
    Check(Value),
    #[cfg(feature = "test-hooks")]
    Sleep {
        milliseconds: u64,
        pid_file: PathBuf,
        descendant: bool,
    },
}

pub fn execute(path: &Path) -> Result<()> {
    let request: Request = serde_json::from_slice(&fs::read(path)?)?;
    match request {
        Request::Task(_) => anyhow::bail!("Task 需要结构化响应路径"),
        Request::Check(config) => {
            let code = engine_qpdf::check(&config)?;
            std::process::exit(code);
        }
        #[cfg(feature = "test-hooks")]
        Request::Sleep {
            milliseconds,
            pid_file,
            descendant,
        } => {
            if descendant {
                let child_request = pid_file.with_extension("request.json");
                fs::write(
                    &child_request,
                    serde_json::to_vec(&Request::Sleep {
                        milliseconds,
                        pid_file: pid_file.with_extension("child"),
                        descendant: false,
                    })?,
                )?;
                let mut child = std::process::Command::new(std::env::current_exe()?)
                    .arg("__worker")
                    .arg(child_request)
                    .spawn()?;
                fs::write(pid_file, format!("{} {}", std::process::id(), child.id()))?;
                std::thread::sleep(std::time::Duration::from_millis(milliseconds));
                child.wait()?;
            } else {
                fs::write(pid_file, std::process::id().to_string())?;
                std::thread::sleep(std::time::Duration::from_millis(milliseconds));
            }
            Ok(())
        }
    }
}

#[derive(Serialize, Deserialize)]
pub struct Task {
    pub operation: String,
    pub inputs: Vec<PathBuf>,
    pub originals: Vec<PathBuf>,
    pub output: Option<PathBuf>,
    pub pages: Option<String>,
    pub every: u32,
    pub degrees: u16,
    pub ignore_signatures: bool,
    pub allow_partial: bool,
}

pub fn error(error: anyhow::Error) -> Failure {
    if let Some(failure) = error.downcast_ref::<Failure>() {
        return failure.clone();
    }
    if let Some(qpdf) = error.downcast_ref::<engine_qpdf::QpdfError>() {
        return Failure::new(
            if qpdf.kind == 1 { 5 } else { 3 },
            match qpdf.kind {
                2 => "password_required",
                3 => "invalid_pdf",
                _ => "engine_failed",
            },
            qpdf.message.clone(),
        );
    }
    Failure::new(5, "engine_failed", format!("{error:#}"))
}

pub fn respond(request: &Path, response: &Path) -> Result<()> {
    let outcome = std::panic::catch_unwind(|| -> Result<Value> {
        let Request::Task(task) = serde_json::from_slice(&fs::read(request)?)? else {
            anyhow::bail!("无效工作请求");
        };
        perform(task)
    });
    let outcome = match outcome {
        Ok(result) => result.map_err(error),
        Err(_) => Err(Failure::new(1, "internal_error", "工作进程 Rust panic")),
    };
    fs::write(response, serde_json::to_vec(&outcome)?)?;
    Ok(())
}

fn perform(task: Task) -> Result<Value> {
    #[cfg(feature = "test-hooks")]
    if task.operation == "__panic" {
        panic!("injected worker panic");
    }
    let mut report = json!({"schema_version":1,"status":"ok","operation":task.operation,"outputs":[],
        "engines":{"qpdf":"12.4.2"},"warnings":[]});
    let mut inspections = Vec::with_capacity(task.inputs.len());
    for (i, input) in task.inputs.iter().enumerate() {
        inspections.push(
            engine_qpdf::inspect(input)
                .map_err(|e| error(e).with_details(json!({"input":task.originals[i]})))?,
        );
    }
    let mut warnings = Vec::new();
    for (i, inspection) in inspections.iter().enumerate() {
        for message in inspection["qpdf_warnings"].as_array().into_iter().flatten() {
            warnings
                .push(json!({"code":"pdf_recovered","input":task.originals[i],"message":message}));
        }
    }
    let rewriting =
        ["merge", "extract-pages", "split", "rotate"].contains(&task.operation.as_str());
    let affected = inspections
        .iter()
        .enumerate()
        .filter(|(_, v)| v["signatures"].as_array().is_some_and(|s| !s.is_empty()))
        .map(|(i, _)| task.originals[i].clone())
        .collect::<Vec<_>>();
    if rewriting && !affected.is_empty() {
        if !task.ignore_signatures {
            return Err(Failure::new(2,"signed_pdf","输入含签名，改写可能使其失效；请告知用户影响，由用户决定是否传入 --ignore-signatures")
                .with_details(json!({"affected_inputs":affected})).into());
        }
        warnings.push(json!({"code":"signatures_may_be_invalidated","inputs":affected}));
        report["affected_inputs"] = json!(affected);
    }
    let count = inspections
        .first()
        .and_then(|v| v["pages"].as_u64())
        .unwrap_or(0) as u32;
    match task.operation.as_str() {
        "info" => {
            let inspection = inspections.remove(0);
            report.as_object_mut().unwrap().extend(
                inspection
                    .as_object()
                    .unwrap()
                    .iter()
                    .filter(|(k, _)| k.as_str() != "qpdf_warnings")
                    .map(|(k, v)| (k.clone(), v.clone())),
            );
            let selected = (1..=count)
                .map(|page| PageNumber::try_from(page).expect("一基页码"))
                .collect::<Vec<_>>();
            match engine_inspector::extract(&task.inputs[0], &selected) {
                Ok(pages) => {
                    report["pages_needing_ocr"] = json!(
                        pages
                            .iter()
                            .filter(|p| p.needs_ocr)
                            .map(|p| p.page)
                            .collect::<Vec<_>>()
                    )
                }
                Err(e) => {
                    report["pages_needing_ocr"] = Value::Null;
                    warnings
                        .push(json!({"code":"scan_detection_unavailable","message":e.to_string()}));
                }
            }
            report["engines"]["pdf-inspector"] = json!("1.26.1");
        }
        "merge" => {
            let output = task.output.as_ref().unwrap();
            engine_qpdf::merge(&task.inputs, output)?;
            let expected = inspections
                .iter()
                .map(|v| v["pages"].as_u64().unwrap())
                .sum::<u64>();
            anyhow::ensure!(
                u64::from(engine_qpdf::page_count(output)?) == expected,
                "合并后页数不匹配"
            );
            report["pages"] = json!(expected);
            report["input_signatures"] = json!(
                inspections
                    .iter()
                    .map(|v| &v["signatures"])
                    .collect::<Vec<_>>()
            );
            report["signatures"] = engine_qpdf::inspect(output)?["signatures"].clone();
        }
        "extract-pages" => {
            let pages = PageSelection::parse(task.pages.as_deref(), count, true)?
                .into_vec()
                .into_iter()
                .map(|p| p.get())
                .collect::<Vec<_>>();
            let output = task.output.as_ref().unwrap();
            engine_qpdf::extract_pages(&task.inputs[0], output, &pages)?;
            anyhow::ensure!(
                engine_qpdf::page_count(output)? as usize == pages.len(),
                "选页产物页数不匹配"
            );
            report["processed_pages"] = json!(pages);
            report["pages"] = json!(pages.len());
            report["input_signatures"] = inspections[0]["signatures"].clone();
            report["signatures"] = engine_qpdf::inspect(output)?["signatures"].clone();
        }
        "split" => {
            let output = task.output.as_ref().unwrap();
            let mut parts = Vec::new();
            let every = task.every;
            for first in (1..=count).step_by(every as usize) {
                let last = first.saturating_add(every - 1).min(count);
                let name = format!("part-{first:04}-{last:04}.pdf");
                let path = output.join(&name);
                let pages = (first..=last).collect::<Vec<_>>();
                engine_qpdf::extract_pages(&task.inputs[0], &path, &pages)?;
                anyhow::ensure!(
                    engine_qpdf::page_count(&path)? == last - first + 1,
                    "拆分产物页数不匹配"
                );
                parts.push(json!({"file":name,"pages":pages,"signatures":engine_qpdf::inspect(&path)?["signatures"]}));
            }
            anyhow::ensure!(!parts.is_empty(), "不能拆分零页 PDF");
            report["parts"] = json!(parts);
            report["input_signatures"] = inspections[0]["signatures"].clone();
        }
        "rotate" => {
            let output = task.output.as_ref().unwrap();
            engine_qpdf::rotate(
                &task.inputs[0],
                output,
                engine_qpdf::Rotation::new(task.degrees)?,
            )?;
            anyhow::ensure!(
                engine_qpdf::page_count(output)? == count,
                "旋转后页数不匹配"
            );
            report["pages"] = json!(count);
            report["input_signatures"] = inspections[0]["signatures"].clone();
            report["signatures"] = engine_qpdf::inspect(output)?["signatures"].clone();
        }
        "convert" => {
            let pages = PageSelection::parse(task.pages.as_deref(), count, false)?.into_vec();
            let extracted = engine_inspector::extract(&task.inputs[0], &pages)
                .map_err(|e| Failure::new(3, "invalid_input", format!("{e:#}")))?;
            let skipped = extracted
                .iter()
                .filter(|p| p.needs_ocr)
                .map(|p| p.page)
                .collect::<Vec<_>>();
            let processed = extracted
                .iter()
                .filter(|p| !p.needs_ocr)
                .map(|p| p.page)
                .collect::<Vec<_>>();
            if !skipped.is_empty() && (!task.allow_partial || processed.is_empty()) {
                return Err(Failure::new(
                    4,
                    "needs_ocr",
                    "所选页面需要 OCR，未提交产物；可选择可读页或指定 --allow-partial 和输出文件",
                )
                .with_details(json!({"skipped_pages":skipped,"processed_pages":[]}))
                .into());
            }
            let mut markdown = String::new();
            for page in extracted.into_iter().filter(|p| !p.needs_ocr) {
                if !markdown.is_empty() {
                    markdown.push_str("\n\n");
                }
                markdown.push_str(page.markdown.trim());
            }
            markdown.push('\n');
            fs::write(task.output.as_ref().unwrap(), markdown)?;
            report["processed_pages"] = json!(processed);
            report["skipped_pages"] = json!(skipped);
            report["engines"]["pdf-inspector"] = json!("1.26.1");
            if !skipped.is_empty() {
                report["status"] = json!("partial");
                warnings.push(json!({"code":"needs_ocr","pages":skipped}));
            }
        }
        "validate" => {
            let code = engine_qpdf::check(&json!({"inputFile":task.inputs[0],"check":""}))?;
            if code == 2 {
                return Err(Failure::new(
                    3,
                    "invalid_pdf",
                    "qpdf 结构校验失败，请查看标准错误诊断",
                )
                .into());
            }
            if code == 3 {
                warnings.push(json!({"code":"pdf_recovered","message":"qpdf 结构检查有警告，请查看标准错误诊断"}));
            }
            report["pages"] = json!(count);
        }
        "baseline" => fs::write(
            task.output.as_ref().unwrap(),
            serde_json::to_vec_pretty(&engine_inspector::baseline(&task.inputs[0])?)?,
        )?,
        _ => anyhow::bail!("未知工作操作"),
    }
    report["warnings"] = json!(warnings);
    Ok(report)
}
