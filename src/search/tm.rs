use crate::ple::crt;

pub const TMPC: [i32; 20] = [-67, -88, 76, 126, -42, 93, 103, 100, 12807, 2283, 898, 5848, 16512, 1215, 4847, 19305, 670, 142, 554, 1];
pub const TA_NORM: usize = 0;
pub const TA_GP: usize = 1;
pub const TA_MOM: usize = 2;
pub const TA_SHARP: usize = 3;
pub const TA_DECAY: usize = 4;
pub const TA_BASE: usize = 5;
pub const INC_SPEND: usize = 6;
pub const MTT: usize = 7;
pub const FE_BASE: usize = 8;
pub const FE_AVG: usize = 9;
pub const FE_ITER: usize = 10;
pub const FE_LO: usize = 11;
pub const FE_HI: usize = 12;
pub const TR_CENTER: usize = 13;
pub const TR_K: usize = 14;
pub const INST_COEF: usize = 15;
pub const HIGH_EFF: usize = 16;
pub const MOVE_HORIZON: usize = 17;
pub const MAX_RATIO: usize = 18;
pub const BEHIND: usize = 19;

const TA_W: [i32; 8] = [600, -400, -600, 218, -56, 320, 320, 370];
const TA_CEIL: i32 = 322;
const TA_FLOOR: i32 = 1515;
pub const TA_W_SURPRISE: i32 = TA_W[7];
const FE_RISE: i32 = 1000;

#[derive(Clone, Debug)]
pub struct TmState {
    pub prev_cp: i32,
    pub prev_ok: bool,
    pub csm_ply: i32,
    pub trend: f64,
    pub sharp: f64,
    pub sharp_i: f64,
    pub sharp_t: f64,
    pub sharp_valid: u32,
    pub dgp: f64,
    pub prev_gp: f64,
    pub prev_gp_ok: bool,
    pub wr_ema: f64,
    pub wr_ema_ok: bool,
    pub iter_min_cp: i32,
    pub iter_max_cp: i32,
    pub iter_cp_n: u32,
    pub tesuki: i32,
    pub sur_after: u64,
    pub sur_pred: u64,
    pub sur_valid: bool,
    pub sur_now: bool,
    pub last_gp: f64,
    pub b0: [i64; 2],
    pub b0_set: bool,
    pub sharp_mode: i32,
    pub mom_mode: i32,
    pub gap_scale_x10: i32,
    pub spread_scale_cp: i32,
    pub lead_scale_cp: i32,
    pub ta_ceil: i32,
    pub ta_floor: i32,
}

impl Default for TmState {
    fn default() -> Self {
        TmState {
            prev_cp: 0,
            prev_ok: false,
            csm_ply: -1,
            trend: 0.0,
            sharp: 0.5,
            sharp_i: 0.5,
            sharp_t: 0.5,
            sharp_valid: 0,
            dgp: 0.0,
            prev_gp: 0.0,
            prev_gp_ok: false,
            wr_ema: 0.5,
            wr_ema_ok: false,
            iter_min_cp: i32::MAX,
            iter_max_cp: i32::MIN,
            iter_cp_n: 0,
            tesuki: -1,
            sur_after: 0,
            sur_pred: 0,
            sur_valid: false,
            sur_now: false,
            last_gp: 0.0,
            b0: [0, 0],
            b0_set: false,
            sharp_mode: 0,
            mom_mode: 0,
            gap_scale_x10: 1129,
            spread_scale_cp: 150,
            lead_scale_cp: 1200,
            ta_ceil: TA_CEIL,
            ta_floor: TA_FLOOR,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct TmMain {
    pub best_prev: i32,
    pub best_prev_avg: i32,
    pub prev_tr: f64,
    pub last_game_ply: i32,
}

impl TmMain {
    pub fn new(inf: i32) -> Self { TmMain { best_prev: inf, best_prev_avg: inf, prev_tr: 0.85, last_game_ply: 0 } }
}

fn log2_sech(u: f64) -> f64 {
    const LN2: f64 = 0.69314718055994531;
    let au = u.abs();
    -(au + crt::log1p(crt::exp(-2.0 * au)) - LN2) / LN2
}

fn sigmoid(cp: f64, scale: f64) -> f64 { 1.0 / (1.0 + crt::exp(-cp / scale)) }

fn sharpness(gap_cp: i32) -> f64 {
    let t = if gap_cp >= 0 { 2.0 * (1.0 - sigmoid(gap_cp as f64, 112.9)) } else { 0.5 };
    let s = 0.25f64.mul_add(t, 0.30 * 0.5) + 0.25 * 0.5;
    0.20f64.mul_add(0.5, s).clamp(0.0, 1.0)
}

pub fn fe_rise(d: f64) -> f64 {
    if d >= 0.0 || FE_RISE == -1000 { d } else { (FE_RISE as f64 / 1000.0) * -d }
}

impl TmState {
    pub fn begin_go(&mut self) {
        self.iter_min_cp = i32::MAX;
        self.iter_max_cp = i32::MIN;
        self.iter_cp_n = 0;
    }

    pub fn note_iter_cp(&mut self, cp: i32) {
        let c = cp.clamp(-3000, 3000);
        if c < self.iter_min_cp {
            self.iter_min_cp = c;
        }
        if c > self.iter_max_cp {
            self.iter_max_cp = c;
        }
        self.iter_cp_n += 1;
    }

    pub fn ta_scale(&self, k: &[i32; 20], ply: i32, remaining_ms: f64, inc_ms: f64) -> f64 {
        let lag = self.csm_ply >= 0 && ply > self.csm_ply && ply - self.csm_ply <= 4;
        let ls = (self.lead_scale_cp.max(100)) as f64;
        let u = if lag && self.prev_ok { self.prev_cp as f64 / ls } else { 0.0 };
        let mut g = self.last_gp;
        if g > 1.0 {
            g = 1.0 - (g - 1.0) / 0.5;
        }
        let r = remaining_ms.max(1.0);
        let n = self.tesuki;
        let x = [
            2.0 * log2_sech(u),
            crt::tanh(u),
            if lag { self.trend } else { 0.0 },
            if lag { 2.0f64.mul_add(self.sharp, -1.0) } else { 0.0 },
            2.0f64.mul_add(g.clamp(0.0, 1.0), -1.0),
            if inc_ms > 0.0 { crt::log2(r / (r + inc_ms)) } else { 0.0 },
            if lag && (0..=2).contains(&n) { 1.0 - n as f64 / 3.0 } else { 0.0 },
            if self.sur_now { 1.0 } else { 0.0 },
        ];
        let d = |v: i32| 1.0 + v as f64 / 1024.0;
        let a = [d(k[TA_DECAY]), d(k[TA_DECAY]), d(k[TA_MOM]), d(k[TA_SHARP]), d(k[TA_GP]), d(k[TA_NORM]), 1.0, 1.0];
        let mut z = 0.0f64;
        for i in 0..8 {
            z = (TA_W[i] as f64 / 1000.0 * a[i]).mul_add(x[i], z);
        }
        let (h, l) = (self.ta_ceil.max(0) as f64 / 1000.0, self.ta_floor.max(0) as f64 / 1000.0);
        let zc = if z >= 0.0 {
            if h > 0.0 { h * crt::tanh(z / h) } else { 0.0 }
        } else if l > 0.0 {
            -l * crt::tanh(-z / l)
        } else {
            0.0
        };
        let ta = crt::exp2(zc);
        use crate::ple::g6;
        println!(
            "info string cyftm ta={} z={} crit={} lead={} trend={} sharp={} phase={} bank={} threat={} surprise={} lag={}",
            g6(ta), g6(z), g6(x[0]), g6(x[1]), g6(x[2]), g6(x[3]), g6(x[4]), g6(x[5]), g6(x[6]), g6(x[7]), lag as i32
        );
        ta
    }

    pub fn post_move(&mut self, ply: i32, best_cp: i32, cp_ok: bool, tesuki: i32, gap_cp: i32) {
        if self.csm_ply >= 0 && (ply <= self.csm_ply || ply - self.csm_ply > 4) {
            self.prev_ok = false;
            self.wr_ema_ok = false;
            self.prev_gp_ok = false;
        }
        self.tesuki = tesuki;
        self.dgp = if self.prev_gp_ok { (self.last_gp - self.prev_gp).abs() } else { 0.0 };
        self.prev_gp = self.last_gp;
        self.prev_gp_ok = true;

        if self.sharp_mode == 0 {
            self.sharp = sharpness(gap_cp);
            self.sharp_i = 0.5;
            self.sharp_t = if gap_cp >= 0 { 2.0 * (1.0 - sigmoid(gap_cp as f64, 112.9)) } else { 0.5 };
            self.sharp_valid = if gap_cp >= 0 { 16 } else { 0 };
        } else {
            let gs = (self.gap_scale_x10.max(100)) as f64 / 10.0;
            let ss = (self.spread_scale_cp.max(10)) as f64;
            let (mut num, mut den, mut mask) = (0.0f64, 0.0f64, 0u32);
            if self.iter_cp_n >= 2 {
                let spread = (self.iter_max_cp - self.iter_min_cp).max(0) as f64;
                let si = crt::tanh(spread / ss);
                self.sharp_i = si;
                num += 0.30 * si;
                den += 0.30;
                mask |= 1;
            } else {
                self.sharp_i = 0.5;
            }
            if gap_cp >= 0 {
                let st = (2.0 * (1.0 - sigmoid(gap_cp as f64, gs))).clamp(0.0, 1.0);
                self.sharp_t = st;
                num += 0.25 * st;
                den += 0.25;
                mask |= 2 | 16;
            } else {
                self.sharp_t = 0.5;
            }
            self.sharp_valid = mask;
            self.sharp = if den > 0.0 { (num / den).clamp(0.0, 1.0) } else { 0.5 };
        }

        if self.mom_mode == 0 {
            let lead = |cp: i32| crt::tanh(cp as f64 / 1200.0);
            self.trend = if cp_ok && self.prev_ok { lead(best_cp) - lead(self.prev_cp) } else { 0.0 };
        } else if cp_ok {
            let w = sigmoid(best_cp.clamp(-30000, 30000) as f64, 250.0);
            let mut m = if self.wr_ema_ok {
                crt::tanh((w - self.wr_ema) / 0.45)
            } else {
                0.0
            };
            self.wr_ema = w;
            self.wr_ema_ok = true;
            if m > 0.0 {
                m *= 1.0 - (5.0 * self.dgp).min(1.0);
            }
            if (0..=2).contains(&tesuki) {
                m = m.min(-(1.0 - tesuki as f64 / 3.0));
            }
            self.trend = m;
        } else {
            self.trend = 0.0;
        }

        if cp_ok {
            self.prev_cp = best_cp;
            self.prev_ok = true;
        }
        self.csm_ply = ply;
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Rec5 {
    pub n: i32,
    pub tt: f64,
    pub fe: f64,
    pub red: f64,
    pub bmi: f64,
    pub hbe: f64,
    pub bmc: f64,
    pub stop: i32,
    pub stop_ms: i64,
    pub stop_d: i32,
}

impl Default for Rec5 {
    fn default() -> Self { Rec5 { n: 0, tt: -1.0, fe: -1.0, red: -1.0, bmi: -1.0, hbe: -1.0, bmc: -1.0, stop: 0, stop_ms: -1, stop_d: -1 } }
}

pub fn r3(x: f64) -> String { crate::ple::g6((x * 1000.0).round() / 1000.0) }

