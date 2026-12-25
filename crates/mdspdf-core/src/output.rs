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
#[cfg(windows)]
use std::{thread, time::Duration};
use tempfile::{TempDir, TempPath};
#[cfg(windows)]
use windows_sys::Win32::Storage::FileSystem::{
    BY_HANDLE_FILE_INFORMATION, GetFileInformationByHandle,
};

pub const MAX_OUTPUT_FILES: usize = 10_000;
pub const MAX_OUTPUT_BYTES: u64 = 1024 * 1024 * 1024;

fn staging_prefix(kind: char) -> String {
    format!(".mdspdf-{kind}-{}-", std::process::id())
}

/// Format paths for users and reports while retaining the original path for I/O.
pub fn display_clean_path(path: &Path) -> String {
    let path = path.to_string_lossy();
    #[cfg(windows)]
    {
        if let Some(rest) = path.strip_prefix(r"\\?\UNC\") {
            return format!(r"\\{rest}");
        }
        if let Some(rest) = path.strip_prefix(r"\\?\") {
            return rest.to_owned();
        }
    }
    path.into_owned()
}

pub fn create_task_dir() -> io::Result<TempDir> {
    tempfile::Builder::new()
        .prefix(&staging_prefix('t'))
        .tempdir()
}

#[cfg(windows)]
fn retry_transient_lock<T>(mut op: impl FnMut() -> io::Result<T>) -> io::Result<T> {
    for attempt in 0..4u64 {
        match op() {
            Ok(value) => return Ok(value),
            Err(err) if attempt < 3 && matches!(err.raw_os_error(), Some(5 | 32)) => {
                thread::sleep(Duration::from_millis(15 * (attempt + 1)));
            }
            Err(err) => return Err(err),
        }
    }
    unreachable!()
}

#[cfg(windows)]
fn persist_staged_path(
    mut staged: TempPath,
    destination: &Path,
    force: bool,
) -> Result<(), OutputError> {
    for attempt in 0..4u64 {
        let res = if force {
            staged.persist(destination)
        } else {
            staged.persist_noclobber(destination)
        };
        match res {
            Ok(()) => return Ok(()),
            Err(err) if attempt < 3 && matches!(err.error.raw_os_error(), Some(5 | 32)) => {
                staged = err.path;
                thread::sleep(Duration::from_millis(15 * (attempt + 1)));
            }
            Err(err) => return Err(OutputError::Io(err.error)),
        }
    }
    unreachable!()
}

#[cfg(not(windows))]
fn persist_staged_path(
    staged: TempPath,
    destination: &Path,
    force: bool,
) -> Result<(), OutputError> {
    let res = if force {
        staged.persist(destination)
    } else {
        staged.persist_noclobber(destination)
    };
    res.map_err(|e| OutputError::Io(e.error))
}

#[derive(Debug, thiserror::Error)]
pub enum OutputError {
    #[error("output path already exists: {}", display_clean_path(.0))]
    OutputExists(PathBuf),
    #[error("output path cannot be the same as an input file")]
    SameAsInput,
    #[error("{0}")]
    InvalidDestination(&'static str),
    #[error("engine produced no valid output")]
    EmptyOutput,
    #[error("output directory exceeds maximum file count ({0})")]
    TooManyFiles(usize),
    #[error("output size exceeds limit ({0} bytes)")]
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
            return Err(OutputError::InvalidDestination(
                "output must be written to a file",
            ));
        }
        if destination.is_dir() {
            return Err(OutputError::InvalidDestination(
                "output destination must be a file",
            ));
        }
        if !force && destination.try_exists()? {
            return Err(OutputError::OutputExists(destination.to_path_buf()));
        }
        let parent = resolve_parent(destination)?;
        let file_name = destination
            .file_name()
            .ok_or(OutputError::InvalidDestination("missing output file name"))?;
        let resolved = parent.join(file_name);
        verify_not_same_as_inputs(inputs, &resolved)?;
        let staged = tempfile::Builder::new()
            .prefix(&staging_prefix('f'))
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

    pub fn destination(&self) -> &Path {
        &self.destination
    }

    pub fn force(&self) -> bool {
        self.force
    }

    pub fn commit(self) -> Result<PathBuf, OutputError> {
        let len = fs::metadata(&self.staged)?.len();
        if len == 0 {
            return Err(OutputError::EmptyOutput);
        }
        if len > MAX_OUTPUT_BYTES {
            return Err(OutputError::OutputTooLarge(MAX_OUTPUT_BYTES));
        }
        sync_staged_file(&self.staged)?;
        persist_staged_path(self.staged, &self.destination, self.force)?;
        Ok(self.destination)
    }
}

fn sync_staged_file(path: &Path) -> io::Result<()> {
    #[cfg(windows)]
    {
        retry_transient_lock(|| fs::OpenOptions::new().write(true).open(path))?.sync_all()
    }
    #[cfg(not(windows))]
    {
        fs::OpenOptions::new().write(true).open(path)?.sync_all()
    }
}

fn resolve_parent(destination: &Path) -> Result<PathBuf, OutputError> {
    let parent = destination
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    fs::create_dir_all(parent)?;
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
    force: bool,
}

impl DirectoryOutput {
    pub fn prepare(destination: &Path) -> Result<Self, OutputError> {
        Self::prepare_with_force(destination, false)
    }

    pub fn prepare_with_force(destination: &Path, force: bool) -> Result<Self, OutputError> {
        if destination.try_exists()? {
            if !force {
                return Err(OutputError::OutputExists(destination.to_path_buf()));
            }
            let meta = fs::symlink_metadata(destination)?;
            if meta.file_type().is_symlink() || !meta.is_dir() {
                return Err(OutputError::InvalidDestination(
                    "output directory path already exists and is not a regular directory",
                ));
            }
        }
        let parent = resolve_parent(destination)?;
        let dir_name = destination
            .file_name()
            .ok_or(OutputError::InvalidDestination(
                "missing output directory name",
            ))?;
        let resolved = parent.join(dir_name);
        let staged = tempfile::Builder::new()
            .prefix(&staging_prefix('d'))
            .tempdir_in(parent)?;
        Ok(Self {
            staged,
            destination: resolved,
            force,
        })
    }

    pub fn prepare_merge(destination: &Path, force: bool) -> Result<Self, OutputError> {
        if destination.try_exists()? {
            let meta = fs::symlink_metadata(destination)?;
            if meta.file_type().is_symlink() || !meta.is_dir() {
                return Err(OutputError::InvalidDestination(
                    "output directory path already exists and is not a regular directory",
                ));
            }
        }
        let parent = resolve_parent(destination)?;
        let dir_name = destination
            .file_name()
            .ok_or(OutputError::InvalidDestination(
                "missing output directory name",
            ))?;
        let resolved = parent.join(dir_name);
        let staged = tempfile::Builder::new()
            .prefix(&staging_prefix('d'))
            .tempdir_in(parent)?;
        Ok(Self {
            staged,
            destination: resolved,
            force,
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
                    return Err(OutputError::InvalidDestination(
                        "output directory cannot contain symlinks",
                    ));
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
        self.commit_validated(|_| Ok(()))
    }

    /// Merge staged files into `destination`, creating the directory if absent.
    /// When `destination` already exists, non-conflicting files are added in place;
    /// existing targets fail with `OutputExists` unless `force` is set.
    pub fn commit_merge(self, file_names: &[&str]) -> Result<PathBuf, OutputError> {
        Self::verify_quota(self.staged.path())?;
        if !self.destination.try_exists()? {
            rename_directory_noreplace(self.staged.path(), &self.destination)?;
            let _ = self.staged.keep();
            return Ok(self.destination);
        }
        let meta = fs::symlink_metadata(&self.destination)?;
        if meta.file_type().is_symlink() || !meta.is_dir() {
            return Err(OutputError::InvalidDestination(
                "output directory path already exists and is not a regular directory",
            ));
        }
        for &name in file_names {
            let mut components = Path::new(name).components();
            if !matches!(
                (components.next(), components.next()),
                (Some(std::path::Component::Normal(_)), None)
            ) {
                return Err(OutputError::InvalidDestination(
                    "invalid output file name in directory merge",
                ));
            }
            let target = self.destination.join(name);
            if target.try_exists()? {
                if !self.force {
                    return Err(OutputError::OutputExists(target));
                }
                let target_meta = fs::symlink_metadata(&target)?;
                if target_meta.file_type().is_symlink() || !target_meta.is_file() {
                    return Err(OutputError::InvalidDestination(
                        "output target already exists and is not a regular file",
                    ));
                }
            }
        }
        for &name in file_names {
            let source = self.staged.path().join(name);
            let target = self.destination.join(name);
            move_staged_file(&source, &target, self.force)?;
        }
        Ok(self.destination)
    }

    /// Validate the previous output after moving it aside and before publishing the replacement.
    pub fn commit_validated(
        self,
        validate_previous: impl FnOnce(&Path) -> Result<(), OutputError>,
    ) -> Result<PathBuf, OutputError> {
        Self::verify_quota(self.staged.path())?;
        if self.force && self.destination.try_exists()? {
            let meta = fs::symlink_metadata(&self.destination)?;
            if meta.file_type().is_symlink() || !meta.is_dir() {
                return Err(OutputError::InvalidDestination(
                    "output directory path already exists and is not a regular directory",
                ));
            }
            let parent = self
                .destination
                .parent()
                .ok_or(OutputError::InvalidDestination(
                    "missing output parent directory",
                ))?;
            let backup_dir = tempfile::Builder::new()
                .prefix(&staging_prefix('d'))
                .tempdir_in(parent)?;
            let backup = backup_dir.path().join("previous");
            rename_directory_noreplace(&self.destination, &backup)?;
            let publish = validate_previous(&backup)
                .and_then(|()| rename_directory_noreplace(self.staged.path(), &self.destination));
            if let Err(err) = publish {
                if let Err(restore) = rename_directory_noreplace(&backup, &self.destination) {
                    let _ = backup_dir.keep();
                    return Err(io::Error::other(format!(
                        "{err}; could not restore the previous output ({restore}); it is preserved at {}",
                        display_clean_path(&backup)
                    )).into());
                }
                return Err(err);
            }
            let _ = self.staged.keep();
            return Ok(self.destination);
        }
        rename_directory_noreplace(self.staged.path(), &self.destination)?;
        let _ = self.staged.keep();
        Ok(self.destination)
    }
}

#[cfg(windows)]
fn move_staged_file(source: &Path, target: &Path, force: bool) -> Result<(), OutputError> {
    if force && target.try_exists()? {
        retry_transient_lock(|| fs::remove_file(target))?;
    }
    retry_transient_lock(|| fs::rename(source, target))?;
    Ok(())
}

#[cfg(not(windows))]
fn move_staged_file(source: &Path, target: &Path, force: bool) -> Result<(), OutputError> {
    if force {
        fs::rename(source, target)?;
    } else {
        rename_directory_noreplace(source, target)?;
    }
    Ok(())
}

#[cfg(unix)]
fn c_path(path: &Path) -> Result<CString, OutputError> {
    CString::new(path.as_os_str().as_bytes())
        .map_err(|_| OutputError::InvalidDestination("path contains an invalid NUL byte"))
}

#[cfg(windows)]
fn rename_directory_noreplace(source: &Path, target: &Path) -> Result<(), OutputError> {
    retry_transient_lock(|| fs::rename(source, target))?;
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
compile_error!("DirectoryOutput::commit is only supported on Windows, Linux, and macOS");

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[cfg(windows)]
    fn display_paths_remove_windows_extended_prefixes() {
        assert_eq!(
            display_clean_path(Path::new(r"\\?\D:\foo\bar.md")),
            r"D:\foo\bar.md"
        );
        assert_eq!(
            display_clean_path(Path::new(r"\\?\UNC\server\share\a.pdf")),
            r"\\server\share\a.pdf"
        );
        assert_eq!(
            display_clean_path(Path::new(r"\\server\share\a.pdf")),
            r"\\server\share\a.pdf"
        );
    }

    #[test]
    fn staging_prefixes_include_pid_and_separate_file_and_dir_namespaces() {
        let dir = tempfile::tempdir().unwrap();
        let pid = std::process::id().to_string();
        let file = Output::prepare(&dir.path().join("out.pdf"), &[]).unwrap();
        let folder = DirectoryOutput::prepare(&dir.path().join("parts")).unwrap();
        let task = create_task_dir().unwrap();
        let file_name = file.path().file_name().unwrap().to_string_lossy();
        let dir_name = folder.path().file_name().unwrap().to_string_lossy();
        let task_name = task.path().file_name().unwrap().to_string_lossy();
        assert!(file_name.starts_with(&format!(".mdspdf-f-{pid}-")));
        assert!(dir_name.starts_with(&format!(".mdspdf-d-{pid}-")));
        assert!(task_name.starts_with(&format!(".mdspdf-t-{pid}-")));
    }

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
