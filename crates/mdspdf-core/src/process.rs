use std::{
    ffi::{OsStr, OsString},
    fs::File,
    io::{self, Read, Seek, SeekFrom},
    path::Path,
    time::{Duration, Instant},
};

#[derive(Clone, Copy)]
pub struct Deadline(Instant);

impl Deadline {
    pub fn after(timeout: Duration) -> Self {
        Self(Instant::now() + timeout)
    }
    pub fn expired(self) -> bool {
        Instant::now() >= self.0
    }
}

#[derive(Debug, thiserror::Error)]
pub enum ProcessError {
    #[error("任务超时，已终止子进程组")]
    Timeout,
    #[error("子进程启动或通信失败：{0}")]
    Io(#[from] io::Error),
    #[error("引擎退出码 {code}：{log}")]
    Exit { code: i32, log: String },
}

pub fn run(program: &Path, args: &[OsString], deadline: Deadline) -> Result<String, ProcessError> {
    if deadline.expired() {
        return Err(ProcessError::Timeout);
    }
    let mut log = tempfile::tempfile()?;
    let code = platform::execute(program.as_os_str(), args, Some(&log), deadline)?;
    log.seek(SeekFrom::Start(0))?;
    // 诊断最多读 64 KiB，避免失败报告占用过多内存。
    let mut bytes = Vec::new();
    log.take(64 * 1024).read_to_end(&mut bytes)?;
    let log = String::from_utf8_lossy(&bytes).into_owned();
    if code != 0 {
        return Err(ProcessError::Exit { code, log });
    }
    Ok(log)
}

/// 高级入口继承三个标准流并保留引擎退出码，仍使用同一进程监管机制。
pub fn run_inherited(
    program: &Path,
    args: &[OsString],
    deadline: Deadline,
) -> Result<i32, ProcessError> {
    if deadline.expired() {
        return Err(ProcessError::Timeout);
    }
    platform::execute(program.as_os_str(), args, None, deadline)
}

#[cfg(unix)]
mod platform {
    use super::*;
    use std::{
        os::unix::process::CommandExt,
        process::{Child, Command, Stdio},
        thread,
    };

    struct Group(Child);
    impl Drop for Group {
        fn drop(&mut self) {
            // SAFETY: child 的正 pid 对应本次创建的独立进程组；负值只终止该组。
            unsafe {
                libc::kill(-(self.0.id() as i32), libc::SIGKILL);
            }
            let _ = self.0.wait();
        }
    }

    pub fn execute(
        program: &OsStr,
        args: &[OsString],
        log: Option<&File>,
        deadline: Deadline,
    ) -> Result<i32, ProcessError> {
        let mut command = Command::new(program);
        command.args(args).process_group(0);
        if let Some(log) = log {
            command
                .stdin(Stdio::null())
                .stdout(log.try_clone()?)
                .stderr(log.try_clone()?);
        }
        let child = command.spawn()?;
        let mut group = Group(child);
        loop {
            if let Some(status) = group.0.try_wait()? {
                return Ok(status.code().unwrap_or(1));
            }
            if deadline.expired() {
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
        mem::{size_of, zeroed},
        os::windows::{ffi::OsStrExt, io::AsRawHandle},
        ptr::null,
    };
    use windows_sys::Win32::{
        Foundation::{
            CloseHandle, HANDLE, HANDLE_FLAG_INHERIT, SetHandleInformation, WAIT_OBJECT_0,
        },
        System::{JobObjects::*, Threading::*},
    };

    struct Handle(HANDLE);
    impl Drop for Handle {
        fn drop(&mut self) {
            unsafe {
                CloseHandle(self.0);
            }
        }
    }

    // 遵循 CommandLineToArgvW / CRT 的引号和尾部反斜杠规则。
    fn quote(value: &OsStr, output: &mut Vec<u16>) {
        output.push(b'"' as u16);
        let mut slashes = 0;
        for ch in value.encode_wide() {
            if ch == b'\\' as u16 {
                slashes += 1;
                continue;
            }
            output.extend(std::iter::repeat_n(
                b'\\' as u16,
                slashes * if ch == b'"' as u16 { 2 } else { 1 },
            ));
            if ch == b'"' as u16 {
                output.push(b'\\' as u16);
            }
            output.push(ch);
            slashes = 0;
        }
        output.extend(std::iter::repeat_n(b'\\' as u16, slashes * 2));
        output.push(b'"' as u16);
    }

    fn checked(ok: i32) -> io::Result<()> {
        if ok == 0 {
            Err(io::Error::last_os_error())
        } else {
            Ok(())
        }
    }

    pub fn execute(
        program: &OsStr,
        args: &[OsString],
        log: Option<&File>,
        deadline: Deadline,
    ) -> Result<i32, ProcessError> {
        let executable: Vec<u16> = program.encode_wide().chain(Some(0)).collect();
        let mut command = Vec::new();
        for arg in std::iter::once(program).chain(args.iter().map(OsString::as_os_str)) {
            if !command.is_empty() {
                command.push(b' ' as u16);
            }
            quote(arg, &mut command);
        }
        command.push(0);
        let input = File::open("NUL")?;
        // SAFETY: 句柄由 RAII 持有；子进程挂起创建，关联 Job 后才恢复执行。
        unsafe {
            let job_raw = CreateJobObjectW(null(), null());
            if job_raw.is_null() {
                return Err(io::Error::last_os_error().into());
            }
            let job = Handle(job_raw);
            let mut limits: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = zeroed();
            limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            checked(SetInformationJobObject(
                job.0,
                JobObjectExtendedLimitInformation,
                &limits as *const _ as *const _,
                size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
            ))?;
            use windows_sys::Win32::System::Console::{
                GetStdHandle, STD_ERROR_HANDLE, STD_INPUT_HANDLE, STD_OUTPUT_HANDLE,
            };
            let out_handle = log
                .map(|f| f.as_raw_handle() as HANDLE)
                .unwrap_or_else(|| GetStdHandle(STD_OUTPUT_HANDLE));
            let err_handle = log
                .map(|f| f.as_raw_handle() as HANDLE)
                .unwrap_or_else(|| GetStdHandle(STD_ERROR_HANDLE));
            let in_handle = if log.is_some() {
                input.as_raw_handle() as HANDLE
            } else {
                GetStdHandle(STD_INPUT_HANDLE)
            };
            checked(SetHandleInformation(
                out_handle,
                HANDLE_FLAG_INHERIT,
                HANDLE_FLAG_INHERIT,
            ))?;
            checked(SetHandleInformation(
                err_handle,
                HANDLE_FLAG_INHERIT,
                HANDLE_FLAG_INHERIT,
            ))?;
            checked(SetHandleInformation(
                in_handle,
                HANDLE_FLAG_INHERIT,
                HANDLE_FLAG_INHERIT,
            ))?;
            let mut startup: STARTUPINFOW = zeroed();
            startup.cb = size_of::<STARTUPINFOW>() as u32;
            startup.dwFlags = STARTF_USESTDHANDLES;
            startup.hStdInput = in_handle;
            startup.hStdOutput = out_handle;
            startup.hStdError = err_handle;
            let mut info: PROCESS_INFORMATION = zeroed();
            checked(CreateProcessW(
                executable.as_ptr(),
                command.as_mut_ptr(),
                null(),
                null(),
                1,
                CREATE_SUSPENDED | CREATE_NO_WINDOW,
                null(),
                null(),
                &startup,
                &mut info,
            ))?;
            let process = Handle(info.hProcess);
            let thread = Handle(info.hThread);
            if AssignProcessToJobObject(job.0, process.0) == 0 {
                let error = io::Error::last_os_error();
                TerminateProcess(process.0, 1);
                WaitForSingleObject(process.0, INFINITE);
                return Err(error.into());
            }
            if ResumeThread(thread.0) == u32::MAX {
                let error = io::Error::last_os_error();
                TerminateJobObject(job.0, 1);
                WaitForSingleObject(process.0, INFINITE);
                return Err(error.into());
            }
            loop {
                match WaitForSingleObject(process.0, 10) {
                    WAIT_OBJECT_0 => {
                        let mut code = 0;
                        checked(GetExitCodeProcess(process.0, &mut code))?;
                        return Ok(code as i32);
                    }
                    windows_sys::Win32::Foundation::WAIT_TIMEOUT => {}
                    _ => return Err(io::Error::last_os_error().into()),
                }
                if deadline.expired() {
                    checked(TerminateJobObject(job.0, 6))?;
                    WaitForSingleObject(process.0, INFINITE);
                    return Err(ProcessError::Timeout);
                }
            }
        }
    }
}
