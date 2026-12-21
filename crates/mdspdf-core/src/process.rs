use crate::sandbox::WorkerPolicy;
use std::{
    ffi::{OsStr, OsString},
    fs,
    io::{self, PipeReader, PipeWriter, Read},
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread,
    time::{Duration, Instant},
};

const LOG_PREVIEW_LIMIT: usize = 64 * 1024;
const MAX_LOG_BYTES: usize = 16 * 1024 * 1024;
const FORBIDDEN_GUARD_FLAGS: &[&str] = &[
    "--lua-filter",
    "--filter",
    "-F",
    "--pdf-engine",
    "--pdf-engine-opt",
];

#[derive(Clone, Copy)]
enum ExecutionMode {
    Standard,
    Worker(WorkerPolicy),
}

#[derive(Clone, Copy)]
pub struct Budget(Instant);

impl Budget {
    pub fn after(timeout: Duration) -> Self {
        Self(Instant::now() + timeout)
    }

    pub fn check(self) -> Result<(), ProcessError> {
        if crate::cancel::is_cancelled() {
            return Err(ProcessError::Interrupted);
        }
        if self.expired() {
            return Err(ProcessError::Timeout);
        }
        Ok(())
    }

    pub fn expired(self) -> bool {
        Instant::now() >= self.0
    }

    pub fn remaining(self) -> Duration {
        self.0.saturating_duration_since(Instant::now())
    }
}

#[derive(Debug, thiserror::Error)]
pub enum ProcessError {
    #[error("task cancelled; child process group terminated")]
    Interrupted,
    #[error("task timed out; child process group terminated")]
    Timeout,
    #[error("child process log exceeded size limit; child process group terminated")]
    OutputLimit,
    #[error("failed to spawn or communicate with child process: {0}")]
    Io(#[from] io::Error),
    #[error("engine exited with code {code}: {log}")]
    Exit { code: i32, log: String },
}

struct PipeSummary {
    preview: Vec<u8>,
    overflowed: bool,
}

fn drain_pipe(mut reader: PipeReader, limit_flag: &AtomicBool, tx: mpsc::Sender<PipeSummary>) {
    let mut preview = Vec::new();
    let mut total = 0usize;
    let mut overflowed = false;
    let mut buffer = [0u8; 4096];
    while let Ok(read) = reader.read(&mut buffer) {
        if read == 0 {
            break;
        }
        total = total.saturating_add(read);
        if preview.len() < LOG_PREVIEW_LIMIT {
            let take = (LOG_PREVIEW_LIMIT - preview.len()).min(read);
            preview.extend_from_slice(&buffer[..take]);
        }
        if total > MAX_LOG_BYTES {
            overflowed = true;
            limit_flag.store(true, Ordering::Release);
            break;
        }
    }
    let _ = tx.send(PipeSummary {
        preview,
        overflowed,
    });
}

pub fn run(program: &Path, args: &[OsString], deadline: Budget) -> Result<String, ProcessError> {
    run_with_mode(program, args, deadline, ExecutionMode::Standard)
}

pub fn run_worker(
    program: &Path,
    args: &[OsString],
    deadline: Budget,
    policy: WorkerPolicy,
) -> Result<String, ProcessError> {
    run_with_mode(program, args, deadline, ExecutionMode::Worker(policy))
}

fn run_with_mode(
    program: &Path,
    args: &[OsString],
    deadline: Budget,
    mode: ExecutionMode,
) -> Result<String, ProcessError> {
    deadline.check()?;
    let (reader, writer) = io::pipe()?;
    let limit_flag = AtomicBool::new(false);
    let (tx, rx) = mpsc::channel();
    let outcome = thread::scope(|scope| {
        scope.spawn(|| drain_pipe(reader, &limit_flag, tx));
        platform::execute(
            program.as_os_str(),
            args,
            Some(writer),
            deadline,
            Some(&limit_flag),
            mode,
        )
    });
    let summary = rx.recv().unwrap_or(PipeSummary {
        preview: Vec::new(),
        overflowed: false,
    });
    if summary.overflowed || matches!(outcome, Err(ProcessError::OutputLimit)) {
        return Err(ProcessError::OutputLimit);
    }
    let code = outcome?;
    let log = String::from_utf8_lossy(&summary.preview).into_owned();
    if code != 0 {
        return Err(ProcessError::Exit { code, log });
    }
    Ok(log)
}

pub fn run_inherited(
    program: &Path,
    args: &[OsString],
    deadline: Budget,
) -> Result<i32, ProcessError> {
    deadline.check()?;
    platform::execute(
        program.as_os_str(),
        args,
        None,
        deadline,
        None,
        ExecutionMode::Standard,
    )
}

pub fn run_worker_inherited(
    program: &Path,
    args: &[OsString],
    deadline: Budget,
    policy: WorkerPolicy,
) -> Result<i32, ProcessError> {
    deadline.check()?;
    platform::execute(
        program.as_os_str(),
        args,
        None,
        deadline,
        None,
        ExecutionMode::Worker(policy),
    )
}

pub fn validate_guard_target(target: &Path, args: &[OsString]) -> Result<PathBuf, String> {
    if !target.is_absolute() {
        return Err("guard target must be an absolute path".into());
    }
    let canonical =
        fs::canonicalize(target).map_err(|e| format!("guard target could not be resolved: {e}"))?;
    let meta =
        fs::metadata(&canonical).map_err(|e| format!("guard target metadata unavailable: {e}"))?;
    if !meta.is_file() {
        return Err("guard target must be a regular executable file".into());
    }
    let name = canonical
        .file_name()
        .and_then(OsStr::to_str)
        .ok_or_else(|| "guard target filename is not valid UTF-8".to_owned())?;
    let allowed_name = if cfg!(windows) {
        name.eq_ignore_ascii_case("pandoc.exe")
    } else {
        name == "pandoc"
    };
    if !allowed_name {
        return Err("guard mode only allows the pandoc executable".into());
    }
    for arg in args {
        let Some(text) = arg.to_str() else {
            continue;
        };
        if text == "--" {
            break;
        }
        let flag = text.split_once('=').map_or(text, |(k, _)| k);
        if FORBIDDEN_GUARD_FLAGS.contains(&flag) || (flag.len() > 2 && flag.starts_with("-F")) {
            return Err(format!("guard mode rejected forbidden argument: {flag}"));
        }
    }
    Ok(canonical)
}

#[cfg(target_os = "macos")]
pub use platform::{
    register_guard_exe, validate_guard_invocation, watch_parent_exit, watch_parent_exit_with,
};

#[cfg(unix)]
mod platform {
    use super::*;
    #[cfg(target_os = "macos")]
    use std::ffi::{CStr, c_int, c_void};
    #[cfg(target_os = "macos")]
    use std::sync::OnceLock;
    use std::{
        mem::zeroed,
        os::unix::process::{CommandExt, ExitStatusExt},
        process::{Child, Command, Stdio},
    };

    #[cfg(target_os = "macos")]
    const PROC_PIDPATHINFO_MAXSIZE: usize = 4096;

    #[cfg(target_os = "macos")]
    unsafe extern "C" {
        fn proc_pidpath(pid: c_int, buffer: *mut c_void, buffersize: u32) -> c_int;
    }

    #[cfg(target_os = "macos")]
    static GUARD_EXE: OnceLock<PathBuf> = OnceLock::new();

    #[cfg(target_os = "macos")]
    pub fn register_guard_exe(path: PathBuf) {
        let _ = GUARD_EXE.set(path);
    }

    #[cfg(target_os = "macos")]
    pub fn validate_guard_invocation(
        parent_pid: u32,
        target: &Path,
        args: &[OsString],
    ) -> Result<PathBuf, String> {
        let actual_ppid = unsafe { libc::getppid() };
        if actual_ppid <= 1 || actual_ppid as u32 != parent_pid {
            return Err("guard mode requires direct invocation by parent mdspdf".into());
        }
        let mut buf = vec![0u8; PROC_PIDPATHINFO_MAXSIZE];
        let written = unsafe {
            proc_pidpath(
                actual_ppid,
                buf.as_mut_ptr().cast::<c_void>(),
                buf.len() as u32,
            )
        };
        if written <= 0 {
            return Err("unable to verify parent executable path".into());
        }
        let parent_cstr = CStr::from_bytes_until_nul(&buf[..written as usize + 1])
            .map_err(|_| "parent executable path is not valid C string".to_owned())?;
        let parent_str = parent_cstr
            .to_str()
            .map_err(|_| "parent executable path is not valid UTF-8".to_owned())?;
        let parent_exe = fs::canonicalize(parent_str)
            .map_err(|e| format!("unable to canonicalize parent executable: {e}"))?;
        let self_exe = std::env::current_exe()
            .and_then(fs::canonicalize)
            .map_err(|e| format!("unable to canonicalize current executable: {e}"))?;
        if parent_exe != self_exe {
            return Err("guard mode may only be launched by mdspdf itself".into());
        }
        validate_guard_target(target, args)
    }

    #[cfg(target_os = "macos")]
    fn open_proc_exit_kqueue(pid: u32) -> io::Result<Option<libc::c_int>> {
        let kq = unsafe { libc::kqueue() };
        if kq < 0 {
            return Err(io::Error::last_os_error());
        }
        unsafe {
            libc::fcntl(kq, libc::F_SETFD, libc::FD_CLOEXEC);
        }
        let change = libc::kevent {
            ident: pid as libc::uintptr_t,
            filter: libc::EVFILT_PROC,
            flags: libc::EV_ADD | libc::EV_ONESHOT,
            fflags: libc::NOTE_EXIT,
            data: 0,
            udata: std::ptr::null_mut(),
        };
        let rc = unsafe { libc::kevent(kq, &change, 1, std::ptr::null_mut(), 0, std::ptr::null()) };
        if rc < 0 {
            let err = io::Error::last_os_error();
            unsafe {
                libc::close(kq);
            }
            if err.raw_os_error() == Some(libc::ESRCH) {
                return Ok(None);
            }
            return Err(err);
        }
        Ok(Some(kq))
    }

    #[cfg(target_os = "macos")]
    pub fn watch_parent_exit(parent_pid: u32) -> io::Result<()> {
        watch_parent_exit_with(parent_pid, || unsafe {
            if libc::getpgrp() == libc::getpid() {
                libc::kill(0, libc::SIGKILL);
            }
            libc::_exit(130);
        })
    }

    #[cfg(target_os = "macos")]
    pub fn watch_parent_exit_with<F>(parent_pid: u32, on_exit: F) -> io::Result<()>
    where
        F: FnOnce() + Send + 'static,
    {
        let Some(kq) = open_proc_exit_kqueue(parent_pid)? else {
            on_exit();
            return Ok(());
        };
        if unsafe { libc::getppid() } != parent_pid as libc::pid_t {
            unsafe {
                libc::close(kq);
            }
            on_exit();
            return Ok(());
        }
        thread::Builder::new()
            .name("parent-watch".into())
            .spawn(move || wait_kqueue_exit(kq, on_exit))?;
        Ok(())
    }

    #[cfg(target_os = "macos")]
    fn wait_kqueue_exit<F: FnOnce()>(kq: libc::c_int, on_exit: F) {
        let mut event: libc::kevent = unsafe { zeroed() };
        loop {
            let n =
                unsafe { libc::kevent(kq, std::ptr::null(), 0, &mut event, 1, std::ptr::null()) };
            if n > 0 {
                break;
            }
            if n < 0 && io::Error::last_os_error().raw_os_error() != Some(libc::EINTR) {
                break;
            }
        }
        unsafe {
            libc::close(kq);
        }
        on_exit();
    }

    #[cfg(target_os = "macos")]
    struct ChildExitWatch {
        kq: Option<libc::c_int>,
        exited: bool,
    }

    #[cfg(target_os = "macos")]
    impl ChildExitWatch {
        fn new(pid: u32) -> io::Result<Self> {
            match open_proc_exit_kqueue(pid)? {
                Some(kq) => Ok(Self {
                    kq: Some(kq),
                    exited: false,
                }),
                None => Ok(Self {
                    kq: None,
                    exited: true,
                }),
            }
        }

        fn poll_exited(&mut self) -> io::Result<bool> {
            if self.exited {
                return Ok(true);
            }
            let Some(kq) = self.kq else {
                self.exited = true;
                return Ok(true);
            };
            let timeout = libc::timespec {
                tv_sec: 0,
                tv_nsec: 0,
            };
            let mut event: libc::kevent = unsafe { zeroed() };
            let n = unsafe { libc::kevent(kq, std::ptr::null(), 0, &mut event, 1, &timeout) };
            if n > 0 {
                self.exited = true;
                return Ok(true);
            }
            if n < 0 {
                let err = io::Error::last_os_error();
                if err.raw_os_error() == Some(libc::EINTR) {
                    return Ok(false);
                }
                return Err(err);
            }
            Ok(false)
        }
    }

    #[cfg(target_os = "macos")]
    impl Drop for ChildExitWatch {
        fn drop(&mut self) {
            if let Some(kq) = self.kq.take() {
                unsafe {
                    libc::close(kq);
                }
            }
        }
    }

    pub(super) struct ProcessGroup {
        child: Child,
        reaped: bool,
        #[cfg(target_os = "macos")]
        watch: ChildExitWatch,
    }

    impl ProcessGroup {
        pub(super) fn new(child: Child) -> io::Result<Self> {
            #[cfg(target_os = "macos")]
            let watch = ChildExitWatch::new(child.id())?;
            Ok(Self {
                child,
                reaped: false,
                #[cfg(target_os = "macos")]
                watch,
            })
        }

        #[cfg(target_os = "linux")]
        pub(super) fn has_exited(&mut self) -> io::Result<bool> {
            let mut info: libc::siginfo_t = unsafe { zeroed() };
            let rc = unsafe {
                libc::waitid(
                    libc::P_PID,
                    self.child.id(),
                    &mut info,
                    libc::WEXITED | libc::WNOWAIT | libc::WNOHANG,
                )
            };
            if rc != 0 {
                return Err(io::Error::last_os_error());
            }
            Ok(unsafe { info.si_pid() } != 0)
        }

        #[cfg(target_os = "macos")]
        pub(super) fn has_exited(&mut self) -> io::Result<bool> {
            self.watch.poll_exited()
        }

        pub(super) fn kill_and_reap(&mut self) -> io::Result<i32> {
            unsafe {
                libc::kill(-(self.child.id() as i32), libc::SIGKILL);
            }
            let status = self.child.wait()?;
            self.reaped = true;
            Ok(status
                .code()
                .or_else(|| status.signal().map(|s| 128 + s))
                .unwrap_or(1))
        }
    }

    impl Drop for ProcessGroup {
        fn drop(&mut self) {
            if !self.reaped {
                let _ = self.kill_and_reap();
            }
        }
    }

    fn apply_env_mode(command: &mut Command, mode: ExecutionMode) {
        if let ExecutionMode::Worker(policy) = mode {
            command.env_clear();
            command.envs(crate::sandbox::collect_worker_env(policy));
        }
    }

    #[cfg(target_os = "linux")]
    fn build_command(program: &OsStr, args: &[OsString], mode: ExecutionMode) -> Command {
        let mut command = Command::new(program);
        command.args(args).process_group(0);
        apply_env_mode(&mut command, mode);
        let parent = unsafe { libc::getpid() };
        unsafe {
            command.pre_exec(move || {
                if libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL) != 0 {
                    return Err(io::Error::last_os_error());
                }
                if libc::getppid() != parent {
                    libc::_exit(130);
                }
                Ok(())
            });
        }
        command
    }

    #[cfg(target_os = "macos")]
    fn build_command(program: &OsStr, args: &[OsString], mode: ExecutionMode) -> Command {
        let parent = std::process::id().to_string();
        let mut command = if args.first().is_some_and(|a| a == "__worker") {
            let mut cmd = Command::new(program);
            cmd.arg("__worker")
                .arg("--parent")
                .arg(&parent)
                .args(&args[1..]);
            cmd
        } else if let Some(guard) = GUARD_EXE
            .get()
            .filter(|_| args.first().is_none_or(|a| a != "__guard"))
        {
            let mut cmd = Command::new(guard);
            cmd.arg("__guard")
                .arg("--parent")
                .arg(&parent)
                .arg("--")
                .arg(program)
                .args(args);
            cmd
        } else {
            let mut cmd = Command::new(program);
            cmd.args(args);
            cmd
        };
        apply_env_mode(&mut command, mode);
        command.process_group(0);
        command
    }

    pub fn execute(
        program: &OsStr,
        args: &[OsString],
        pipe: Option<PipeWriter>,
        deadline: Budget,
        limit_flag: Option<&AtomicBool>,
        mode: ExecutionMode,
    ) -> Result<i32, ProcessError> {
        let mut command = build_command(program, args, mode);
        if let Some(writer) = pipe {
            let err_writer = writer.try_clone()?;
            command
                .stdin(Stdio::null())
                .stdout(Stdio::from(writer))
                .stderr(Stdio::from(err_writer));
        }
        let mut group = ProcessGroup::new(command.spawn()?)?;
        loop {
            deadline.check()?;
            if group.has_exited()? {
                return Ok(group.kill_and_reap()?);
            }
            if limit_flag.is_some_and(|flag| flag.load(Ordering::Acquire)) {
                let _ = group.kill_and_reap();
                return Err(ProcessError::OutputLimit);
            }
            if deadline.expired() {
                let _ = group.kill_and_reap();
                return Err(ProcessError::Timeout);
            }
            thread::sleep(Duration::from_millis(10));
        }
    }
}

#[cfg(windows)]
mod platform {
    use super::*;
    use std::{
        ffi::c_void,
        fs::File,
        mem::{size_of, zeroed},
        os::windows::{ffi::OsStrExt, io::AsRawHandle},
        ptr::{null, null_mut},
    };
    use windows_sys::Win32::{
        Foundation::{
            CloseHandle, DUPLICATE_SAME_ACCESS, DuplicateHandle, HANDLE, INVALID_HANDLE_VALUE,
            WAIT_OBJECT_0, WAIT_TIMEOUT,
        },
        System::{
            Console::{GetStdHandle, STD_ERROR_HANDLE, STD_INPUT_HANDLE, STD_OUTPUT_HANDLE},
            JobObjects::{
                CreateJobObjectW, JOB_OBJECT_LIMIT_ACTIVE_PROCESS,
                JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
                JobObjectExtendedLimitInformation, SetInformationJobObject, TerminateJobObject,
            },
            Threading::{
                CREATE_NO_WINDOW, CREATE_SUSPENDED, CREATE_UNICODE_ENVIRONMENT, CreateProcessW,
                DeleteProcThreadAttributeList, EXTENDED_STARTUPINFO_PRESENT, GetCurrentProcess,
                GetExitCodeProcess, INFINITE, InitializeProcThreadAttributeList,
                LPPROC_THREAD_ATTRIBUTE_LIST, PROC_THREAD_ATTRIBUTE_HANDLE_LIST,
                PROC_THREAD_ATTRIBUTE_JOB_LIST, PROCESS_INFORMATION, ResumeThread,
                STARTF_USESTDHANDLES, STARTUPINFOEXW, UpdateProcThreadAttribute,
                WaitForMultipleObjects, WaitForSingleObject,
            },
        },
    };

    const PROC_THREAD_ATTRIBUTE_MITIGATION_POLICY: usize = 0x0002_0007;
    const MITIGATION_IMAGE_LOAD_NO_REMOTE: u64 = 0x1 << 52;
    const MITIGATION_IMAGE_LOAD_NO_LOW_LABEL: u64 = 0x1 << 56;
    const WORKER_MITIGATION_POLICY: u64 =
        MITIGATION_IMAGE_LOAD_NO_REMOTE | MITIGATION_IMAGE_LOAD_NO_LOW_LABEL;

    struct OwnedHandle(HANDLE);

    impl Drop for OwnedHandle {
        fn drop(&mut self) {
            if !self.0.is_null() && self.0 != INVALID_HANDLE_VALUE {
                unsafe {
                    CloseHandle(self.0);
                }
            }
        }
    }

    struct AttributeList {
        buffer: Vec<u8>,
        initialized: bool,
        _mitigation: Option<Box<u64>>,
    }

    impl AttributeList {
        fn new(count: u32) -> io::Result<Self> {
            let mut size = 0usize;
            unsafe {
                InitializeProcThreadAttributeList(null_mut(), count, 0, &mut size);
            }
            let mut buffer = vec![0u8; size.max(1)];
            let ptr = buffer.as_mut_ptr() as LPPROC_THREAD_ATTRIBUTE_LIST;
            checked(unsafe { InitializeProcThreadAttributeList(ptr, count, 0, &mut size) })?;
            Ok(Self {
                buffer,
                initialized: true,
                _mitigation: None,
            })
        }

        fn set_attr(&mut self, attr: usize, value: *const c_void, size: usize) -> io::Result<()> {
            checked(unsafe {
                UpdateProcThreadAttribute(
                    self.as_mut_ptr(),
                    0,
                    attr,
                    value,
                    size,
                    null_mut(),
                    null_mut(),
                )
            })
        }

        fn build(handles: &[HANDLE], jobs: &[HANDLE], isolated: bool) -> io::Result<Self> {
            if isolated && let Ok(list) = Self::build_with_policy(handles, jobs, true) {
                return Ok(list);
            }
            Self::build_with_policy(handles, jobs, false)
        }

        fn build_with_policy(
            handles: &[HANDLE],
            jobs: &[HANDLE],
            isolated: bool,
        ) -> io::Result<Self> {
            let count = 1 + u32::from(!handles.is_empty()) + u32::from(isolated);
            let mut list = Self::new(count)?;
            // Assign the process at creation so a killed parent cannot leave it suspended outside the job.
            list.set_attr(
                PROC_THREAD_ATTRIBUTE_JOB_LIST as usize,
                jobs.as_ptr().cast(),
                size_of_val(jobs),
            )?;
            if !handles.is_empty() {
                list.set_attr(
                    PROC_THREAD_ATTRIBUTE_HANDLE_LIST as usize,
                    handles.as_ptr().cast(),
                    size_of_val(handles),
                )?;
            }
            if isolated {
                let mitigation = Box::new(WORKER_MITIGATION_POLICY);
                list.set_attr(
                    PROC_THREAD_ATTRIBUTE_MITIGATION_POLICY,
                    (&*mitigation as *const u64).cast::<c_void>(),
                    size_of::<u64>(),
                )?;
                list._mitigation = Some(mitigation);
            }
            Ok(list)
        }

        fn as_mut_ptr(&mut self) -> LPPROC_THREAD_ATTRIBUTE_LIST {
            self.buffer.as_mut_ptr() as LPPROC_THREAD_ATTRIBUTE_LIST
        }
    }

    impl Drop for AttributeList {
        fn drop(&mut self) {
            if self.initialized {
                unsafe {
                    DeleteProcThreadAttributeList(self.as_mut_ptr());
                }
            }
        }
    }

    fn checked(ok: i32) -> io::Result<()> {
        if ok == 0 {
            Err(io::Error::last_os_error())
        } else {
            Ok(())
        }
    }

    fn quote(value: &OsStr, output: &mut Vec<u16>) {
        output.push(b'"' as u16);
        let mut slashes = 0;
        for ch in value.encode_wide() {
            if ch == b'\\' as u16 {
                slashes += 1;
                continue;
            }
            let repeat = slashes * if ch == b'"' as u16 { 2 } else { 1 };
            output.extend(std::iter::repeat_n(b'\\' as u16, repeat));
            if ch == b'"' as u16 {
                output.push(b'\\' as u16);
            }
            output.push(ch);
            slashes = 0;
        }
        output.extend(std::iter::repeat_n(b'\\' as u16, slashes * 2));
        output.push(b'"' as u16);
    }

    fn build_command_line(program: &OsStr, args: &[OsString]) -> Vec<u16> {
        let mut command = Vec::new();
        for arg in std::iter::once(program).chain(args.iter().map(OsString::as_os_str)) {
            if !command.is_empty() {
                command.push(b' ' as u16);
            }
            quote(arg, &mut command);
        }
        command.push(0);
        command
    }

    fn duplicate_inheritable(handle: HANDLE) -> io::Result<Option<OwnedHandle>> {
        if handle.is_null() || handle == INVALID_HANDLE_VALUE {
            return Ok(None);
        }
        let current = unsafe { GetCurrentProcess() };
        let mut duplicated: HANDLE = null_mut();
        checked(unsafe {
            DuplicateHandle(
                current,
                handle,
                current,
                &mut duplicated,
                0,
                1,
                DUPLICATE_SAME_ACCESS,
            )
        })?;
        Ok(Some(OwnedHandle(duplicated)))
    }

    fn create_job(mode: ExecutionMode) -> io::Result<OwnedHandle> {
        let raw = unsafe { CreateJobObjectW(null(), null()) };
        if raw.is_null() {
            return Err(io::Error::last_os_error());
        }
        let job = OwnedHandle(raw);
        let mut limits: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = unsafe { zeroed() };
        limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        if matches!(mode, ExecutionMode::Worker(_)) {
            limits.BasicLimitInformation.LimitFlags |= JOB_OBJECT_LIMIT_ACTIVE_PROCESS;
            limits.BasicLimitInformation.ActiveProcessLimit = 1;
        }
        checked(unsafe {
            SetInformationJobObject(
                job.0,
                JobObjectExtendedLimitInformation,
                &limits as *const _ as *const c_void,
                size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
            )
        })?;
        Ok(job)
    }

    struct StdHandles {
        _owned: Vec<OwnedHandle>,
        stdin: HANDLE,
        stdout: HANDLE,
        stderr: HANDLE,
        inherit_list: Vec<HANDLE>,
    }

    fn prepare_handles(pipe: Option<PipeWriter>) -> io::Result<StdHandles> {
        let mut owned = Vec::new();
        let mut inherit_list = Vec::new();
        let mut track = |h: Option<OwnedHandle>| -> HANDLE {
            if let Some(handle) = h {
                let raw = handle.0;
                inherit_list.push(raw);
                owned.push(handle);
                raw
            } else {
                null_mut()
            }
        };
        let (stdin, stdout, stderr) = if let Some(writer) = pipe {
            let nul = File::open("NUL")?;
            let in_h = track(duplicate_inheritable(nul.as_raw_handle() as HANDLE)?);
            let out_h = track(duplicate_inheritable(writer.as_raw_handle() as HANDLE)?);
            (in_h, out_h, out_h)
        } else {
            let in_h = track(duplicate_inheritable(unsafe {
                GetStdHandle(STD_INPUT_HANDLE)
            })?);
            let out_h = track(duplicate_inheritable(unsafe {
                GetStdHandle(STD_OUTPUT_HANDLE)
            })?);
            let err_h = track(duplicate_inheritable(unsafe {
                GetStdHandle(STD_ERROR_HANDLE)
            })?);
            (in_h, out_h, err_h)
        };
        Ok(StdHandles {
            _owned: owned,
            stdin,
            stdout,
            stderr,
            inherit_list,
        })
    }

    fn spawn_suspended(
        program: &OsStr,
        args: &[OsString],
        handles: &StdHandles,
        job: &OwnedHandle,
        mode: ExecutionMode,
    ) -> io::Result<(OwnedHandle, OwnedHandle)> {
        let executable: Vec<u16> = program.encode_wide().chain(Some(0)).collect();
        let mut command = build_command_line(program, args);
        let mut startup: STARTUPINFOEXW = unsafe { zeroed() };
        startup.StartupInfo.cb = size_of::<STARTUPINFOEXW>() as u32;
        startup.StartupInfo.dwFlags = STARTF_USESTDHANDLES;
        startup.StartupInfo.hStdInput = handles.stdin;
        startup.StartupInfo.hStdOutput = handles.stdout;
        startup.StartupInfo.hStdError = handles.stderr;
        let isolated = matches!(mode, ExecutionMode::Worker(_));
        let jobs = [job.0];
        let mut attr_list = AttributeList::build(&handles.inherit_list, &jobs, isolated)?;
        startup.lpAttributeList = attr_list.as_mut_ptr();
        let inherit = i32::from(!handles.inherit_list.is_empty());
        let env_block = match mode {
            ExecutionMode::Standard => None,
            ExecutionMode::Worker(policy) => Some(crate::sandbox::build_windows_env_block(
                &crate::sandbox::collect_worker_env(policy),
            )),
        };
        let env_ptr = env_block
            .as_ref()
            .map_or(null(), |block| block.as_ptr().cast::<c_void>());
        let mut info: PROCESS_INFORMATION = unsafe { zeroed() };
        let mut flags = CREATE_SUSPENDED | CREATE_NO_WINDOW | EXTENDED_STARTUPINFO_PRESENT;
        if env_block.is_some() {
            flags |= CREATE_UNICODE_ENVIRONMENT;
        }
        let created = unsafe {
            CreateProcessW(
                executable.as_ptr(),
                command.as_mut_ptr(),
                null(),
                null(),
                inherit,
                flags,
                env_ptr,
                null(),
                &startup.StartupInfo,
                &mut info,
            )
        };
        checked(created)?;
        Ok((OwnedHandle(info.hProcess), OwnedHandle(info.hThread)))
    }

    fn wait_for_exit(
        job: &OwnedHandle,
        process: &OwnedHandle,
        deadline: Budget,
        limit_flag: Option<&AtomicBool>,
    ) -> Result<i32, ProcessError> {
        let handles = [process.0, crate::cancel::event()?];
        loop {
            if let Err(error) = deadline.check() {
                checked(unsafe { TerminateJobObject(job.0, 130) })?;
                unsafe { WaitForSingleObject(process.0, INFINITE) };
                return Err(error);
            }
            if limit_flag.is_some_and(|flag| flag.load(Ordering::Acquire)) {
                let _ = unsafe { TerminateJobObject(job.0, 6) };
                unsafe { WaitForSingleObject(process.0, INFINITE) };
                return Err(ProcessError::OutputLimit);
            }
            let remaining = deadline.remaining();
            if remaining.is_zero() {
                checked(unsafe { TerminateJobObject(job.0, 6) })?;
                unsafe { WaitForSingleObject(process.0, INFINITE) };
                return Err(ProcessError::Timeout);
            }
            let wait_ms = if limit_flag.is_some() {
                remaining.as_millis().min(20) as u32
            } else {
                remaining.as_millis().min(u32::MAX as u128 - 1) as u32
            };
            match unsafe { WaitForMultipleObjects(2, handles.as_ptr(), 0, wait_ms.max(1)) } {
                WAIT_OBJECT_0 => {
                    let mut code = 0u32;
                    checked(unsafe { GetExitCodeProcess(process.0, &mut code) })?;
                    return Ok(code as i32);
                }
                WAIT_TIMEOUT => {}
                value if value == WAIT_OBJECT_0 + 1 => continue,
                _ => return Err(io::Error::last_os_error().into()),
            }
        }
    }

    pub fn execute(
        program: &OsStr,
        args: &[OsString],
        pipe: Option<PipeWriter>,
        deadline: Budget,
        limit_flag: Option<&AtomicBool>,
        mode: ExecutionMode,
    ) -> Result<i32, ProcessError> {
        let job = create_job(mode)?;
        let (process, thread) = {
            let handles = prepare_handles(pipe)?;
            spawn_suspended(program, args, &handles, &job, mode)?
        };
        if unsafe { ResumeThread(thread.0) } == u32::MAX {
            let err = io::Error::last_os_error();
            unsafe {
                TerminateJobObject(job.0, 1);
                WaitForSingleObject(process.0, INFINITE);
            }
            return Err(err.into());
        }
        wait_for_exit(&job, &process, deadline, limit_flag)
    }

    #[cfg(test)]
    #[test]
    fn closing_job_terminates_child_before_resume() {
        use windows_sys::Win32::System::Threading::TerminateProcess;

        let mode = ExecutionMode::Standard;
        let job = create_job(mode).unwrap();
        let program = std::env::current_exe().unwrap();
        let handles = prepare_handles(None).unwrap();
        let (process, _thread) =
            spawn_suspended(program.as_os_str(), &[], &handles, &job, mode).unwrap();

        drop(job);
        let result = unsafe { WaitForSingleObject(process.0, 2000) };
        if result != WAIT_OBJECT_0 {
            unsafe { TerminateProcess(process.0, 1) };
        }
        assert_eq!(result, WAIT_OBJECT_0);
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::os::unix::process::CommandExt;
    use std::process::Command;

    #[test]
    fn process_group_detects_exit_without_reaping_until_kill_and_reap() {
        let mut cmd = Command::new("/bin/sh");
        cmd.args(["-c", "exit 42"]).process_group(0);
        let mut group = platform::ProcessGroup::new(cmd.spawn().unwrap()).unwrap();
        let deadline = Instant::now() + Duration::from_secs(5);
        while !group.has_exited().unwrap() {
            assert!(Instant::now() < deadline);
            thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(group.kill_and_reap().unwrap(), 42);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn watch_parent_exit_triggers_immediately_when_parent_mismatches() {
        let (tx, rx) = mpsc::channel();
        watch_parent_exit_with(u32::MAX - 1, move || {
            let _ = tx.send(true);
        })
        .unwrap();
        assert!(rx.recv_timeout(Duration::from_secs(2)).unwrap());
    }
}

#[cfg(test)]
mod guard_tests {
    use super::*;

    #[test]
    fn guard_target_rejects_arbitrary_executables_and_forbidden_flags() {
        let dir = tempfile::tempdir().unwrap();
        let shell = dir.path().join("sh");
        fs::write(&shell, b"dummy").unwrap();
        assert!(validate_guard_target(&shell, &[]).is_err());

        let pandoc_name = if cfg!(windows) {
            "pandoc.exe"
        } else {
            "pandoc"
        };
        let pandoc = dir.path().join(pandoc_name);
        fs::write(&pandoc, b"dummy").unwrap();
        assert!(validate_guard_target(Path::new(pandoc_name), &[]).is_err());
        assert!(validate_guard_target(&pandoc, &["--version".into()]).is_ok());

        for bad_arg in [
            "--lua-filter=evil.lua",
            "--filter",
            "-Fevil",
            "--pdf-engine=sh",
        ] {
            assert!(
                validate_guard_target(&pandoc, &[bad_arg.into()]).is_err(),
                "{bad_arg}"
            );
        }
    }
}
