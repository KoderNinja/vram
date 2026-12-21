//! macOS FFI: host_statistics64 and sysctlbyname. Read-only.
#![allow(deprecated)] // libc marks mach_host_self deprecated in favour of the mach2 crate

use crate::model::{RawMacStats, SwapUsage};
use std::ffi::CString;
use std::time::{SystemTime, UNIX_EPOCH};
use vram_types::PlatformError;

fn sysctl_raw<T: Copy>(name: &str) -> Option<T> {
    let c = CString::new(name).ok()?;
    let mut v = std::mem::MaybeUninit::<T>::zeroed();
    let mut len = std::mem::size_of::<T>();
    // SAFETY: `v` is a buffer of `len` bytes; the kernel writes at most `len`.
    let rc = unsafe {
        libc::sysctlbyname(
            c.as_ptr(),
            v.as_mut_ptr().cast(),
            &mut len,
            std::ptr::null_mut(),
            0,
        )
    };
    if rc != 0 || len != std::mem::size_of::<T>() {
        return None;
    }
    // SAFETY: the kernel filled exactly size_of::<T>() bytes of a POD type.
    Some(unsafe { v.assume_init() })
}

pub fn sysctl_string(name: &str) -> Option<String> {
    let c = CString::new(name).ok()?;
    let mut len = 0usize;
    // SAFETY: size query with a null buffer.
    if unsafe {
        libc::sysctlbyname(
            c.as_ptr(),
            std::ptr::null_mut(),
            &mut len,
            std::ptr::null_mut(),
            0,
        )
    } != 0
        || len == 0
    {
        return None;
    }
    let mut buf = vec![0u8; len];
    // SAFETY: `buf` has `len` bytes.
    if unsafe {
        libc::sysctlbyname(
            c.as_ptr(),
            buf.as_mut_ptr().cast(),
            &mut len,
            std::ptr::null_mut(),
            0,
        )
    } != 0
    {
        return None;
    }
    buf.truncate(len);
    while buf.last() == Some(&0) {
        buf.pop();
    }
    String::from_utf8(buf).ok().map(|s| s.trim().to_string())
}

pub fn page_size() -> u64 {
    sysctl_raw::<i64>("hw.pagesize")
        .map(|v| v as u64)
        .or_else(|| sysctl_raw::<i32>("hw.pagesize").map(|v| v as u64))
        .filter(|&v| v > 0)
        // SAFETY: vm_page_size is a read-only kernel-exported global.
        .unwrap_or(unsafe { libc::vm_page_size } as u64)
}

pub fn is_root() -> bool {
    // SAFETY: no preconditions.
    unsafe { libc::geteuid() == 0 }
}

pub fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

pub fn read_raw() -> Result<RawMacStats, PlatformError> {
    let memsize = sysctl_raw::<u64>("hw.memsize").ok_or_else(|| PlatformError::Parse {
        what: "sysctl hw.memsize".into(),
        detail: "sysctl failed".into(),
    })?;

    let mut vm = std::mem::MaybeUninit::<libc::vm_statistics64>::zeroed();
    let mut count = libc::HOST_VM_INFO64_COUNT;
    // SAFETY: `vm` holds HOST_VM_INFO64_COUNT integers; the kernel writes at most `count`
    // and updates `count`. Fields beyond what an older kernel returns stay zeroed.
    let kr = unsafe {
        libc::host_statistics64(
            libc::mach_host_self(),
            libc::HOST_VM_INFO64,
            vm.as_mut_ptr().cast(),
            &mut count,
        )
    };
    if kr != libc::KERN_SUCCESS {
        return Err(PlatformError::Parse {
            what: "host_statistics64".into(),
            detail: format!("kern_return_t {kr}"),
        });
    }
    // SAFETY: zero-initialised POD, partially or fully written by the kernel.
    let vm = unsafe { vm.assume_init() };

    let swap = sysctl_raw::<libc::xsw_usage>("vm.swapusage").map(|x| SwapUsage {
        total: x.xsu_total,
        avail: x.xsu_avail,
        used: x.xsu_used,
        encrypted: x.xsu_encrypted != 0,
    });
    let pressure_level = sysctl_raw::<i32>("kern.memorystatus_vm_pressure_level");

    Ok(RawMacStats {
        memsize,
        page_size: page_size(),
        free_count: vm.free_count as u64,
        active_count: vm.active_count as u64,
        inactive_count: vm.inactive_count as u64,
        wire_count: vm.wire_count as u64,
        speculative_count: vm.speculative_count as u64,
        purgeable_count: vm.purgeable_count as u64,
        external_page_count: vm.external_page_count as u64,
        internal_page_count: vm.internal_page_count as u64,
        compressor_page_count: vm.compressor_page_count as u64,
        total_uncompressed_pages_in_compressor: vm.total_uncompressed_pages_in_compressor,
        faults: vm.faults,
        pageins: vm.pageins,
        pageouts: vm.pageouts,
        swapins: vm.swapins,
        swapouts: vm.swapouts,
        swap,
        pressure_level,
    })
}
