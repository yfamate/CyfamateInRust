#![allow(static_mut_refs, clippy::missing_safety_doc, clippy::needless_range_loop, clippy::collapsible_if, clippy::too_many_arguments)]
use crate::zyf::pos::*;
use crate::zyf::probe::MlhEnt;
use std::sync::atomic::{AtomicI32, AtomicI64, Ordering::Relaxed};

pub const INF: i32 = 1 << 28;
pub const SH_MAX: i32 = 60000;
pub const NO_REP: u16 = u16::MAX;
#[inline(always)] pub fn sh_dn(sh: i32) -> i32 { INF + 1 + sh.clamp(0, SH_MAX) }

pub const PATH_CAP: usize = 4096;
pub static STOP: AtomicI32 = AtomicI32::new(0);
pub static HASH_MB: AtomicI64 = AtomicI64::new(0);

pub const K_OPEN: u64 = 0;
pub const K_WIN: u64 = 1;
pub const K_LOSS: u64 = 2;
pub const K_COND: u64 = 3;

const TT_GEN_SHIFT: u32 = 2;
const TT_GEN_MASK: u32 = 0xFFF;
const TT_INIT_BITS: u32 = 14;
const TT_TAG_MASK: u64 = !0x3FFFu64;
const ANCHOR_MASK: u32 = (1u32 << 23) - 1;
pub const PLIES_NONE: u16 = 0xFFFF;

#[repr(C, align(64))]
pub struct TtBucket {
    pub tags: [u64; 4],
    pub data: [u64; 4],
}

impl TtBucket {
    #[inline(always)]
    pub unsafe fn matches(&self, want: u64) -> u32 {
        #[cfg(target_feature = "avx2")]
        {
            use core::arch::x86_64::*;
            let t = _mm256_load_si256(self.tags.as_ptr() as *const __m256i);
            let hi = _mm256_and_si256(t, _mm256_set1_epi64x(!3i64));
            let eq = _mm256_cmpeq_epi64(hi, _mm256_set1_epi64x(want as i64));
            _mm256_movemask_pd(_mm256_castsi256_pd(eq)) as u32
        }
        #[cfg(not(target_feature = "avx2"))]
        {
            let mut m = 0u32;
            for s in 0..4 {
                if (*self.tags.get_unchecked(s) & !3) == want { m |= 1u32 << s; }
            }
            m
        }
    }
}

#[inline(always)]
pub fn encode_pn(n: i32) -> u32 {
    let n = n.clamp(1, INF - 1) as u32;
    if n < 8192 { return n; }
    let mut e = (32 - n.leading_zeros()) - 14;
    let sh = 5 + e;
    let mut m = (n + (1u32 << sh) - 1) >> sh;
    if m >= 512 { e += 1; m = 256; }
    8192 | (e << 8) | (m & 0xFF)
}
#[inline(always)]
pub fn decode_pn(c: u32) -> i32 {
    if c < 8192 { return c as i32; }
    let e = (c - 8192) >> 8;
    let m = 256 + (c & 0xFF);
    ((m as u64) << (5 + e)).min((INF - 1) as u64) as i32
}

pub const PH_SHIFT: [u32; 8] = [0, 0, 6, 10, 14, 18, 22, 25];
pub const PH_MASK: [u32; 8] = [0, 0x1F, 0x7, 0x7, 0x7, 0x7, 0x3, 0x3];
pub const PH_STD_MAX: [i32; 8] = [0, 18, 4, 4, 4, 4, 2, 2];
pub const PH_GUARD: u32 = (1 << 5) | (1 << 9) | (1 << 13) | (1 << 17) | (1 << 21) | (1 << 24) | (1 << 27);
pub const PH_VAL_MASK: u32 = 0x0FFF_FFFF;

#[inline(always)]
pub fn hand_pack32(p: &Pos, c: i32) -> u32 {
    let h = &p.hand[c as usize & 1];
    (h[1] as u32) | ((h[2] as u32) << 6) | ((h[3] as u32) << 10) | ((h[4] as u32) << 14)
        | ((h[5] as u32) << 18) | ((h[6] as u32) << 22) | ((h[7] as u32) << 25)
}
#[inline]
pub fn hand_hash28(p: &Pos, c: i32) -> u32 {
    let h = &p.hand[c as usize & 1];
    let mut x = 0x9E37_79B9_7F4A_7C15u64;
    for t in 1..8usize {
        x = (x ^ (h[t] as u64).wrapping_add(t as u64 * 131)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    }
    ((x ^ (x >> 32)) as u32) & PH_VAL_MASK
}
#[inline(always)]
pub fn compact_hand(h: u32) -> u32 {
    let p = h & 0x1F;
    let l = (h >> 6) & 7;
    let n = (h >> 10) & 7;
    let s = (h >> 14) & 7;
    let g = (h >> 18) & 7;
    let b = (h >> 22) & 3;
    let r = (h >> 25) & 3;
    (((((r * 3 + b) * 5 + g) * 5 + s) * 5 + n) * 5 + l) * 19 + p
}
#[inline(always)]
pub fn uncompact_hand(mut v: u32) -> u32 {
    let p = v % 19; v /= 19;
    let l = v % 5; v /= 5;
    let n = v % 5; v /= 5;
    let s = v % 5; v /= 5;
    let g = v % 5; v /= 5;
    let b = v % 3; let r = v / 3;
    p | (l << 6) | (n << 10) | (s << 14) | (g << 18) | (b << 22) | (r << 25)
}

#[inline(always)]
pub fn ph_le(a: u32, b: u32) -> bool { ((b | PH_GUARD).wrapping_sub(a)) & PH_GUARD == PH_GUARD }

#[inline(always)]
pub fn ph_max(a: u32, b: u32) -> u32 {
    const LARGE: u32 = 1 << 5;
    const SMALL: u32 = (1 << 24) | (1 << 27);
    const MEDIUM: u32 = PH_GUARD ^ LARGE ^ SMALL;
    let borrow = (!(a | PH_GUARD).wrapping_sub(b)) & PH_GUARD;
    let mask = borrow.wrapping_sub(((borrow & LARGE) >> 5) | ((borrow & MEDIUM) >> 3) | ((borrow & SMALL) >> 2));
    a ^ ((a ^ b) & mask)
}
#[inline(always)]
pub fn ph_min(a: u32, b: u32) -> u32 { a ^ b ^ ph_max(a, b) }

#[inline(always)]
pub fn ph_keep_where_zero(a: u32, d: u32) -> u32 {
    let mut r = 0u32;
    for t in 1..8usize {
        let sh = PH_SHIFT[t];
        let m = PH_MASK[t];
        if (d >> sh) & m == 0 { r |= ((a >> sh) & m) << sh; }
    }
    r
}
#[inline(always)]
pub fn ph_zero_where_zero(h: u32, a: u32) -> u32 {
    let mut r = 0u32;
    for t in 1..8usize {
        let sh = PH_SHIFT[t];
        let m = PH_MASK[t];
        if (a >> sh) & m != 0 { r |= ((h >> sh) & m) << sh; }
    }
    r
}
#[inline(always)]
pub fn ph_fill_owned(a: u32, d: u32) -> u32 {
    let mut r = a;
    for t in 1..8usize {
        let sh = PH_SHIFT[t];
        let m = PH_MASK[t];
        if (a >> sh) & m != 0 { r += ((d >> sh) & m) << sh; }
    }
    r
}
pub fn sup_fits(p: &Pos) -> bool {
    let mut tot = [0i32; 8];
    for s in 0..81usize {
        let pc = p.b[s] as i32;
        if pc != 0 {
            let bt = DEMO[ptype(pc) as usize];
            if bt < 8 { tot[bt as usize] += 1; }
        }
    }
    for t in 1..8usize {
        if tot[t] + p.hand[0][t] as i32 + p.hand[1][t] as i32 > PH_STD_MAX[t] { return false; }
    }
    true
}

fn full_tt_bits() -> u32 {
    static S: std::sync::OnceLock<u32> = std::sync::OnceLock::new();
    *S.get_or_init(|| {
        let ram = crate::zyf::phys_ram_bytes();
        let budget = match Some(HASH_MB.load(Relaxed)).filter(|&m| m > 0).or_else(|| std::env::var("ZYFAMATE_HASH_MB").ok().map(|v| atoll(&v))) {
            Some(mb) if mb > 0 => {
                let (b, cap) = (((mb as u64) << 20).max(16 << 20), ram / 2);
                if cap > 16 << 20 { b.min(cap) } else { b }
            }
            _ => (ram / 16).clamp(256 << 20, 8 << 30),
        };
        let mut b = TT_INIT_BITS;
        while b < 27 && (64u64 << (b + 1)) <= budget { b += 1; }
        eprintln!("info hash unified_tt=2^{}x4 (budget={}MB)", b, budget >> 20);
        b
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

#[derive(Clone, Copy)]
pub struct TtProbe {
    pub pn: i32,
    pub dn: i32,
    pub hand: u32,
    pub best_mv: u16,
    pub plies: u16,
    pub lo: u16,
    pub hi: u16,
    pub hit: bool,
    pub has_hand: bool,
}
impl TtProbe {
    pub const MISS: TtProbe = TtProbe { pn: 1, dn: 1, hand: 0, best_mv: 0, plies: PLIES_NONE, lo: NO_REP, hi: 0, hit: false, has_hand: false };
}

#[derive(Clone, Copy)]
pub struct PathNode {
    pub bkey: u64,
    pub hand: u32,
    pub id: u32,
    pub prev: i32,
}
impl PathNode {
    pub const EMPTY: PathNode = PathNode { bkey: 0, hand: 0, id: 0, prev: 0 };
}

#[derive(Clone, Copy)]
pub struct Child {
    pub bkey: u64,
    pub mv: i32,
    pub pn: i32,
    pub dn: i32,
    pub hand: u32,
    pub next: u16,
    pub lo: u16,
    pub hi: u16,
    pub pl_fl: u16,
}
const _: () = assert!(std::mem::size_of::<Child>() == 32);
pub const CHILD_NONE: u16 = u16::MAX;
pub const CHILD_PL_NONE: u16 = 0x0FFF;
pub const CF_WAIT: u16 = 1 << 12;
pub const CF_SEEN: u16 = 1 << 13;
pub const CF_HAND: u16 = 1 << 14;
pub const CF_UNSUP: u16 = 1 << 15;
#[inline(always)] pub const fn c_plies(pl_fl: u16) -> u16 { pl_fl & 0x0FFF }
#[inline(always)] pub const fn c_set_plies(pl_fl: u16, pl: u16) -> u16 {
    let p = if pl >= CHILD_PL_NONE { CHILD_PL_NONE } else { pl };
    (pl_fl & 0xF000) | p
}

#[repr(C)]
pub struct Ctx {
    pub nodes: i64,
    pub limit: i64,
    pub poll_mask: u32,
    pub gen: u32,
    pub tt_bmask: usize,
    pub tt_full_mask: usize,
    pub tt_max_mask: usize,
    pub tt_used: usize,
    pub tt_grow_thresh: usize,
    pub tt: *mut TtBucket,
    pub mv_buf: *mut Moves,
    pub mlh: *mut MlhEnt,
    pub attacker: i32,
    pub sup_ok: bool,
    pub pathlen: usize,
    pub path_next_id: u32,
    pub probe_mv: i32,
    pub probe_hand: u32,
    pub ret_hand: u32,
    pub ret_hand_ok: bool,
    pub ret_pn: i32,
    pub ret_dn: i32,
    pub ret_lo: u16,
    pub ret_hi: u16,
    pub ret_plies: u16,
    pub ret_best: u16,
    pub t0: f64,
    pub tlimit: f64,
    pub stop_reason: i32,
    pub child_pool: Vec<Child>,
    pub pat_hints: *mut u64,
    pub pat_dirty: bool,
    pub tt_open_dirty: bool,
    pub lm_key: *mut u64,
    pub lm_val: *mut u16,
    pub lm_used: *mut u8,
    pub lm_nodes: i64,
    pub lm_limit: i64,
    pub lm_honor_stop: bool,
    pub lm_deadline: f64,
    pub tes_deadline: f64,
    pub path_top: [i16; 2048],
    pub pat_moves: [u16; PATH_CAP],
    pub path: [PathNode; PATH_CAP],
}
const fn null<T>() -> *mut T { std::ptr::null_mut() }
impl Ctx {
    pub const NEW: Ctx = Ctx {
        gen: 0, tt_bmask: 0, tt_full_mask: 0, tt_max_mask: 0, tt_used: 0, tt_grow_thresh: 0, tt: null(),
        attacker: 0, sup_ok: true, limit: 0,
        probe_mv: 0, probe_hand: 0,
        ret_hand: 0, ret_hand_ok: false, ret_pn: 1, ret_dn: 1, ret_lo: NO_REP, ret_hi: 0, ret_plies: PLIES_NONE, ret_best: 0,
        t0: 0.0, tlimit: 0.0,
        child_pool: Vec::new(), mv_buf: null(), mlh: null(),
        lm_key: null(), lm_val: null(), lm_used: null(), lm_nodes: 0, lm_limit: 0, lm_honor_stop: true, lm_deadline: 0.0, tes_deadline: 0.0,
        nodes: 0, stop_reason: 0, poll_mask: 8191,
        path: [PathNode::EMPTY; PATH_CAP], path_top: [0; 2048], pathlen: 0, path_next_id: 1,
        pat_hints: null(), pat_dirty: false, tt_open_dirty: false, pat_moves: [0; PATH_CAP],
    };

    pub fn tables(&mut self) {
        if self.tt.is_null() {
            let nb = 1usize << full_tt_bits();
            self.tt_full_mask = nb - 1;
            self.tt_bmask = (1usize << TT_INIT_BITS) - 1;
            self.tt_max_mask = self.tt_bmask;
            self.tt = table(nb, "tt");
        }
        self.m3_init();
        if self.pat_hints.is_null() { self.pat_hints = table(1 << 16, "pat_hints"); }
        if self.child_pool.capacity() == 0 { self.child_pool.reserve(65536); }
        if self.mv_buf.is_null() { self.mv_buf = Box::into_raw(Box::new(Moves::new())); }
    }

    pub fn reset_solve_tt(&mut self) {
        self.tables();
        self.gen += 1;
        if self.gen > TT_GEN_MASK {
            self.gen = 1;
            unsafe { std::ptr::write_bytes(self.tt, 0, self.tt_max_mask + 1); }
            self.tt_max_mask = (1usize << TT_INIT_BITS) - 1;
            self.m3_clear();
        }
        self.tt_bmask = ((1usize << TT_INIT_BITS) - 1).min(self.tt_full_mask);
        self.tt_used = 0;
        self.tt_open_dirty = false;
        self.tt_grow_thresh = (self.tt_bmask + 1) * 5 / 2;
        if self.pat_dirty {
            unsafe { std::ptr::write_bytes(self.pat_hints, 0, 1 << 16); }
            self.pat_dirty = false;
        }
    }

    #[inline(always)]
    pub fn tt_prefetch(&self, bk: u64) {
        prefetch(self.tt.wrapping_add(bk as usize & self.tt_bmask));
    }

    #[inline(always)]
    fn tt_want(&self, bk: u64) -> u64 { (bk & TT_TAG_MASK) | ((self.gen as u64) << TT_GEN_SHIFT) }

    #[cold]
    pub unsafe fn tt_grow(&mut self) {
        let n = self.tt_bmask + 1;
        if n > self.tt_full_mask { return; }
        let g = self.gen as u64;
        let mut live = 0usize;
        for i in 0..n {
            let src = &mut *self.tt.add(i);
            let dst = &mut *self.tt.add(i + n);
            let (mut lo, mut hi) = (0usize, 0usize);
            let tags = src.tags;
            let data = src.data;
            for s in 0..4 {
                let tag = tags[s];
                if ((tag >> TT_GEN_SHIFT) & TT_GEN_MASK as u64) != g { continue; }
                live += 1;
                if (tag & (n as u64)) != 0 {
                    dst.tags[hi] = tag;
                    dst.data[hi] = data[s];
                    hi += 1;
                } else {
                    src.tags[lo] = tag;
                    src.data[lo] = data[s];
                    lo += 1;
                }
            }
            while lo < 4 { src.tags[lo] = 0; lo += 1; }
            while hi < 4 { dst.tags[hi] = 0; hi += 1; }
        }
        self.tt_bmask = (n << 1) - 1;
        if self.tt_bmask > self.tt_max_mask { self.tt_max_mask = self.tt_bmask; }
        self.tt_used = live;
        self.tt_grow_thresh = (self.tt_bmask + 1) * 5 / 2;
    }

    #[cold]
    pub unsafe fn clear_cond_slots(&mut self) {
        let g = self.gen as u64;
        let n = self.tt_bmask + 1;
        for i in 0..n {
            let b = &mut *self.tt.add(i);
            for s in 0..4 {
                let tag = b.tags[s];
                if (tag & 3) == K_COND && ((tag >> TT_GEN_SHIFT) & TT_GEN_MASK as u64) == g {
                    b.tags[s] = 0;
                    self.tt_used = self.tt_used.saturating_sub(1);
                }
            }
        }
    }

    #[cold]
    pub unsafe fn clear_open_cond(&mut self) {
        if !self.tt_open_dirty { return; }
        self.tt_open_dirty = false;
        let g = self.gen as u64;
        let n = self.tt_bmask + 1;
        let mut live = 0usize;
        #[cfg(target_feature = "avx2")]
        let (gen_mask, g_vec) = {
            use core::arch::x86_64::*;
            (
                _mm256_set1_epi64x(((TT_GEN_MASK as u64) << TT_GEN_SHIFT) as i64),
                _mm256_set1_epi64x((g << TT_GEN_SHIFT) as i64),
            )
        };
        for i in 0..n {
            let b = &mut *self.tt.add(i);
            #[cfg(target_feature = "avx2")]
            {
                use core::arch::x86_64::*;
                let t = _mm256_load_si256(b.tags.as_ptr() as *const __m256i);
                let is_g = _mm256_cmpeq_epi64(_mm256_and_si256(t, gen_mask), g_vec);
                if _mm256_testz_si256(is_g, is_g) == 1 { continue; }
            }
            for s in 0..4 {
                let tag = b.tags[s];
                if ((tag >> TT_GEN_SHIFT) & TT_GEN_MASK as u64) != g { continue; }
                let k = tag & 3;
                if k == K_OPEN || k == K_COND {
                    b.tags[s] = 0;
                } else {
                    live += 1;
                }
            }
        }
        self.tt_used = live;
    }

    #[inline(always)]
    pub unsafe fn path_push(&mut self, bkey: u64, hand: u32) {
        if self.path_next_id >= ANCHOR_MASK {
            self.clear_cond_slots();
            self.path_next_id = 1;
            for j in 0..self.pathlen {
                self.path.get_unchecked_mut(j).id = self.path_next_id;
                self.path_next_id += 1;
            }
        }
        let id = self.path_next_id;
        self.path_next_id += 1;
        let ply = self.pathlen;
        let idx = bkey as usize & 2047;
        let prev = *self.path_top.get_unchecked(idx) as i32;
        *self.path.get_unchecked_mut(ply) = PathNode { bkey, hand, id, prev };
        *self.path_top.get_unchecked_mut(idx) = (ply + 1) as i16;
        self.pathlen = ply + 1;
    }
    #[inline(always)]
    pub unsafe fn path_pop(&mut self) {
        let ply = self.pathlen - 1;
        let n = *self.path.get_unchecked(ply);
        *self.path_top.get_unchecked_mut(n.bkey as usize & 2047) = n.prev as i16;
        self.pathlen = ply;
    }
    #[inline(always)]
    pub unsafe fn path_clear(&mut self) {
        while self.pathlen > 0 { self.path_pop(); }
    }
    #[inline(always)]
    pub unsafe fn path_repeat(&self, bkey: u64, hand: u32, exact: bool) -> i32 {
        let mut i = *self.path_top.get_unchecked(bkey as usize & 2047) as i32;
        while i != 0 {
            let idx = (i - 1) as usize;
            let n = *self.path.get_unchecked(idx);
            if n.bkey == bkey && (if exact { n.hand == hand } else { ph_le(hand, n.hand) }) {
                return idx as i32;
            }
            i = n.prev;
        }
        -1
    }

    #[inline(always)]
    pub unsafe fn tt_probe(&self, bk: u64, a: u32, cur_ply: usize) -> TtProbe {
        let b = &*self.tt.add(bk as usize & self.tt_bmask);
        let want = self.tt_want(bk);
        let mut mask = b.matches(want);
        if mask == 0 { return TtProbe::MISS; }
        let sup = self.sup_ok;
        let mut out = TtProbe::MISS;
        let mut has_win = false;
        let mut has_cond = false;
        while mask != 0 {
            let s = mask.trailing_zeros() as usize;
            mask &= mask - 1;
            let ek = *b.tags.get_unchecked(s) & 3;
            let d = *b.data.get_unchecked(s);
            match ek {
                K_WIN => {
                    let eh = (d & PH_VAL_MASK as u64) as u32;
                    if if sup { ph_le(eh, a) } else { eh == a } {
                        let pl = ((d >> 44) & 0xFFFF) as u16;
                        if !has_win || pl < out.plies {
                            has_win = true;
                            let dn = if pl == PLIES_NONE { INF } else { sh_dn(pl as i32) };
                            out = TtProbe {
                                pn: 0, dn, hand: eh, best_mv: ((d >> 28) & 0xFFFF) as u16,
                                plies: pl, lo: NO_REP, hi: 0, hit: true, has_hand: true,
                            };
                        }
                    }
                }
                K_LOSS => {
                    let eh = (d & PH_VAL_MASK as u64) as u32;
                    if if sup { ph_le(a, eh) } else { eh == a } {
                        return TtProbe {
                            pn: INF, dn: 0, hand: eh, best_mv: ((d >> 28) & 0xFFFF) as u16,
                            plies: PLIES_NONE, lo: NO_REP, hi: 0, hit: true, has_hand: true,
                        };
                    }
                }
                K_COND => {
                    if !has_win && sup {
                        let eh = uncompact_hand((d & 0x1FFFF) as u32);
                        if ph_le(a, eh) {
                            let hi = ((d >> 29) & 0xFFF) as u16;
                            let anc = (d >> 41) as u32;
                            if (hi as usize) < cur_ply && self.path.get_unchecked(hi as usize).id == anc {
                                let lo = ((d >> 17) & 0xFFF) as u16;
                                has_cond = true;
                                out = TtProbe {
                                    pn: INF, dn: 0, hand: eh, best_mv: 0,
                                    plies: PLIES_NONE, lo, hi, hit: true, has_hand: true,
                                };
                            }
                        }
                    }
                }
                _ => {
                    if !has_win && !has_cond {
                        let eh = (d & PH_VAL_MASK as u64) as u32;
                        if eh == a {
                            let pn = decode_pn(((d >> 28) & 0x3FFF) as u32);
                            let dn = decode_pn(((d >> 42) & 0x3FFF) as u32);
                            out = TtProbe {
                                pn, dn, hand: eh, best_mv: 0,
                                plies: PLIES_NONE, lo: NO_REP, hi: 0, hit: true, has_hand: false,
                            };
                        }
                    }
                }
            }
        }
        out
    }

    #[inline(always)]
    pub unsafe fn tt_probe_win(&self, bk: u64, a: u32) -> Option<(u32, u16)> {
        let b = &*self.tt.add(bk as usize & self.tt_bmask);
        let want = self.tt_want(bk);
        let mut mask = b.matches(want);
        let sup = self.sup_ok;
        let mut best: Option<(u32, u16)> = None;
        while mask != 0 {
            let s = mask.trailing_zeros() as usize;
            mask &= mask - 1;
            if (*b.tags.get_unchecked(s) & 3) == K_WIN {
                let d = *b.data.get_unchecked(s);
                let eh = (d & PH_VAL_MASK as u64) as u32;
                if if sup { ph_le(eh, a) } else { eh == a } {
                    let pl = ((d >> 44) & 0xFFFF) as u16;
                    if best.is_none_or(|(_, bpl)| pl < bpl) { best = Some((eh, pl)); }
                }
            }
        }
        best
    }

    #[inline(always)]
    pub unsafe fn tt_is_proved(&self, bk: u64, a: u32) -> Option<(u16, u16)> {
        let b = &*self.tt.add(bk as usize & self.tt_bmask);
        let want = self.tt_want(bk);
        let mut mask = b.matches(want);
        let sup = self.sup_ok;
        let mut best: Option<(u16, u16)> = None;
        while mask != 0 {
            let s = mask.trailing_zeros() as usize;
            mask &= mask - 1;
            if (*b.tags.get_unchecked(s) & 3) == K_WIN {
                let d = *b.data.get_unchecked(s);
                let eh = (d & PH_VAL_MASK as u64) as u32;
                if if sup { ph_le(eh, a) } else { eh == a } {
                    let pl = ((d >> 44) & 0xFFFF) as u16;
                    let mv = ((d >> 28) & 0xFFFF) as u16;
                    if best.is_none_or(|(_, bpl)| pl < bpl) { best = Some((mv, pl)); }
                }
            }
        }
        best
    }

    #[inline(always)]
    pub unsafe fn tt_is_uncond_disproved(&self, bk: u64, a: u32) -> bool {
        let b = &*self.tt.add(bk as usize & self.tt_bmask);
        let want = self.tt_want(bk);
        let mut mask = b.matches(want);
        let sup = self.sup_ok;
        while mask != 0 {
            let s = mask.trailing_zeros() as usize;
            mask &= mask - 1;
            if (*b.tags.get_unchecked(s) & 3) == K_LOSS {
                let d = *b.data.get_unchecked(s);
                let eh = (d & PH_VAL_MASK as u64) as u32;
                if if sup { ph_le(a, eh) } else { eh == a } { return true; }
            }
        }
        false
    }

    #[inline(always)]
    fn slot_prio(&self, tag: u64, d: u64, cur_ply: usize) -> u32 {
        match tag & 3 {
            K_OPEN => 1 + ((d >> 56) as u32),
            K_COND => {
                let hi = ((d >> 29) & 0xFFF) as usize;
                let anc = (d >> 41) as u32;
                if hi < cur_ply && unsafe { self.path.get_unchecked(hi).id } == anc { 32 } else { 0 }
            }
            K_LOSS => 512 + (((d >> 44) & 0xFFFFF) as u32).min(511),
            _ => 1024 + (((d >> 60) & 0xF) as u32) * 32,
        }
    }

    #[inline]
    pub unsafe fn tt_store_open(&mut self, bk: u64, hand: u32, pn: i32, dn: i32, effort: i64, cur_ply: usize) {
        self.tt_open_dirty = true;
        let w = (64 - (effort.max(1) as u64).leading_zeros()).min(255) as u64;
        let data = (hand as u64) | ((encode_pn(pn) as u64) << 28) | ((encode_pn(dn) as u64) << 42) | (w << 56);
        self.tt_insert(bk, K_OPEN, hand, data, PLIES_NONE, cur_ply);
    }
    #[inline]
    pub unsafe fn tt_store_win(&mut self, bk: u64, hand: u32, best_mv: u16, plies: u16, effort: i64, cur_ply: usize) {
        let w = (64 - (effort.max(1) as u64).leading_zeros()).min(15) as u64;
        let data = (hand as u64) | ((best_mv as u64) << 28) | ((plies as u64) << 44) | (w << 60);
        self.tt_insert(bk, K_WIN, hand, data, plies, cur_ply);
    }
    #[inline]
    pub unsafe fn tt_store_loss(&mut self, bk: u64, hand: u32, best_mv: u16, effort: i64, cur_ply: usize) {
        let w = (effort.clamp(1, 0xFFFFF) as u64) & 0xFFFFF;
        let data = (hand as u64) | ((best_mv as u64) << 28) | (w << 44);
        self.tt_insert(bk, K_LOSS, hand, data, PLIES_NONE, cur_ply);
    }
    #[inline]
    pub unsafe fn tt_store_cond(&mut self, bk: u64, hand: u32, lo: u16, hi: u16, cur_ply: usize) {
        if !self.sup_ok || (hi as usize) >= cur_ply { return; }
        self.tt_open_dirty = true;
        let anc = self.path.get_unchecked(hi as usize).id as u64;
        let ch = compact_hand(hand) as u64;
        let data = ch | (((lo as u64) & 0xFFF) << 17) | (((hi as u64) & 0xFFF) << 29) | (anc << 41);
        self.tt_insert(bk, K_COND, hand, data, PLIES_NONE, cur_ply);
    }

    #[inline(always)]
    unsafe fn tt_insert(&mut self, bk: u64, kind: u64, hand: u32, data: u64, plies: u16, cur_ply: usize) {
        let b = &mut *self.tt.add(bk as usize & self.tt_bmask);
        let want = self.tt_want(bk);
        let g = self.gen as u64;
        let sup = self.sup_ok;
        let mut slot = usize::MAX;
        let mut free = usize::MAX;
        let mut victim = 0usize;
        let mut worst = u32::MAX;
        for s in 0..4 {
            let tag = *b.tags.get_unchecked(s);
            if ((tag >> TT_GEN_SHIFT) & TT_GEN_MASK as u64) != g {
                if free == usize::MAX { free = s; }
                continue;
            }
            let d = *b.data.get_unchecked(s);
            if (tag & !3) == want {
                let ek = tag & 3;
                let eh = if ek == K_COND { uncompact_hand((d & 0x1FFFF) as u32) } else { (d & PH_VAL_MASK as u64) as u32 };
                match kind {
                    K_WIN => {
                        if ek == K_WIN {
                            if if sup { ph_le(eh, hand) } else { eh == hand } {
                                if eh == hand && plies < ((d >> 44) & 0xFFFF) as u16 { slot = s; break; }
                                return;
                            }
                            if sup && ph_le(hand, eh) { slot = s; break; }
                        } else if eh == hand {
                            slot = s; break;
                        }
                    }
                    K_LOSS => {
                        if ek == K_LOSS {
                            if if sup { ph_le(hand, eh) } else { eh == hand } { return; }
                            if sup && ph_le(eh, hand) { slot = s; break; }
                        } else if eh == hand {
                            slot = s; break;
                        }
                    }
                    K_COND => {
                        if ek == K_LOSS && if sup { ph_le(hand, eh) } else { eh == hand } { return; }
                        if (ek == K_COND || ek == K_OPEN) && eh == hand { slot = s; break; }
                    }
                    _ => {
                        if ek == K_OPEN && eh == hand { slot = s; break; }
                        if ek == K_WIN && if sup { ph_le(eh, hand) } else { eh == hand } { return; }
                        if ek == K_LOSS && if sup { ph_le(hand, eh) } else { eh == hand } { return; }
                    }
                }
            }
            let pr = self.slot_prio(tag, d, cur_ply);
            if pr < worst { worst = pr; victim = s; }
        }
        if slot == usize::MAX {
            if free != usize::MAX {
                slot = free;
                self.tt_used += 1;
            } else {
                slot = victim;
            }
        }
        *b.tags.get_unchecked_mut(slot) = want | kind;
        *b.data.get_unchecked_mut(slot) = data;
    }
}

pub fn now() -> f64 {
    static T: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
    T.get_or_init(std::time::Instant::now).elapsed().as_secs_f64()
}

