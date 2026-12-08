//! Listening TCP ports per process, read with proc_pidfdinfo (no `lsof`).
//!
//! `struct socket_fdinfo` is not in the libc crate, so it is read as bytes at the
//! documented offsets from <sys/proc_info.h>. The total size (792) is checked so a
//! layout change shows up as "no ports" instead of wrong data.

use serde::Serialize;

#[derive(Debug, Clone, Serialize, PartialEq, Eq, Hash)]
pub struct Listen {
    pub pid: i32,
    pub port: u16,
    /// "0.0.0.0", "127.0.0.1", "::", "::1"…
    pub addr: String,
    /// True when reachable from other machines (not bound to loopback only).
    pub public: bool,
}

const SOCKET_FDINFO_SIZE: usize = 792;
const PROC_PIDFDSOCKETINFO: i32 = 3;
const SOCKINFO_TCP: i32 = 2;
const TSI_S_LISTEN: i32 = 1;
// Offsets inside socket_fdinfo (proc_fileinfo is 24 bytes, then socket_info).
const OFF_KIND: usize = 24 + 232;
const OFF_PROTO: usize = 24 + 240;
// Inside tcp_sockinfo (starts with in_sockinfo, 80 bytes).
const OFF_LPORT: usize = 4;
const OFF_VFLAG: usize = 24;
const OFF_LADDR: usize = 48;
const OFF_TCP_STATE: usize = 80;

/// All listening TCP sockets of one process.
pub fn listening(pid: i32) -> Vec<Listen> {
    let mut out = Vec::new();
    for fd in socket_fds(pid) {
        let mut buf = [0u8; SOCKET_FDINFO_SIZE];
        // SAFETY: the buffer is exactly sizeof(struct socket_fdinfo).
        let n = unsafe { libc::proc_pidfdinfo(pid, fd, PROC_PIDFDSOCKETINFO, buf.as_mut_ptr().cast(), buf.len() as i32) };
        if n as usize != SOCKET_FDINFO_SIZE || i32_at(&buf, OFF_KIND) != SOCKINFO_TCP {
            continue;
        }
        let tcp = &buf[OFF_PROTO..];
        if i32_at(tcp, OFF_TCP_STATE) != TSI_S_LISTEN {
            continue;
        }
        let raw = i32_at(tcp, OFF_LPORT) as u32 as u16;
        let port = u16::from_be(raw);
        let laddr = &tcp[OFF_LADDR..OFF_LADDR + 16];
        let (addr, public) = if tcp[OFF_VFLAG] & 0x1 != 0 {
            let a = std::net::Ipv4Addr::new(laddr[12], laddr[13], laddr[14], laddr[15]);
            (a.to_string(), !a.is_loopback())
        } else {
            let a = std::net::Ipv6Addr::from(<[u8; 16]>::try_from(laddr).unwrap());
            (a.to_string(), !a.is_loopback())
        };
        let l = Listen { pid, port, addr, public };
        if !out.contains(&l) {
            out.push(l);
        }
    }
    out
}

fn socket_fds(pid: i32) -> Vec<i32> {
    let size = std::mem::size_of::<libc::proc_fdinfo>();
    // SAFETY: size query, then fill a buffer of proc_fdinfo records.
    unsafe {
        let bytes = libc::proc_pidinfo(pid, libc::PROC_PIDLISTFDS, 0, std::ptr::null_mut(), 0);
        if bytes <= 0 {
            return Vec::new();
        }
        let mut fds: Vec<libc::proc_fdinfo> = vec![std::mem::zeroed(); bytes as usize / size + 16];
        let got = libc::proc_pidinfo(pid, libc::PROC_PIDLISTFDS, 0, fds.as_mut_ptr().cast(), (fds.len() * size) as i32);
        if got <= 0 {
            return Vec::new();
        }
        fds.truncate(got as usize / size);
        fds.into_iter().filter(|f| f.proc_fdtype as i32 == libc::PROX_FDTYPE_SOCKET).map(|f| f.proc_fd).collect()
    }
}

fn i32_at(b: &[u8], off: usize) -> i32 {
    i32::from_ne_bytes(b[off..off + 4].try_into().unwrap())
}
