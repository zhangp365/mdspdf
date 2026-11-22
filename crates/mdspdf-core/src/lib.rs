mod pages;
mod process;
mod report;
pub use pages::{PageNumber, PageSelection};
pub use process::{Deadline, ProcessError, run, run_inherited};
pub use report::Failure;

use anyhow::{Context, Result, ensure};
use std::{
    fs,
    path::{Path, PathBuf},
};
use tempfile::TempPath;

/// 主进程持有产物；验收后默认不覆盖，显式 force 可原子替换独立目标。
pub struct Output {
    staged: TempPath,
    destination: PathBuf,
    force: bool,
}

impl Output {
    pub fn prepare(destination: &Path, inputs: &[PathBuf]) -> Result<Self> {
        Self::prepare_with_force(destination, inputs, false)
    }

    pub fn prepare_with_force(destination: &Path, inputs: &[PathBuf], force: bool) -> Result<Self> {
        ensure!(destination.as_os_str() != "-", "产物须写入文件");
        ensure!(!destination.is_dir(), "输出目标须为文件");
        ensure!(
            force || !destination.try_exists()?,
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
                fs::canonicalize(input)? != destination
                    && (!destination.exists() || !same_file(input, &destination)?),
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
            force,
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
        if self.force {
            self.staged
                .persist(&self.destination)
                .context("替换产物失败")?;
        } else {
            self.staged
                .persist_noclobber(&self.destination)
                .context("提交产物失败，目标可能已存在")?;
        }
        Ok(self.destination)
    }
}

#[cfg(unix)]
fn same_file(a: &Path, b: &Path) -> std::io::Result<bool> {
    use std::os::unix::fs::MetadataExt;
    let a = fs::metadata(a)?;
    let b = fs::metadata(b)?;
    Ok((a.dev(), a.ino()) == (b.dev(), b.ino()))
}

#[cfg(windows)]
fn same_file(a: &Path, b: &Path) -> std::io::Result<bool> {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Storage::FileSystem::{
        BY_HANDLE_FILE_INFORMATION, GetFileInformationByHandle,
    };
    let identity = |path: &Path| -> std::io::Result<_> {
        let file = fs::File::open(path)?;
        let mut info: BY_HANDLE_FILE_INFORMATION = unsafe { std::mem::zeroed() };
        // SAFETY: 有效文件句柄与足够大的输出结构，调用期间均存活。
        if unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut info) } == 0 {
            return Err(std::io::Error::last_os_error());
        }
        Ok((
            info.dwVolumeSerialNumber,
            info.nFileIndexHigh,
            info.nFileIndexLow,
        ))
    };
    Ok(identity(a)? == identity(b)?)
}

pub struct DirectoryOutput {
    staged: tempfile::TempDir,
    destination: PathBuf,
}
impl DirectoryOutput {
    pub fn prepare(destination: &Path) -> Result<Self> {
        ensure!(!destination.exists(), "目标目录已存在");
        let parent = destination
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        let parent = fs::canonicalize(parent)?;
        let destination = parent.join(destination.file_name().context("缺少输出目录名")?);
        let staged = tempfile::Builder::new()
            .prefix(".mdspdf-")
            .tempdir_in(parent)?;
        Ok(Self {
            staged,
            destination,
        })
    }
    pub fn path(&self) -> &Path {
        self.staged.path()
    }
    pub fn commit(self) -> Result<PathBuf> {
        #[cfg(windows)]
        fs::rename(self.staged.path(), &self.destination)?;
        #[cfg(target_os = "linux")]
        {
            use std::{ffi::CString, os::unix::ffi::OsStrExt};
            let source = CString::new(self.staged.path().as_os_str().as_bytes())?;
            let target = CString::new(self.destination.as_os_str().as_bytes())?;
            // SAFETY: 两个路径在调用中有效，RENAME_NOREPLACE 防止提交竞争覆盖。
            let result = unsafe {
                libc::renameat2(
                    libc::AT_FDCWD,
                    source.as_ptr(),
                    libc::AT_FDCWD,
                    target.as_ptr(),
                    libc::RENAME_NOREPLACE,
                )
            };
            if result != 0 {
                return Err(std::io::Error::last_os_error().into());
            }
        }
        Ok(self.destination)
    }
}
