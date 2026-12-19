use std::io::{self, Write};
#[cfg(windows)]
use std::ptr::null_mut;
#[cfg(windows)]
use windows_sys::Win32::{
    Foundation::INVALID_HANDLE_VALUE,
    System::Console::{
        GetConsoleMode, GetStdHandle, STD_ERROR_HANDLE, STD_OUTPUT_HANDLE, WriteConsoleW,
    },
};

pub fn write_stdout_text(text: &str) -> io::Result<()> {
    #[cfg(windows)]
    if write_console_handle(STD_OUTPUT_HANDLE, text)? {
        return Ok(());
    }
    let mut out = io::stdout().lock();
    out.write_all(text.as_bytes())
}

pub fn write_stderr_text(text: &str) -> io::Result<()> {
    #[cfg(windows)]
    if write_console_handle(STD_ERROR_HANDLE, text)? {
        return Ok(());
    }
    let mut err = io::stderr().lock();
    err.write_all(text.as_bytes())
}

#[cfg(windows)]
fn write_console_handle(std_handle: u32, text: &str) -> io::Result<bool> {
    let handle = unsafe { GetStdHandle(std_handle) };
    if handle.is_null() || handle == INVALID_HANDLE_VALUE {
        return Ok(false);
    }
    let mut mode = 0u32;
    if unsafe { GetConsoleMode(handle, &mut mode) } == 0 {
        return Ok(false);
    }
    let utf16 = text.encode_utf16().collect::<Vec<_>>();
    let mut offset = 0usize;
    while offset < utf16.len() {
        let mut written = 0u32;
        let chunk = &utf16[offset..];
        let count = chunk.len().min(u32::MAX as usize) as u32;
        let ok = unsafe { WriteConsoleW(handle, chunk.as_ptr(), count, &mut written, null_mut()) };
        if ok == 0 {
            return Err(io::Error::last_os_error());
        }
        if written == 0 {
            return Err(io::Error::new(
                io::ErrorKind::WriteZero,
                "WriteConsoleW wrote zero characters",
            ));
        }
        offset += written as usize;
    }
    Ok(true)
}
