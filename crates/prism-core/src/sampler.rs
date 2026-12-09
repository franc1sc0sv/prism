//! Process sampling straight from the kernel (libproc), without spawning `ps` or `top`.
//!
//! One pass costs a few system calls per process. Command lines are read lazily
//! and cached per (pid, start time), because they rarely change and are the most
//! expensive part.

use std::collections::HashMap;
use std::ffi::CStr;
use std::time::Instant;

use serde::Serialize;

/// Raw facts about one process at one instant.
#[derive(Debug, Clone, Serialize)]
pub struct ProcInfo {
    pub pid: i32,
    pub ppid: i32,
    pub uid: u32,
    pub name: String,
    pub path: String,
    /// Start time in seconds since the epoch; together with pid it identifies a process.
    pub start: u64,
    /// Total CPU time used so far, in nanoseconds.
    #[serde(skip)]
    pub cpu_ns: u64,
    /// Memory as Activity Monitor reports it (phys_footprint), in bytes.
    pub mem: u64,
    /// The part of it in RAM right now; the rest is compressed or swapped out.
    #[serde(skip)]
    pub resident: u64,
    /// Cores in use since the previous sample (1.0 = one full core).
    pub cores: f64,
    /// False when macOS hides this process's usage from a normal user.
    pub readable: bool,
}

/// CPU counters of a process at the previous sample.
#[derive(Clone, Copy)]
struct Prev {
    own: u64,
    /// CPU of its children that have exited and been reaped (macOS keeps it in the parent).
    child: u64,
    ppid: i32,
}

pub struct Sampler {
    timebase: (u32, u32),
    prev: HashMap<(i32, u64), Prev>,
    /// Per parent pid: CPU of exited children that was already counted while they ran.
    /// Taken off the parent's reaped-children counter so nothing is counted twice.
    counted: HashMap<i32, u64>,
    prev_at: Option<Instant>,
    args_cache: HashMap<(i32, u64), Option<String>>,
}

impl Default for Sampler {
    fn default() -> Self {
        Self::new()
    }
}

impl Sampler {
    pub fn new() -> Self {
        let mut tb = libc::mach_timebase_info { numer: 1, denom: 1 };
        // SAFETY: plain out-parameter call.
        unsafe { libc::mach_timebase_info(&mut tb) };
        Self { timebase: (tb.numer, tb.denom), prev: HashMap::new(), counted: HashMap::new(), prev_at: None, args_cache: HashMap::new() }
    }

    /// Take one snapshot of every process. `cores` is 0 on the first call.
    ///
    /// Short-lived work is not lost between samples: a process seen for the first time
    /// started after the previous sample, so all its CPU so far happened in this interval;
    /// and children that started and exited in between show up in their parent's
    /// reaped-children counter (a build's compiler runs count toward the build).
    pub fn sample(&mut self) -> Vec<ProcInfo> {
        let now = Instant::now();
        let elapsed_ns = self.prev_at.map(|t| now.duration_since(t).as_nanos() as f64);
        let mut out = Vec::with_capacity(1024);
        let mut next_prev = HashMap::with_capacity(self.prev.len().max(1024));
        let ns = |ticks: u64| ticks * self.timebase.0 as u64 / self.timebase.1 as u64;

        let mut rows = Vec::with_capacity(1024);
        for pid in list_pids() {
            let Some(bsd) = bsd_info(pid) else { continue };
            let (own, child, mem, resident, readable) = match rusage(pid) {
                Some(r) => (
                    ns(r.ri_user_time + r.ri_system_time),
                    ns(r.ri_child_user_time + r.ri_child_system_time),
                    r.ri_phys_footprint,
                    r.ri_resident_size,
                    true,
                ),
                None => (0, 0, 0, 0, false),
            };
            next_prev.insert((pid, bsd.start), Prev { own, child, ppid: bsd.ppid });
            rows.push((pid, bsd, own, child, mem, resident, readable));
        }
        // Processes gone since the last sample: what was counted for them moves to their parent.
        for (key, p) in &self.prev {
            if !next_prev.contains_key(key) {
                *self.counted.entry(p.ppid).or_default() += p.own + p.child;
            }
        }

        for (pid, bsd, own, child, mem, resident, readable) in rows {
            let key = (pid, bsd.start);
            let cpu = match (elapsed_ns, self.prev.get(&key)) {
                (Some(_), Some(before)) => {
                    let reaped = child.saturating_sub(before.child);
                    let already = self.counted.get(&pid).copied().unwrap_or(0).min(reaped);
                    if already > 0 {
                        *self.counted.get_mut(&pid).unwrap() -= already;
                    }
                    own.saturating_sub(before.own) + reaped - already
                }
                // New since the last sample: everything it used happened in this interval.
                (Some(_), None) => own + child,
                _ => 0,
            };
            let cores = match elapsed_ns {
                Some(dt) if dt > 0.0 => cpu as f64 / dt,
                _ => 0.0,
            };
            let cpu_ns = own;
            out.push(ProcInfo {
                pid,
                ppid: bsd.ppid,
                uid: bsd.uid,
                path: pid_path(pid).unwrap_or_default(),
                name: bsd.name,
                start: bsd.start,
                cpu_ns,
                mem,
                resident,
                cores,
                readable,
            });
        }
        self.args_cache.retain(|k, _| next_prev.contains_key(k));
        let live: std::collections::HashSet<i32> = next_prev.keys().map(|k| k.0).collect();
        self.counted.retain(|pid, left| *left > 0 && live.contains(pid));
        self.prev = next_prev;
        self.prev_at = Some(now);
        out
    }

    /// The command line of a process (cached). None if macOS does not allow reading it.
    pub fn args(&mut self, p: &ProcInfo) -> Option<&str> {
        self.args_cache.entry((p.pid, p.start)).or_insert_with(|| read_args(p.pid)).as_deref()
    }
}

fn list_pids() -> Vec<i32> {
    // SAFETY: a null buffer asks for the count; then we fill a sized buffer.
    unsafe {
        let n = libc::proc_listallpids(std::ptr::null_mut(), 0);
        if n <= 0 {
            return Vec::new();
        }
        let mut buf = vec![0i32; n as usize + 64];
        let bytes = (buf.len() * std::mem::size_of::<i32>()) as i32;
        let got = libc::proc_listallpids(buf.as_mut_ptr().cast(), bytes);
        buf.truncate(got.max(0) as usize);
        buf.retain(|&p| p > 0);
        buf
    }
}

struct Bsd {
    ppid: i32,
    uid: u32,
    name: String,
    start: u64,
}

fn bsd_info(pid: i32) -> Option<Bsd> {
    let mut info: libc::proc_bsdinfo = unsafe { std::mem::zeroed() };
    let size = std::mem::size_of::<libc::proc_bsdinfo>() as i32;
    // SAFETY: buffer is exactly one proc_bsdinfo.
    let r = unsafe { libc::proc_pidinfo(pid, libc::PROC_PIDTBSDINFO, 0, (&mut info as *mut libc::proc_bsdinfo).cast(), size) };
    if r != size {
        return None;
    }
    // pbi_name holds up to 32 chars; pbi_comm is the 16-char fallback.
    let name = cstr(&info.pbi_name).filter(|s| !s.is_empty()).or_else(|| cstr(&info.pbi_comm)).unwrap_or_default();
    Some(Bsd { ppid: info.pbi_ppid as i32, uid: info.pbi_uid, name, start: info.pbi_start_tvsec })
}

fn rusage(pid: i32) -> Option<libc::rusage_info_v4> {
    let mut ri: libc::rusage_info_v4 = unsafe { std::mem::zeroed() };
    // SAFETY: rusage_info_v4 matches RUSAGE_INFO_V4.
    let r = unsafe { libc::proc_pid_rusage(pid, libc::RUSAGE_INFO_V4, (&mut ri as *mut libc::rusage_info_v4).cast()) };
    (r == 0).then_some(ri)
}

fn pid_path(pid: i32) -> Option<String> {
    let mut buf = [0u8; libc::PROC_PIDPATHINFO_MAXSIZE as usize];
    // SAFETY: buffer has the documented maximum size.
    let n = unsafe { libc::proc_pidpath(pid, buf.as_mut_ptr().cast(), buf.len() as u32) };
    (n > 0).then(|| String::from_utf8_lossy(&buf[..n as usize]).into_owned())
}

/// Reads argv via sysctl KERN_PROCARGS2: [argc: i32][exec path\0][padding\0...][argv0\0argv1\0...].
fn read_args(pid: i32) -> Option<String> {
    let mut mib = [libc::CTL_KERN, libc::KERN_PROCARGS2, pid];
    let mut size: libc::size_t = 0;
    // SAFETY: size query, then read into a buffer of that size.
    unsafe {
        if libc::sysctl(mib.as_mut_ptr(), 3, std::ptr::null_mut(), &mut size, std::ptr::null_mut(), 0) != 0 {
            return None;
        }
        let mut buf = vec![0u8; size];
        if libc::sysctl(mib.as_mut_ptr(), 3, buf.as_mut_ptr().cast(), &mut size, std::ptr::null_mut(), 0) != 0 {
            return None;
        }
        buf.truncate(size);
        let argc = i32::from_ne_bytes(buf.get(..4)?.try_into().ok()?) as usize;
        let mut rest = &buf[4..];
        let skip = rest.iter().position(|&b| b == 0)?;
        rest = &rest[skip..];
        let start = rest.iter().position(|&b| b != 0)?;
        rest = &rest[start..];
        let args: Vec<String> =
            rest.split(|&b| b == 0).take(argc).map(|a| String::from_utf8_lossy(a).into_owned()).collect();
        Some(args.join(" "))
    }
}

fn cstr(bytes: &[libc::c_char]) -> Option<String> {
    let len = bytes.iter().position(|&c| c == 0)?;
    // SAFETY: we found the terminator within the slice.
    let s = unsafe { CStr::from_ptr(bytes[..=len].as_ptr()) };
    Some(s.to_string_lossy().into_owned())
}

/// Current working directory of a process (PROC_PIDVNODEPATHINFO).
pub fn cwd(pid: i32) -> Option<String> {
    let mut info: libc::proc_vnodepathinfo = unsafe { std::mem::zeroed() };
    let size = std::mem::size_of::<libc::proc_vnodepathinfo>() as i32;
    // SAFETY: buffer is exactly one proc_vnodepathinfo.
    let r = unsafe {
        libc::proc_pidinfo(pid, libc::PROC_PIDVNODEPATHINFO, 0, (&mut info as *mut libc::proc_vnodepathinfo).cast(), size)
    };
    if r != size {
        return None;
    }
    // vip_path is declared as [[c_char; 32]; 32]; it is one 1024-byte C string.
    let flat: &[libc::c_char] = info.pvi_cdir.vip_path.as_flattened();
    cstr(flat)
}
