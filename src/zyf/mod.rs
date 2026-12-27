macro_rules! at { ($a:expr, $i:expr) => { *$a.get_unchecked(($i) as usize) }; ($a:expr, $i:expr, $j:expr) => { *$a.get_unchecked(($i) as usize).get_unchecked(($j) as usize) };
    ($a:expr, $i:expr, $j:expr, $k:expr) => { *$a.get_unchecked(($i) as usize).get_unchecked(($j) as usize).get_unchecked(($k) as usize) }; }
macro_rules! atm { ($a:expr, $i:expr) => { *$a.get_unchecked_mut(($i) as usize) }; ($a:expr, $i:expr, $j:expr) => { *$a.get_unchecked_mut(($i) as usize).get_unchecked_mut(($j) as usize) };
    ($a:expr, $i:expr, $j:expr, $k:expr) => { *$a.get_unchecked_mut(($i) as usize).get_unchecked_mut(($j) as usize).get_unchecked_mut(($k) as usize) }; }

pub mod pos;
pub mod gen;
pub mod probe;
pub mod table;
pub mod search;
pub mod len;
pub mod svc;

use crate::tables::ZOB;
use crate::types::*;
use std::sync::Once;
use svc::{Found, Job, K_CAND, K_PV, K_ROOT};

pub fn big_alloc(n: usize) -> *mut u8 {
    crate::lp::alloc(n).unwrap_or_else(|| match std::alloc::Layout::from_size_align(n.max(1), 4096) {
        Ok(l) => unsafe { std::alloc::alloc_zeroed(l) },
        Err(_) => std::ptr::null_mut(),
    })
}

#[cfg(windows)]
pub fn phys_ram_bytes() -> u64 {
    extern "system" {
        fn GlobalMemoryStatusEx(m: *mut [u64; 8]) -> i32;
    }
    let mut m = [0u64; 8];
    m[0] = 64;
    if unsafe { GlobalMemoryStatusEx(&mut m) } != 0 { m[1] } else { 8 << 30 }
}
#[cfg(unix)]
pub fn phys_ram_bytes() -> u64 {
    extern "C" {
        fn sysconf(name: i32) -> std::ffi::c_long;
    }
    let (pages, size) = if cfg!(target_os = "linux") { (85, 30) } else { (200, 29) };
    let (n, b) = unsafe { (sysconf(pages), sysconf(size)) };
    if n > 0 && b > 0 { n as u64 * b as u64 } else { 8 << 30 }
}
#[cfg(not(any(windows, unix)))]
pub fn phys_ram_bytes() -> u64 { 0 }

static INIT: Once = Once::new();

pub fn init() {
    INIT.call_once(|| {
        pos::set_yo_keys(&ZOB.psq, &ZOB.hand, ZOB.side);
        pos::init_tables();
    });
}

pub fn set_hash_mb(mb: i32) { table::HASH_MB.store(mb.max(16) as i64, Relaxed) }

pub fn stop(on: bool) { table::STOP.store(on as _, Relaxed) }

static GO_MATE: std::sync::Mutex<Option<std::thread::JoinHandle<()>>> = std::sync::Mutex::new(None);

pub fn go_mate_join(stop_it: bool) {
    let h = GO_MATE.lock().unwrap().take();
    if let Some(h) = h {
        if stop_it {
            stop(true);
        }
        let _ = h.join();
        stop(false);
    }
}

pub fn go_mate_start(sfen: String, ms: i64) {
    go_mate_join(true);
    init();
    if svc::running() {
        svc::pause_join();
    }
    let h = std::thread::Builder::new()
        .name("go-mate".into())
        .stack_size(256 << 20)
        .spawn(move || {
            for l in svc::go_mate(&sfen, ms).lines() {
                println!("{l}");
            }
        })
        .expect("go mate thread");
    *GO_MATE.lock().unwrap() = Some(h);
}

use crate::position::Position;
use crate::search::{RootMove, MAX_PLY, VALUE_INF, VALUE_MATE};
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicI64, AtomicU64, Ordering::Relaxed};
use std::sync::Mutex;

const MATE_TH: i32 = VALUE_MATE - MAX_PLY;

#[derive(Clone, Copy, Debug)]
pub struct Cfg {
    pub mate_enable: bool,
    pub service: bool,
    pub hash_mb: i32,
    pub mate_threads: i32,
    pub share: i32,
    pub defense: bool,
    pub np: bool,
    pub tonshi: i32,
    pub tes_ms: i32,
    pub go_jobs: i32,
    pub job_nodes: i64,
    pub job_ms: i32,
    pub cands: i32,
    pub pv_plies: i32,
    pub min_depth: i32,
    pub def_jobs: i32,
    pub def_ms: i32,
    pub def_nodes: i64,
    pub safe_order: bool,
}
pub const PROD: Cfg = Cfg {
    mate_enable: true,
    service: true,
    hash_mb: 256,
    mate_threads: 0,
    share: 2,
    defense: true,
    np: true,
    tonshi: 1,
    tes_ms: 40,
    go_jobs: 8,
    job_nodes: 100_000,
    job_ms: 50,
    cands: 3,
    pv_plies: 6,
    min_depth: 6,
    def_jobs: 16,
    def_ms: 200,
    def_nodes: 1_000_000,
    safe_order: true,
};

pub const OPT_NAMES: [&str; 19] = [
    "Cyf_Mate_Enable", "Cyf_Zyf_Service", "Cyf_Mate_Hash", "Cyf_Mate_Threads", "Cyf_Zyf_Share", "Cyf_Zyf_Defense", "Cyf_Zyf_NP",
    "Cyf_Zyf_Tonshi_Switch", "Pyf_TM_Tesuki_Ms", "Cyf_Zyf_Go_Jobs", "Cyf_Zyf_Job_Nodes", "Cyf_Zyf_Job_Ms", "Cyf_Zyf_Cands",
    "Cyf_Zyf_PV_Plies", "Cyf_Zyf_Min_Depth", "Cyf_Zyf_Defense_Jobs", "Cyf_Zyf_Defense_Ms", "Cyf_Zyf_Defense_Nodes",
    "Cyf_Zyf_Safe_Order",
];

static CFG: Mutex<Cfg> = Mutex::new(PROD);
static MATE: AtomicI32 = AtomicI32::new(0);
static ARMED: AtomicBool = AtomicBool::new(false);
static RESERVED: AtomicBool = AtomicBool::new(false);
static LATCHED: AtomicBool = AtomicBool::new(false);
static GO_GEN: AtomicU64 = AtomicU64::new(0);
static PH_MS: AtomicI64 = AtomicI64::new(0);

struct Go {
    gen: u64,
    active: bool,
    armed: bool,
    replays: u32,
    supplied: i32,
    def_supplied: i32,
    cand_sent: Vec<u16>,
    results: Vec<Found>,
    tonshi: bool,
}
static GO: Mutex<Go> = Mutex::new(Go { gen: 0, active: false, armed: false, replays: 0, supplied: 0, def_supplied: 0, cand_sent: Vec::new(), results: Vec::new(), tonshi: false });

fn cfg() -> Cfg { *CFG.lock().unwrap() }
fn m16(m: Move) -> u16 { m as u16 }

pub fn pos_from_cyf(src: &Position) -> pos::Pos {
    const ZT: [u8; 16] = [0, 1, 2, 3, 4, 6, 7, 5, 8, 9, 10, 11, 12, 13, 14, 0];
    init();
    let mut p = pos::Pos::empty();
    for yo_sq in 0..81usize {
        let pc = src.board[yo_sq];
        if pc != 0 {
            let z_sq = (yo_sq % 9) * 9 + (8 - yo_sq / 9);
            p.b[z_sq] = ZT[(pc & 15) as usize] | (pc & 16);
        }
    }
    p.side = src.side as i32;
    for c in 0..2usize {
        let h = src.hand[c];
        for yo_pt in 1..=7u8 {
            p.hand[c][ZT[yo_pt as usize] as usize] = hand_count(h, yo_pt) as u8;
        }
    }
    p.refresh();
    debug_assert_eq!(p.yo_key(), src.key());
    p
}
fn service_active(c: &Cfg) -> bool { c.service && c.mate_enable && MATE.load(Relaxed) > 0 }
fn lanes(c: &Cfg) -> usize { if MATE.load(Relaxed) == 2 && c.defense { 2 } else { 1 } }

pub fn isready(threads: usize, get: impl Fn(&str) -> Option<String>) {
    init();
    let mut c = PROD;
    {
        let b = |n: usize, d: bool| get(OPT_NAMES[n]).map(|v| v.trim().eq_ignore_ascii_case("true")).unwrap_or(d);
        let i = |n: usize, d: i64| get(OPT_NAMES[n]).and_then(|v| v.trim().parse::<i64>().ok()).unwrap_or(d);
        c.mate_enable = b(0, c.mate_enable);
        c.service = b(1, c.service);
        c.hash_mb = i(2, c.hash_mb as i64).clamp(16, 65536) as i32;
        c.mate_threads = i(3, 0).clamp(0, 64) as i32;
        c.share = i(4, c.share as i64).clamp(0, 2) as i32;
        c.defense = b(5, c.defense);
        c.np = b(6, c.np);
        c.tonshi = i(7, c.tonshi as i64).clamp(0, 2) as i32;
        c.tes_ms = i(8, c.tes_ms as i64).clamp(0, 2000) as i32;
        c.go_jobs = i(9, c.go_jobs as i64).clamp(0, 64) as i32;
        c.job_nodes = i(10, c.job_nodes).clamp(1, 100_000_000);
        c.job_ms = i(11, c.job_ms as i64).clamp(1, 60000) as i32;
        c.cands = i(12, c.cands as i64).clamp(0, 16) as i32;
        c.pv_plies = i(13, c.pv_plies as i64).clamp(0, 32) as i32;
        c.min_depth = i(14, c.min_depth as i64).clamp(1, 64) as i32;
        c.def_jobs = i(15, c.def_jobs as i64).clamp(0, 64) as i32;
        c.def_ms = i(16, c.def_ms as i64).clamp(1, 60000) as i32;
        c.def_nodes = i(17, c.def_nodes).clamp(1, 1_000_000_000);
        c.safe_order = b(18, c.safe_order);
    }
    *CFG.lock().unwrap() = c;
    let mate = svc::budget(threads as i32, c.mate_enable && c.service, c.mate_threads, c.share, if c.defense { 2 } else { 1 });
    MATE.store(mate, Relaxed);
    if !RESERVED.load(Relaxed) && c.mate_enable {
        set_hash_mb(c.hash_mb.max(16));
        if mate >= 1 {
            svc::pause_join();
            svc::reserve();
            LATCHED.store(true, Relaxed);
        }
        RESERVED.store(true, Relaxed);
        println!(
            "info string zyf_reserve: Zyfamate threads={}{} hash={}MB",
            mate,
            if LATCHED.load(Relaxed) { "" } else { " tables deferred" },
            c.hash_mb
        );
    }
}

pub fn arm_check(gp: f64) {
    if !ARMED.load(Relaxed) && cfg().mate_enable && gp >= 0.5 {
        ARMED.store(true, Relaxed);
    }
}
pub fn disarm() { ARMED.store(false, Relaxed); }
pub fn cancel() { svc::set_cancelled(true) }
pub fn ponderhit() {
    let ph = PH_MS.load(Relaxed);
    svc::set_deadline(if ph > 0 { svc::now_us() + ph * 1000 } else { 0 })
}

#[allow(clippy::too_many_arguments)]
pub fn go_start(pos: &Position, replay: bool, ponder: bool, movetime: i64, use_tm: bool, optimum: i64, maximum: i64, elapsed_ms: i64) {
    let c = cfg();
    def_clear();
    svc::set_cancelled(false);
    let ms = if ponder { 0 } else if movetime > 0 { movetime } else if use_tm { maximum } else { 0 };
    svc::set_deadline(if ms > 0 { svc::now_us() + (ms - elapsed_ms).max(0) * 1000 } else { 0 });
    PH_MS.store(if ponder && use_tm { maximum } else { 0 }, Relaxed);
    if !replay {
        GO_GEN.fetch_add(1, Relaxed);
    }
    if !service_active(&c) {
        return;
    }
    let hint = if ponder || !use_tm { 0 } else { optimum };
    if ARMED.load(Relaxed) {
        set_hash_mb(c.hash_mb.max(16));
        svc::pause_join();
        svc::root_reset();
        let tl = if hint > 0 { (hint as f64 * 3.0 / 1000.0).clamp(0.05, 60.0) } else { 60.0 };
        let mut g = GO.lock().unwrap();
        go_begin(&mut g, &c, true);
        let secs = if lanes(&c) == 2 { tl } else { tl.min((c.job_ms.max(1) as f64 / 1000.0).min((tl / 12.0).max(0.001))) };
        let key = pos.key();
        if g.replays > 0 {
            svc::forget(key);
        }
        svc::submit(Job {
            key, gen: g.gen, sfen: String::new(), pos: Some(Box::new(pos_from_cyf(pos))),
            priority: 1e9, secs, nodes: 1_000_000_000, deadline_us: svc::deadline(), root_move: 0, kind: K_ROOT, ply: 0,
        });
    } else {
        let mut g = GO.lock().unwrap();
        go_begin(&mut g, &c, false);
    }
}

fn go_begin(g: &mut Go, c: &Cfg, armed: bool) {
    svc::start(lanes(c));
    svc::pause_join();
    let gen = GO_GEN.load(Relaxed);
    if !(g.gen != 0 && g.gen == gen) {
        *g = Go { gen, active: false, armed: false, replays: 0, supplied: 0, def_supplied: 0, cand_sent: Vec::new(), results: Vec::new(), tonshi: false };
    } else {
        g.replays += 1;
    }
    g.active = true;
    g.armed |= armed;
    svc::begin_go(g.gen);
}

fn to_cp(v: i32) -> i32 { 100 * v / 90 }

pub fn iteration(pos: &mut Position, rm: &[RootMove], depth: i32) {
    let mut g = GO.lock().unwrap();
    if !g.active {
        return;
    }
    g.results.extend(svc::drain());
    let c = cfg();
    if !g.armed || depth < c.min_depth || rm.is_empty() || rm[0].pv.is_empty() {
        return;
    }
    let defense = service_active(&c) && lanes(&c) == 2;
    let gen = g.gen;
    let dl = svc::deadline();
    let (cand_nodes, cand_secs) = if defense { (c.def_nodes.max(1), c.def_ms.max(1)) } else { (c.job_nodes.max(1), c.job_ms.max(1)) };
    let mk = |pos: &Position, key: u64, kind: u8, ply: i32, root_move: u16, priority: f64| -> Job {
        let (nodes, ms) = if kind == K_CAND { (cand_nodes, cand_secs) } else { (c.job_nodes.max(1), c.job_ms.max(1)) };
        Job {
            key, gen, sfen: String::new(), pos: Some(Box::new(pos_from_cyf(pos))),
            priority, secs: ms as f64 / 1000.0, nodes, deadline_us: dl, root_move, kind, ply: ply as i8,
        }
    };
    if defense && g.def_supplied < c.def_jobs {
        let m = rm[0].pv[0];
        let rmv = m16(m);
        if !g.cand_sent.contains(&rmv) && pos.pseudo_legal_s::<true>(m) && pos.legal(m) {
            pos.do_move(m);
            let ck = pos.key();
            let (skip, cached) = svc::precheck_or_cache(gen, ck, K_CAND, 1, rmv, dl);
            let sub = if skip {
                cached
            } else {
                svc::submit(mk(pos, ck, K_CAND, 1, rmv, 3.0))
            };
            pos.undo_move(m);
            if sub {
                g.def_supplied += 1;
                g.cand_sent.push(rmv);
            }
        }
    }
    if g.supplied >= c.go_jobs && !(defense && g.def_supplied < c.def_jobs) {
        return;
    }
    let us = pos.side;
    let rs = rm[0].score;
    let cp = if rs.abs() == VALUE_INF { 0 } else if rs.abs() < MATE_TH { to_cp(rs) } else if rs > 0 { 30000 } else { -30000 };
    let mut jobs: Vec<Job> = Vec::new();
    let pv = &rm[0].pv;
    let best = m16(pv[0]);
    let plies = pv.len().min(c.pv_plies.max(0) as usize).min(32);
    let mut done = 0;
    for k in 0..plies {
        let m = pv[k];
        if m == MOVE_NONE || !pos.pseudo_legal_s::<true>(m) || !pos.legal(m) {
            break;
        }
        pos.do_move(m);
        done += 1;
        if k + 1 >= 2 && g.supplied < c.go_jobs {
            let ck = pos.key();
            let ply_i = k as i32 + 1;
            let (skip, cached) = svc::precheck_or_cache(gen, ck, K_PV, ply_i as i8, best, dl);
            if cached {
                g.supplied += 1;
            } else if !skip {
                let ours = pos.side == us;
                let lean = ((if ours { cp } else { -cp }) as f64 / 1500.0).clamp(-1.0, 1.0);
                jobs.push(mk(pos, ck, K_PV, ply_i, best, 2.0 + lean - 0.05 * (k + 1) as f64));
            }
        }
    }
    for k in (0..done).rev() {
        pos.undo_move(pv[k]);
    }
    for (i, r) in rm.iter().enumerate().take(c.cands.max(0) as usize) {
        let Some(&m) = r.pv.first() else { continue };
        let rmv = m16(m);
        if g.cand_sent.contains(&rmv) || !pos.pseudo_legal_s::<true>(m) || !pos.legal(m) {
            continue;
        }
        if defense && g.def_supplied >= c.def_jobs {
            continue;
        }
        if !defense && g.supplied >= c.go_jobs {
            continue;
        }
        pos.do_move(m);
        let ck = pos.key();
        let (skip, cached) = svc::precheck_or_cache(gen, ck, K_CAND, 1, rmv, dl);
        if cached {
            if defense { g.def_supplied += 1; } else { g.supplied += 1; }
            g.cand_sent.push(rmv);
        } else if !skip {
            jobs.push(mk(pos, ck, K_CAND, 1, rmv, 1.5 + if i == 0 { 0.2 } else { 0.0 }));
        }
        pos.undo_move(m);
    }
    jobs.sort_by(|a, b| b.priority.partial_cmp(&a.priority).unwrap_or(std::cmp::Ordering::Equal));
    for j in jobs {
        let cand = j.kind == K_CAND;
        let rmv = j.root_move;
        if defense && cand {
            if g.def_supplied >= c.def_jobs || g.cand_sent.contains(&rmv) {
                continue;
            }
            if svc::submit(j) {
                g.def_supplied += 1;
                g.cand_sent.push(rmv);
            }
            continue;
        }
        if g.supplied >= c.go_jobs {
            continue;
        }
        if svc::submit(j) {
            g.supplied += 1;
            if cand {
                g.cand_sent.push(rmv);
            }
        }
    }
}

fn cand_verdict(pos: &mut Position, g: &Go, m: Move) -> i32 {
    let mv = m16(m);
    let ok = |r: &Found| r.kind == K_CAND && r.gen == g.gen && r.ply == 1 && r.root_move == mv && svc::live(r.deadline_us);
    if !g.results.iter().any(|r| ok(r) && r.outcome.is_verdict()) || !pos.pseudo_legal_s::<true>(m) || !pos.legal(m) {
        return -1;
    }
    pos.do_move(m);
    let ck = pos.key();
    pos.undo_move(m);
    let mut v = -1;
    for r in g.results.iter().filter(|r| ok(r) && r.key == ck) {
        if r.outcome.is_mate() {
            return 1;
        }
        if r.outcome.is_nomate() {
            v = 0;
        }
    }
    v
}

struct Defense {
    gen: u64,
    key: u64,
    safe: Vec<Move>,
    mated: Vec<u16>,
}
static DEF: Mutex<Defense> = Mutex::new(Defense { gen: 0, key: 0, safe: Vec::new(), mated: Vec::new() });
static DEF_LIVE: AtomicBool = AtomicBool::new(false);
static PICKS: AtomicU64 = AtomicU64::new(0);

fn def_clear() {
    DEF_LIVE.store(false, Relaxed);
    PICKS.store(0, Relaxed);
    let mut d = DEF.lock().unwrap();
    d.gen = 0;
    d.safe.clear();
    d.mated.clear();
}

pub fn safe_refresh(pos: &mut Position, rm: &[RootMove]) {
    let g = GO.lock().unwrap();
    if !g.active || !g.armed || g.results.is_empty() {
        return;
    }
    let (mut safe, mut mated) = (Vec::new(), Vec::new());
    for r in rm {
        let Some(&m) = r.pv.first() else { continue };
        match cand_verdict(pos, &g, m) {
            0 => safe.push(m),
            1 => mated.push(m16(m)),
            _ => {}
        }
    }
    let mut d = DEF.lock().unwrap();
    (d.gen, d.key, d.safe, d.mated) = (g.gen, pos.key(), safe, mated);
    DEF_LIVE.store(!d.mated.is_empty(), Relaxed);
}

pub fn safe_pick(pos: &Position, ttm: Move, rest: &[RootMove], excluded: Move) -> Move {
    if !DEF_LIVE.load(Relaxed) || !CFG.lock().unwrap().safe_order {
        return ttm;
    }
    let d = DEF.lock().unwrap();
    if d.gen == 0 || d.gen != GO_GEN.load(Relaxed) || d.key != pos.key() {
        return ttm;
    }
    if ttm != MOVE_NONE && !d.mated.contains(&m16(ttm)) {
        return ttm;
    }
    let Some(&m) = d.safe.iter().find(|&&m| rest.iter().any(|r| r.pv.first().is_some_and(|&p| m16(p) == m16(m)))) else {
        return ttm;
    };
    if m != excluded && pos.pseudo_legal_s::<true>(m) && pos.legal(m) {
        PICKS.fetch_add(1, Relaxed);
        m
    } else {
        ttm
    }
}

fn np_escape(pos: &mut Position, rm: &mut Vec<RootMove>) -> bool {
    if rm.is_empty() || rm[0].score > -MATE_TH {
        return false;
    }
    if !service_active(&cfg()) || !LATCHED.load(Relaxed) || !svc::idle() {
        return false;
    }
    let t0 = std::time::Instant::now();
    let mut ml = crate::movegen::MoveList::new();
    crate::movegen::gen_legal_noall(pos, &mut ml);
    let mut n = 0;
    for m in crate::movegen::legal_moves(pos) {
        if ml.as_slice().contains(&m) {
            continue;
        }
        let left = 0.05 - t0.elapsed().as_secs_f64();
        n += 1;
        if n > 8 || left <= 0.0 {
            break;
        }
        pos.do_move(m);
        let zp = pos_from_cyf(pos);
        pos.undo_move(m);
        stop(false);
        let (sr, snodes, _, _) = svc::solve_pos(zp, 200_000, left);
        if sr == 0 {
            let inf = -VALUE_INF;
            rm.insert(0, RootMove { pv: vec![m], score: inf, prev: inf, avg: inf, msq: -(VALUE_INF as i64) * (VALUE_INF as i64), sel_depth: 0, effort: 0, usi_score: inf, lb: false, ub: false, keep: 0 });
            println!("info string cyf_np_root escape move={} nodes={}", move_usi(m), snodes);
            return true;
        }
    }
    false
}

pub fn bestmove(pos: &mut Position, rm: &mut Vec<RootMove>, throwaway: bool, searchmoves: bool) {
    let c = cfg();
    if !c.mate_enable {
        return;
    }
    let mut g = GO.lock().unwrap();
    if g.active {
        svc::pause_join();
        svc::end_go();
    }
    let over = c.np && !searchmoves && np_escape(pos, rm);
    if c.tonshi > 0 && g.active && !over && !throwaway && rm.len() > 1 && !rm[0].pv.is_empty() && rm[0].score < MATE_TH {
        g.results.extend(svc::drain());
        if cand_verdict(pos, &g, rm[0].pv[0]) == 1 {
            let mut to = 0;
            let mut alt = "";
            for i in 1..rm.len() {
                if !rm[i].pv.is_empty() && cand_verdict(pos, &g, rm[i].pv[0]) == 0 {
                    (to, alt) = (i, "safe");
                    break;
                }
            }
            if to == 0 && c.tonshi >= 2 {
                for i in 1..rm.len() {
                    if !rm[i].pv.is_empty() && cand_verdict(pos, &g, rm[i].pv[0]) < 0 {
                        (to, alt) = (i, "unproven");
                        break;
                    }
                }
            }
            if to > 0 {
                let orig = rm[0].score;
                let from = move_usi(rm[0].pv[0]);
                rm[..=to].rotate_right(1);
                let sane = if rm[0].avg != -VALUE_INF { rm[0].avg } else if orig != -VALUE_INF { orig } else { 0 };
                (rm[0].score, rm[0].usi_score, rm[0].avg) = (sane, sane, sane);
                g.tonshi = true;
                println!("info string cyfzyf tonshi_switch from={} to={} alt={} authority=zyf_cand_proof", from, move_usi(rm[0].pv[0]), alt);
            }
        }
    }
}

pub fn tesuki(pos: &mut Position, best: Move, throwaway: bool, use_tm: bool, ponder: bool, hint: i64, remain: i64, elapsed: i64) -> i32 {
    let c = cfg();
    let mut ms = c.tes_ms as f64;
    if hint > 0 {
        ms = ms.min(hint as f64 / 10.0);
    }
    if !ponder && use_tm {
        ms = ms.min((remain as f64 - elapsed as f64 - 10.0).max(0.0));
    }
    if !(c.mate_enable && MATE.load(Relaxed) >= 1 && ARMED.load(Relaxed) && ms >= 5.0 && !throwaway && use_tm && best != MOVE_NONE && best != MOVE_WIN) {
        return -1;
    }
    pos.do_move(best);
    let zp = pos_from_cyf(pos);
    pos.undo_move(best);
    let r = svc::tesuki_pos(zp, ms / 1000.0);
    if r >= 0 { r } else { -1 }
}

pub fn report(quiet: bool) {
    let mut g = GO.lock().unwrap();
    if !g.active {
        return;
    }
    g.active = false;
    g.results.extend(svc::drain());
    if quiet {
        return;
    }
    let c = svc::counters();
    println!(
        "info string cyfzyf go gen={} armed={} solves={} mate={} nomate={} unk={} lost={} ms={} nodes={} root={} tonshi={} safe_order_picks={}",
        g.gen,
        g.armed as i32,
        c.solves,
        c.mate,
        c.nomate,
        c.unknown,
        c.lost,
        c.solve_us / 1000,
        c.solve_nodes,
        svc::root_state(),
        g.tonshi as i32,
        PICKS.load(Relaxed)
    );
}

