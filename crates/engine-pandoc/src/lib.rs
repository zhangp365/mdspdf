use anyhow::{Context, Result, ensure};
use mdspdf_core::{Deadline, run};
use std::{
    ffi::OsString,
    fs,
    path::{Path, PathBuf},
};

pub const MINIMUM_VERSION: &str = "3.10";

#[derive(Debug, thiserror::Error)]
#[error("{code}: {message}")]
pub struct DependencyError {
    pub code: &'static str,
    pub found_version: Option<String>,
    pub message: String,
}

/// 发现后保存绝对路径，版本检测与转换调用同一个可执行文件。
pub struct Pandoc {
    executable: PathBuf,
    version: String,
}

impl Pandoc {
    pub fn executable(&self) -> &Path {
        &self.executable
    }
    pub fn advanced(&self, args: &[OsString], deadline: Deadline) -> Result<i32> {
        Ok(mdspdf_core::run_inherited(
            &self.executable,
            args,
            deadline,
        )?)
    }
    pub fn convert(
        &self,
        input: &Path,
        output: &Path,
        from: &str,
        to: &str,
        deadline: Deadline,
    ) -> Result<()> {
        run(
            &self.executable,
            &[
                input.as_os_str().to_owned(),
                format!("--from={from}").into(),
                format!("--to={to}").into(),
                "--output".into(),
                output.as_os_str().to_owned(),
            ],
            deadline,
        )?;
        Ok(())
    }
    pub fn version(&self) -> &str {
        &self.version
    }

    pub fn to_docx(
        &self,
        input: &Path,
        output: &Path,
        reference: Option<&Path>,
        deadline: Deadline,
    ) -> Result<()> {
        let mut args = vec![
            OsString::from("--from=gfm"),
            OsString::from("--to=docx"),
            OsString::from("--resource-path"),
            input
                .parent()
                .context("输入缺少父目录")?
                .as_os_str()
                .to_owned(),
            OsString::from("--output"),
            output.as_os_str().to_owned(),
        ];
        if let Some(reference) = reference {
            args.push(OsString::from("--reference-doc"));
            args.push(reference.as_os_str().to_owned());
        }
        args.push(input.as_os_str().to_owned());
        let log = run(&self.executable, &args, deadline)?;
        if !log.trim().is_empty() {
            eprint!("{log}");
        }
        Ok(())
    }

    pub fn discover(deadline: Deadline) -> Result<Self> {
        let executable = which::which("pandoc").map_err(|_| DependencyError { code: "dependency_missing", found_version: None, message: "请安装 Pandoc 3.10 或更高版本；Windows: winget install --source winget --exact --id JohnMacFarlane.Pandoc；Linux: 安装兼容的发行版包或官方包。安装后运行 pandoc --version，再重试。https://pandoc.org/installing.html".into() })?;
        let executable = fs::canonicalize(executable)?;
        let output = run(&executable, &[OsString::from("--version")], deadline).map_err(|error| {
            match error {
                mdspdf_core::ProcessError::Exit { .. } => anyhow::Error::new(DependencyError {
                    code:"dependency_incompatible",found_version:None,
                    message:"pandoc --version 未正常完成，请安装兼容版本后重试。https://pandoc.org/installing.html".into(),
                }),
                other => anyhow::Error::new(other),
            }
        })?;
        let version = output
            .lines()
            .next()
            .and_then(|line| line.strip_prefix("pandoc "))
            .ok_or_else(|| DependencyError { code:"dependency_incompatible", found_version:None, message:"无法确认 Pandoc 版本，请升级后运行 pandoc --version。https://pandoc.org/installing.html".into() })?
            .trim()
            .to_owned();
        let incompatible = || DependencyError {
            code: "dependency_incompatible",
            found_version: Some(version.clone()),
            message: format!(
                "Pandoc {version} 不满足已验证下限 {MINIMUM_VERSION}；请升级后重试。https://pandoc.org/installing.html"
            ),
        };
        let numbers = version
            .split('.')
            .map(str::parse::<u32>)
            .collect::<std::result::Result<Vec<_>, _>>()
            .map_err(|_| incompatible())?;
        ensure!(
            numbers.len() >= 2 && (numbers[0], numbers[1]) >= (3, 10),
            incompatible()
        );
        Ok(Self {
            executable,
            version,
        })
    }
}
