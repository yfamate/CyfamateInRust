#![allow(static_mut_refs)]
use crate::zyf::pos::*;
use crate::zyf::len::usi;
use crate::zyf::table::*;
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicI64, Ordering::Relaxed, Ordering::SeqCst};
use std::sync::{Condvar, Mutex, MutexGuard};

pub const STACK: usize = 128 << 20;
const QUEUE_CAP: usize = 16;
const LOG_CAP: usize = 512;
const CACHE_CAP: usize = 8192;

static mut CTX: [Ctx; 2] = [Ctx::NEW; 2];
#[allow(clippy::mut_from_ref)]
unsafe fn ctx(lane: usize) -> &'static mut Ctx { &mut CTX[lane] }

static DEADLINE: AtomicI64 = AtomicI64::new(0);
static CANCELLED: AtomicBool = AtomicBool::new(false);
static ROOT_STATE: AtomicI32 = AtomicI32::new(0);

pub fn now_us() -> i64 { (now() * 1e6) as i64 + 1 }
pub fn deadline() -> i64 { DEADLINE.load(SeqCst) }
pub fn set_deadline(us: i64) { DEADLINE.store(us, SeqCst) }
pub fn set_cancelled(on: bool) { CANCELLED.store(on, SeqCst) }
pub fn live(expiry: i64) -> bool {
    let (t, hard) = (now_us(), deadline());
    !CANCELLED.load(SeqCst) && (hard == 0 || t < hard) && (expiry == 0 || t < expiry)
}
pub fn root_state() -> i32 { ROOT_STATE.load(SeqCst) }
pub fn root_reset() { ROOT_STATE.store(0, SeqCst) }

pub fn solve_pos(mut p: Pos, nodes: i64, secs: f64) -> (i32, i64, i32, Option<String>) {
    let c = unsafe { ctx(0) };
    let r = c.solve(&mut p, nodes, secs);
    let first = if r == 1 { c.first_mate_move_mut(&mut p, true).map(usi) } else { None };
    (if r == 2 { -1 } else { r }, c.nodes, c.stop_reason, first)
}
pub fn solve(sfen: &str, nodes: i64, secs: f64) -> Option<(i32, i64, i32, Option<String>)> {
    Some(solve_pos(Pos::parse(sfen)?, nodes, secs))
}
pub fn tesuki_pos(mut p: Pos, secs: f64) -> i32 {
    STOP.store(0, Relaxed);
    let c = unsafe { ctx(0) };
    c.tes_deadline = now() + secs;
    c.tesuki(&mut p, 3, 300_000, (secs / 4.0).max(0.05))
}
pub fn reserve() {
    let job = || { STOP.store(0, Relaxed); solve("lnsgkgsnl/1r5b1/ppppppppp/9/9/9/PPPPPPPPP/1B5R1/LNSGKGSNL b - 1", 1000, 0.05); };
    std::thread::scope(|s| { std::thread::Builder::new().stack_size(STACK).spawn_scoped(s, job).expect("zyf reserve thread"); });
}
pub fn go_mate(sfen: &str, ms: i64) -> String {
    let t0 = now();
    let secs = if ms >= i32::MAX as i64 { 1e9 } else { ms.max(1) as f64 / 1000.0 };
    let Some(p) = Pos::parse(sfen) else { return "info string cyf go_mate: sfen parse failed\ncheckmate timeout".into() };
    STOP.store(0, Relaxed);
    let c = unsafe { ctx(0) };
    c.tables();
    let r = c.solve(&mut p.clone(), 1_000_000_000, (secs - (now() - t0)).max(0.001));
    let nodes = c.nodes;
    let (mut len, mut ans) = (None, if r == 0 { "nomate" } else { "timeout" }.to_string());
    if r == 1 {
        let budget = (secs - (now() - t0)).clamp(0.3, 5.0);
        len = c.mate_len(&p, 3900, budget);
        if let Some(m) = c.first_mate_move(&p, false) {
            let pv = len.map(|n| c.pv(&p, n, budget, true)).filter(|v| v.first() == Some(&m)).unwrap_or(vec![m]);
            ans = pv.into_iter().map(usi).collect::<Vec<_>>().join(" ");
        }
    }
    format!("info string cyf go_mate r={r} len={} nodes={nodes} ms={}\ncheckmate {ans}", len.unwrap_or(-1), ((now() - t0) * 1000.0) as i64)
}

static SHARE: AtomicI32 = AtomicI32::new(0);
pub fn budget(total: i32, enabled: bool, requested: i32, share: i32, most: i32) -> i32 {
    let total = total.max(1);
    let wanted = if requested > 0 { requested } else { (total / 16).clamp(1, 8) }.min(most.max(1));
    let room = if total > 1 { total - 1 } else { (share == 2 && requested > 0) as i32 };
    let mate = if enabled { wanted.min(room) } else { 0 };
    SHARE.store(if mate > 0 { share.clamp(0, 2) } else { 0 }, Relaxed);
    mate
}
static RAISED: [AtomicBool; 2] = [const { AtomicBool::new(false) }; 2];
struct Low(bool);
impl Low {
    fn enter(lane: usize) -> Low {
        let low = SHARE.load(Relaxed) == 2;
        if low {
            prio::own(true);
            if RAISED[lane].load(SeqCst) { prio::own(false); }
        }
        Low(low)
    }
}
impl Drop for Low { fn drop(&mut self) { if self.0 { prio::own(false); } } }

#[cfg(windows)]
mod prio {
    use std::os::windows::io::AsRawHandle;
    type H = *mut std::ffi::c_void;
    extern "system" {
        fn GetCurrentThread() -> H;
        fn GetThreadPriority(t: H) -> i32;
        fn SetThreadPriority(t: H, p: i32) -> i32;
    }
    const ERR: i32 = 0x7fffffff;
    pub fn start(_lane: usize) {}
    pub fn own(low: bool) { unsafe { SetThreadPriority(GetCurrentThread(), -(low as i32)) }; }
    pub fn raise(_lane: usize, t: &std::thread::JoinHandle<()>) {
        let t = t.as_raw_handle() as H;
        unsafe {
            let c = GetThreadPriority(GetCurrentThread());
            let p = if c == ERR { 0 } else { c.max(0) };
            if GetThreadPriority(t) < p { SetThreadPriority(t, p); }
        }
    }
}
#[cfg(target_os = "linux")]
mod prio {
    use std::sync::{atomic::{AtomicI32, Ordering::SeqCst}, OnceLock};
    extern "C" {
        fn getpriority(which: i32, who: u32) -> i32;
        fn setpriority(which: i32, who: u32, n: i32) -> i32;
        fn getrlimit(r: i32, l: *mut [u64; 2]) -> i32;
        fn setrlimit(r: i32, l: *const [u64; 2]) -> i32;
        fn syscall(n: std::ffi::c_long, ...) -> std::ffi::c_long;
    }
    unsafe fn gettid() -> i32 { syscall(if cfg!(target_arch = "aarch64") { 178 } else { 186 }) as i32 }
    const RLIMIT_NICE: i32 = 13;
    static TID: [AtomicI32; 2] = [const { AtomicI32::new(0) }; 2];
    fn nices() -> Option<(i32, i32)> {
        static N: OnceLock<Option<(i32, i32)>> = OnceLock::new();
        *N.get_or_init(|| unsafe {
            let base = getpriority(0, std::process::id());
            let below = std::env::var("CYF_LINUX_ZYF_NICE").ok().and_then(|v| v.parse().ok()).unwrap_or(10).max(0);
            let mut l = [0u64; 2];
            if getrlimit(RLIMIT_NICE, &mut l) == 0 && l[0] < l[1] { l[0] = l[1]; setrlimit(RLIMIT_NICE, &l); }
            let probe = move || { let t = gettid() as u32; base < 19 && setpriority(0, t, base + 1) == 0 && setpriority(0, t, base) == 0 };
            let ok = below > 0 && std::thread::spawn(probe).join().unwrap_or(false);
            if !ok && below > 0 { eprintln!("cyf linux: no CAP_SYS_NICE / RLIMIT_NICE (or nice {base}): Zyf threads stay at normal priority"); }
            ok.then_some((base, (base + below).min(19)))
        })
    }
    pub fn start(lane: usize) { TID[lane].store(unsafe { gettid() }, SeqCst); }
    pub fn own(low: bool) { if let Some((n, l)) = nices() { unsafe { setpriority(0, gettid() as u32, if low { l } else { n }) }; } }
    pub fn raise(lane: usize, _t: &std::thread::JoinHandle<()>) {
        let t = TID[lane].load(SeqCst);
        if t != 0 { if let Some((n, _)) = nices() { unsafe { setpriority(0, t as u32, n) }; } }
    }
}
#[cfg(not(any(windows, target_os = "linux")))]
mod prio {
    pub fn start(_lane: usize) {}
    pub fn own(_low: bool) {}
    pub fn raise(_lane: usize, _t: &std::thread::JoinHandle<()>) {}
}

pub const K_ROOT: u8 = 0;
pub const K_PV: u8 = 1;
pub const K_CAND: u8 = 2;
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Outcome { Mate, Nomate, Unknown, Cancelled, Error, Expired, CachedMate, CachedNomate }
use Outcome::*;
impl Outcome {
    pub fn is_mate(self) -> bool { matches!(self, Mate | CachedMate) }
    pub fn is_nomate(self) -> bool { matches!(self, Nomate | CachedNomate) }
    pub fn is_verdict(self) -> bool { self.is_mate() || self.is_nomate() }
}
pub struct Job {
    pub key: u64,
    pub gen: u64,
    pub sfen: String,
    pub pos: Option<Box<Pos>>,
    pub priority: f64,
    pub secs: f64,
    pub nodes: i64,
    pub deadline_us: i64,
    pub root_move: u16,
    pub kind: u8,
    pub ply: i8,
}
#[derive(Clone, Copy, Debug)]
pub struct Found { pub key: u64, pub gen: u64, pub deadline_us: i64, pub root_move: u16, pub kind: u8, pub ply: i8, pub outcome: Outcome }
#[derive(Clone, Copy, Debug)]
pub struct Counters { pub mate: u64, pub nomate: u64, pub unknown: u64, pub lost: u64, pub solves: u64, pub solve_us: u64, pub solve_nodes: u64 }
impl Counters { const NEW: Counters = Counters { mate: 0, nomate: 0, unknown: 0, lost: 0, solves: 0, solve_us: 0, solve_nodes: 0 }; }

struct Service {
    queue: Vec<Job>,
    log: Vec<Found>,
    logged: usize,
    keys: BTreeSet<u64>,
    cache: BTreeMap<u64, Outcome>,
    cache_order: VecDeque<u64>,
    count: Counters,
    gen: u64,
    busy: usize,
    paused: bool,
    quit: bool,
    lanes: Vec<std::thread::JoinHandle<()>>,
}
static SVC: Mutex<Service> = Mutex::new(Service {
    queue: Vec::new(), log: Vec::new(), logged: 0, keys: BTreeSet::new(), cache: BTreeMap::new(), cache_order: VecDeque::new(), count: Counters::NEW, gen: 0, busy: 0,
    paused: true, quit: false, lanes: Vec::new(),
});
static WORK: Condvar = Condvar::new();
static IDLE: Condvar = Condvar::new();
fn svc() -> MutexGuard<'static, Service> { SVC.lock().unwrap() }

impl Service {
    fn log(&mut self, j: &Job, outcome: Outcome) {
        *match outcome {
            Mate | CachedMate => &mut self.count.mate,
            Nomate | CachedNomate => &mut self.count.nomate,
            Unknown => &mut self.count.unknown,
            Cancelled | Error | Expired => &mut self.count.lost,
        } += 1;
        if self.logged < LOG_CAP {
            self.logged += 1;
            self.log.push(Found { key: j.key, gen: j.gen, deadline_us: j.deadline_us, root_move: j.root_move, kind: j.kind, ply: j.ply, outcome });
        }
    }
    fn expire_queue(&mut self) { for j in std::mem::take(&mut self.queue) { self.log(&j, Expired); } }
    fn stop(&self) {
        if self.busy == 0 { return; }
        STOP.store(1, SeqCst);
        for r in &RAISED { r.store(true, SeqCst); }
        for (i, t) in self.lanes.iter().enumerate() { prio::raise(i, t); }
    }
    fn next(&self, lane: usize) -> Option<usize> {
        let mut best: Option<usize> = None;
        for (i, j) in self.queue.iter().enumerate() {
            let takes = self.lanes.len() < 2 || (j.kind == K_CAND) == (lane == 1);
            if takes && best.is_none_or(|b| self.queue[b].priority < j.priority) { best = Some(i); }
        }
        best
    }
    fn store(&mut self, key: u64, o: Outcome) {
        if self.cache.insert(key, o).is_some() { return; }
        self.cache_order.push_back(key);
        if self.cache.len() > CACHE_CAP { if let Some(k) = self.cache_order.pop_front() { self.cache.remove(&k); } }
    }
    fn publish(&self, j: &Job, o: Outcome) -> Outcome {
        if !o.is_verdict() { return o; }
        if self.paused || self.quit || j.gen != self.gen || !live(j.deadline_us) { return Expired; }
        if j.kind == K_ROOT { ROOT_STATE.store(if o.is_mate() { 1 } else { 2 }, SeqCst); }
        o
    }
}

fn run_job(lane: usize, j: &Job) -> (Outcome, i64) {
    let _low = Low::enter(lane);
    let mut p = match &j.pos {
        Some(bp) => (**bp).clone(),
        None => match Pos::parse(&j.sfen) {
            Some(parsed) => parsed,
            None => return (Error, 0),
        },
    };
    let c = unsafe { ctx(lane) };
    c.tables();
    let secs = if j.deadline_us != 0 { j.secs.min((j.deadline_us - now_us()) as f64 / 1e6) } else { j.secs };
    if secs <= 0.0 || !live(j.deadline_us) { return (Expired, 0); }
    let r = c.solve(&mut p, j.nodes, secs);
    let o = match r {
        _ if STOP.load(Relaxed) != 0 => Cancelled,
        _ if !live(j.deadline_us) => Expired,
        1 => Mate,
        0 => Nomate,
        _ => Unknown,
    };
    (o, c.nodes)
}
fn lane_loop(lane: usize) {
    prio::start(lane);
    let mut s = svc();
    loop {
        s = WORK.wait_while(s, |s| !s.quit && (s.paused || s.next(lane).is_none())).unwrap();
        if s.quit { return; }
        let Some(i) = s.next(lane) else { continue };
        let j = s.queue.remove(i);
        let t0 = now_us();
        if j.deadline_us != 0 && t0 >= j.deadline_us { s.log(&j, Expired); continue; }
        if j.kind != K_ROOT {
            if let Some(&v) = s.cache.get(&j.key) {
                let o = s.publish(&j, if v == Mate { CachedMate } else { CachedNomate });
                s.log(&j, o);
                continue;
            }
        }
        s.busy += 1;
        if s.busy == 1 {
            STOP.store(0, SeqCst);
            for r in &RAISED { r.store(false, SeqCst); }
        }
        drop(s);
        let (o, nodes) = run_job(lane, &j);
        s = svc();
        s.busy -= 1;
        s.count.solves += 1;
        s.count.solve_us += (now_us() - t0).max(0) as u64;
        s.count.solve_nodes += nodes as u64;
        if o.is_verdict() { s.store(j.key, o); }
        let o = s.publish(&j, o);
        s.log(&j, o);
        IDLE.notify_all();
    }
}

pub fn start(lanes: usize) {
    let mut s = svc();
    if s.lanes.len() == lanes { return; }
    s.quit = true;
    s.paused = true;
    s.stop();
    let old = std::mem::take(&mut s.lanes);
    drop(s);
    WORK.notify_all();
    for t in old { let _ = t.join(); }
    let mut s = svc();
    s.quit = false;
    for i in 0..lanes {
        s.lanes.push(std::thread::Builder::new().name(format!("zyf-{i}")).stack_size(STACK).spawn(move || lane_loop(i)).expect("zyf lane"));
    }
}
pub fn running() -> bool { !svc().lanes.is_empty() }
pub fn idle() -> bool { svc().busy == 0 }
pub fn pause_join() {
    let mut s = svc();
    s.paused = true;
    s.stop();
    drop(IDLE.wait_while(s, |s| s.busy > 0).unwrap());
}
pub fn begin_go(gen: u64) {
    pause_join();
    let mut s = svc();
    if gen != s.gen {
        s.queue.clear();
        s.log.clear();
        s.logged = 0;
        s.keys.clear();
        s.count = Counters::NEW;
        s.gen = gen;
    }
    s.paused = false;
    WORK.notify_all();
}
pub fn end_go() { svc().expire_queue(); }
pub fn precheck_or_cache(gen: u64, key: u64, kind: u8, ply: i8, root_move: u16, deadline_us: i64) -> (bool, bool) {
    let mut s = svc();
    if gen != s.gen || s.keys.contains(&key) {
        return (true, false);
    }
    if kind != K_ROOT {
        if let Some(&v) = s.cache.get(&key) {
            s.keys.insert(key);
            let dummy = Job { key, gen, sfen: String::new(), pos: None, priority: 0.0, secs: 0.0, nodes: 0, deadline_us, root_move, kind, ply };
            let o = s.publish(&dummy, if v == Mate { CachedMate } else { CachedNomate });
            s.log(&dummy, o);
            return (true, true);
        }
    }
    (false, false)
}

pub fn submit(j: Job) -> bool {
    let mut s = svc();
    if j.gen != s.gen || s.keys.contains(&j.key) { return false; }
    if j.kind != K_ROOT {
        if let Some(&v) = s.cache.get(&j.key) {
            s.keys.insert(j.key);
            let o = s.publish(&j, if v == Mate { CachedMate } else { CachedNomate });
            s.log(&j, o);
            return true;
        }
    }
    if s.queue.len() >= QUEUE_CAP {
        let lo = (0..s.queue.len()).reduce(|a, b| if s.queue[b].priority < s.queue[a].priority { b } else { a }).unwrap();
        if s.queue[lo].priority >= j.priority { return false; }
        let old = s.queue.remove(lo);
        s.log(&old, Expired);
        s.keys.remove(&old.key);
    }
    s.keys.insert(j.key);
    s.queue.push(j);
    WORK.notify_all();
    true
}
pub fn forget(key: u64) { svc().keys.remove(&key); }
pub fn drain() -> Vec<Found> { std::mem::take(&mut svc().log) }
pub fn counters() -> Counters { svc().count }
