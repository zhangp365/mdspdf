use std::ffi::OsString;
#[cfg(windows)]
use std::os::windows::ffi::OsStrExt;
use std::sync::OnceLock;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct WorkerPolicy {
    pub allow_test_env: bool,
}

impl WorkerPolicy {
    pub const fn strict() -> Self {
        Self {
            allow_test_env: false,
        }
    }

    pub const fn with_test_env() -> Self {
        Self {
            allow_test_env: true,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SandboxStatus {
    Applied,
    Degraded(i32),
}

const TEST_WORKER_ENV_PREFIX: &str = "MDSPDF_TEST_WORKER_";

#[cfg(windows)]
const ALLOWED_ENV_KEYS: &[&str] = &[
    "SYSTEMROOT",
    "WINDIR",
    "SYSTEMDRIVE",
    "TEMP",
    "TMP",
    "LOCALAPPDATA",
    "PROGRAMDATA",
    "NUMBER_OF_PROCESSORS",
];

#[cfg(target_os = "linux")]
const ALLOWED_ENV_KEYS: &[&str] = &[
    "LANG",
    "LC_ALL",
    "LC_CTYPE",
    "TZ",
    "TMPDIR",
    "HOME",
    "XDG_DATA_DIRS",
    "XDG_CACHE_HOME",
    "FONTCONFIG_PATH",
    "FONTCONFIG_FILE",
    "FONTCONFIG_SYSROOT",
];

#[cfg(target_os = "macos")]
const ALLOWED_ENV_KEYS: &[&str] = &["LANG", "LC_ALL", "LC_CTYPE", "TZ", "TMPDIR", "HOME"];

#[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
const ALLOWED_ENV_KEYS: &[&str] = &["LANG", "LC_ALL", "LC_CTYPE", "TZ", "TMPDIR"];

pub fn is_allowed_worker_env_key(key: &str, policy: WorkerPolicy) -> bool {
    if policy.allow_test_env && key.starts_with(TEST_WORKER_ENV_PREFIX) {
        return true;
    }
    #[cfg(windows)]
    {
        ALLOWED_ENV_KEYS
            .iter()
            .any(|allowed| key.eq_ignore_ascii_case(allowed))
    }
    #[cfg(not(windows))]
    {
        ALLOWED_ENV_KEYS.contains(&key)
    }
}

pub(crate) fn collect_worker_env(policy: WorkerPolicy) -> Vec<(OsString, OsString)> {
    filter_env_pairs(std::env::vars_os(), policy)
}

fn filter_env_pairs<I>(vars: I, policy: WorkerPolicy) -> Vec<(OsString, OsString)>
where
    I: IntoIterator<Item = (OsString, OsString)>,
{
    let mut kept = Vec::new();
    for (key, value) in vars {
        if let Some(name) = key.to_str()
            && is_allowed_worker_env_key(name, policy)
        {
            kept.push((key, value));
        }
    }
    kept
}

#[cfg(windows)]
pub(crate) fn build_windows_env_block(vars: &[(OsString, OsString)]) -> Vec<u16> {
    let mut pairs: Vec<(&OsString, &OsString)> = vars.iter().map(|(k, v)| (k, v)).collect();
    pairs.sort_by(|(a, _), (b, _)| {
        let a_str = a.to_string_lossy().to_ascii_uppercase();
        let b_str = b.to_string_lossy().to_ascii_uppercase();
        a_str.cmp(&b_str)
    });
    let mut block = Vec::new();
    for (key, value) in pairs {
        block.extend(key.encode_wide());
        block.push(b'=' as u16);
        block.extend(value.encode_wide());
        block.push(0);
    }
    if block.is_empty() {
        block.push(0);
    }
    block.push(0);
    block
}

static SANDBOX_STATUS: OnceLock<SandboxStatus> = OnceLock::new();

pub fn apply_worker_sandbox() -> SandboxStatus {
    *SANDBOX_STATUS.get_or_init(platform::apply)
}

#[cfg(windows)]
mod platform {
    use super::SandboxStatus;

    pub(super) fn apply() -> SandboxStatus {
        SandboxStatus::Applied
    }
}

#[cfg(target_os = "linux")]
mod platform {
    use super::SandboxStatus;
    use std::io;

    const SECCOMP_RET_ERRNO: u32 = 0x0005_0000;
    const SECCOMP_RET_ALLOW: u32 = 0x7fff_0000;
    const BPF_LD: u16 = 0x00;
    const BPF_W: u16 = 0x00;
    const BPF_ABS: u16 = 0x20;
    const BPF_JMP: u16 = 0x05;
    const BPF_JEQ: u16 = 0x10;
    const BPF_JSET: u16 = 0x40;
    const BPF_K: u16 = 0x00;
    const BPF_RET: u16 = 0x06;
    const OFFSET_NR: u32 = 0;
    const OFFSET_ARCH: u32 = 4;
    const OFFSET_ARG0_LO: u32 = 16;

    #[cfg(target_arch = "x86_64")]
    const EXPECTED_AUDIT_ARCH: u32 = 0xc000_003e;
    #[cfg(target_arch = "aarch64")]
    const EXPECTED_AUDIT_ARCH: u32 = 0xc000_00b7;

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct SockFilter {
        code: u16,
        jt: u8,
        jf: u8,
        k: u32,
    }

    #[repr(C)]
    struct SockFprog {
        len: u16,
        filter: *const SockFilter,
    }

    const fn bpf_stmt(code: u16, k: u32) -> SockFilter {
        SockFilter {
            code,
            jt: 0,
            jf: 0,
            k,
        }
    }

    const fn bpf_jump(code: u16, k: u32, jt: u8, jf: u8) -> SockFilter {
        SockFilter { code, jt, jf, k }
    }

    fn disable_core_and_dumpable() {
        let limit = libc::rlimit {
            rlim_cur: 0,
            rlim_max: 0,
        };
        unsafe {
            libc::setrlimit(libc::RLIMIT_CORE, &limit);
            libc::prctl(libc::PR_SET_DUMPABLE, 0, 0, 0, 0);
        }
    }

    #[cfg(any(target_arch = "x86_64", target_arch = "aarch64"))]
    fn denied_syscalls() -> &'static [u32] {
        #[cfg(target_arch = "x86_64")]
        {
            &[
                libc::SYS_socket as u32,
                libc::SYS_socketpair as u32,
                libc::SYS_connect as u32,
                libc::SYS_bind as u32,
                libc::SYS_listen as u32,
                libc::SYS_accept as u32,
                libc::SYS_accept4 as u32,
                libc::SYS_sendto as u32,
                libc::SYS_sendmsg as u32,
                libc::SYS_sendmmsg as u32,
                libc::SYS_execve as u32,
                libc::SYS_execveat as u32,
                libc::SYS_fork as u32,
                libc::SYS_vfork as u32,
                libc::SYS_ptrace as u32,
                libc::SYS_process_vm_readv as u32,
                libc::SYS_process_vm_writev as u32,
                libc::SYS_memfd_create as u32,
                libc::SYS_mount as u32,
                libc::SYS_umount2 as u32,
                libc::SYS_chroot as u32,
                libc::SYS_pivot_root as u32,
                libc::SYS_bpf as u32,
                libc::SYS_userfaultfd as u32,
            ]
        }
        #[cfg(target_arch = "aarch64")]
        {
            &[
                libc::SYS_socket as u32,
                libc::SYS_socketpair as u32,
                libc::SYS_connect as u32,
                libc::SYS_bind as u32,
                libc::SYS_listen as u32,
                libc::SYS_accept as u32,
                libc::SYS_accept4 as u32,
                libc::SYS_sendto as u32,
                libc::SYS_sendmsg as u32,
                libc::SYS_sendmmsg as u32,
                libc::SYS_execve as u32,
                libc::SYS_execveat as u32,
                libc::SYS_ptrace as u32,
                libc::SYS_process_vm_readv as u32,
                libc::SYS_process_vm_writev as u32,
                libc::SYS_memfd_create as u32,
                libc::SYS_mount as u32,
                libc::SYS_umount2 as u32,
                libc::SYS_chroot as u32,
                libc::SYS_pivot_root as u32,
                libc::SYS_bpf as u32,
                libc::SYS_userfaultfd as u32,
            ]
        }
    }

    #[cfg(any(target_arch = "x86_64", target_arch = "aarch64"))]
    fn build_seccomp_filter() -> Vec<SockFilter> {
        let denied = denied_syscalls();
        let ret_eperm = SECCOMP_RET_ERRNO | (libc::EPERM as u32);
        let ret_enosys = SECCOMP_RET_ERRNO | (libc::ENOSYS as u32);
        let mut ops = Vec::with_capacity(denied.len() * 2 + 12);
        ops.push(bpf_stmt(BPF_LD | BPF_W | BPF_ABS, OFFSET_ARCH));
        ops.push(bpf_jump(
            BPF_JMP | BPF_JEQ | BPF_K,
            EXPECTED_AUDIT_ARCH,
            1,
            0,
        ));
        ops.push(bpf_stmt(BPF_RET | BPF_K, ret_eperm));
        ops.push(bpf_stmt(BPF_LD | BPF_W | BPF_ABS, OFFSET_NR));
        ops.push(bpf_jump(
            BPF_JMP | BPF_JEQ | BPF_K,
            libc::SYS_clone3 as u32,
            0,
            1,
        ));
        ops.push(bpf_stmt(BPF_RET | BPF_K, ret_enosys));
        ops.push(bpf_jump(
            BPF_JMP | BPF_JEQ | BPF_K,
            libc::SYS_clone as u32,
            0,
            4,
        ));
        ops.push(bpf_stmt(BPF_LD | BPF_W | BPF_ABS, OFFSET_ARG0_LO));
        ops.push(bpf_jump(
            BPF_JMP | BPF_JSET | BPF_K,
            libc::CLONE_THREAD as u32,
            1,
            0,
        ));
        ops.push(bpf_stmt(BPF_RET | BPF_K, ret_eperm));
        ops.push(bpf_stmt(BPF_RET | BPF_K, SECCOMP_RET_ALLOW));
        for &nr in denied {
            ops.push(bpf_jump(BPF_JMP | BPF_JEQ | BPF_K, nr, 0, 1));
            ops.push(bpf_stmt(BPF_RET | BPF_K, ret_eperm));
        }
        ops.push(bpf_stmt(BPF_RET | BPF_K, SECCOMP_RET_ALLOW));
        ops
    }

    #[cfg(any(target_arch = "x86_64", target_arch = "aarch64"))]
    pub(super) fn apply() -> SandboxStatus {
        disable_core_and_dumpable();
        if unsafe { libc::prctl(libc::PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0) } != 0 {
            return SandboxStatus::Degraded(io::Error::last_os_error().raw_os_error().unwrap_or(1));
        }
        let filter = build_seccomp_filter();
        let prog = SockFprog {
            len: filter.len() as u16,
            filter: filter.as_ptr(),
        };
        let rc = unsafe {
            libc::prctl(
                libc::PR_SET_SECCOMP,
                libc::SECCOMP_MODE_FILTER,
                &prog as *const SockFprog,
            )
        };
        if rc == 0 {
            SandboxStatus::Applied
        } else {
            SandboxStatus::Degraded(io::Error::last_os_error().raw_os_error().unwrap_or(1))
        }
    }

    #[cfg(not(any(target_arch = "x86_64", target_arch = "aarch64")))]
    pub(super) fn apply() -> SandboxStatus {
        disable_core_and_dumpable();
        let _ = unsafe { libc::prctl(libc::PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0) };
        SandboxStatus::Degraded(libc::ENOSYS)
    }
}

#[cfg(target_os = "macos")]
mod platform {
    use super::SandboxStatus;
    use std::ffi::{c_char, c_int};

    const WORKER_SEATBELT_PROFILE: &[u8] = b"(version 1)\n\
(allow default)\n\
(deny network-inbound (remote ip))\n\
(deny network-outbound (remote ip))\n\
(deny network-bind (local ip))\n\
(deny process-exec*)\n\
(deny process-fork)\n\0";

    unsafe extern "C" {
        fn sandbox_init(profile: *const c_char, flags: u64, errorbuf: *mut *mut c_char) -> c_int;
        fn sandbox_free_error(errorbuf: *mut c_char);
    }

    pub(super) fn apply() -> SandboxStatus {
        let limit = libc::rlimit {
            rlim_cur: 0,
            rlim_max: 0,
        };
        unsafe {
            libc::setrlimit(libc::RLIMIT_CORE, &limit);
        }
        let mut errorbuf: *mut c_char = std::ptr::null_mut();
        let rc = unsafe { sandbox_init(WORKER_SEATBELT_PROFILE.as_ptr().cast(), 0, &mut errorbuf) };
        if !errorbuf.is_null() {
            unsafe {
                sandbox_free_error(errorbuf);
            }
        }
        if rc == 0 {
            SandboxStatus::Applied
        } else {
            SandboxStatus::Degraded(rc)
        }
    }
}

#[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
mod platform {
    use super::SandboxStatus;

    pub(super) fn apply() -> SandboxStatus {
        SandboxStatus::Degraded(0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strict_worker_env_strips_secrets_and_path() {
        let sample = vec![
            (
                OsString::from("OPENAI_API_KEY"),
                OsString::from("sk-secret"),
            ),
            (
                OsString::from("AWS_SECRET_ACCESS_KEY"),
                OsString::from("aws"),
            ),
            (OsString::from("GITHUB_TOKEN"), OsString::from("ghp_123")),
            (OsString::from("PATH"), OsString::from("/usr/bin")),
            (
                OsString::from("MDSPDF_TEST_WORKER_PANIC"),
                OsString::from("1"),
            ),
            #[cfg(windows)]
            (OsString::from("SystemRoot"), OsString::from("C:\\Windows")),
            #[cfg(not(windows))]
            (OsString::from("LANG"), OsString::from("C.UTF-8")),
        ];
        let strict = filter_env_pairs(sample.clone(), WorkerPolicy::strict());
        assert_eq!(strict.len(), 1);
        let with_test = filter_env_pairs(sample, WorkerPolicy::with_test_env());
        assert_eq!(with_test.len(), 2);
        assert!(
            with_test
                .iter()
                .any(|(k, _)| k == "MDSPDF_TEST_WORKER_PANIC")
        );
    }

    #[cfg(windows)]
    #[test]
    fn windows_env_block_is_sorted_and_double_nul_terminated() {
        let vars = vec![
            (OsString::from("TEMP"), OsString::from("C:\\Temp")),
            (OsString::from("LOCALAPPDATA"), OsString::from("C:\\Local")),
        ];
        let block = build_windows_env_block(&vars);
        assert!(block.ends_with(&[0, 0]));
        let text = String::from_utf16_lossy(&block[..block.len() - 2]);
        let entries: Vec<&str> = text.split('\0').collect();
        assert_eq!(entries, vec!["LOCALAPPDATA=C:\\Local", "TEMP=C:\\Temp"]);
    }
}
