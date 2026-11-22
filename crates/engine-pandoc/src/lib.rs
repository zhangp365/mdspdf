use anyhow::{Context, Result, ensure};
use mdspdf_core::{Deadline, run};
use std::{
    ffi::OsString,
    fs,
    path::{Path, PathBuf},
};

pub const MINIMUM_VERSION: &str = "3.10";

/// 发现后保存绝对路径，版本检测与转换调用同一个可执行文件。
pub struct Pandoc {
    executable: PathBuf,
    version: String,
}

impl Pandoc {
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
        let executable = which::which("pandoc").context(
            "dependency_missing: 请安装 Pandoc 3.10 或更高版本，https://pandoc.org/installing.html",
        )?;
        let executable = fs::canonicalize(executable)?;
        let output = run(&executable, &[OsString::from("--version")], deadline)?;
        let version = output
            .lines()
            .next()
            .and_then(|line| line.strip_prefix("pandoc "))
            .context("dependency_incompatible: 无法确认 Pandoc 版本")?
            .trim()
            .to_owned();
        let numbers = version
            .split('.')
            .map(str::parse::<u32>)
            .collect::<std::result::Result<Vec<_>, _>>()
            .context("dependency_incompatible: 无法确认 Pandoc 版本")?;
        ensure!(
            numbers.len() >= 2 && (numbers[0], numbers[1]) >= (3, 10),
            "dependency_incompatible: Pandoc {version} 低于已验证下限 {MINIMUM_VERSION}"
        );
        Ok(Self {
            executable,
            version,
        })
    }
}
