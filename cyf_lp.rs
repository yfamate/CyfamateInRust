#[cfg(windows)]
use std::ffi::c_void;
#[cfg(windows)]
use std::time::{Duration, Instant, SystemTime};

#[cfg(windows)]
type Handle = *mut c_void;
#[cfg(windows)]
#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Luid {
    low: u32,
    high: i32,
}
#[cfg(windows)]
#[repr(C)]
#[derive(Clone, Copy, Default)]
struct TokenPrivileges {
    count: u32,
    luid: Luid,
    attr: u32,
}

#[cfg(windows)]
#[link(name = "kernel32")]
extern "system" {
    fn GetCurrentProcess() -> Handle;
    fn GetLargePageMinimum() -> usize;
    fn VirtualAlloc(addr: *mut c_void, size: usize, ty: u32, protect: u32) -> *mut c_void;
    fn VirtualFree(addr: *mut c_void, size: usize, ty: u32) -> i32;
    fn CloseHandle(h: Handle) -> i32;
    fn GetLastError() -> u32;
}
#[cfg(windows)]
#[link(name = "advapi32")]
extern "system" {
    fn OpenProcessToken(p: Handle, access: u32, tok: *mut Handle) -> i32;
    fn LookupPrivilegeValueA(sys: *const u8, name: *const u8, luid: *mut Luid) -> i32;
    fn AdjustTokenPrivileges(tok: Handle, disable_all: i32, new: *const TokenPrivileges, len: u32, prev: *mut TokenPrivileges, ret: *mut u32) -> i32;
}

#[cfg(windows)]
const MEM_COMMIT: u32 = 0x1000;
#[cfg(windows)]
const MEM_RESERVE: u32 = 0x2000;
#[cfg(windows)]
const MEM_LARGE_PAGES: u32 = 0x2000_0000;
#[cfg(windows)]
const MEM_RELEASE: u32 = 0x8000;
#[cfg(windows)]
const PAGE_READWRITE: u32 = 4;

#[cfg(windows)]
fn keeper_dir() -> Option<String> {
    let d = std::env::var("CYF_LPKEEP_DIR").unwrap_or_else(|_| "C:/cyf-lpkeep".into());
    if d.is_empty() || d == "0" { None } else { Some(d) }
}

#[cfg(windows)]
fn keeper_state(d: &str, tag: &str) -> Option<(i64, bool, Option<bool>)> {
    let f = format!("{d}/state.json");
    let fresh = std::fs::metadata(&f).ok()?.modified().ok().map_or(false, |w| SystemTime::now().duration_since(w).map_or(false, |a| a.as_secs() <= 15));
    let s = std::fs::read_to_string(&f).ok()?;
    let served = s.find("\"served\":").map(|i| s[i..].contains(tag) && !tag.is_empty());
    let i = s.find("\"held_mb\":")? + 10;
    let held: i64 = s[i..].trim_start().chars().take_while(|c| c.is_ascii_digit()).collect::<String>().parse().ok()?;
    Some((held, fresh, served))
}

#[cfg(windows)]
fn lend(bytes: usize) -> Option<String> {
    let d = keeper_dir()?;
    let (h0, fresh, _) = keeper_state(&d, "")?;
    let need = (((bytes + (2 << 20) - 1) >> 21) * 2) as i64;
    let mb = need + need / 8 + 2;
    if !fresh || h0 <= 0 || need <= 0 {
        return None;
    }
    static SEQ: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let tag = format!("lend_{}_{}_{}w", std::process::id(), mb, SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1);
    let f = format!("{d}/{tag}");
    std::fs::File::create(&f).ok()?;
    let want = (h0 - mb).max(0);
    let t0 = Instant::now();
    while t0.elapsed() < Duration::from_millis(1000) {
        if let Some((h1, _, sv)) = keeper_state(&d, &tag) {
            if sv == Some(true) || (sv.is_none() && h1 <= want) {
                break;
            }
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    Some(f)
}

pub static LP_BYTES: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
pub static LP_MISS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

pub fn alloc(bytes: usize) -> Option<*mut u8> { alloc_on(bytes, &[]) }

pub fn alloc_spread(bytes: usize) -> Option<*mut u8> {
    #[cfg(target_os = "linux")]
    {
        let ns = crate::pool::bind::plan_nodes();
        if ns.len() >= 2 {
            return alloc_on(bytes, &ns);
        }
    }
    alloc(bytes)
}

fn alloc_on(bytes: usize, nodes: &[usize]) -> Option<*mut u8> {
    use std::sync::atomic::Ordering::Relaxed;
    static NOLP: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    let nolp = || std::env::var_os("CYF_NOLP").is_some() || std::env::var("CYF_LARGE_PAGES").is_ok_and(|v| v.starts_with('0'));
    let r = if *NOLP.get_or_init(nolp) { None } else { alloc_lp(bytes, nodes) };
    if r.is_some() { LP_BYTES.fetch_add(bytes, Relaxed); } else { LP_MISS.fetch_add(bytes, Relaxed); }
    r
}

#[cfg(windows)]
fn alloc_lp(bytes: usize, _nodes: &[usize]) -> Option<*mut u8> {
    unsafe {
        let lps = GetLargePageMinimum();
        if lps == 0 {
            return None;
        }
        let size = (bytes + lps - 1) & !(lps - 1);
        let mut tok: Handle = std::ptr::null_mut();
        if OpenProcessToken(GetCurrentProcess(), 0x20 | 0x8, &mut tok) == 0 {
            return None;
        }
        let mut luid = Luid::default();
        if LookupPrivilegeValueA(std::ptr::null(), b"SeLockMemoryPrivilege\0".as_ptr(), &mut luid) == 0 {
            CloseHandle(tok);
            return None;
        }
        let tp = TokenPrivileges { count: 1, luid, attr: 2 };
        let mut prev = TokenPrivileges::default();
        let mut plen = 0u32;
        if AdjustTokenPrivileges(tok, 0, &tp, std::mem::size_of::<TokenPrivileges>() as u32, &mut prev, &mut plen) == 0 || GetLastError() != 0 {
            CloseHandle(tok);
            return None;
        }
        let lf = lend(size);
        let p = VirtualAlloc(std::ptr::null_mut(), size, MEM_RESERVE | MEM_COMMIT | MEM_LARGE_PAGES, PAGE_READWRITE);
        if let Some(f) = lf {
            let _ = std::fs::remove_file(f);
        }
        AdjustTokenPrivileges(tok, 0, &prev, 0, std::ptr::null_mut(), std::ptr::null_mut());
        CloseHandle(tok);
        if p.is_null() { None } else { Some(p as *mut u8) }
    }
}

#[cfg(windows)]
pub fn free(p: *mut u8) {
    unsafe {
        VirtualFree(p as *mut c_void, 0, MEM_RELEASE);
    }
}

#[cfg(not(any(windows, unix)))]
fn alloc_lp(_bytes: usize, _nodes: &[usize]) -> Option<*mut u8> {
    None
}

#[cfg(not(any(windows, unix)))]
pub fn free(_p: *mut u8) {}

#[cfg(unix)]
mod ux {
    use std::ffi::c_void;
    extern "C" {
        fn mmap(addr: *mut c_void, len: usize, prot: i32, flags: i32, fd: i32, off: i64) -> *mut c_void;
        fn munmap(addr: *mut c_void, len: usize) -> i32;
        fn madvise(addr: *mut c_void, len: usize, advice: i32) -> i32;
        #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
        fn syscall(n: i64, ...) -> i64;
    }
    const PROT_RW: i32 = 3;
    const MAP_PRIVATE: i32 = 0x02;
    const MAP_ANON: i32 = if cfg!(target_os = "macos") { 0x1000 } else { 0x20 };
    const MAP_HUGETLB: i32 = 0x40000;
    const MADV_HUGEPAGE: i32 = 14;
    const MADV_POPULATE_WRITE: i32 = 23;
    const HP: usize = 2 << 20;
    static SIZES: std::sync::Mutex<Vec<(usize, usize)>> = std::sync::Mutex::new(Vec::new());
    fn failed(p: *mut c_void) -> bool { p as isize == -1 || p.is_null() }
    fn spread(p: *mut c_void, size: usize, nodes: &[usize]) {
        #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
        if !nodes.is_empty() {
            let mut m = 0u64;
            for &n in nodes.iter().filter(|&&n| n < 64) {
                m |= 1 << n;
            }
            let r = unsafe { syscall(237, p, size, 3i64, &m as *const u64, 65u64, 0u64) };
        }
        let _ = (p, size, nodes);
    }
    pub fn alloc_lp(bytes: usize, nodes: &[usize]) -> Option<*mut u8> {
        let size = (bytes + HP - 1) & !(HP - 1);
        unsafe {
            let mut p = if cfg!(target_os = "linux") {
                mmap(std::ptr::null_mut(), size, PROT_RW, MAP_PRIVATE | MAP_ANON | MAP_HUGETLB, -1, 0)
            } else {
                std::ptr::null_mut()
            };
            if !failed(p) {
                spread(p, size, nodes);
            } else {
                let raw = mmap(std::ptr::null_mut(), size + HP, PROT_RW, MAP_PRIVATE | MAP_ANON, -1, 0);
                if failed(raw) {
                    return None;
                }
                let a = (raw as usize + HP - 1) & !(HP - 1);
                if a > raw as usize {
                    munmap(raw, a - raw as usize);
                }
                let tail = raw as usize + size + HP - (a + size);
                if tail > 0 {
                    munmap((a + size) as *mut c_void, tail);
                }
                p = a as *mut c_void;
                if cfg!(target_os = "linux") && madvise(p, size, MADV_HUGEPAGE) != 0 {
                    munmap(p, size);
                    return None;
                }
                spread(p, size, nodes);
                if cfg!(target_os = "linux") {
                    madvise(p, size, MADV_POPULATE_WRITE);
                }
            }
            SIZES.lock().unwrap().push((p as usize, size));
            Some(p as *mut u8)
        }
    }
    pub fn free(p: *mut u8) {
        let mut s = SIZES.lock().unwrap();
        if let Some(i) = s.iter().position(|&(a, _)| a == p as usize) {
            let (_, n) = s.swap_remove(i);
            unsafe { munmap(p as *mut c_void, n); }
        }
    }
}
#[cfg(unix)]
use ux::alloc_lp;
#[cfg(unix)]
pub use ux::free;
