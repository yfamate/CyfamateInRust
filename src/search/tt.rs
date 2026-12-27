use crate::position::Position;
use crate::types::*;
use std::sync::{
    Arc,
    atomic::{AtomicBool, AtomicU16, AtomicU32, AtomicU64, Ordering, fence},
};

pub const DEPTH_QS: i32 = 0;
pub const DEPTH_UNSEARCHED: i32 = -2;
pub const DEPTH_NONE: i32 = -3;
pub const VALUE_NONE: i32 = 32002;

pub const BOUND_NONE: u8 = 0;
pub const BOUND_UPPER: u8 = 1;
pub const BOUND_LOWER: u8 = 2;
pub const BOUND_EXACT: u8 = 3;

const GENERATION_BITS: u8 = 5;
const GENERATION_MASK: u8 = (1 << GENERATION_BITS) - 1;
const BOUND_SHIFT: u8 = GENERATION_BITS;
const BOUND_MASK: u8 = 0b11 << BOUND_SHIFT;
const PV_SHIFT: u8 = BOUND_SHIFT + 2;
const PV_MASK: u8 = 1 << PV_SHIFT;

const KEEP_MARK: i16 = -32768;
const KEEP_SPAN: i32 = 256;
const TT_WB: i16 = (KEEP_MARK as i32 + KEEP_SPAN) as i16;

#[derive(Clone, Copy, Default)]
#[repr(C)]
pub struct Entry {
    key: u16,
    depth8: u8,
    gen_bound8: u8,
    move16: u16,
    value16: i16,
    eval16: i16,
}

const LOCK_BIT: u16 = 1;
const PROV_SHIFT: u16 = 1;
const PROV_MASK: u16 = 0b111 << PROV_SHIFT;
const SEQ_STEP: u16 = 1 << 4;

#[repr(C, align(32))]
struct Cluster {
    w0: AtomicU64,
    w1: AtomicU64,
    w2: AtomicU64,
    w3: AtomicU32,
    w4: AtomicU16,
    meta: AtomicU16,
}
const _: () = assert!(std::mem::size_of::<Cluster>() == 32);
const _: () = assert!(std::mem::size_of::<[Entry; 3]>() == 30);

impl Cluster {
    #[inline(always)]
    fn load_entries(&self) -> [Entry; 3] {
        let mut raw = [0u8; 30];
        raw[0..8].copy_from_slice(&self.w0.load(Ordering::Relaxed).to_ne_bytes());
        raw[8..16].copy_from_slice(&self.w1.load(Ordering::Relaxed).to_ne_bytes());
        raw[16..24].copy_from_slice(&self.w2.load(Ordering::Relaxed).to_ne_bytes());
        raw[24..28].copy_from_slice(&self.w3.load(Ordering::Relaxed).to_ne_bytes());
        raw[28..30].copy_from_slice(&self.w4.load(Ordering::Relaxed).to_ne_bytes());
        unsafe { std::mem::transmute(raw) }
    }

    #[inline(always)]
    fn store_slot(&self, slot: usize, entries: [Entry; 3]) {
        let raw: [u8; 30] = unsafe { std::mem::transmute(entries) };
        match slot {
            0 => {
                self.w0.store(u64::from_ne_bytes(raw[0..8].try_into().unwrap()), Ordering::Relaxed);
                self.w1.store(u64::from_ne_bytes(raw[8..16].try_into().unwrap()), Ordering::Relaxed);
            }
            1 => {
                self.w1.store(u64::from_ne_bytes(raw[8..16].try_into().unwrap()), Ordering::Relaxed);
                self.w2.store(u64::from_ne_bytes(raw[16..24].try_into().unwrap()), Ordering::Relaxed);
            }
            _ => {
                self.w2.store(u64::from_ne_bytes(raw[16..24].try_into().unwrap()), Ordering::Relaxed);
                self.w3.store(u32::from_ne_bytes(raw[24..28].try_into().unwrap()), Ordering::Relaxed);
                self.w4.store(u16::from_ne_bytes(raw[28..30].try_into().unwrap()), Ordering::Relaxed);
            }
        }
    }

    #[inline(always)]
    fn store_entries(&self, entries: [Entry; 3]) {
        let raw: [u8; 30] = unsafe { std::mem::transmute(entries) };
        self.w0.store(u64::from_ne_bytes(raw[0..8].try_into().unwrap()), Ordering::Relaxed);
        self.w1.store(u64::from_ne_bytes(raw[8..16].try_into().unwrap()), Ordering::Relaxed);
        self.w2.store(u64::from_ne_bytes(raw[16..24].try_into().unwrap()), Ordering::Relaxed);
        self.w3.store(u32::from_ne_bytes(raw[24..28].try_into().unwrap()), Ordering::Relaxed);
        self.w4.store(u16::from_ne_bytes(raw[28..30].try_into().unwrap()), Ordering::Relaxed);
    }

    #[inline(never)]
    fn snapshot(&self) -> ([Entry; 3], u8) {
        loop {
            let m1 = self.meta.load(Ordering::Acquire);
            if m1 & LOCK_BIT != 0 {
                std::hint::spin_loop();
                continue;
            }
            let entries = self.load_entries();
            fence(Ordering::Acquire);
            if self.meta.load(Ordering::Relaxed) == m1 {
                return (entries, ((m1 & PROV_MASK) >> PROV_SHIFT) as u8);
            }
        }
    }

    #[inline(always)]
    fn snapshot_unshared(&self) -> ([Entry; 3], u8) {
        let m = self.meta.load(Ordering::Relaxed);
        let e: [Entry; 3] = unsafe { std::ptr::read(self as *const Cluster as *const [Entry; 3]) };
        (e, ((m & PROV_MASK) >> PROV_SHIFT) as u8)
    }
}

pub static MM_SALT_MIN: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(1 << 30);
#[inline]
pub fn mm_salt(g: i32, lim: i32) -> u64 {
    let mut z = ((g as u32 as u64) << 32 | lim as u32 as u64).wrapping_add(0x9E3779B97F4A7C15);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58476D1CE4E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D049BB133111EB);
    z ^ (z >> 31)
}

#[derive(Clone, Copy)]
pub struct TTData {
    pub mv: Move,
    pub value: i32,
    pub eval: i32,
    pub depth: i32,
    pub bound: u8,
    pub is_pv: bool,
    pub keep: i32,
    pub keep_r8: u8,
    pub wb: bool,
    pub proven: bool,
}

impl Entry {
    #[inline(always)]
    fn rel_age(&self, gen: u8) -> i32 { (gen.wrapping_sub(self.gen_bound8) & GENERATION_MASK) as i32 }

    #[inline(always)]
    fn read(&self) -> TTData {
        let mut d = TTData {
            mv: self.move16 as Move,
            value: self.value16 as i32,
            eval: self.eval16 as i32,
            depth: DEPTH_NONE + self.depth8 as i32,
            bound: (self.gen_bound8 & BOUND_MASK) >> BOUND_SHIFT,
            is_pv: self.gen_bound8 & PV_MASK != 0,
            keep: VALUE_NONE,
            keep_r8: 0,
            wb: false,
            proven: false,
        };
        if (self.value16 as i32) < KEEP_MARK as i32 + KEEP_SPAN {
            d.value = VALUE_NONE;
            d.eval = VALUE_NONE;
            d.keep = self.eval16 as i32;
            d.keep_r8 = (self.value16 as i32 - KEEP_MARK as i32) as u8;
        } else if self.value16 == TT_WB {
            d.value = VALUE_NONE;
            d.wb = true;
        }
        d
    }
}

#[derive(Clone, Copy)]
pub struct Writer(*mut Entry);

struct WriteGuard {
    cl: *const Cluster,
    meta: u16,
    shared: bool,
}
impl WriteGuard {
    #[inline(always)]
    fn take(cl: *const Cluster, shared: bool) -> Self {
        let meta_atom = unsafe { &(*cl).meta };
        if !shared {
            return Self { cl, meta: meta_atom.load(Ordering::Relaxed), shared: false };
        }
        loop {
            let m = meta_atom.load(Ordering::Relaxed);
            if m & LOCK_BIT != 0 {
                std::hint::spin_loop();
                continue;
            }
            if meta_atom.compare_exchange_weak(m, m | LOCK_BIT, Ordering::AcqRel, Ordering::Relaxed).is_ok() {
                return Self { cl, meta: m, shared: true };
            }
        }
    }

    #[inline(always)]
    fn prov(&self) -> u8 { ((self.meta & PROV_MASK) >> PROV_SHIFT) as u8 }

    #[inline(always)]
    fn set_prov(&mut self, pv: u8) {
        self.meta = (self.meta & !PROV_MASK) | (((pv & 0b111) as u16) << PROV_SHIFT);
    }
}
impl Drop for WriteGuard {
    #[inline(always)]
    fn drop(&mut self) {
        if self.shared {
            let next = (self.meta & !LOCK_BIT).wrapping_add(SEQ_STEP);
            unsafe { (*self.cl).meta.store(next, Ordering::Release) };
        }
    }
}

impl Writer {
    #[inline(always)]
    fn cl_slot(self) -> (*const Cluster, usize) {
        let a = self.0 as usize;
        let base = a & !31;
        let slot = (a - base) / 10;
        debug_assert!(slot < 3);
        (base as *const Cluster, slot)
    }

    #[inline(always)]
    fn lock(self, tt: &TT) -> (WriteGuard, usize) {
        let (cl, slot) = self.cl_slot();
        (WriteGuard::take(cl, tt.is_shared()), slot)
    }

    #[inline(always)]
    pub fn write_proven(self, tt: &TT, k: u64, v: i32, pv: bool, b: u8, d: i32, m: Move, ev: i32, gen: u8) {
        if !tt.is_shared() {
            unsafe { self.save_unshared(tt, k, v, pv, b, d, m, ev, gen, true) };
        } else {
            self.save_shared(tt, k, v, pv, b, d, m, ev, gen, true);
        }
    }

    #[inline(always)]
    pub fn write(self, tt: &TT, k: u64, v: i32, pv: bool, b: u8, d: i32, m: Move, ev: i32, gen: u8) {
        if !tt.is_shared() {
            unsafe { self.save_unshared(tt, k, v, pv, b, d, m, ev, gen, false) };
        } else {
            self.save_shared(tt, k, v, pv, b, d, m, ev, gen, false);
        }
    }

    #[inline(never)]
    #[allow(clippy::too_many_arguments)]
    fn save_shared(self, tt: &TT, k: u64, v: i32, pv: bool, b: u8, d: i32, m: Move, ev: i32, gen: u8, proven: bool) {
        let (mut guard, slot) = self.lock(tt);
        self.save(&mut guard, slot, k, v, pv, b, d, m, ev, gen, proven);
    }

    #[inline(always)]
    unsafe fn save_unshared(self, _tt: &TT, k: u64, v: i32, pv: bool, b: u8, d: i32, m: Move, ev: i32, gen: u8, proven: bool) {
        let (cl, slot) = self.cl_slot();
        let e = &mut *self.0;
        let m0 = (*cl).meta.load(Ordering::Relaxed);
        let prov0 = ((m0 & PROV_MASK) >> PROV_SHIFT) as u8;
        let bit = 1u8 << slot;
        let k = k as u16;
        if prov0 & bit != 0 && k == e.key {
            return;
        }
        if proven || m != MOVE_NONE || k != e.key {
            e.move16 = m as u16;
        }
        if proven || b == BOUND_EXACT || k != e.key || d - DEPTH_NONE + 2 * pv as i32 > e.depth8 as i32 - 4 || e.rel_age(gen) != 0 {
            let p1 = (prov0 & !bit) | if proven { bit } else { 0 };
            e.key = k;
            e.depth8 = (d - DEPTH_NONE) as u8;
            e.gen_bound8 = gen | (b << BOUND_SHIFT) | ((pv as u8) << PV_SHIFT);
            e.value16 = v as i16;
            e.eval16 = ev as i16;
            if p1 != prov0 {
                let next = (m0 & !PROV_MASK) | (((p1 & 0b111) as u16) << PROV_SHIFT);
                (*cl).meta.store(next, Ordering::Relaxed);
            }
        }
    }

    #[inline(always)]
    fn save(self, guard: &mut WriteGuard, slot: usize, k: u64, v: i32, pv: bool, b: u8, d: i32, m: Move, ev: i32, gen: u8, proven: bool) {
        let cl = unsafe { &*guard.cl };
        let mut entries = cl.load_entries();
        let e = &mut entries[slot];
        let mut proof = guard.prov();
        let bit = 1u8 << slot;
        let k = k as u16;
        if proof & bit != 0 && k == e.key {
            return;
        }
        let mut changed = false;
        if proven || m != MOVE_NONE || k != e.key {
            e.move16 = m as u16;
            changed = true;
        }
        if proven || b == BOUND_EXACT || k != e.key || d - DEPTH_NONE + 2 * pv as i32 > e.depth8 as i32 - 4 || e.rel_age(gen) != 0 {
            proof = (proof & !bit) | if proven { bit } else { 0 };
            e.key = k;
            e.depth8 = (d - DEPTH_NONE) as u8;
            e.gen_bound8 = gen | (b << BOUND_SHIFT) | ((pv as u8) << PV_SHIFT);
            e.value16 = v as i16;
            e.eval16 = ev as i16;
            changed = true;
        }
        if changed {
            cl.store_slot(slot, entries);
            guard.set_prov(proof);
        }
    }

    #[inline(always)]
    pub fn penalize(self, tt: &TT, key: u64, p: i32) {
        if !tt.is_shared() {
            unsafe {
                let (cl, slot) = self.cl_slot();
                let e = &mut *self.0;
                let prov = (((*cl).meta.load(Ordering::Relaxed) & PROV_MASK) >> PROV_SHIFT) as u8;
                if e.key == key as u16 && (prov & (1 << slot)) == 0 && e.depth8 as i32 > p + 1 {
                    e.depth8 = (e.depth8 as i32 - p) as u8;
                }
            }
        } else {
            self.penalize_shared(tt, key, p);
        }
    }

    #[inline(never)]
    fn penalize_shared(self, tt: &TT, key: u64, p: i32) {
        let (guard, slot) = self.lock(tt);
        let cl = unsafe { &*guard.cl };
        let mut entries = cl.load_entries();
        let e = &mut entries[slot];
        if e.key == key as u16 && (guard.prov() & (1 << slot)) == 0 && e.depth8 as i32 > p + 1 {
            e.depth8 = (e.depth8 as i32 - p) as u8;
            cl.store_slot(slot, entries);
        }
    }
}

struct Allocation {
    table: *mut Cluster,
    count: usize,
    large: bool,
}
unsafe impl Send for Allocation {}
unsafe impl Sync for Allocation {}

pub struct TT {
    table: *mut Cluster,
    count: usize,
    shared: AtomicBool,
    allocation: Arc<Allocation>,
    pub generation8: u8,
}

unsafe impl Send for TT {}
unsafe impl Sync for TT {}

impl TT {
    #[inline(always)]
    fn is_shared(&self) -> bool { self.shared.load(Ordering::Relaxed) }

    pub fn new(mb: usize) -> TT {
        let count = mb.max(1).checked_mul(1024 * 1024).expect("TT size overflow") / 32;
        let bytes = count * 32;
        let (table, large) = match crate::lp::alloc_spread(bytes) {
            Some(p) => (p as *mut Cluster, true),
            None => {
                let lay = std::alloc::Layout::from_size_align(bytes, 4096).unwrap();
                (unsafe { std::alloc::alloc_zeroed(lay) } as *mut Cluster, false)
            }
        };
        if table.is_null() {
            eprintln!("Failed to allocate {}MB for transposition table.", mb);
            std::process::exit(1);
        }
        let allocation = Arc::new(Allocation { table, count, large });
        TT { table, count, shared: AtomicBool::new(false), allocation, generation8: 0 }
    }

    pub fn clear(&mut self) {
        let threads = if cfg!(target_arch = "wasm32") {
            1
        } else {
            std::thread::available_parallelism().map(|n| n.get()).unwrap_or(1)
        };
        self.clear_parallel(threads);
    }

    pub fn clear_parallel(&mut self, threads: usize) {
        self.generation8 = 0;
        MM_SALT_MIN.store(1 << 30, std::sync::atomic::Ordering::Relaxed);
        let threads = threads.max(1);
        let par = !cfg!(target_arch = "wasm32") && threads > 1 && self.count >= threads * 1024;
        if Arc::get_mut(&mut self.allocation).is_some() {
            self.shared.store(false, Ordering::Relaxed);
            if !par {
                unsafe { std::ptr::write_bytes(self.table as *mut u8, 0, self.count * 32) };
            } else {
                let slice = unsafe { std::slice::from_raw_parts_mut(self.table, self.count) };
                let chunk = (self.count.div_ceil(threads) + 1) & !1;
                std::thread::scope(|s| {
                    for part in slice.chunks_mut(chunk) {
                        s.spawn(move || unsafe {
                            std::ptr::write_bytes(part.as_mut_ptr() as *mut u8, 0, part.len() * 32);
                        });
                    }
                });
            }
        } else {
            let zero = [Entry::default(); 3];
            let slice = unsafe { std::slice::from_raw_parts(self.table, self.count) };
            let clear_slice = |part: &[Cluster]| {
                for cl in part {
                    let mut guard = WriteGuard::take(cl as *const Cluster, true);
                    unsafe { (*guard.cl).store_entries(zero) };
                    guard.set_prov(0);
                }
            };
            if !par {
                clear_slice(slice);
            } else {
                let chunk = (self.count.div_ceil(threads) + 1) & !1;
                std::thread::scope(|s| {
                    for part in slice.chunks(chunk) {
                        s.spawn(move || clear_slice(part));
                    }
                });
            }
        }
    }

    pub fn view(&self) -> TT {
        self.shared.store(true, Ordering::Release);
        TT { table: self.table, count: self.count, shared: AtomicBool::new(true), allocation: self.allocation.clone(), generation8: self.generation8 }
    }

    pub fn new_search(&mut self) { self.generation8 = (self.generation8 + 1) & GENERATION_MASK; }

    #[inline(always)]
    fn first(&self, key: u64, stm: Color) -> *mut Cluster {
        let idx = ((key as u128 * self.count as u128) >> 64) as usize;
        unsafe { self.table.add((idx & !1) | stm) }
    }

    #[inline(always)]
    pub fn prefetch(&self, key: u64, stm: Color) {
        #[cfg(any(target_arch = "x86_64", target_arch = "aarch64"))]
        crate::pf::tt(self.first(key, stm));
    }

    #[inline(always)]
    pub fn prefetch_h(&self, hint: crate::pf::Hint, key: u64, stm: Color) {
        #[cfg(any(target_arch = "x86_64", target_arch = "aarch64"))]
        crate::pf::emit(hint, self.first(key, stm));
    }

    #[inline(always)]
    pub fn probe(&self, key: u64, pos: &Position) -> (bool, TTData, Writer) {
        let cl = self.first(key, pos.side);
        let base = cl as *mut Entry;
        let (snap, pv8) = if self.is_shared() {
            unsafe { (*cl).snapshot() }
        } else {
            unsafe { (*cl).snapshot_unshared() }
        };
        const EMPTY_DATA: TTData = TTData {
            mv: MOVE_NONE,
            value: VALUE_NONE,
            eval: VALUE_NONE,
            depth: DEPTH_NONE,
            bound: BOUND_NONE,
            is_pv: false,
            keep: VALUE_NONE,
            keep_r8: 0,
            wb: false,
            proven: false,
        };
        let k16 = key as u16;
        for i in 0..3 {
            if snap[i].key == k16 {
                let mut d = snap[i].read();
                if d.mv != MOVE_NONE {
                    let m = pos.to_move(d.mv as u16);
                    if m == MOVE_NONE {
                        continue;
                    }
                    d.mv = m;
                }
                if snap[i].depth8 == 0 {
                    return (false, EMPTY_DATA, Writer(unsafe { base.add(i) }));
                }
                d.proven = pv8 & (1 << i) != 0;
                return (true, d, Writer(unsafe { base.add(i) }));
            }
        }
        let gen = self.generation8;
        let score = |i: usize| snap[i].depth8 as i32 - 8 * snap[i].rel_age(gen) + 32 * ((pv8 >> i) & 1) as i32;
        let mut r = 0;
        let mut rs = score(0);
        for i in 1..3 {
            let s = score(i);
            if rs > s {
                r = i;
                rs = s;
            }
        }
        (
            false,
            EMPTY_DATA,
            Writer(unsafe { base.add(r) }),
        )
    }

    pub fn hashfull(&self, max_age: i32) -> i32 {
        let mut cnt = 0;
        let shared = self.is_shared();
        for i in 0..1000.min(self.count) {
            let (snap, _) = if shared {
                unsafe { (*self.table.add(i)).snapshot() }
            } else {
                unsafe { (*self.table.add(i)).snapshot_unshared() }
            };
            for e in &snap {
                cnt += (e.depth8 != 0 && e.rel_age(self.generation8) <= max_age) as i32;
            }
        }
        cnt / 3
    }
}

impl Drop for Allocation {
    fn drop(&mut self) {
        if self.large {
            crate::lp::free(self.table as *mut u8);
        } else {
            unsafe { std::alloc::dealloc(self.table as *mut u8, std::alloc::Layout::from_size_align(self.count * 32, 4096).unwrap()) };
        }
    }
}

