//! Whole-machine numbers: cores, memory, swap, disk and network totals.
//! All read from the kernel directly (sysctl, host_statistics64, statfs, getifaddrs).

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Machine {
    pub model: String,
    pub chip: String,
    pub cores: u32,
    /// Performance cores (perflevel0) and efficiency cores (perflevel1), when reported.
    pub p_cores: u32,
    pub e_cores: u32,
    pub mem_total: u64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Memory {
    pub total: u64,
    /// What Activity Monitor calls "Memory Used": app + wired + compressed.
    pub used: u64,
    pub app: u64,
    pub wired: u64,
    pub compressed: u64,
    pub cached: u64,
    pub swap_used: u64,
    pub swap_total: u64,
    /// 0 = normal, 1 = warning, 2 = critical (see `pressure_level`).
    pub pressure: u8,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Disk {
    pub mount: String,
    pub total: u64,
    pub used: u64,
    pub free: u64,
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize)]
pub struct NetCounters {
    pub rx: u64,
    pub tx: u64,
}

pub fn machine() -> Machine {
    let cores = sysctl_u32("hw.logicalcpu").unwrap_or(1);
    Machine {
        model: sysctl_string("hw.model").unwrap_or_default(),
        chip: sysctl_string("machdep.cpu.brand_string").unwrap_or_default(),
        cores,
        p_cores: sysctl_u32("hw.perflevel0.logicalcpu").unwrap_or(cores),
        e_cores: sysctl_u32("hw.perflevel1.logicalcpu").unwrap_or(0),
        mem_total: sysctl_u64("hw.memsize").unwrap_or(0),
    }
}

pub fn memory() -> Memory {
    let total = sysctl_u64("hw.memsize").unwrap_or(0);
    let page = sysctl_u64("hw.pagesize").unwrap_or(16384);
    let mut m = Memory { total, ..Default::default() };

    let mut stats: libc::vm_statistics64 = unsafe { std::mem::zeroed() };
    let mut count = (std::mem::size_of::<libc::vm_statistics64>() / std::mem::size_of::<libc::integer_t>()) as u32;
    // SAFETY: host_statistics64 fills the struct; count is in integer_t units.
    let kr = unsafe {
        #[allow(deprecated)]
        let host = libc::mach_host_self();
        libc::host_statistics64(host, libc::HOST_VM_INFO64, (&mut stats as *mut libc::vm_statistics64).cast(), &mut count)
    };
    if kr == 0 {
        let internal = stats.internal_page_count as u64;
        let purgeable = stats.purgeable_count as u64;
        m.app = internal.saturating_sub(purgeable) * page;
        m.wired = stats.wire_count as u64 * page;
        m.compressed = stats.compressor_page_count as u64 * page;
        m.cached = (stats.external_page_count as u64 + purgeable) * page;
        m.used = m.app + m.wired + m.compressed;
    }

    let mut swap: libc::xsw_usage = unsafe { std::mem::zeroed() };
    if sysctl_raw("vm.swapusage", &mut swap) {
        m.swap_used = swap.xsu_used;
        m.swap_total = swap.xsu_total;
    }
    m.pressure = pressure_level(sysctl_u32("kern.memorystatus_vm_pressure_level").unwrap_or(1));
    m
}

/// The kernel's pressure level (`kern.memorystatus_vm_pressure_level`: 1 normal, 2 warning,
/// 4 critical) as 0, 1 or 2. It is the level `memory_pressure` reports and the one macOS
/// uses to ask apps to free memory. The snapshot, the history and the session recordings
/// all read it from the same sample, so they always agree on what "under pressure" means.
pub fn pressure_level(raw: u32) -> u8 {
    match raw {
        4 => 2,
        2 => 1,
        _ => 0,
    }
}

/// The volume holding user data. On modern macOS that is the Data volume, not `/`.
pub fn disk() -> Disk {
    for mount in ["/System/Volumes/Data", "/"] {
        let c = std::ffi::CString::new(mount).unwrap();
        let mut st: libc::statfs = unsafe { std::mem::zeroed() };
        // SAFETY: valid C string and out struct.
        if unsafe { libc::statfs(c.as_ptr(), &mut st) } == 0 {
            let bs = st.f_bsize as u64;
            let total = st.f_blocks * bs;
            // f_bavail = space usable by a normal user; matches Finder's "available".
            let free = st.f_bavail * bs;
            return Disk { mount: mount.into(), total, used: total.saturating_sub(free), free };
        }
    }
    Disk::default()
}

/// Host CPU counters (ticks spent busy and in total, over all cores). Unlike summing
/// processes, this includes processes macOS hides from a normal user.
#[derive(Debug, Clone, Copy, Default)]
pub struct CpuTicks {
    pub busy: u64,
    pub total: u64,
}

pub fn cpu_ticks() -> Option<CpuTicks> {
    let mut info: libc::host_cpu_load_info = unsafe { std::mem::zeroed() };
    let mut count = (std::mem::size_of::<libc::host_cpu_load_info>() / std::mem::size_of::<libc::integer_t>()) as libc::mach_msg_type_number_t;
    // SAFETY: host_statistics fills exactly `count` integers of host_cpu_load_info.
    #[allow(deprecated)]
    let r = unsafe {
        libc::host_statistics(libc::mach_host_self(), libc::HOST_CPU_LOAD_INFO, (&mut info as *mut libc::host_cpu_load_info).cast(), &mut count)
    };
    if r != 0 {
        return None;
    }
    let t = info.cpu_ticks.map(|x| x as u64);
    // user, system, idle, nice
    let busy = t[libc::CPU_STATE_USER as usize] + t[libc::CPU_STATE_SYSTEM as usize] + t[libc::CPU_STATE_NICE as usize];
    Some(CpuTicks { busy, total: busy + t[libc::CPU_STATE_IDLE as usize] })
}

/// Sum of bytes in and out over physical interfaces (loopback and tunnels excluded).
pub fn net_counters() -> NetCounters {
    let mut out = NetCounters::default();
    let mut ifap: *mut libc::ifaddrs = std::ptr::null_mut();
    // SAFETY: getifaddrs allocates a list that we free below.
    unsafe {
        if libc::getifaddrs(&mut ifap) != 0 {
            return out;
        }
        let mut cur = ifap;
        while !cur.is_null() {
            let ifa = &*cur;
            if !ifa.ifa_addr.is_null() && (*ifa.ifa_addr).sa_family as i32 == libc::AF_LINK && !ifa.ifa_data.is_null() {
                let name = std::ffi::CStr::from_ptr(ifa.ifa_name).to_string_lossy();
                let skip = ["lo", "utun", "awdl", "llw", "gif", "stf", "anpi", "ap", "bridge"];
                if !skip.iter().any(|s| name.starts_with(s)) {
                    let d = &*(ifa.ifa_data as *const libc::if_data);
                    out.rx += d.ifi_ibytes as u64;
                    out.tx += d.ifi_obytes as u64;
                }
            }
            cur = ifa.ifa_next;
        }
        libc::freeifaddrs(ifap);
    }
    out
}

fn sysctl_raw<T>(name: &str, out: &mut T) -> bool {
    let c = std::ffi::CString::new(name).unwrap();
    let mut size = std::mem::size_of::<T>();
    // SAFETY: out is a properly sized buffer for T.
    unsafe { libc::sysctlbyname(c.as_ptr(), (out as *mut T).cast(), &mut size, std::ptr::null_mut(), 0) == 0 }
}

fn sysctl_u32(name: &str) -> Option<u32> {
    let mut v: u32 = 0;
    sysctl_raw(name, &mut v).then_some(v)
}

fn sysctl_u64(name: &str) -> Option<u64> {
    let mut v: u64 = 0;
    sysctl_raw(name, &mut v).then_some(v)
}

fn sysctl_string(name: &str) -> Option<String> {
    let c = std::ffi::CString::new(name).ok()?;
    let mut size: libc::size_t = 0;
    // SAFETY: size query, then read.
    unsafe {
        if libc::sysctlbyname(c.as_ptr(), std::ptr::null_mut(), &mut size, std::ptr::null_mut(), 0) != 0 || size == 0 {
            return None;
        }
        let mut buf = vec![0u8; size];
        if libc::sysctlbyname(c.as_ptr(), buf.as_mut_ptr().cast(), &mut size, std::ptr::null_mut(), 0) != 0 {
            return None;
        }
        let end = buf.iter().position(|&b| b == 0).unwrap_or(buf.len());
        Some(String::from_utf8_lossy(&buf[..end]).into_owned())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pressure_levels_follow_the_kernel() {
        assert_eq!(pressure_level(1), 0, "normal");
        assert_eq!(pressure_level(2), 1, "warning");
        assert_eq!(pressure_level(4), 2, "critical");
        assert_eq!(pressure_level(0), 0, "unknown counts as normal");
    }

    #[test]
    fn the_snapshot_reads_the_same_level_as_memory_pressure() {
        let raw = sysctl_u32("kern.memorystatus_vm_pressure_level").expect("macOS reports a pressure level");
        assert!([1, 2, 4].contains(&raw), "{raw}");
        // Read twice around the snapshot: it can change in between, but rarely.
        let m = memory();
        let after = pressure_level(sysctl_u32("kern.memorystatus_vm_pressure_level").unwrap());
        assert!(m.pressure == pressure_level(raw) || m.pressure == after);
    }
}
