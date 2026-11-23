use std::{
    io,
    sync::atomic::{AtomicBool, Ordering},
};

static CANCELLED: AtomicBool = AtomicBool::new(false);

pub fn is_cancelled() -> bool {
    CANCELLED.load(Ordering::Acquire)
}

pub fn request() {
    CANCELLED.store(true, Ordering::Release);
    #[cfg(windows)]
    platform::signal_event();
}

/// 只在主进程注册；工作进程由主进程通过进程组或 Job 终止。
pub fn install() -> io::Result<()> {
    platform::install()
}

#[cfg(unix)]
mod platform {
    use super::*;
    extern "C" fn handler(_: libc::c_int) {
        request();
    }

    pub fn install() -> io::Result<()> {
        let mut action: libc::sigaction = unsafe { std::mem::zeroed() };
        action.sa_sigaction = handler as *const () as usize;
        unsafe { libc::sigemptyset(&mut action.sa_mask) };
        for signal in [libc::SIGINT, libc::SIGTERM] {
            if unsafe { libc::sigaction(signal, &action, std::ptr::null_mut()) } != 0 {
                return Err(io::Error::last_os_error());
            }
        }
        Ok(())
    }
}

#[cfg(windows)]
pub(crate) use platform::event;

#[cfg(windows)]
mod platform {
    use super::*;
    use std::{
        ptr,
        sync::{OnceLock, atomic::AtomicPtr},
    };
    use windows_sys::Win32::{
        Foundation::HANDLE,
        System::{
            Console::{CTRL_BREAK_EVENT, CTRL_C_EVENT, CTRL_CLOSE_EVENT, SetConsoleCtrlHandler},
            Threading::{CreateEventW, SetEvent},
        },
    };

    static EVENT: AtomicPtr<std::ffi::c_void> = AtomicPtr::new(ptr::null_mut());
    static INIT: OnceLock<()> = OnceLock::new();

    pub fn event() -> io::Result<HANDLE> {
        INIT.get_or_init(|| {
            let handle = unsafe { CreateEventW(ptr::null(), 1, 0, ptr::null()) };
            EVENT.store(handle, Ordering::Release);
        });
        let handle = EVENT.load(Ordering::Acquire);
        if handle.is_null() {
            Err(io::Error::last_os_error())
        } else {
            Ok(handle)
        }
    }

    pub fn signal_event() {
        let handle = EVENT.load(Ordering::Acquire);
        if !handle.is_null() {
            unsafe { SetEvent(handle) };
        }
    }

    unsafe extern "system" fn handler(kind: u32) -> i32 {
        if matches!(kind, CTRL_C_EVENT | CTRL_BREAK_EVENT | CTRL_CLOSE_EVENT) {
            request();
            1
        } else {
            0
        }
    }

    pub fn install() -> io::Result<()> {
        event()?;
        if unsafe { SetConsoleCtrlHandler(Some(handler), 1) } == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }
}
