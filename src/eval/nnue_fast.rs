use crate::bb::Bb;
use crate::nnue::*;
use crate::position::Position;
use crate::tables::attacks;
use crate::types::*;
use crate::simd::*;
use std::alloc::{alloc_zeroed, dealloc, Layout};
use std::ops::{Deref, DerefMut};

macro_rules! prof {
    ($i:expr, $e:expr) => {{
        let r = $e;
        r
    }};
}

#[cfg(any(windows, target_os = "linux", target_os = "macos"))]
fn fnv1a_128(data: &[u8]) -> u128 {
    let mut h: u128 = 0x6c62272e07bb0142_62b821756295c58d;
    let (chunks, rem) = data.as_chunks::<8>();
    for c in chunks {
        h ^= u64::from_le_bytes(*c) as u128;
        h = h.wrapping_mul(0x0000000001000000_000000000000013B);
    }
    for &b in rem {
        h ^= b as u128;
        h = h.wrapping_mul(0x0000000001000000_000000000000013B);
    }
    h
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Share {
    Private,
    Shared,
    Auto,
}
#[cfg(any(windows, target_os = "linux", target_os = "macos"))]
fn share_mode() -> Share {
    match std::env::var("CYF_SHARED_WEIGHTS") {
        Ok(v) if v == "1" || v.eq_ignore_ascii_case("true") => Share::Shared,
        Ok(v) if v == "0" || v.eq_ignore_ascii_case("false") => Share::Private,
        _ if cfg!(cyf_universal) => if cfg!(target_os = "macos") { Share::Shared } else { Share::Auto },
        _ => Share::Private,
    }
}
#[cfg(any(windows, target_os = "linux", target_os = "macos"))]
fn first_engine() -> bool {
    #[cfg(windows)]
    use win_shm::take_seat;
    #[cfg(not(windows))]
    use unix_shm::take_seat;
    static SEAT: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *SEAT.get_or_init(|| take_seat("cyfrs_seat"))
}

#[cfg(windows)]
pub mod win_shm {
    use super::fnv1a_128;
    use std::ffi::c_void;
    use std::sync::atomic::{AtomicU32, Ordering};

    #[derive(Clone, Copy)]
    pub struct ShmToken {
        pub map_handle: usize,
        pub base: *mut u8,
    }

    type Handle = *mut c_void;
    const INVALID_HANDLE_VALUE: Handle = -1isize as Handle;
    const PAGE_READWRITE: u32 = 0x04;
    const FILE_MAP_READ: u32 = 0x0004;
    const FILE_MAP_WRITE: u32 = 0x0002;
    const INFINITE: u32 = 0xFFFF_FFFF;
    const WAIT_OBJECT_0: u32 = 0;
    const WAIT_ABANDONED: u32 = 0x80;
    const ERROR_ALREADY_EXISTS: u32 = 183;
    const HEADER_SIZE: usize = 64;
    const MAGIC: u64 = 0x4359_4657_5348_4D31;

    #[repr(C)]
    struct Header {
        magic: u64,
        bytes: u64,
        hash_lo: u64,
        hash_hi: u64,
        ready: AtomicU32,
    }
    const _: () = assert!(std::mem::size_of::<Header>() <= HEADER_SIZE);

    #[link(name = "kernel32")]
    extern "system" {
        fn CreateFileMappingW(file: Handle, sa: *const c_void, prot: u32, hi: u32, lo: u32, name: *const u16) -> Handle;
        fn MapViewOfFile(mapping: Handle, access: u32, off_hi: u32, off_lo: u32, bytes: usize) -> *mut c_void;
        fn UnmapViewOfFile(base: *const c_void) -> i32;
        fn CreateMutexW(sa: *const c_void, initial_owner: i32, name: *const u16) -> Handle;
        fn WaitForSingleObject(h: Handle, ms: u32) -> u32;
        fn ReleaseMutex(h: Handle) -> i32;
        fn CloseHandle(h: Handle) -> i32;
        fn GetLastError() -> u32;
    }

    fn wide_z(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    pub fn take_seat(name: &str) -> bool {
        let name = wide_z(&format!("Local\\{name}"));
        unsafe {
            let h = CreateMutexW(std::ptr::null(), 0, name.as_ptr());
            let taken = GetLastError() == ERROR_ALREADY_EXISTS;
            if taken && !h.is_null() { CloseHandle(h); }
            !h.is_null() && !taken
        }
    }

    pub struct SharedView {
        pub map_handle: usize,
        pub base: *mut u8,
        pub data: *mut u8,
    }

    pub unsafe fn release(map_handle: usize, base: *mut u8) {
        if !base.is_null() {
            UnmapViewOfFile(base as *const c_void);
        }
        if map_handle != 0 {
            CloseHandle(map_handle as Handle);
        }
    }

    pub fn try_share(src: &[u8]) -> Option<SharedView> {
        if src.len() < (1 << 20) {
            return None;
        }
        let hash = fnv1a_128(src);
        let lo = hash as u64;
        let hi = (hash >> 64) as u64;
        let total = HEADER_SIZE.checked_add(src.len())?;
        let base_name = format!("Local\\cyfrs_w_{}_{:016x}{:016x}", src.len(), hi, lo);
        let mtx_name = wide_z(&format!("{base_name}_m"));
        let map_name = wide_z(&base_name);

        unsafe {
            let mtx = CreateMutexW(std::ptr::null(), 0, mtx_name.as_ptr());
            if mtx.is_null() {
                return None;
            }
            let wait = WaitForSingleObject(mtx, INFINITE);
            if wait != WAIT_OBJECT_0 && wait != WAIT_ABANDONED {
                CloseHandle(mtx);
                return None;
            }
            let res = (|| -> Option<SharedView> {
                let h = CreateFileMappingW(
                    INVALID_HANDLE_VALUE,
                    std::ptr::null(),
                    PAGE_READWRITE,
                    (total as u64 >> 32) as u32,
                    total as u32,
                    map_name.as_ptr(),
                );
                if h.is_null() {
                    return None;
                }
                let existed = GetLastError() == ERROR_ALREADY_EXISTS;
                let rw = MapViewOfFile(h, FILE_MAP_WRITE, 0, 0, total) as *mut u8;
                if rw.is_null() {
                    CloseHandle(h);
                    return None;
                }
                let hdr = &*(rw as *const Header);
                let ready = existed
                    && hdr.magic == MAGIC
                    && hdr.bytes == src.len() as u64
                    && hdr.hash_lo == lo
                    && hdr.hash_hi == hi
                    && hdr.ready.load(Ordering::Acquire) == 1;
                if ready {
                    let existing = std::slice::from_raw_parts(rw.add(HEADER_SIZE), src.len());
                    if existing != src {
                        UnmapViewOfFile(rw as *const c_void);
                        CloseHandle(h);
                        return None;
                    }
                } else {
                    std::ptr::copy_nonoverlapping(src.as_ptr(), rw.add(HEADER_SIZE), src.len());
                    let hdr_m = &mut *(rw as *mut Header);
                    hdr_m.magic = MAGIC;
                    hdr_m.bytes = src.len() as u64;
                    hdr_m.hash_lo = lo;
                    hdr_m.hash_hi = hi;
                    hdr_m.ready.store(1, Ordering::Release);
                }
                UnmapViewOfFile(rw as *const c_void);
                let ro = MapViewOfFile(h, FILE_MAP_READ, 0, 0, total) as *mut u8;
                if ro.is_null() {
                    CloseHandle(h);
                    return None;
                }
                Some(SharedView { map_handle: h as usize, base: ro, data: ro.add(HEADER_SIZE) })
            })();
            ReleaseMutex(mtx);
            CloseHandle(mtx);
            res
        }
    }
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
pub mod unix_shm {
    use super::fnv1a_128;
    use std::ffi::{c_int, c_void};
    use std::fs::{self, File, OpenOptions};
    use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
    use std::os::unix::io::AsRawFd;
    use std::path::{Path, PathBuf};

    #[cfg(target_os = "linux")]
    const DIR: &str = "/dev/shm";
    #[cfg(target_os = "macos")]
    const DIR: &str = "/tmp";
    #[cfg(target_os = "linux")]
    const O_NOFOLLOW: c_int = if cfg!(target_arch = "aarch64") { 0o100000 } else { 0o400000 };
    #[cfg(target_os = "macos")]
    const O_NOFOLLOW: c_int = 0x100;
    const LOCK_SH: c_int = 1;
    const LOCK_EX: c_int = 2;
    const LOCK_NB: c_int = 4;
    const PROT_READ: c_int = 1;
    const MAP_SHARED: c_int = 1;
    const MAP_FAILED: *mut c_void = -1isize as *mut c_void;
    const HEADER_SIZE: usize = 16384;
    const MAGIC: u64 = 0x4359_4657_5348_4D32;
    const MAX_RETRIES: usize = 64;

    extern "C" {
        fn flock(fd: c_int, op: c_int) -> c_int;
        fn getuid() -> u32;
        fn mmap(addr: *mut c_void, len: usize, prot: c_int, flags: c_int, fd: c_int, off: i64) -> *mut c_void;
        fn munmap(addr: *mut c_void, len: usize) -> c_int;
        #[cfg(target_os = "linux")]
        fn posix_fallocate(fd: c_int, offset: i64, len: i64) -> c_int;
        #[cfg(target_os = "linux")]
        fn madvise(addr: *mut c_void, len: usize, advice: c_int) -> c_int;
        #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
        fn syscall(num: i64, ...) -> i64;
    }

    pub fn take_seat(name: &str) -> bool {
        let path = format!("{DIR}/{name}_{}", unsafe { getuid() });
        let Ok(f) = OpenOptions::new().read(true).write(true).create(true).truncate(false).mode(0o600).custom_flags(O_NOFOLLOW).open(path) else { return false };
        let ok = unsafe { flock(f.as_raw_fd(), LOCK_EX | LOCK_NB) } == 0;
        if ok { std::mem::forget(f); }
        ok
    }

    fn current_numa_node() -> u32 {
        #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
        unsafe {
            let (mut cpu, mut node) = (0u32, 0u32);
            if syscall(309, &mut cpu as *mut u32, &mut node as *mut u32, std::ptr::null_mut::<c_void>()) == 0 {
                return node;
            }
        }
        0
    }

    pub struct ShmToken {
        total: usize,
        base: *mut u8,
        path: PathBuf,
        file: File,
    }

    pub struct SharedView {
        pub token: ShmToken,
        pub data: *mut u8,
    }

    impl ShmToken {
        pub fn path(&self) -> &Path { &self.path }
    }

    fn linked(file: &File, path: &Path) -> bool {
        match (file.metadata(), fs::symlink_metadata(path)) {
            (Ok(a), Ok(b)) => a.dev() == b.dev() && a.ino() == b.ino(),
            _ => false,
        }
    }

    fn remove_if_alone(file: &File, path: &Path) {
        if unsafe { flock(file.as_raw_fd(), LOCK_EX | LOCK_NB) } == 0 && linked(file, path) {
            let _ = fs::remove_file(path);
        }
    }

    pub unsafe fn release(tok: ShmToken) {
        munmap(tok.base as *mut c_void, tok.total);
        remove_if_alone(&tok.file, &tok.path);
    }

    #[cfg(target_os = "macos")]
    unsafe fn map_ro(fd: c_int, total: usize) -> Option<(*mut u8, usize)> {
        let p = mmap(std::ptr::null_mut(), total, PROT_READ, MAP_SHARED, fd, 0);
        (p != MAP_FAILED && !p.is_null()).then_some((p as *mut u8, total))
    }

    #[cfg(target_os = "linux")]
    unsafe fn map_ro(fd: c_int, total: usize) -> Option<(*mut u8, usize)> {
        const HUGE: usize = 2 << 20;
        const MAP_PRIVATE: c_int = 2;
        const MAP_FIXED: c_int = 0x10;
        const MAP_ANONYMOUS: c_int = 0x20;
        const MAP_NORESERVE: c_int = 0x4000;
        const MADV_COLLAPSE: c_int = 25;
        let len = total.next_multiple_of(HUGE);
        let r = mmap(std::ptr::null_mut(), len + HUGE, 0, MAP_PRIVATE | MAP_ANONYMOUS | MAP_NORESERVE, -1, 0);
        if r == MAP_FAILED || r.is_null() {
            return None;
        }
        let head = (r as usize).next_multiple_of(HUGE) - r as usize;
        let base = (r as *mut u8).add(head);
        if head != 0 {
            munmap(r, head);
        }
        munmap(base.add(len) as *mut c_void, HUGE - head);
        if mmap(base as *mut c_void, total, PROT_READ, MAP_SHARED | MAP_FIXED, fd, 0) == MAP_FAILED {
            munmap(base as *mut c_void, len);
            return None;
        }
        madvise(base as *mut c_void, total, MADV_COLLAPSE);
        Some((base, len))
    }

    fn header(len: usize, hash: u128) -> [u64; 4] { [MAGIC, len as u64, hash as u64, (hash >> 64) as u64] }

    fn fill(file: &File, src: &[u8], head: &[u64; 4]) -> bool {
        use std::os::unix::fs::FileExt;
        let total = (HEADER_SIZE + src.len()) as u64;
        if file.set_len(0).is_err() || file.set_len(total).is_err() {
            return false;
        }
        #[cfg(target_os = "linux")]
        if unsafe { posix_fallocate(file.as_raw_fd(), 0, total as i64) } != 0 {
            return false;
        }
        let raw: Vec<u8> = head.iter().flat_map(|v| v.to_ne_bytes()).collect();
        file.write_all_at(src, HEADER_SIZE as u64).is_ok() && file.write_all_at(&raw, 0).is_ok()
    }

    fn filled(file: &File, len: usize, head: &[u64; 4]) -> bool {
        use std::os::unix::fs::FileExt;
        let mut raw = [0u8; 32];
        file.metadata().is_ok_and(|m| m.len() == (HEADER_SIZE + len) as u64)
            && file.read_exact_at(&mut raw, 0).is_ok()
            && raw.chunks_exact(8).zip(head).all(|(b, h)| b == &h.to_ne_bytes()[..])
    }

    pub fn try_share(src: &[u8]) -> Option<SharedView> {
        if src.len() < (1 << 20) {
            return None;
        }
        let hash = fnv1a_128(src);
        let head = header(src.len(), hash);
        let total = HEADER_SIZE.checked_add(src.len())?;
        let path = PathBuf::from(format!("{}/cyfrs_w2_{}_{:032x}_n{}", DIR, src.len(), hash, current_numa_node()));
        for _ in 0..MAX_RETRIES {
            let file = OpenOptions::new().read(true).write(true).create(true).truncate(false).mode(0o600).custom_flags(O_NOFOLLOW).open(&path).ok()?;
            let fd = file.as_raw_fd();
            if unsafe { flock(fd, LOCK_EX | LOCK_NB) } == 0 {
                if !linked(&file, &path) {
                    continue;
                }
                if !filled(&file, src.len(), &head) && !fill(&file, src, &head) {
                    let _ = fs::remove_file(&path);
                    return None;
                }
            }
            if unsafe { flock(fd, LOCK_SH) } != 0 {
                return None;
            }
            if !linked(&file, &path) || !filled(&file, src.len(), &head) {
                continue;
            }
            let Some((base, total)) = (unsafe { map_ro(fd, total) }) else {
                remove_if_alone(&file, &path);
                return None;
            };
            let data = unsafe { base.add(HEADER_SIZE) };
            let token = ShmToken { total, base, path, file };
            if unsafe { std::slice::from_raw_parts(data, src.len()) } != src {
                unsafe { release(token) };
                return None;
            }
            return Some(SharedView { token, data });
        }
        None
    }
}

pub struct ABuf<T: Copy> {
    p: *mut T,
    n: usize,
    lay: Layout,
    pub lp: bool,
    #[cfg(windows)]
    shm: Option<win_shm::ShmToken>,
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    shm: Option<unix_shm::ShmToken>,
}
unsafe impl<T: Copy> Send for ABuf<T> {}
unsafe impl<T: Copy> Sync for ABuf<T> {}
impl<T: Copy> ABuf<T> {
    pub fn zeroed(n: usize) -> ABuf<T> {
        let bytes = (n * std::mem::size_of::<T>()).max(64);
        let lay = Layout::from_size_align(bytes, 64).unwrap();
        let p = unsafe { alloc_zeroed(lay) } as *mut T;
        assert!(!p.is_null(), "alloc {bytes} bytes");
        ABuf { p, n, lay, lp: false, #[cfg(any(windows, target_os = "linux", target_os = "macos"))] shm: None }
    }
    pub fn large(n: usize) -> ABuf<T> {
        let bytes = (n * std::mem::size_of::<T>()).max(64);
        match crate::lp::alloc(bytes) {
            Some(p) => ABuf { p: p as *mut T, n, lay: Layout::from_size_align(bytes, 64).unwrap(), lp: true, #[cfg(any(windows, target_os = "linux", target_os = "macos"))] shm: None },
            None => ABuf::zeroed(n),
        }
    }
    pub fn weight_buf(n: usize) -> ABuf<T> {
        #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
        match share_mode() {
            Share::Shared => return ABuf::zeroed(n),
            Share::Auto if !first_engine() => return ABuf::zeroed(n),
            _ => {}
        }
        ABuf::large(n)
    }
    #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
    fn share_loaded(&mut self) {
        match share_mode() {
            Share::Shared => { self.try_share(); }
            Share::Auto if !self.lp => { self.try_share(); }
            _ => {}
        }
    }
    #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
    pub fn try_share(&mut self) -> bool {
        if self.shm.is_some() || self.n == 0 {
            return false;
        }
        let bytes = self.n * std::mem::size_of::<T>();
        let slice = unsafe { std::slice::from_raw_parts(self.p as *const u8, bytes) };
        #[cfg(windows)]
        let mapped = win_shm::try_share(slice).map(|v| (win_shm::ShmToken { map_handle: v.map_handle, base: v.base }, v.data));
        #[cfg(any(target_os = "linux", target_os = "macos"))]
        let mapped = unix_shm::try_share(slice).map(|v| (v.token, v.data));
        if let Some((tok, data)) = mapped {
            if self.lp {
                crate::lp::free(self.p as *mut u8);
                self.lp = false;
            } else {
                unsafe { dealloc(self.p as *mut u8, self.lay) };
            }
            self.p = data as *mut T;
            self.shm = Some(tok);
            return true;
        }
        false
    }
    #[inline(always)]
    pub fn ptr(&self) -> *mut T { self.p }
}
impl<T: Copy> Deref for ABuf<T> {
    type Target = [T];
    fn deref(&self) -> &[T] { unsafe { std::slice::from_raw_parts(self.p, self.n) } }
}
impl<T: Copy> DerefMut for ABuf<T> {
    fn deref_mut(&mut self) -> &mut [T] {
        #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
        debug_assert!(self.shm.is_none(), "shared ABuf is read-only");
        unsafe { std::slice::from_raw_parts_mut(self.p, self.n) }
    }
}
impl<T: Copy> Drop for ABuf<T> {
    fn drop(&mut self) {
        #[cfg(windows)]
        if let Some(tok) = self.shm.take() {
            unsafe { win_shm::release(tok.map_handle, tok.base) };
            return;
        }
        #[cfg(any(target_os = "linux", target_os = "macos"))]
        if let Some(tok) = self.shm.take() {
            unsafe { unix_shm::release(tok) };
            return;
        }
        if self.lp {
            crate::lp::free(self.p as *mut u8)
        } else {
            unsafe { dealloc(self.p as *mut u8, self.lay) }
        }
    }
}

#[repr(align(128))]
pub struct FastNet {
    #[cfg(feature = "w3072")]
    pub psqt: Option<Box<Psqt>>,
    #[cfg(feature = "w3072")]
    pub psqt_ka_compact: bool,
    #[cfg(feature = "w3072")]
    pub psqt_rows: ABuf<i32>,
    #[cfg(feature = "w3072")]
    pub psqt_thr: ABuf<i32>,
    #[cfg(feature = "tied")]
    pub ka_compact: bool,
    #[cfg(feature = "tied")]
    pub ka_hm: bool,
    pub ple: Option<crate::ple::PleNet>,
    pub bias: ABuf<i16>,
    pub ft8: bool,
    pub ftres: bool,
    pub fstride: usize,
    pub spill: Vec<u32>,
    pub spill_rg: Vec<(u32, u32)>,
    pub res_k: usize,
    pub ft_i8: ABuf<i8>,
    #[cfg(feature = "tied")]
    own: ABuf<i16>,
    pub ft_i16: ABuf<i16>,
    pub thr: ABuf<i8>,
    pub fc0: Vec<ABuf<i8>>,
    pub fc0d: Vec<ABuf<i8>>,
    pub b0: Vec<[i32; L1]>,
    pub fc1: Vec<ABuf<i8>>,
    pub fc1_i16: Vec<bool>,
    pub fc0_cut8: usize,
    pub fc0_cut4: usize,
    #[cfg(all(not(simd_native), simd_x2))]
    vnni: bool,
    #[cfg(simd_native)]
    zmul: bool,
    pub b1: Vec<[i32; L2]>,
    pub w2: Vec<ABuf<i8>>,
    pub b2: Vec<i32>,
    pub blk: ABuf<i8>,
    pub gp: Gp,
    pub hm: bool,
    pub stacks: Vec<Stack>,
    #[cfg(all(not(simd_native), simd_x2))]
    dcls: Vec<[u8; HALF / 32]>,
    pub prog: Vec<i32>,
    pub progf: Vec<f32>,
    thr_nz: Vec<u64>,
    thr_full: bool,
    pbase: [[[u32; TI_CLS]; 2]; TI_CLS],
    ppair: Box<[[u32; 32]; 32]>,
    from_off: [[u32; 81]; 9],
    order: Vec<[[u8; 81]; 81]>,
}

pub const PAIR_ROWS: usize = THR_PAIR;
const SBLK: usize = L1 * HALF + L2 * L1P + L3IN.div_ceil(64) * 64;
const DC16: bool = DC && L1 == 16;

fn fc0_order_shipped(net: &Net) -> Option<Vec<usize>> {
    const T: &[(u64, usize, &str)] = &[
        (0x147fa91435a61def, 1024, include_str!("../data/fc0ord_2048.txt")),
        (0xf1ac213d1c36d118, 512, include_str!("../data/fc0ord_sirius1024.txt")),
    ];
    let k = net.stacks[0].w0.iter().fold(0xcbf29ce484222325u64, |h, &w| (h ^ w as u8 as u64).wrapping_mul(0x100000001b3));
    let t = T.iter().find(|t| t.0 == k && t.1 == PAIRS)?;
    Some(t.2.split_whitespace().map(|x| x.parse().unwrap()).collect())
}

fn fc0_order(net: &Net) -> Vec<usize> {
    let tt = ThreatTables::new();
    let mut cnt = vec![0u32; PAIRS];
    let mut pos = Position::new();
    let (mut ka, mut thr) = (Vec::new(), [Vec::new(), Vec::new()]);
    let mut acc = Box::new([[0i16; HALF]; 2]);
    let mut tf = [0u8; HALF];
    for l in include_str!("../data/fc0cal.txt").lines() {
        pos.set_sfen(l.trim()).unwrap();
        threat_rows(&tt, &pos, net.threat_hm, &mut thr);
        for c in 0..2 {
            halfka_rows(&pos, c, &mut ka);
            refresh(net, &ka, &thr[c], &mut acc[c]);
        }
        transform(&acc, pos.side, &mut tf);
        for (i, &x) in tf.iter().enumerate() {
            cnt[i % PAIRS] += (x != 0) as u32;
        }
    }
    let mut o: Vec<usize> = (0..PAIRS).collect();
    o.sort_by_key(|&n| std::cmp::Reverse(cnt[n]));
    o
}

impl FastNet {
    pub fn new(net: Net) -> FastNet {
        let mut ord: Option<Vec<usize>> = cfg!(feature = "fc0s").then(|| fc0_order_shipped(&net).unwrap_or_else(|| fc0_order(&net)));
        let Net { #[cfg(feature = "w3072")] psqt, ka_compact, ka_hm, thr_map: net_thr_map, mut ft_b, mut ft_w, mut thr_w, mut stacks, gp, threat_hm, prog, progf, .. } = net;
        #[cfg(not(feature = "tied"))]
        let _ = (ka_compact, ka_hm);
        let (mut fc0_cut8, mut fc0_cut4) = (0usize, 0usize);
        if cfg!(feature = "fc0s") && !NGS {
            if let Some(ref mut o_vec) = ord {
                let ng = PAIRS / 4;
                let mut tagged: Vec<(u8, usize)> = (0..ng)
                    .map(|g| {
                        let mut mg = 0i32;
                        for st in &stacks {
                            for p in 0..2 {
                                let base = p * PAIRS;
                                for o in 0..L1 {
                                    let row = &st.w0[o * HALF..];
                                    for half in [0usize, 2usize] {
                                        let w0 = row[base + o_vec[4 * g + half]] as i32;
                                        let w1 = row[base + o_vec[4 * g + half + 1]] as i32;
                                        let pos = w0.max(0) + w1.max(0);
                                        let neg = (-w0).max(0) + (-w1).max(0);
                                        mg = mg.max(pos.max(neg));
                                    }
                                }
                            }
                        }
                        let tier = if mg <= 32 { 0 } else if mg <= 64 { 1 } else { 2 };
                        (tier, g)
                    })
                    .collect();
                tagged.sort_by_key(|&(t, g)| (t, g));
                let n8 = tagged.iter().take_while(|&&(t, _)| t == 0).count();
                let n4 = tagged.iter().take_while(|&&(t, _)| t <= 1).count();
                let mut nord = vec![0usize; PAIRS];
                for (g_rel, &(_, g)) in tagged.iter().enumerate() {
                    let (j, q) = (g_rel / 16, g_rel % 16);
                    let t_slot = 16 * j + (if (q & 2) != 0 { 8 } else { 0 }) + 2 * (q / 4) + (q & 1);
                    nord[4 * t_slot..4 * t_slot + 4].copy_from_slice(&o_vec[4 * g..4 * g + 4]);
                }
                *o_vec = nord;
                fc0_cut8 = n8 / 32;
                fc0_cut4 = n4 / 32;
            }
        }
        let ple = crate::ple::PleNet::new(&ft_b, ord.as_deref());
        if let Some(ord) = ord {
            let mut seen = vec![false; PAIRS];
            ord.iter().for_each(|&n| seen[n] = true);
            assert!(seen.iter().all(|&x| x), "weight order is not a permutation");
            let m: Vec<usize> = (0..HALF).map(|c| if c < PAIRS { ord[c] } else { PAIRS + ord[c - PAIRS] }).collect();
            fn perm<T: Copy>(v: &mut [T], m: &[usize]) {
                let mut tmp = v[..HALF].to_vec();
                for row in v.chunks_exact_mut(HALF) {
                    tmp.copy_from_slice(row);
                    for (c, &o) in m.iter().enumerate() {
                        row[c] = tmp[o];
                    }
                }
            }
            perm(&mut ft_b, &m);
            perm(&mut ft_w, &m);
            perm(&mut thr_w, &m);
            for st in stacks.iter_mut() {
                perm(&mut st.w0, &m);
            }
        }
        if FTSHIFT {
            assert_eq!(ft_w.len(), KA_ROWS * HALF, "class fillers (FILL) need the HalfKA2_hm FT layout");
            for b in ft_w.chunks_exact_mut(E_KING * HALF) {
                for &f in FILL.iter() {
                    b.copy_within(0..HALF, f * HALF);
                }
            }
        }
        if FTSHIFT {
            ft_row_shift(&mut ft_w);
        }
        let mut bias = ABuf::<i16>::zeroed(HALF);
        bias.copy_from_slice(&ft_b);
        #[cfg(feature = "tied")]
        let (ft_w, ka_compact) = if ka_compact {
            (ft_w, true)
        } else {
            let c = crate::tied_id::compact_checked(&ft_w, HALF).expect("tied requires exactly tied HalfKA rows");
            (c, true)
        };
        let packed_ka_rows = ft_w.len() / HALF;
        #[cfg(feature = "tied")]
        let own = {
            let mut o = ABuf::<i16>::zeroed(45 * HALF);
            o.copy_from_slice(&ft_w[crate::tied_id::STRIDE * HALF..crate::tied_id::COMPACT * HALF]);
            o
        };
        let ft8p = ft_w.iter().all(|&w| (-128..=127).contains(&w));
        let ftres = cfg!(feature = "ftres") && !ft8p;
        let ft8 = ft8p || ftres;
        let fstride = if ftres { HALF + RES_B } else { HALF };
        let (mut spill, mut spill_rg) = (Vec::<u32>::new(), Vec::<(u32, u32)>::new());
        let (mut ft_i8, mut ft_i16) = if ft8 {
            (ABuf::<i8>::weight_buf(packed_ka_rows * fstride), ABuf::<i16>::zeroed(0))
        } else {
            (ABuf::<i8>::zeroed(0), ABuf::<i16>::weight_buf(packed_ka_rows * HALF))
        };
        if ftres {
            unsafe {
                for (r, w) in ft_w.chunks_exact(HALF).enumerate() {
                    let row = ft_i8.ptr().add(r * fstride);
                    let mut res = Vec::<u32>::new();
                    for (c, &x) in w.iter().enumerate() {
                        let q = x.clamp(-128, 127);
                        *row.add(c) = q as i8;
                        if q != x {
                            res.push(c as u32 | ((x - q) as u16 as u32) << 16);
                        }
                    }
                    let ni = res.len().min(RES_N);
                    let hb = row.add(HALF) as *mut u32;
                    let sp = if res.len() > RES_N {
                        spill_rg.push((spill.len() as u32, (res.len() - RES_N) as u32));
                        spill.extend_from_slice(&res[RES_N..]);
                        spill_rg.len()
                    } else {
                        0
                    };
                    *hb = residual_header(ni, sp);
                    for (i, &v) in res[..ni].iter().enumerate() {
                        *hb.add(1 + i) = v;
                    }
                    for i in ni..RES_N {
                        *hb.add(1 + i) = ((i * 64 + r * 8) % HALF) as u32;
                    }
                }
            }
        } else if ft8 {
            for (d, &s) in ft_i8.iter_mut().zip(ft_w.iter()) {
                *d = s as i8;
            }
        }
        if !ft8 {
            ft_i16.copy_from_slice(&ft_w);
        }
        drop(ft_w);
        let tt = ThreatTables::new();
        let mut pbase = [[[0u32; TI_CLS]; 2]; TI_CLS];
        let mut cum = 0u32;
        for ac in 0..TI_CLS {
            for tw in 0..2 {
                for tc in 0..TI_CLS {
                    pbase[ac][tw][tc] = cum;
                    cum += K_ATT[ac] as u32;
                }
            }
        }
        assert_eq!(2 * cum as usize, PAIR_ROWS);
        let mut from_off = [[0u32; 81]; 9];
        let mut order = vec![[[0xffu8; 81]; 81]; 9];
        for ac in 0..9 {
            for f in 0..81 {
                from_off[ac][f] = 2 * tt.from_off[ac][f];
                for t in 0..81 {
                    let v = tt.order[ac][f][t];
                    if v != 0xff {
                        debug_assert!(v <= 127);
                        order[ac][f][t] = 2 * v;
                    }
                }
            }
        }
        for ac in 0..TI_CLS {
            for tw in 0..2 {
                for tc in 0..TI_CLS {
                    pbase[ac][tw][tc] *= 2;
                }
            }
        }
        let mut thr = ABuf::<i8>::weight_buf((THR_ROWS + 1) * HALF);
        let mut filled = 0usize;
        let mut live = vec![0u64; (THR_ROWS + 1).div_ceil(64)];
        for ac in 0..TI_CLS {
            let ac9 = threat_mov_cls(ac);
            for f in 0..81 {
                for t in empty_board_targets(ac9, false, f) {
                    for tw in 0..2 {
                        for tc in 0..TI_CLS {
                            let k2 = (pbase[ac][tw][tc] + from_off[ac9][f] + order[ac9][f][t] as u32) as usize;
                            for c in 0..2 {
                                if let Some(r) = tt.row(c, false, f, t, ac, tc, 0, tw) {
                                    let r = r as usize;
                                    let dst = &mut thr[(k2 + c) * HALF..][..HALF];
                                    if let Some(ref m) = net_thr_map {
                                        let v = m[r];
                                        if v == 0 {
                                            dst.fill(0);
                                        } else {
                                            dst.copy_from_slice(&thr_w[(v as usize - 1) * HALF..][..HALF]);
                                        }
                                    } else {
                                        dst.copy_from_slice(&thr_w[r * HALF..][..HALF]);
                                    }
                                    filled += 1;
                                    live[(k2 + c) / 64] |= 1 << ((k2 + c) % 64);
                                }
                            }
                        }
                    }
                }
            }
        }
        assert_eq!(filled, PAIR_ROWS / 4 * if OSK { 3 } else { 4 });
        if let Some(ref m) = net_thr_map {
            for i in 0..(THR_ROWS - THR_PAIR) {
                let dst = &mut thr[(PAIR_ROWS + i) * HALF..][..HALF];
                let v = m[THR_PAIR + i];
                if v == 0 {
                    dst.fill(0);
                } else {
                    dst.copy_from_slice(&thr_w[(v as usize - 1) * HALF..][..HALF]);
                }
            }
        } else {
            thr[PAIR_ROWS * HALF..THR_ROWS * HALF].copy_from_slice(&thr_w[THR_PAIR * HALF..]);
        }
        thr[THR_ROWS * HALF..].fill(0);
        drop(thr_w);
        drop(net_thr_map);
        if TPAIR && !SPAIR {
            let mut row = [0i8; HALF];
            for r in 0..=THR_ROWS {
                let d = &mut thr[r * HALF..(r + 1) * HALF];
                for b in 0..HALF {
                    row[b] = d[tp_lane(b)];
                }
                d.copy_from_slice(&row);
            }
        }
        let mut thr_nz = vec![0u64; (THR_ROWS + 1).div_ceil(64)];
        for r in 0..THR_ROWS {
            if thr[r * HALF..(r + 1) * HALF].iter().any(|&x| x != 0) {
                thr_nz[r / 64] |= 1 << (r % 64);
            }
        }
        if SPAIR {
            for r in ft_i8.chunks_exact_mut(fstride) {
                sp_store(&mut r[..HALF], sp_pair());
            }
            sp_store(&mut thr, sp_pair());
        }
        let (mut fc0, mut fc0d, mut b0, mut fc1, mut fc1_i16, mut b1, mut w2, mut b2) = (vec![], vec![], vec![], vec![], vec![], vec![], vec![], vec![]);
        for s in &stacks {
            let mut w = ABuf::<i8>::zeroed(L1 * HALF);
            for j in 0..HALF / 4 {
                for o in 0..L1 {
                    for k in 0..4 {
                        w[(j * L1 + o) * 4 + k] = s.w0[o * HALF + 4 * j + k];
                    }
                }
            }
            fc0.push(w);
            let mut w = ABuf::<i8>::zeroed(L1 * HALF);
            for v in 0..HALF / 64 {
                let (p, j) = (v / (PAIRS / 64), v % (PAIRS / 64));
                for o in 0..L1 {
                    for b in 0..64 {
                        let (l, i) = (b / 16, b % 16);
                        let f = p * PAIRS + 64 * j + if i < 8 { 8 * l + i } else { 32 + 8 * l + i - 8 };
                        w[(v * L1 + o) * 64 + b] = s.w0[o * HALF + f];
                    }
                }
            }
            if cfg!(feature = "fc0s") {
                for v in 0..HALF / 64 {
                    let (p, j) = (v / (PAIRS / 64), v % (PAIRS / 64));
                    for b in 0..64 {
                        let (l, i) = (b / 16, b % 16);
                        let f = p * PAIRS + 64 * j + if i < 8 { 8 * l + i } else { 32 + 8 * l + i - 8 };
                        let g = 16 * v + b / 4;
                        for o in 0..L1 {
                            w[(g * L1 + o) * 4 + b % 4] = s.w0[o * HALF + f];
                        }
                    }
                }
            }
            if cfg!(feature = "fc0s") && !NGS && (fc0_cut8 > 0 || fc0_cut4 > 0) {
                for p in 0..2 {
                    for g_rel in 0..PAIRS / 4 {
                        let jj = g_rel / 32;
                        let lim = if jj < fc0_cut8 { 32 } else if jj < fc0_cut4 { 64 } else { continue };
                        let g = p * (PAIRS / 4) + g_rel;
                        for o in 0..L1 {
                            for half in [0usize, 2usize] {
                                let w0 = w[(g * L1 + o) * 4 + half] as i32;
                                let w1 = w[(g * L1 + o) * 4 + half + 1] as i32;
                                assert!(w0.max(0) + w1.max(0) <= lim && (-w0).max(0) + (-w1).max(0) <= lim);
                            }
                        }
                    }
                }
            }
            fc0d.push(w);
            b0.push(s.b0);
            let mut w = ABuf::<i8>::zeroed(L2 * L1P);
            for j in 0..L1P / 4 {
                for o in 0..L2 {
                    for k in 0..4 {
                        w[(j * L2 + o) * 4 + k] = s.w1[o * L1P + 4 * j + k];
                    }
                }
            }
            let mut fits_i16 = true;
            for o in 0..L2 {
                for half in [0usize, 2usize] {
                    let (mut pos_sum, mut neg_sum) = (0i32, 0i32);
                    for j in 0..L1P / 4 {
                        for k in 0..2 {
                            let wt = s.w1[o * L1P + 4 * j + half + k] as i32;
                            if wt > 0 { pos_sum += wt; } else { neg_sum -= wt; }
                        }
                    }
                    if pos_sum * 127 > 32767 || neg_sum * 127 > 32767 {
                        fits_i16 = false;
                    }
                }
            }
            fc1.push(w);
            fc1_i16.push(fits_i16);
            b1.push(s.b1);
            let mut w = ABuf::<i8>::zeroed(L3IN);
            if DC16 {
                for q in 0..2 {
                    for j in 0..L2 {
                        let (l, k, i) = (j / 16, j / 4 % 4, j % 4);
                        w[q * L2 + j] = s.w2[2 * L1 + q * L2 + 16 * k + 4 * l + i];
                    }
                }
                w[2 * L2..].copy_from_slice(&s.w2[..2 * L1]);
            } else if NGS || DC {
                w.copy_from_slice(&s.w2);
            } else {
                for l in 0..4 {
                    for k in 0..4 {
                        for i in 0..4 {
                            w[16 * l + 4 * k + i] = s.w2[16 * k + 4 * l + i];
                        }
                    }
                }
            }
            w2.push(w);
            b2.push(s.b2);
        }
        #[cfg(feature = "w3072")]
        let (psqt_ka_compact, psqt_rows) = if let Some(ref p) = psqt {
            let mut b = ABuf::<i32>::zeroed(p.rows.len());
            b.copy_from_slice(&p.rows);
            (p.ka_compact, b)
        } else {
            (false, ABuf::<i32>::zeroed(0))
        };
        #[cfg(feature = "w3072")]
        let psqt_p2f: Vec<u32> = if psqt.is_some() {
            let mut m = vec![u32::MAX; THR_ROWS + 1];
            for ac in 0..TI_CLS {
                let ac9 = threat_mov_cls(ac);
                for f in 0..81 {
                    for t in empty_board_targets(ac9, false, f) {
                        for tw in 0..2 {
                            for tc in 0..TI_CLS {
                                let k2 = (pbase[ac][tw][tc] + from_off[ac9][f] + order[ac9][f][t] as u32) as usize;
                                for c in 0..2 {
                                    if let Some(r) = tt.row(c, false, f, t, ac, tc, 0, tw) {
                                        m[k2 + c] = r;
                                    }
                                }
                            }
                        }
                    }
                }
            }
            for i in 0..(THR_ROWS - THR_PAIR) {
                m[PAIR_ROWS + i] = (THR_PAIR + i) as u32;
            }
            m
        } else {
            Vec::new()
        };
        #[cfg(feature = "w3072")]
        let mut psqt_thr = ABuf::<i32>::zeroed(if psqt.is_some() { (THR_ROWS + 1) * 8 } else { 0 });
        #[cfg(feature = "w3072")]
        if let Some(ref p) = psqt {
            let ka_base = if p.ka_compact { 2322 } else { KA_ROWS };
            for (r, &fr) in psqt_p2f.iter().enumerate() {
                if fr != u32::MAX {
                    psqt_thr[r * 8..r * 8 + 8].copy_from_slice(&p.rows[(ka_base + fr as usize) * 8..][..8]);
                }
            }
        }
        #[cfg(feature = "w3072")]
        if let Some(ref p) = psqt {
            let ka_base = if p.ka_compact { 2322 } else { KA_ROWS };
            for r in 0..THR_ROWS {
                let fr = psqt_p2f[r];
                if fr != u32::MAX {
                    let row = &p.rows[(ka_base + fr as usize) * 8..(ka_base + fr as usize + 1) * 8];
                    if row.iter().any(|&v| v != 0) {
                        thr_nz[r / 64] |= 1 << (r % 64);
                    }
                }
            }
        }
        let thr_full = live.iter().zip(&thr_nz).all(|(l, z)| l & !z == 0);
        #[cfg(all(not(simd_native), simd_x2))]
        let dcls: Vec<[u8; HALF / 32]> = if DC && !DC16 {
            fc0d.iter().map(|w| {
                let mut c = [0u8; HALF / 32];
                for g in 0..HALF / 4 {
                    let small = w[g * L1 * 4..][..L1 * 4].chunks_exact(2).all(|p| {
                        let (a, b) = (p[0] as i32, p[1] as i32);
                        a.max(0) + b.max(0) <= 32 && a.min(0) + b.min(0) >= -32
                    });
                    c[g / 8] |= (small as u8) << (g % 8);
                }
                c
            }).collect()
        } else {
            Vec::new()
        };
        let mut blk = ABuf::<i8>::large(stacks.len() * SBLK);
        for s in 0..stacks.len() {
            let o = s * SBLK;
            blk[o..o + L1 * HALF].copy_from_slice(&fc0d[s]);
            blk[o + L1 * HALF..o + L1 * HALF + L2 * L1P].copy_from_slice(&fc1[s]);
            blk[o + L1 * HALF + L2 * L1P..o + L1 * HALF + L2 * L1P + L3IN].copy_from_slice(&w2[s]);
        }
        if !NGS && (!DC || DC16) {
            stacks.clear();
        }
        #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
        {
            ft_i8.share_loaded();
            ft_i16.share_loaded();
            thr.share_loaded();
        }
        crate::pf::init(thr.lp, HALF, 64);
        let mut ppair = Box::new([[0u32; 32]; 32]);
        for a in 0..32usize {
            for t in 0..32usize {
                let (at, tt) = (a & 15, t & 15);
                if at < 15 && tt < 15 && TCLS[at] >= 0 && TCLS[tt] >= 0 {
                    ppair[a][t] = pbase[TCLS[at] as usize][(a >> 4) ^ (t >> 4)][TCLS[tt] as usize];
                }
            }
        }
        FastNet { #[cfg(feature = "w3072")] psqt, #[cfg(feature = "w3072")] psqt_ka_compact, #[cfg(feature = "w3072")] psqt_rows, #[cfg(feature = "w3072")] psqt_thr, #[cfg(feature = "tied")] ka_compact, #[cfg(feature = "tied")] ka_hm, ple, bias, ft8, ftres, fstride, spill, spill_rg, res_k: RES_K, ft_i8, #[cfg(feature = "tied")] own, ft_i16, thr, fc0, fc0d, b0, fc1, fc1_i16, fc0_cut8, fc0_cut4, #[cfg(all(not(simd_native), simd_x2))] vnni: avx_vnni(), #[cfg(simd_native)] zmul: zmul(), b1, w2, b2, blk, gp, hm: threat_hm, thr_nz, thr_full, stacks, #[cfg(all(not(simd_native), simd_x2))] dcls, prog, progf, pbase, from_off, order, ppair }
    }

    #[inline(always)]
    fn fc0d_p(&self, s: usize) -> *const i8 { unsafe { self.blk.ptr().add(s * SBLK) } }
    #[inline(always)]
    fn fc1_p(&self, s: usize) -> *const i8 { unsafe { self.blk.ptr().add(s * SBLK + L1 * HALF) } }
    #[inline(always)]
    fn w2_p(&self, s: usize) -> *const i8 { unsafe { self.blk.ptr().add(s * SBLK + L1 * HALF + L2 * L1P) } }

    #[inline(always)]
    pub fn edge(&self, c: usize, m: bool, from: usize, to: usize, ac: usize, aw: usize, tc: usize, tw: usize) -> Option<u32> {
        if OSK && aw == tw && c != aw {
            return None;
        }
        let (mut f, mut t) = if m { (mir(from), mir(to)) } else { (from, to) };
        let mut tw2 = tw;
        if aw == WHITE {
            f = 80 - f;
            t = 80 - t;
            tw2 = 1 - tw;
        }
        unsafe {
            let ac9 = threat_mov_cls(ac);
            let k2 = *self.pbase.get_unchecked(ac).get_unchecked(tw2).get_unchecked(tc)
                + *self.from_off.get_unchecked(ac9).get_unchecked(f)
                + *self.order.get_unchecked(ac9).get_unchecked(f).get_unchecked(t) as u32;
            Some(k2 + (c ^ aw) as u32)
        }
    }
}

const LCAP: usize = 1024;
pub struct L {
    pub n: usize,
    pub v: [u32; LCAP],
}
impl L {
    #[inline(always)]
    fn push(&mut self, x: u32) {
        debug_assert!(self.n < LCAP);
        unsafe { *self.v.get_unchecked_mut(self.n) = x };
        self.n += 1;
    }
    #[inline(always)]
    fn s(&self) -> &[u32] { unsafe { self.v.get_unchecked(..self.n) } }
}

#[repr(C, align(64))]
#[derive(Clone, Copy)]
pub struct AccEntry {
    pub v: [[i16; HALF]; 2],
    #[cfg(feature = "w3072")]
    pub psqt: [[i32; 8]; 2],
    pub key: u64,
    pub ek: [[u32; 2]; 2],
    pub ok: bool,
}

#[repr(C, align(64))]
#[derive(Clone, Copy)]
pub struct FinnyEntry {
    pub acc: [i16; HALF],
    pub board: [u8; 88],
    pub hand: [u32; 2],
    pub npc: u32,
    pub ok: bool,
    pub pick: [u8; 2],
}

const THC_CAP: usize = if NGS { 1024 } else { 160 };
#[repr(C, align(64))]
#[derive(Clone, Copy)]
pub struct ThcEnt {
    pub acc: [i16; HALF],
    pub v: [u32; THC_CAP],
    pub n: usize,
    pub ok: bool,
}

#[inline(always)]
fn thc_diff(old: &[u32], new: &[u32], rem: &mut L, add: &mut L) {
    let (mut i, mut j) = (0, 0);
    while i < old.len() && j < new.len() {
        let (a, b) = (old[i], new[j]);
        if a == b {
            i += 1;
            j += 1;
        } else if a < b {
            rem.push(a);
            i += 1;
        } else {
            add.push(b);
            j += 1;
        }
    }
    unsafe {
        for &a in old.get_unchecked(i..) {
            rem.push(a);
        }
        for &b in new.get_unchecked(j..) {
            add.push(b);
        }
    }
}

#[derive(Clone, Copy)]
struct Kinfo {
    base: u32,
    #[cfg(feature = "tied")]
    m: bool,
    row: &'static [u16; E_KING + 81],
}
#[inline(always)]
fn kinfo(c: Color, ksq: usize) -> Kinfo {
    let mut k = if c == WHITE { 80 - ksq } else { ksq };
    let m = k >= 45;
    if m {
        k = mir(k);
    }
    Kinfo::new(if cfg!(feature = "tied") { 0 } else { E_KING as u32 * k as u32 }, m)
}
impl Kinfo {
    #[inline(always)]
    fn new(base: u32, m: bool) -> Self {
        Kinfo {
            base,
            #[cfg(feature = "tied")]
            m,
            row: if m { &MIRRORED } else { &PLAIN },
        }
    }
}
#[inline(always)]
fn koff(ki: Kinfo, b: usize) -> u32 {
    debug_assert!(b < E_KING + 81);
    ki.base + unsafe { *ki.row.get_unchecked(b) } as u32
}
#[inline(always)]
fn ka_board(ki: Kinfo, c: Color, pc: Piece, sq: usize) -> u32 {
    let id = koff(ki, bona_board(pc, sq, c));
    if cfg!(feature = "tied") && type_of(pc) == KING && color_of(pc) == c {
        id + 81
    } else {
        id
    }
}
#[inline(always)]
fn ka_hand(ki: Kinfo, c: Color, hc: Color, pt: u8, i: u32) -> u32 {
    debug_assert!((pt as usize) < HAND_F.len());
    let base = unsafe { if hc == c { *HAND_F.get_unchecked(pt as usize) } else { *HAND_E.get_unchecked(pt as usize) } };
    koff(ki, base + i as usize)
}

#[inline(always)]
fn own_king(pc: Piece, c: Color) -> bool { cfg!(feature = "tied") && type_of(pc) == KING && color_of(pc) == c }
#[inline(always)]
unsafe fn own_row16(_net: &FastNet, _id: u32) -> *const i16 {
    #[cfg(feature = "tied")]
    if _id != u32::MAX {
        return _net.own.ptr().add((_id as usize - crate::tied_id::STRIDE) * HALF);
    }
    std::ptr::null()
}

#[inline(always)]
fn hand_diff(ki: Kinfo, c: Color, h0: &[Hand; 2], h1: &[Hand; 2], rem: &mut L, add: &mut L) {
    for hc in 0..2 {
        if h0[hc] == h1[hc] {
            continue;
        }
        for pt in HeldKinds(hand_held(h0[hc] ^ h1[hc])) {
            let (a, b) = (hand_count(h0[hc], pt), hand_count(h1[hc], pt));
            for i in b..a {
                rem.push(ka_hand(ki, c, hc, pt, i));
            }
            for i in a..b {
                add.push(ka_hand(ki, c, hc, pt, i));
            }
        }
    }
}

#[cfg(simd_native)]
const TR: usize = if cfg!(any(feature = "w1024", feature = "w2048", feature = "w3072")) { 16 } else if cfg!(feature = "w1792") { 14 } else { 24 };
#[cfg(all(not(simd_native), target_arch = "x86_64"))]
const TR: usize = if cfg!(any(feature = "w1024", feature = "w2048", feature = "w1792")) { 8 } else { 6 };
#[cfg(all(not(simd_native), not(target_arch = "x86_64")))]
const TR: usize = if cfg!(feature = "w1024") { 4 } else if cfg!(any(feature = "w2048", feature = "w1792")) { 8 } else { 6 };
const RES_B: usize = 128;
const RES_N: usize = RES_B / 4 - 1;
const _: () = assert!(RES_N < 256 && KA_ROWS < (1 << 24));
fn residual_header(count: usize, spill: usize) -> u32 {
    debug_assert!(count <= RES_N && spill <= KA_ROWS);
    count as u32 | ((spill as u32) << 8)
}

const RES_K: usize = 8;
const NTILE: usize = HALF / (32 * TR);
const _: () = assert!(NTILE * 32 * TR == HALF);

#[inline(always)]
unsafe fn ld(p: *const i16) -> __m512i { std::ptr::read_unaligned(p as *const __m512i) }
#[inline(always)]
unsafe fn ld8(p: *const i8) -> __m512i {
    _mm512_cvtepi8_epi16(std::ptr::read_unaligned(p as *const __m256i))
}

const TPAIR: bool = cfg!(simd_native);
const fn tp_lane(b: usize) -> usize {
    let q = (b % 64) / 16;
    let t = b % 16;
    b / 64 * 64 + if t < 8 { 8 * q + t } else { 32 + 8 * q + t - 8 }
}
#[inline(always)]
unsafe fn ldp2(pa: *const i8, pb: *const i8, ones: __m512i) -> (__m512i, __m512i) {
    let a = std::ptr::read_unaligned(pa as *const __m512i);
    let b = std::ptr::read_unaligned(pb as *const __m512i);
    (_mm512_maddubs_epi16(ones, _mm512_unpacklo_epi8(a, b)), _mm512_maddubs_epi16(ones, _mm512_unpackhi_epi8(a, b)))
}
#[inline(always)]
unsafe fn ldp1(p: *const i8) -> (__m512i, __m512i) {
    let a = std::ptr::read_unaligned(p as *const __m512i);
    (_mm512_srai_epi16::<8>(_mm512_unpacklo_epi8(a, a)), _mm512_srai_epi16::<8>(_mm512_unpackhi_epi8(a, a)))
}
#[inline(always)]
unsafe fn thr_rows<const ADD: bool>(r: &mut [__m512i; TR], th: *const i8, st: usize, l: &[u32], o: usize, pf: impl Fn(*const i8)) {
    let ones = _mm512_set1_epi8(1);
    let mut i = 0;
    while i + 1 < l.len() {
        let pa = th.add(l[i] as usize * st + o);
        let pb = th.add(l[i + 1] as usize * st + o);
        pf(pa);
        pf(pb);
        let mut k = 0;
        while k < TR {
            let (lo, hi) = ldp2(pa.add(32 * k), pb.add(32 * k), ones);
            if ADD {
                r[k] = _mm512_add_epi16(r[k], lo);
                r[k + 1] = _mm512_add_epi16(r[k + 1], hi);
            } else {
                r[k] = _mm512_sub_epi16(r[k], lo);
                r[k + 1] = _mm512_sub_epi16(r[k + 1], hi);
            }
            k += 2;
        }
        i += 2;
    }
    if i < l.len() {
        let p = th.add(l[i] as usize * st + o);
        pf(p);
        let mut k = 0;
        while k < TR {
            let (lo, hi) = ldp1(p.add(32 * k));
            if ADD {
                r[k] = _mm512_add_epi16(r[k], lo);
                r[k + 1] = _mm512_add_epi16(r[k + 1], hi);
            } else {
                r[k] = _mm512_sub_epi16(r[k], lo);
                r[k + 1] = _mm512_sub_epi16(r[k + 1], hi);
            }
            k += 2;
        }
    }
}

const SPAIR: bool = cfg!(all(any(simd_native, simd_x2), feature = "ftres"));
const SPW: usize = if cfg!(simd_native) { 64 } else { 32 };
const fn sp_lane(b: usize, pair: bool) -> usize {
    if !pair {
        return b / SPW * SPW + b % SPW / 2 + b % 2 * (SPW / 2);
    }
    let (q, t) = (b % SPW / 16, b % 16);
    b / SPW * SPW + 8 * q + if t < 8 { t } else { SPW / 2 + t - 8 }
}
fn sp_pair() -> bool {
    #[cfg(simd_native)]
    return zmul();
    #[cfg(not(simd_native))]
    true
}
fn sp_store(rows: &mut [i8], pair: bool) {
    for d in rows.chunks_exact_mut(SPW) {
        let s: [i8; SPW] = std::array::from_fn(|b| d[b]);
        for b in 0..SPW {
            d[b] = s[sp_lane(b, pair)] ^ -128;
        }
    }
}

#[cfg(any(simd_native, simd_x2))]
mod sp {
    use super::*;
    const W: usize = SPW / 2;
    #[cfg(simd_native)]
    mod v {
        pub use core::arch::x86_64::{
            __m512i as V, _mm512_add_epi16 as add, _mm512_loadu_si512 as load, _mm512_maddubs_epi16 as maddubs, _mm512_set1_epi16 as set1, _mm512_set1_epi32 as set1w,
            _mm512_setzero_si512 as zero, _mm512_slli_epi16 as shl, _mm512_srli_epi16 as shr, _mm512_storeu_si512 as store, _mm512_sub_epi16 as sub,
            _mm512_unpackhi_epi8 as hi, _mm512_unpacklo_epi8 as lo,
        };
        pub const R: usize = 8;
    }
    #[cfg(not(simd_native))]
    mod v {
        pub use core::arch::x86_64::{
            __m256i as V, _mm256_add_epi16 as add, _mm256_loadu_si256 as load, _mm256_maddubs_epi16 as maddubs, _mm256_set1_epi16 as set1, _mm256_set1_epi32 as set1w,
            _mm256_setzero_si256 as zero, _mm256_storeu_si256 as store, _mm256_sub_epi16 as sub, _mm256_unpackhi_epi8 as hi, _mm256_unpacklo_epi8 as lo,
        };
        pub const R: usize = 12;
    }
    use v::V;
    const PF_TILE: usize = if cfg!(simd_native) { 2 } else { 1 };
    const SRC_PF: bool = !cfg!(simd_native);
    #[inline(always)]
    unsafe fn l16(p: *const i16, i: usize) -> V { v::load(p.add(i) as *const _) }
    #[inline(always)]
    unsafe fn l8(p: *const i8, i: usize) -> V { v::load(p.add(i) as *const _) }

    #[derive(Clone, Copy)]
    pub struct Io {
        pub src: *const i16,
        pub hs: *const i16,
        pub ha: *const i16,
        pub t: *mut i16,
        pub h: *const i16,
        pub dst: *mut i16,
    }
    const L: usize = HALF % (v::R * W);
    #[repr(C, align(64))]
    struct Signs([i32; 2 * MAX + 1]);
    static SIGNS: Signs = {
        let mut t = [0x0101_0101; 2 * MAX + 1];
        let mut k = 0;
        while k < MAX {
            t[k] = if k + 1 < MAX { -1 } else { 0x01FF_01FF };
            k += 1;
        }
        Signs(t)
    };
    #[inline(always)]
    pub unsafe fn tile<const R: usize, const THC: bool, const NEXT: bool, const PAIR: bool>(io: Io, p: &[*const i8], m: usize, fix: i16, o: usize) {
        let mut r = [v::set1(fix); R];
        if !THC || !io.src.is_null() {
            for k in 0..R {
                r[k] = v::add(r[k], l16(io.src, o + k * W));
            }
        }
        if !THC && !io.hs.is_null() {
            for k in 0..R {
                r[k] = v::sub(r[k], l16(io.hs, o + k * W));
            }
        }
        if !THC && !io.ha.is_null() {
            for k in 0..R {
                r[k] = v::add(r[k], l16(io.ha, o + k * W));
            }
        }
        let pf = |q: *const i8| {
            if NEXT {
                let mut b = PF_TILE * R * W;
                while b < (PF_TILE + 1) * R * W {
                    _mm_prefetch::<_MM_HINT_T0>(q.add(if L == 0 { b } else { b.min(HALF - 64 - o) }));
                    b += 64;
                }
            }
        };
        debug_assert!(p.len() <= MAX);
        #[cfg(simd_native)]
        if !PAIR {
            debug_assert!(R % 2 == 0);
            let mut k = 0;
            while k < R {
                r[k] = v::add(r[k], v::shl::<8>(r[k + 1]));
                k += 2;
            }
            for (i, &q) in p.iter().enumerate() {
                let q = q.add(o);
                pf(q);
                let mut k = 0;
                if i < m {
                    while k < R {
                        let x = l8(q, k * W);
                        r[k] = v::sub(r[k], x);
                        r[k + 1] = v::sub(r[k + 1], v::shr::<8>(x));
                        k += 2;
                    }
                } else {
                    while k < R {
                        let x = l8(q, k * W);
                        r[k] = v::add(r[k], x);
                        r[k + 1] = v::add(r[k + 1], v::shr::<8>(x));
                        k += 2;
                    }
                }
            }
            let mut k = 0;
            while k < R {
                r[k] = v::sub(r[k], v::shl::<8>(r[k + 1]));
                k += 2;
            }
        }
        if PAIR {
            let sg = SIGNS.0.as_ptr().add(MAX - m);
            let e = p.len() & !1;
            let mut i = 0;
            while i != e {
                let (pa, pb) = (p.get_unchecked(i).add(o), p.get_unchecked(i + 1).add(o));
                pf(pa);
                pf(pb);
                let w = v::set1w(*sg.add(i));
                let mut k = 0;
                while k < R {
                    let (a, b) = (l8(pa, k * W), l8(pb, k * W));
                    r[k] = v::add(r[k], v::maddubs(v::lo(a, b), w));
                    r[k + 1] = v::add(r[k + 1], v::maddubs(v::hi(a, b), w));
                    k += 2;
                }
                i += 2;
            }
            if i < p.len() {
                let pa = p.get_unchecked(i).add(o);
                pf(pa);
                let w = v::set1w(*sg.add(i));
                let mut k = 0;
                while k < R {
                    let a = l8(pa, k * W);
                    r[k] = v::add(r[k], v::maddubs(v::lo(a, v::zero()), w));
                    r[k + 1] = v::add(r[k + 1], v::maddubs(v::hi(a, v::zero()), w));
                    k += 2;
                }
            }
        }
        if THC {
            for k in 0..R {
                v::store(io.t.add(o + k * W) as *mut _, r[k]);
            }
        }
        for k in 0..R {
            let x = if THC { v::add(r[k], l16(io.h, o + k * W)) } else { r[k] };
            v::store(io.dst.add(o + k * W) as *mut _, x);
        }
    }

    #[inline(always)]
    unsafe fn all_go<const THC: bool, const AHEAD: bool, const PAIR: bool>(io: Io, p: &[*const i8], m: usize, last: impl Fn()) {
        const N: usize = HALF / (v::R * W);
        let fix = (128 * (m as i32 - (p.len() - m) as i32)) as i16;
        for i in 0..N {
            let end = i + 1 == N && L == 0;
            if SRC_PF && !io.src.is_null() {
                let nb = if i + 1 < N { v::R * W * 2 } else if L != 0 { L * 2 } else { 0 };
                if nb != 0 {
                    let s = io.src.add((i + 1) * v::R * W) as *const i8;
                    let mut b = 0;
                    while b < nb {
                        _mm_prefetch::<_MM_HINT_T0>(s.add(b));
                        b += 64;
                    }
                }
            }
            if end {
                last();
            }
            if AHEAD && i + PF_TILE < N + (L != 0) as usize {
                tile::<{ v::R }, THC, true, PAIR>(io, p, m, fix, i * v::R * W);
            } else {
                tile::<{ v::R }, THC, false, PAIR>(io, p, m, fix, i * v::R * W);
            }
        }
        if L != 0 {
            last();
        }
        match L / W {
            0 => {}
            8 => tile::<8, THC, false, PAIR>(io, p, m, fix, HALF - L),
            4 => tile::<4, THC, false, PAIR>(io, p, m, fix, HALF - L),
            _ => unreachable!(),
        }
    }

    #[cold]
    #[inline(never)]
    unsafe fn all_off<const THC: bool, const PAIR: bool>(io: Io, p: &[*const i8], m: usize, last: impl Fn()) {
        all_go::<THC, false, PAIR>(io, p, m, last);
    }

    #[inline(always)]
    pub unsafe fn all<const THC: bool, const PAIR: bool>(io: Io, p: &[*const i8], m: usize, ahead: bool, last: impl Fn()) {
        if ahead {
            all_go::<THC, true, PAIR>(io, p, m, last);
        } else {
            all_off::<THC, PAIR>(io, p, m, last);
        }
    }

    #[inline(always)]
    unsafe fn list(q: *mut *const i8, base: *const i8, st: usize, l: &[u32]) {
        #[cfg(simd_native)]
        {
            use core::arch::x86_64::*;
            let (b, m) = (_mm256_set1_epi64x(base as i64), _mm256_set1_epi64x(st as i64));
            let (mut p, mut k, mut d) = (l.as_ptr(), l.len(), q);
            loop {
                let x = _mm256_maskz_loadu_epi32(_bzhi_u32(0xFF, k.min(8) as u32) as u8, p as *const i32);
                let f = |x| _mm256_add_epi64(b, _mm256_mul_epu32(_mm256_cvtepu32_epi64(x), m));
                _mm256_storeu_si256(d as *mut _, f(_mm256_castsi256_si128(x)));
                _mm256_storeu_si256(d.add(4) as *mut _, f(_mm256_extracti128_si256::<1>(x)));
                if k <= 8 {
                    break;
                }
                (p, k, d) = (p.add(8), k - 8, d.add(8));
            }
        }
        #[cfg(not(simd_native))]
        {
            use core::arch::x86_64::*;
            let (b, m) = (_mm256_set1_epi64x(base as i64), _mm256_set1_epi64x(st as i64));
            let (p, k) = (l.as_ptr(), l.len());
            let mut i = 0;
            while i < k {
                let x = _mm256_cvtepu32_epi64(_mm_loadu_si128(p.add(i) as *const __m128i));
                _mm256_storeu_si256(q.add(i) as *mut __m256i, _mm256_add_epi64(b, _mm256_mul_epu32(x, m)));
                i += 4;
            }
        }
    }
    const SLACK: usize = 8;
    const MED: usize = 384;
    const MAX: usize = 2 * LCAP + 128;

    #[inline(never)]
    unsafe fn run<const N: usize, const THC: bool>(net: &FastNet, io: Io, ks: &[u32], ka: &[u32], ts: &[u32], ta: &[u32]) {
        if SRC_PF && !io.src.is_null() {
            let s = io.src as *const i8;
            let mut b = 0;
            while b < v::R * W * 2 {
                _mm_prefetch::<_MM_HINT_T0>(s.add(b));
                b += 64;
            }
        }
        let (ft, th) = (net.ft_i8.ptr() as *const i8, net.thr.ptr() as *const i8);
        let m = ks.len() + ts.len();
        let n = m + ka.len() + ta.len();
        assert!(n + SLACK <= N);
        let mut q = [const { std::mem::MaybeUninit::<*const i8>::uninit() }; N];
        let q = q.as_mut_ptr() as *mut *const i8;
        list(q, ft, net.fstride, ks);
        list(q.add(ks.len()), th, HALF, ts);
        list(q.add(m), ft, net.fstride, ka);
        list(q.add(m + ka.len()), th, HALF, ta);
        if net.ftres {
            for l in [ks, ka] {
                for &x in l {
                    _mm_prefetch::<_MM_HINT_T0>(ft.add(x as usize * net.fstride + HALF));
                }
            }
        }
        let (q, ahead) = (std::slice::from_raw_parts(q, n), crate::pf::get().has(crate::pf::F_PFINT));
        #[cfg(simd_native)]
        if !net.zmul {
            return all::<THC, false>(io, q, m, ahead, || {});
        }
        all::<THC, true>(io, q, m, ahead, || {});
    }
    #[cold]
    #[inline(never)]
    unsafe fn run_max<const THC: bool>(net: &FastNet, io: Io, ks: &[u32], ka: &[u32], ts: &[u32], ta: &[u32]) {
        run::<MAX, THC>(net, io, ks, ka, ts, ta);
    }
    #[inline(always)]
    pub unsafe fn tiles(net: &FastNet, dst: *mut i16, src: *const i16, hs: *const i16, ha: *const i16, ks: &[u32], ka: &[u32], ts: &[u32], ta: &[u32]) {
        let io = Io { src, hs, ha, t: std::ptr::null_mut(), h: std::ptr::null(), dst };
        let tot = ks.len() + ka.len() + ts.len() + ta.len() + SLACK;
        if tot <= 64 {
            run::<64, false>(net, io, ks, ka, ts, ta);
        } else if tot <= MED {
            run::<MED, false>(net, io, ks, ka, ts, ta);
        } else {
            run_max::<false>(net, io, ks, ka, ts, ta);
        }
        if net.ftres {
            res_fix(net, dst, ks, ka);
        }
    }
    #[inline(always)]
    pub unsafe fn thc(net: &FastNet, dst: *mut i16, h: *const i16, t: *mut i16, fresh: bool, ts: &[u32], ta: &[u32]) {
        let n = std::ptr::null();
        let io = Io { src: if fresh { n } else { t }, hs: n, ha: n, t, h, dst };
        let tot = ts.len() + ta.len() + SLACK;
        if tot <= 64 {
            run::<64, true>(net, io, &[], &[], ts, ta);
        } else if tot <= MED {
            run::<MED, true>(net, io, &[], &[], ts, ta);
        } else {
            run_max::<true>(net, io, &[], &[], ts, ta);
        }
    }

}

#[inline(always)]
unsafe fn pf_range_fast<const FAST_PF: bool>(hint: crate::pf::Hint, step: usize, base: *const i8, start: usize, end: usize) {
    if FAST_PF {
        let mut o = start;
        while o < end {
            _mm_prefetch::<_MM_HINT_T0>(base.add(o));
            o += 64;
        }
    } else {
        crate::pf::emit_range(hint, step, base, start, end);
    }
}

#[inline(always)]
unsafe fn pf_tile_fast<const FAST_PF: bool>(hint: crate::pf::Hint, step: usize, p: *const i8, bytes: usize) {
    if FAST_PF {
        if bytes == 192 {
            _mm_prefetch::<_MM_HINT_T0>(p);
            _mm_prefetch::<_MM_HINT_T0>(p.add(64));
            _mm_prefetch::<_MM_HINT_T0>(p.add(128));
        } else {
            let mut o = 0;
            while o < bytes {
                _mm_prefetch::<_MM_HINT_T0>(p.add(o));
                o += 64;
            }
        }
    } else {
        crate::pf::emit_tile(hint, step, p, bytes);
    }
}

#[inline(always)]
fn pf_is_fast(pfp: crate::pf::PfProfile, step: usize) -> bool {
    step == 64 && pfp.thr == crate::pf::Hint::T0 && (!pfp.has(crate::pf::F_PFINT) || pfp.ft == crate::pf::Hint::T0)
}

#[inline(always)]
fn pf_is_fast_ft(pfp: crate::pf::PfProfile, step: usize) -> bool {
    step == 64 && pfp.ft == crate::pf::Hint::T0
}

unsafe fn tiles<const FT8: bool, const FAST_PF: bool>(
    net: &FastNet,
    dst: *mut i16,
    src: *const i16,
    hs: *const i16,
    ha: *const i16,
    ks: &[u32],
    ka: &[u32],
    ts: &[u32],
    ta: &[u32],
) {
    let f8 = net.ft_i8.ptr() as *const i8;
    let fs = net.fstride;
    let f16 = net.ft_i16.ptr() as *const i16;
    let th = net.thr.ptr() as *const i8;
    let pfp = crate::pf::get();
    let pf_step = crate::pf::line_step();
    let thr_st = pfp.has(crate::pf::F_THR_STREAM);
    let do_pfint = pfp.has(crate::pf::F_PFINT);
    let do_tspfn = pfp.has(crate::pf::F_TS_PF_NEXT);
    #[cfg(any(simd_native, simd_x2))]
    if SPAIR {
        return sp::tiles(net, dst, src, hs, ha, ks, ka, ts, ta);
    }
    let h_ft = pfp.ft;
    let h_thr = pfp.thr;
    for tile in 0..NTILE {
        let o = tile * TR * 32;
        let (q0, q1) = if HALF >= 2048 {
            (o + TR * 32, if tile + 1 < NTILE { o + 2 * TR * 32 } else { 0 })
        } else if tile == 0 {
            (TR * 32, HALF)
        } else {
            (0, 0)
        };
        let mut r = [_mm512_setzero_si512(); TR];
        for k in 0..TR {
            r[k] = ld(src.add(o + 32 * k));
        }
        if !hs.is_null() {
            for k in 0..TR {
                r[k] = _mm512_sub_epi16(r[k], ld(hs.add(o + 32 * k)));
            }
        }
        if !ha.is_null() {
            for k in 0..TR {
                r[k] = _mm512_add_epi16(r[k], ld(ha.add(o + 32 * k)));
            }
        }
        for &x in ks {
            if FT8 {
                let p = f8.add(x as usize * fs + o);
                if do_pfint {
                    if q0 < q1 {
                        pf_tile_fast::<FAST_PF>(h_ft, pf_step, p.add(TR * 32), TR * 32);
                    } else if tile + 1 == NTILE && net.ftres {
                        _mm_prefetch::<_MM_HINT_T0>(p.add(TR * 32));
                    }
                }
                for k in 0..TR {
                    r[k] = _mm512_sub_epi16(r[k], ld8(p.add(32 * k)));
                }
            } else {
                let p = f16.add(x as usize * HALF + o);
                for k in 0..TR {
                    r[k] = _mm512_sub_epi16(r[k], ld(p.add(32 * k)));
                }
            }
        }
        for &x in ka {
            if FT8 {
                let p = f8.add(x as usize * fs + o);
                if do_pfint {
                    if q0 < q1 {
                        pf_tile_fast::<FAST_PF>(h_ft, pf_step, p.add(TR * 32), TR * 32);
                    } else if tile + 1 == NTILE && net.ftres {
                        _mm_prefetch::<_MM_HINT_T0>(p.add(TR * 32));
                    }
                }
                for k in 0..TR {
                    r[k] = _mm512_add_epi16(r[k], ld8(p.add(32 * k)));
                }
            } else {
                let p = f16.add(x as usize * HALF + o);
                for k in 0..TR {
                    r[k] = _mm512_add_epi16(r[k], ld(p.add(32 * k)));
                }
            }
        }
        if TPAIR {
            thr_rows::<false>(&mut r, th, HALF, ts, o, |_| {});
            thr_rows::<true>(&mut r, th, HALF, ta, o, |p| {
                if q0 < q1 && thr_st {
                    pf_range_fast::<FAST_PF>(h_thr, pf_step, p, q0 - o, q1 - o);
                }
            });
        }
        for &x in if TPAIR { &[] } else { ts } {
            let p = th.add(x as usize * HALF + o);
            if do_tspfn && q0 < q1 && thr_st {
                pf_tile_fast::<FAST_PF>(h_thr, pf_step, p.add(TR * 32), TR * 32);
            }
            for k in 0..TR {
                r[k] = _mm512_sub_epi16(r[k], ld8(p.add(32 * k)));
            }
        }
        for &x in if TPAIR { &[] } else { ta } {
            let p = th.add(x as usize * HALF + o);
            if q0 < q1 && thr_st {
                if do_pfint {
                    pf_tile_fast::<FAST_PF>(h_thr, pf_step, p.add(TR * 32), TR * 32);
                } else {
                    pf_range_fast::<FAST_PF>(h_thr, pf_step, p, q0 - o, q1 - o);
                }
            }
            for k in 0..TR {
                r[k] = _mm512_add_epi16(r[k], ld8(p.add(32 * k)));
            }
        }
        for k in 0..TR {
            std::ptr::write_unaligned(dst.add(o + 32 * k) as *mut __m512i, r[k]);
        }
    }
    if FT8 && net.ftres {
        res_fix(net, dst, ks, ka);
    }
}

#[cfg_attr(simd_native, target_feature(enable = "avx512f,avx512bw"))]
unsafe fn thc_tiles<const FAST_PF: bool>(net: &FastNet, dst: *mut i16, h: *const i16, t: *mut i16, fresh: bool, ts: &[u32], ta: &[u32]) {
    let th = net.thr.ptr() as *const i8;
    let pfp = crate::pf::get();
    let pf_step = crate::pf::line_step();
    let thr_st = pfp.has(crate::pf::F_THR_STREAM);
    let h_thr = pfp.thr;
    #[cfg(any(simd_native, simd_x2))]
    if SPAIR {
        return sp::thc(net, dst, h, t, fresh, ts, ta);
    }
    for tile in 0..NTILE {
        let o = tile * TR * 32;
        let mut r = [_mm512_setzero_si512(); TR];
        if !fresh {
            for k in 0..TR {
                r[k] = ld(t.add(o + 32 * k));
            }
        }
        if TPAIR {
        let pf0 = |p: *const i8| {
            if tile == 0 && thr_st {
                pf_range_fast::<FAST_PF>(h_thr, pf_step, p, TR * 32, HALF);
            }
        };
            thr_rows::<true>(&mut r, th, HALF, ta, o, pf0);
            thr_rows::<false>(&mut r, th, HALF, ts, o, |_| {});
        } else {
        for &x in ta {
            let p = th.add(x as usize * HALF + o);
            if tile == 0 && thr_st {
                pf_range_fast::<FAST_PF>(h_thr, pf_step, p, TR * 32, HALF);
            }
            for k in 0..TR {
                r[k] = _mm512_add_epi16(r[k], ld8(p.add(32 * k)));
            }
        }
        for &x in ts {
            let p = th.add(x as usize * HALF + o);
            for k in 0..TR {
                r[k] = _mm512_sub_epi16(r[k], ld8(p.add(32 * k)));
            }
        }
        }
        for k in 0..TR {
            std::ptr::write_unaligned(t.add(o + 32 * k) as *mut __m512i, r[k]);
        }
        for k in 0..TR {
            std::ptr::write_unaligned(dst.add(o + 32 * k) as *mut __m512i, _mm512_add_epi16(r[k], ld(h.add(o + 32 * k))));
        }
    }
}

#[inline(always)]
unsafe fn res_fix(net: &FastNet, dst: *mut i16, ks: &[u32], ka: &[u32]) {
    #[inline(always)]
    unsafe fn one<const NEG: bool>(dst: *mut i16, v: u32) {
        let p = dst.add((v & 0xFFFF) as usize);
        let d = (v >> 16) as i16;
        *p = if NEG { (*p).wrapping_sub(d) } else { (*p).wrapping_add(d) };
    }
    #[inline(always)]
    unsafe fn side<const NEG: bool>(net: &FastNet, dst: *mut i16, l: &[u32]) {
        let f8 = net.ft_i8.ptr() as *const u8;
        let fs = net.fstride;
        for &x in l {
            let hb = f8.add(x as usize * fs + HALF) as *const u32;
            let rk = RES_K;
            for i in 0..rk {
                one::<NEG>(dst, *hb.add(1 + i));
            }
            let h = *hb;
            if h > rk as u32 {
                for i in rk..(h & 255) as usize {
                    one::<NEG>(dst, *hb.add(1 + i));
                }
                if h >> 8 != 0 {
                    let (s0, n) = net.spill_rg[(h >> 8) as usize - 1];
                    for &v in &net.spill[s0 as usize..(s0 + n) as usize] {
                        one::<NEG>(dst, v);
                    }
                }
            }
        }
    }
    side::<true>(net, dst, ks);
    side::<false>(net, dst, ka);
}

#[inline(always)]
unsafe fn pf_ft(base: *const i8, row: usize, tile: usize, lists: &[&[u32]]) {
    let pfp = crate::pf::get();
    let step = crate::pf::line_step();
    if pfp.has(crate::pf::F_FINNY_FLAT) {
        let h = pfp.ft;
        if pf_is_fast_ft(pfp, step) {
            for &x in lists.iter().copied().flatten() {
                pf_tile_fast::<true>(h, step, base.add(x as usize * row), tile);
            }
        } else {
            for &x in lists.iter().copied().flatten() {
                crate::pf::emit_tile(h, step, base.add(x as usize * row), tile);
            }
        }
    } else {
        pf_tm(base, row, tile, lists)
    }
}

#[cold]
#[inline(never)]
unsafe fn pf_tm(base: *const i8, row: usize, tile: usize, lists: &[&[u32]]) {
    let pfp = crate::pf::get();
    let h = pfp.ft;
    let step = crate::pf::line_step();
    let mut t0 = 0;
    if step == 64 && h == crate::pf::Hint::T1 {
        while t0 < row {
            let hi = (t0 + tile).min(row);
            for l in lists {
                for &x in *l {
                    let p = base.add(x as usize * row);
                    let mut o = t0;
                    while o < hi {
                        _mm_prefetch::<_MM_HINT_T1>(p.add(o));
                        o += 64;
                    }
                }
            }
            t0 += tile;
        }
    } else if pf_is_fast_ft(pfp, step) {
        while t0 < row {
            let hi = (t0 + tile).min(row);
            for l in lists {
                for &x in *l {
                    pf_range_fast::<true>(h, step, base.add(x as usize * row), t0, hi);
                }
            }
            t0 += tile;
        }
    } else {
        while t0 < row {
            let hi = (t0 + tile).min(row);
            for l in lists {
                for &x in *l {
                    crate::pf::emit_range(h, step, base.add(x as usize * row), t0, hi);
                }
            }
            t0 += tile;
        }
    }
}

#[inline(always)]
fn ft_rows(net: &FastNet) -> (*const i8, usize, usize) {
    if net.ft8 { (net.ft_i8.ptr() as *const i8, net.fstride, TR * 32) } else { (net.ft_i16.ptr() as *const i8, 2 * HALF, 2 * TR * 32) }
}

#[inline(always)]
unsafe fn apply(net: &FastNet, dst: *mut i16, src: *const i16, hs: *const i16, ha: *const i16, ks: &[u32], ka: &[u32], ts: &[u32], ta: &[u32]) {
    let fast = pf_is_fast(crate::pf::get(), crate::pf::line_step());
    match (net.ft8, fast) {
        (true, true) => tiles::<true, true>(net, dst, src, hs, ha, ks, ka, ts, ta),
        (true, false) => tiles::<true, false>(net, dst, src, hs, ha, ks, ka, ts, ta),
        (false, true) => tiles::<false, true>(net, dst, src, hs, ha, ks, ka, ts, ta),
        (false, false) => tiles::<false, false>(net, dst, src, hs, ha, ks, ka, ts, ta),
    }
}

#[cfg_attr(any(feature = "ngsdc", feature = "dc32"), allow(dead_code))]
#[cfg_attr(simd_native, target_feature(enable = "avx512f,avx512bw,avx512vnni"))]
unsafe fn propagate_fused(net: &FastNet, s: usize, acc: &[[i16; HALF]; 2], stm: Color) -> i32 {
    let zero = _mm512_setzero_si512();
    let one = _mm512_set1_epi16(127);
    let mut t = [_mm512_setzero_si512(); L1];
    let w = net.fc0d_p(s) as *const __m512i;
    for p in 0..2 {
        let a = acc[if p == 0 { stm } else { stm ^ 1 }].as_ptr();
        for j in 0..PAIRS / 64 {
            let s0a = _mm512_slli_epi16::<8>(_mm512_max_epi16(_mm512_min_epi16(ld(a.add(64 * j)), one), zero));
            let s0b = _mm512_slli_epi16::<8>(_mm512_max_epi16(_mm512_min_epi16(ld(a.add(64 * j + 32)), one), zero));
            let h1a = _mm512_min_epi16(ld(a.add(PAIRS + 64 * j)), one);
            let h1b = _mm512_min_epi16(ld(a.add(PAIRS + 64 * j + 32)), one);
            let x = _mm512_packus_epi16(
                _mm512_mulhi_epi16(s0a, _mm512_add_epi16(h1a, h1a)),
                _mm512_mulhi_epi16(s0b, _mm512_add_epi16(h1b, h1b)),
            );
            let wv = w.add((p * (PAIRS / 64) + j) * L1);
            for o in 0..L1 {
                t[o] = _mm512_dpbusd_epi32(t[o], x, _mm512_load_si512(wv.add(o) as *const _));
            }
        }
    }
    let mut b2 = [zero; 8];
    for i in 0..8 {
        b2[i] = _mm512_add_epi32(_mm512_unpacklo_epi32(t[2 * i], t[2 * i + 1]), _mm512_unpackhi_epi32(t[2 * i], t[2 * i + 1]));
    }
    let mut c2 = [zero; 4];
    for i in 0..4 {
        c2[i] = _mm512_add_epi32(_mm512_unpacklo_epi64(b2[2 * i], b2[2 * i + 1]), _mm512_unpackhi_epi64(b2[2 * i], b2[2 * i + 1]));
    }
    let mut d2 = [zero; 2];
    for i in 0..2 {
        d2[i] = _mm512_add_epi32(_mm512_shuffle_i32x4::<0x88>(c2[2 * i], c2[2 * i + 1]), _mm512_shuffle_i32x4::<0xDD>(c2[2 * i], c2[2 * i + 1]));
    }
    let h = _mm512_add_epi32(_mm512_shuffle_i32x4::<0x88>(d2[0], d2[1]), _mm512_shuffle_i32x4::<0xDD>(d2[0], d2[1]));
    let h = _mm512_add_epi32(h, std::ptr::read_unaligned(net.b0[s].as_ptr() as *const __m512i));
    tail(net, s, h)
}

#[cfg_attr(any(feature = "ngsdc", feature = "dc32"), allow(dead_code))]
#[cfg_attr(simd_native, target_feature(enable = "avx512f,avx512bw,avx512vl,avx512vnni"))]
unsafe fn propagate_sparse(net: &FastNet, s: usize, acc: &[[i16; HALF]; 2], stm: Color) -> i32 {
    #[repr(C, align(64))]
    struct Xb([u8; HALF]);
    let zero = _mm512_setzero_si512();
    let one = _mm512_set1_epi16(127);
    let mut xb = std::mem::MaybeUninit::<Xb>::uninit();
    let xp = xb.as_mut_ptr() as *mut u8;
    let mut idx = std::mem::MaybeUninit::<[u16; HALF / 4 + 16]>::uninit();
    let ip = idx.as_mut_ptr() as *mut u16;
    let mut n = 0usize;
    let mut base = _mm512_setr_epi32(0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15);
    let inc = _mm512_set1_epi32(16);
    for p in 0..2 {
        let a = acc[if p == 0 { stm } else { stm ^ 1 }].as_ptr();
        for j in 0..PAIRS / 64 {
            let s0a = _mm512_slli_epi16::<8>(_mm512_max_epi16(_mm512_min_epi16(ld(a.add(64 * j)), one), zero));
            let s0b = _mm512_slli_epi16::<8>(_mm512_max_epi16(_mm512_min_epi16(ld(a.add(64 * j + 32)), one), zero));
            let h1a = _mm512_min_epi16(ld(a.add(PAIRS + 64 * j)), one);
            let h1b = _mm512_min_epi16(ld(a.add(PAIRS + 64 * j + 32)), one);
            let x = _mm512_packus_epi16(
                _mm512_mulhi_epi16(s0a, _mm512_add_epi16(h1a, h1a)),
                _mm512_mulhi_epi16(s0b, _mm512_add_epi16(h1b, h1b)),
            );
            _mm512_store_si512(xp.add(64 * (p * (PAIRS / 64) + j)) as *mut _, x);
            let m = _mm512_test_epi32_mask(x, x);
            _mm256_storeu_si256(ip.add(n) as *mut _, _mm512_cvtepi32_epi16(_mm512_maskz_compress_epi32(m, base)));
            n += m.count_ones() as usize;
            base = _mm512_add_epi32(base, inc);
        }
    }
    let t32 = xp as *const i32;
    let w = net.fc0d_p(s);
    let wl = |k: usize| _mm512_load_si512(w.add(64 * k) as *const _);
    let (mut a0, mut a1, mut a2, mut a3) = (zero, zero, zero, zero);
    let mut i = 0;
    while i + 4 <= n {
        let (k0, k1, k2, k3) = (*ip.add(i) as usize, *ip.add(i + 1) as usize, *ip.add(i + 2) as usize, *ip.add(i + 3) as usize);
        a0 = _mm512_dpbusd_epi32(a0, _mm512_set1_epi32(*t32.add(k0)), wl(k0));
        a1 = _mm512_dpbusd_epi32(a1, _mm512_set1_epi32(*t32.add(k1)), wl(k1));
        a2 = _mm512_dpbusd_epi32(a2, _mm512_set1_epi32(*t32.add(k2)), wl(k2));
        a3 = _mm512_dpbusd_epi32(a3, _mm512_set1_epi32(*t32.add(k3)), wl(k3));
        i += 4;
    }
    while i < n {
        let k = *ip.add(i) as usize;
        a0 = _mm512_dpbusd_epi32(a0, _mm512_set1_epi32(*t32.add(k)), wl(k));
        i += 1;
    }
    let h = _mm512_add_epi32(_mm512_add_epi32(a0, a1), _mm512_add_epi32(a2, a3));
    let h = _mm512_add_epi32(h, std::ptr::read_unaligned(net.b0[s].as_ptr() as *const __m512i));
    tail(net, s, h)
}

#[cfg(any(feature = "ngsdc", feature = "dc32"))]
#[cfg_attr(simd_native, target_feature(enable = "avx512f,avx512bw,avx512vl,avx512vnni"))]
unsafe fn propagate_dc(net: &FastNet, s: usize, acc: &[[i16; HALF]; 2], stm: Color) -> i32 {
    const { assert!(L1 == 32) };
    #[repr(C, align(64))]
    struct Xb([u8; HALF]);
    let zero = _mm512_setzero_si512();
    let one = _mm512_set1_epi16(127);
    let mut xb = std::mem::MaybeUninit::<Xb>::uninit();
    let xp = xb.as_mut_ptr() as *mut u8;
    let mut idx = std::mem::MaybeUninit::<[u16; HALF / 4 + 16]>::uninit();
    let ip = idx.as_mut_ptr() as *mut u16;
    let mut n = 0usize;
    let mut base = _mm512_setr_epi32(0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15);
    let inc = _mm512_set1_epi32(16);
    for p in 0..2 {
        let a = acc[if p == 0 { stm } else { stm ^ 1 }].as_ptr();
        for j in 0..PAIRS / 64 {
            let s0a = _mm512_slli_epi16::<8>(_mm512_max_epi16(_mm512_min_epi16(ld(a.add(64 * j)), one), zero));
            let s0b = _mm512_slli_epi16::<8>(_mm512_max_epi16(_mm512_min_epi16(ld(a.add(64 * j + 32)), one), zero));
            let h1a = _mm512_min_epi16(ld(a.add(PAIRS + 64 * j)), one);
            let h1b = _mm512_min_epi16(ld(a.add(PAIRS + 64 * j + 32)), one);
            let x = _mm512_packus_epi16(
                _mm512_mulhi_epi16(s0a, _mm512_add_epi16(h1a, h1a)),
                _mm512_mulhi_epi16(s0b, _mm512_add_epi16(h1b, h1b)),
            );
            _mm512_store_si512(xp.add(64 * (p * (PAIRS / 64) + j)) as *mut _, x);
            let m = _mm512_test_epi32_mask(x, x);
            _mm256_storeu_si256(ip.add(n) as *mut _, _mm512_cvtepi32_epi16(_mm512_maskz_compress_epi32(m, base)));
            n += m.count_ones() as usize;
            base = _mm512_add_epi32(base, inc);
        }
    }
    let t32 = xp as *const i32;
    let w = net.fc0d_p(s);
    let wl = |k: usize, h: usize| _mm512_load_si512(w.add(128 * k + 64 * h) as *const _);
    let (mut a0, mut a1, mut b0, mut b1) = (zero, zero, zero, zero);
    let mut i = 0;
    while i + 2 <= n {
        let (k0, k1) = (*ip.add(i) as usize, *ip.add(i + 1) as usize);
        let (x0, x1) = (_mm512_set1_epi32(*t32.add(k0)), _mm512_set1_epi32(*t32.add(k1)));
        a0 = _mm512_dpbusd_epi32(a0, x0, wl(k0, 0));
        b0 = _mm512_dpbusd_epi32(b0, x0, wl(k0, 1));
        a1 = _mm512_dpbusd_epi32(a1, x1, wl(k1, 0));
        b1 = _mm512_dpbusd_epi32(b1, x1, wl(k1, 1));
        i += 2;
    }
    if i < n {
        let k = *ip.add(i) as usize;
        let x = _mm512_set1_epi32(*t32.add(k));
        a0 = _mm512_dpbusd_epi32(a0, x, wl(k, 0));
        b0 = _mm512_dpbusd_epi32(b0, x, wl(k, 1));
    }
    let mut h0 = [0i32; L1];
    _mm512_storeu_si512(h0.as_mut_ptr() as *mut __m512i, _mm512_add_epi32(a0, a1));
    _mm512_storeu_si512(h0.as_mut_ptr().add(16) as *mut __m512i, _mm512_add_epi32(b0, b1));
    let b = net.b0.get_unchecked(s);
    for o in 0..L1 {
        h0[o] = h0[o].wrapping_add(b[o]);
    }
    dc_tail(net.stacks.get_unchecked(s), &h0)
}

#[cfg(all(not(simd_native), simd_x2, any(feature = "ngsdc", feature = "dc32")))]
#[inline]
unsafe fn propagate_dc_x2(net: &FastNet, s: usize, acc: &[[i16; HALF]; 2], stm: Color) -> i32 {
    use core::arch::x86_64::*;
    const { assert!(L1 == 32 && L1P == 64 && L2 % 32 == 0 && L3IN == 64 + 2 * L2) };
    #[repr(C, align(64))]
    struct Xb([u8; HALF + 64]);
    #[repr(C, align(16))]
    struct Idx8([[u16; 8]; 256]);
    static IDX8: Idx8 = {
        let mut t = [[0u16; 8]; 256];
        let mut m = 0;
        while m < 256 {
            let (mut k, mut i) = (0, 0);
            while i < 8 {
                if (m >> i) & 1 != 0 {
                    t[m][k] = i as u16;
                    k += 1;
                }
                i += 1;
            }
            m += 1;
        }
        Idx8(t)
    };
    let z = _mm256_setzero_si256();
    let one = _mm256_set1_epi16(127);
    let ones16 = _mm256_set1_epi16(1);
    let mut xb = std::mem::MaybeUninit::<Xb>::uninit();
    let xp = xb.as_mut_ptr() as *mut u8;
    let mut ia = std::mem::MaybeUninit::<[u16; HALF / 4 + 16]>::uninit();
    let mut ib = std::mem::MaybeUninit::<[u16; HALF / 4 + 16]>::uninit();
    let (pa, pb) = (ia.as_mut_ptr() as *mut u16, ib.as_mut_ptr() as *mut u16);
    let (mut na, mut nb) = (0usize, 0usize);
    let cls = net.dcls.get_unchecked(s);
    let (mut base, binc) = (_mm_setzero_si128(), _mm_set1_epi16(8));
    let mut wide = z;
    let mut v = 0usize;
    for p in 0..2 {
        let a = acc[if p == 0 { stm } else { stm ^ 1 }].as_ptr();
        let l = |o: usize| _mm256_load_si256(a.add(o) as *const __m256i);
        let mul = |o: usize| {
            let s0 = _mm256_slli_epi16::<8>(_mm256_max_epi16(_mm256_min_epi16(l(o), one), z));
            let h1 = _mm256_min_epi16(l(PAIRS + o), one);
            _mm256_mulhi_epi16(s0, _mm256_add_epi16(h1, h1))
        };
        for j in 0..PAIRS / 64 {
            for h in 0..2 {
                let x = _mm256_packus_epi16(mul(64 * j + 16 * h), mul(64 * j + 32 + 16 * h));
                _mm256_store_si256(xp.add(32 * v) as *mut __m256i, x);
                wide = _mm256_or_si256(wide, x);
                let m = !(_mm256_movemask_ps(_mm256_castsi256_ps(_mm256_cmpeq_epi32(x, z))) as usize) & 0xFF;
                let c = *cls.get_unchecked(v) as usize;
                let (ma, mb) = (m & c, m & !c);
                _mm_storeu_si128(pa.add(na) as *mut __m128i, _mm_add_epi16(_mm_load_si128(IDX8.0.as_ptr().add(ma) as *const __m128i), base));
                na += ma.count_ones() as usize;
                _mm_storeu_si128(pb.add(nb) as *mut __m128i, _mm_add_epi16(_mm_load_si128(IDX8.0.as_ptr().add(mb) as *const __m128i), base));
                nb += mb.count_ones() as usize;
                base = _mm_add_epi16(base, binc);
                v += 1;
            }
        }
    }
    if _mm256_movemask_epi8(wide) != 0 {
        return propagate_dc(net, s, acc, stm);
    }
    *(xp.add(HALF) as *mut u32) = 0;
    _mm_storeu_si128(pa.add(na) as *mut __m128i, _mm_set1_epi16((HALF / 4) as i16));
    let w = net.fc0d_p(s);
    let t32 = xp as *const i32;
    let b = net.b0.get_unchecked(s).as_ptr() as *const __m256i;
    let mut sum = [_mm256_loadu_si256(b), _mm256_loadu_si256(b.add(1)), _mm256_loadu_si256(b.add(2)), _mm256_loadu_si256(b.add(3))];
    macro_rules! prod {
        ($k:expr, $q:expr) => {{
            let k = $k as usize;
            _mm256_maddubs_epi16(_mm256_set1_epi32(*t32.add(k)), _mm256_load_si256(w.add(128 * k + 32 * $q) as *const __m256i))
        }};
    }
    let mut i = 0;
    while i < na {
        let mut t = [prod!(*pa.add(i), 0), prod!(*pa.add(i), 1), prod!(*pa.add(i), 2), prod!(*pa.add(i), 3)];
        for c in 1..8 {
            let k = *pa.add(i + c);
            t = [_mm256_add_epi16(t[0], prod!(k, 0)), _mm256_add_epi16(t[1], prod!(k, 1)), _mm256_add_epi16(t[2], prod!(k, 2)), _mm256_add_epi16(t[3], prod!(k, 3))];
        }
        for q in 0..4 {
            sum[q] = _mm256_add_epi32(sum[q], _mm256_madd_epi16(t[q], ones16));
        }
        i += 8;
    }
    for i in 0..nb {
        let k = *pb.add(i);
        sum = [
            _mm256_add_epi32(sum[0], _mm256_madd_epi16(prod!(k, 0), ones16)),
            _mm256_add_epi32(sum[1], _mm256_madd_epi16(prod!(k, 1), ones16)),
            _mm256_add_epi32(sum[2], _mm256_madd_epi16(prod!(k, 2), ones16)),
            _mm256_add_epi32(sum[3], _mm256_madd_epi16(prod!(k, 3), ones16)),
        ];
    }
    let act = |v: [__m256i; 4]| {
        let sq = |x| {
            let m = _mm256_min_epu32(_mm256_abs_epi32(x), _mm256_set1_epi32(8191));
            _mm256_srli_epi32::<19>(_mm256_madd_epi16(m, m))
        };
        let lin = |x| _mm256_srai_epi32::<6>(x);
        let pk = |a, b, c, d| {
            let x = _mm256_packs_epi16(_mm256_packs_epi32(a, b), _mm256_packs_epi32(c, d));
            _mm256_permutevar8x32_epi32(_mm256_max_epi8(x, _mm256_setzero_si256()), _mm256_setr_epi32(0, 4, 1, 5, 2, 6, 3, 7))
        };
        (pk(sq(v[0]), sq(v[1]), sq(v[2]), sq(v[3])), pk(lin(v[0]), lin(v[1]), lin(v[2]), lin(v[3])))
    };
    #[repr(C, align(64))]
    struct Tb([u8; L3IN]);
    let mut tb = std::mem::MaybeUninit::<Tb>::uninit();
    let tp = tb.as_mut_ptr() as *mut u8;
    let (x0, x1) = act(sum);
    _mm256_store_si256(tp as *mut __m256i, x0);
    _mm256_store_si256(tp.add(32) as *mut __m256i, x1);
    let st = net.stacks.get_unchecked(s);
    let w1 = w.add(L1 * HALF);
    let g = tp as *const i32;
    for h in 0..L2 / 32 {
        let b = (st.b1.as_ptr() as *const __m256i).add(4 * h);
        let mut y = [_mm256_loadu_si256(b), _mm256_loadu_si256(b.add(1)), _mm256_loadu_si256(b.add(2)), _mm256_loadu_si256(b.add(3))];
        for j in 0..L1P / 4 {
            let x = _mm256_set1_epi32(*g.add(j));
            let c = w1.add(4 * L2 * j + 128 * h) as *const __m256i;
            for q in 0..4 {
                y[q] = _mm256_add_epi32(y[q], _mm256_madd_epi16(_mm256_maddubs_epi16(x, _mm256_load_si256(c.add(q))), ones16));
            }
        }
        let (a, l) = act(y);
        _mm256_store_si256(tp.add(64 + 32 * h) as *mut __m256i, a);
        _mm256_store_si256(tp.add(64 + L2 + 32 * h) as *mut __m256i, l);
    }
    let w2 = w1.add(L2 * L1P);
    let mut o = z;
    for j in 0..L3IN / 32 {
        let p = _mm256_maddubs_epi16(_mm256_load_si256(tp.add(32 * j) as *const __m256i), _mm256_loadu_si256(w2.add(32 * j) as *const __m256i));
        o = _mm256_add_epi32(o, _mm256_madd_epi16(p, ones16));
    }
    let o = _mm_add_epi32(_mm256_castsi256_si128(o), _mm256_extracti128_si256::<1>(o));
    let o = _mm_add_epi32(o, _mm_shuffle_epi32::<0b01_00_11_10>(o));
    let o = _mm_add_epi32(o, _mm_shuffle_epi32::<0b10_11_00_01>(o));
    st.b2 + _mm_cvtsi128_si32(o) + _mm256_extract_epi32::<6>(sum[3]) - _mm256_extract_epi32::<7>(sum[3])
}

#[cfg(all(not(simd_native), simd_x2))]
fn avx_vnni() -> bool {
    std::arch::is_x86_feature_detected!("avxvnni") && (cfg!(feature = "tournament") || std::env::var_os("CYF_NOVNNI").is_none())
}

#[cfg(any(simd_native, simd_x2))]
#[inline(always)]
unsafe fn act256(a: *const i16, j: usize) -> __m512i {
    use core::arch::x86_64::*;
    let (z, one) = (_mm256_setzero_si256(), _mm256_set1_epi16(127));
    let f = |o: usize| {
        let l = |i: usize| _mm256_loadu_si256(a.add(64 * j + 16 * o + i) as *const __m256i);
        #[cfg(simd_native)]
        let s = _mm256_min_epu8(_mm256_packus_epi16(l(0), l(32)), _mm256_set1_epi8(127));
        #[cfg(not(simd_native))]
        let s = _mm256_max_epi8(_mm256_packs_epi16(l(0), l(32)), z);
        let (h0, h1) = (_mm256_min_epi16(l(PAIRS), one), _mm256_min_epi16(l(PAIRS + 32), one));
        _mm256_packus_epi16(
            _mm256_mulhi_epi16(_mm256_unpacklo_epi8(z, s), _mm256_add_epi16(h0, h0)),
            _mm256_mulhi_epi16(_mm256_unpackhi_epi8(z, s), _mm256_add_epi16(h1, h1)),
        )
    };
    #[cfg(simd_native)]
    { _mm512_inserti64x4::<1>(_mm512_castsi256_si512(f(0)), f(1)) }
    #[cfg(not(simd_native))]
    { std::mem::transmute([f(0), f(1)]) }
}

#[cfg(simd_native)]
fn zmul() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        match std::env::var("CYF_ZMUL").as_deref() {
            Ok("0") => false,
            Ok("1") => true,
            _ => !(0..3).all(|_| unsafe { zmul_cost() > 1.04 }),
        }
    })
}

#[cfg(simd_native)]
#[cold]
unsafe fn zmul_cost() -> f64 {
    use core::arch::{asm, x86_64::*};
    const T: u64 = 5_000_000;
    let time = |mul: bool| {
        let mut v = Vec::with_capacity(1 << 13);
        let (s, mut x) = (_rdtsc(), 1u64);
        loop {
            let z = _mm512_set1_epi16(x as i16);
            let y = if mul { _mm512_madd_epi16(z, z) } else { _mm512_add_epi16(z, z) };
            asm!("/* {0} */", in(zmm_reg) y, options(nomem, nostack, preserves_flags));
            let a = _rdtsc();
            asm!("2:", "imul {x}, {x}, 3", "imul {x}, {x}, 3", "imul {x}, {x}, 3", "imul {x}, {x}, 3", "dec {n:e}", "jnz 2b",
                x = inout(reg) x, n = inout(reg) 250u32 => _, options(nomem, nostack));
            let b = _rdtsc();
            if b - s > T {
                v.push(b - a);
            }
            if b - s > 2 * T {
                break;
            }
        }
        v.sort_unstable();
        v[v.len() / 2] as f64
    };
    let mut r: [f64; 5] = std::array::from_fn(|_| {
        let a = time(false);
        time(true) / a
    });
    r.sort_by(f64::total_cmp);
    r[2]
}

#[cfg(all(not(simd_native), simd_x2))]
#[cfg_attr(any(feature = "ngsdc", feature = "dc32"), allow(dead_code))]
#[target_feature(enable = "avx2,avxvnni")]
unsafe fn fc0_vnni(t: *const i32, w: *const i8, p: *const u16, n: usize) -> [core::arch::x86_64::__m256i; 2] {
    use core::arch::x86_64::*;
    let z = _mm256_setzero_si256();
    let ([mut a0, mut a1, mut a2, mut a3], [mut b0, mut b1, mut b2, mut b3]) = ([z; 4], [z; 4]);
    macro_rules! dp {
        ($k:expr, $a:ident, $b:ident) => {{
            let k = $k as usize;
            let (x, r) = (_mm256_set1_epi32(*t.add(k)), w.add(64 * k) as *const __m256i);
            $a = _mm256_dpbusd_avx_epi32($a, x, _mm256_load_si256(r));
            $b = _mm256_dpbusd_avx_epi32($b, x, _mm256_load_si256(r.add(1)));
        }};
    }
    let mut i = 0;
    while i < n {
        dp!(*p.add(i), a0, b0);
        dp!(*p.add(i + 1), a1, b1);
        dp!(*p.add(i + 2), a2, b2);
        dp!(*p.add(i + 3), a3, b3);
        i += 4;
    }
    let sum = |a, b, c, d| _mm256_add_epi32(_mm256_add_epi32(a, b), _mm256_add_epi32(c, d));
    [sum(a0, a1, a2, a3), sum(b0, b1, b2, b3)]
}

#[cfg(all(not(simd_native), simd_x2))]
#[cfg_attr(any(feature = "ngsdc", feature = "dc32"), allow(dead_code))]
#[cold]
#[inline(never)]
unsafe fn propagate_sparse8_vnni(net: &FastNet, s: usize, acc: &[[i16; HALF]; 2], stm: Color) -> i32 {
    use core::arch::x86_64::{
        __m128i, __m256i, _mm_add_epi16, _mm_load_si128, _mm_set1_epi16, _mm_setzero_si128, _mm_storeu_si128,
        _mm256_castsi256_ps, _mm256_cmpeq_epi32, _mm256_movemask_ps, _mm256_setzero_si256,
    };
    #[repr(C, align(64))]
    struct Xb([u8; HALF + 64]);
    #[repr(C, align(16))]
    struct Idx8([[u16; 8]; 256]);
    static IDX8: Idx8 = {
        let mut t = [[0u16; 8]; 256];
        let mut m = 0;
        while m < 256 {
            let mut k = 0;
            let mut i = 0;
            while i < 8 {
                if (m >> i) & 1 != 0 {
                    t[m][k] = i as u16;
                    k += 1;
                }
                i += 1;
            }
            m += 1;
        }
        Idx8(t)
    };
    let zero = _mm512_setzero_si512();
    let one = _mm512_set1_epi16(127);
    let mut xb = std::mem::MaybeUninit::<Xb>::uninit();
    let xp = xb.as_mut_ptr() as *mut u8;
    let mut idx = std::mem::MaybeUninit::<[u16; HALF / 4 + 24]>::uninit();
    let ip = idx.as_mut_ptr() as *mut u16;
    let (mut bvec, binc, z256) = (_mm_setzero_si128(), _mm_set1_epi16(8), _mm256_setzero_si256());
    let mut n8 = 0usize;
    let mk = |a: *const i16, j: usize| {
        let s0a = _mm512_slli_epi16::<8>(_mm512_max_epi16(_mm512_min_epi16(ld(a.add(64 * j)), one), zero));
        let s0b = _mm512_slli_epi16::<8>(_mm512_max_epi16(_mm512_min_epi16(ld(a.add(64 * j + 32)), one), zero));
        let h1a = _mm512_min_epi16(ld(a.add(PAIRS + 64 * j)), one);
        let h1b = _mm512_min_epi16(ld(a.add(PAIRS + 64 * j + 32)), one);
        _mm512_packus_epi16(_mm512_mulhi_epi16(s0a, _mm512_add_epi16(h1a, h1a)), _mm512_mulhi_epi16(s0b, _mm512_add_epi16(h1b, h1b)))
    };
    for p in 0..2 {
        let a = acc[if p == 0 { stm } else { stm ^ 1 }].as_ptr();
        for jj in 0..PAIRS / 128 {
            let j = 2 * jj;
            let x0 = mk(a, j);
            let x1 = mk(a, j + 1);
            let o = 64 * (p * (PAIRS / 64) + j);
            _mm512_store_si512(xp.add(o) as *mut _, x0);
            _mm512_store_si512(xp.add(o + 64) as *mut _, x1);
            let y: [__m256i; 4] = std::mem::transmute([x0, x1]);
            for h in 0..4 {
                let m = (!(_mm256_movemask_ps(_mm256_castsi256_ps(_mm256_cmpeq_epi32(y[h], z256))) as u32)) & 0xFF;
                let idx_v = _mm_load_si128(IDX8.0.as_ptr().add(m as usize) as *const __m128i);
                _mm_storeu_si128(ip.add(n8) as *mut __m128i, _mm_add_epi16(idx_v, bvec));
                n8 += m.count_ones() as usize;
                bvec = _mm_add_epi16(bvec, binc);
            }
        }
    }
    *(xp.add(HALF) as *mut u32) = 0;
    *(ip.add(n8) as *mut [u16; 8]) = [(HALF / 4) as u16; 8];
    let h: __m512i = std::mem::transmute::<[__m256i; 2], __m512i>(fc0_vnni(xp as *const i32, net.fc0d_p(s), ip, (n8 + 3) & !3));
    let h = _mm512_add_epi32(h, std::ptr::read_unaligned(net.b0[s].as_ptr() as *const __m512i));
    tail(net, s, h)
}

#[cfg_attr(any(feature = "ngsdc", feature = "dc32"), allow(dead_code))]
#[cfg_attr(simd_native, target_feature(enable = "avx512f,avx512bw,avx512vl,avx512vnni,avx512vbmi2"))]
unsafe fn propagate_sparse8(net: &FastNet, s: usize, acc: &[[i16; HALF]; 2], stm: Color) -> i32 {
    #[cfg(all(not(simd_native), simd_x2))]
    if net.vnni {
        return propagate_sparse8_vnni(net, s, acc, stm);
    }
    #[repr(C, align(64))]
    struct Xb([u8; HALF + 64]);
    #[cfg(not(all(not(simd_native), simd_x2)))]
    #[repr(C, align(64))]
    struct I16([u16; 32]);
    #[cfg(not(all(not(simd_native), simd_x2)))]
    const IOTA: I16 = I16([0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27, 28, 29, 30, 31]);
    let zero = _mm512_setzero_si512();
    #[cfg(not(all(not(simd_native), simd_x2)))]
    let one = _mm512_set1_epi16(127);
    let mut xb = std::mem::MaybeUninit::<Xb>::uninit();
    let xp = xb.as_mut_ptr() as *mut u8;
    #[cfg(all(not(simd_native), simd_x2))]
    const IDX_CAP: usize = HALF / 4 + 24;
    #[cfg(not(all(not(simd_native), simd_x2)))]
    const IDX_CAP: usize = HALF / 4 + 32;
    let mut idx = std::mem::MaybeUninit::<[u16; IDX_CAP]>::uninit();
    let ip = idx.as_mut_ptr() as *mut u16;
    #[cfg(not(all(not(simd_native), simd_x2)))]
    let mut n = 0usize;
    #[cfg(not(simd_native))]
    let mut wide = zero;
    #[cfg(not(all(not(simd_native), simd_x2)))]
    let mut base = _mm512_load_si512(IOTA.0.as_ptr() as *const _);
    #[cfg(not(all(not(simd_native), simd_x2)))]
    let inc = _mm512_set1_epi16(32);
    #[cfg(all(not(simd_native), simd_x2))]
    #[repr(C, align(8))]
    struct Idx8([[u8; 8]; 256]);
    #[cfg(all(not(simd_native), simd_x2))]
    static IDX8: Idx8 = {
        let mut t = [[0u8; 8]; 256];
        let mut m = 0;
        while m < 256 {
            let mut k = 0;
            let mut i = 0;
            while i < 8 {
                if (m >> i) & 1 != 0 {
                    t[m][k] = i as u8;
                    k += 1;
                }
                i += 1;
            }
            m += 1;
        }
        Idx8(t)
    };
    #[cfg(all(not(simd_native), simd_x2))]
    let (mut bvec, binc, z256) = unsafe {
        use core::arch::x86_64::*;
        (_mm_setzero_si128(), _mm_set1_epi16(8), _mm256_setzero_si256())
    };
    #[cfg(all(not(simd_native), simd_x2))]
    let (cut8, cut4, o4, o1) = (net.fc0_cut8, net.fc0_cut4, 64 * net.fc0_cut8 + 8, 64 * net.fc0_cut4 + 16);
    #[cfg(all(not(simd_native), simd_x2))]
    let (mut n8, mut n4, mut n1) = (0usize, 0usize, 0usize);
    #[cfg(not(all(not(simd_native), simd_x2)))]
    let mk = |a: *const i16, j: usize| {
        let s0a = _mm512_slli_epi16::<8>(_mm512_max_epi16(_mm512_min_epi16(ld(a.add(64 * j)), one), zero));
        let s0b = _mm512_slli_epi16::<8>(_mm512_max_epi16(_mm512_min_epi16(ld(a.add(64 * j + 32)), one), zero));
        let h1a = _mm512_min_epi16(ld(a.add(PAIRS + 64 * j)), one);
        let h1b = _mm512_min_epi16(ld(a.add(PAIRS + 64 * j + 32)), one);
        _mm512_packus_epi16(_mm512_mulhi_epi16(s0a, _mm512_add_epi16(h1a, h1a)), _mm512_mulhi_epi16(s0b, _mm512_add_epi16(h1b, h1b)))
    };
    const _: () = assert!((PAIRS / 64) % 2 == 0);
    for p in 0..2 {
        let a = acc[if p == 0 { stm } else { stm ^ 1 }].as_ptr();
        #[cfg(all(not(simd_native), simd_x2))]
        {
            macro_rules! pack_jj {
                ($jj:expr, $dst:expr, $cnt:expr) => {{
                    let j = 2 * $jj;
                    let x0 = act256(a, j);
                    let x1 = act256(a, j + 1);
                    let o = 64 * (p * (PAIRS / 64) + j);
                    _mm512_store_si512(xp.add(o) as *mut _, x0);
                    _mm512_store_si512(xp.add(o + 64) as *mut _, x1);
                    wide = _mm512_or_si512(wide, _mm512_or_si512(x0, x1));
                    let y: [core::arch::x86_64::__m256i; 4] = std::mem::transmute([x0, x1]);
                    for h in 0..4 {
                        use core::arch::x86_64::*;
                        let m = _mm256_movemask_ps(_mm256_castsi256_ps(_mm256_cmpgt_epi32(y[h], z256))) as u32;
                        let idx_v = _mm_cvtepu8_epi16(_mm_loadl_epi64(IDX8.0.as_ptr().add(m as usize) as *const __m128i));
                        _mm_storeu_si128($dst.add($cnt) as *mut __m128i, _mm_add_epi16(idx_v, bvec));
                        $cnt += m.count_ones() as usize;
                        bvec = _mm_add_epi16(bvec, binc);
                    }
                }};
            }
            for jj in 0..cut8 {
                pack_jj!(jj, ip, n8);
            }
            let p4 = ip.add(o4);
            for jj in cut8..cut4 {
                pack_jj!(jj, p4, n4);
            }
            let p1 = ip.add(o1);
            for jj in cut4..PAIRS / 128 {
                pack_jj!(jj, p1, n1);
            }
        }
        #[cfg(not(all(not(simd_native), simd_x2)))]
        for jj in 0..PAIRS / 128 {
            let j = 2 * jj;
            #[cfg(simd_native)]
            let (x0, x1) = if net.zmul { (mk(a, j), mk(a, j + 1)) } else { (act256(a, j), act256(a, j + 1)) };
            #[cfg(not(simd_native))]
            let (x0, x1) = (mk(a, j), mk(a, j + 1));
            let o = 64 * (p * (PAIRS / 64) + j);
            _mm512_store_si512(xp.add(o) as *mut _, x0);
            _mm512_store_si512(xp.add(o + 64) as *mut _, x1);
            #[cfg(not(simd_native))]
            {
                wide = _mm512_or_si512(wide, _mm512_or_si512(x0, x1));
            }
            let m = (_mm512_test_epi32_mask(x0, x0) as u32) | ((_mm512_test_epi32_mask(x1, x1) as u32) << 16);
            _mm512_compress_storeu_epi16(ip, &mut n, m, base);
            base = _mm512_add_epi16(base, inc);
        }
    }
    let t32 = xp as *const i32;
    let w = net.fc0d_p(s);
    #[cfg(not(all(not(simd_native), simd_x2)))]
    let wl = |k: usize| _mm512_load_si512(w.add(64 * k) as *const _);
    #[cfg(all(not(simd_native), simd_x2))]
    #[cold]
    #[inline(never)]
    unsafe fn fc0_u8_cold(t32: *const i32, w: *const i8) -> __m512i {
        let mut a = [_mm512_setzero_si512(); 4];
        for k in 0..HALF / 4 {
            let x = *t32.add(k);
            if x != 0 {
                a[k & 3] = _mm512_dpbusd_epi32(a[k & 3], _mm512_set1_epi32(x), _mm512_load_si512(w.add(64 * k) as *const _));
            }
        }
        _mm512_add_epi32(_mm512_add_epi32(a[0], a[1]), _mm512_add_epi32(a[2], a[3]))
    }
    #[cfg(all(not(simd_native), simd_x2))]
    let h: __m512i = {
        *(xp.add(HALF) as *mut u32) = 0;
        let pad = [(HALF / 4) as u16; 8];
        *(ip.add(n8) as *mut [u16; 8]) = pad;
        if _mm512_test_epi8_mask(wide, _mm512_set1_epi8(-128)) != 0 {
            fc0_u8_cold(t32, w)
        } else {
            use core::arch::x86_64::*;
            *(ip.add(o4 + n4) as *mut [u16; 8]) = pad;
            let (mut acc_lo, mut acc_hi) = (_mm256_setzero_si256(), _mm256_setzero_si256());
            let ones16 = _mm256_set1_epi16(1);
            macro_rules! prod1 {
                ($k:expr) => {{
                    let k = $k;
                    let x = _mm256_set1_epi32(*t32.add(k));
                    let wp = w.add(64 * k);
                    (
                        _mm256_maddubs_epi16(x, _mm256_load_si256(wp as *const __m256i)),
                        _mm256_maddubs_epi16(x, _mm256_load_si256(wp.add(32) as *const __m256i)),
                    )
                }};
            }
            macro_rules! flush4 {
                ($p:expr, $i:ident) => {{
                    let (a0, b0) = prod1!(*$p.add($i) as usize);
                    let (a1, b1) = prod1!(*$p.add($i + 1) as usize);
                    let (a2, b2) = prod1!(*$p.add($i + 2) as usize);
                    let (a3, b3) = prod1!(*$p.add($i + 3) as usize);
                    let sl = _mm256_add_epi16(_mm256_add_epi16(a0, a1), _mm256_add_epi16(a2, a3));
                    let sh = _mm256_add_epi16(_mm256_add_epi16(b0, b1), _mm256_add_epi16(b2, b3));
                    acc_lo = _mm256_add_epi32(acc_lo, _mm256_madd_epi16(sl, ones16));
                    acc_hi = _mm256_add_epi32(acc_hi, _mm256_madd_epi16(sh, ones16));
                    $i += 4;
                }};
            }
            macro_rules! tail1 {
                ($p:expr, $i:ident) => {{
                    let (al, ah) = prod1!(*$p.add($i) as usize);
                    acc_lo = _mm256_add_epi32(acc_lo, _mm256_madd_epi16(al, ones16));
                    acc_hi = _mm256_add_epi32(acc_hi, _mm256_madd_epi16(ah, ones16));
                    $i += 1;
                }};
            }
            let mut i8 = 0usize;
            while i8 < n8 {
                let (a0, b0) = prod1!(*ip.add(i8) as usize);
                let (a1, b1) = prod1!(*ip.add(i8 + 1) as usize);
                let (a2, b2) = prod1!(*ip.add(i8 + 2) as usize);
                let (a3, b3) = prod1!(*ip.add(i8 + 3) as usize);
                let l03 = _mm256_add_epi16(_mm256_add_epi16(a0, a1), _mm256_add_epi16(a2, a3));
                let h03 = _mm256_add_epi16(_mm256_add_epi16(b0, b1), _mm256_add_epi16(b2, b3));
                let (a4, b4) = prod1!(*ip.add(i8 + 4) as usize);
                let (a5, b5) = prod1!(*ip.add(i8 + 5) as usize);
                let (a6, b6) = prod1!(*ip.add(i8 + 6) as usize);
                let (a7, b7) = prod1!(*ip.add(i8 + 7) as usize);
                let l47 = _mm256_add_epi16(_mm256_add_epi16(a4, a5), _mm256_add_epi16(a6, a7));
                let h47 = _mm256_add_epi16(_mm256_add_epi16(b4, b5), _mm256_add_epi16(b6, b7));
                acc_lo = _mm256_add_epi32(acc_lo, _mm256_madd_epi16(_mm256_add_epi16(l03, l47), ones16));
                acc_hi = _mm256_add_epi32(acc_hi, _mm256_madd_epi16(_mm256_add_epi16(h03, h47), ones16));
                i8 += 8;
            }
            let p4 = ip.add(o4);
            let mut i4 = 0usize;
            while i4 < n4 {
                flush4!(p4, i4);
            }
            let p1 = ip.add(o1);
            let mut i1 = 0usize;
            while i1 < n1 {
                tail1!(p1, i1);
            }
            debug_assert!(s < net.b0.len());
            let h = crate::simd::_mm512_add_epi32(
                std::mem::transmute::<[__m256i; 2], crate::simd::__m512i>([acc_lo, acc_hi]),
                std::ptr::read_unaligned(net.b0.get_unchecked(s).as_ptr() as *const crate::simd::__m512i),
            );
            return tail(net, s, h);
        }
    };
    #[cfg(not(all(not(simd_native), simd_x2)))]
    let h = {
        let mut a = [zero; 8];
        #[cfg(not(simd_native))]
        const FC0C: usize = 4;
        #[cfg(not(simd_native))]
        macro_rules! fc0 {
            ($dp:ident) => {{
                let mut i = 0;
                while i + FC0C <= n {
                    for c in 0..FC0C {
                        let k = *ip.add(i + c) as usize;
                        a[c] = $dp(a[c], _mm512_set1_epi32(*t32.add(k)), wl(k));
                    }
                    i += FC0C;
                }
                while i < n {
                    let k = *ip.add(i) as usize;
                    a[i % FC0C] = $dp(a[i % FC0C], _mm512_set1_epi32(*t32.add(k)), wl(k));
                    i += 1;
                }
            }};
        }
        #[cfg(simd_native)]
        {
            *(xp.add(HALF) as *mut u32) = 0;
            _mm_storeu_si128(ip.add(n) as *mut __m128i, _mm_set1_epi16((HALF / 4) as i16));
            use core::arch::x86_64::*;
            if net.zmul {
                let [mut a0, mut a1, mut a2, mut a3, mut a4, mut a5, mut a6, mut a7] = a;
                macro_rules! dp {
                    ($i:expr, $($a:ident $c:literal),*) => {$(
                        let k = *ip.add($i + $c) as usize;
                        $a = _mm512_dpbusd_epi32($a, _mm512_set1_epi32(*t32.add(k)), wl(k));
                    )*};
                }
                let mut i = 0;
                while i < n {
                    dp!(i, a0 0, a1 1, a2 2, a3 3, a4 4, a5 5, a6 6, a7 7);
                    i += 8;
                }
                a = [a0, a1, a2, a3, a4, a5, a6, a7];
            } else {
                let z = _mm256_setzero_si256();
                let [mut a0, mut a1, mut a2, mut a3, mut a4, mut a5, mut a6, mut a7] = [z; 8];
                let [mut b0, mut b1, mut b2, mut b3, mut b4, mut b5, mut b6, mut b7] = [z; 8];
                macro_rules! dp {
                    ($i:expr, $($a:ident $b:ident $c:literal),*) => {$(
                        let k = *ip.add($i + $c) as usize;
                        let x = _mm256_set1_epi32(*t32.add(k));
                        $a = _mm256_dpbusd_epi32($a, x, _mm256_load_si256(w.add(64 * k) as *const __m256i));
                        $b = _mm256_dpbusd_epi32($b, x, _mm256_load_si256(w.add(64 * k + 32) as *const __m256i));
                    )*};
                }
                let mut i = 0;
                while i < n {
                    dp!(i, a0 b0 0, a1 b1 1, a2 b2 2, a3 b3 3, a4 b4 4, a5 b5 5, a6 b6 6, a7 b7 7);
                    i += 8;
                }
                let j = |a, b| _mm512_inserti64x4::<1>(_mm512_castsi256_si512(a), b);
                a = [j(a0, b0), j(a1, b1), j(a2, b2), j(a3, b3), j(a4, b4), j(a5, b5), j(a6, b6), j(a7, b7)];
            }
        }
        #[cfg(not(simd_native))]
        {
            if _mm512_test_epi8_mask(wide, _mm512_set1_epi8(-128)) != 0 {
                fc0!(_mm512_dpbusd_epi32);
            } else {
                fc0!(_mm512_dpbusd_u7);
            }
        }
        _mm512_add_epi32(
            _mm512_add_epi32(_mm512_add_epi32(a[0], a[1]), _mm512_add_epi32(a[2], a[3])),
            _mm512_add_epi32(_mm512_add_epi32(a[4], a[5]), _mm512_add_epi32(a[6], a[7])),
        )
    };
    let h = _mm512_add_epi32(h, std::ptr::read_unaligned(net.b0[s].as_ptr() as *const __m512i));
    tail(net, s, h)
}

#[inline(always)]
unsafe fn head(net: &FastNet, s: usize, acc: &[[i16; HALF]; 2], pos: &Position) -> i32 {
    #[cfg(feature = "w3072")]
    let output = |b| propagate(net, b, acc, pos.side) + net.psqt.as_ref().map_or(0, |p| p.term(pos, net.hm, b));
    #[cfg(not(feature = "w3072"))]
    let output = |b| propagate(net, b, acc, pos.side);
    let raw = output(s);
    if GPB_W != 0 && !NGS {
        let (nb, t) = net.gp.blend(pos, s, pos.state().gp_s as i64);
        if t != 0 {
            return gpb_mix(raw, output(nb), t);
        }
    }
    raw
}

#[inline(always)]
unsafe fn propagate(net: &FastNet, s: usize, acc: &[[i16; HALF]; 2], stm: Color) -> i32 {
    #[cfg(any(feature = "ngsdc", feature = "dc32"))]
    {
        #[cfg(all(not(simd_native), simd_x2))]
        return propagate_dc_x2(net, s, acc, stm);
        #[cfg(not(all(not(simd_native), simd_x2)))]
        return propagate_dc(net, s, acc, stm);
    }
    #[cfg(not(any(feature = "ngsdc", feature = "dc32")))]
    if cfg!(feature = "fc0w") {
        propagate_sparse8(net, s, acc, stm)
    } else if cfg!(feature = "fc0s") {
        propagate_sparse(net, s, acc, stm)
    } else {
        propagate_fused(net, s, acc, stm)
    }
}

#[cfg_attr(any(feature = "ngsdc", feature = "dc32"), allow(dead_code))]
#[cfg_attr(simd_native, target_feature(enable = "avx512f,avx512bw,avx512vl,avx512vnni"))]
#[cfg_attr(all(not(simd_native), simd_x2), inline(never))]
unsafe fn tail(net: &FastNet, s: usize, h: __m512i) -> i32 {
    if DC && !DC16 {
        let mut h0 = [0i32; L1];
        _mm512_storeu_si512(h0.as_mut_ptr() as *mut __m512i, h);
        return dc_tail(net.stacks.get_unchecked(s), &h0);
    }
    if NGS && !DC {
        let mut h0 = [0i32; L1];
        _mm512_storeu_si512(h0.as_mut_ptr() as *mut __m512i, h);
        return ss_tail(net.stacks.get_unchecked(s), &h0);
    }
    let w = _mm512_cvtsepi32_epi16(h);
    let sq = _mm256_cvtsepi16_epi8(_mm256_srli_epi16::<3>(_mm256_mulhi_epi16(w, w)));
    let cr = _mm_max_epi8(_mm512_cvtsepi32_epi8(_mm512_srai_epi32::<6>(h)), _mm_setzero_si128());
    let (x_lo, x_hi) = if DC16 {
        (_mm_setzero_si128(), _mm_setzero_si128())
    } else {
        (
            _mm_mask_blend_epi8(0x8000, sq, _mm_bslli_si128::<15>(cr)),
            _mm_maskz_mov_epi8(0x3FFF, _mm_bsrli_si128::<1>(cr)),
        )
    };
    let x0 = _mm256_set_m128i(cr, sq);
    #[cfg(any(simd_native, not(simd_x2)))]
    let x1 = {
        #[repr(C, align(32))]
        struct X([u32; 8]);
        let mut x1 = X([0; 8]);
        if DC16 {
            std::ptr::write(x1.0.as_mut_ptr() as *mut __m256i, x0);
        } else {
            _mm_store_si128(x1.0.as_mut_ptr() as *mut __m128i, x_lo);
            _mm_store_si128(x1.0.as_mut_ptr().add(4) as *mut __m128i, x_hi);
        }
        x1
    };
    let w1 = net.fc1_p(s) as *const __m512i;
    debug_assert!(s < net.b1.len());
    let b1 = net.b1.get_unchecked(s).as_ptr() as *const __m512i;
    let z = _mm512_setzero_si512();
    #[cfg(simd_native)]
    let q = if net.zmul {
        use core::arch::x86_64::*;
        let mut q: [__m512i; 4] = std::array::from_fn(|k| _mm512_loadu_si512(b1.add(k) as *const _));
        let mut t = [z; 4];
        for j in (0..L1P / 4).step_by(2) {
            let (i0, i1) = (_mm512_set1_epi32(x1.0[j] as i32), _mm512_set1_epi32(x1.0[j + 1] as i32));
            for k in 0..4 {
                q[k] = _mm512_dpbusd_epi32(q[k], i0, _mm512_load_si512(w1.add(j * 4 + k) as *const _));
                t[k] = _mm512_dpbusd_epi32(t[k], i1, _mm512_load_si512(w1.add(j * 4 + 4 + k) as *const _));
            }
        }
        std::array::from_fn::<_, 4, _>(|k| _mm512_add_epi32(q[k], t[k]))
    } else {
        use core::arch::x86_64::*;
        let (w1, b1) = (w1 as *const __m256i, b1 as *const __m256i);
        let mut q: [__m256i; 8] = std::array::from_fn(|k| _mm256_loadu_si256(b1.add(k)));
        let mut t = [_mm256_setzero_si256(); 8];
        for j in (0..L1P / 4).step_by(2) {
            let i0 = _mm256_set1_epi32(x1.0[j] as i32);
            let i1 = _mm256_set1_epi32(x1.0[j + 1] as i32);
            for k in 0..8 {
                q[k] = _mm256_dpbusd_epi32(q[k], i0, _mm256_load_si256(w1.add(j * 8 + k)));
                t[k] = _mm256_dpbusd_epi32(t[k], i1, _mm256_load_si256(w1.add(j * 8 + 8 + k)));
            }
        }
        let j = |k: usize| _mm512_inserti64x4::<1>(_mm512_castsi256_si512(_mm256_add_epi32(q[k], t[k])), _mm256_add_epi32(q[k + 1], t[k + 1]));
        [j(0), j(2), j(4), j(6)]
    };
    #[cfg(not(simd_native))]
    #[cold]
    #[inline(never)]
    unsafe fn tail_fc1_i32_cold(w1: *const __m512i, b1: *const __m512i, x1: *const u32) -> [__m512i; 4] {
        let mut q = [std::ptr::read_unaligned(b1), std::ptr::read_unaligned(b1.add(1)), std::ptr::read_unaligned(b1.add(2)), std::ptr::read_unaligned(b1.add(3))];
        for j in 0..L1P / 4 {
            let i0 = _mm512_set1_epi32(*x1.add(j) as i32);
            for k in 0..4 {
                q[k] = _mm512_dpbusd_u7(q[k], i0, _mm512_load_si512(w1.add(j * 4 + k) as *const _));
            }
        }
        q
    }
    #[cfg(all(not(simd_native), not(simd_x2)))]
    let q = if { debug_assert!(s < net.fc1_i16.len()); *net.fc1_i16.get_unchecked(s) } {
        let mut t = [z; 4];
        for j in 0..L1P / 4 {
            let i0 = _mm512_set1_epi32(x1.0[j] as i32);
            for k in 0..4 {
                t[k] = _mm512_add_epi16(t[k], _mm512_maddubs_epi16(i0, _mm512_load_si512(w1.add(j * 4 + k) as *const _)));
            }
        }
        let ones = _mm512_set1_epi16(1);
        [
            _mm512_add_epi32(std::ptr::read_unaligned(b1), _mm512_madd_epi16(t[0], ones)),
            _mm512_add_epi32(std::ptr::read_unaligned(b1.add(1)), _mm512_madd_epi16(t[1], ones)),
            _mm512_add_epi32(std::ptr::read_unaligned(b1.add(2)), _mm512_madd_epi16(t[2], ones)),
            _mm512_add_epi32(std::ptr::read_unaligned(b1.add(3)), _mm512_madd_epi16(t[3], ones)),
        ]
    } else {
        tail_fc1_i32_cold(w1, b1, x1.0.as_ptr())
    };
    #[cfg(all(not(simd_native), simd_x2))]
    #[cold]
    #[inline(never)]
    unsafe fn tail_fc1_slow(w1: *const __m512i, b1: *const __m512i, fc1_i16: bool, x0: crate::simd::__m256i, xp32: *const i32) -> [__m512i; 4] {
        #[repr(C, align(16))]
        struct X([u32; 8]);
        let mut x1 = X([0; 8]);
        let ptr = if DC16 {
            std::ptr::write_unaligned(x1.0.as_mut_ptr() as *mut crate::simd::__m256i, x0);
            x1.0.as_ptr()
        } else {
            xp32 as *const u32
        };
        if fc1_i16 {
            let z = _mm512_setzero_si512();
            let mut t = [z; 4];
            for j in 0..L1P / 4 {
                let i0 = _mm512_set1_epi32(*ptr.add(j) as i32);
                for k in 0..4 {
                    t[k] = _mm512_add_epi16(t[k], _mm512_maddubs_epi16(i0, _mm512_load_si512(w1.add(j * 4 + k) as *const _)));
                }
            }
            let ones = _mm512_set1_epi16(1);
            [
                _mm512_add_epi32(std::ptr::read_unaligned(b1), _mm512_madd_epi16(t[0], ones)),
                _mm512_add_epi32(std::ptr::read_unaligned(b1.add(1)), _mm512_madd_epi16(t[1], ones)),
                _mm512_add_epi32(std::ptr::read_unaligned(b1.add(2)), _mm512_madd_epi16(t[2], ones)),
                _mm512_add_epi32(std::ptr::read_unaligned(b1.add(3)), _mm512_madd_epi16(t[3], ones)),
            ]
        } else {
            tail_fc1_i32_cold(w1, b1, ptr)
        }
    }
    #[cfg(all(not(simd_native), simd_x2))]
    let q = {
        use core::arch::x86_64 as x86;
        #[repr(C, align(16))]
        struct X16([i32; 8]);
        let mut x1 = std::mem::MaybeUninit::<X16>::uninit();
        let xp = x1.as_mut_ptr() as *mut x86::__m128i;
        x86::_mm_store_si128(xp, std::mem::transmute(x_lo));
        x86::_mm_store_si128(xp.add(1), std::mem::transmute(x_hi));
        let xp32 = x1.as_ptr() as *const i32;
        if { debug_assert!(s < net.fc1_i16.len()); *net.fc1_i16.get_unchecked(s) } && !DC16 && L1P == 32 {
            let wp = w1 as *const x86::__m256i;
            let bp = b1 as *const x86::__m256i;
            let ones = x86::_mm256_set1_epi16(1);
            macro_rules! half_fc1 {
                ($off:expr) => {{
                    let xp = std::hint::black_box(xp32);
                    let mut t0 = x86::_mm256_setzero_si256();
                    let mut t1 = x86::_mm256_setzero_si256();
                    let mut t2 = x86::_mm256_setzero_si256();
                    let mut t3 = x86::_mm256_setzero_si256();
                    for j in 0..8 {
                        let i0 = x86::_mm256_set1_epi32(*xp.add(j));
                        let p = wp.add(j * 8 + $off);
                        t0 = x86::_mm256_add_epi16(t0, x86::_mm256_maddubs_epi16(i0, x86::_mm256_loadu_si256(p)));
                        t1 = x86::_mm256_add_epi16(t1, x86::_mm256_maddubs_epi16(i0, x86::_mm256_loadu_si256(p.add(1))));
                        t2 = x86::_mm256_add_epi16(t2, x86::_mm256_maddubs_epi16(i0, x86::_mm256_loadu_si256(p.add(2))));
                        t3 = x86::_mm256_add_epi16(t3, x86::_mm256_maddubs_epi16(i0, x86::_mm256_loadu_si256(p.add(3))));
                    }
                    let fin = |lo: x86::__m256i, hi: x86::__m256i, bidx: usize| -> __m512i {
                        let y0 = x86::_mm256_add_epi32(x86::_mm256_loadu_si256(bp.add(bidx * 2)), x86::_mm256_madd_epi16(lo, ones));
                        let y1 = x86::_mm256_add_epi32(x86::_mm256_loadu_si256(bp.add(bidx * 2 + 1)), x86::_mm256_madd_epi16(hi, ones));
                        std::mem::transmute::<[x86::__m256i; 2], __m512i>([y0, y1])
                    };
                    (fin(t0, t1, $off / 2), fin(t2, t3, $off / 2 + 1))
                }};
            }
            let (q0, q1) = half_fc1!(0);
            let (q2, q3) = half_fc1!(4);
            [q0, q1, q2, q3]
        } else {
            tail_fc1_slow(w1, b1, *net.fc1_i16.get_unchecked(s), x0, xp32)
        }
    };
    let (p0, p1) = (_mm512_packs_epi32(q[0], q[1]), _mm512_packs_epi32(q[2], q[3]));
    let w0 = _mm512_srai_epi16::<6>(p0);
    let w1v = _mm512_srai_epi16::<6>(p1);
    let a = _mm512_max_epi8(_mm512_packs_epi16(w0, w1v), z);
    let w2 = net.w2_p(s) as *const __m512i;
    #[cfg(simd_native)]
    let p = {
        use core::arch::x86_64::*;
        let w2 = w2 as *const __m256i;
        let z = _mm256_setzero_si256();
        let f = |p: [__m256i; 2], x: __m512i, i: usize| {
            [
                _mm256_dpbusd_epi32(p[0], _mm512_castsi512_si256(x), _mm256_load_si256(w2.add(i))),
                _mm256_dpbusd_epi32(p[1], _mm512_extracti64x4_epi64::<1>(x), _mm256_load_si256(w2.add(i + 1))),
            ]
        };
        let p = if DC16 {
            let sq = |v: __m256i| _mm256_srai_epi16::<3>(_mm256_mulhi_epi16(v, v));
            let h = |p: __m512i| (sq(_mm512_castsi512_si256(p)), sq(_mm512_extracti64x4_epi64::<1>(p)));
            let ((a0, a1), (b0, b1)) = (h(p0), h(p1));
            let p = [
                _mm256_dpbusd_epi32(z, _mm256_packs_epi16(a0, b0), _mm256_load_si256(w2)),
                _mm256_dpbusd_epi32(z, _mm256_packs_epi16(a1, b1), _mm256_load_si256(w2.add(1))),
            ];
            let p = f(p, a, 2);
            [_mm256_dpbusd_epi32(p[0], x0, _mm256_load_si256(w2.add(4))), p[1]]
        } else if net.zmul {
            let p = _mm512_dpbusd_epi32(_mm512_setzero_si512(), a, _mm512_load_si512(w2 as *const _));
            [_mm512_castsi512_si256(p), _mm512_extracti64x4_epi64::<1>(p)]
        } else {
            f([z; 2], a, 0)
        };
        _mm256_add_epi32(p[0], p[1])
    };
    #[cfg(not(simd_native))]
    let p = if DC16 {
        let b = _mm512_packs_epi16(_mm512_srai_epi16::<3>(_mm512_mulhi_epi16(p0, p0)), _mm512_srai_epi16::<3>(_mm512_mulhi_epi16(p1, p1)));
        let p = _mm512_dpbusd_u7(z, b, _mm512_load_si512(w2 as *const _));
        let p = _mm512_dpbusd_u7(p, a, _mm512_load_si512(w2.add(1) as *const _));
        _mm512_dpbusd_u7(p, _mm512_zextsi256_si512(x0), _mm512_load_si512(w2.add(2) as *const _))
    } else {
        _mm512_dpbusd_u7(z, a, _mm512_load_si512(w2 as *const _))
    };
    #[cfg(not(simd_native))]
    let p = _mm256_add_epi32(_mm512_castsi512_si256(p), _mm512_extracti64x4_epi64::<1>(p));
    let r = _mm_add_epi32(_mm256_castsi256_si128(p), _mm256_extracti128_si256::<1>(p));
    let r = _mm_add_epi32(r, _mm_unpackhi_epi64(r, r));
    let r = _mm_add_epi32(r, _mm_shuffle_epi32::<1>(r));
    let h3 = _mm512_extracti32x4_epi32::<3>(h);
    let r = _mm_cvtsi128_si32(r).wrapping_add({ debug_assert!(s < net.b2.len()); *net.b2.get_unchecked(s) });
    if DC16 {
        r.wrapping_add(_mm_extract_epi32::<2>(h3)).wrapping_sub(_mm_extract_epi32::<3>(h3))
    } else {
        r.wrapping_add(_mm_extract_epi32::<3>(h3))
    }
}

static SQT: [[[u8; 81]; 2]; 2] = {
    let mut t = [[[0u8; 81]; 2]; 2];
    let mut m = 0;
    while m < 2 {
        let mut w = 0;
        while w < 2 {
            let mut s = 0;
            while s < 81 {
                let s1 = if m == 1 { mir(s) } else { s };
                t[m][w][s] = (if w == 1 { 80 - s1 } else { s1 }) as u8;
                s += 1;
            }
            w += 1;
        }
        m += 1;
    }
    t
};

pub fn threat_full(net: &FastNet, pos: &Position, out: &mut [L; 2]) {
    if cfg!(feature = "tfnz") {
        return threat_full_nz(net, pos, out);
    }
    threat_full_att(net, pos, out)
}

fn threat_full_nz(net: &FastNet, pos: &Position, out: &mut [L; 2]) {
    let k = pos.king;
    let mf = [net.hm && hm_flag(k[0], BLACK), net.hm && hm_flag(k[1], WHITE)];
    let share = mf[0] == mf[1];
    let occ = pos.occ();
    let tg = occ.andnot(pos.by_type[KING as usize]);
    let nzp = net.thr_nz.as_ptr();
    let ps = [out[0].v.as_mut_ptr(), out[1].v.as_mut_ptr()];
    let mut ns = [0usize; 2];
    let mut cnt = [0usize; 2];
    for from in tg {
        let pc = pos.board[from];
        let aw = color_of(pc);
        let att = attacks(type_of(pc), aw, from, occ) & tg;
        if att.is_empty() {
            continue;
        }
        let ac = TCLS[type_of(pc) as usize] as usize;
        let ac9 = threat_mov_cls(ac);
        let wh = (aw == WHITE) as usize;
        let pb = &net.pbase[ac];
        let orows = &net.order[ac9];
        let mut sq = [SQT[0][0].as_ptr(); 2];
        let mut ord = [orows[0].as_ptr(); 2];
        let mut vb = [0u32; 2];
        if share {
            let t = &SQT[mf[0] as usize][wh];
            let f = t[from] as usize;
            sq[0] = t.as_ptr();
            ord[0] = orows[f].as_ptr();
            vb[0] = net.from_off[ac9][f];
        } else {
            for c in 0..2 {
                let t = &SQT[mf[c] as usize][wh];
                let f = t[from] as usize;
                sq[c] = t.as_ptr();
                ord[c] = orows[f].as_ptr();
                vb[c] = net.from_off[ac9][f] + (c ^ aw) as u32;
            }
        }
        for to in att {
            let tp = pos.board[to];
            let tw = color_of(tp);
            let tc = unsafe { *TCLS.get_unchecked(type_of(tp) as usize) } as usize;
            let pv = unsafe { *pb.get_unchecked(tw ^ wh).get_unchecked(tc) };
            if share {
                if NGS || (cnt[0] < THREAT_CAP && cnt[1] < THREAT_CAP) {
                    let base = unsafe { pv + vb[0] + *ord[0].add(*sq[0].add(to) as usize) as u32 };
                    if OSK && tw == aw {
                        let r = base;
                        debug_assert!(Some(r) == net.edge(aw, mf[aw], from, to, ac, aw, tc, tw));
                        cnt[aw] += 1;
                        let nz = unsafe { (*nzp.add(r as usize / 64) >> (r % 64)) & 1 != 0 };
                        unsafe { *ps[aw].add(ns[aw]) = r };
                        ns[aw] += nz as usize;
                    } else {
                        for c in 0..2 {
                            let r = base + (c ^ aw) as u32;
                            debug_assert!(Some(r) == net.edge(c, mf[c], from, to, ac, aw, tc, tw));
                            cnt[c] += 1;
                            let nz = unsafe { (*nzp.add(r as usize / 64) >> (r % 64)) & 1 != 0 };
                            unsafe { *ps[c].add(ns[c]) = r };
                            ns[c] += nz as usize;
                        }
                    }
                }
            } else {
                for c in 0..2 {
                    if (NGS || cnt[c] < THREAT_CAP) && !(OSK && tw == aw && c != aw) {
                        let r = unsafe { pv + vb[c] + *ord[c].add(*sq[c].add(to) as usize) as u32 };
                        debug_assert!(Some(r) == net.edge(c, mf[c], from, to, ac, aw, tc, tw));
                        cnt[c] += 1;
                        let nz = unsafe { (*nzp.add(r as usize / 64) >> (r % 64)) & 1 != 0 };
                        unsafe { *ps[c].add(ns[c]) = r };
                        ns[c] += nz as usize;
                    }
                }
            }
        }
    }
    debug_assert!(!NGS || cnt.iter().all(|&n| n < THREAT_CAP));
    out[0].n = ns[0];
    out[1].n = ns[1];
    let ek = ek_rows(net, pos);
    for c in 0..2 {
        out[c].push(ek[c][0]);
        out[c].push(ek[c][1]);
    }
}

fn threat_full_att(net: &FastNet, pos: &Position, out: &mut [L; 2]) {
    out[0].n = 0;
    out[1].n = 0;
    let k = pos.king;
    let mf = [net.hm && hm_flag(k[0], BLACK), net.hm && hm_flag(k[1], WHITE)];
    let share = mf[0] == mf[1];
    let occ = pos.occ();
    let tg = occ.andnot(pos.by_type[KING as usize]);
    for from in tg {
        let pc = pos.board[from];
        let aw = color_of(pc);
        let ac = TCLS[type_of(pc) as usize] as usize;
        let att = attacks(type_of(pc), aw, from, occ) & tg;
        for to in att {
            let tp = pos.board[to];
            let (tw, tc) = (color_of(tp), TCLS[type_of(tp) as usize] as usize);
            if share {
                if out[0].n < THREAT_CAP && out[1].n < THREAT_CAP {
                    for c in 0..2 {
                        if let Some(r) = net.edge(c, mf[c], from, to, ac, aw, tc, tw) {
                            out[c].push(r);
                        }
                    }
                }
            } else {
                for c in 0..2 {
                    if out[c].n < THREAT_CAP {
                        if let Some(r) = net.edge(c, mf[c], from, to, ac, aw, tc, tw) {
                            out[c].push(r);
                        }
                    }
                }
            }
        }
    }
    let ek = ek_rows(net, pos);
    for c in 0..2 {
        out[c].push(ek[c][0]);
        out[c].push(ek[c][1]);
    }
}

#[inline(always)]
fn ek_rows(net: &FastNet, pos: &Position) -> [[u32; 2]; 2] {
    if V5 {
        return v5b_ek(pos);
    }
    let k = pos.king;
    let mf = [net.hm && hm_flag(k[0], BLACK), net.hm && hm_flag(k[1], WHITE)];
    let p = [ek_points(pos, BLACK), ek_points(pos, WHITE)];
    let mut r = [[0u32; 2]; 2];
    for c in 0..2 {
        r[c] = [ek_row(c, c, p[c], k[c], mf[c]), ek_row(c, 1 - c, p[1 - c], k[1 - c], mf[c])];
    }
    r
}

#[derive(Clone, Copy)]
struct Ch {
    n: usize,
    sq: [usize; 8],
    old: [Piece; 8],
}
impl Ch {
    #[inline(always)]
    fn set(&mut self, sq: usize, v: Piece) {
        for i in 0..self.n {
            if self.sq[i] == sq {
                self.old[i] = v;
                return;
            }
        }
        self.sq[self.n] = sq;
        self.old[self.n] = v;
        self.n += 1;
    }
}

#[inline(always)]
fn threat_diff(net: &FastNet, pos: &Position, ch: &Ch, views: [bool; 2], m: [bool; 2], rem: &mut [L; 2], add: &mut [L; 2]) {
    if net.thr_full { threat_diff_ray::<false>(net, pos, ch, views, m, rem, add) } else { threat_diff_ray::<true>(net, pos, ch, views, m, rem, add) }
}

#[inline(always)]
fn put(net: &FastNet, from: usize, pc: Piece, to: usize, tp: Piece, views: [bool; 2], m: [bool; 2], out: &mut [L; 2]) {
    let aw = color_of(pc);
    let ac = unsafe { *TCLS.get_unchecked(type_of(pc) as usize) } as usize;
    let ac9 = threat_mov_cls(ac);
    let tw = color_of(tp);
    let tc = unsafe { *TCLS.get_unchecked(type_of(tp) as usize) } as usize;
    let wh = (aw == WHITE) as usize;
    let pv = unsafe { *net.pbase.get_unchecked(ac).get_unchecked(tw ^ wh).get_unchecked(tc) };
    for c in 0..2 {
        if views[c] && !(OSK && tw == aw && c != aw) {
            unsafe {
                let t = SQT.get_unchecked(m[c] as usize).get_unchecked(wh);
                let f = *t.get_unchecked(from) as usize;
                let r = pv + *net.from_off.get_unchecked(ac9).get_unchecked(f) + (c ^ aw) as u32
                    + *net.order.get_unchecked(ac9).get_unchecked(f).get_unchecked(*t.get_unchecked(to) as usize) as u32;
                debug_assert!(Some(r) == net.edge(c, m[c], from, to, ac, aw, tc, tw));
                debug_assert!((r as usize) <= THR_ROWS && out[c].n < LCAP);
                let nz = (*net.thr_nz.get_unchecked(r as usize / 64) >> (r % 64)) & 1 != 0;
                let n = out[c].n;
                *out[c].v.get_unchecked_mut(n) = r;
                out[c].n = n + nz as usize;
            }
        }
    }
}

#[inline(always)]
unsafe fn put_r<const NZ: bool>(net: &FastNet, nzp: *const u64, from: usize, pc: Piece, to: usize, tp: Piece, views: [bool; 2], m: [bool; 2], ps: [*mut u32; 2], ns: &mut [usize; 2]) {
    let aw = color_of(pc);
    let ac = *TCLS.get_unchecked(type_of(pc) as usize) as usize;
    let ac9 = threat_mov_cls(ac);
    let tw = color_of(tp);
    let wh = (aw == WHITE) as usize;
    let pv = *net.ppair.get_unchecked(pc as usize).get_unchecked(tp as usize);
    if m[0] == m[1] {
        let t = SQT.get_unchecked(m[0] as usize).get_unchecked(wh);
        let f = *t.get_unchecked(from) as usize;
        let base = pv + *net.from_off.get_unchecked(ac9).get_unchecked(f)
            + *net.order.get_unchecked(ac9).get_unchecked(f).get_unchecked(*t.get_unchecked(to) as usize) as u32;
        let both = !OSK || tw != aw;
        for c in 0..2 {
            if views[c] {
                let r = base + (c ^ aw) as u32;
                let keep = both | (c == aw);
                debug_assert!(!keep || Some(r) == net.edge(c, m[c], from, to, ac, aw, *TCLS.get_unchecked(type_of(tp) as usize) as usize, tw));
                debug_assert!((!keep || (r as usize) <= THR_ROWS) && ns[c] < LCAP);
                let nz = !NZ || (*nzp.add(r as usize / 64) >> (r % 64)) & 1 != 0;
                *ps[c].add(ns[c]) = r;
                ns[c] += (nz & keep) as usize;
            }
        }
    } else {
        for c in 0..2 {
            if views[c] && !(OSK && tw == aw && c != aw) {
                let t = SQT.get_unchecked(m[c] as usize).get_unchecked(wh);
                let f = *t.get_unchecked(from) as usize;
                let r = pv + *net.from_off.get_unchecked(ac9).get_unchecked(f) + (c ^ aw) as u32
                    + *net.order.get_unchecked(ac9).get_unchecked(f).get_unchecked(*t.get_unchecked(to) as usize) as u32;
                debug_assert!(Some(r) == net.edge(c, m[c], from, to, ac, aw, *TCLS.get_unchecked(type_of(tp) as usize) as usize, tw));
                debug_assert!((r as usize) <= THR_ROWS && ns[c] < LCAP);
                let nz = !NZ || (*nzp.add(r as usize / 64) >> (r % 64)) & 1 != 0;
                *ps[c].add(ns[c]) = r;
                ns[c] += nz as usize;
            }
        }
    }
}

#[cfg(all(simd_x2, not(simd_native)))]
mod ray_avx2 {
    use core::arch::x86_64::*;
    use crate::types::KING;
    const KL: u64 = 0x0101_0101_0101_0101;
    const KH: u64 = 0x8080_8080_8080_8080;

    #[derive(Clone, Copy)]
    pub struct BoardChunks {
        c: [__m256i; 5],
        b80: __m256i,
    }
    impl BoardChunks {
        #[inline(always)]
        pub unsafe fn load(b: *const u8) -> Self {
            Self {
                c: [
                    _mm256_broadcastsi128_si256(_mm_loadu_si128(b as *const __m128i)),
                    _mm256_broadcastsi128_si256(_mm_loadu_si128(b.add(16) as *const __m128i)),
                    _mm256_broadcastsi128_si256(_mm_loadu_si128(b.add(32) as *const __m128i)),
                    _mm256_broadcastsi128_si256(_mm_loadu_si128(b.add(48) as *const __m128i)),
                    _mm256_broadcastsi128_si256(_mm_loadu_si128(b.add(64) as *const __m128i)),
                ],
                b80: _mm256_set1_epi8(*b.add(80) as i8),
            }
        }
        #[inline(always)]
        pub unsafe fn change(&mut self, s: usize, d: u8) {
            static ONE: [u8; 192] = {
                let mut t = [0; 192];
                t[96] = 0xFF;
                t
            };
            debug_assert!(s < 81);
            let (p, d) = (ONE.as_ptr().add(96 - s), _mm256_set1_epi8(d as i8));
            for k in 0..5 {
                let m = _mm256_broadcastsi128_si256(_mm_loadu_si128(p.add(16 * k) as *const __m128i));
                self.c[k] = _mm256_xor_si256(self.c[k], _mm256_and_si256(m, d));
            }
            self.b80 = _mm256_xor_si256(self.b80, _mm256_and_si256(_mm256_set1_epi8(*p.add(80) as i8), d));
        }
        #[inline(always)]
        pub unsafe fn gather_half(&self, idx: __m256i) -> __m256i {
            let s4 = _mm256_slli_epi16::<3>(idx);
            let s5 = _mm256_slli_epi16::<2>(idx);
            let s6 = _mm256_slli_epi16::<1>(idx);
            let lo01 = _mm256_blendv_epi8(_mm256_shuffle_epi8(self.c[0], idx), _mm256_shuffle_epi8(self.c[1], idx), s4);
            let lo23 = _mm256_blendv_epi8(_mm256_shuffle_epi8(self.c[2], idx), _mm256_shuffle_epi8(self.c[3], idx), s4);
            let lo03 = _mm256_blendv_epi8(lo01, lo23, s5);
            let hi45 = _mm256_blendv_epi8(_mm256_shuffle_epi8(self.c[4], idx), self.b80, s4);
            _mm256_blendv_epi8(lo03, hi45, s6)
        }
    }

    pub struct RayLuts {
        rt: *const crate::position::RaySee,
    }
    impl RayLuts {
        #[inline(always)]
        pub unsafe fn load(rt: &crate::position::RaySee) -> Self {
            Self { rt }
        }
        #[inline(always)]
        pub unsafe fn scan(&self, bc: &BoardChunks, ri: *const u8, need_near: bool) -> (u64, u64, u64, u64, u64) {
            let rt = &*self.rt;
            let z = _mm256_setzero_si256();
            let ix0 = _mm256_loadu_si256(ri as *const __m256i);
            let ix1 = _mm256_loadu_si256(ri.add(32) as *const __m256i);
            let r0 = bc.gather_half(ix0);
            let r1 = bc.gather_half(ix1);
            let mb = |a: __m256i, b: __m256i| -> u64 {
                (_mm256_movemask_epi8(a) as u32 as u64) | ((_mm256_movemask_epi8(b) as u32 as u64) << 32)
            };
            let occ = !mb(_mm256_cmpeq_epi8(r0, z), _mm256_cmpeq_epi8(r1, z));
            let m15 = _mm256_set1_epi8(15);
            let vk = _mm256_set1_epi8(KING as i8);
            let king = mb(
                _mm256_cmpeq_epi8(_mm256_and_si256(r0, m15), vk),
                _mm256_cmpeq_epi8(_mm256_and_si256(r1, m15), vk),
            );
            let t = (occ | KH).wrapping_sub(KL);
            let clo = occ & !t;
            let s4_0 = _mm256_slli_epi16::<3>(r0);
            let s4_1 = _mm256_slli_epi16::<3>(r1);
            let vs0 = _mm256_broadcastsi128_si256(_mm_loadu_si128(rt.slidev.as_ptr() as *const __m128i));
            let vs1 = _mm256_broadcastsi128_si256(_mm_loadu_si128(rt.slidev.as_ptr().add(16) as *const __m128i));
            let rev0 = _mm256_loadu_si256(rt.revv.as_ptr() as *const __m256i);
            let rev1 = _mm256_loadu_si256(rt.revv.as_ptr().add(32) as *const __m256i);
            let sl0 = _mm256_blendv_epi8(_mm256_shuffle_epi8(vs0, r0), _mm256_shuffle_epi8(vs1, r0), s4_0);
            let sl1 = _mm256_blendv_epi8(_mm256_shuffle_epi8(vs0, r1), _mm256_shuffle_epi8(vs1, r1), s4_1);
            let mslide = !mb(
                _mm256_cmpeq_epi8(_mm256_and_si256(sl0, rev0), z),
                _mm256_cmpeq_epi8(_mm256_and_si256(sl1, rev1), z),
            );
            let attk = if need_near {
                let vn0 = _mm256_broadcastsi128_si256(_mm_loadu_si128(rt.nearv.as_ptr() as *const __m128i));
                let vn1 = _mm256_broadcastsi128_si256(_mm_loadu_si128(rt.nearv.as_ptr().add(16) as *const __m128i));
                let nr0 = _mm256_blendv_epi8(_mm256_shuffle_epi8(vn0, r0), _mm256_shuffle_epi8(vn1, r0), s4_0);
                let nr1 = _mm256_blendv_epi8(_mm256_shuffle_epi8(vn0, r1), _mm256_shuffle_epi8(vn1, r1), s4_1);
                let mnear = !mb(
                    _mm256_cmpeq_epi8(_mm256_and_si256(nr0, rev0), z),
                    _mm256_cmpeq_epi8(_mm256_and_si256(nr1, rev1), z),
                );
                clo & ((mnear & KL) | mslide) & !king
            } else {
                0
            };
            (occ & !king, clo, t & !(occ | KH), attk, clo & mslide)
        }
    }
}

#[inline(always)]
unsafe fn emit_target<const NZ: bool>(
    net: &FastNet,
    nzp: *const u64,
    from: usize,
    aw: Color,
    ac: usize,
    pb: &[u32; 32],
    same_m: bool,
    sq: &[*const u8; 2],
    ord: &[*const u8; 2],
    vb: &[u32; 2],
    views: [bool; 2],
    m: [bool; 2],
    ps: [*mut u32; 2],
    ns: &mut [usize; 2],
    to: usize,
    tp: Piece,
) {
    let tw = color_of(tp);
    let pv = *pb.get_unchecked(tp as usize);
    if same_m {
        let base = pv + vb[0] + *ord[0].add(*sq[0].add(to) as usize) as u32;
        let both = !OSK || tw != aw;
        for c in 0..2 {
            if views[c] {
                let r = base + (c ^ aw) as u32;
                let keep = both | (c == aw);
                debug_assert!(!keep || Some(r) == net.edge(c, m[c], from, to, ac, aw, *TCLS.get_unchecked(type_of(tp) as usize) as usize, tw));
                debug_assert!((!keep || (r as usize) <= THR_ROWS) && ns[c] < LCAP);
                let nz = !NZ || (*nzp.add(r as usize / 64) >> (r % 64)) & 1 != 0;
                *ps[c].add(ns[c]) = r;
                ns[c] += (nz & keep) as usize;
            }
        }
    } else {
        for c in 0..2 {
            if views[c] && !(OSK && tw == aw && c != aw) {
                let r = pv + vb[c] + *ord[c].add(*sq[c].add(to) as usize) as u32;
                debug_assert!(Some(r) == net.edge(c, m[c], from, to, ac, aw, *TCLS.get_unchecked(type_of(tp) as usize) as usize, tw));
                debug_assert!((r as usize) <= THR_ROWS && ns[c] < LCAP);
                let nz = !NZ || (*nzp.add(r as usize / 64) >> (r % 64)) & 1 != 0;
                *ps[c].add(ns[c]) = r;
                ns[c] += nz as usize;
            }
        }
    }
}

#[inline(never)]
fn threat_diff_ray<const NZ: bool>(net: &FastNet, pos: &Position, ch: &Ch, views: [bool; 2], m: [bool; 2], rem: &mut [L; 2], add: &mut [L; 2]) {
    let mut dsq = [0usize; 8];
    let mut dol = [0u8; 8];
    let mut dcu = [0u8; 8];
    let mut nd = 0;
    let mut cbb = Bb::ZERO;
    debug_assert!(ch.n <= 8);
    unsafe { std::hint::assert_unchecked(ch.n <= 8); }
    for i in 0..ch.n {
        let (s, o) = unsafe { (*ch.sq.get_unchecked(i), *ch.old.get_unchecked(i)) };
        debug_assert!(s < SQ_NB);
        let cur = unsafe { *pos.board.get_unchecked(s) };
        if o == cur {
            continue;
        }
        debug_assert!(nd < 8);
        unsafe {
            *dsq.get_unchecked_mut(nd) = s;
            *dol.get_unchecked_mut(nd) = o;
            *dcu.get_unchecked_mut(nd) = cur;
        }
        nd += 1;
        cbb |= Bb::sq(s);
    }
    if nd == 0 {
        return;
    }
    threat_diff_sq::<NZ, 8>(net, pos, &dsq, &dol, &dcu, nd, cbb, views, m, rem, add)
}

#[inline(always)]
fn threat_diff_sq<const NZ: bool, const N: usize>(net: &FastNet, pos: &Position, dsq: &[usize; N], dol: &[Piece; N], dcu: &[Piece; N], nd: usize, cbb: Bb, views: [bool; 2], m: [bool; 2], rem: &mut [L; 2], add: &mut [L; 2]) {
    const KL: u64 = 0x0101_0101_0101_0101;
    const KH: u64 = 0x8080_8080_8080_8080;
    #[repr(C, align(64))]
    struct B128([u8; 128]);
    let nzp = net.thr_nz.as_ptr();
    let rt = &crate::position::RAYSEE;
    let mut mol = std::mem::MaybeUninit::<B128>::uninit();
    let mp = mol.as_mut_ptr() as *mut u8;
    #[cfg(all(simd_x2, not(simd_native)))]
    let (bc_cu, bc_ol, rluts) = unsafe {
        std::ptr::copy_nonoverlapping(pos.board.as_ptr(), mp, 81);
        let cu = ray_avx2::BoardChunks::load(pos.board.as_ptr());
        let mut ol = cu;
        for j in 0..nd {
            let sq = *dsq.get_unchecked(j);
            debug_assert!(sq < 81);
            *mp.add(sq) = *dol.get_unchecked(j);
            ol.change(sq, *dol.get_unchecked(j) ^ *dcu.get_unchecked(j));
        }
        (cu, ol, ray_avx2::RayLuts::load(rt))
    };
    #[cfg(not(all(simd_x2, not(simd_native))))]
    let (cl, chh, ol, oh, vnear, vslide, vrev) = unsafe {
        let bd = pos.board.as_ptr() as *const i8;
        let cl = _mm512_loadu_si512(bd as *const _);
        let chh = _mm512_maskz_loadu_epi8(0x1FFFF, bd.add(64));
        let (mut l, mut h) = (cl, chh);
        for j in 0..nd {
            let s = *dsq.get_unchecked(j);
            let v = _mm512_set1_epi8(*dol.get_unchecked(j) as i8);
            let b = 1u64 << (s & 63);
            let hi = ((s >= 64) as u64).wrapping_neg();
            l = _mm512_mask_mov_epi8(l, b & !hi, v);
            h = _mm512_mask_mov_epi8(h, b & hi, v);
        }
        let (ol, oh) = (l, h);
        _mm512_store_si512(mp as *mut _, ol);
        _mm512_store_si512(mp.add(64) as *mut _, oh);
        (
            cl,
            chh,
            ol,
            oh,
            _mm512_load_si512(rt.nearv.as_ptr() as *const _),
            _mm512_load_si512(rt.slidev.as_ptr() as *const _),
            _mm512_load_si512(rt.revv.as_ptr() as *const _),
        )
    };
    #[cfg(not(all(simd_x2, not(simd_native))))]
    #[allow(unused_unsafe)]
    let scan = |r: __m512i, need_near: bool| -> (u64, u64, u64, u64, u64) {
        unsafe {
            let occ = _mm512_test_epi8_mask(r, r);
            let king = _mm512_cmpeq_epi8_mask(_mm512_and_si512(r, _mm512_set1_epi8(15)), _mm512_set1_epi8(KING as i8));
            let t = (occ | KH).wrapping_sub(KL);
            let clo = occ & !t;
            let mslide = _mm512_test_epi8_mask(_mm512_permutexvar_epi8(r, vslide), vrev);
            let attk = if need_near {
                let mnear = _mm512_test_epi8_mask(_mm512_permutexvar_epi8(r, vnear), vrev);
                clo & ((mnear & KL) | mslide) & !king
            } else {
                0
            };
            (occ & !king, clo, t & !(occ | KH), attk, clo & mslide)
        }
    };
    #[allow(unused_unsafe)]
    let nz8 = |x: u64| -> u32 { unsafe { _pext_u64((((x & !KH).wrapping_add(!KH & 0x7F7F_7F7F_7F7F_7F7F)) | x) & KH, KH) as u32 } };
    let rot4 = |x: u32| -> u32 { ((x << 4) | (x >> 4)) & 0xFF };
    #[allow(unused_unsafe)]
    let spread = |d: u8| -> u64 { unsafe { _pdep_u64(d as u64, KL).wrapping_mul(0xFF) } };
    let same_m = m[0] == m[1];
    for j in 0..nd {
        let c = unsafe { *dsq.get_unchecked(j) };
        debug_assert!(c < 81);
        let pr = unsafe { rt.pos.get_unchecked(c) };
        let (mut cm, mut no, mut ne) = (0u64, 0u64, 0u64);
        for q in 0..nd {
            if q == j {
                continue;
            }
            let sq = unsafe { *dsq.get_unchecked(q) };
            debug_assert!(sq < 81);
            let p = unsafe { *pr.get_unchecked(sq) };
            let b = if p < 64 { 1u64 << p } else { 0 };
            cm |= b;
            if q < j {
                if unsafe { *dol.get_unchecked(q) } == NO_PIECE {
                    no |= b;
                }
                if unsafe { *dcu.get_unchecked(q) } == NO_PIECE {
                    ne |= b;
                }
            }
        }
        let ri = unsafe { rt.idx.get_unchecked(c) };
        let kn = unsafe { rt.kn.get_unchecked(c) };
        let kn_near = unsafe { (pos.by_type.get_unchecked(KNIGHT as usize).andnot(cbb) & *rt.knbb.get_unchecked(c)).any() };
        #[cfg(not(all(simd_x2, not(simd_native))))]
        let ix = unsafe { _mm512_load_si512(ri.as_ptr() as *const _) };
        #[cfg(all(simd_x2, not(simd_native)))]
        let endpoint = if N <= 2 {
            unsafe { rluts.scan(if j == 0 { &bc_cu } else { &bc_ol }, ri.as_ptr(), true) }
        } else {
            (0, 0, 0, 0, 0)
        };
        for side in 0..2 {
            let (x, mb, nl, out) = unsafe {
                if side == 0 {
                    (*dol.get_unchecked(j), mp as *const u8, no, &mut *rem)
                } else {
                    (*dcu.get_unchecked(j), pos.board.as_ptr(), ne, &mut *add)
                }
            };
            if x != NO_PIECE && type_of(x) == KING {
                continue;
            }
            let need_near = x != NO_PIECE;
            #[cfg(all(simd_x2, not(simd_native)))]
            let (tg, clo, below, attk, sl) = if N > 2 {
                unsafe { rluts.scan(if side == 0 { &bc_ol } else { &bc_cu }, ri.as_ptr(), need_near) }
            } else if N == 1 || side != j {
                endpoint
            } else {
                let (tg, clo, _, attk, sl) = endpoint;
                let ray = if cm == 0 { 0 } else { 0xff_u64 << (cm.trailing_zeros() & 56) };
                (tg | cm, (clo & !ray) | cm, 0, attk & !ray, sl & !ray)
            };
            #[cfg(not(all(simd_x2, not(simd_native))))]
            #[allow(unused_unsafe)]
            let (tg, clo, below, attk, sl) = {
                let r = if side == 0 { unsafe { _mm512_permutex2var_epi8(ol, ix, oh) } } else { unsafe { _mm512_permutex2var_epi8(cl, ix, chh) } };
                scan(r, need_near)
            };
            let ps = [out[0].v.as_mut_ptr(), out[1].v.as_mut_ptr()];
            let mut ns = [out[0].n, out[1].n];
            if x != NO_PIECE {
                let mut a = attk & !cm;
                while a != 0 {
                    let s = unsafe { *ri.get_unchecked(a.trailing_zeros() as usize) } as usize;
                    debug_assert!(s < 81);
                    let ms = unsafe { *mb.add(s) };
                    if cfg!(feature = "rayreg") {
                        unsafe { put_r::<NZ>(net, nzp, s, ms, c, x, views, m, ps, &mut ns) }
                    } else {
                        put(net, s, ms, c, x, views, m, out);
                    }
                    a &= a - 1;
                }
                for i in if kn_near { 0..4 } else { 0..0 } {
                    let s = unsafe { *kn.get_unchecked(i) } as usize;
                    let want = if i < 2 { make_piece(BLACK, KNIGHT) } else { make_piece(WHITE, KNIGHT) };
                    if s < 81 && unsafe { *mb.add(s) } == want && !cbb.test(s) {
                        if cfg!(feature = "rayreg") {
                            unsafe { put_r::<NZ>(net, nzp, s, want, c, x, views, m, ps, &mut ns) }
                        } else {
                            put(net, s, want, c, x, views, m, out);
                        }
                    }
                }
                debug_assert!((x as usize) < 32);
                let st = unsafe { *rt.nearv.get_unchecked(x as usize) & !*rt.slidev.get_unchecked(x as usize) };
                let sv = unsafe { *rt.slidev.get_unchecked(x as usize) };
                let mut t = tg & ((KL & spread(st)) | (clo & spread(sv)));
                let is_kn = type_of(x) == KNIGHT;
                if t != 0 || is_kn {
                    if !cfg!(feature = "rayreg") {
                        ns = [out[0].n, out[1].n];
                    }
                    let aw = color_of(x);
                    let ac = unsafe { *TCLS.get_unchecked(type_of(x) as usize) } as usize;
                    let ac9 = threat_mov_cls(ac);
                    let wh = (aw == WHITE) as usize;
                    let pb = unsafe { net.ppair.get_unchecked(x as usize) };
                    let orows = unsafe { net.order.get_unchecked(ac9) };
                    let mut sq = [SQT[0][0].as_ptr(); 2];
                    let mut ord = [orows[0].as_ptr(); 2];
                    let mut vb = [0u32; 2];
                    if same_m {
                        let tt = unsafe { SQT.get_unchecked(m[0] as usize).get_unchecked(wh) };
                        let f = unsafe { *tt.get_unchecked(c) } as usize;
                        sq[0] = tt.as_ptr();
                        ord[0] = unsafe { orows.get_unchecked(f) }.as_ptr();
                        vb[0] = unsafe { *net.from_off.get_unchecked(ac9).get_unchecked(f) };
                    } else {
                        for v in 0..2 {
                            let tt = unsafe { SQT.get_unchecked(m[v] as usize).get_unchecked(wh) };
                            let f = unsafe { *tt.get_unchecked(c) } as usize;
                            sq[v] = tt.as_ptr();
                            ord[v] = unsafe { orows.get_unchecked(f) }.as_ptr();
                            vb[v] = unsafe { *net.from_off.get_unchecked(ac9).get_unchecked(f) } + (v ^ aw) as u32;
                        }
                    }
                    while t != 0 {
                        let to = unsafe { *ri.get_unchecked(t.trailing_zeros() as usize) } as usize;
                        t &= t - 1;
                        debug_assert!(to < 81);
                        let tp = unsafe { *mb.add(to) };
                        unsafe {
                            emit_target::<NZ>(net, nzp, c, aw, ac, pb, same_m, &sq, &ord, &vb, views, m, ps, &mut ns, to, tp);
                        }
                    }
                    if is_kn {
                        let o = if aw == WHITE { 0 } else { 2 };
                        for i in 0..2 {
                            let to = unsafe { *kn.get_unchecked(o + i) } as usize;
                            let tp = if to < 81 { unsafe { *mb.add(to) } } else { NO_PIECE };
                            if tp != NO_PIECE && type_of(tp) != KING {
                                unsafe {
                                    emit_target::<NZ>(net, nzp, c, aw, ac, pb, same_m, &sq, &ord, &vb, views, m, ps, &mut ns, to, tp);
                                }
                            }
                        }
                    }
                    out[0].n = ns[0];
                    out[1].n = ns[1];
                } else if cfg!(feature = "rayreg") {
                    out[0].n = ns[0];
                    out[1].n = ns[1];
                }
            } else {
                let a8 = nz8(sl & !cm);
                let t8 = nz8(clo & tg & !cm);
                let d8 = nz8(below & nl);
                let mut ln = a8 & rot4(t8) & !(d8 | rot4(d8)) & 0xFF;
                while ln != 0 {
                    let d = ln.trailing_zeros() as usize;
                    let e = d ^ 4;
                    let s = unsafe { *ri.get_unchecked(d * 8 + (clo >> (d * 8)).trailing_zeros() as usize) } as usize;
                    let t = unsafe { *ri.get_unchecked(e * 8 + (clo >> (e * 8)).trailing_zeros() as usize) } as usize;
                    debug_assert!(s < 81 && t < 81);
                    let (ms, mt) = unsafe { (*mb.add(s), *mb.add(t)) };
                    if cfg!(feature = "rayreg") {
                        unsafe { put_r::<NZ>(net, nzp, s, ms, t, mt, views, m, ps, &mut ns) }
                    } else {
                        put(net, s, ms, t, mt, views, m, out);
                    }
                    ln &= ln - 1;
                }
                if cfg!(feature = "rayreg") {
                    out[0].n = ns[0];
                    out[1].n = ns[1];
                }
            }
        }
    }
}

#[repr(align(128))]
pub struct Scratch {
    own: [[u32; 2]; 2],
    rem: [L; 2],
    add: [L; 2],
    full: [L; 2],
    kr: L,
    ka: L,
    kr2: L,
    ka2: L,
    pk: [L; 2],
    pa: [L; 2],
}

#[inline(always)]
unsafe fn pf_threats(net: &FastNet, sc: &Scratch, tdif: [bool; 2]) {
    let th = net.thr.ptr() as *const i8;
    let pfp = crate::pf::get();
    let h_thr = pfp.thr;
    let step = crate::pf::line_step();
    let passes: &[(usize, usize)] = if pfp.has(crate::pf::F_THR_STREAM) {
        if cfg!(feature = "tpf21") { &[(0, TR * 32)] } else { &[] }
    } else {
        &[(0, TR * 32), (TR * 32, HALF)]
    };
    let fast_pf = pf_is_fast(pfp, step);
    macro_rules! thr_pass {
        ($f:expr) => {
            for &(a, b) in passes {
                for c in 0..2 {
                    let l = sc.add[c].s();
                    for &x in l {
                        let p = th.add(x as usize * HALF);
                        if a == 0 && b == TR * 32 {
                            pf_tile_fast::<$f>(h_thr, step, p, TR * 32);
                        } else {
                            pf_range_fast::<$f>(h_thr, step, p, a, b);
                        }
                    }
                    if cfg!(feature = "thc") && tdif[c] {
                        for &x in sc.rem[c].s() {
                            let p = th.add(x as usize * HALF);
                            if a == 0 && b == TR * 32 {
                                pf_tile_fast::<$f>(h_thr, step, p, TR * 32);
                            } else {
                                pf_range_fast::<$f>(h_thr, step, p, a, b);
                            }
                        }
                    }
                }
            }
        };
    }
    if fast_pf { thr_pass!(true); } else { thr_pass!(false); }
}

struct Prep {
    ch: Ch,
    hand_old: [Hand; 2],
    king_old: [Square; 2],
    flip: [bool; 2],
    th_flip: [bool; 2],
    reset: [bool; 2],
    fep: u64,
    tdif: [bool; 2],
}

const FTSHIFT: bool = !cfg!(any(feature = "tied", feature = "ngs", feature = "w3072"));

const NOCLS: u8 = 255;
static FT_CLS: [u8; E_KING] = {
    let mut t = [NOCLS; E_KING];
    let max = [0usize, 18, 4, 4, 4, 2, 2, 4];
    let mut pt = 1;
    while pt < 8 {
        let cls = if pt == BISHOP as usize { 1 } else if pt == ROOK as usize { 2 } else { 0 };
        let mut i = 0;
        while i < max[pt] {
            t[HAND_F[pt] + i] = cls;
            t[HAND_E[pt] + i] = cls;
            i += 1;
        }
        pt += 1;
    }
    let mut r = 90;
    while r < E_KING {
        t[r] = if r < 90 + 5 * 162 { 0 } else if r < 90 + 7 * 162 { 1 } else if r < F_KING { 2 } else { 3 };
        r += 1;
    }
    t
};

pub fn ft_row_shift(ft_w: &mut [i16]) -> (usize, usize) {
    let blk = E_KING * HALF;
    let nt = std::thread::available_parallelism().map_or(1, |n| n.get()).clamp(1, 8);
    let per = 45usize.div_ceil(nt);
    let tot = std::sync::atomic::AtomicUsize::new(0);
    let tot2 = std::sync::atomic::AtomicUsize::new(0);
    const NPC: [i32; 4] = [34, 2, 2, 1];
    std::thread::scope(|sc| {
        for (ci, ch) in ft_w.chunks_mut(per * blk).enumerate() {
            let (tot, tot2) = (&tot, &tot2);
            sc.spawn(move || {
                let mut col: Vec<i32> = Vec::with_capacity(E_KING);
                let (mut before, mut after) = (0usize, 0usize);
                for (bi, b) in ch.chunks_mut(blk).enumerate() {
                    let k = ci * per + bi;
                    let own = F_KING + k;
                    let cls_of = |r: usize| -> u8 {
                        if r == own {
                            NOCLS
                        } else if let Some(i) = FILL.iter().position(|&f| f == r) {
                            i as u8
                        } else {
                            FT_CLS[r]
                        }
                    };
                    let rows: [Vec<usize>; 4] = std::array::from_fn(|c| (0..E_KING).filter(|&r| cls_of(r) == c as u8).collect());
                    for j in 0..HALF {
                        let mut own_add = 0i32;
                        for c in 0..4 {
                            let rs = &rows[c];
                            let (mut lo, mut hi) = (i32::MAX, i32::MIN);
                            for &r in rs {
                                let x = b[r * HALF + j] as i32;
                                lo = lo.min(x);
                                hi = hi.max(x);
                            }
                            if lo >= -128 && hi <= 127 {
                                continue;
                            }
                            col.clear();
                            col.extend(rs.iter().map(|&r| b[r * HALF + j] as i32));
                            col.sort_unstable();
                            let cnt = |s: i32| col.len() - col.partition_point(|&x| x <= 127 + s) + col.partition_point(|&x| x < -128 + s);
                            let mut best = (cnt(0), 0i32);
                            before += best.0;
                            for s in -160..=160i32 {
                                let n = cnt(s);
                                if n < best.0 || (n == best.0 && s.abs() < best.1.abs()) {
                                    best = (n, s);
                                }
                            }
                            after += best.0;
                            let s = best.1;
                            if s != 0 {
                                for &r in rs {
                                    let x = &mut b[r * HALF + j];
                                    *x = x.wrapping_sub(s as i16);
                                }
                                own_add += NPC[c] * s;
                            }
                        }
                        let x = &mut b[own * HALF + j];
                        *x = x.wrapping_add(own_add as i16);
                    }
                }
                tot.fetch_add(before, std::sync::atomic::Ordering::Relaxed);
                tot2.fetch_add(after, std::sync::atomic::Ordering::Relaxed);
            });
        }
    });
    (tot.into_inner(), tot2.into_inner())
}

pub struct Evaluator<'a> {
    pub net: &'a FastNet,
    acc: ABuf<AccEntry>,
    finny: ABuf<FinnyEntry>,
    #[cfg(feature = "tied")]
    mfinny: ABuf<FinnyEntry>,
    sc: Box<Scratch>,
    pub stats: [u64; 8],
    pub ple_max: i32,
    fep: u64,
    thc: ABuf<ThcEnt>,
}

fn ka_full(ki: Kinfo, c: Color, board: &[Piece; 81], hand: &[Hand; 2], out: &mut L) {
    out.n = 0;
    for sq in 0..81 {
        let pc = board[sq];
        if pc != NO_PIECE {
            out.push(ka_board(ki, c, pc, sq));
        }
    }
    for hc in 0..2 {
        for pt in held_kinds(hand[hc]) {
            for i in 0..hand_count(hand[hc], pt) {
                out.push(ka_hand(ki, c, hc, pt, i));
            }
        }
    }
    if FTSHIFT {
        let mut n = [0u32; 3];
        for &pc in board.iter() {
            if pc != NO_PIECE {
                match raw_type(type_of(pc)) {
                    BISHOP => n[1] += 1,
                    ROOK => n[2] += 1,
                    KING => {}
                    _ => n[0] += 1,
                }
            }
        }
        for h in hand {
            n[1] += hand_count(*h, BISHOP);
            n[2] += hand_count(*h, ROOK);
            n[0] += hand_total(*h) - hand_count(*h, BISHOP) - hand_count(*h, ROOK);
        }
        fills(ki, n[0] | n[1] << 8 | n[2] << 16, NPC_FULL, out);
    } else {
        while out.n < 40 {
            out.push(ki.base);
        }
    }
}

const FILL: [usize; 3] = [19, 38, 43];
const NPC_FULL: u32 = if FTSHIFT { 34 | 2 << 8 | 2 << 16 } else { 40 };

#[inline]
fn npc_of(pos: &Position) -> u32 {
    let all = pos.occ().count() + hand_total(pos.hand[0]) + hand_total(pos.hand[1]);
    if !FTSHIFT {
        return all;
    }
    let b = pos.by_type[BH].count() + hand_count(pos.hand[0], BISHOP) + hand_count(pos.hand[1], BISHOP);
    let r = pos.by_type[RD].count() + hand_count(pos.hand[0], ROOK) + hand_count(pos.hand[1], ROOK);
    let m = all - b - r - pos.by_type[KING as usize].count();
    m | b << 8 | r << 16
}

#[inline(always)]
fn fills(ki: Kinfo, have: u32, want: u32, out: &mut L) {
    if FTSHIFT {
        for (i, &row) in FILL.iter().enumerate() {
            let (h, w) = ((have >> (8 * i)) & 255, (want >> (8 * i)) & 255);
            for _ in h..w {
                out.push(koff(ki, row));
            }
        }
    } else {
        for _ in have..want {
            out.push(ki.base);
        }
    }
}

#[inline(always)]
unsafe fn board_diff(a: *const u8, b: *const u8) -> [u64; 2] {
    #[cfg(all(simd_x2, not(simd_native)))]
    {
        use core::arch::x86_64::*;
        let m0 = !(_mm256_movemask_epi8(_mm256_cmpeq_epi8(_mm256_loadu_si256(a as *const __m256i), _mm256_loadu_si256(b as *const __m256i))) as u32) as u64;
        let m1 = !(_mm256_movemask_epi8(_mm256_cmpeq_epi8(_mm256_loadu_si256(a.add(32) as *const __m256i), _mm256_loadu_si256(b.add(32) as *const __m256i))) as u32) as u64;
        let m2 = (!(_mm_movemask_epi8(_mm_cmpeq_epi8(_mm_loadu_si128(a.add(64) as *const __m128i), _mm_loadu_si128(b.add(64) as *const __m128i))) as u16)) as u64;
        let m80 = ((*a.add(80) != *b.add(80)) as u64) << 16;
        [m0 | (m1 << 32), m2 | m80]
    }
    #[cfg(not(all(simd_x2, not(simd_native))))]
    {
        let k = (1u64 << 17) - 1;
        [
            _mm512_cmpneq_epi8_mask(_mm512_loadu_si512(a as *const _), _mm512_loadu_si512(b as *const _)),
            _mm512_mask_cmpneq_epi8_mask(k, _mm512_maskz_loadu_epi8(k, a.add(64) as *const i8), _mm512_maskz_loadu_epi8(k, b.add(64) as *const i8)),
        ]
    }
}

const FINNY_BANK: usize = 2 * 81;

#[cfg_attr(simd_native, target_feature(enable = "avx512f,avx512bw"))]
unsafe fn finny_plan(fb: &ABuf<FinnyEntry>, c: Color, ksq: usize, board: &[Piece; 81], hand: &[Hand; 2], npc: u32, kr: &mut L, ka: &mut L) -> bool {
    let e0 = fb.ptr().add(c * 81 + ksq) as *mut FinnyEntry;
    let mut e = &*e0;
    let ki = kinfo(c, ksq);
    kr.n = 0;
    ka.n = 0;
    if !e.ok {
        ka_full(ki, c, board, hand, ka);
        return true;
    }
    let mut d = board_diff(e.board.as_ptr(), board.as_ptr());
    let mut n = d[0].count_ones() + d[1].count_ones();
    let mut src = 0u8;
    let e1 = &*e0.add(FINNY_BANK);
    if n > 0 && e1.ok {
        let d1 = board_diff(e1.board.as_ptr(), board.as_ptr());
        let n1 = d1[0].count_ones() + d1[1].count_ones();
        if n1 < n {
            (d, n, src, e) = (d1, n1, 1, e1);
        }
    }
    (*e0).pick = [src, if n > 0 { 1 - src } else { src }];
    for h in 0..2 {
        let mut m = d[h];
        while m != 0 {
            let s = 64 * h + m.trailing_zeros() as usize;
            m &= m - 1;
            let (o, nw) = (e.board[s], board[s]);
            if o != NO_PIECE {
                kr.push(ka_board(ki, c, o, s));
            }
            if nw != NO_PIECE {
                ka.push(ka_board(ki, c, nw, s));
            }
        }
    }
    hand_diff(ki, c, &e.hand, hand, kr, ka);
    fills(ki, npc, e.npc, ka);
    fills(ki, e.npc, npc, kr);
    false
}

#[inline(always)]
unsafe fn finny_pf(net: &FastNet, kr: &L, ka: &L) {
    let (fb, row, tile) = ft_rows(net);
    if crate::pf::finny_flat() {
        pf_ft(fb, row, tile, &[kr.s(), ka.s()]);
    } else {
        pf_tm(fb, row, tile, &[kr.s(), ka.s()]);
    }
}

#[inline(always)]
unsafe fn finny_finish(net: &FastNet, fb: &ABuf<FinnyEntry>, c: Color, ksq: usize, board: &[Piece; 81], hand: &[Hand; 2], npc: u32, fresh: bool, kr: &L, ka: &L) -> *const i16 {
    let e0 = fb.ptr().add(c * 81 + ksq);
    let [src, dst] = if fresh { [0, 0] } else { (*e0).pick };
    let from = (*e0.add(FINNY_BANK * src as usize)).acc.as_ptr();
    let e = &mut *e0.add(FINNY_BANK * dst as usize);
    if fresh {
        apply(net, e.acc.as_mut_ptr(), net.bias.ptr(), std::ptr::null(), std::ptr::null(), &[], ka.s(), &[], &[]);
        e.ok = true;
    } else if src != dst {
        apply(net, e.acc.as_mut_ptr(), from, std::ptr::null(), std::ptr::null(), kr.s(), ka.s(), &[], &[]);
        e.ok = true;
    } else if kr.n + ka.n > 0 {
        let p = e.acc.as_mut_ptr();
        apply(net, p, p, std::ptr::null(), std::ptr::null(), kr.s(), ka.s(), &[], &[]);
    }
    e.board[..81].copy_from_slice(board);
    e.hand = *hand;
    e.npc = npc;
    e.acc.as_ptr()
}

unsafe fn finny(net: &FastNet, fb: &ABuf<FinnyEntry>, sc: &mut Scratch, c: Color, ksq: usize, board: &[Piece; 81], hand: &[Hand; 2], npc: u32) -> *const i16 {
    if !KINGS && ksq >= SQ_NB {
        return net.bias.ptr();
    }
    let fresh = finny_plan(fb, c, ksq, board, hand, npc, &mut sc.kr, &mut sc.ka);
    finny_pf(net, &sc.kr, &sc.ka);
    finny_finish(net, fb, c, ksq, board, hand, npc, fresh, &sc.kr, &sc.ka)
}

#[inline(always)]
unsafe fn thc_apply(net: &FastNet, thc: &ABuf<ThcEnt>, sc: &Scratch, c: usize, m: bool, dst: *mut i16, h: *const i16, dif: bool) {
    let t = &mut *thc.ptr().add(2 * c + m as usize);
    let f = &sc.full[c];
    let dif = dif && t.ok;
    if dif {
        if pf_is_fast(crate::pf::get(), crate::pf::line_step()) {
            thc_tiles::<true>(net, dst, h, t.acc.as_mut_ptr(), false, sc.rem[c].s(), sc.add[c].s());
        } else {
            thc_tiles::<false>(net, dst, h, t.acc.as_mut_ptr(), false, sc.rem[c].s(), sc.add[c].s());
        }
    } else {
        if pf_is_fast(crate::pf::get(), crate::pf::line_step()) {
            thc_tiles::<true>(net, dst, h, t.acc.as_mut_ptr(), true, &[], f.s());
        } else {
            thc_tiles::<false>(net, dst, h, t.acc.as_mut_ptr(), true, &[], f.s());
        }
    }
    t.ok = f.n <= THC_CAP;
    if t.ok {
        t.v[..f.n].copy_from_slice(f.s());
        t.n = f.n;
    }
}

#[cfg(feature = "tied")]
unsafe fn mfinny_update(net: &FastNet, mfinny: &ABuf<FinnyEntry>, c: Color, ksq: usize, board: &[Piece; 81], hand: &[Hand; 2], npc: u32, kr: &mut L, ka: &mut L) -> (*const i16, u32) {
    let ki = kinfo(c, ksq);
    let m = ki.m;
    let e = &mut *mfinny.ptr().add(2 * c + m as usize);
    let mut k_folded = if c == WHITE { 80 - ksq } else { ksq };
    if m {
        k_folded = mir(k_folded);
    }
    let own_row = (crate::tied_id::STRIDE + k_folded) as u32;
    kr.n = 0;
    ka.n = 0;
    let base_ki = Kinfo::new(0, m);
    if !e.ok {
        for sq in 0..81 {
            let pc = board[sq];
            if pc != NO_PIECE && !(type_of(pc) == KING && color_of(pc) == c) {
                ka.push(ka_board(base_ki, c, pc, sq));
            }
        }
        for hc in 0..2 {
            for pt in held_kinds(hand[hc]) {
                for i in 0..hand_count(hand[hc], pt) {
                    ka.push(ka_hand(base_ki, c, hc, pt, i));
                }
            }
        }
        for _ in npc..40 {
            ka.push(0);
        }
        apply(net, e.acc.as_mut_ptr(), net.bias.ptr(), std::ptr::null(), std::ptr::null(), &[], ka.s(), &[], &[]);
        e.ok = true;
    } else {
        let d = board_diff(e.board.as_ptr(), board.as_ptr());
        for h in 0..2 {
            let mut bm = d[h];
            while bm != 0 {
                let s = 64 * h + bm.trailing_zeros() as usize;
                bm &= bm - 1;
                let (o, nw) = (e.board[s], board[s]);
                if o != NO_PIECE {
                    kr.push(ka_board(base_ki, c, o, s));
                }
                if nw != NO_PIECE && !(type_of(nw) == KING && color_of(nw) == c) {
                    ka.push(ka_board(base_ki, c, nw, s));
                }
            }
        }
        hand_diff(base_ki, c, &e.hand, hand, kr, ka);
        for _ in npc..e.npc {
            ka.push(0);
        }
        for _ in e.npc..npc {
            kr.push(0);
        }
        if kr.n + ka.n > 0 {
            let p = e.acc.as_mut_ptr();
            apply(net, p, p, std::ptr::null(), std::ptr::null(), kr.s(), ka.s(), &[], &[]);
        }
    }
    e.board[..81].copy_from_slice(board);
    e.board[ksq] = NO_PIECE;
    e.hand = *hand;
    e.npc = npc;
    (e.acc.as_ptr(), own_row)
}

#[cfg(feature = "w3072")]
#[inline(always)]
unsafe fn psqt_add_row(net: &FastNet, dst: &mut [i32; 8], id: usize, sign: i32) {
    let base = if net.psqt_ka_compact {
            #[cfg(feature = "tied")]
            { if net.ka_compact { id } else { crate::tied_id::tied_id(id) } }
            #[cfg(not(feature = "tied"))]
            {
                let k = id / 2277;
                let b = id % 2277;
                if b == 2196 + k { 2277 + k } else { b }
            }
        } else {
            id
        };
    let p = net.psqt_rows.ptr().add(base * 8);
    psqt_acc(dst, |v| if sign > 0 { v.add(p) } else { v.sub(p) });
}

#[cfg(all(feature = "w3072", target_arch = "x86_64", target_feature = "avx2"))]
#[derive(Clone, Copy)]
struct P8(core::arch::x86_64::__m256i);
#[cfg(all(feature = "w3072", target_arch = "x86_64", target_feature = "avx2"))]
impl P8 {
    #[inline(always)]
    unsafe fn load(p: *const i32) -> P8 { P8(core::arch::x86_64::_mm256_loadu_si256(p as *const _)) }
    #[inline(always)]
    unsafe fn add(self, p: *const i32) -> P8 { P8(core::arch::x86_64::_mm256_add_epi32(self.0, P8::load(p).0)) }
    #[inline(always)]
    unsafe fn sub(self, p: *const i32) -> P8 { P8(core::arch::x86_64::_mm256_sub_epi32(self.0, P8::load(p).0)) }
    #[inline(always)]
    unsafe fn store(self, p: *mut i32) { core::arch::x86_64::_mm256_storeu_si256(p as *mut _, self.0) }
}
#[cfg(all(feature = "w3072", not(all(target_arch = "x86_64", target_feature = "avx2"))))]
#[derive(Clone, Copy)]
struct P8([i32; 8]);
#[cfg(all(feature = "w3072", not(all(target_arch = "x86_64", target_feature = "avx2"))))]
impl P8 {
    #[inline(always)]
    unsafe fn load(p: *const i32) -> P8 { P8(*(p as *const [i32; 8])) }
    #[inline(always)]
    unsafe fn add(self, p: *const i32) -> P8 { P8(std::array::from_fn(|b| self.0[b].wrapping_add(*p.add(b)))) }
    #[inline(always)]
    unsafe fn sub(self, p: *const i32) -> P8 { P8(std::array::from_fn(|b| self.0[b].wrapping_sub(*p.add(b)))) }
    #[inline(always)]
    unsafe fn store(self, p: *mut i32) { *(p as *mut [i32; 8]) = self.0 }
}
#[cfg(feature = "w3072")]
#[inline(always)]
unsafe fn psqt_acc(dst: &mut [i32; 8], f: impl FnOnce(P8) -> P8) { f(P8::load(dst.as_ptr())).store(dst.as_mut_ptr()) }

#[cfg(feature = "w3072")]
#[inline(always)]
unsafe fn psqt_thr_rows<const ADD: bool>(net: &FastNet, dst: &mut [i32; 8], l: &[u32]) {
    psqt_acc(dst, |mut v| {
        for &id in l {
            let q = net.psqt_thr.ptr().add(id as usize * 8);
            v = if ADD { v.add(q) } else { v.sub(q) };
        }
        v
    });
}

#[cfg(feature = "w3072")]
#[inline(always)]
unsafe fn psqt_compute_full_view(net: &FastNet, pos: &Position, c: Color, dst: &mut [i32; 8], ka: &mut L, thr: &L) {
    dst.fill(0);
    let ki = kinfo(c, pos.king[c]);
    if pos.king[c] < 81 {
        ka_full(ki, c, &pos.board, &pos.hand, ka);
        for &id in ka.s() {
            psqt_add_row(net, dst, id as usize, 1);
        }
    }
    psqt_thr_rows::<true>(net, dst, thr.s());
}

#[inline(always)]
fn use_hm(net: &FastNet) -> bool {
    (cfg!(feature = "tournament") && !cfg!(feature = "tied")) || NGS || net.hm
}

const HAS_PLE: bool = !NGS && (HALF == crate::mlh_w::MLH_NF || cfg!(any(feature = "w2048", feature = "w1792")));

impl<'a> Evaluator<'a> {
    pub fn new(net: &'a FastNet) -> Evaluator<'a> {
        let sc: Box<Scratch> = unsafe {
            let lay = Layout::new::<Scratch>();
            Box::from_raw(alloc_zeroed(lay) as *mut Scratch)
        };
        let thc = ABuf::zeroed(if cfg!(feature = "thc") { 4 } else { 0 });
        Evaluator { net, acc: ABuf::large(crate::position::MAX_STATES), finny: ABuf::large(2 * FINNY_BANK), #[cfg(feature = "tied")] mfinny: ABuf::zeroed(4), sc, stats: [0; 8], ple_max: 0, fep: 0, thc }
    }

    pub fn clear(&mut self) {
        self.fep += 1;
        for e in self.acc.iter_mut() {
            e.ok = false;
        }
        for e in self.finny.iter_mut() {
            e.ok = false;
        }
        #[cfg(feature = "tied")]
        for e in self.mfinny.iter_mut() {
            e.ok = false;
        }
        for e in self.thc.iter_mut() {
            e.ok = false;
        }
    }

    #[inline(always)]
    fn valid(&self, pos: &Position, s: usize) -> bool {
        debug_assert!(s < pos.st.len());
        let e = unsafe { &*self.acc.ptr().add(s) };
        e.ok && e.key == unsafe { pos.st.get_unchecked(s) }.key()
    }

    #[inline]
    pub fn ensure(&mut self, pos: &Position) -> &AccEntry {
        let sp = pos.sp;
        if self.valid(pos, sp) {
            self.stats[0] += 1;
            return unsafe { &*self.acc.ptr().add(sp) };
        }
        unsafe { self.ensure_miss(pos) }
    }

    #[inline(never)]
    unsafe fn ensure_miss(&mut self, pos: &Position) -> &AccEntry {
        let sp = pos.sp;
        let kl = !KINGS && pos.king[0].max(pos.king[1]) >= SQ_NB;
        let (mut n, mut mv) = (0, 0);
        while !kl && n < sp && mv < 3 && (n == 0 || !self.valid(pos, sp - n)) {
            debug_assert!(sp - n < pos.st.len());
            mv += (pos.st.get_unchecked(sp - n).mv != MOVE_NULL) as usize;
            n += 1;
        }
        if kl || sp == 0 || mv > 2 || !self.valid(pos, sp - n) {
            self.stats[3] += 1;
            prof!(7, self.refresh(pos));
        } else if mv == 0 {
            return &*self.acc.ptr().add(sp - n);
        } else {
            self.stats[mv] += 1;
            debug_assert!(sp < pos.st.len());
            let st = pos.st.get_unchecked(sp - (pos.st.get_unchecked(sp).mv == MOVE_NULL) as usize);
            if mv == 1 && n <= 2 && st.mv != MOVE_NONE && type_of((st.mv >> 16) as Piece) != KING {
                if mv_is_drop(st.mv) {
                    if self.net.thr_full { self.update1::<false, 1>(pos, n, st.mv, NO_PIECE) } else { self.update1::<true, 1>(pos, n, st.mv, NO_PIECE) }
                } else if self.net.thr_full {
                    self.update1::<false, 2>(pos, n, st.mv, st.captured)
                } else {
                    self.update1::<true, 2>(pos, n, st.mv, st.captured)
                }
            } else {
                self.update(pos, n, mv);
            }
        }
        let e = &mut *self.acc.ptr().add(sp);
        e.ok = true;
        debug_assert!(sp < pos.st.len());
        e.key = pos.st.get_unchecked(sp).key();
        &*self.acc.ptr().add(sp)
    }

    #[cold]
    #[inline(never)]
    unsafe fn refresh(&mut self, pos: &Position) {
        self.fep += 1;
        let net = self.net;
        let e = &mut *self.acc.ptr().add(pos.sp);
        let sc = &mut *self.sc;
        threat_full(net, pos, &mut sc.full);
        let npc = npc_of(pos);
        for c in 0..2 {
            let h = finny(net, &self.finny, sc, c, pos.king[c], &pos.board, &pos.hand, npc);
            #[cfg(feature = "w3072")]
            if net.psqt.is_some() {
                psqt_compute_full_view(net, pos, c, &mut e.psqt[c], &mut sc.kr, &sc.full[c]);
            }
            if cfg!(feature = "thc") {
                let m = use_hm(net) && hm_flag(pos.king[c], if c == 0 { BLACK } else { WHITE });
                let f = &mut sc.full[c];
                e.ek[c] = [f.v[f.n - 2], f.v[f.n - 1]];
                f.v[..f.n].sort_unstable();
                sc.rem[c].n = 0;
                sc.add[c].n = 0;
                let t = &*self.thc.ptr().add(2 * c + m as usize);
                let dif = t.ok && {
                    thc_diff(&t.v[..t.n], f.s(), &mut sc.rem[c], &mut sc.add[c]);
                    sc.rem[c].n + sc.add[c].n < f.n
                };
                thc_apply(net, &self.thc, sc, c, m, e.v[c].as_mut_ptr(), h, dif);
                continue;
            }
            let f = &sc.full[c];
            apply(net, e.v[c].as_mut_ptr(), h, std::ptr::null(), std::ptr::null(), &[], &[], &[], f.s());
            debug_assert!(f.n >= 2 && f.n <= LCAP);
            e.ek[c] = [*f.v.get_unchecked(f.n - 2), *f.v.get_unchecked(f.n - 1)];
        }
    }

    #[inline(always)]
    unsafe fn lists(&mut self, pos: &Position, n: usize, mv: usize) -> Prep {
        let net = self.net;
        let sp = pos.sp;
        let mut ch = Ch { n: 0, sq: [0; 8], old: [NO_PIECE; 8] };
        let mut hand_old = pos.hand;
        let mut king_old = pos.king;
        for d in 0..n {
            debug_assert!(sp - d < pos.st.len());
            let st = pos.st.get_unchecked(sp - d);
            let m = st.mv;
            if m == MOVE_NULL || m == MOVE_NONE {
                continue;
            }
            let after = (m >> 16) as Piece;
            let mover = color_of(after);
            let to = mv_to(m);
            if mv_is_drop(m) {
                ch.set(to, NO_PIECE);
                hand_old[mover] += hand_one(mv_dropped(m));
            } else {
                let from = mv_from(m);
                let before = if mv_is_promote(m) { after - PROMOTE } else { after };
                ch.set(to, st.captured);
                ch.set(from, before);
                if st.captured != NO_PIECE {
                    hand_old[mover] -= hand_one(raw_type(type_of(st.captured)));
                }
                if type_of(before) == KING {
                    king_old[mover] = from;
                }
            }
        }
        let sc = &mut *self.sc;
        let hm = use_hm(net);
        let kn = pos.king;
        let mo = [hm && hm_flag(king_old[0], BLACK), hm && hm_flag(king_old[1], WHITE)];
        let mc = [hm && hm_flag(kn[0], BLACK), hm && hm_flag(kn[1], WHITE)];
        let th_flip = [mo[0] != mc[0], mo[1] != mc[1]];
        #[cfg(feature = "tied")]
        let ka_hm = net.ka_hm;
        #[cfg(not(feature = "tied"))]
        let ka_hm = hm;
        let ka_mo = [ka_hm && hm_flag(king_old[0], BLACK), ka_hm && hm_flag(king_old[1], WHITE)];
        let ka_mc = [ka_hm && hm_flag(kn[0], BLACK), ka_hm && hm_flag(kn[1], WHITE)];
        let ka_flip = [ka_mo[0] != ka_mc[0], ka_mo[1] != ka_mc[1]];
        let flip = [ka_flip[0] || th_flip[0], ka_flip[1] || th_flip[1]];
        let reset = [0, 1].map(|c| {
            if king_old[c] == kn[c] {
                return false;
            }
            if cfg!(feature = "tied") {
                if king_old[c] >= 81 || kn[c] >= 81 { true } else { ka_flip[c] }
            } else {
                true
            }
        });
        let views = [!th_flip[0], !th_flip[1]];
        for c in 0..2 {
            sc.rem[c].n = 0;
            sc.add[c].n = 0;
            sc.own[c] = [u32::MAX; 2];
            if !ka_flip[c] && !reset[c] {
                let ki = kinfo(c, kn[c]);
                let (kr, ka) = (&mut sc.pk[c], &mut sc.pa[c]);
                kr.n = 0;
                ka.n = 0;
                debug_assert!(ch.n <= 8);
                std::hint::assert_unchecked(ch.n <= 8);
                for i in 0..ch.n {
                    let (s, o) = (*ch.sq.get_unchecked(i), *ch.old.get_unchecked(i));
                    debug_assert!(s < SQ_NB);
                    let nw = *pos.board.get_unchecked(s);
                    if o == nw {
                        continue;
                    }
                    if o != NO_PIECE {
                        if own_king(o, c) {
                            sc.own[c][0] = ka_board(ki, c, o, s);
                        } else {
                            kr.push(ka_board(ki, c, o, s));
                        }
                    }
                    if nw != NO_PIECE {
                        if own_king(nw, c) {
                            sc.own[c][1] = ka_board(ki, c, nw, s);
                        } else {
                            ka.push(ka_board(ki, c, nw, s));
                        }
                    }
                }
                hand_diff(ki, c, &hand_old, &pos.hand, kr, ka);
                if mv == 1 {
                    let (fb, row, tile) = ft_rows(net);
                    pf_ft(fb, row, tile, &[ka.s()]);
                } else if cfg!(feature = "pfgp") && crate::pf::pfgp() {
                    let (fb, row, tile) = ft_rows(net);
                    pf_ft(fb, row, tile, &[kr.s(), ka.s()]);
                }
            }
        }
        prof!(0, {
            threat_diff(net, pos, &ch, views, mc, &mut sc.rem, &mut sc.add);
            if th_flip[0] || th_flip[1] {
                threat_full(net, pos, &mut sc.full);
            }
        });
        #[cfg(feature = "w3072")]
        if net.psqt.is_some() {
            for c in 0..2 {
                for l in [&sc.add[c]] {
                    for &id in l.s() {
                        _mm_prefetch::<_MM_HINT_T0>(net.psqt_thr.ptr().add(id as usize * 8) as *const i8);
                    }
                }
            }
        }
        let mut tdif = [false; 2];
        if cfg!(feature = "thc") && (th_flip[0] || th_flip[1]) {
            for c in 0..2 {
                if !flip[c] {
                    continue;
                }
                let f = &mut sc.full[c];
                f.v[..f.n].sort_unstable();
                let t = &*self.thc.ptr().add(2 * c + mc[c] as usize);
                if t.ok {
                    thc_diff(&t.v[..t.n], f.s(), &mut sc.rem[c], &mut sc.add[c]);
                    tdif[c] = sc.rem[c].n + sc.add[c].n < f.n;
                    if tdif[c] {
                        let q = t.acc.as_ptr() as *const i8;
                        let o = 0;
                        let pfp = crate::pf::get();
                        let step = crate::pf::line_step();
                        if pf_is_fast(pfp, step) {
                            pf_range_fast::<true>(pfp.thr, step, q, o, 2 * HALF);
                        } else {
                            crate::pf::emit_range(pfp.thr, step, q, o, 2 * HALF);
                        }
                    } else {
                        sc.rem[c].n = 0;
                        sc.add[c].n = 0;
                    }
                }
            }
        }
        pf_threats(net, sc, tdif);
        Prep { ch, hand_old, king_old, flip, th_flip, reset, fep: self.fep, tdif }
    }

    #[inline(never)]
    unsafe fn update1<const NZ: bool, const N: usize>(&mut self, pos: &Position, n: usize, m: Move, cap: Piece) {
        let net = self.net;
        let sc = &mut *self.sc;
        let kn = pos.king;
        let hm = use_hm(net);
        let mc = [hm && hm_flag(kn[0], BLACK), hm && hm_flag(kn[1], WHITE)];
        let pc = (m >> 16) as Piece;
        let (us, to) = (color_of(pc), mv_to(m));
        let (mut dsq, mut dol, mut dcu) = ([to; N], [cap; N], [pc; N]);
        let mut cbb = Bb::sq(to);
        if N == 2 {
            let from = mv_from(m);
            (dsq[1], dol[1], dcu[1]) = (from, if mv_is_promote(m) { pc - PROMOTE } else { pc }, NO_PIECE);
            cbb |= Bb::sq(from);
        }
        for c in 0..2 {
            let ki = kinfo(c, kn[c]);
            let (kr, ka) = (&mut sc.pk[c], &mut sc.pa[c]);
            kr.n = 0;
            ka.n = 0;
            sc.rem[c].n = 0;
            sc.add[c].n = 0;
            ka.push(ka_board(ki, c, pc, to));
            if N == 1 {
                let pt = mv_dropped(m);
                kr.push(ka_hand(ki, c, us, pt, hand_count(pos.hand[us], pt)));
            } else {
                kr.push(ka_board(ki, c, dol[1], dsq[1]));
                if cap != NO_PIECE {
                    let pt = raw_type(type_of(cap));
                    kr.push(ka_board(ki, c, cap, to));
                    ka.push(ka_hand(ki, c, us, pt, hand_count(pos.hand[us], pt) - 1));
                }
            }
            let (fb, row, tile) = ft_rows(net);
            pf_ft(fb, row, tile, &[ka.s()]);
        }
        prof!(0, {
            threat_diff_sq::<NZ, N>(net, pos, &dsq, &dol, &dcu, N, cbb, [true; 2], mc, &mut sc.rem, &mut sc.add)
        });
        #[cfg(feature = "w3072")]
        if net.psqt.is_some() {
            for c in 0..2 {
                for &id in sc.add[c].s() {
                    _mm_prefetch::<_MM_HINT_T0>(net.psqt_thr.ptr().add(id as usize * 8) as *const i8);
                }
            }
        }
        pf_threats(net, sc, [false; 2]);
        let src = &*self.acc.ptr().add(pos.sp - n);
        let dst = &mut *self.acc.ptr().add(pos.sp);
        let ek_same = if N == 1 {
            !V5 && crate::tables::ZONE[us].test(to)
        } else {
            let z = crate::tables::ZONE[us];
            cap == NO_PIECE && z.test(dsq[1]) == z.test(to)
        };
        if ek_same {
            dst.ek[0] = src.ek[0];
            dst.ek[1] = src.ek[1];
            debug_assert_eq!(dst.ek, ek_rows(net, pos));
        } else {
            let ek = prof!(4, ek_rows(net, pos));
            for c in 0..2 {
                for j in 0..2 {
                    if src.ek[c][j] != ek[c][j] {
                        sc.rem[c].push(src.ek[c][j]);
                        sc.add[c].push(ek[c][j]);
                    }
                    dst.ek[c][j] = ek[c][j];
                }
            }
        }
        for c in 0..2 {
            let (kr, ka) = (&sc.pk[c], &sc.pa[c]);
            self.stats[6] += (kr.n + ka.n) as u64;
            self.stats[7] += (sc.rem[c].n + sc.add[c].n) as u64;
            let z = std::ptr::null();
            prof!(1, apply(net, dst.v[c].as_mut_ptr(), src.v[c].as_ptr(), z, z, kr.s(), ka.s(), sc.rem[c].s(), sc.add[c].s()));
            #[cfg(feature = "w3072")]
            if net.psqt.is_some() {
                let mut pv = src.psqt[c];
                for &id in kr.s() { psqt_add_row(net, &mut pv, id as usize, -1); }
                for &id in ka.s() { psqt_add_row(net, &mut pv, id as usize, 1); }
                psqt_thr_rows::<false>(net, &mut pv, sc.rem[c].s());
                psqt_thr_rows::<true>(net, &mut pv, sc.add[c].s());
                dst.psqt[c] = pv;
            }
        }
    }

    #[inline(never)]
    unsafe fn update(&mut self, pos: &Position, n: usize, mv: usize) {
        let net = self.net;
        let sp = pos.sp;
        let Prep { ch, hand_old, king_old, flip, th_flip, reset, fep, tdif } = self.lists(pos, n, mv);
        let planned = fep == self.fep;
        if reset[0] || reset[1] || flip[0] || flip[1] {
            self.fep += 1;
        }
        let src = &*self.acc.ptr().add(sp - n);
        let dst = &mut *self.acc.ptr().add(sp);
        let sc = &mut *self.sc;
        let kn = pos.king;
        let ek = prof!(4, ek_rows(net, pos));
        let npc = if reset[0] || reset[1] || flip[0] || flip[1] { npc_of(pos) } else { 0 };
        for c in 0..2 {
            let d = dst.v[c].as_mut_ptr();
            if flip[c] {
                self.stats[5] += 1;
                #[cfg(feature = "tied")]
                if !th_flip[c] && kn[c] < 81 && king_old[c] < 81 {
                    prof!(3, {
                        let mut ob = pos.board;
                        debug_assert!(ch.n <= 8);
                        std::hint::assert_unchecked(ch.n <= 8);
                        for i in 0..ch.n {
                            let s = *ch.sq.get_unchecked(i);
                            debug_assert!(s < SQ_NB);
                            *ob.get_unchecked_mut(s) = *ch.old.get_unchecked(i);
                        }
                        let (ho, old_own) = mfinny_update(net, &self.mfinny, c, king_old[c], &ob, &hand_old, npc, &mut sc.kr, &mut sc.ka);
                        let (hn, new_own) = mfinny_update(net, &self.mfinny, c, kn[c], &pos.board, &pos.hand, npc, &mut sc.kr2, &mut sc.ka2);
                        for j in 0..2 {
                            if src.ek[c][j] != ek[c][j] {
                                sc.rem[c].push(src.ek[c][j]);
                                sc.add[c].push(ek[c][j]);
                            }
                        }
                        apply(net, d, src.v[c].as_ptr(), ho, hn, &[old_own, 0, 0, 0][..1], &[new_own, 0, 0, 0][..1], sc.rem[c].s(), sc.add[c].s());
                    });
                    dst.ek[c] = ek[c];
                    #[cfg(feature = "w3072")]
                    if net.psqt.is_some() {
                        threat_full(net, pos, &mut sc.full);
                        psqt_compute_full_view(net, pos, c, &mut dst.psqt[c], &mut sc.kr, &sc.full[c]);
                    }
                    continue;
                }
                prof!(3, {
                    if !th_flip[c] {
                        threat_full(net, pos, &mut sc.full);
                    }
                    #[cfg(feature = "tied")]
                    let (h, own_opt) = if kn[c] < 81 {
                        let (base_h, own_row) = mfinny_update(net, &self.mfinny, c, kn[c], &pos.board, &pos.hand, npc, &mut sc.kr, &mut sc.ka);
                        (base_h, Some(own_row))
                    } else {
                        (finny(net, &self.finny, sc, c, kn[c], &pos.board, &pos.hand, npc), None)
                    };
                    #[cfg(not(feature = "tied"))]
                    let (h, own_opt): (*const i16, Option<u32>) = (finny(net, &self.finny, sc, c, kn[c], &pos.board, &pos.hand, npc), None);
                    if cfg!(feature = "thc") {
                        let m = use_hm(net) && hm_flag(kn[c], if c == 0 { BLACK } else { WHITE });
                        thc_apply(net, &self.thc, sc, c, m, d, h, planned && tdif[c]);
                    } else {
                        apply(net, d, h, std::ptr::null(), std::ptr::null(), &[], &[], &[], sc.full[c].s());
                    }
                    if let Some(own_row) = own_opt {
                        let q = own_row16(net, own_row);
                        for i in (0..HALF).step_by(32) {
                            std::ptr::write_unaligned(d.add(i) as *mut __m512i, _mm512_add_epi16(ld(d.add(i)), ld(q.add(i))));
                        }
                    }
                });
                dst.ek[c] = ek[c];
                #[cfg(feature = "w3072")]
                if net.psqt.is_some() {
                    psqt_compute_full_view(net, pos, c, &mut dst.psqt[c], &mut sc.kr, &sc.full[c]);
                }
                continue;
            }
            #[cfg(not(feature = "tied"))]
            let _ = th_flip;
            for j in 0..2 {
                if src.ek[c][j] != ek[c][j] {
                    sc.rem[c].push(src.ek[c][j]);
                    sc.add[c].push(ek[c][j]);
                }
            }
            dst.ek[c][0] = ek[c][0];
            dst.ek[c][1] = ek[c][1];
            if reset[c] {
                self.stats[4] += 1;
                prof!(2, {
                    let mut ob = pos.board;
                    debug_assert!(ch.n <= 8);
                    std::hint::assert_unchecked(ch.n <= 8);
                    for i in 0..ch.n {
                        let s = *ch.sq.get_unchecked(i);
                        debug_assert!(s < SQ_NB);
                        *ob.get_unchecked_mut(s) = *ch.old.get_unchecked(i);
                    }
                    let fo = finny_plan(&self.finny, c, king_old[c], &ob, &hand_old, npc, &mut sc.kr, &mut sc.ka);
                    let fnw = finny_plan(&self.finny, c, kn[c], &pos.board, &pos.hand, npc, &mut sc.kr2, &mut sc.ka2);
                    finny_pf(net, &sc.kr, &sc.ka);
                    finny_pf(net, &sc.kr2, &sc.ka2);
                    let ho = finny_finish(net, &self.finny, c, king_old[c], &ob, &hand_old, npc, fo, &sc.kr, &sc.ka);
                    let hn = finny_finish(net, &self.finny, c, kn[c], &pos.board, &pos.hand, npc, fnw, &sc.kr2, &sc.ka2);
                    apply(net, d, src.v[c].as_ptr(), ho, hn, &[], &[], sc.rem[c].s(), sc.add[c].s());
                });
            } else {
                let (kr, ka) = (&sc.pk[c], &sc.pa[c]);
                if mv == 2 && !(cfg!(feature = "pfgp") && crate::pf::pfgp()) {
                    let (fb, row, _) = ft_rows(net);
                    pf_tm(fb, row, row, &[kr.s(), ka.s()]);
                }
                self.stats[6] += (kr.n + ka.n) as u64;
                self.stats[7] += (sc.rem[c].n + sc.add[c].n) as u64;
                let [ho, hn] = [0, 1].map(|j| own_row16(net, sc.own[c][j]));
                prof!(1, apply(net, d, src.v[c].as_ptr(), ho, hn, kr.s(), ka.s(), sc.rem[c].s(), sc.add[c].s()));
            }
            #[cfg(feature = "w3072")]
            if net.psqt.is_some() {
                if reset[c] {
                    threat_full(net, pos, &mut sc.full);
                    psqt_compute_full_view(net, pos, c, &mut dst.psqt[c], &mut sc.kr, &sc.full[c]);
                } else {
                    let mut pv = src.psqt[c];
                    for (j, sg) in [(0, -1), (1, 1)] { if sc.own[c][j] != u32::MAX { psqt_add_row(net, &mut pv, sc.own[c][j] as usize, sg); } }
                    for &id in sc.pk[c].s() { psqt_add_row(net, &mut pv, id as usize, -1); }
                    for &id in sc.pa[c].s() { psqt_add_row(net, &mut pv, id as usize, 1); }
                    psqt_thr_rows::<false>(net, &mut pv, sc.rem[c].s());
                    psqt_thr_rows::<true>(net, &mut pv, sc.add[c].s());
                    dst.psqt[c] = pv;
                }
            }
        }
    }

    pub fn evaluate(&mut self, pos: &Position) -> Eval {
        let net = self.net;
        let e = self.ensure(pos) as *const AccEntry;
        let stack = prof!(5, if NGS { net.prog_bucket(pos) } else { net.gp.stack(pos) });
        let raw = prof!(6, unsafe {
            #[cfg(feature = "w3072")]
            if net.psqt.is_some() && !NGS && GPB_W == 0 {
                let pv = (((*e).psqt[pos.side][stack] as i64 - (*e).psqt[pos.side ^ 1][stack] as i64) / 2) as i32;
                propagate(net, stack, &(*e).v, pos.side) + pv
            } else {
                head(net, stack, &(*e).v, pos)
            }
            #[cfg(not(feature = "w3072"))]
            head(net, stack, &(*e).v, pos)
        });
        let mut score = net.gp.score(pos, stack, raw);
        if HAS_PLE && self.ple_max != 0 {
            debug_assert!(net.ple.is_some());
            score = unsafe { net.ple.as_ref().unwrap_unchecked() }.apply(self.ple_max, pos, &net.gp, unsafe { &(*e).v }, score);
        }
        Eval { stack, raw, score }
    }

    #[inline(never)]
    pub fn evaluate_st(&mut self, pos: &Position, stack: usize) -> Eval {
        let net = self.net;
        let stack = prof!(5, if NGS { net.prog_bucket(pos) } else { stack });
        let e = self.ensure(pos) as *const AccEntry;
        let raw = prof!(6, unsafe {
            #[cfg(feature = "w3072")]
            if net.psqt.is_some() && !NGS && GPB_W == 0 {
                let pv = (((*e).psqt[pos.side][stack] as i64 - (*e).psqt[pos.side ^ 1][stack] as i64) / 2) as i32;
                propagate(net, stack, &(*e).v, pos.side) + pv
            } else {
                head(net, stack, &(*e).v, pos)
            }
            #[cfg(not(feature = "w3072"))]
            head(net, stack, &(*e).v, pos)
        });
        let mut score = net.gp.score(pos, stack, raw);
        if HAS_PLE && self.ple_max != 0 {
            debug_assert!(net.ple.is_some());
            score = unsafe { net.ple.as_ref().unwrap_unchecked() }.apply(self.ple_max, pos, &net.gp, unsafe { &(*e).v }, score);
        }
        Eval { stack, raw, score }
    }

    pub fn acc_of(&mut self, pos: &Position) -> [[i16; HALF]; 2] { self.ensure(pos).v }
}

impl FastNet {
    #[inline]
    pub fn prog_bucket(&self, pos: &Position) -> usize {
        if V5 { v5b_bucket(&self.progf, pos, || progress_sum_fast(&self.prog, pos)) } else { progress_bucket(progress_sum(&self.prog, pos), self.stacks.len()) }
    }
}

