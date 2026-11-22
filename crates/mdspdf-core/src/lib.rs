mod process;
pub use process::{Deadline, ProcessError, run};

use anyhow::{Context, Result, ensure};
use std::{
    fs,
    path::{Path, PathBuf},
};
use tempfile::TempPath;

/// 主进程持有产物；仅成功验收后以不覆盖的方式提交。
pub struct Output {
    staged: TempPath,
    destination: PathBuf,
}

impl Output {
    pub fn prepare(destination: &Path, inputs: &[PathBuf]) -> Result<Self> {
        ensure!(destination.as_os_str() != "-", "M0 产物须写入文件");
        ensure!(
            !destination.try_exists()?,
            "目标已存在：{}",
            destination.display()
        );
        let parent = destination
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        let parent = fs::canonicalize(parent).context("无法访问输出目录")?;
        let destination = parent.join(destination.file_name().context("缺少输出文件名")?);
        for input in inputs {
            ensure!(
                fs::canonicalize(input)? != destination,
                "目标不能与输入相同"
            );
        }
        let staged = tempfile::Builder::new()
            .prefix(".mdspdf-")
            .tempfile_in(parent)?
            .into_temp_path();
        Ok(Self {
            staged,
            destination,
        })
    }

    pub fn path(&self) -> &Path {
        &self.staged
    }

    pub fn commit(self) -> Result<PathBuf> {
        ensure!(
            fs::metadata(&self.staged)?.len() > 0,
            "引擎没有生成有效产物"
        );
        fs::OpenOptions::new()
            .write(true)
            .open(&self.staged)?
            .sync_all()?;
        self.staged
            .persist_noclobber(&self.destination)
            .context("提交产物失败，目标可能已存在")?;
        Ok(self.destination)
    }
}
