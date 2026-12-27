use crate::pf::{get, set_auto, PfProfile};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::Mutex;

const ARMS: [&str; 9] = [
    "finflat=1,ft=t0,pfint=1,stream=1",
    "finflat=0,ft=t1,pfint=0,stream=0,tspfn=0",
    "tspfn=1",
    "tspfn=0",
    "stream=0",
    "pfint=0",
    "thr=nta",
    "tt=t1,corr=t1,hist=t1,thr=t1,ft=t1",
    "planepf=0,bx2=0",
];
const ORDER: [usize; 4] = [0, 1, 1, 0];
const REST: u32 = 12;
const LOOK: u32 = 256;
const CAP: u32 = 8192;
const MIN_GAIN: f64 = 0.003;
const CLIP: f64 = 0.5;

pub struct Tuner {
    base: u64,
    champ: u64,
    cand: u64,
    arm: usize,
    done: bool,
    fresh: bool,
    k: usize,
    rest: u32,
    t: u64,
    nodes: u64,
    r: [f64; 2],
    n: u32,
    s: f64,
    ss: f64,
    pub log: Vec<(usize, bool, u32, f64, f64)>,
}

impl Tuner {
    pub const fn new() -> Tuner {
        Tuner { base: 0, champ: 0, cand: 0, arm: 0, done: true, fresh: true, k: 0, rest: 0, t: 0, nodes: 0, r: [0.0; 2], n: 0, s: 0.0, ss: 0.0, log: Vec::new() }
    }

    pub fn start(&mut self, base: u64) {
        *self = Tuner { base, champ: base, done: false, ..Tuner::new() };
        self.pick();
    }

    fn pick(&mut self) {
        (self.n, self.s, self.ss, self.k) = (0, 0.0, 0.0, 0);
        while self.arm < ARMS.len() {
            self.cand = PfProfile::parse_over(PfProfile::unpack(self.champ), ARMS[self.arm]).map_or(self.champ, PfProfile::pack);
            if self.cand != self.champ {
                return;
            }
            self.arm += 1;
        }
        self.done = true;
    }

    fn slot(&self) -> u64 { if !self.done && self.rest == 0 && ORDER[self.k] == 1 { self.cand } else { self.champ } }

    fn step(&mut self, t: u64, nodes: u64) -> u64 {
        let (dt, dn) = (t.wrapping_sub(self.t), nodes.wrapping_sub(self.nodes));
        (self.t, self.nodes) = (t, nodes);
        if self.done {
            return self.champ;
        }
        if self.rest > 0 {
            self.rest -= 1;
            return self.slot();
        }
        if self.fresh || dn < 64 || dn > 1 << 20 || dt == 0 || dt > 1 << 40 {
            (self.fresh, self.k) = (false, 0);
            return self.slot();
        }
        self.r[ORDER[self.k]] = (dt as f64 / dn as f64).ln();
        self.k = (self.k + 1) & 3;
        if self.k == 0 {
            self.rest = REST;
        }
        if self.k & 1 == 0 {
            self.pair((self.r[0] - self.r[1]).clamp(-CLIP, CLIP));
        }
        self.slot()
    }

    fn pair(&mut self, x: f64) {
        self.n += 1;
        self.s += x;
        self.ss += x * x;
        if self.n % LOOK != 0 {
            return;
        }
        let n = self.n as f64;
        let m = self.s / n;
        let se = ((self.ss / n - m * m).max(0.0) / (n - 1.0)).sqrt();
        let win = m - 4.0 * se > MIN_GAIN;
        if win || m + 2.0 * se < MIN_GAIN || self.n >= CAP {
            self.log.push((self.arm, win, self.n, m, se));
            if win {
                self.champ = self.cand;
            }
            self.arm += 1;
            self.pick();
        }
    }
}

static ON: AtomicBool = AtomicBool::new(false);
static TUNER: Mutex<Tuner> = Mutex::new(Tuner::new());

pub fn enable() {
    let base = get().pack();
    let mut t = TUNER.lock().unwrap();
    if t.base != base {
        t.start(base);
    }
    set_auto(PfProfile::unpack(t.champ));
    ON.store(!t.done, Relaxed);
}

pub fn begin() {
    if ON.load(Relaxed) {
        let mut t = TUNER.lock().unwrap();
        t.fresh = true;
        set_auto(PfProfile::unpack(t.champ));
    }
}

#[inline(always)]
pub fn tick(nodes: u64) -> Option<PfProfile> {
    if ON.load(Relaxed) { Some(tick_on(nodes)) } else { None }
}

#[cold]
#[inline(never)]
fn tick_on(nodes: u64) -> PfProfile {
    let mut t = TUNER.lock().unwrap();
    let p = PfProfile::unpack(t.step(unsafe { crate::simd::_rdtsc() }, nodes));
    set_auto(p);
    if t.done {
        ON.store(false, Relaxed);
    }
    p
}

