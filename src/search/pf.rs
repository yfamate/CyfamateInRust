use crate::simd::{_mm_prefetch, _MM_HINT_NTA, _MM_HINT_T0, _MM_HINT_T1, _MM_HINT_T2};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering::Relaxed};

#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hint {
    Off = 0,
    Nta = 1,
    T2 = 2,
    T1 = 3,
    T0 = 4,
}

impl Hint {
    #[inline(always)]
    pub const fn from_u8(v: u8) -> Hint {
        match v & 7 {
            0 => Hint::Off,
            1 => Hint::Nta,
            2 => Hint::T2,
            3 => Hint::T1,
            _ => Hint::T0,
        }
    }

    pub fn parse(s: &str) -> Option<Hint> {
        match s.trim().to_ascii_lowercase().as_str() {
            "off" | "0" | "none" => Some(Hint::Off),
            "nta" => Some(Hint::Nta),
            "t2" => Some(Hint::T2),
            "t1" => Some(Hint::T1),
            "t0" => Some(Hint::T0),
            _ => None,
        }
    }
}

const SH_TT: u32 = 0;
const SH_CORR: u32 = 3;
const SH_HIST: u32 = 6;
const SH_THR: u32 = 9;
const SH_FT: u32 = 12;

pub const F_SEARCH_LA: u64 = 1 << 16;
pub const F_QS_LA: u64 = 1 << 17;
pub const F_PLANEPF: u64 = 1 << 18;
pub const F_PLANEPF_EXACT: u64 = 1 << 19;
pub const F_BX2: u64 = 1 << 20;
pub const F_CCPF: u64 = 1 << 21;
pub const F_TT_ENTRY: u64 = 1 << 22;
pub const F_THR_STREAM: u64 = 1 << 23;
pub const F_PFGP: u64 = 1 << 27;
pub const F_NODUP_CORR: u64 = 1 << 28;
pub const F_FINNY_FLAT: u64 = 1 << 29;
pub const F_TS_PF_NEXT: u64 = 1 << 30;
pub const F_PFINT: u64 = 1 << 31;

pub const FLAG_SPECS: &[(&str, u64)] = &[
    ("la", F_SEARCH_LA),
    ("qsla", F_QS_LA),
    ("planepf", F_PLANEPF),
    ("pexact", F_PLANEPF_EXACT),
    ("bx2", F_BX2),
    ("ccpf", F_CCPF),
    ("ttent", F_TT_ENTRY),
    ("stream", F_THR_STREAM),
    ("pfgp", F_PFGP),
    ("nodup", F_NODUP_CORR),
    ("finflat", F_FINNY_FLAT),
    ("tspfn", F_TS_PF_NEXT),
    ("pfint", F_PFINT),
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Isa {
    Avx512,
    Avx2,
    Other,
}
pub const ISA: Isa = if cfg!(simd_native) {
    Isa::Avx512
} else if cfg!(simd_x2) {
    Isa::Avx2
} else {
    Isa::Other
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PfProfile {
    pub tt: Hint,
    pub corr: Hint,
    pub hist: Hint,
    pub thr: Hint,
    pub ft: Hint,
    pub flags: u64,
}

impl PfProfile {
    pub const fn legacy_default() -> PfProfile {
        PfProfile {
            tt: Hint::T0,
            corr: Hint::T0,
            hist: Hint::T0,
            thr: Hint::T0,
            ft: Hint::T0,
            flags: F_QS_LA | F_PLANEPF | F_BX2 | F_CCPF | F_TT_ENTRY | F_PFGP,
        }
    }

    pub const fn for_hw_with_isa(_hw: &HwInfo, net_thr_lp: bool, half: usize, isa: Isa, has_tpf21: bool) -> PfProfile {
        let mut p = Self::legacy_default();
        let avx2_only = matches!(isa, Isa::Avx2);
        let big = half == 2304 || half == 2048 || half == 1792;
        if half < 2304 && !big && matches!(isa, Isa::Other) {
            p.thr = Hint::Nta;
        }
        let avx512_set = matches!(isa, Isa::Avx512);
        if avx512_set {
            p.flags |= F_FINNY_FLAT | F_PFINT;
        }
        if !avx2_only && !avx512_set {
            p.ft = Hint::T1;
        }
        let avx2_stream = avx2_only && has_tpf21;
        if net_thr_lp || avx2_stream || (avx512_set && has_tpf21) {
            p.flags |= F_THR_STREAM;
        }
        if avx2_only {
            p.flags |= F_FINNY_FLAT;
        }
        if avx2_stream {
            p.flags |= F_TS_PF_NEXT;
        }
        if avx2_only {
            p.flags |= F_PFINT;
        }
        p
    }

    pub fn for_hw(hw: &HwInfo, net_thr_lp: bool, half: usize) -> PfProfile {
        Self::for_hw_with_isa(hw, net_thr_lp, half, ISA, cfg!(feature = "tpf21"))
    }

    #[inline(always)]
    pub const fn pack(self) -> u64 {
        ((self.tt as u64) << SH_TT)
            | ((self.corr as u64) << SH_CORR)
            | ((self.hist as u64) << SH_HIST)
            | ((self.thr as u64) << SH_THR)
            | ((self.ft as u64) << SH_FT)
            | (self.flags & !0xFFFF)
    }

    #[inline(always)]
    pub const fn unpack(v: u64) -> PfProfile {
        PfProfile {
            tt: Hint::from_u8((v >> SH_TT) as u8),
            corr: Hint::from_u8((v >> SH_CORR) as u8),
            hist: Hint::from_u8((v >> SH_HIST) as u8),
            thr: Hint::from_u8((v >> SH_THR) as u8),
            ft: Hint::from_u8((v >> SH_FT) as u8),
            flags: v & !0xFFFF,
        }
    }

    #[inline(always)]
    pub fn has(&self, f: u64) -> bool {
        (self.flags & f) != 0
    }

    #[inline(always)]
    pub fn set_flag(&mut self, f: u64, on: bool) {
        if on {
            self.flags |= f;
        } else {
            self.flags &= !f;
        }
    }

    pub fn parse_over(mut base: PfProfile, spec: &str) -> Result<PfProfile, String> {
        for tok in spec.split([',', ';', ' ', '\t']).map(str::trim).filter(|s| !s.is_empty()) {
            let (k, v) = tok.split_once('=').ok_or_else(|| format!("bad pf token '{tok}'"))?;
            let k = k.trim().to_ascii_lowercase();
            let v = v.trim();
            match k.as_str() {
                "tt" => base.tt = Hint::parse(v).ok_or_else(|| format!("bad hint '{v}' for tt"))?,
                "corr" => base.corr = Hint::parse(v).ok_or_else(|| format!("bad hint '{v}' for corr"))?,
                "hist" => base.hist = Hint::parse(v).ok_or_else(|| format!("bad hint '{v}' for hist"))?,
                "thr" => base.thr = Hint::parse(v).ok_or_else(|| format!("bad hint '{v}' for thr"))?,
                "ft" => base.ft = Hint::parse(v).ok_or_else(|| format!("bad hint '{v}' for ft"))?,
                _ => {
                    let Some(&(_, bit)) = FLAG_SPECS.iter().find(|&&(n, _)| n == k) else {
                        return Err(format!("unknown pf key '{k}'"));
                    };
                    let on = match v.to_ascii_lowercase().as_str() {
                        "1" | "true" | "on" | "yes" => true,
                        "0" | "false" | "off" | "no" => false,
                        _ => return Err(format!("bad bool '{v}' for {k}")),
                    };
                    base.set_flag(bit, on);
                }
            }
        }
        Ok(base)
    }

    pub fn parse(spec: &str) -> Result<PfProfile, String> {
        Self::parse_over(Self::legacy_default(), spec)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HwInfo {
    pub l1d_kb: usize,
    pub l2_kb: usize,
    pub l3_kb: usize,
    pub line_bytes: usize,
    pub logical_cpus: usize,
}

impl Default for HwInfo {
    fn default() -> Self {
        Self { l1d_kb: 0, l2_kb: 0, l3_kb: 0, line_bytes: 64, logical_cpus: 1 }
    }
}

#[inline(always)]
pub const fn clamp_line_step(line_bytes: usize) -> usize {
    if line_bytes >= 128 { 128 } else { 64 }
}

impl HwInfo {
    #[inline(always)]
    pub const fn line_step(&self) -> usize {
        clamp_line_step(self.line_bytes)
    }

    pub fn isa_tag() -> &'static str {
        if cfg!(simd_native) {
            "avx512"
        } else if cfg!(simd_x2) {
            "avx2"
        } else if cfg!(target_arch = "aarch64") {
            "neon"
        } else {
            "emu"
        }
    }

    pub fn signature(&self, lp: bool, half: usize, hash_mb: usize) -> String {
        let isa = Self::isa_tag();
        let net_tag = if cfg!(feature = "ferret_id") { "ferret" } else { "sirius" };
        let cl = self.line_step();
        format!(
            "{}-{}-{isa}-{net_tag}-l1d{}k-l2{}k-l3{}k-cl{cl}-c{}-h{half}-lp{}-hash{hash_mb}",
            std::env::consts::OS,
            std::env::consts::ARCH,
            self.l1d_kb,
            self.l2_kb,
            self.l3_kb,
            self.logical_cpus,
            lp as u8,
        )
    }

    pub fn tier_signature(&self, lp: bool, half: usize, hash_mb: usize) -> Option<String> {
        if self.l3_kb == 0 {
            return None;
        }
        let hash_kb = hash_mb.saturating_mul(1024);
        let tier = if hash_kb * 2 < self.l3_kb {
            "t0"
        } else if hash_kb <= self.l3_kb * 2 {
            "t1"
        } else if hash_kb <= self.l3_kb * 8 {
            "t2"
        } else {
            "t3"
        };
        let isa = Self::isa_tag();
        let net_tag = if cfg!(feature = "ferret_id") { "ferret" } else { "sirius" };
        let cl = self.line_step();
        Some(format!(
            "{}-{}-{isa}-{net_tag}-l1d{}k-l2{}k-l3{}k-cl{cl}-c{}-h{half}-lp{}-l3r{tier}",
            std::env::consts::OS,
            std::env::consts::ARCH,
            self.l1d_kb,
            self.l2_kb,
            self.l3_kb,
            self.logical_cpus,
            lp as u8,
        ))
    }
}

pub fn detect_hw() -> HwInfo {
    let logical_cpus = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(1);
    #[cfg(windows)]
    {
        let (l1d_kb, l2_kb, l3_kb, line_bytes) = detect_hw_windows();
        HwInfo { l1d_kb, l2_kb, l3_kb, line_bytes, logical_cpus }
    }
    #[cfg(target_os = "linux")]
    {
        let (l1d_kb, l2_kb, l3_kb, line_bytes) = detect_hw_linux();
        HwInfo { l1d_kb, l2_kb, l3_kb, line_bytes, logical_cpus }
    }
    #[cfg(target_os = "macos")]
    {
        let (l1d_kb, l2_kb, l3_kb, line_bytes) = detect_hw_macos();
        HwInfo { l1d_kb, l2_kb, l3_kb, line_bytes, logical_cpus }
    }
    #[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
    {
        HwInfo { l1d_kb: 0, l2_kb: 0, l3_kb: 0, line_bytes: 64, logical_cpus }
    }
}

#[cfg(windows)]
fn detect_hw_windows() -> (usize, usize, usize, usize) {
    const RELATION_CACHE: u32 = 2;
    #[link(name = "kernel32")]
    extern "system" {
        fn GetLogicalProcessorInformationEx(rel: u32, buf: *mut u8, len: *mut u32) -> i32;
    }
    let mut len: u32 = 0;
    unsafe {
        GetLogicalProcessorInformationEx(RELATION_CACHE, std::ptr::null_mut(), &mut len);
    }
    if len == 0 || len > 16 * 1024 * 1024 {
        return (0, 0, 0, 64);
    }
    let mut buf = vec![0u8; len as usize];
    let ok = unsafe { GetLogicalProcessorInformationEx(RELATION_CACHE, buf.as_mut_ptr(), &mut len) };
    if ok == 0 {
        return (0, 0, 0, 64);
    }
    let (mut l1d, mut l2, mut l3, mut line) = (0usize, 0usize, 0usize, 0usize);
    let mut off = 0usize;
    let total = (len as usize).min(buf.len());
    while off + 24 <= total {
        let rel = u32::from_ne_bytes(buf[off..off + 4].try_into().unwrap());
        let sz = u32::from_ne_bytes(buf[off + 4..off + 8].try_into().unwrap()) as usize;
        if sz < 24 || off + sz > total {
            break;
        }
        if rel == RELATION_CACHE {
            let level = buf[off + 8];
            let line_sz = u16::from_ne_bytes(buf[off + 10..off + 12].try_into().unwrap()) as usize;
            let cache_bytes = u32::from_ne_bytes(buf[off + 12..off + 16].try_into().unwrap()) as usize;
            let ctype = u32::from_ne_bytes(buf[off + 16..off + 20].try_into().unwrap());
            let kb = cache_bytes / 1024;
            if line_sz > 0 {
                line = line.max(line_sz);
            }
            match (level, ctype) {
                (1, 0) | (1, 2) => l1d = l1d.max(kb),
                (2, _) => l2 = l2.max(kb),
                (3, _) => l3 = l3.max(kb),
                _ => {}
            }
        }
        off += sz;
    }
    (l1d, l2, l3, clamp_line_step(line))
}

#[cfg(target_os = "linux")]
fn detect_hw_linux() -> (usize, usize, usize, usize) {
    fn parse_kb(s: &str) -> usize {
        let t = s.trim();
        if let Some(m) = t.strip_suffix('M') {
            m.parse::<usize>().unwrap_or(0) * 1024
        } else if let Some(k) = t.strip_suffix('K') {
            k.parse::<usize>().unwrap_or(0)
        } else {
            t.parse::<usize>().unwrap_or(0) / 1024
        }
    }
    extern "C" {
        fn sched_getcpu() -> i32;
    }
    let cpu_id = unsafe { sched_getcpu() };
    let cpu_dir = if cpu_id >= 0 {
        let p = format!("/sys/devices/system/cpu/cpu{cpu_id}/cache");
        if std::path::Path::new(&p).is_dir() { p } else { "/sys/devices/system/cpu/cpu0/cache".to_string() }
    } else {
        "/sys/devices/system/cpu/cpu0/cache".to_string()
    };
    let (mut l1d, mut l2, mut l3, mut line) = (0usize, 0usize, 0usize, 0usize);
    for idx in 0..16 {
        let base = format!("{cpu_dir}/index{idx}");
        let Ok(lvl) = std::fs::read_to_string(format!("{base}/level")) else { continue };
        let Ok(ty) = std::fs::read_to_string(format!("{base}/type")) else { continue };
        let Ok(sz) = std::fs::read_to_string(format!("{base}/size")) else { continue };
        let kb = parse_kb(&sz);
        if let Ok(cl) = std::fs::read_to_string(format!("{base}/coherency_line_size")) {
            line = line.max(cl.trim().parse::<usize>().unwrap_or(0));
        }
        match (lvl.trim(), ty.trim()) {
            ("1", "Data") | ("1", "Unified") => l1d = l1d.max(kb),
            ("2", _) => l2 = l2.max(kb),
            ("3", _) => l3 = l3.max(kb),
            _ => {}
        }
    }
    (l1d, l2, l3, clamp_line_step(line))
}

#[cfg(target_os = "macos")]
fn detect_hw_macos() -> (usize, usize, usize, usize) {
    use std::ffi::{c_char, c_void, CString};
    extern "C" {
        fn sysctlbyname(name: *const c_char, oldp: *mut c_void, oldlenp: *mut usize, newp: *const c_void, newlen: usize) -> i32;
    }
    let q = |key: &str| -> usize {
        let Ok(c) = CString::new(key) else { return 0 };
        let mut val: u64 = 0;
        let mut len = std::mem::size_of::<u64>();
        let rc = unsafe { sysctlbyname(c.as_ptr(), (&mut val as *mut u64).cast(), &mut len, std::ptr::null(), 0) };
        if rc == 0 { val as usize } else { 0 }
    };
    let l1d = q("hw.l1dcachesize").max(q("hw.perflevel0.l1dcachesize")) / 1024;
    let l2 = q("hw.l2cachesize").max(q("hw.perflevel0.l2cachesize")) / 1024;
    let l3 = q("hw.l3cachesize").max(q("hw.perflevel0.l3cachesize")) / 1024;
    let line = q("hw.cachelinesize");
    (l1d, l2, l3, clamp_line_step(line))
}

pub fn load_cache_entry(path: &str, sig: &str) -> Option<PfProfile> {
    let text = std::fs::read_to_string(path).ok()?;
    let mut found = None;
    for ln in text.lines() {
        let ln = ln.trim();
        if ln.is_empty() || ln.starts_with('#') {
            continue;
        }
        let Some((k, spec)) = ln.split_once('\t') else { continue };
        if k.trim() == sig {
            if let Ok(p) = PfProfile::parse(spec) {
                found = Some(p);
            }
        }
    }
    found
}

static PF_PACK: AtomicU64 = AtomicU64::new(PfProfile::legacy_default().pack());
static PF_LINE: AtomicUsize = AtomicUsize::new(64);
static EXPLICIT_SET: AtomicBool = AtomicBool::new(false);

#[inline(always)]
pub fn get() -> PfProfile {
    PfProfile::unpack(PF_PACK.load(Relaxed))
}

#[inline(always)]
pub fn line_step() -> usize {
    PF_LINE.load(Relaxed)
}

#[inline(always)]
pub fn set_auto(p: PfProfile) {
    PF_PACK.store(p.pack(), Relaxed);
}

pub fn init(net_thr_lp: bool, half: usize, hash_mb: usize) -> PfProfile {
    let hw = detect_hw();
    PF_LINE.store(hw.line_step(), Relaxed);
    if EXPLICIT_SET.load(Relaxed) {
        return get();
    }
    let mut p = PfProfile::for_hw(&hw, net_thr_lp, half);
    if !cfg!(feature = "tournament") {
        let sig = hw.signature(net_thr_lp, half, hash_mb);
        if let Ok(cache) = std::env::var("CYF_PF_CACHE") {
            if !cache.is_empty() {
                if let Some(cp) = load_cache_entry(&cache, &sig).or_else(|| {
                    hw.tier_signature(net_thr_lp, half, hash_mb).and_then(|ts| load_cache_entry(&cache, &ts))
                }) {
                    p = cp;
                }
            }
        }
        if let Ok(spec) = std::env::var("CYF_PF_PROFILE") {
            if !spec.is_empty() {
                match PfProfile::parse_over(p, &spec) {
                    Ok(ov) => p = ov,
                    Err(e) => eprintln!("info string Warning: CYF_PF_PROFILE ignored: {e}"),
                }
            }
        }
    }
    set_auto(p);
    p
}

#[inline(always)]
pub fn emit_c<const H: i32, T>(p: *const T) {
    #[cfg(any(target_arch = "x86_64", target_arch = "aarch64"))]
    #[allow(unused_unsafe)]
    unsafe {
        _mm_prefetch::<H>(p as *const i8);
    }
    #[cfg(not(any(target_arch = "x86_64", target_arch = "aarch64")))]
    let _ = p;
}

#[cfg(any(target_arch = "x86_64", target_arch = "aarch64"))]
#[cold]
#[inline(never)]
unsafe fn emit_slow(hint: Hint, p: *const i8) {
    match hint {
        Hint::Off => {}
        Hint::Nta => _mm_prefetch::<_MM_HINT_NTA>(p),
        Hint::T2 => _mm_prefetch::<_MM_HINT_T2>(p),
        Hint::T1 => _mm_prefetch::<_MM_HINT_T1>(p),
        Hint::T0 => _mm_prefetch::<_MM_HINT_T0>(p),
    }
}

#[inline(always)]
pub fn emit<T>(hint: Hint, p: *const T) {
    #[cfg(any(target_arch = "x86_64", target_arch = "aarch64"))]
    #[allow(unused_unsafe)]
    unsafe {
        if hint == Hint::T0 {
            _mm_prefetch::<_MM_HINT_T0>(p as *const i8);
        } else if hint != Hint::Off {
            emit_slow(hint, p as *const i8);
        }
    }
    #[cfg(not(any(target_arch = "x86_64", target_arch = "aarch64")))]
    let _ = (hint, p);
}

#[inline(always)]
pub unsafe fn emit_range(hint: Hint, step: usize, base: *const i8, start: usize, end: usize) {
    if start >= end {
        return;
    }
    if hint == Hint::T0 && step == 64 {
        let mut o = start;
        while o < end {
            emit_c::<_MM_HINT_T0, i8>(base.add(o));
            o += 64;
        }
        return;
    }
    emit_range_slow(hint, step, base, start, end);
}

#[cold]
#[inline(never)]
unsafe fn emit_range_slow(hint: Hint, step: usize, base: *const i8, start: usize, end: usize) {
    let s = if step >= 128 { 128 } else { 64 };
    macro_rules! go {
        ($h:expr) => {{
            let mut o = start;
            while o < end {
                emit_c::<$h, i8>(base.add(o));
                o += s;
            }
        }};
    }
    match hint {
        Hint::Off => {}
        Hint::Nta => go!(_MM_HINT_NTA),
        Hint::T2 => go!(_MM_HINT_T2),
        Hint::T1 => go!(_MM_HINT_T1),
        Hint::T0 => go!(_MM_HINT_T0),
    }
}

#[inline(always)]
pub unsafe fn emit_tile(hint: Hint, step: usize, p: *const i8, bytes: usize) {
    if hint == Hint::T0 && step == 64 {
        if bytes == 192 {
            emit_c::<_MM_HINT_T0, i8>(p);
            emit_c::<_MM_HINT_T0, i8>(p.add(64));
            emit_c::<_MM_HINT_T0, i8>(p.add(128));
            return;
        }
        let mut o = 0;
        while o < bytes {
            emit_c::<_MM_HINT_T0, i8>(p.add(o));
            o += 64;
        }
        return;
    }
    emit_range_slow(hint, step, p, 0, bytes);
}

#[inline(always)]
fn raw_hint(shift: u32) -> Hint {
    Hint::from_u8((PF_PACK.load(Relaxed) >> shift) as u8)
}

#[inline(always)]
fn raw_flag(bit: u64) -> bool {
    (PF_PACK.load(Relaxed) & bit) != 0
}

#[inline(always)]
pub fn tt<T>(p: *const T) { emit(raw_hint(SH_TT), p); }
#[inline(always)]
pub fn hist<T>(p: *const T) { emit(raw_hint(SH_HIST), p); }

#[inline(always)]
pub fn pfgp() -> bool { raw_flag(F_PFGP) }
#[inline(always)]
pub fn finny_flat() -> bool { raw_flag(F_FINNY_FLAT) }

