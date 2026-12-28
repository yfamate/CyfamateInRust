use crate::lp;
use std::sync::{Arc, atomic::{AtomicI16, Ordering::Relaxed}};
use crate::types::*;

pub const MAIN_D: i32 = 7183;
pub const LOWPLY_D: i32 = 7183;
pub const CAP_D: i32 = 10692;
pub const CONT_D: i32 = 30000;
pub const CORR_D: i32 = 1024;
pub const PAWN_D: i32 = 8192;
pub const TTMH_D: i32 = 8192;

pub const PT_SIZE: usize = 32 * 81;
pub const LOW_PLY: usize = 5;
const CORR_N: usize = 1 << 17;
const PAWN_N: usize = 8192;
pub static CORR_MASK: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(CORR_N - 1);
pub static PAWN_MASK: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(PAWN_N - 1);
pub fn set_shared_mult(threads: usize) {
    let m = threads.max(1).next_power_of_two();
    CORR_MASK.store(CORR_N * m - 1, std::sync::atomic::Ordering::Relaxed);
    PAWN_MASK.store(PAWN_N * m - 1, std::sync::atomic::Ordering::Relaxed);
}

pub const C_PAWN: usize = 0;
pub const C_MINOR: usize = 1;
pub const C_NPW: usize = 2;
pub const C_NPB: usize = 3;
pub const C_HAND: usize = 4;
pub const C_MAJOR: usize = 5;

#[inline(always)]
pub fn upd(e: &mut i16, bonus: i32, d: i32) {
    let c = bonus.clamp(-d, d);
    let v = *e as i32;
    *e = (v + c - v * c.abs() / d) as i16;
}

struct Storage {
    p: *mut i16,
    n: usize,
    large: bool,
}
unsafe impl Send for Storage {}
unsafe impl Sync for Storage {}

pub struct Tab {
    p: *mut i16,
    n: usize,
    storage: Arc<Storage>,
    owned: bool,
}

unsafe impl Send for Tab {}

impl Tab {
    fn new(n: usize) -> Tab {
        let bytes = n * 2;
        let storage = match lp::alloc(bytes) {
            Some(p) => Storage { p: p as *mut i16, n, large: true },
            None => {
                let lay = std::alloc::Layout::from_size_align(bytes, 4096).unwrap();
                let p = unsafe { std::alloc::alloc_zeroed(lay) } as *mut i16;
                assert!(!p.is_null());
                Storage { p, n, large: false }
            }
        };
        let p = storage.p;
        Tab { p, n, storage: Arc::new(storage), owned: true }
    }
    fn view(&self) -> Tab { Tab { p: self.p, n: self.n, storage: self.storage.clone(), owned: false } }
    #[inline(always)]
    pub fn ptr(&self) -> *mut i16 { self.p }
    #[inline(always)]
    fn cell(&self, i: usize) -> &AtomicI16 {
        debug_assert!(i < self.n);
        unsafe { AtomicI16::from_ptr(self.p.add(i)) }
    }
    #[inline(always)]
    pub fn get(&self, i: usize) -> i32 { self.cell(i).load(Relaxed) as i32 }
    #[inline(always)]
    pub fn update(&self, i: usize, bonus: i32, d: i32) {
        let cell = self.cell(i);
        let mut v = cell.load(Relaxed);
        upd(&mut v, bonus, d);
        cell.store(v, Relaxed);
    }
    #[inline(always)]
    pub fn update_val(&self, i: usize, prev: i32, bonus: i32, d: i32) {
        let mut v = prev as i16;
        upd(&mut v, bonus, d);
        self.cell(i).store(v, Relaxed);
    }
    pub(crate) fn fill(&mut self, v: i16) {
        if let Some(s) = Arc::get_mut(&mut self.storage) {
            unsafe { std::slice::from_raw_parts_mut(s.p, s.n) }.fill(v);
        } else {
            for i in 0..self.n { self.cell(i).store(v, Relaxed); }
        }
    }
}

impl Drop for Storage {
    fn drop(&mut self) {
        if self.large {
            lp::free(self.p as *mut u8);
        } else {
            unsafe { std::alloc::dealloc(self.p as *mut u8, std::alloc::Layout::from_size_align(self.n * 2, 4096).unwrap()) };
        }
    }
}

pub struct Hist {
    pub main: Tab,
    pub low_ply: Tab,
    pub cap: Tab,
    pub cont: Tab,
    pub cont_corr: Tab,
    pub corr: Tab,
    pub pawn: Tab,
    pub corr_mask: usize,
    pub pawn_mask: usize,
    pub tt_move: i16,
    pub red: Vec<i16>,
}

#[inline(always)]
pub const fn cont_tab(ic: bool, cap: bool, pc: Piece, to: Square) -> usize {
    ((((ic as usize) * 2 + cap as usize) * 32 + pc as usize) * 81 + to) * PT_SIZE
}
#[inline(always)]
pub const fn cc_tab(pc: Piece, to: Square) -> usize { (pc as usize * 81 + to) * PT_SIZE }
#[inline(always)]
pub const fn pt_idx(pc: Piece, to: Square) -> usize { pc as usize * 81 + to }

pub const CAP_ATT: usize = 2;

const CAP_BASE: usize = PT_SIZE * 16;
const CAP_STRIDE: usize = 2 * CAP_ATT + 1;
const CAP_SIZE: usize = CAP_BASE * CAP_STRIDE;
const CAP_INIT: i16 = -563;

impl Hist {
    #[inline(always)]
    fn local_cell(i: usize) -> usize { (i >> 1) * CAP_STRIDE + (i & 1) }
    #[inline(always)]
    fn count_cell(i: usize) -> usize { (i >> 1) * CAP_STRIDE + 2 + (i & 1) }
    #[inline(always)]
    fn pooled(i: usize) -> usize { (i >> 1) * CAP_STRIDE + 4 }

    #[inline(always)]
    pub fn capture_score(&self, i: usize) -> i32 {
        let local = self.cap.get(Self::local_cell(i));
        let n = self.cap.get(Self::count_cell(i)) - CAP_INIT as i32;
        if n >= 8 { return local; }
        (local * n + self.cap.get(Self::pooled(i)) * (8 - n)) / 8
    }

    #[inline(always)]
    pub fn update_capture(&self, i: usize, bonus: i32) {
        self.cap.update(Self::local_cell(i), bonus, CAP_D);
        if bonus != 0 {
            self.cap.update(Self::pooled(i), bonus, CAP_D);
            let count = self.cap.cell(Self::count_cell(i));
            let v = count.load(Relaxed);
            if v < CAP_INIT + 8 { count.store(v + 1, Relaxed); }
        }
    }
    pub fn new() -> Box<Hist> {
        let corr_mask = CORR_MASK.load(std::sync::atomic::Ordering::Relaxed);
        let pawn_mask = PAWN_MASK.load(std::sync::atomic::Ordering::Relaxed);
        let mut h = Box::new(Hist {
            main: Tab::new(2 * 65536 * 4),
            low_ply: Tab::new(LOW_PLY * 65536),
            cap: Tab::new(CAP_SIZE),
            cont: Tab::new(4 * PT_SIZE * PT_SIZE),
            cont_corr: Tab::new(PT_SIZE * PT_SIZE),
            corr: Tab::new((corr_mask + 1) * 2 * 6),
            pawn: Tab::new((pawn_mask + 1) * PT_SIZE),
            corr_mask,
            pawn_mask,
            tt_move: 0,
            red: vec![0; 64 * 2 * 81],
        });
        h.clear();
        h
    }

    pub fn new_helper(shared: &Hist) -> Box<Hist> {
        let mut h = Box::new(Hist {
            main: Tab::new(2 * 65536 * 4),
            low_ply: Tab::new(LOW_PLY * 65536),
            cap: Tab::new(CAP_SIZE),
            cont: Tab::new(4 * PT_SIZE * PT_SIZE),
            cont_corr: Tab::new(PT_SIZE * PT_SIZE),
            corr: shared.corr.view(),
            pawn: shared.pawn.view(),
            corr_mask: shared.corr_mask,
            pawn_mask: shared.pawn_mask,
            tt_move: 0,
            red: vec![0; 64 * 2 * 81],
        });
        h.clear();
        h
    }

    pub fn clear(&mut self) {
        if self.main.owned {
            self.main.fill(0);
        }
        if self.cap.owned {
            self.cap.fill(CAP_INIT);
        }
        if self.corr.owned {
            self.corr.fill(0);
            self.pawn.fill(-1805);
        }
        self.tt_move = 0;
        self.red.fill(0);
        if self.cont_corr.owned {
            self.cont_corr.fill(11);
        }
        self.cont.fill(-576);
    }

    #[inline(always)]
    pub fn main_idx(us: Color, m: Move, tih: usize) -> usize { ((us << 16) | (m & 0xffff) as usize) * 4 + tih }
    #[inline(always)]
    pub fn cap_idx(pc: Piece, to: Square, att: bool, cpt: u8) -> usize {
        (((pc as usize * 81 + to) * 16 + cpt as usize) << 1) | (att as usize)
    }
    #[inline(always)]
    pub fn c_idx(&self, key: u64, us: Color, f: usize) -> usize { (((key as usize) & self.corr_mask) * 2 + us) * 6 + f }
    #[inline(always)]
    pub fn p_tab(&self, key: u64) -> usize { ((key as usize) & self.pawn_mask) * PT_SIZE }
}

#[inline(always)]
pub fn ph_key(pawn_key: u64, opp_k: Square) -> u64 {
    pawn_key ^ (((opp_k as u64) + 1).wrapping_mul(0x9E3779B97F4A7C15) >> 20)
}

