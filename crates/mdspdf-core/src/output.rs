#[cfg(unix)]
use std::os::unix::fs::MetadataExt;
#[cfg(windows)]
use std::os::windows::io::AsRawHandle;
#[cfg(target_os = "linux")]
use std::{ffi::CString, os::unix::ffi::OsStrExt};
use std::{
    fs, io,
    path::{Path, PathBuf},
};
use tempfile::{TempDir, TempPath};
#[cfg(windows)]
use windows_sys::Win32::Storage::FileSystem::{
    BY_HANDLE_FILE_INFORMATION, GetFileInformationByHandle,
};

pub const MAX_OUTPUT_FILES: usize = 10_000;
pub const MAX_OUTPUT_BYTES: u64 = 1024 * 1024 * 1024;

#[derive(Debug, thiserror::Error)]
pub enum OutputError {
    #[error("目标已存在：{0}")]
    OutputExists(PathBuf),
    #[error("目标不能与输入相同")]
    SameAsInput,
    #[error("{0}")]
    InvalidDestination(&'static str),
    #[error("引擎没有生成有效产物")]
    EmptyOutput,
    #[error("目录产物超过文件数量上限（{0}）")]
    TooManyFiles(usize),
    #[error("产物大小超过上限（{0} 字节）")]
    OutputTooLarge(u64),
    #[error("{0}")]
    Io(#[from] io::Error),
}

pub struct Output {
    staged: TempPath,
    destination: PathBuf,
    force: bool,
}

impl Output {
    pub fn prepare(destination: &Path, inputs: &[PathBuf]) -> Result<Self, OutputError> {
        Self::prepare_with_force(destination, inputs, false)
    }

    pub fn prepare_with_force(
        destination: &Path,
        inputs: &[PathBuf],
        force: bool,
    ) -> Result<Self, OutputError> {
        if destination.as_os_str() == "-" {
            return Err(OutputError::InvalidDestination("产物须写入文件"));
        }
        if destination.is_dir() {
            return Err(OutputError::InvalidDestination("输出目标须为文件"));
        }
        if !force && destination.try_exists()? {
            return Err(OutputError::OutputExists(destination.to_path_buf()));
        }
        let parent = resolve_parent(destination)?;
        let file_name = destination
            .file_name()
            .ok_or(OutputError::InvalidDestination("缺少输出文件名"))?;
        let resolved = parent.join(file_name);
        verify_not_same_as_inputs(inputs, &resolved)?;
        let staged = tempfile::Builder::new()
            .prefix(".mdspdf-")
            .tempfile_in(parent)?
            .into_temp_path();
        Ok(Self {
            staged,
            destination: resolved,
            force,
        })
    }

    pub fn path(&self) -> &Path {
        &self.staged
    }

    pub fn commit(self) -> Result<PathBuf, OutputError> {
        let len = fs::metadata(&self.staged)?.len();
        if len == 0 {
            return Err(OutputError::EmptyOutput);
        }
        if len > MAX_OUTPUT_BYTES {
            return Err(OutputError::OutputTooLarge(MAX_OUTPUT_BYTES));
        }
        fs::OpenOptions::new()
            .write(true)
            .open(&self.staged)?
            .sync_all()?;
        if self.force {
            self.staged
                .persist(&self.destination)
                .map_err(|e| OutputError::Io(e.error))?;
        } else {
            self.staged
                .persist_noclobber(&self.destination)
                .map_err(|e| OutputError::Io(e.error))?;
        }
        Ok(self.destination)
    }
}

fn resolve_parent(destination: &Path) -> Result<PathBuf, OutputError> {
    let parent = destination
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    Ok(fs::canonicalize(parent)?)
}

fn verify_not_same_as_inputs(inputs: &[PathBuf], destination: &Path) -> Result<(), OutputError> {
    let exists = destination.try_exists()?;
    for input in inputs {
        if fs::canonicalize(input)? == destination || (exists && same_file(input, destination)?) {
            return Err(OutputError::SameAsInput);
        }
    }
    Ok(())
}

#[cfg(unix)]
fn same_file(a: &Path, b: &Path) -> io::Result<bool> {
    let a = fs::metadata(a)?;
    let b = fs::metadata(b)?;
    Ok((a.dev(), a.ino()) == (b.dev(), b.ino()))
}

#[cfg(windows)]
fn same_file(a: &Path, b: &Path) -> io::Result<bool> {
    Ok(file_identity(a)? == file_identity(b)?)
}

#[cfg(windows)]
fn file_identity(path: &Path) -> io::Result<(u32, u32, u32)> {
    let file = fs::File::open(path)?;
    let mut info: BY_HANDLE_FILE_INFORMATION = unsafe { std::mem::zeroed() };
    if unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut info) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok((
        info.dwVolumeSerialNumber,
        info.nFileIndexHigh,
        info.nFileIndexLow,
    ))
}

pub struct DirectoryOutput {
    staged: TempDir,
    destination: PathBuf,
}

impl DirectoryOutput {
    pub fn prepare(destination: &Path) -> Result<Self, OutputError> {
        if destination.try_exists()? {
            return Err(OutputError::OutputExists(destination.to_path_buf()));
        }
        let parent = resolve_parent(destination)?;
        let dir_name = destination
            .file_name()
            .ok_or(OutputError::InvalidDestination("缺少输出目录名"))?;
        let resolved = parent.join(dir_name);
        let staged = tempfile::Builder::new()
            .prefix(".mdspdf-")
            .tempdir_in(parent)?;
        Ok(Self {
            staged,
            destination: resolved,
        })
    }

    pub fn path(&self) -> &Path {
        self.staged.path()
    }

    pub fn verify_quota(path: &Path) -> Result<(), OutputError> {
        fn visit(path: &Path, files: &mut usize, bytes: &mut u64) -> Result<(), OutputError> {
            for entry in fs::read_dir(path)? {
                let entry = entry?;
                let metadata = entry.file_type()?;
                if metadata.is_symlink() {
                    return Err(OutputError::InvalidDestination("目录产物不能含符号链接"));
                }
                if metadata.is_dir() {
                    visit(&entry.path(), files, bytes)?;
                } else {
                    *files += 1;
                    *bytes = bytes.saturating_add(entry.metadata()?.len());
                    if *files > MAX_OUTPUT_FILES {
                        return Err(OutputError::TooManyFiles(MAX_OUTPUT_FILES));
                    }
                    if *bytes > MAX_OUTPUT_BYTES {
                        return Err(OutputError::OutputTooLarge(MAX_OUTPUT_BYTES));
                    }
                }
            }
            Ok(())
        }
        visit(path, &mut 0, &mut 0)
    }

    pub fn commit(self) -> Result<PathBuf, OutputError> {
        Self::verify_quota(self.staged.path())?;
        rename_directory_noreplace(self.staged.path(), &self.destination)?;
        let _ = self.staged.keep();
        Ok(self.destination)
    }
}

#[cfg(windows)]
fn rename_directory_noreplace(source: &Path, target: &Path) -> Result<(), OutputError> {
    fs::rename(source, target)?;
    Ok(())
}

#[cfg(target_os = "linux")]
fn rename_directory_noreplace(source: &Path, target: &Path) -> Result<(), OutputError> {
    let source = CString::new(source.as_os_str().as_bytes())
        .map_err(|_| OutputError::InvalidDestination("路径包含非法 NUL"))?;
    let target = CString::new(target.as_os_str().as_bytes())
        .map_err(|_| OutputError::InvalidDestination("路径包含非法 NUL"))?;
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
        return Err(io::Error::last_os_error().into());
    }
    Ok(())
}

#[cfg(not(any(windows, target_os = "linux")))]
compile_error!("DirectoryOutput::commit 仅支持 Windows 与 Linux");
