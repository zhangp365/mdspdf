#[cfg(windows)]
use std::os::windows::io::AsRawHandle;
#[cfg(unix)]
use std::{
    ffi::CString,
    os::unix::{ffi::OsStrExt, fs::MetadataExt},
};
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

#[cfg(unix)]
fn c_path(path: &Path) -> Result<CString, OutputError> {
    CString::new(path.as_os_str().as_bytes())
        .map_err(|_| OutputError::InvalidDestination("路径包含非法 NUL"))
}

#[cfg(windows)]
fn rename_directory_noreplace(source: &Path, target: &Path) -> Result<(), OutputError> {
    fs::rename(source, target)?;
    Ok(())
}

#[cfg(target_os = "linux")]
fn rename_directory_noreplace(source: &Path, target: &Path) -> Result<(), OutputError> {
    let source = c_path(source)?;
    let target = c_path(target)?;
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

#[cfg(target_os = "macos")]
fn rename_directory_noreplace(source: &Path, target: &Path) -> Result<(), OutputError> {
    let source = c_path(source)?;
    let target = c_path(target)?;
    let result = unsafe {
        libc::renameatx_np(
            libc::AT_FDCWD,
            source.as_ptr(),
            libc::AT_FDCWD,
            target.as_ptr(),
            libc::RENAME_EXCL,
        )
    };
    if result != 0 {
        return Err(io::Error::last_os_error().into());
    }
    Ok(())
}

#[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
compile_error!("DirectoryOutput::commit 仅支持 Windows、Linux 与 macOS");

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn directory_commit_rejects_concurrently_created_target() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("parts");
        let staged = DirectoryOutput::prepare(&target).unwrap();
        fs::write(staged.path().join("part-1.pdf"), b"new").unwrap();
        fs::create_dir(&target).unwrap();
        fs::write(target.join("keep.txt"), b"original").unwrap();
        assert!(staged.commit().is_err());
        assert_eq!(fs::read(target.join("keep.txt")).unwrap(), b"original");
    }

    #[test]
    fn case_variant_and_unicode_nfc_nfd_paths_are_handled() {
        let dir = tempfile::tempdir().unwrap();
        let lower = dir.path().join("sample.pdf");
        fs::write(&lower, b"input").unwrap();
        let upper = dir.path().join("SAMPLE.pdf");
        if upper.try_exists().unwrap() {
            assert!(matches!(
                Output::prepare_with_force(&upper, std::slice::from_ref(&lower), true),
                Err(OutputError::SameAsInput)
            ));
        }

        let nfc = dir.path().join("caf\u{00e9}_中文.pdf");
        let nfd = dir.path().join("cafe\u{0301}_中文.pdf");
        fs::write(&nfc, b"nfc").unwrap();
        if nfd.try_exists().unwrap() {
            assert!(matches!(
                Output::prepare_with_force(&nfd, std::slice::from_ref(&nfc), true),
                Err(OutputError::SameAsInput)
            ));
        } else {
            let staged = Output::prepare(&nfd, std::slice::from_ref(&nfc)).unwrap();
            fs::write(staged.path(), b"nfd").unwrap();
            let committed = staged.commit().unwrap();
            assert_eq!(fs::read(committed).unwrap(), b"nfd");
        }
    }

    #[cfg(unix)]
    #[test]
    fn symlinked_parent_resolves_canonical_same_file_guard() {
        let dir = tempfile::tempdir().unwrap();
        let real = dir.path().join("real");
        let link = dir.path().join("link");
        fs::create_dir(&real).unwrap();
        std::os::unix::fs::symlink(&real, &link).unwrap();
        let input = real.join("doc.pdf");
        fs::write(&input, b"pdf").unwrap();
        let via_link = link.join("doc.pdf");
        assert!(matches!(
            Output::prepare_with_force(&via_link, std::slice::from_ref(&input), true),
            Err(OutputError::SameAsInput)
        ));
    }
}
