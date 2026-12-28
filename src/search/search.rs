use crate::bb::Bb;
use crate::hist::*;
use crate::mate::mate_1ply_h;
use crate::movegen::{gen_legal_noall, MoveList};
use crate::movepick::{attacks_all, tih, ExtMove, MovePicker, MP_SLOT};
use crate::nnue_fast::{ABuf, Evaluator, FastNet};
use crate::position::{rb_promo, Position, Rep};
use crate::tables::{attacks, FILE_OF, KING_ATK, RANK_OF, ZOB};
use crate::tm;
use crate::tt::*;
use crate::types::*;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU64, Ordering::Relaxed};

use crate::values::VAL;
#[cfg_attr(feature = "mslot", allow(unused_imports))]
use std::mem::MaybeUninit;
use std::sync::OnceLock;

pub const MAX_PLY: i32 = 246;

pub static STOP: AtomicBool = AtomicBool::new(false);
pub const MAX_THREADS: usize = 1024;
pub static INC_DEPTH: AtomicBool = AtomicBool::new(true);
pub static ABORTED: AtomicBool = AtomicBool::new(false);
#[allow(clippy::declare_interior_mutable_const)]
const Z64: AtomicU64 = AtomicU64::new(0);
pub static BMC: [AtomicU64; MAX_THREADS] = [Z64; MAX_THREADS];
pub static NODES_PUB: [AtomicU64; MAX_THREADS] = [Z64; MAX_THREADS];
pub static WDL_V: AtomicI32 = AtomicI32::new(0);
pub static WDL_PLY: AtomicI32 = AtomicI32::new(-100);
pub static PONDER: AtomicBool = AtomicBool::new(false);
pub static STOP_ON_PH: AtomicBool = AtomicBool::new(false);
pub static START_MS: AtomicU64 = AtomicU64::new(0);
pub static PH_MS: AtomicU64 = AtomicU64::new(0);
pub static EP_LIM: std::sync::Mutex<Option<(Limits, crate::tm::TmState, String)>> = std::sync::Mutex::new(None);
pub static EP_PEND: AtomicBool = AtomicBool::new(false);
static T_BASE: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
pub fn score_usi(v: i32) -> String {
    if v >= WIN_TH {
        format!("mate {}", VALUE_MATE - v)
    } else if v <= -WIN_TH {
        format!("mate -{}", VALUE_MATE + v)
    } else {
        format!("cp {}", 100 * v / 90)
    }
}
pub fn now_ms() -> u64 { T_BASE.get_or_init(std::time::Instant::now).elapsed().as_millis() as u64 }

#[derive(Clone, Copy, Default, Debug)]
pub struct Limits {
    pub depth: i32,
    pub nodes: u64,
    pub movetime: i64,
    pub infinite: bool,
    pub use_tm: bool,
    pub minimum: i64,
    pub optimum: i64,
    pub maximum: i64,
    pub remain: i64,
    pub final_push: bool,
    pub mtt: i64,
    pub nd: i64,
    pub tk: [i32; 20],
}

impl Limits {
    pub fn round_up(&self, t: i64) -> i64 { (t.max(self.mtt) - self.nd).min(self.remain) }
}
pub const VALUE_MATE: i32 = 32000;
pub const VALUE_INF: i32 = 32001;
const WIN_TH: i32 = VALUE_MATE - MAX_PLY;
const RECIP_LMR_ALL: [u64; 32] = [
    67662254017, 34093383808, 22787805758, 17113021444,
    13701079474, 11423497432, 9795203811, 8573190081,
    7622264318, 6861227007, 6238363846, 5719176218,
    5279767721, 4903061886, 4576531230, 4290777085,
    4038610204, 3814437564, 3613842655, 3433291578,
    3269923057, 3121395679, 2985774957, 2861448609,
    2747062156, 2641469377, 2543693761, 2452898222,
    2368361073, 2289456800, 2215640560, 2146435584,
];
const MAX_EVAL: i32 = 31753;

const NONPV: u8 = 0;
const PVN: u8 = 1;
const ROOT: u8 = 2;

const STACK_N: usize = 264;
const PV_W: usize = 248;

#[inline(always)]
fn is_win(v: i32) -> bool { v >= WIN_TH }
#[inline(always)]
fn is_loss(v: i32) -> bool { v <= -WIN_TH }
#[inline(always)]
fn is_decisive(v: i32) -> bool { is_win(v) || is_loss(v) }
#[inline(always)]
fn is_valid(v: i32) -> bool { v != VALUE_NONE }
#[inline(always)]
fn is_ok(m: Move) -> bool { m != MOVE_NONE && m != MOVE_NULL }
#[inline(always)]
fn mate_in(p: i32) -> i32 { VALUE_MATE - p }
#[inline(always)]
fn mated_in(p: i32) -> i32 { -VALUE_MATE + p }
#[inline(always)]
fn value_draw(n: u64) -> i32 { -1 + (n & 2) as i32 }
#[inline(always)]
fn to_tt(v: i32, ply: i32) -> i32 {
    if is_win(v) {
        v + ply
    } else if is_loss(v) {
        v - ply
    } else {
        v
    }
}
#[inline(always)]
fn from_tt(v: i32, ply: i32) -> i32 {
    if v == VALUE_NONE {
        VALUE_NONE
    } else if is_win(v) {
        v - ply
    } else if is_loss(v) {
        v + ply
    } else {
        v
    }
}
#[inline(always)]
fn corrected(v: i32, cv: i32) -> i32 { (v + cv / 131072).clamp(-MAX_EVAL, MAX_EVAL) }
#[inline(always)]
fn cclamp(v: i32, lo: i32, hi: i32) -> i32 {
    if v < lo {
        lo
    } else if hi < v {
        hi
    } else {
        v
    }
}
#[inline(always)]
fn dist(a: Square, b: Square) -> i32 {
    if a >= SQ_NB || b >= SQ_NB {
        return i32::MAX;
    }
    let f = (FILE_OF[a] as i32 - FILE_OF[b] as i32).abs();
    let r = (RANK_OF[a] as i32 - RANK_OF[b] as i32).abs();
    f.max(r)
}
#[inline(always)]
fn rh_bonus(e: &mut i16, b: i32) {
    let v = *e as i32;
    *e = (v + b - v * b.abs() / 10000) as i16;
}
#[inline(always)]
fn hand_np(h: Hand) -> i32 {
    hand_np_u32(h) as i32
}
#[inline(always)]
fn hand_all(h: Hand) -> i32 { hand_total(h) as i32 }
// Credit: KazApps
const SE_DMIN: i32 = 5;
#[inline(always)]
fn sfx_futd(p: i32) -> i32 {
    let mut d = 24;
    for l in [1657, 2555, 3294, 4122, 5314, 8194] {
        d -= (l < p) as i32;
    }
    d
}

const GP_O: [i32; 11] = [990, 1068, 730, 1098, 1067, 950, 1030, 1088, 953, 1024, 962];
const GP_E: [i32; 11] = [1036, 1013, 1271, 1131, 915, 993, 867, 1012, 954, 1024, 1118];
static GP_MUL: [[i32; 11]; 8] = {
    let mut t = [[0; 11]; 8];
    let mut b = 0;
    while b < 8 {
        let mut f = 0;
        while f < 11 {
            t[b][f] = (GP_O[f] * (7 - b as i32) + GP_E[f] * b as i32) / 7;
            f += 1;
        }
        b += 1;
    }
    t
};
const CMHC: [i32; 7] = [94, 103, 110, 106, 119, 126, 126];
const CMHC_M: [i32; 7] = [
    110 + (CMHC[0] - 110) / 16,
    110 + (CMHC[1] - 110) / 16,
    110 + (CMHC[2] - 110) / 16,
    110 + (CMHC[3] - 110) / 16,
    110 + (CMHC[4] - 110) / 16,
    110 + (CMHC[5] - 110) / 16,
    110 + (CMHC[6] - 110) / 16,
];
const CONT_W: [(usize, i32); 6] = [(1, 1134), (2, 929), (3, 323), (4, 574), (5, 219), (6, 376)];

#[derive(Clone, Copy)]
struct Params {
    cu_cont2: i32,
    cu_cont4: i32,
    hand_u: i32,
    major_u: i32,
    cu_minor: i32,
    lose_threat: i32,
    mate_thr_r: i32,
    nmp_base: i32,
    #[allow(dead_code)]
    nmp_div: i32,
    nmp_div_fd: FastDiv63,
    phm: [i32; 4],
}

const PARAMS: Params =
    Params { cu_cont2: 197, cu_cont4: 22, hand_u: 123, major_u: 126, cu_minor: 180, lose_threat: 600, mate_thr_r: 1024, nmp_base: 9, nmp_div: 2, nmp_div_fd: FastDiv63::new(2), phm: [417, 907, 1250, 1712] };

#[cold]
#[inline(never)]
fn lmr_all_deep(r: i32, depth: i32) -> i32 {
    r * 249 / (256 * depth + 260)
}

#[cold]
#[inline(never)]
fn bv_blend_deep(bv: i32, depth: i32, beta: i32) -> i32 {
    (bv * depth + beta) / (depth + 1)
}

#[inline(always)]
fn phase_mul(p: &Params, gp: i32) -> i32 {
    if gp <= 20 {
        p.phm[0]
    } else if gp >= 140 {
        p.phm[3]
    } else {
        let i = ((gp - 20) / 40) as usize;
        let t = (gp - 20) % 40;
        p.phm[i] + (p.phm[i + 1] - p.phm[i]) * t / 40
    }
}

pub struct Tabs {
    pub red: [i32; 600],
    ck_key: Vec<u64>,
    ck_mv: Vec<Move>,
    bloom: [u64; 1024],
    pub zone24: [Bb; 82],
}

fn build_tabs() -> Tabs {
    let mut red = [0i32; 600];
    for (i, r) in red.iter_mut().enumerate().skip(1) {
        *r = (2601.0 / 128.0 * (i as f64).ln()) as i32;
    }
    let mut ck_key = vec![0u64; 32768];
    let mut ck_mv = vec![0 as Move; 32768];
    let mut bloom = [0u64; 1024];
    for c in 0..2 {
        for pt in 1..=14u8 {
            let pc = make_piece(c, pt);
            for a in 0..81 {
                for b in a + 1..81 {
                    if !(attacks(pt, c, a, Bb::ZERO).test(b) || attacks(pt, c, b, Bb::ZERO).test(a)) {
                        continue;
                    }
                    let mut k = ZOB.psq[pc as usize][a] ^ ZOB.psq[pc as usize][b] ^ ZOB.side;
                    let mut mv = mv_normal(a, b, pc);
                    bloom[((k >> 46) & 1023) as usize] |= 1u64 << ((k >> 40) & 63);
                    let mut j = (k & 0x7fff) as usize;
                    for _ in 0..256 {
                        std::mem::swap(&mut ck_key[j], &mut k);
                        std::mem::swap(&mut ck_mv[j], &mut mv);
                        if mv == MOVE_NONE {
                            break;
                        }
                        j = if j == (k & 0x7fff) as usize { ((k >> 16) & 0x7fff) as usize } else { (k & 0x7fff) as usize };
                    }
                }
            }
        }
    }
    let mut zone24 = [Bb::ZERO; 82];
    for (k, z) in zone24.iter_mut().enumerate().take(81) {
        let mut b = Bb::sq(k) | KING_ATK[k];
        for s in KING_ATK[k] {
            b |= KING_ATK[s];
        }
        *z = b;
    }
    Tabs { red, ck_key, ck_mv, bloom, zone24 }
}

pub fn tabs() -> &'static Tabs {
    static T: OnceLock<Tabs> = OnceLock::new();
    T.get_or_init(build_tabs)
}

struct GpRestore {
    g: *mut usize,
    p: *mut i32,
    g0: usize,
    p0: i32,
    dirty: bool,
}
impl Drop for GpRestore {
    #[inline(always)]
    fn drop(&mut self) {
        if self.dirty {
            unsafe {
                *self.g = self.g0;
                *self.p = self.p0;
            }
        }
    }
}

#[derive(Clone, Copy, Default)]
pub struct Stack {
    pub cur: Move,
    pub excluded: Move,
    pub cont: usize,
    pub cc: usize,
    pub se: i32,
    pub stat: i32,
    pub mc: i32,
    pub in_check: bool,
    pub tt_pv: bool,
    pub tt_hit: bool,
    pub mate_thr: bool,
    pub acc_defer: bool,
    pub re_s: bool,
    pub thr_ok: bool,
    pub cta: bool,
    pub follow_pv: bool,
    pub reduction: i32,
    pub cutoff: i32,
    pub prior_nmp: i32,
    pub ply: i32,
    pub lcp: i32,
    pub lat: i32,
    pub rh_idx: usize,
    pub thr_bb: Bb,
}

#[derive(Clone)]
pub struct RootMove {
    pub pv: Vec<Move>,
    pub score: i32,
    pub prev: i32,
    pub avg: i32,
    pub msq: i64,
    pub sel_depth: i32,
    pub effort: u64,
    pub usi_score: i32,
    pub lb: bool,
    pub ub: bool,
    pub keep: i32,
}

#[repr(align(128))]
pub struct Worker<'a> {
    pub pos: Position,
    gap: Position,
    pub ev: Evaluator<'a>,
    _net_arc: Option<std::sync::Arc<FastNet>>,
    ms: ABuf<ExtMove>,
    pub tt: TT,
    pub h: Box<Hist>,
    pub nodes: u64,
    stack: *mut Stack,
    pv: Vec<Move>,
    pv_len: Vec<usize>,
    pub rm: Vec<RootMove>,
    pv_idx: usize,
    root_depth: i32,
    root_delta: i32,
    root_delta_fd: FastDiv63,
    sel_depth: i32,
    pub completed_depth: i32,
    pub last_gap: i32,
    pub tms: crate::tm::TmState,
    pub tmm: crate::tm::TmMain,
    pub ponder_cand: Move,
    pub rec5: tm::Rec5,
    last_pv: Vec<Move>,
    p: Params,
    pub tune: crate::tune::Tune,
    gp_mul: [[i32; 11]; 8],
    gpb: usize,
    phm: i32,
    draw: [i32; 2],
    t: &'static Tabs,
    pub verbose: bool,
    pub tcb: bool,
    pub sp: bool,
    pub sp_rewound: bool,
    se_b: i32,
    se_t: i32,
    pub lim: Limits,
    calls: i32,
    pub search_end: i64,
    pub mmd: i32,
    pub corr_kz: bool,
    mm_hit: u64,
    pub idx: usize,
    odd: i32,
    noise_off: u64,
    pub nthreads: usize,
    pub helpers: Vec<Box<Worker<'a>>>,
    pub infinite: bool,
    pub vote: bool,
    pub multi_pv: usize,
    mpv_k: usize,
    mpv_pass: i32,
    mpv_reuse: bool,
    mpv_top: Vec<i32>,
    pub root_only: Vec<Move>,
    pub all_legal: bool,
    pub skip_k: i32,
    pub dvo: [i32; 2],
    pub pv_iv: u64,
    pub last_pv_ms: u64,
    pub pv_sent: bool,
    held: Option<String>,
    pfp: crate::pf::PfProfile,
    #[cfg(feature = "gpstat")]
    pub gp_cnt: [u64; 8],
}

unsafe impl Send for Worker<'_> {}

#[macro_export]
macro_rules! tr {
    ($s:expr, $($a:tt)*) => {
    };
}

impl Drop for Worker<'_> {
    fn drop(&mut self) {
        unsafe { drop(Box::from_raw(std::ptr::slice_from_raw_parts_mut(self.stack, STACK_N))) };
    }
}

impl<'a> Worker<'a> {
    pub fn new_shared(net: std::sync::Arc<FastNet>, mb: usize) -> Worker<'a> {
        let nref: &'a FastNet = unsafe { &*std::sync::Arc::as_ptr(&net) };
        Self::build(nref, Some(net), TT::new(mb), Hist::new(), 0)
    }

    pub fn new_helper(&self, idx: usize) -> Worker<'a> {
        let arc = self._net_arc.clone();
        let nref: &'a FastNet = match &arc {
            Some(a) => unsafe { &*std::sync::Arc::as_ptr(a) },
            None => self.ev.net,
        };
        Self::build(nref, arc, self.tt.view(), Hist::new_helper(&self.h), idx)
    }

    pub fn new_helper_on(&self, idx: usize, net: std::sync::Arc<FastNet>, shared: Option<&Hist>) -> Worker<'a> {
        let h = match shared {
            Some(s) => Hist::new_helper(s),
            None => Hist::new(),
        };
        let nref: &'a FastNet = unsafe { &*std::sync::Arc::as_ptr(&net) };
        Self::build(nref, Some(net), self.tt.view(), h, idx)
    }

    fn build(net: &'a FastNet, net_arc: Option<std::sync::Arc<FastNet>>, tt: TT, h: Box<Hist>, idx: usize) -> Worker<'a> {
        let stack = Box::into_raw(vec![Stack::default(); STACK_N].into_boxed_slice()) as *mut Stack;
        Worker {
            pos: Position::new(),
            gap: Position::new(),
            ev: Evaluator::new(net),
            _net_arc: net_arc,
            ms: ABuf::large(2 * MAX_PLY as usize * MP_SLOT),
            tt,
            h,
            nodes: 0,
            stack,
            pv: vec![MOVE_NONE; PV_W * PV_W],
            pv_len: vec![0; PV_W],
            rm: Vec::new(),
            pv_idx: 0,
            root_depth: 0,
            root_delta: 1,
            root_delta_fd: FastDiv63::new(1),
            sel_depth: 0,
            completed_depth: 0,
            last_gap: -1,
            tms: crate::tm::TmState::default(),
            tmm: crate::tm::TmMain::new(VALUE_INF),
            ponder_cand: MOVE_NONE,
            rec5: tm::Rec5::default(),
            last_pv: Vec::new(),
            p: PARAMS,
            tune: crate::tune::Tune::default(),
            gp_mul: GP_MUL,
            gpb: 0,
            phm: 1024,
            draw: [0; 2],
            t: tabs(),
            verbose: false,
            tcb: false,
            sp: false,
            sp_rewound: false,
            lim: Limits::default(),
            calls: 0,
            search_end: 0,
            mmd: 320,
            corr_kz: true,
            mm_hit: 0,
            se_b: 92,
            se_t: 98,
            idx,
            odd: (idx & 1) as i32,
            noise_off: idx as u64 * 27,
            nthreads: 1,
            helpers: Vec::new(),
            infinite: false,
            vote: false,
            multi_pv: 1,
            mpv_k: 1,
            mpv_pass: 0,
            mpv_reuse: false,
            mpv_top: Vec::new(),
            root_only: Vec::new(),
            all_legal: false,
            skip_k: 0,
            dvo: [-33, -33],
            pv_iv: 0,
            last_pv_ms: 0,
            pv_sent: false,
            held: None,
            pfp: crate::pf::get(),
            #[cfg(feature = "gpstat")]
            gp_cnt: [0; 8],
        }
    }

    pub fn clear_hist(&mut self) {
        self.h.clear();
        for w in self.helpers.iter_mut() {
            w.h.clear();
        }
    }

    pub fn total_nodes(&self) -> u64 { self.nodes + (1..self.nthreads).map(|i| NODES_PUB[i].load(Relaxed)).sum::<u64>() }

    #[cfg(feature = "gpstat")]
    pub fn gp_report(&self) -> (usize, [u64; 8]) {
        let mut c = self.gp_cnt;
        for h in &self.helpers {
            for i in 0..8 {
                c[i] += h.gp_cnt[i];
            }
        }
        (self.ev.net.gp.stack(&self.pos).min(7), c)
    }

    fn prep_from(&mut self, m: &Worker<'a>) {
        self.pos.copy_from(&m.pos);
        self.ev.clear();
        self.ev.ple_max = m.ev.ple_max;
        (self.sp, self.sp_rewound, self.tcb, self.mmd, self.lim, self.dvo, self.corr_kz, self.tune, self.gp_mul) =
            (m.sp, m.sp_rewound, m.tcb, m.mmd, m.lim, m.dvo, m.corr_kz, m.tune, m.gp_mul);
        (self.multi_pv, self.skip_k, self.infinite) = (m.multi_pv, m.skip_k, m.infinite);
        self.root_only.clone_from(&m.root_only);
        self.all_legal = m.all_legal;
        self.tt.generation8 = m.tt.generation8;
        self.verbose = false;
        self.nthreads = m.nthreads;
        self.pfp = m.pfp;
        #[cfg(feature = "gpstat")]
        {
            self.gp_cnt = [0; 8];
        }
    }

    #[inline(always)]
    fn ensure_gp(&mut self, dirty: &mut bool) {
        if !*dirty {
            self.gpb = self.ev.net.gp.stack(&self.pos);
            self.phm = phase_mul(&self.p, self.pos.ply);
            *dirty = true;
        }
    }

    #[inline(always)]
    fn pk(&self, g: i32, v: i32) -> i32 {
        debug_assert_eq!(self.gpb, self.ev.net.gp.stack(&self.pos));
        debug_assert_eq!(self.phm, phase_mul(&self.p, self.pos.ply));
        let mut x = v as i64;
        if 991 & g != 0 {
            x = x * self.phm as i64 / 1024;
        }
        if g >= 512 {
            return x as i32;
        }
        (x * self.gp_mul[self.gpb.min(7)][g.trailing_zeros() as usize] as i64 / 1024) as i32
    }

    #[inline(never)]
    fn drop_threat(&self, m: Move) -> bool {
        let us = self.pos.side;
        let pt = mv_dropped(m);
        let v = VAL.capture[make_piece(us, pt) as usize];
        let hits = attacks(pt, us, mv_to(m), self.pos.occ()).and(self.pos.by_color[us ^ 1]).andnot(self.pos.by_type[KING as usize]);
        hits.into_iter().any(|s| VAL.capture[self.pos.piece_on(s) as usize] > v)
    }
    fn reduction_dt(&self, imp: bool, d: i32, mn: i32, dt: i32) -> i32 {
        debug_assert!(d >= 0 && (d as usize) < self.t.red.len());
        let rd = unsafe { *self.t.red.get_unchecked(d as usize) };
        let mut s = rd * self.t.red[mn.clamp(1, 599) as usize];
        if self.tune.lmr_mc_add != 0 {
            s = (s + (rd * self.tune.lmr_mc_add >> 10)).max(0);
        }
        if self.tune.red_mul != 1024 {
            s = (s as i64 * self.tune.red_mul as i64 / 1024) as i32;
        }
        s - dt + (!imp) as i32 * s * self.tune.red_not_imp / 512 + self.tune.red_base
    }

    #[inline(always)]
    fn evaluate(&mut self) -> i32 {
        debug_assert_eq!(self.gpb, self.ev.net.gp.stack(&self.pos));
        #[cfg(feature = "gpstat")]
        {
            self.gp_cnt[self.gpb.min(7)] += 1;
        }
        let v = self.ev.evaluate_st(&self.pos, self.gpb).score;
        tr!(self, "V {}", v);
        v
    }

    #[inline(always)]
    fn updm(&mut self, why: i32, i: usize, b: i32) {
        let _ = why;
        self.h.main.update(i, b, MAIN_D);
    }

    #[inline(always)]
    fn corr(&self, key: u64, f: usize) -> i32 { self.h.corr.get(self.h.c_idx(key, self.pos.side, f)) }

    #[inline(always)]
    unsafe fn correction_value(&self, ss: *const Stack) -> i32 {
        let st = self.pos.state();
        let pcv = self.corr(st.pawn_key, C_PAWN) as i64;
        let micv = self.corr(if self.corr_kz { self.pos.kz_key() } else { st.minor_key }, C_MINOR) as i64;
        let wnp = self.corr(st.nonpawn_key[WHITE], C_NPW) as i64;
        let bnp = self.corr(st.nonpawn_key[BLACK], C_NPB) as i64;
        let m1 = (*ss.sub(1)).cur;
        let (cnt, ccx) = if is_ok(m1) {
            let to = mv_to(m1);
            let i = pt_idx(self.pos.piece_on(to), to);
            let col = self.h.cont_corr.ptr().add(i);
            let cc = |k: usize| {
                let row = (*ss.sub(k)).cc;
                debug_assert!(row + i < PT_SIZE * PT_SIZE);
                std::sync::atomic::AtomicI16::from_ptr(col.add(row)).load(std::sync::atomic::Ordering::Relaxed) as i64
            };
            let c4 = cc(4);
            (cc(2) + c4 + c4 * 512 / 1024, (413 * cc(3) + 498 * cc(5) + 470 * cc(6) + 359 * cc(7)) / 1024)
        } else {
            (8, 0)
        };
        (self.tune.corr_pawn_w as i64 * pcv + self.tune.corr_minor_w as i64 * micv + self.tune.corr_np_w as i64 * (wnp + bnp) + self.tune.corr_cont_w as i64 * (cnt + ccx)) as i32
    }

    #[inline(always)]
    fn corr_extra(&self) -> i32 {
        let st = self.pos.state();
        4000 * self.corr(st.hand_key, C_HAND) + 3000 * self.corr(st.major_key, C_MAJOR)
    }

    unsafe fn update_corr(&mut self, ss: *const Stack, b: i32) {
        let us = self.pos.side;
        unsafe { std::hint::assert_unchecked(us < 2 && self.pos.king[0] <= SQ_NB && self.pos.king[1] <= SQ_NB); }
        let st = *self.pos.state();
        let mk = if self.corr_kz { self.pos.kz_key() } else { st.minor_key };
        let p = self.p;
        let h = &mut self.h;
        h.corr.update(h.c_idx(st.pawn_key, us, C_PAWN), b, CORR_D);
        h.corr.update(h.c_idx(mk, us, C_MINOR), b * p.cu_minor / 128, CORR_D);
        h.corr.update(h.c_idx(st.nonpawn_key[WHITE], us, C_NPW), b * 94 / 128, CORR_D);
        h.corr.update(h.c_idx(st.nonpawn_key[BLACK], us, C_NPB), b * 94 / 128, CORR_D);
        h.corr.update(h.c_idx(st.hand_key, us, C_HAND), b * p.hand_u / 128, CORR_D);
        h.corr.update(h.c_idx(st.major_key, us, C_MAJOR), b * p.major_u / 128, CORR_D);
        let m1 = (*ss.sub(1)).cur;
        if is_ok(m1) {
            let to = mv_to(m1);
            let i = pt_idx(self.pos.piece_on(to), to);
            h.cont_corr.update((*ss.sub(2)).cc + i, b * p.cu_cont2 / 128, CORR_D);
            h.cont_corr.update((*ss.sub(4)).cc + i, b * p.cu_cont4 / 128, CORR_D);
            for j in [3usize, 5, 6, 7] {
                if is_ok((*ss.sub(j)).cur) {
                    h.cont_corr.update((*ss.sub(j)).cc + i, b * p.cu_cont4 / 128, CORR_D);
                }
            }
        }
    }

    #[inline(always)]
    unsafe fn thr_at(&self, ss: *mut Stack, sq: Square) -> bool {
        if !(*ss).thr_ok {
            return self.pos.is_attacked(self.pos.side ^ 1, sq, self.pos.occ());
        }
        self.tih_map(ss).test(sq)
    }

    #[inline(always)]
    unsafe fn thr_known(&self, ss: *const Stack) -> Bb { if (*ss).thr_ok { (*ss).thr_bb } else { Bb::ALL } }

    #[inline(always)]
    unsafe fn att_sup(&self, ss: *const Stack) -> Bb {
        let p = ss.sub(1);
        if !(*p).thr_ok {
            return Bb::ALL;
        }
        let (t, m) = ((*p).thr_bb, (*p).cur);
        if is_ok(m) && !mv_is_drop(m) && t.test(mv_from(m)) {
            t | at!(crate::tables::ROOK_EMPTY, mv_from(m)) | at!(crate::tables::BISHOP_EMPTY, mv_from(m))
        } else {
            t
        }
    }

    unsafe fn tih_map(&self, ss: *mut Stack) -> Bb {
        if !(*ss).thr_ok {
            (*ss).thr_bb = attacks_all(&self.pos, self.pos.side ^ 1);
            (*ss).thr_ok = true;
        }
        (*ss).thr_bb
    }

    #[inline(always)]
    unsafe fn tih_prev(sp: *const Stack, m: Move) -> usize {
        if (*sp).thr_ok {
            tih((*sp).thr_bb, m)
        } else {
            0
        }
    }

    #[inline(always)]
    unsafe fn ph_prev_row(&self, _ss: *const Stack) -> usize {
        debug_assert!(self.pos.side < 2);
        std::hint::assert_unchecked(self.pos.side < 2);
        self.h.p_tab(ph_key(self.pos.state().pawn_key, self.pos.king[self.pos.side]))
    }

    unsafe fn upd_cont(&mut self, ss: *const Stack, pc: Piece, to: Square, bonus: i32) {
        let mut pos_cnt = 0usize;
        let ic = (*ss).in_check;
        let i0 = pt_idx(pc, to);
        for &(i, w) in CONT_W.iter() {
            if ic && i > 2 {
                break;
            }
            let sp = ss.sub(i);
            if is_ok((*sp).cur) {
                let offset = (*sp).cont + i0;
                let prev = self.h.cont.get(offset);
                pos_cnt += (prev > 0) as usize;
                let b = (bonus * w / 1024) * *CMHC_M.get_unchecked(pos_cnt) / 110 + 88 * (i < 2) as i32;
                self.h.cont.update_val(offset, prev, b, CONT_D);
            }
        }
    }

    unsafe fn uqh(&mut self, ss: *mut Stack, m: Move, b: i32) {
        let us = self.pos.side;
        unsafe { std::hint::assert_unchecked(us < 2 && self.pos.king[0] <= SQ_NB && self.pos.king[1] <= SQ_NB); }
        let t = tih(self.tih_map(ss), m);
        self.updm(1, Hist::main_idx(us, m, t), b * 981 / 1024);
        let ply = (*ss).ply;
        if ply < 5 {
            self.h.low_ply.update(ply as usize * 65536 + (m & 0xffff) as usize, b * 467 / 1024, LOWPLY_D);
        }
        let pc = (m >> 16) as Piece;
        let to = mv_to(m);
        self.upd_cont(ss, pc, to, b * 784 / 1024);
        let row = self.h.p_tab(ph_key(self.pos.state().pawn_key, self.pos.king[us ^ 1]));
        self.h.pawn.update(row + pt_idx(pc, to), b * (if b > 0 { 784 } else { 771 }) / 1024, PAWN_D);
    }

    #[allow(clippy::too_many_arguments)]
    unsafe fn update_all_stats(&mut self, ss: *mut Stack, best: Move, prev_sq: Square, quiets: &[Move], caps: &[Move], depth: i32, ttm: Move, pv: bool) {
        let mut bonus = (216 * depth - 90).min(1021) + 582 * (best == ttm) as i32 + (*ss.sub(1)).stat / 32;
        if !pv {
            bonus += (bonus as i64 * (quiets.len() + caps.len()) as i64 * 16 / 4096) as i32;
        }
        let malus = (842 * depth - 203).min(1894);
        if !self.pos.capture_stage(best) {
            let us = self.pos.side;
            unsafe { std::hint::assert_unchecked(us < 2 && self.pos.king[0] <= SQ_NB && self.pos.king[1] <= SQ_NB); }
            let tih_bb = self.tih_map(ss);
            let ply = (*ss).ply;
            let ph_row = self.h.p_tab(ph_key(self.pos.state().pawn_key, self.pos.king[us ^ 1]));
            let ic = (*ss).in_check;
            let mut ct = [(0usize, 0i32, 0i32); 6];
            let mut cn = 0usize;
            for &(i, w) in CONT_W.iter() {
                if ic && i > 2 {
                    break;
                }
                let sp = ss.sub(i);
                if is_ok((*sp).cur) {
                    ct[cn] = ((*sp).cont, w, 88 * (i < 2) as i32);
                    cn += 1;
                }
            }
            let apply_q = |s: &mut Self, m: Move, b: i32, next: Option<Move>| {
                #[cfg(target_arch = "x86_64")]
                if let Some(nm) = next {
                    let npc = (nm >> 16) as Piece;
                    let nto = mv_to(nm);
                    let ni = pt_idx(npc, nto);
                    let mh = s.h.main.ptr().add(Hist::main_idx(us, nm, 0)) as *const i8;
                    let ph = s.h.pawn.ptr().add(ph_row + ni) as *const i8;
                    let cp = s.h.cont.ptr();
                    core::arch::x86_64::_mm_prefetch::<{ core::arch::x86_64::_MM_HINT_T0 }>(mh);
                    core::arch::x86_64::_mm_prefetch::<{ core::arch::x86_64::_MM_HINT_T0 }>(ph);
                    for &(cbase, _, _) in ct.get_unchecked(..cn) {
                        core::arch::x86_64::_mm_prefetch::<{ core::arch::x86_64::_MM_HINT_T0 }>(cp.add(cbase + ni) as *const i8);
                    }
                }
                #[cfg(not(target_arch = "x86_64"))]
                let _ = next;
                let t = tih(tih_bb, m);
                s.updm(1, Hist::main_idx(us, m, t), b * 981 / 1024);
                if ply < 5 {
                    s.h.low_ply.update(ply as usize * 65536 + (m & 0xffff) as usize, b * 467 / 1024, LOWPLY_D);
                }
                let pc = (m >> 16) as Piece;
                let to = mv_to(m);
                let i0 = pt_idx(pc, to);
                let cb0 = b * 784 / 1024;
                let mut pos_cnt = 0usize;
                for &(cbase, w, add88) in ct.get_unchecked(..cn) {
                    let offset = cbase + i0;
                    pos_cnt += (s.h.cont.get(offset) > 0) as usize;
                    let cb = (cb0 * w / 1024) * (110 + (CMHC[pos_cnt] - 110) / 16) / 110 + add88;
                    s.h.cont.update(offset, cb, CONT_D);
                }
                s.h.pawn.update(ph_row + i0, b * (if b > 0 { 784 } else { 771 }) / 1024, PAWN_D);
            };
            apply_q(self, best, bonus * 949 / 1024, quiets.first().copied());
            let mut am = malus * 1092 / 1024;
            for (idx, &q) in quiets.iter().enumerate() {
                am = am * self.tune.malus_decay / 1024;
                apply_q(self, q, -am, quiets.get(idx + 1).copied());
            }
        } else {
            let to = mv_to(best);
            let i = Hist::cap_idx((best >> 16) as Piece, to, self.thr_at(ss, to), type_of(self.pos.piece_on(to)));
            self.h.update_capture(i, bonus * 1427 / 1024);
        }
        let pm = (*ss.sub(1)).cur;
        if prev_sq < SQ_NB && (*ss.sub(1)).mc == 1 + (*ss.sub(1)).tt_hit as i32 && !(self.pos.state().captured != NO_PIECE || rb_promo(pm)) {
            self.upd_cont(ss.sub(1), self.pos.piece_on(prev_sq), prev_sq, -malus * 713 / 1024);
        }
        for &c in caps {
            let to = mv_to(c);
            let i = Hist::cap_idx((c >> 16) as Piece, to, self.thr_at(ss, to), type_of(self.pos.piece_on(to)));
            self.h.update_capture(i, -malus * 1489 / 1024);
        }
    }

    #[inline(always)]
    unsafe fn do_move(&mut self, ss: *mut Stack, m: Move, gc: bool) { self.do_move_x::<false>(ss, m, gc) }

    #[inline(always)]
    unsafe fn do_move_x<const PF: bool>(&mut self, ss: *mut Stack, m: Move, gc: bool) {
        tr!(self, "M {:08x}", m);
        self.nodes += 1;
        let cap = self.pos.capture_stage(m);
        let pc = (m >> 16) as Piece;
        let to = mv_to(m);
        (*ss).cta = cap && self.thr_at(ss, to);
        let pfp = self.pfp;
        let skip_dup = PF && pfp.has(crate::pf::F_NODUP_CORR);
        if pfp.has(crate::pf::F_CCPF) {
            let h_c = pfp.corr;
            let i = pt_idx(pc, to);
            let ccp = self.h.cont_corr.ptr();
            if h_c == crate::pf::Hint::T0 {
                for k in 1..=6 {
                    if !skip_dup || (k != 1 && k != 3) {
                        crate::pf::emit_c::<{ crate::simd::_MM_HINT_T0 }, i16>(ccp.add((*ss.sub(k)).cc + i));
                    }
                }
            } else if h_c != crate::pf::Hint::Off {
                for k in 1..=6 {
                    if !skip_dup || (k != 1 && k != 3) {
                        crate::pf::emit(h_c, ccp.add((*ss.sub(k)).cc + i));
                    }
                }
            }
        }
        if !PF {
            self.tt.prefetch_h(pfp.tt, self.pos.key_after(m), self.pos.side ^ 1);
        }
        if (*ss).acc_defer {
            (*ss).acc_defer = false;
            self.ev.ensure(&self.pos);
        }
        self.pos.do_move_gc(m, gc);
        (*ss).cur = m;
        (*ss).cont = cont_tab((*ss).in_check, cap, pc, to);
        (*ss).cc = cc_tab(pc, to);
        if cfg!(feature = "ckvol") {
            let st: *const _ = self.pos.state();
            let side = self.pos.side;
            std::hint::assert_unchecked(side < 2);
            let mk = if self.corr_kz { std::ptr::read_volatile(&(*st).kz[side]) } else { std::ptr::read_volatile(&(*st).minor_key) };
            let k = [std::ptr::read_volatile(&(*st).pawn_key), mk, std::ptr::read_volatile(&(*st).nonpawn_key[WHITE]),
                std::ptr::read_volatile(&(*st).nonpawn_key[BLACK]), std::ptr::read_volatile(&(*st).hand_key), std::ptr::read_volatile(&(*st).major_key)];
            self.pf_corr_all(&k, side, true);
        } else {
            let mut k = self.pos.corr_keys();
            let side = self.pos.side;
            std::hint::assert_unchecked(side < 2);
            if self.corr_kz { k[C_MINOR] = self.pos.state().kz[side]; }
            self.pf_corr_all(&k, side, true);
        }
    }

    #[inline(always)]
    unsafe fn pf_corr_all(&self, k: &[u64; 6], cs: Color, has_kz: bool) {
        let p = self.h.corr.ptr();
        let h_c = self.pfp.corr;
        if h_c == crate::pf::Hint::T0 {
            for (f, &key) in k.iter().enumerate() {
                if !has_kz && f == C_MINOR && self.corr_kz { continue; }
                crate::pf::emit_c::<{ crate::simd::_MM_HINT_T0 }, i16>(p.add(self.h.c_idx(key, cs, f)));
            }
        } else if h_c != crate::pf::Hint::Off {
            for (f, &key) in k.iter().enumerate() {
                if !has_kz && f == C_MINOR && self.corr_kz { continue; }
                crate::pf::emit(h_c, p.add(self.h.c_idx(key, cs, f)));
            }
        }
    }

    #[inline(always)]
    unsafe fn pf_child(&self, m: Move) {
        debug_assert!(self.pos.side < 2);
        std::hint::assert_unchecked(self.pos.side < 2);
        let them = self.pos.side ^ 1;
        self.tt.prefetch_h(self.pfp.tt, self.pos.key_after(m), them);
        let mut k = self.pos.corr_keys_after(m);
        if self.corr_kz { k[C_MINOR] = self.pos.state().kz[them]; }
        self.pf_corr_all(&k, them, true);
    }

    #[inline(never)]
    #[cold]
    fn is_mated(&self) -> bool {
        let mut l = MoveList::new();
        gen_legal_noall(&self.pos, &mut l);
        l.len() == 0
    }

    #[cold]
    #[inline(never)]
    fn mm_probe(&mut self, k: u64, hit: bool, d: TTData) -> (bool, TTData) {
        let (sh, sd, _) = self.tt.probe(k ^ mm_salt(self.pos.ply, self.mmd), &self.pos);
        if !sh {
            return (hit, d);
        }
        let eval = if hit { d.eval } else { sd.eval };
        self.mm_hit += 1;
        (true, TTData { eval, proven: false, ..sd })
    }

    #[cold]
    #[allow(clippy::too_many_arguments)]
    fn mm_write(&self, k: u64, v: i32, pv: bool, b: u8, d: i32, m: Move, ev: i32) {
        let g = self.pos.ply;
        let sk = k ^ mm_salt(g, self.mmd);
        let (_, _, w) = self.tt.probe(sk, &self.pos);
        w.write(&self.tt, sk, v, pv, b, d, m, ev, self.tt.generation8);
        let _ = MM_SALT_MIN.fetch_min(g, Relaxed);
    }

    fn rep_value(&self, r: Rep, ply: i32) -> i32 {
        match r {
            Rep::Draw => {
                debug_assert!(self.pos.side < 2);
                unsafe { std::hint::assert_unchecked(self.pos.side < 2); }
                self.draw[self.pos.side] + value_draw(self.nodes)
            }
            Rep::Win => from_tt(VALUE_MATE, ply),
            Rep::Lose => from_tt(-VALUE_MATE, ply),
            Rep::Superior => from_tt(MAX_EVAL, ply),
            Rep::Inferior => from_tt(-MAX_EVAL, ply),
            Rep::None => VALUE_NONE,
        }
    }

    fn upcoming_rep(&self, ply: i32) -> bool {
        let st = self.pos.state();
        let end = 15.min(st.plies_from_null).min(ply - 1);
        if end < 3 {
            return false;
        }
        let us = self.pos.side;
        let bk = st.board_key;
        let hh = self.pos.hand[us ^ 1];
        let t = self.t;
        let rh = self.pos.rep_hand.as_ptr();
        let rb = self.pos.rep_bk.as_ptr();
        let sp = self.pos.sp;
        let mut i = 3;
        while i <= end {
            if unsafe { *rh.add(sp - i as usize) } == hh {
                let d = bk ^ unsafe { *rb.add(sp - i as usize) };
                if t.bloom[((d >> 46) & 1023) as usize] & (1u64 << ((d >> 40) & 63)) != 0 {
                    let mut j = (d & 0x7fff) as usize;
                    if t.ck_key[j] != d {
                        j = ((d >> 16) & 0x7fff) as usize;
                    }
                    if t.ck_key[j] == d {
                        let mv = t.ck_mv[j];
                        let pc = (mv >> 16) as Piece;
                        if color_of(pc) == us && self.upcoming_rep_hit(i, mv, pc) {
                            return true;
                        }
                    }
                }
            }
            i += 2;
        }
        false
    }

    #[cold]
    #[inline(never)]
    fn upcoming_rep_hit(&self, i: i32, mv: Move, pc: Piece) -> bool {
        let us = self.pos.side;
        let st = self.pos.state();
        let occ = self.pos.occ();
        let (mut a, mut b) = (mv_from(mv), mv_to(mv));
        if self.pos.piece_on(a) != pc {
            std::mem::swap(&mut a, &mut b);
        }
        if self.pos.piece_on(a) == pc && self.pos.piece_on(b) == NO_PIECE && attacks(type_of(pc), us, a, occ).test(b) {
            let skip = st.continuous_check[us ^ 1] < i + 1 && st.continuous_check[us] >= i - 1 && self.pos.gives_check(mv_normal(a, b, pc));
            if !skip {
                return true;
            }
        }
        false
    }

    #[inline(never)]
    unsafe fn check_drop_ext(&mut self, ss: *mut Stack, m: Move, us: Color, pc: Piece, to: Square, their_k: Square) -> bool {
        if !self.pos.see_ge_t(m, 0, self.thr_known(ss)) {
            return false;
        }
        let occ = (self.pos.occ() | Bb::sq(to)) & !Bb::sq(their_k);
        let att = attacks(type_of(pc), us, to, occ);
        let flights = KING_ATK[their_k] & !self.pos.by_color[us ^ 1] & !Bb::sq(to);
        let mut n_free = 0;
        for s in flights {
            if n_free >= 2 {
                break;
            }
            if !att.test(s) && !self.pos.is_attacked(us, s, occ) {
                n_free += 1;
            }
        }
        n_free <= 1
    }

    unsafe fn is_shuffling(&self, m: Move, ss: *const Stack) -> bool {
        if self.pos.capture_stage(m) || mv_is_drop(m) {
            return false;
        }
        if self.pos.state().plies_from_null <= 6 || (*ss).ply < 18 {
            return false;
        }
        let m2 = (*ss.sub(2)).cur;
        let m4 = (*ss.sub(4)).cur;
        if !is_ok(m2) || !is_ok(m4) || mv_is_drop(m2) || mv_is_drop(m4) {
            return false;
        }
        let pt = type_of(self.pos.piece_on(mv_from(m)));
        if pt == PAWN || pt == LANCE || pt == KNIGHT || mv_is_promote(m) || mv_is_promote(m2) || mv_is_promote(m4) {
            return false;
        }
        for k in 0..4 {
            if self.pos.st[self.pos.sp - k].captured != NO_PIECE {
                return false;
            }
        }
        if mv_to(m) != mv_from(m4) && mv_to(m2) != mv_from(m4) {
            return false;
        }
        mv_from(m) == mv_to(m2) && mv_from(m2) == mv_to(m4)
    }

    #[inline(always)]
    fn upd_pv(&mut self, dst: usize, m: Move, src: usize) {
        let n = self.pv_len[src];
        let (s, d) = (src * PV_W, dst * PV_W);
        self.pv[d] = m;
        self.pv.copy_within(s..s + n, d + 1);
        self.pv_len[dst] = n + 1;
    }

    unsafe fn search<const NT: u8>(&mut self, ss: *mut Stack, alpha: i32, beta: i32, depth: i32, cut: bool) -> i32 {
        if depth <= 0 {
            return if NT != NONPV { self.qsearch::<true, true>(ss, alpha, beta) } else { self.qsearch::<false, true>(ss, alpha, beta) };
        }
        self.search_body::<NT>(ss, alpha, beta, depth, cut)
    }

    #[inline(always)]
    fn check_time(&mut self) {
        self.calls -= 1;
        if self.calls <= 0 {
            self.check_time_slow();
        }
    }

    #[cold]
    #[inline(never)]
    fn check_time_slow(&mut self) {
        if self.idx != 0 {
            NODES_PUB[self.idx].store(self.nodes, Relaxed);
            self.calls = 512;
            return;
        }
        if let Some(p) = crate::pftune::tick(self.nodes) {
            self.pfp = p;
        }
        let e = now_ms() as i64 - START_MS.load(Relaxed) as i64;
        if !STOP.load(Relaxed) && self.held.is_some() && self.last_pv_ms + self.pv_iv <= e as u64 {
            println!("{}", self.held.take().unwrap());
            self.last_pv_ms = e as u64;
        }
        self.check_time_e(e);
    }

    fn check_time_e(&mut self, e: i64) {
        self.calls = if self.lim.nodes > 0 { (self.lim.nodes / 1024).clamp(1, 512) as i32 } else { 512 };
        if PONDER.load(Relaxed) {
            return;
        }
        self.ep_apply();
        let l = self.lim;
        let total_nodes = if self.completed_depth >= 1 && l.nodes > 0 { self.total_nodes() } else { 0 };
        match time_action(l.movetime, l.nodes, l.use_tm, l.maximum, self.completed_depth, total_nodes, self.search_end, STOP_ON_PH.load(Relaxed), e) {
            TimeAction::Stop => {
                STOP.store(true, Relaxed);
                ABORTED.store(true, Relaxed);
            }
            TimeAction::SetEnd => self.set_search_end(e),
            TimeAction::None => {}
        }
    }

    #[cold]
    fn ep_apply(&mut self) {
        if !EP_PEND.load(Relaxed) || !EP_PEND.swap(false, Relaxed) {
            return;
        }
        if let Some((l, t, s)) = EP_LIM.lock().unwrap().take() {
            self.lim = l;
            self.tms = t;
            STOP_ON_PH.store(false, Relaxed);
            println!("info string ep ponderhit clock {} optimum_ms={} maximum_ms={} minimum_ms={}", s, l.optimum, l.maximum, l.minimum);
        }
    }

    fn set_search_end(&mut self, e: i64) {
        let off = PH_MS.load(Relaxed) as i64 - START_MS.load(Relaxed) as i64;
        let t1 = e - off;
        let t2 = if self.lim.final_push { self.lim.minimum } else { self.lim.minimum - off };
        self.search_end = self.lim.round_up(t1.max(t2)) + off;
    }

    unsafe fn search_body<const NT: u8>(&mut self, ss: *mut Stack, mut alpha: i32, mut beta: i32, mut depth: i32, cut: bool) -> i32 {
        let mut gp = GpRestore {
            g: &mut self.gpb,
            p: &mut self.phm,
            g0: self.gpb,
            p0: self.phm,
            dirty: false,
        };
        let pv_node = NT != NONPV;
        let root = NT == ROOT;
        let ply = (*ss).ply;
        tr!(self, "N {} {} {} {} {} {} {:016x}", ply, if root { 'R' } else if pv_node { 'P' } else { 'N' }, depth, alpha, beta, cut as i32, self.pos.key());
        if (*ss).excluded == MOVE_NONE {
            (*ss).thr_ok = false;
        }
        depth = depth.min(MAX_PLY - 1);
        let all_node = !(pv_node || cut);
        let us = self.pos.side;
        unsafe { std::hint::assert_unchecked(us < 2 && self.pos.king[0] <= SQ_NB && self.pos.king[1] <= SQ_NB); }
        let alpha0 = alpha;
        if root && self.mpv_k > 1 {
            self.mpv_top.clear();
        }

        if !root {
            let dv = -self.draw[us ^ 1];
            if alpha < dv && self.upcoming_rep(ply) {
                alpha = dv + value_draw(self.nodes);
                if alpha >= beta {
                    if !self.pos.in_check() && (*ss).excluded == MOVE_NONE {
                        self.ensure_gp(&mut gp.dirty);
                        let cv = self.correction_value(ss) + self.corr_extra();
                        let ce = corrected(self.evaluate(), cv);
                        let b = ((alpha - ce) * depth * 13 / 128).clamp(-256, 256);
                        self.update_corr(ss, 1336 * b / 1024 * 1024 / 1024);
                    }
                    return alpha;
                }
            }
        }
        self.check_time();

        if pv_node {
            self.pv_len[ply as usize] = 0;
        }
        let in_check = self.pos.in_check();
        (*ss).in_check = in_check;
        let excluded = (*ss).excluded;
        if excluded == MOVE_NONE {
            (*ss).mate_thr = false;
            (*ss).acc_defer = false;
        }
        let prior_capture = self.pos.state().captured != NO_PIECE || rb_promo((*ss.sub(1)).cur);
        (*ss).mc = 0;
        (*ss).re_s = false;
        let mut bv = -VALUE_INF;
        (*ss).follow_pv = root
            || ((*ss.sub(1)).follow_pv && ((ply - 1) as usize) < self.last_pv.len() && (*ss.sub(1)).cur == self.last_pv[(ply - 1) as usize]);
        if pv_node && self.sel_depth < ply + 1 {
            self.sel_depth = ply + 1;
        }

        if !root {
            let r = self.pos.is_repetition(ply);
            if r != Rep::None {
                return self.rep_value(r, ply);
            }
            if STOP.load(Relaxed) || ply >= MAX_PLY {
                return self.draw[us] + value_draw(self.nodes);
            }
            if self.pos.ply > self.mmd {
                self.mm_hit += 1;
                return if self.is_mated() { mated_in(ply) } else { self.draw[us] + value_draw(self.nodes) };
            }
            alpha = alpha.max(mated_in(ply));
            beta = beta.min(mate_in(ply + 1));
            if alpha >= beta {
                return alpha;
            }
        }

        let pm = (*ss.sub(1)).cur;
        let prev_sq = if is_ok(pm) { mv_to(pm) } else { SQ_NB };
        let prior_red = (*ss.sub(1)).reduction;
        (*ss.sub(1)).reduction = 0;
        (*ss).stat = 0;
        (*ss.add(2)).cutoff = 0;
        (*ss.add(1)).prior_nmp = 0;

        let key = self.pos.tt_key();
        let (mut hit, mut tte, w) = self.tt.probe(key, &self.pos);
        let mm0 = self.mm_hit;
        if self.pos.ply >= MM_SALT_MIN.load(Relaxed) {
            (hit, tte) = self.mm_probe(key, hit, tte);
        }
        let gen = self.tt.generation8;
        (*ss).tt_hit = hit;
        let mut ttm = if root {
            self.rm[self.pv_idx].pv[0]
        } else if hit {
            tte.mv
        } else {
            MOVE_NONE
        };
        let tv = if hit { from_tt(tte.value, ply) } else { VALUE_NONE };
        if excluded == MOVE_NONE {
            (*ss).tt_pv = pv_node || (hit && tte.is_pv);
        }
        // Credit: KazApps
        if !pv_node
            && excluded == MOVE_NONE
            && hit
            && tte.proven
            && is_valid(tv)
            && (tte.bound & (if tv >= beta { BOUND_LOWER } else { BOUND_UPPER })) != 0
            && (tte.mv != MOVE_NONE || if tv > 0 { self.pos.declaration_win() != MOVE_NONE } else { self.is_mated() })
        {
            return tv;
        }
        let tt_cap = ttm != MOVE_NONE && self.pos.capture_stage(ttm);
        let their_k = self.pos.king[us ^ 1];
        debug_assert!(their_k < self.t.zone24.len());
        unsafe { std::hint::assert_unchecked(their_k < self.t.zone24.len()); }
        if !root && (!hit || tte.depth < 0) && excluded == MOVE_NONE && !in_check && (unsafe { *self.t.zone24.get_unchecked(their_k) } & self.pos.by_color[us]).any() {
            let m = mate_1ply_h(&self.pos, self.att_sup(ss));
            if m != MOVE_NONE {
                w.write_proven(&self.tt, key, to_tt(mate_in(ply + 1), ply), (*ss).tt_pv, BOUND_EXACT, (depth + 6).min(MAX_PLY - 1), m, VALUE_NONE, gen);
                return mate_in(ply + 1);
            }
        }
        if (ttm == MOVE_NONE || pv_node) && self.pos.declaration_win() != MOVE_NONE {
            if !root && excluded == MOVE_NONE {
                w.write_proven(&self.tt, key, to_tt(mate_in(ply + 1), ply), (*ss).tt_pv, BOUND_EXACT, (depth + 6).min(MAX_PLY - 1), MOVE_NONE, VALUE_NONE, gen);
            }
            return mate_in(ply + 1);
        }

        let tt_pf = self.pfp.has(crate::pf::F_TT_ENTRY) && !root && excluded == MOVE_NONE && ttm != MOVE_NONE;
        if tt_pf {
            self.pf_child(ttm);
        }

        let cv = self.correction_value(ss);
        let mut unadj = VALUE_NONE;
        let mut eval;
        let mut improving = false;
        if in_check {
            eval = (*ss.sub(2)).se;
            (*ss).se = eval;
        } else if excluded != MOVE_NONE {
            eval = (*ss).se;
            unadj = eval;
        } else if hit {
            unadj = tte.eval;
            if !is_valid(unadj) {
                self.ensure_gp(&mut gp.dirty);
                unadj = self.evaluate();
            } else {
                (*ss).acc_defer = true;
            }
            eval = corrected(unadj, cv + self.corr_extra());
            (*ss).se = eval;
            if is_valid(tv) && (tte.bound & (if tv > eval { BOUND_LOWER } else { BOUND_UPPER })) != 0 {
                eval = tv;
            }
        } else {
            let cx = self.corr_extra();
            self.ensure_gp(&mut gp.dirty);
            unadj = self.evaluate();
            eval = corrected(unadj, cv + cx);
            (*ss).se = eval;
            w.write(&self.tt, key, VALUE_NONE, (*ss).tt_pv, BOUND_NONE, DEPTH_UNSEARCHED, MOVE_NONE, unadj, gen);
        }
        let se_ok = is_valid((*ss).se);
        if !in_check && se_ok && is_valid((*ss.sub(2)).se) {
            improving = (*ss).se > (*ss.sub(2)).se;
        }
        tr!(self, "E {} {} {} {}", ply, (*ss).se, eval, cv);
        let static_diff = if se_ok && is_valid((*ss.sub(1)).se) {
            (*ss).se + (*ss.sub(1)).se
        } else {
            0
        };
        let opp_w = static_diff > 0;

        if prior_red >= 3 && !opp_w {
            depth += 1;
            let i = (*ss.sub(1)).rh_idx;
            debug_assert!(i < self.h.red.len());
            rh_bonus(self.h.red.get_unchecked_mut(i), -((prior_red - 3) * 100 + 80).min(800));
        }
        if prior_red >= 2 && depth >= 2 && { self.ensure_gp(&mut gp.dirty); static_diff > self.pk(256, 224) } {
            depth -= 1;
            let i = (*ss.sub(1)).rh_idx;
            debug_assert!(i < self.h.red.len());
            rh_bonus(self.h.red.get_unchecked_mut(i), 180);
        }

        if !pv_node
            && excluded == MOVE_NONE
            && tte.depth > depth - (tv <= beta) as i32
            && is_valid(tv)
            && (tte.bound & (if tv >= beta { BOUND_LOWER } else { BOUND_UPPER })) != 0
            && (cut == (tv >= beta) || depth > 4)
        {
            if ttm != MOVE_NONE && tv >= beta {
                if !tt_cap && self.pos.pseudo_legal_a(ttm, self.all_legal) {
                    self.uqh(ss, ttm, (69 * depth - 45).min(467));
                }
                if prev_sq < SQ_NB && (*ss.sub(1)).mc <= 4 && !prior_capture {
                    let ppc = self.pos.piece_on(prev_sq);
                    self.upd_cont(ss.sub(1), ppc, prev_sq, -1516);
                }
            }
            if depth >= 7 && ttm != MOVE_NONE && self.pos.pseudo_legal_a(ttm, self.all_legal) && self.pos.legal(ttm) && !is_decisive(tv) {
                self.pos.do_move(ttm);
                let k2 = self.pos.tt_key();
                let (h2, mut d2, _) = self.tt.probe(k2, &self.pos);
                if self.pos.ply >= MM_SALT_MIN.load(Relaxed) {
                    (_, d2) = self.mm_probe(k2, h2, d2);
                }
                self.pos.undo_move(ttm);
                if !is_valid(d2.value) {
                    return tv;
                }
                if (tv >= beta) == (-d2.value >= beta) {
                    return tv;
                }
            } else {
                return tv;
            }
        }
        if !pv_node
            && excluded == MOVE_NONE
            && hit
            && depth > 5
            && tte.depth > depth - (tv <= beta) as i32
            && is_valid(tv)
            && tte.bound != BOUND_EXACT
            && (tte.bound & (if tv >= beta { BOUND_UPPER } else { BOUND_LOWER })) != 0
        {
            w.penalize(&self.tt, key, 1);
        }
        self.ensure_gp(&mut gp.dirty);

        #[cfg(feature = "mslot")]
        let bufp = self.ms.ptr().add((ply as usize * 2 + (excluded != MOVE_NONE) as usize) * MP_SLOT);
        #[cfg(not(feature = "mslot"))]
        let mut buf: MaybeUninit<[ExtMove; MP_SLOT]> = MaybeUninit::uninit();
        #[cfg(not(feature = "mslot"))]
        let bufp = buf.as_mut_ptr() as *mut ExtMove;

        'pre: {
            if in_check {
                break 'pre;
            }
            if is_ok(pm) && !(*ss.sub(1)).in_check && !prior_capture {
                let ppc = self.pos.piece_on(prev_sq);
                let pg = if mv_is_promote(pm) { VAL.pro_diff[ppc as usize] * -6 / 64 } else { 0 };
                let ed = (-static_diff - pg).clamp(-self.tune.ed_lo, 230) + 44;
                if !mv_is_promote(pm) {
                    let t = Self::tih_prev(ss.sub(1), pm);
                    self.updm(2, Hist::main_idx(us ^ 1, pm, t), ed * 46 / 16);
                }
                if !hit && type_of(ppc) != PAWN {
                    let row = self.ph_prev_row(ss);
                    self.h.pawn.update(row + pt_idx(ppc, prev_sq), ed * 167 / 16, PAWN_D);
                }
            }

            if !pv_node && !cut && eval < alpha - self.pk(1, self.tune.razor_mul * depth) {
                let s0 = *ss;
                let rv = self.qsearch::<false, true>(ss, alpha, beta);
                if rv <= alpha + 1999 {
                    return rv;
                }
                (*ss).tt_hit = s0.tt_hit;
                (*ss).se = s0.se;
                (*ss).cur = s0.cur;
                (*ss).cont = s0.cont;
                (*ss).cc = s0.cc;
            }

            {
                let fmult = self.tune.rfp_mult * (539 + 485 * (depth.clamp(1, 10) - 1) / 9) / 1024 - 23 * (!(*ss).tt_hit) as i32;
                let mut fm = self.pk(2, fmult * depth - (2344 * improving as i32 + 328 * opp_w as i32) * fmult / 1024 + cv.abs() / 105362);
                let ho = hand_all(self.pos.hand[us ^ 1]);
                fm += fm * ho * 48 / 1024;
                if !(*ss).tt_pv
                    && depth < sfx_futd(eval.abs() + beta.abs())
                    && eval >= beta
                    && eval - fm - (if !prior_capture { (*ss.sub(1)).stat / 820 } else { 0 }) >= beta
                    && (ttm == MOVE_NONE || tt_cap)
                    && !is_loss(beta)
                    && !is_win(eval)
                {
                    return (2 * beta + eval) / 3;
                }
            }

            {
                let se_gate = ttm != MOVE_NONE
                    && depth >= SE_DMIN + (*ss).tt_pv as i32
                    && is_valid(tv)
                    && !is_decisive(tv)
                    && (tte.bound & BOUND_LOWER) != 0
                    && tte.depth >= depth - 3;
                let margin = self.pk(4, self.tune.nmp_margin - 23 * depth - 81 * improving as i32) + 40 * hand_np(self.pos.hand[us ^ 1])
                    - (if (*ss.add(1)).cutoff < 2 { 21 } else { 0 });
                if cut && !se_gate && (*ss).se + 50 * (*ss).prior_nmp >= beta + margin && excluded == MOVE_NONE && !is_loss(beta) {
                    let nmp_d = self.p.nmp_div_fd.div_signed(depth);
                    let r = self.p.nmp_base + nmp_d + tt_cap as i32 - self.odd;
                    (*ss).cur = MOVE_NULL;
                    (*ss).lat = 0;
                    (*ss).cta = false;
                    (*ss).cont = 0;
                    (*ss).cc = 0;
                    self.tt.prefetch(self.pos.key() ^ ZOB.side, self.pos.side ^ 1);
                    if (*ss).acc_defer {
                        (*ss).acc_defer = false;
                        self.ev.ensure(&self.pos);
                    }
                    self.pos.do_null_move();
                    (*ss.add(1)).lcp = ply + 1;
                    let nv = -self.search::<NONPV>(ss.add(1), -beta, -beta + 1, depth - r, false);
                    if self.p.mate_thr_r != 0 && is_loss(nv) {
                        (*ss).mate_thr = true;
                    }
                    self.pos.undo_null_move();
                    if nv >= beta {
                        (*ss).prior_nmp += (!is_win(nv)) as i32;
                        return if is_win(nv) { beta } else { nv };
                    } else if nv >= beta - 85 && depth >= 2 {
                        depth -= 1;
                    }
                }
            }

            improving |= (*ss).se >= beta;

            if !(*ss).follow_pv && !all_node && depth >= 6 && ttm == MOVE_NONE && prior_red <= 3 {
                {
                    depth -= 1;
                }
            }

            let pcb = beta + self.pk(8, self.tune.probcut_beta - 60 * improving as i32);
            if depth >= 3 && !is_decisive(beta) && !(is_valid(tv) && tv < pcb) {
                let mut mp = MovePicker::new_probcut(&self.pos, bufp, ttm, (pcb - (*ss).se).max(0), &*self.h, self.all_legal);
                let pcd = depth - 4 - improving as i32;
                let mut pc_la = MOVE_NONE;
                loop {
                    let m = mp.next_move(&self.pos);
                    if m == MOVE_NONE {
                        break;
                    }
                    if m == excluded || !self.pos.legal(m) {
                        continue;
                    }
                    let hit = m == pc_la;
                    pc_la = mp.peek();
                    if pc_la != MOVE_NONE {
                        self.tt.prefetch(self.pos.key_after(pc_la), us ^ 1);
                    }
                    if hit {
                        self.do_move_x::<true>(ss, m, true);
                    } else {
                        self.do_move(ss, m, true);
                    }
                    let mut v = -self.qsearch::<false, true>(ss.add(1), -pcb, -pcb + 1);
                    if v >= pcb && pcd > 0 {
                        (*ss.add(1)).lcp = (*ss).lcp;
                        v = -self.search::<NONPV>(ss.add(1), -pcb, -pcb + 1, pcd, !cut);
                    }
                    self.pos.undo_move(m);
                    if STOP.load(Relaxed) {
                        return 0;
                    }
                    if v >= pcb {
                        if excluded == MOVE_NONE {
                            if self.mm_hit == mm0 {
                                w.write(&self.tt, key, to_tt(v, ply), (*ss).tt_pv, BOUND_LOWER, (pcd + 1).max(DEPTH_NONE + 1), m, unadj, gen);
                            } else {
                                self.mm_write(key, to_tt(v, ply), (*ss).tt_pv, BOUND_LOWER, (pcd + 1).max(DEPTH_NONE + 1), m, unadj);
                            }
                        }
                        if !is_decisive(v) {
                            return v - (pcb - beta);
                        }
                    }
                }
            }
        }

        let pcb2 = beta + self.pk(8, 450);
        if (tte.bound & BOUND_LOWER) != 0 && tte.depth >= depth - 4 && tv >= pcb2 && !is_decisive(beta) && is_valid(tv) && !is_decisive(tv) {
            return pcb2;
        }

        let ch = [(*ss.sub(1)).cont, (*ss.sub(2)).cont, (*ss.sub(3)).cont, (*ss.sub(4)).cont];
        #[cfg(feature = "zyf")]
        let ttm_pick = if root { crate::zyf::safe_pick(&self.pos, ttm, &self.rm[self.pv_idx..], excluded) } else { ttm };
        #[cfg(not(feature = "zyf"))]
        let ttm_pick = ttm;
        let mut mp = MovePicker::new(&self.pos, bufp, ttm_pick, depth, &*self.h, ch, ply, &mut (*ss).thr_bb, &mut (*ss).thr_ok, self.all_legal);
        let mut ldt = self.root_delta_fd.div_signed((beta - alpha) * 835);
        if root && self.mpv_k > 1 {
            ldt = ldt.min(835);
        }
        let root_ord = root && self.mpv_k > 1;
        let mut root_i = 0usize;
        let mut root_lines = 0usize;
        if root_ord {
            while root_lines < self.rm.len() && self.rm[root_lines].score != -VALUE_INF {
                root_lines += 1;
            }
        }
        let lmr_corr = self.tune.lmr_corr_fd.div_abs(cv);
        let ph_row = self.h.p_tab(ph_key(self.pos.state().pawn_key, self.pos.king[us ^ 1]));
        let cont0 = ch[0];
        let cont1 = ch[1];
        let mut mc = 0;
        let mut quiets = [const { std::mem::MaybeUninit::<Move>::uninit() }; 32];
        let mut nq = 0;
        let mut caps = [const { std::mem::MaybeUninit::<Move>::uninit() }; 32];
        let mut nc = 0;
        let mut best = MOVE_NONE;
        let mut best_sc = 0;
        let mut v = -VALUE_INF;
        let mut la_mv = MOVE_NONE;
        let use_la = self.pfp.has(crate::pf::F_SEARCH_LA);

        loop {
            let m = if root_ord {
                let mut r = MOVE_NONE;
                if root_i == 0 {
                    root_i = 1;
                    if ttm_pick != MOVE_NONE && self.rm.iter().any(|x| x.pv[0] == ttm_pick) {
                        r = ttm_pick;
                    }
                }
                while r == MOVE_NONE && root_i <= root_lines {
                    let k = self.rm[root_i - 1].pv[0];
                    root_i += 1;
                    if k != ttm_pick {
                        r = k;
                    }
                }
                while r == MOVE_NONE {
                    let k = mp.next_move(&self.pos);
                    if k == MOVE_NONE {
                        break;
                    }
                    if k != ttm_pick && !self.rm[..root_lines].iter().any(|x| x.pv[0] == k) {
                        r = k;
                    }
                }
                r
            } else {
                mp.next_move(&self.pos)
            };
            if m == MOVE_NONE {
                break;
            }
            if m == excluded {
                continue;
            }
            if !self.pos.legal(m) {
                continue;
            }
            if root && !self.rm[self.pv_idx..].iter().any(|r| r.pv[0] == m) {
                continue;
            }
            mc += 1;
            (*ss).mc = mc;
            if root && self.mpv_reuse {
                let i = self.rm.iter().position(|r| r.pv[0] == m).unwrap();
                let (kp, ks) = (self.rm[i].keep, self.rm[i].score);
                if kp == self.mpv_pass - 1 && ks != -VALUE_INF && ks < beta {
                    v = ks;
                    if v <= alpha {
                        self.rm[i].score = -VALUE_INF;
                        continue;
                    }
                    self.rm[i].keep = self.mpv_pass;
                    self.mpv_raise(m, v, alpha0, beta, &mut bv, &mut best, &mut alpha, &mut depth, &mut ldt);
                    continue;
                }
            }
            let mut ext = 0;
            let cap = self.pos.capture_stage(m);
            let pc = (m >> 16) as Piece;
            let to = mv_to(m);
            let gc = self.pos.gives_check(m);
            let mut new_depth = depth - 1;
            let mut r = self.reduction_dt(improving, depth, mc, ldt) + 1176 * (*ss).tt_pv as i32;
            let mut cyf_sc = 0;
            let ti = pt_idx(pc, to);

            if !root && !is_loss(bv) {
                let lmp_n = (3 + depth * depth) >> (!improving as u32);
                if mc >= lmp_n {
                    mp.skip_quiet_moves();
                }
                let mut lmr_depth = new_depth - r / 1024;
                if cap || gc {
                    let chv = if cap { self.h.capture_score(Hist::cap_idx(pc, to, self.thr_at(ss, to), type_of(self.pos.piece_on(to)))) } else { 0 };
                    if !gc && lmr_depth < 8 {
                        let fv = (*ss).se
                            + self.pk(16, 226 + 331 * lmr_depth + 143 * chv / 1024)
                            + VAL.piece[self.pos.piece_on(to) as usize]
                            + (if mv_is_promote(m) { VAL.pro_diff[self.pos.piece_on(mv_from(m)) as usize] } else { 0 });
                        if fv <= alpha {
                            continue;
                        }
                    }
                    if !self.pos.see_ge_t(m, -self.pk(32, (259 * depth + chv * 42 / 1024).max(0)), self.thr_known(ss)) {
                        continue;
                    }
                } else if !(*ss).follow_pv || !pv_node {
                    let kz = unsafe { *self.t.zone24.get_unchecked(their_k) };
                    let mut hv = self.h.cont.get(cont0 + ti) * 947 / 1024 + self.h.cont.get(cont1 + ti) + self.h.pawn.get(ph_row + ti);
                    let keep = self.p.lose_threat != 0 && alpha > -WIN_TH && alpha < -self.p.lose_threat && kz.test(to);
                    if hv < -self.tune.hist_prune_mul * depth && !keep {
                        continue;
                    }
                    let t = tih(self.tih_map(ss), m);
                    hv += 40 * self.h.main.get(Hist::main_idx(us, m, t)) / 32;
                    lmr_depth += if self.tune.hist_lmr_div == 2117 {
                        let q = ((hv.unsigned_abs() as u64 * 4154980172u64) >> 43) as i32;
                        if hv < 0 { -q } else { q }
                    } else {
                        self.tune.hist_lmr_fd.div_signed(hv)
                    };
                    let fm = self.pk(16, 41 + 168 * (best == MOVE_NONE) as i32 + self.tune.quiet_fut_mul * lmr_depth + 90 * ((*ss).se > alpha) as i32);
                    let fv = (*ss).se + fm - 154 * fm / 1024;
                    if !in_check && lmr_depth < 20 && fv <= alpha && !keep {
                        let fv_ok = bv <= fv && !is_decisive(bv) && !is_win(fv);
                        if fv_ok {
                            bv = fv;
                        }
                        continue;
                    }
                    lmr_depth = lmr_depth.max(0);
                    let sdr_keep = mv_is_drop(m) && type_of(pc) == PAWN && kz.test(to);
                    let dr_t = if mv_is_drop(m) && self.drop_threat(m) { self.tune.drop_threat_see } else { 0 };
                    if !sdr_keep && !self.pos.see_ge_t(m, -self.pk(32, self.tune.see_quiet_mul * lmr_depth * lmr_depth) - dr_t, self.thr_known(ss)) {
                        continue;
                    }
                }
            }

            if !(tt_pf && m == ttm) && m != la_mv {
                self.tt.prefetch_h(self.pfp.tt, self.pos.key_after(m), us ^ 1);
            }
            if use_la {
                la_mv = mp.peek();
                if la_mv != MOVE_NONE {
                    self.pf_child(la_mv);
                    let i = pt_idx((la_mv >> 16) as Piece, mv_to(la_mv));
                    crate::pf::emit(self.pfp.corr, self.h.cont_corr.ptr().add((*ss.sub(1)).cc + i));
                    crate::pf::emit(self.pfp.corr, self.h.cont_corr.ptr().add((*ss.sub(3)).cc + i));
                }
            }

            if !root
                && m == ttm
                && excluded == MOVE_NONE
                && depth >= 6 + (*ss).tt_pv as i32
                && is_valid(tv)
                && !is_decisive(tv)
                && (tte.bound & BOUND_LOWER) != 0
                && tte.depth >= depth - 3
                && !self.is_shuffling(m, ss)
            {
                let mut sb = tv - self.pk(128, (self.se_b + self.se_t * ((*ss).tt_pv && !pv_node) as i32) * depth / 68);
                if tte.bound == BOUND_EXACT {
                    sb = tv - ((tv - sb) as i64 * 384 / 1024) as i32;
                }
                let mm = tv - sb;
                let hh = if cap {
                    self.h.capture_score(Hist::cap_idx(pc, to, self.thr_at(ss, to), type_of(self.pos.piece_on(to))))
                } else {
                    let t = tih(self.tih_map(ss), m);
                    self.h.main.get(Hist::main_idx(us, m, t)) + self.h.cont.get(cont0 + ti) + self.h.cont.get(cont1 + ti)
                };
                sb -= cclamp(hh * 1024 / (1024 * 1024), -mm, mm);
                let sd = new_depth / 2;
                (*ss).excluded = m;
                let lcp0 = (*ss).lcp;
                (*ss).lcp = ply;
                let cc0 = (*ss).cutoff;
                let sv = self.search::<NONPV>(ss, sb - 1, sb, sd, cut);
                (*ss).cutoff = cc0;
                (*ss).lcp = lcp0;
                (*ss).excluded = MOVE_NONE;
                if sv < sb {
                    let ca = cv.abs() / 221035;
                    let ttmh = self.h.tt_move as i32;
                    let deep = (ply > self.root_depth) as i32;
                    let xsc = 40 * ((self.completed_depth >= 16) as i32 + (self.completed_depth >= 20) as i32);
                    let dm = self.pk(128, -3 + 219 * pv_node as i32 - 243 * (!tt_cap) as i32 - ca - 797 * ttmh / 116517 - deep * 61 - xsc);
                    let tm = self.pk(128, 89 + 352 * pv_node as i32 - 219 * (!tt_cap) as i32 + 123 * (*ss).tt_pv as i32 - ca - deep * 52 - xsc);
                    ext = 1 + (sv < sb - dm) as i32 + (sv < sb - tm) as i32;
                    depth += 1;
                } else if sv >= beta && !is_decisive(sv) {
                    (*ss).cutoff = cc0 + 1;
                    if !in_check && sv > (*ss).se {
                        let b = ((sv - (*ss).se) * sd * 231 / 1024).clamp(-256, 256);
                        self.update_corr(ss, b);
                    }
                    upd(&mut self.h.tt_move, (-424 - 107 * depth).max(-3375), TTMH_D);
                    return sv - (sv - beta) * 412 / 1024;
                } else if sv > tv {
                    ttm = MOVE_NONE;
                } else if tv >= beta {
                    ext = -3;
                } else if cut {
                    ext = -2;
                }
            } else if !root
                && m == ttm
                && excluded == MOVE_NONE
                && !in_check
                && is_valid((*ss).se)
                && (*ss).se <= alpha - 22
                && is_valid(tv)
                && tte.bound == BOUND_LOWER
            {
                let two = !pv_node && !tt_cap && tte.depth >= depth - 3 && (*ss).se <= alpha - 39;
                ext = ext.max(1 + two as i32);
            }

            if ext < 1 && gc && mv_is_drop(m) && ply < 2 * self.root_depth && dist(to, their_k) <= 2 && self.check_drop_ext(ss, m, us, pc, to, their_k) {
                ext = 1;
            }

            let dead = !pv_node && depth == 1 && new_depth + ext <= 0;
            if !cap && !dead {
                self.tih_map(ss);
            }
            let dr_r = if mv_is_drop(m) && dist(to, their_k) <= 2 && self.pos.is_attacked(us, to, self.pos.occ()) { 1024 } else { 0 };
            let ns_ai_bad = !dead && !(*ss).tt_pv && in_check && mv_is_drop(m) && !gc && !self.pos.see_ge_t(m, 0, self.thr_known(ss));
            if !dead && depth >= 2 && mc > 1 {
                let rh_i = ((depth.min(63) * 2 + us as i32) * 81) as usize + to;
                #[cfg(target_arch = "x86_64")]
                unsafe {
                    core::arch::x86_64::_mm_prefetch::<{ core::arch::x86_64::_MM_HINT_T0 }>(self.h.red.as_ptr().add(rh_i) as *const i8);
                }
            }
            let n0 = self.nodes;
            (*ss).lat = (*ss.sub(1)).lat + (mc.max(1).ilog2() as i32 - 1).max(0);
            self.do_move_x::<true>(ss, m, gc);
            new_depth += ext;

            if !dead {
                if (*ss).tt_pv {
                    r -= self.tune.lmr_ttpv_sub
                        + pv_node as i32 * 1371
                        + (tv > alpha && tv != VALUE_NONE) as i32 * 505
                        + (tte.depth >= depth) as i32 * (714 + cut as i32 * 1181);
                }
                r += self.tune.lmr_base - mc * 13 - lmr_corr;
                if cut {
                    r += 3001 + 1529 * (ttm == MOVE_NONE) as i32;
                }
                if tt_cap {
                    r += 376;
                }
                let c1 = (*ss.add(1)).cutoff;
                if c1 > 1 {
                    r += 250 + 1050 * (c1 > 2) as i32 + 962 * all_node as i32;
                }
                if m == ttm && c1 <= 1 {
                    r -= 3362;
                    r = r.max(-10);
                }
                (*ss).stat = if cap {
                    let cp = self.pos.state().captured;
                    debug_assert!(cp < 32 && pc < 32);
                    std::hint::assert_unchecked(cp < 32 && pc < 32);
                    self.tune.stat_cap_mul * (VAL.piece[cp as usize] + if mv_is_promote(m) { VAL.pro_diff[pc as usize] } else { 0 }) / 128
                        + self.h.capture_score(Hist::cap_idx(pc, to, (*ss).cta, type_of(cp)))
                } else {
                    2004 * self.h.main.get(Hist::main_idx(us, m, tih((*ss).thr_bb, m))) / 1024 + self.h.cont.get(cont0 + ti) + self.h.cont.get(cont1 + ti)
                };
                r -= (*ss).stat * self.tune.lmr_stat_mul / 4096;
                if !cap && !is_decisive(alpha) && !mv_is_drop(m) {
                    r += 2 * (alpha - eval).clamp(-31, 44) / 4;
                }
                if ns_ai_bad {
                    r += 1024;
                }
                r -= dr_r;
                if (*ss).tt_pv && type_of(pc) == KING && !cap && (self.pos.by_color[us ^ 1] & unsafe { debug_assert!(mv_from(m) < SQ_NB); *self.t.zone24.get_unchecked(mv_from(m)) }).count() >= 3 {
                    r -= 1024;
                }
                if (*ss).mate_thr {
                    r -= self.p.mate_thr_r;
                }
                if !pv_node && depth >= 9 {
                    r += 96 * ((*ss).lat - 3).min(8);
                }
                if is_valid(tv) && tte.depth < depth {
                    r += 163;
                }
                if !pv_node && prior_red * 1024 > r + 414 {
                    r += 136;
                }
                r += ((self.nodes + self.noise_off) % 128) as i32 - 64;
                if all_node {
                    r += if (0..32).contains(&depth) {
                        let x = r * 249;
                        let q = ((x.unsigned_abs() as u128 * RECIP_LMR_ALL[depth as usize] as u128) >> 44) as i32;
                        if x < 0 { -q } else { q }
                    } else {
                        lmr_all_deep(r, depth)
                    };
                }
            }

            if depth >= 2 && mc > 1 {
                debug_assert_eq!(self.gpb, self.ev.net.gp.stack(&self.pos));
                let rh_i = ((depth.min(63) * 2 + us as i32) * 81) as usize + to;
                debug_assert!(rh_i < self.h.red.len());
                r += *self.h.red.get_unchecked(rh_i) as i32 * 1024 / 20480;
                r -= 128 * (ply - (*ss).lcp).clamp(0, 8);
                r += 261;
                r = (r as i64 * self.gp_mul[self.gpb.min(7)][10] as i64 / 1024) as i32;
                let mut dd = (new_depth - r / 1024).min(new_depth + 2).max(1) + pv_node as i32;
                if root && mc <= 4 && self.sp_rewound {
                    dd = dd.max(new_depth);
                }
                (*ss).reduction = new_depth - dd;
                (*ss).rh_idx = rh_i;
                (*ss.add(1)).lcp = ply + 1;
                (*ss).re_s = cyf_sc > 0;
                cyf_sc += 1;
                v = -self.search::<NONPV>(ss.add(1), -(alpha + 1), -alpha, dd, true);
                (*ss).reduction = 0;
                if v > alpha {
                    let sb = if root && self.mpv_k > 1 { alpha } else { bv };
                    new_depth += (dd < new_depth && v > bv + self.pk(256, 27)) as i32 - (v < sb + self.pk(256, 17)) as i32;
                    if new_depth > dd {
                        (*ss.add(1)).lcp = (*ss).lcp;
                        (*ss).re_s = cyf_sc > 0;
                        cyf_sc += 1;
                        v = -self.search::<NONPV>(ss.add(1), -(alpha + 1), -alpha, new_depth, !cut);
                    }
                    if v > alpha {
                        self.upd_cont(ss, pc, to, 611);
                    }
                }
            } else if !pv_node || mc > 1 {
                if ttm == MOVE_NONE {
                    r += 1044;
                }
                let fd = new_depth - (r > 3082) as i32 - (r > 1769 && new_depth > 2) as i32;
                (*ss.add(1)).lcp = if mc == 1 { (*ss).lcp } else { ply + 1 };
                (*ss).re_s = cyf_sc > 0;
                cyf_sc += 1;
                v = -self.search::<NONPV>(ss.add(1), -(alpha + 1), -alpha, fd, !cut);
            }
            if pv_node && (mc == 1 || v > alpha) {
                (*ss.add(1)).lcp = (*ss).lcp;
                self.pv_len[ply as usize] = 0;
                if m == ttm && ((is_valid(tv) && is_decisive(tv) && tte.depth > 0) || tte.depth > 1) {
                    new_depth = new_depth.max(1);
                }
                if root && self.mpv_k > 1 {
                    let i = self.rm.iter().position(|r| r.pv[0] == m).unwrap();
                    let (rp, ra, rq) = (self.rm[i].prev, self.rm[i].avg, self.rm[i].msq);
                    let (mut lo, mut hi) = (alpha, beta);
                    if rp != -VALUE_INF {
                        let d6 = self.pk(512, 9 + (self.idx % 8) as i32 + (rq.abs() / 5686) as i32);
                        let d6 = ((d6 as i64 * 1024 + 512) / 1024) as i32;
                        lo = alpha.max(ra - d6);
                        hi = beta.min(ra + d6);
                        if lo >= hi {
                            (lo, hi) = (alpha, beta);
                        }
                    }
                    (*ss).re_s = cyf_sc > 0;
                    cyf_sc += 1;
                    v = -self.search::<PVN>(ss.add(1), -hi, -lo, new_depth, false);
                    if v <= lo && lo > alpha && !STOP.load(Relaxed) {
                        self.pv_len[ply as usize] = 0;
                        (*ss).re_s = cyf_sc > 0;
                        cyf_sc += 1;
                        v = -self.search::<PVN>(ss.add(1), -(lo + 1), -alpha, new_depth, false);
                    } else if v >= hi && hi < beta && !STOP.load(Relaxed) {
                        self.pv_len[ply as usize] = 0;
                        (*ss).re_s = cyf_sc > 0;
                        cyf_sc += 1;
                        v = -self.search::<PVN>(ss.add(1), -beta, -(hi - 1), new_depth, false);
                    }
                } else {
                    (*ss).re_s = cyf_sc > 0;
                    cyf_sc += 1;
                    v = -self.search::<PVN>(ss.add(1), -beta, -alpha, new_depth, false);
                }
            }
            self.pos.undo_move(m);
            if STOP.load(Relaxed) {
                return 0;
            }

            if root {
                let sd = self.sel_depth;
                let i = self.rm.iter().position(|r| r.pv[0] == m).unwrap();
                let n = self.pv_len[0];
                let rmv = &mut self.rm[i];
                rmv.effort += self.nodes - n0;
                rmv.avg = if rmv.avg != -VALUE_INF { (v + rmv.avg) / 2 } else { v };
                let sq = v as i64 * v.abs() as i64;
                rmv.msq = if rmv.msq != -(VALUE_INF as i64) * (VALUE_INF as i64) { (sq + rmv.msq) / 2 } else { sq };
                rmv.keep = if v > alpha && v < beta { self.mpv_pass } else { 0 };
                if mc == 1 || v > alpha {
                    rmv.score = v;
                    rmv.usi_score = if v >= beta { beta } else if v <= alpha { alpha } else { v };
                    (rmv.lb, rmv.ub) = (v >= beta, v < beta && v <= alpha);
                    rmv.sel_depth = sd;
                    rmv.pv.truncate(1);
                    rmv.pv.extend_from_slice(&self.pv[..n]);
                    if mc > 1 && self.pv_idx == 0 && (self.mpv_k == 1 || v > bv) {
                        BMC[self.idx].fetch_add(1, Relaxed);
                    }
                } else {
                    rmv.score = -VALUE_INF;
                }
            }

            let kroot = root && self.mpv_k > 1;
            if kroot && !self.mpv_raise(m, v, alpha0, beta, &mut bv, &mut best, &mut alpha, &mut depth, &mut ldt) {
                (*ss).cutoff += ((ext < 2) || pv_node) as i32;
                break;
            }
            let inc = (v == bv && ply + 2 >= self.root_depth && ((self.nodes as i32) & 14) == 0 && !is_win(v.abs() + 1)) as i32;
            if !kroot && v + inc > bv {
                bv = v;
                if v + inc > alpha {
                    best = m;
                    best_sc = cyf_sc;
                    if pv_node && !root && v > alpha {
                        self.upd_pv(ply as usize - 1, m, ply as usize);
                    }
                    if v >= beta {
                        (*ss).cutoff += ((ext < 2) || pv_node) as i32;
                        break;
                    }
                    if depth > 2 && depth < 14 && !is_decisive(v) {
                        depth -= 2;
                    }
                    alpha = v;
                    ldt = self.root_delta_fd.div_signed((beta - alpha) * 835);
                }
            }
            if m != best && mc <= 32 {
                if cap {
                    caps[nc].write(m);
                    nc += 1;
                } else {
                    quiets[nq].write(m);
                    nq += 1;
                }
            }
        }

        if bv >= beta && !is_decisive(bv) && !is_decisive(alpha) {
            bv = if (0..127).contains(&depth) {
                FastDiv63::from_table(depth + 1, RECIP63[(depth + 1) as usize]).div_signed(bv * depth + beta)
            } else {
                bv_blend_deep(bv, depth, beta)
            };
        }
        if mc == 0 {
            bv = if excluded != MOVE_NONE { alpha } else { mated_in(ply) };
        } else if best != MOVE_NONE {
            let d2 = depth + (!in_check && (*ss).se <= bv) as i32;
            let qs = unsafe { std::slice::from_raw_parts(quiets.as_ptr() as *const Move, nq) };
            let cs = unsafe { std::slice::from_raw_parts(caps.as_ptr() as *const Move, nc) };
            self.update_all_stats(ss, best, prev_sq, qs, cs, d2, ttm, pv_node);
            if !root && best_sc > 1 && bv >= beta && !self.pos.capture_stage(best) {
                self.upd_cont(ss, (best >> 16) as Piece, mv_to(best), (233 * depth - 86).min(1550));
            }
            if !pv_node {
                let b = if best == ttm {
                    573
                } else if excluded != MOVE_NONE || ttm != MOVE_NONE {
                    -1290
                } else {
                    0
                };
                upd(&mut self.h.tt_move, b, TTMH_D);
            }
        } else if !prior_capture && prev_sq < SQ_NB {
            let s1 = &*ss.sub(1);
            let bs = (-128 - s1.stat / 71
                + (44 * depth).min(691)
                + 275 * (s1.mc > 10) as i32
                + 200 * (!in_check && bv <= (*ss).se - 155) as i32
                + 228 * (!s1.in_check && bv <= -s1.se - 73) as i32)
                .max(0);
            let sb2 = (195 * depth - 17).min(1749).wrapping_mul(bs);
            let ppc = self.pos.piece_on(prev_sq);
            self.upd_cont(ss.sub(1), ppc, prev_sq, sb2.wrapping_mul(218) / 16384);
            let t = Self::tih_prev(ss.sub(1), pm);
            self.updm(3, Hist::main_idx(us ^ 1, pm, t), sb2.wrapping_mul(292) / 32768);
            if type_of(ppc) != PAWN && !mv_is_promote(pm) {
                let row = self.ph_prev_row(ss);
                self.h.pawn.update(row + pt_idx(ppc, prev_sq), sb2.wrapping_mul(493) / 8192, PAWN_D);
            }
        } else if prior_capture && prev_sq < SQ_NB {
            let i = Hist::cap_idx(self.pos.piece_on(prev_sq), prev_sq, (*ss.sub(1)).cta, type_of(self.pos.state().captured));
            self.h.update_capture(i, 611);
        }

        if bv <= alpha {
            (*ss).tt_pv = (*ss).tt_pv || (*ss.sub(1)).tt_pv;
        }
        if excluded == MOVE_NONE && !(root && self.pv_idx != 0) {
            let b = if mc == 0 && !root {
                BOUND_EXACT
            } else if bv >= beta {
                BOUND_LOWER
            } else if pv_node && best != MOVE_NONE {
                BOUND_EXACT
            } else {
                BOUND_UPPER
            };
            let d = if mc != 0 { depth } else { (depth + 6).min(MAX_PLY - 1) };
            if self.mm_hit == mm0 {
                if mc == 0 && !root {
                    w.write_proven(&self.tt, key, to_tt(bv, ply), (*ss).tt_pv, b, d, best, unadj, gen);
                } else {
                    w.write(&self.tt, key, to_tt(bv, ply), (*ss).tt_pv, b, d, best, unadj, gen);
                }
            } else {
                self.mm_write(key, to_tt(bv, ply), (*ss).tt_pv, b, d, best, unadj);
            }
        }
        if !in_check && !(best != MOVE_NONE && self.pos.capture(best)) {
            let rce = if excluded != MOVE_NONE || unadj == VALUE_NONE { (*ss).se } else { corrected(unadj, self.correction_value(ss) + self.corr_extra()) };
            if (bv > rce) == (best != MOVE_NONE) {
                let b = (((bv - rce) * depth) as i64 * (if best != MOVE_NONE { self.tune.corr_upd_best } else { 208 }) as i64 / 2048).clamp(-256, 256) as i32;
                self.update_corr(ss, 1336 * b / 1024);
            }
        }
        bv
    }

    #[allow(clippy::too_many_arguments)]
    #[inline(never)]
    fn mpv_raise(&mut self, m: Move, v: i32, alpha0: i32, beta: i32, bv: &mut i32, best: &mut Move, alpha: &mut i32, depth: &mut i32, ldt: &mut i32) -> bool {
        let new1 = v > *bv;
        if new1 {
            *bv = v;
            if v > alpha0 {
                *best = m;
            }
        }
        if v <= *alpha {
            return true;
        }
        if v >= beta {
            return false;
        }
        let p = self.mpv_top.partition_point(|&x| x >= v);
        self.mpv_top.insert(p, v);
        let k = self.mpv_k;
        let a = if self.mpv_top.len() >= k { self.mpv_top[k - 1] } else { alpha0 };
        let a = a.max(alpha0).max(*bv - 32000);
        if a > *alpha {
            if *depth > 2 && *depth < 14 && !is_decisive(v) {
                *depth -= 2;
            }
            *alpha = a.min(beta - 1);
            *ldt = self.root_delta_fd.div_signed((beta - *alpha) * 835).min(835);
        }
        true
    }

    unsafe fn qsearch<const PV: bool, const RT: bool>(&mut self, ss: *mut Stack, alpha: i32, beta: i32) -> i32 {
        self.qsearch_body::<PV, RT>(ss, alpha, beta)
    }

    unsafe fn qsearch_body<const PV: bool, const RT: bool>(&mut self, ss: *mut Stack, mut alpha: i32, beta: i32) -> i32 {
        let mut gp = GpRestore {
            g: &mut self.gpb,
            p: &mut self.phm,
            g0: self.gpb,
            p0: self.phm,
            dirty: false,
        };
        let ply = (*ss).ply;
        tr!(self, "Q {} {} {} {} {:016x}", ply, if PV { 'P' } else { 'N' }, alpha, beta, self.pos.key());
        (*ss).thr_ok = false;
        let us = self.pos.side;
        unsafe { std::hint::assert_unchecked(us < 2 && self.pos.king[0] <= SQ_NB && self.pos.king[1] <= SQ_NB); }
        {
            let dv = -self.draw[us ^ 1];
            if alpha < dv && self.upcoming_rep(ply) {
                alpha = dv + value_draw(self.nodes);
                if alpha >= beta {
                    return alpha;
                }
            }
        }
        if PV {
            self.pv_len[ply as usize] = 0;
            self.pv_len[ply as usize - 1] = 0;
        }
        let in_check = self.pos.in_check();
        (*ss).in_check = in_check;
        let mut mc = 0;
        if PV && self.sel_depth < ply + 1 {
            self.sel_depth = ply + 1;
        }
        if RT {
            self.check_time();
            if STOP.load(Relaxed) {
                return 0;
            }
        }
        let r = self.pos.is_repetition(ply);
        if r != Rep::None {
            return self.rep_value(r, ply);
        }
        if ply >= MAX_PLY {
            return self.draw[us] + value_draw(self.nodes);
        }
        if self.pos.ply > self.mmd {
            self.mm_hit += 1;
            return if self.is_mated() { mated_in(ply) } else { self.draw[us] + value_draw(self.nodes) };
        }

        let key = self.pos.tt_key();
        let (mut hit, mut tte, w) = self.tt.probe(key, &self.pos);
        let mm0 = self.mm_hit;
        if !RT {
            hit = false;
        } else if self.pos.ply >= MM_SALT_MIN.load(Relaxed) {
            (hit, tte) = self.mm_probe(key, hit, tte);
        }
        let gen = self.tt.generation8;
        (*ss).tt_hit = hit;
        let ttm = if hit { tte.mv } else { MOVE_NONE };
        let tv = if hit { from_tt(tte.value, ply) } else { VALUE_NONE };
        let pv_hit = hit && tte.is_pv;
        if !PV
            && tte.depth >= DEPTH_QS
            && is_valid(tv)
            && (tte.bound & (if tv >= beta { BOUND_LOWER } else { BOUND_UPPER })) != 0
            && !(tte.proven && tte.mv == MOVE_NONE && (tv > 0 || !self.is_mated()))
        {
            return tv;
        }
        if self.pos.declaration_win() != MOVE_NONE {
            if RT {
                w.write_proven(&self.tt, key, to_tt(mate_in(ply + 1), ply), pv_hit, BOUND_EXACT, DEPTH_QS, MOVE_NONE, VALUE_NONE, gen);
            }
            return mate_in(ply + 1);
        }

        let mut bv;
        let fb;
        let mut se = VALUE_NONE;
        let mut unadj = VALUE_NONE;
        let qs_corr;
        if in_check {
            bv = -VALUE_INF;
            fb = -VALUE_INF;
            qs_corr = 0;
        } else {
            let cv = self.correction_value(ss) + self.corr_extra();
            qs_corr = cv;
            if hit {
                unadj = tte.eval;
                if !is_valid(unadj) || PV {
                    self.ensure_gp(&mut gp.dirty);
                    unadj = self.evaluate();
                }
                se = corrected(unadj, cv);
                (*ss).se = se;
                bv = se;
                if is_valid(tv) && !is_decisive(tv) && (tte.bound & (if tv > bv { BOUND_LOWER } else { BOUND_UPPER })) != 0 {
                    bv = tv;
                }
            } else {
                self.ensure_gp(&mut gp.dirty);
                unadj = self.evaluate();
                se = corrected(unadj, cv);
                (*ss).se = se;
                bv = se;
            }
            if bv >= beta {
                if !is_decisive(bv) {
                    bv = (bv * 512 + beta * 512) / 1024;
                }
                if !hit {
                    w.write(&self.tt, key, to_tt(bv, ply), false, BOUND_LOWER, DEPTH_UNSEARCHED, MOVE_NONE, unadj, gen);
                }
                return bv;
            }
            let qtheir_k = self.pos.king[us ^ 1];
            debug_assert!(qtheir_k < self.t.zone24.len());
            std::hint::assert_unchecked(qtheir_k < self.t.zone24.len());
            if !hit && (*self.t.zone24.get_unchecked(qtheir_k) & self.pos.by_color[us]).any() {
                let m = mate_1ply_h(&self.pos, self.att_sup(ss));
                if m != MOVE_NONE {
                    w.write_proven(&self.tt, key, to_tt(mate_in(ply + 1), ply), pv_hit, BOUND_EXACT, DEPTH_QS, m, unadj, gen);
                    return mate_in(ply + 1);
                }
            }
            if bv > alpha {
                alpha = bv;
            }
            self.ensure_gp(&mut gp.dirty);
            fb = se + self.pk(64, self.tune.qs_fut_base);
        }

        #[cfg(feature = "mslot")]
        let bufp = self.ms.ptr().add((ply as usize * 2 + ((*ss).excluded != MOVE_NONE) as usize) * MP_SLOT);
        #[cfg(not(feature = "mslot"))]
        let mut buf: MaybeUninit<[ExtMove; MP_SLOT]> = MaybeUninit::uninit();
        #[cfg(not(feature = "mslot"))]
        let bufp = buf.as_mut_ptr() as *mut ExtMove;
        let ch = [(*ss.sub(1)).cont, 0, 0, 0];
        let mut mp = MovePicker::new(&self.pos, bufp, ttm, DEPTH_QS, &*self.h, ch, ply, &mut (*ss).thr_bb, &mut (*ss).thr_ok, self.all_legal);
        let pm = (*ss.sub(1)).cur;
        let prev_sq = if is_ok(pm) { mv_to(pm) } else { SQ_NB };
        let mut best = MOVE_NONE;
        let mut la_mv = MOVE_NONE;
        let use_qs_la = self.pfp.has(crate::pf::F_QS_LA);
        loop {
            let m = mp.next_move(&self.pos);
            if m == MOVE_NONE {
                break;
            }
            if !self.pos.legal(m) {
                continue;
            }
            let gc = self.pos.gives_check(m);
            let cap = self.pos.capture_stage(m);
            mc += 1;
            let mut see_ok = false;
            let mut pfd = false;
            if !is_loss(bv) {
                if !gc && mv_to(m) != prev_sq && !is_loss(fb) {
                    if mc > 2 {
                        continue;
                    }
                    let fv = fb
                        + VAL.piece[self.pos.piece_on(mv_to(m)) as usize]
                        + (if mv_is_promote(m) { VAL.pro_diff[self.pos.piece_on(mv_from(m)) as usize] } else { 0 });
                    if fv <= alpha {
                        bv = bv.max(fv);
                        continue;
                    }
                    if m != la_mv {
                        self.tt.prefetch(self.pos.key_after(m), self.pos.side ^ 1);
                    }
                    pfd = true;
                    if !self.pos.see_ge_t(m, alpha - fb, self.thr_known(ss)) {
                        bv = bv.max(alpha.min(fb));
                        continue;
                    }
                    see_ok = alpha - fb >= -self.pk(32, 59);
                }
                if !cap {
                    continue;
                }
                self.ensure_gp(&mut gp.dirty);
                let thr = -self.pk(32, 59) + (if !in_check && is_valid(se) { (alpha - se) * 1024 / 8192 } else { 0 }) - (qs_corr.abs() / 131072).min(61);
                let thr = thr - self.h.capture_score(Hist::cap_idx((m >> 16) as Piece, mv_to(m), self.thr_at(ss, mv_to(m)), type_of(self.pos.piece_on(mv_to(m))))) / 48;
                if !(see_ok && alpha - fb >= thr) && !self.pos.see_ge_t(m, thr, self.thr_known(ss)) {
                    continue;
                }
            }
            let la_hit = m == la_mv;
            if use_qs_la {
                la_mv = mp.peek();
                if la_mv != MOVE_NONE {
                    self.tt.prefetch_h(self.pfp.tt, self.pos.key_after(la_mv), self.pos.side ^ 1);
                }
            }
            if pfd || la_hit {
                self.do_move_x::<true>(ss, m, gc);
            } else {
                self.do_move(ss, m, gc);
            }
            let v = -self.qsearch::<PV, RT>(ss.add(1), -beta, -alpha);
            self.pos.undo_move(m);
            if RT && STOP.load(Relaxed) {
                return 0;
            }
            if v > bv {
                bv = v;
                if v > alpha {
                    best = m;
                    if PV {
                        self.upd_pv(ply as usize - 1, m, ply as usize);
                    }
                    if v < beta {
                        alpha = v;
                    } else {
                        break;
                    }
                }
            }
        }

        if in_check && mc == 0 {
            return mated_in(ply);
        }
        if !is_decisive(bv) && bv > beta {
            bv = (bv * 512 + beta * 512) / 1024;
        }
        if bv >= beta && best != MOVE_NONE && self.pos.capture(best) {
            let to = mv_to(best);
            let i = Hist::cap_idx((best >> 16) as Piece, to, self.thr_at(ss, to), type_of(self.pos.piece_on(to)));
            self.h.update_capture(i, 100);
        }
        let b = if bv >= beta { BOUND_LOWER } else { BOUND_UPPER };
        if self.mm_hit == mm0 {
            w.write(&self.tt, key, to_tt(bv, ply), pv_hit, b, DEPTH_QS, best, unadj, gen);
        } else {
            self.mm_write(key, to_tt(bv, ply), pv_hit, b, DEPTH_QS, best, unadj);
        }
        bv
    }

    fn info_line(&self, depth: i32, ms: u64) -> String {
        let ms = ms.max(1);
        let (nodes, hf) = (self.total_nodes(), self.tt.hashfull(0));
        let mut out = Vec::new();
        for (i, r) in self.rm.iter().enumerate().take(self.multi_pv.max(1)) {
            let upd = r.score != -VALUE_INF;
            if depth == 1 && !upd && i > 0 {
                continue;
            }
            let (mut d, mut v) = if upd { (depth, r.usi_score) } else { ((depth - 1).max(1), r.prev) };
            if v == -VALUE_INF {
                v = 0;
            }
            let done = i == 0 && upd && STOP.load(Relaxed) && (r.lb || r.ub) && self.completed_depth >= 1 && !self.last_pv.is_empty()
                && r.pv[0] == self.last_pv[0] && r.pv.len() < self.last_pv.len() && r.prev != -VALUE_INF;
            if done {
                (d, v) = (self.completed_depth, r.prev);
            }
            let exact = done || !upd || (!r.lb && !r.ub);
            let bound = if exact { "" } else if r.lb { " lowerbound" } else { " upperbound" };
            let pv: Vec<String> = (if done { &self.last_pv } else { &r.pv }).iter().map(|&m| move_usi(m)).collect();
            let sd = if r.sel_depth != 0 { format!(" seldepth {}", r.sel_depth) } else { String::new() };
            out.push(format!(
                "info depth {}{} multipv {} score {}{} nodes {} nps {} hashfull {} time {} pv {}",
                d, sd, i + 1, score_usi(v), bound, nodes, nodes * 1000 / ms, hf, ms, pv.join(" ")
            ));
        }
        out.join("
")
    }

    pub fn print_info(&mut self, depth: i32, ms: u64) {
        self.held = None;
        println!("{}", self.info_line(depth, ms));
    }

    fn pace_pv(&mut self, depth: i32, last: bool) {
        let now = now_ms().saturating_sub(START_MS.load(Relaxed));
        if self.last_pv_ms + self.pv_iv <= now {
            self.print_info(depth, now);
            self.last_pv_ms = now;
            self.pv_sent = last;
        } else if !STOP.load(Relaxed) {
            self.held = Some(self.info_line(depth, now));
        }
    }

    pub fn go_opts(&mut self, max_depth: i32, continues_ponder: bool) {
        self.pos.bind_repetition_root();
        if !continues_ponder {
            self.tt.new_search();
        }
        INC_DEPTH.store(true, Relaxed);
        ABORTED.store(false, Relaxed);
        self.nthreads = self.helpers.len() + 1;
        for i in 0..self.nthreads {
            BMC[i].store(0, Relaxed);
            NODES_PUB[i].store(0, Relaxed);
        }
        if self.helpers.is_empty() {
            self.id(max_depth);
        } else {
            let mut hs = std::mem::take(&mut self.helpers);
            for h in hs.iter_mut() {
                h.prep_from(self);
            }
            {
                let _t: Vec<crate::pool::Ticket> = hs
                    .iter_mut()
                    .enumerate()
                    .map(|(k, h)| {
                        unsafe {
                            crate::pool::run(1 + k, move || {
                                h.id(max_depth);
                                NODES_PUB[h.idx].store(h.nodes, Relaxed);
                            })
                        }
                    })
                    .collect();
                self.id(max_depth);
                while !STOP.load(Relaxed) && (PONDER.load(Relaxed) || self.infinite) {
                    std::thread::sleep(std::time::Duration::from_millis(1));
                }
                STOP.store(true, Relaxed);
            }
            if self.vote && !self.rm.is_empty() {
                let b = self.best_thread(&hs, max_depth);
                if b != 0 {
                    std::mem::swap(&mut self.rm, &mut hs[b - 1].rm);
                    std::mem::swap(&mut self.last_pv, &mut hs[b - 1].last_pv);
                    self.completed_depth = hs[b - 1].completed_depth;
                    self.pv_sent = false;
                }
            }
            self.helpers = hs;
        }
        if !self.rm.is_empty() {
            self.tmm.best_prev = self.rm[0].score;
            self.tmm.best_prev_avg = self.rm[0].avg;
            self.tmm.last_game_ply = self.pos.ply;
            if !self.sp && self.rm[0].score.abs() < 30000 {
                WDL_V.store(self.rm[0].score.clamp(-3000, 3000), Relaxed);
                WDL_PLY.store(self.pos.ply, Relaxed);
            }
        }
    }

    fn best_thread(&self, hs: &[Box<Worker<'a>>], max_depth: i32) -> usize {
        let cands: Vec<(Move, i32, usize, bool)> = std::iter::once(self)
            .chain(hs.iter().map(|b| &**b))
            .map(|w| {
                let r = &w.rm[0];
                thread_cand(r.pv[0], r.score, r.pv.len(), r.lb, r.ub, w.completed_depth, max_depth)
            })
            .collect();
        select_best_thread(&cands)
    }

    fn id(&mut self, max_depth: i32) {
        let us = self.pos.side;
        unsafe { std::hint::assert_unchecked(us < 2 && self.pos.king[0] <= SQ_NB && self.pos.king[1] <= SQ_NB); }
        self.p.phm = [self.tune.phm0, self.tune.phm1, self.tune.phm2, self.tune.phm3];
        self.gp_mul = self.tune.gp_mul_table();
        if self.idx == 0 {
            self.tms.begin_go();
        }
        (self.se_b, self.se_t) = if self.tcb { (64, 71) } else { (92, 98) };
        let dvo = self.dvo;
        let draw_of = |c: usize| dvo[c] * 90 / 100;
        self.draw[us] = draw_of(us);
        self.draw[us ^ 1] = -draw_of(us);
        if us == WHITE && self.pos.ply == WDL_PLY.load(Relaxed) + 2 && !self.sp {
            let lv = WDL_V.load(Relaxed);
            let vcp = lv * 100 / 90;
            let dv = (dvo[WHITE] - 86 * vcp / (vcp.abs() + 157)) * 90 / 100;
            self.draw[us] = dv;
            self.draw[us ^ 1] = -dv;
            if self.verbose {
                println!("info string wdl link v {} draw {}", lv, dv);
            }
        }
        if self.sp_rewound {
            let me = us ^ 1;
            let dv = draw_of(me);
            self.draw[me] = dv;
            self.draw[us] = -dv;
            if self.verbose {
                println!("info string sp drawsign me={} draw {}", if me == BLACK { "b" } else { "w" }, dv);
            }
        }
        if self.idx == 0 {
            crate::pftune::begin();
        }
        self.pfp = crate::pf::get();
        self.h.low_ply.fill(80);
        self.nodes = 0;
        self.calls = 0;
        self.search_end = 0;
        #[cfg(feature = "gpstat")]
        {
            self.gp_cnt = [0; 8];
        }
        self.rec5 = tm::Rec5::default();
        unsafe {
            for i in 0..STACK_N {
                *self.stack.add(i) = Stack::default();
            }
            for i in 0..STACK_N - 7 {
                (*self.stack.add(7 + i)).ply = i as i32;
            }
            for i in 1..=7 {
                (*self.stack.add(7 - i)).se = VALUE_NONE;
            }
        }
        let mut ml = MoveList::new();
        gen_legal_noall(&self.pos, &mut ml);
        self.rm = (if self.root_only.is_empty() { ml.as_slice() } else { &self.root_only[..] })
            .iter()
            .map(|&m| RootMove { pv: vec![m], score: -VALUE_INF, prev: -VALUE_INF, avg: -VALUE_INF, msq: -(VALUE_INF as i64) * (VALUE_INF as i64), sel_depth: 0, effort: 0, usi_score: -VALUE_INF, lb: false, ub: false, keep: 0 })
            .collect();
        self.last_pv.clear();
        self.completed_depth = 0;
        if self.rm.is_empty() {
            return;
        }
        let mut fhr = 0;
        let mut sac = 0;
        let mpv = self.multi_pv.clamp(1, self.rm.len());
        if (self.tmm.last_game_ply - self.pos.ply) & 1 != 0 {
            if self.tmm.best_prev != VALUE_INF {
                self.tmm.best_prev *= -1;
            }
            if self.tmm.best_prev_avg != VALUE_INF {
                self.tmm.best_prev_avg *= -1;
            }
        }
        let mut iter_value = [if self.tmm.best_prev == VALUE_INF { 0 } else { self.tmm.best_prev }; 4];
        let mut iter_idx = 0usize;
        let (mut time_red, mut tot_bmc) = (1.0f64, 0.0f64);
        let mut lbmd = 0;
        let mut best_value = -VALUE_INF;
        let mut last_best: (Vec<Move>, i32) = (Vec::new(), -VALUE_INF);
        self.ponder_cand = MOVE_NONE;
        let mut start = 1;
        let mut skip_mv = MOVE_NONE;
        if self.skip_k > 0 {
            let (h, d, _) = self.tt.probe(self.pos.tt_key(), &self.pos);
            let it = if h && is_valid(d.value) { self.rm.iter().position(|r| r.pv[0] == d.mv) } else { None };
            let ponder = PONDER.load(Relaxed);
            let mpv_go = self.infinite && !ponder && mpv > 1;
            let mut seeds: Vec<(Move, i32, u8)> = Vec::new();
            if mpv_go && it.is_some() {
                for i in 0..self.rm.len() {
                    let m = self.rm[i].pv[0];
                    if m == d.mv {
                        continue;
                    }
                    self.pos.do_move(m);
                    let (ch, cd, _) = self.tt.probe(self.pos.key(), &self.pos);
                    self.pos.undo_move(m);
                    if ch && is_valid(cd.value) && cd.depth >= 1 {
                        let b = match cd.bound { BOUND_LOWER => BOUND_UPPER, BOUND_UPPER => BOUND_LOWER, b => b };
                        seeds.push((m, -from_tt(cd.value, 1), b));
                    }
                }
                if seeds.len() + 1 < mpv && self.verbose {
                    println!("info string ana skip off: multipv seeds {} < {}", seeds.len(), mpv - 1);
                }
            }
            if let Some(i) = it.filter(|_| d.depth - self.skip_k > 0 && (!mpv_go || seeds.len() + 1 >= mpv)) {
                start = d.depth - self.skip_k + 1;
                self.completed_depth = start - 1;
                skip_mv = d.mv;
                let r = self.rm.remove(i);
                self.rm.insert(0, r);
                let v = d.value;
                (self.rm[0].score, self.rm[0].usi_score, self.rm[0].prev) = (v, v, v);
                last_best = (self.rm[0].pv.clone(), v);
                if v.abs() < WIN_TH {
                    (self.rm[0].avg, self.rm[0].msq) = (v, v as i64 * v.abs() as i64);
                }
                if mpv_go {
                    for &(m, sv, b) in &seeds {
                        if let Some(r) = self.rm[1..].iter_mut().find(|r| r.pv[0] == m) {
                            (r.score, r.usi_score, r.prev, r.lb, r.ub) = (sv, sv, sv, b == BOUND_LOWER, b == BOUND_UPPER);
                            if sv.abs() < WIN_TH {
                                (r.avg, r.msq) = (sv, sv as i64 * sv.abs() as i64);
                            }
                        }
                    }
                    self.rm[1..].sort_by(|a, b| b.score.cmp(&a.score));
                }
                if self.verbose {
                    let tag = if ponder { "sp pskip" } else if self.infinite { "ana skip" } else { "sp skip" };
                    println!("info string {} tt_depth={} start={}", tag, d.depth, start);
                    if self.infinite && !ponder {
                        (self.rm[0].lb, self.rm[0].ub) = (d.bound == BOUND_LOWER, d.bound == BOUND_UPPER);
                        let now = now_ms().saturating_sub(START_MS.load(Relaxed));
                        self.print_info(start - 1, now);
                        self.last_pv_ms = now;
                    }
                }
            }
        }
        let ss = unsafe { self.stack.add(7) };
        for rd in start..=max_depth {
            if STOP.load(Relaxed) {
                break;
            }
            #[cfg(feature = "zyf")]
            if self.idx == 0 {
                crate::zyf::safe_refresh(&mut self.pos, &self.rm);
            }
            for r in self.rm.iter_mut() {
                r.prev = r.score;
            }
            tot_bmc /= 2.0;
            self.pv_sent = false;
            if !INC_DEPTH.load(Relaxed) {
                sac += 1;
            }
            self.root_depth = rd;
            self.mpv_k = if mpv > 1 { mpv } else { 1 };
            let passes = if self.mpv_k > 1 { 1 } else { mpv };
            for pi in 0..passes {
                self.pv_idx = pi;
                self.sel_depth = 0;
                self.phm = phase_mul(&self.p, self.pos.ply);
                self.gpb = self.ev.net.gp.stack(&self.pos);
                let mut delta = (self.pk(512, 9 + (self.idx % 8) as i32 + (self.rm[pi].msq.abs() / 5686) as i32) as i64 * 1297 / 1024) as i32;
                let avg = self.rm[pi].avg;
                let mut alpha = (avg - delta).max(-VALUE_INF);
                let mut beta = (avg + delta).min(VALUE_INF);
                let mut a1 = alpha;
                if self.mpv_k > 1 {
                    let mut lo = avg;
                    for j in 1..self.mpv_k {
                        lo = lo.min(self.rm[j].avg);
                    }
                    lo = lo.max(avg - 32000);
                    alpha = (lo - delta).max(-VALUE_INF);
                }
                let mut fhc = 0;
                if pi == 0 {
                    fhr = (fhr - 2).max(0);
                }
                loop {
                    let adj = (rd - fhc - fhr - 3 * (sac + 1) / 4).max(1);
                    self.root_delta = if self.mpv_k > 1 { (beta - alpha.max(a1)).max(1) } else { beta - alpha };
                    self.root_delta_fd = FastDiv63::new(self.root_delta.max(1));
                    self.mpv_pass += 1;
                    let bv = unsafe { self.search::<ROOT>(ss, alpha, beta, adj, false) };
                    self.mpv_reuse = false;
                    best_value = bv;
                    self.rm[pi..].sort_by(|a, b| b.score.cmp(&a.score).then(b.prev.cmp(&a.prev)));
                    if STOP.load(Relaxed) {
                        break;
                    }
                    if self.verbose && mpv == 1 && (bv <= alpha || bv >= beta) && self.nodes > 10_000_000 {
                        let now = now_ms().saturating_sub(START_MS.load(Relaxed));
                        if rd < 3 || self.last_pv_ms + self.pv_iv <= now {
                            self.print_info(rd, now);
                            self.last_pv_ms = now;
                        }
                    }
                    if bv <= alpha {
                        beta = alpha;
                        alpha = (bv - delta).max(-VALUE_INF);
                        a1 = alpha;
                        fhc = 0;
                        if self.idx == 0 {
                            STOP_ON_PH.store(false, Relaxed);
                        }
                    } else if bv >= beta {
                        if self.mpv_k == 1 {
                            alpha = (beta - delta).max(alpha);
                        } else {
                            a1 = (beta - delta).max(a1);
                            self.mpv_reuse = true;
                        }
                        beta = (bv + delta).min(VALUE_INF);
                        fhc += 1;
                    } else if self.mpv_k > 1 && self.rm[self.mpv_k - 1].score <= alpha && alpha > bv - 32000 {
                        alpha = (alpha - delta).max(-VALUE_INF);
                        self.mpv_reuse = true;
                    } else {
                        break;
                    }
                    delta += delta * 1187 / 3072;
                }
                if fhc > 0 && pi == 0 {
                    fhr = 6 * ((fhc + 1) / 2 + 2) / 32;
                }
                self.rm[..=pi].sort_by(|a, b| b.score.cmp(&a.score).then(b.prev.cmp(&a.prev)));
                if self.verbose && !STOP.load(Relaxed) && (pi + 1 == passes || self.nodes > 10_000_000) {
                    self.pace_pv(rd, pi + 1 == passes);
                }
                if STOP.load(Relaxed) {
                    self.held = None;
                    break;
                }
            }
            if STOP.load(Relaxed) {
                self.held = None;
                if ABORTED.load(Relaxed) && self.rm[0].score != -VALUE_INF && is_loss(self.rm[0].score) && !last_best.0.is_empty() {
                    self.pv_sent = false;
                    let lb = last_best.0[0];
                    if let Some(i) = self.rm.iter().position(|r| r.pv[0] == lb) {
                        let r = self.rm.remove(i);
                        self.rm.insert(0, r);
                    }
                    self.rm[0].pv = last_best.0.clone();
                    (self.rm[0].score, self.rm[0].usi_score) = (last_best.1, last_best.1);
                }
                break;
            }
            self.completed_depth = rd;
            if self.last_pv.is_empty() || self.rm[0].pv[0] != self.last_pv[0] {
                lbmd = rd;
            }
            if skip_mv != MOVE_NONE {
                if self.rm[0].pv[0] == skip_mv {
                    lbmd = 0;
                }
                skip_mv = MOVE_NONE;
            }
            self.last_pv = self.rm[0].pv.clone();
            if last_best.0.first() != Some(&self.rm[0].pv[0]) {
                lbmd = rd;
            }
            last_best = (self.rm[0].pv.clone(), self.rm[0].score);
            #[cfg(feature = "zyf")]
            if self.idx == 0 {
                crate::zyf::iteration(&mut self.pos, &self.rm, rd);
            }
            let (mate_hi, mate_lo) = if mpv == 1 { (best_value, best_value) } else { (self.rm[mpv - 1].score, self.rm[0].score) };
            if mate_hi >= WIN_TH && (VALUE_MATE - mate_hi + 2) * 5 / 2 < rd {
                break;
            }
            if mate_lo <= -WIN_TH && (mate_lo + VALUE_MATE + 2) * 5 / 2 < rd {
                break;
            }
            if self.idx != 0 {
                continue;
            }
            if self.rm[0].pv.len() > 1 {
                self.ponder_cand = self.rm[0].pv[1];
            }
            for i in 0..self.nthreads {
                tot_bmc += BMC[i].swap(0, Relaxed) as f64;
            }
            if !PONDER.load(Relaxed) {
                self.ep_apply();
            }
            if self.lim.use_tm && !STOP.load(Relaxed) && !STOP_ON_PH.load(Relaxed) && self.search_end == 0 {
                let k = &self.lim.tk;
                let n_eff = self.rm[0].effort * 100000 / self.nodes.max(1);
                let prev_avg = self.tmm.best_prev_avg;
                let fe = (k[tm::FE_ITER] as f64 / 1000.0).mul_add(
                    (iter_value[iter_idx] - best_value) as f64,
                    (k[tm::FE_AVG] as f64 / 1000.0).mul_add(tm::fe_rise((prev_avg - best_value) as f64), k[tm::FE_BASE] as f64 / 1000.0),
                ) / 100.0;
                let fe = fe.clamp(k[tm::FE_LO] as f64 / 10000.0, k[tm::FE_HI] as f64 / 10000.0);
                if rd == 10 && prev_avg < best_value {
                    println!("info string cyf_tm ferise d={} fe={}", prev_avg - best_value, crate::ple::g6(fe));
                }
                let kk = k[tm::TR_K] as f64 / 10000.0;
                let center = lbmd as f64 + k[tm::TR_CENTER] as f64 / 100.0;
                time_red = 0.723 + 0.79 / (1.104 + crate::ple::crt::exp(-kk * (rd as f64 - center)));
                let reduction = (1.455 + self.tmm.prev_tr) / (2.2375 * time_red);
                let bmi = 1.04 + k[tm::INST_COEF] as f64 / 10000.0 * tot_bmc / self.nthreads as f64;
                let hbe = if rd >= 10 && n_eff >= 92425 { k[tm::HIGH_EFF] as f64 / 1000.0 } else { 1.0 };
                let mut total = self.lim.optimum as f64 * fe * reduction * bmi * hbe;
                if self.rm.len() == 1 {
                    total = total.min(502.0);
                }
                let r5 = &mut self.rec5;
                (r5.n, r5.tt, r5.fe, r5.red, r5.bmi, r5.hbe, r5.bmc) = (r5.n + 1, total, fe, reduction, bmi, hbe, tot_bmc / self.nthreads as f64);
                let e = now_ms() as i64 - START_MS.load(Relaxed) as i64;
                if e as f64 > total.min(self.lim.maximum as f64) {
                    r5.stop = if PONDER.load(Relaxed) { 3 } else if total < self.lim.maximum as f64 { 1 } else { 2 };
                    (r5.stop_ms, r5.stop_d) = (e, rd);
                    if PONDER.load(Relaxed) {
                        STOP_ON_PH.store(true, Relaxed);
                    } else {
                        self.set_search_end(e);
                    }
                } else {
                    INC_DEPTH.store(PONDER.load(Relaxed) || e as f64 <= total * 0.503, Relaxed);
                }
            }
            iter_value[iter_idx] = best_value;
            iter_idx = (iter_idx + 1) & 3;
            if self.idx == 0 && rd >= 6 && !is_decisive(best_value) {
                self.tms.note_iter_cp(100 * best_value / 90);
            }
            let e = now_ms() as i64 - START_MS.load(Relaxed) as i64;
            self.check_time_e(e);
        }
        self.tmm.prev_tr = time_red;
    }

    pub fn root_gap(&mut self) -> (i32, i32, i32) {
        const CLIP: i32 = 3000;
        let fen = self.pos.sfen();
        self.gap.copy_from(&self.pos);
        self.gap.set_sfen(&fen).unwrap();
        std::mem::swap(&mut self.pos, &mut self.gap);
        self.ev.clear();
        self.sel_depth = 0;
        let ss = unsafe {
            for i in 0..STACK_N {
                *self.stack.add(i) = Stack::default();
            }
            for i in 0..STACK_N - 7 {
                (*self.stack.add(7 + i)).ply = i as i32;
            }
            for i in 1..=7 {
                (*self.stack.add(7 - i)).se = VALUE_NONE;
            }
            self.stack.add(7)
        };
        let mut ml = MoveList::new();
        gen_legal_noall(&self.pos, &mut ml);
        let (mut b1, mut b2, mut n) = (-VALUE_INF, -VALUE_INF, 0);
        unsafe {
            (*ss).in_check = self.pos.in_check();
            for &m in ml.as_slice() {
                self.do_move(ss, m, true);
                let v = -self.qsearch::<true, false>(ss.add(1), -VALUE_INF, if b2 == -VALUE_INF { VALUE_INF } else { -b2 });
                self.pos.undo_move(m);
                n += 1;
                if v > b1 {
                    b2 = b1;
                    b1 = v;
                } else if v > b2 {
                    b2 = v;
                }
            }
        }
        let cp = |v: i32| {
            if v == -VALUE_INF {
                -CLIP
            } else if v.abs() >= WIN_TH {
                if v > 0 { CLIP } else { -CLIP }
            } else {
                (100 * v / 90).clamp(-CLIP, CLIP)
            }
        };
        std::mem::swap(&mut self.pos, &mut self.gap);
        (n, cp(b1), cp(b2))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TimeAction {
    None,
    Stop,
    SetEnd,
}

#[allow(clippy::too_many_arguments)]
#[inline]
fn time_action(
    movetime: i64,
    nodes: u64,
    use_tm: bool,
    maximum: i64,
    completed_depth: i32,
    total_nodes: u64,
    search_end: i64,
    stop_on_ph: bool,
    e: i64,
) -> TimeAction {
    if (movetime > 0 && e >= movetime) || (completed_depth >= 1 && nodes > 0 && total_nodes >= nodes) || (search_end != 0 && search_end <= e) {
        TimeAction::Stop
    } else if search_end == 0 && use_tm && (e > maximum || stop_on_ph) {
        TimeAction::SetEnd
    } else {
        TimeAction::None
    }
}

#[inline]
fn thread_cand(mv: Move, score: i32, pv_len: usize, lb: bool, ub: bool, completed_depth: i32, max_depth: i32) -> (Move, i32, usize, bool) {
    let sc = if completed_depth > max_depth { -VALUE_INF } else { score };
    let proved = !lb && !ub && (completed_depth >= 1 || !is_loss(sc));
    (mv, sc, pv_len, proved)
}

fn select_best_thread(cands: &[(Move, i32, usize, bool)]) -> usize {
    let min = cands.iter().map(|c| c.1).filter(|&sc| sc != -VALUE_INF).fold(VALUE_NONE, i32::min);
    let mut votes: std::collections::HashMap<Move, i64> = std::collections::HashMap::new();
    for &(mv, sc, _, _) in cands {
        if sc != -VALUE_INF {
            *votes.entry(mv).or_insert(0) += (sc - min + 14) as i64;
        }
    }
    let mut b = 0;
    for i in 0..cands.len() {
        let (bm, bs, bpvl, bex) = cands[b];
        let (nm, ns, npvl, nex) = cands[i];
        if ns == -VALUE_INF {
            continue;
        }
        if bs == -VALUE_INF {
            b = i;
            continue;
        }
        let (bv, nv) = (*votes.get(&bm).unwrap_or(&i64::MIN), *votes.get(&nm).unwrap_or(&i64::MIN));
        let (bpw, npw) = (bex && is_win(bs), nex && is_win(ns));
        let (bpl, npl) = (bex && is_loss(bs), nex && is_loss(ns));
        if bpw {
            if npw && ns > bs {
                b = i;
            }
        } else if bpl {
            if npl && ns < bs {
                b = i;
            }
        } else if npw || npl || (!is_loss(ns) && (nv > bv || (nv == bv && npvl > bpvl))) {
            b = i;
        }
    }
    b
}

