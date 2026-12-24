#![allow(static_mut_refs, clippy::missing_safety_doc, clippy::needless_range_loop, clippy::collapsible_if, clippy::too_many_arguments)]
use crate::zyf::pos::*;
use crate::zyf::probe::MlhEnt;
use std::sync::atomic::{AtomicI32, AtomicI64, Ordering::Relaxed};

pub const INF: i32 = 1 << 28;
pub const SH_MAX: i32 = 60000;
#[inline(always)] pub fn sh_dn(sh: i32) -> i32 { INF + 1 + sh.clamp(0, SH_MAX) }
#[inline(always)] pub fn dn_sh(dn: i32) -> i32 { if dn > INF { dn - INF - 1 } else { -1 } }

pub const TWK: usize = 12;
const TW_OVF: u8 = 255;
const STPROBE: usize = 16;
pub const PATH_CAP: usize = 4096;
pub static STOP: AtomicI32 = AtomicI32::new(0);
pub static HASH_MB: AtomicI64 = AtomicI64::new(0);

#[derive(Clone, Copy)]
#[repr(C)]
pub struct TtRec { pub pn: i32, pub dn: i32, pub gen: u32 }
#[derive(Clone, Copy)]
#[repr(C)]
pub struct SHand { ah: u64, dh: u64 }
pub struct SupTab { bk: *mut u64, gen: *mut u32, h: *mut SHand }
impl SupTab { const NEW: SupTab = SupTab { bk: std::ptr::null_mut(), gen: std::ptr::null_mut(), h: std::ptr::null_mut() }; }

#[derive(Clone, Copy)]
struct Sizes { tt: u32, st: u32, tw: u32 }
fn sizes() -> Sizes {
    static S: std::sync::OnceLock<Sizes> = std::sync::OnceLock::new();
    *S.get_or_init(|| {
        let ram = crate::zyf::phys_ram_bytes();
        let budget = match Some(HASH_MB.load(Relaxed)).filter(|&m| m > 0).or_else(|| std::env::var("ZYFAMATE_HASH_MB").ok().map(|v| atoll(&v))) {
            Some(mb) if mb > 0 => {
                let (b, cap) = (((mb as u64) << 20).max(16 << 20), ram / 2);
                if cap > 16 << 20 { b.min(cap) } else { b }
            }
            _ => (ram / 16).clamp(256 << 20, 8 << 30),
        };
        let fit = |budget: u64, entry: u64, lo: u32, hi: u32| { let mut b = lo; while b < hi && entry << (b + 1) <= budget { b += 1; } b };
        let s = Sizes { tt: fit(budget * 55 / 100, 20, 20, 30), st: fit(budget * 35 / 100, 64, 18, 28), tw: fit(budget * 10 / 100, 106, 16, 24) };
        eprintln!("info hash tt=2^{} st=2^{} tw=2^{} (budget={}MB)", s.tt, s.st, s.tw, budget >> 20);
        s
    })
}
fn atoll(s: &str) -> i64 {
    let t = s.trim_start();
    let n = t.char_indices().take_while(|&(i, c)| c.is_ascii_digit() || (i == 0 && (c == '-' || c == '+'))).count();
    t[..n].parse().unwrap_or(0)
}
pub fn table<T>(n: usize, what: &str) -> *mut T {
    let bytes = n * std::mem::size_of::<T>();
    let p = if bytes < 2 << 20 {
        unsafe { std::alloc::alloc_zeroed(std::alloc::Layout::from_size_align(bytes, 64).unwrap()) }
    } else {
        crate::zyf::big_alloc(bytes)
    };
    if p.is_null() {
        eprintln!("info string FATAL: Zyfamate could not allocate {what} ({} MB). Lower ZYFAMATE_HASH_MB.", bytes >> 20);
        std::process::exit(1);
    }
    p as *mut T
}
#[inline(always)]
pub fn prefetch<T>(p: *const T) {
    #[cfg(target_arch = "x86_64")]
    unsafe { core::arch::x86_64::_mm_prefetch::<{ core::arch::x86_64::_MM_HINT_T0 }>(p as *const i8) };
    #[cfg(target_arch = "aarch64")]
    unsafe { core::arch::asm!("prfm pldl1keep, [{0}]", in(reg) p, options(nostack, readonly, preserves_flags)) };
    #[cfg(not(any(target_arch = "x86_64", target_arch = "aarch64")))]
    let _ = p;
}

pub struct Causes { k: [std::mem::MaybeUninit<u64>; 64], n: usize, pub ovf: bool }
impl Causes {
    #[inline(always)] pub fn new() -> Causes { Causes { k: [std::mem::MaybeUninit::uninit(); 64], n: 0, ovf: false } }
    #[inline(always)] pub fn all(&self) -> &[u64] { unsafe { std::slice::from_raw_parts(self.k.as_ptr() as *const u64, self.n) } }
    #[inline]
    pub fn add(&mut self, a: u64) {
        if self.all().contains(&a) { return; }
        if self.n < 64 { self.k[self.n].write(a); self.n += 1; } else { self.ovf = true; }
    }
}

pub struct Ctx {
    pub gen: u32,
    pub tt_mask: usize,
    pub tt_key: *mut u64,
    pub tt_rec: *mut TtRec,
    pub attacker: i32,
    pub st_bits: u32,
    pub full: (usize, u32, usize),
    pub st_mask: usize,
    pub proof: SupTab,
    pub nomate: SupTab,
    pub limit: i64,
    pub probe_mv: i32,
    pub t0: f64,
    pub tlimit: f64,
    pub tw_mask: usize,
    pub tw_key: *mut u64,
    pub tw_cause: *mut [u64; TWK],
    pub tw_n: *mut u8,
    pub tw_used: *mut u8,
    pub tw_live: i64,
    pub m3_key: *mut u64,
    pub m3_gen: *mut u32,
    pub mlh: *mut MlhEnt,
    pub lm_key: *mut u64,
    pub lm_val: *mut u8,
    pub lm_used: *mut u8,
    pub lm_nodes: i64,
    pub lm_limit: i64,
    pub lm_honor_stop: bool,
    pub lm_deadline: f64,
    pub tes_deadline: f64,
    pub nodes: i64,
    pub stop_reason: i32,
    pub poll_mask: u32,
    pub path: [u64; PATH_CAP],
    pub pathlen: usize,
}
const fn null<T>() -> *mut T { std::ptr::null_mut() }
impl Ctx {
    pub fn tables(&mut self) { self.tt_init(); self.twin_init(); self.m3_init(); self.sup_init(); }
    pub fn window(&mut self, limit: i64) {
        self.tables();
        let bits = |per: i64, lo: u32, full: u32| -> u32 { let need = (limit.max(1) as u128 * per as u128).min(1 << 40); let b = 128 - (need - 1).leading_zeros(); b.clamp(lo.min(full), full) };
        let (tf, sf, wf) = (self.full.0.count_ones(), self.full.1, self.full.2.count_ones());
        self.tt_mask = (1usize << bits(16, 20, tf)) - 1;
        self.st_bits = bits(4, 18, sf);
        self.st_mask = (1usize << self.st_bits) - 1;
        self.tw_mask = (1usize << bits(1, 16, wf)) - 1;
        unsafe { std::ptr::write_bytes(self.tw_used, 0, self.tw_mask + 1) };
        self.tw_live = 0;
    }
    pub const NEW: Ctx = Ctx {
        gen: 0, tt_mask: 0, tt_key: null(), tt_rec: null(), attacker: 0, st_bits: 0, full: (0, 0, 0), st_mask: 0, proof: SupTab::NEW, nomate: SupTab::NEW, probe_mv: 0, limit: 0, t0: 0.0, tlimit: 0.0,
        tw_mask: 0, tw_key: null(), tw_cause: null(), tw_n: null(), tw_used: null(), tw_live: 0, m3_key: null(), m3_gen: null(), mlh: null(),
        lm_key: null(), lm_val: null(), lm_used: null(), lm_nodes: 0, lm_limit: 0, lm_honor_stop: true, lm_deadline: 0.0, tes_deadline: 0.0,
        nodes: 0, stop_reason: 0, poll_mask: 8191, path: [0; PATH_CAP], pathlen: 0,
    };

    pub fn tt_init(&mut self) {
        if self.tt_key.is_null() {
            let n = 1usize << sizes().tt;
            self.tt_mask = n - 1;
            self.full.0 = n - 1;
            self.tt_rec = table(n, "tt_rec");
            self.tt_key = table(n, "tt_key");
        }
    }
    #[inline(always)] fn key_at(&self, x: usize) -> u64 { unsafe { *self.tt_key.add(x) } }
    #[inline(always)] pub fn rec(&self, x: usize) -> &TtRec { unsafe { &*self.tt_rec.add(x) } }
    #[inline(always)]
    pub fn tt_prefetch(&self, k: u64) {
        let (k, m) = (k as usize, self.tt_mask);
        prefetch(self.tt_key.wrapping_add(k & m));
        prefetch(self.tt_key.wrapping_add(k.wrapping_add(7) & m));
        prefetch(self.tt_rec.wrapping_add(k & m));
        prefetch(self.tt_rec.wrapping_add(k.wrapping_add(5) & m));
        prefetch((self.tt_rec.wrapping_add(k.wrapping_add(7) & m) as *const u8).wrapping_add(11));
    }
    #[inline(always)]
    pub fn tt_find(&self, k: u64) -> Option<usize> {
        let i = k as usize & self.tt_mask;
        for j in 0..8 {
            let x = (i + j) & self.tt_mask;
            if self.key_at(x) == k && self.rec(x).gen == self.gen { return Some(x); }
        }
        None
    }
    #[inline(always)] pub fn tt_read(&self, k: u64) -> (i32, i32) { match self.tt_find(k) { Some(x) => { let r = self.rec(x); (r.pn, r.dn) } None => (1, 1) } }
    pub fn tt_store(&mut self, k: u64, pn: i32, dn: i32) {
        let i = k as usize & self.tt_mask;
        let (mut slot, mut fr) = (usize::MAX, usize::MAX);
        for j in 0..8 {
            let x = (i + j) & self.tt_mask;
            if self.rec(x).gen == self.gen {
                if self.key_at(x) == k { slot = x; break; }
            } else if fr == usize::MAX { fr = x; }
        }
        if slot == usize::MAX { slot = if fr != usize::MAX { fr } else { i }; }
        unsafe {
            *self.tt_key.add(slot) = k;
            *self.tt_rec.add(slot) = TtRec { pn, dn, gen: self.gen };
        }
    }

    pub fn sup_init(&mut self) {
        if self.proof.bk.is_null() {
            let b = sizes().st;
            self.st_bits = b;
            self.st_mask = (1 << b) - 1;
            self.full.1 = b;
            for t in [&mut self.nomate, &mut self.proof] {
                t.gen = table(1 << b, "sup gen");
                t.h = table(1 << b, "sup hands");
                t.bk = table(1 << b, "sup keys");
            }
        }
    }
    #[inline(always)] fn sup_idx(&self, bk: u64) -> usize { (bk.wrapping_mul(0x9E3779B97F4A7C15) >> (64 - self.st_bits)) as usize }
    #[inline(always)]
    pub fn sup_prefetch(&self, t: &SupTab, bk: u64) {
        let i0 = self.sup_idx(bk);
        prefetch(t.gen.wrapping_add(i0));
        prefetch(t.gen.wrapping_add((i0 + STPROBE - 1) & self.st_mask));
        prefetch(t.bk.wrapping_add(i0));
        prefetch(t.bk.wrapping_add((i0 + 8) & self.st_mask));
        prefetch(t.bk.wrapping_add((i0 + STPROBE - 1) & self.st_mask));
    }
    #[inline(always)]
    fn sup_masks(&self, t: &SupTab, i0: usize, bk: u64) -> (u32, u32) {
        let (mut g, mut k) = (0u32, 0u32);
        for j in 0..STPROBE {
            let x = (i0 + j) & self.st_mask;
            unsafe {
                if *t.gen.add(x) == self.gen {
                    g |= 1 << j;
                    if *t.bk.add(x) == bk { k |= 1 << j; }
                }
            }
        }
        (g, k)
    }
    #[inline]
    fn sup_probe(&self, t: &SupTab, bk: u64, f: impl Fn(&SHand) -> bool) -> bool {
        let i0 = self.sup_idx(bk);
        let (_, mut hit) = self.sup_masks(t, i0, bk);
        while hit != 0 {
            if f(unsafe { &*t.h.add((i0 + hit.trailing_zeros() as usize) & self.st_mask) }) { return true; }
            hit &= hit - 1;
        }
        false
    }
    pub fn sup_mate(&self, bk: u64, a: u64, d: u64) -> bool { self.sup_probe(&self.proof, bk, |e| subseteq(e.ah, a) && subseteq(d, e.dh)) }
    pub fn sup_nomate(&self, bk: u64, a: u64, d: u64) -> bool { self.sup_probe(&self.nomate, bk, |e| subseteq(a, e.ah) && subseteq(e.dh, d)) }
    pub fn sup_hand(&self, proof: bool, bk: u64, a: u64, d: u64) -> Option<u64> {
        let t = if proof { &self.proof } else { &self.nomate };
        let i0 = self.sup_idx(bk);
        let (_, mut hit) = self.sup_masks(t, i0, bk);
        while hit != 0 {
            let e = unsafe { *t.h.add((i0 + hit.trailing_zeros() as usize) & self.st_mask) };
            if covers(proof, &e, a, d) { return Some(e.ah); }
            hit &= hit - 1;
        }
        None
    }
    pub fn sup_rec(&self, proof: bool, bk: u64, ah: u64, dh: u64) {
        let t = if proof { &self.proof } else { &self.nomate };
        let i0 = self.sup_idx(bk);
        let (live, hit) = self.sup_masks(t, i0, bk);
        let fr = !live & 0xFFFF;
        let new = SHand { ah, dh };
        let mut s = None;
        let mut h = hit;
        while h != 0 {
            let x = (i0 + h.trailing_zeros() as usize) & self.st_mask;
            let e = unsafe { *t.h.add(x) };
            if covers(proof, &e, ah, dh) { return; }
            if s.is_none() && covers(proof, &new, e.ah, e.dh) { s = Some(x); }
            h &= h - 1;
        }
        let s = s.unwrap_or_else(|| (i0 + (if fr != 0 { fr.trailing_zeros() } else if hit != 0 { hit.trailing_zeros() } else { 0 }) as usize) & self.st_mask);
        unsafe {
            *t.h.add(s) = new;
            *t.gen.add(s) = self.gen;
            *t.bk.add(s) = bk;
        }
    }

    #[inline]
    pub fn on_path(&self, k: u64) -> bool { self.path[..self.pathlen].iter().fold(0u64, |f, &a| f | (a == k) as u64) != 0 }
    pub fn twin_init(&mut self) {
        if self.tw_key.is_null() {
            let n = 1usize << sizes().tw;
            self.tw_mask = n - 1;
            self.full.2 = n - 1;
            self.tw_cause = table(n, "tw_cause");
            self.tw_n = table(n, "tw_n");
            self.tw_used = table(n, "tw_used");
            self.tw_key = table(n, "tw_key");
        }
        unsafe { std::ptr::write_bytes(self.tw_used, 0, self.tw_mask + 1) };
        self.tw_live = 0;
    }
    #[inline]
    pub fn twin_find(&self, k: u64) -> Option<usize> {
        if self.tw_live == 0 { return None; }
        for j in 0..8 {
            let x = (k as usize + j) & self.tw_mask;
            unsafe {
                match *self.tw_used.add(x) { 0 => return None, 1 if *self.tw_key.add(x) == k => return Some(x), _ => {} }
            }
        }
        None
    }
    #[inline(always)] pub fn twin_prefetch(&self, k: u64) { if self.tw_live != 0 { prefetch(self.tw_used.wrapping_add(k as usize & self.tw_mask)); } }
    pub fn next_gen(&mut self) {
        self.gen = self.gen.wrapping_add(1);
        if self.gen != 0 { return; }
        self.gen = 1;
        unsafe {
            for x in 0..=self.full.0 { (*self.tt_rec.add(x)).gen = 0; }
            for t in [&self.proof, &self.nomate] { std::ptr::write_bytes(t.gen, 0, 1usize << self.full.1); }
        }
        self.m3_clear();
    }
    #[inline] pub fn twin_remove(&mut self, k: u64) { if let Some(x) = self.twin_find(k) { unsafe { *self.tw_used.add(x) = 2 }; self.tw_live -= 1; } }
    fn twin_put(&mut self, k: u64, causes: &[u64], n_tag: u8) {
        let i = k as usize & self.tw_mask;
        let mut slot = usize::MAX;
        unsafe {
            for j in 0..8 {
                let x = (i + j) & self.tw_mask;
                let u = *self.tw_used.add(x);
                if u == 1 && *self.tw_key.add(x) == k { slot = x; break; }
                if u != 1 && slot == usize::MAX { slot = x; }
                if u == 0 { break; }
            }
            if slot == usize::MAX { slot = i; }
            if *self.tw_used.add(slot) == 1 && *self.tw_key.add(slot) != k { let old = *self.tw_key.add(slot); self.tt_store(old, 1, 1); }
            if *self.tw_used.add(slot) != 1 { self.tw_live += 1; }
            *self.tw_used.add(slot) = 1;
            *self.tw_key.add(slot) = k;
            *self.tw_n.add(slot) = n_tag;
            (&mut (*self.tw_cause.add(slot)))[..causes.len()].copy_from_slice(causes);
        }
    }
    fn path_prefix_hash(&self, d: usize) -> u64 {
        self.path[..d].iter().enumerate().fold(0x9E3779B97F4A7C15, |h: u64, (i, &k)| (h ^ k).wrapping_mul(0x100000001B3).wrapping_add(i as u64))
    }
    #[inline(always)] fn twin_causes(&self, x: usize) -> (u8, &[u64; TWK]) { unsafe { (*self.tw_n.add(x), &*self.tw_cause.add(x)) } }
    fn twin_valid(&self, x: usize) -> bool {
        let (n, c) = self.twin_causes(x);
        if n == TW_OVF { return self.pathlen as u64 >= c[1] && self.path_prefix_hash(c[1] as usize) == c[0]; }
        n > 0 && c[..n as usize].iter().all(|&k| self.on_path(k))
    }
    #[inline]
    pub fn tt_read_ghi(&self, k: u64, rt: Option<&mut Causes>) -> (i32, i32) {
        let Some(x) = self.tt_find(k) else { return (1, 1) };
        if let Some(tw) = self.twin_find(k) {
            if !self.twin_valid(tw) { return (1, 1); }
            if let Some(rt) = rt {
                let (n, c) = self.twin_causes(tw);
                if n == TW_OVF { rt.ovf = true; } else { for &a in &c[..n as usize] { rt.add(a); } }
            }
            return (INF, 0);
        }
        let r = self.rec(x);
        (r.pn, r.dn)
    }
    pub fn finalize_ghi(&mut self, key: u64, pn: i32, dn: i32, rt: &Causes, out: &mut [u64; TWK]) -> i32 {
        if pn == 0 {
            self.tt_store(key, 0, dn.max(INF));
            self.twin_remove(key);
            return 0;
        }
        if dn == 0 {
            let (mut no, mut ovf) = (0usize, rt.ovf);
            for &k in rt.all() {
                if k != key && self.on_path(k) && !out[..no].contains(&k) {
                    if no < TWK { out[no] = k; no += 1; } else { ovf = true; }
                }
            }
            self.tt_store(key, INF, 0);
            if ovf {
                let d = self.pathlen.saturating_sub(1);
                self.twin_put(key, &[self.path_prefix_hash(d), d as u64], TW_OVF);
                return -1;
            }
            if no > 0 {
                self.twin_put(key, &out[..no], no as u8);
                return no as i32;
            }
            self.twin_remove(key);
            return 0;
        }
        self.tt_store(key, pn, dn);
        self.twin_remove(key);
        0
    }
}
#[inline(always)] pub fn hand_pack(p: &Pos, c: i32) -> u64 { let h = &p.hand[c as usize & 1]; (1..8).fold(0, |r, t| r | (h[t] as u8 as u64) << (8 * (t - 1))) }
#[inline(always)] fn covers(proof: bool, e: &SHand, a: u64, d: u64) -> bool {
    if proof { subseteq(e.ah, a) && subseteq(d, e.dh) } else { subseteq(a, e.ah) && subseteq(e.dh, d) }
}
#[inline(always)] pub fn subseteq(a: u64, b: u64) -> bool { const H: u64 = 0x8080808080808080; ((b | H).wrapping_sub(a)) & H == H }
pub fn now() -> f64 {
    static T: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
    T.get_or_init(std::time::Instant::now).elapsed().as_secs_f64()
}
