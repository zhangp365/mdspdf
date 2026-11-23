use std::{
    ffi::{OsStr, OsString},
    io::{self, PipeReader, PipeWriter, Read},
    path::Path,
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread,
    time::{Duration, Instant},
};

const LOG_PREVIEW_LIMIT: usize = 64 * 1024;
const MAX_LOG_BYTES: usize = 16 * 1024 * 1024;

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
    #[error("任务已取消，已终止子进程组")]
    Interrupted,
    #[error("任务超时，已终止子进程组")]
    Timeout,
    #[error("子进程日志超过大小上限，已终止子进程组")]
    OutputLimit,
    #[error("子进程启动或通信失败：{0}")]
    Io(#[from] io::Error),
    #[error("引擎退出码 {code}：{log}")]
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
    platform::execute(program.as_os_str(), args, None, deadline, None)
}

#[cfg(unix)]
mod platform {
    use super::*;
    use std::{
        mem::zeroed,
        os::unix::process::{CommandExt, ExitStatusExt},
        process::{Child, Command, Stdio},
    };

    struct ProcessGroup {
        child: Child,
        reaped: bool,
    }

    impl ProcessGroup {
        fn new(child: Child) -> Self {
            Self {
                child,
                reaped: false,
            }
        }

        fn has_exited(&self) -> io::Result<bool> {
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

        fn kill_and_reap(&mut self) -> io::Result<i32> {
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

    pub fn execute(
        program: &OsStr,
        args: &[OsString],
        pipe: Option<PipeWriter>,
        deadline: Budget,
        limit_flag: Option<&AtomicBool>,
    ) -> Result<i32, ProcessError> {
        let mut command = Command::new(program);
        command.args(args).process_group(0);
        if let Some(writer) = pipe {
            let err_writer = writer.try_clone()?;
            command
                .stdin(Stdio::null())
                .stdout(Stdio::from(writer))
                .stderr(Stdio::from(err_writer));
        }
        // pre_exec 中只调用异步信号安全的 libc 接口。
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
        let mut group = ProcessGroup::new(command.spawn()?);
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
                AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
                JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
                SetInformationJobObject, TerminateJobObject,
            },
            Threading::{
                CREATE_NO_WINDOW, CREATE_SUSPENDED, CreateProcessW, DeleteProcThreadAttributeList,
                EXTENDED_STARTUPINFO_PRESENT, GetCurrentProcess, GetExitCodeProcess, INFINITE,
                InitializeProcThreadAttributeList, LPPROC_THREAD_ATTRIBUTE_LIST,
                PROC_THREAD_ATTRIBUTE_HANDLE_LIST, PROCESS_INFORMATION, ResumeThread,
                STARTF_USESTDHANDLES, STARTUPINFOEXW, TerminateProcess, UpdateProcThreadAttribute,
                WaitForMultipleObjects, WaitForSingleObject,
            },
        },
    };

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
    }

    impl AttributeList {
        fn with_handles(handles: &mut [HANDLE]) -> io::Result<Self> {
            let mut size = 0usize;
            unsafe {
                InitializeProcThreadAttributeList(null_mut(), 1, 0, &mut size);
            }
            let mut buffer = vec![0u8; size.max(1)];
            let ptr = buffer.as_mut_ptr() as LPPROC_THREAD_ATTRIBUTE_LIST;
            checked(unsafe { InitializeProcThreadAttributeList(ptr, 1, 0, &mut size) })?;
            let mut list = Self {
                buffer,
                initialized: true,
            };
            checked(unsafe {
                UpdateProcThreadAttribute(
                    list.as_mut_ptr(),
                    0,
                    PROC_THREAD_ATTRIBUTE_HANDLE_LIST as usize,
                    handles.as_mut_ptr() as *const c_void,
                    size_of_val(handles),
                    null_mut(),
                    null_mut(),
                )
            })?;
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

    fn create_job() -> io::Result<OwnedHandle> {
        let raw = unsafe { CreateJobObjectW(null(), null()) };
        if raw.is_null() {
            return Err(io::Error::last_os_error());
        }
        let job = OwnedHandle(raw);
        let mut limits: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = unsafe { zeroed() };
        limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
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
        handles: &mut StdHandles,
    ) -> io::Result<(OwnedHandle, OwnedHandle)> {
        let executable: Vec<u16> = program.encode_wide().chain(Some(0)).collect();
        let mut command = build_command_line(program, args);
        let mut startup: STARTUPINFOEXW = unsafe { zeroed() };
        startup.StartupInfo.cb = size_of::<STARTUPINFOEXW>() as u32;
        startup.StartupInfo.dwFlags = STARTF_USESTDHANDLES;
        startup.StartupInfo.hStdInput = handles.stdin;
        startup.StartupInfo.hStdOutput = handles.stdout;
        startup.StartupInfo.hStdError = handles.stderr;
        let mut attr_list = if handles.inherit_list.is_empty() {
            None
        } else {
            let mut list = AttributeList::with_handles(&mut handles.inherit_list)?;
            startup.lpAttributeList = list.as_mut_ptr();
            Some(list)
        };
        let inherit = i32::from(attr_list.is_some());
        let mut info: PROCESS_INFORMATION = unsafe { zeroed() };
        let flags = CREATE_SUSPENDED | CREATE_NO_WINDOW | EXTENDED_STARTUPINFO_PRESENT;
        let created = unsafe {
            CreateProcessW(
                executable.as_ptr(),
                command.as_mut_ptr(),
                null(),
                null(),
                inherit,
                flags,
                null(),
                null(),
                &startup.StartupInfo,
                &mut info,
            )
        };
        drop(attr_list.take());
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
    ) -> Result<i32, ProcessError> {
        let job = create_job()?;
        let (process, thread) = {
            let mut handles = prepare_handles(pipe)?;
            spawn_suspended(program, args, &mut handles)?
        };
        if unsafe { AssignProcessToJobObject(job.0, process.0) } == 0 {
            let err = io::Error::last_os_error();
            unsafe {
                TerminateProcess(process.0, 1);
                WaitForSingleObject(process.0, INFINITE);
            }
            return Err(err.into());
        }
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
}
