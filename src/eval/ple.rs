use crate::bb::Bb;
use crate::mlh_w::*;
use crate::nnue::{Gp, HALF, VALUE_MAX_EVAL};
use crate::position::Position;
use crate::tables::{FILE_OF, KING_ATK, RANK_OF, ZONE};
use crate::types::*;

#[cfg(not(windows))]
pub mod crt {
    #[cfg_attr(not(target_os = "wasi"), link(name = "m"))]
    extern "C" {
        #[link_name = "erfc"] fn c_erfc(x: f64) -> f64;
        #[link_name = "exp"] fn c_exp(x: f64) -> f64;
        #[link_name = "expm1"] fn c_expm1(x: f64) -> f64;
        #[link_name = "log1p"] fn c_log1p(x: f64) -> f64;
        #[link_name = "tanh"] fn c_tanh(x: f64) -> f64;
        #[link_name = "exp2"] fn c_exp2(x: f64) -> f64;
        #[link_name = "log2"] fn c_log2(x: f64) -> f64;
    }
    pub fn erfc(x: f64) -> f64 { unsafe { c_erfc(x) } }
    pub fn exp(x: f64) -> f64 { unsafe { c_exp(x) } }
    pub fn expm1(x: f64) -> f64 { unsafe { c_expm1(x) } }
    pub fn log1p(x: f64) -> f64 { unsafe { c_log1p(x) } }
    pub fn tanh(x: f64) -> f64 { unsafe { c_tanh(x) } }
    pub fn exp2(x: f64) -> f64 { unsafe { c_exp2(x) } }
    pub fn log2(x: f64) -> f64 { unsafe { c_log2(x) } }
}

#[cfg(windows)]
pub mod crt {
    use std::ffi::c_void;
    use std::sync::OnceLock;
    type F = unsafe extern "C" fn(f64) -> f64;
    struct M {
        erfc: F,
        exp: F,
        expm1: F,
        log1p: F,
        tanh: F,
        exp2: F,
        log2: F,
    }
    #[link(name = "kernel32")]
    extern "system" {
        fn LoadLibraryA(n: *const u8) -> *mut c_void;
        fn GetProcAddress(h: *mut c_void, n: *const u8) -> *mut c_void;
    }
    fn m() -> &'static M {
        static C: OnceLock<M> = OnceLock::new();
        C.get_or_init(|| unsafe {
            let h = LoadLibraryA(b"ucrtbase.dll\0".as_ptr());
            assert!(!h.is_null(), "ucrtbase.dll not found");
            let f = |n: &[u8]| {
                let p = GetProcAddress(h, n.as_ptr());
                assert!(!p.is_null(), "ucrtbase math function missing");
                std::mem::transmute::<*mut c_void, F>(p)
            };
            M { erfc: f(b"erfc\0"), exp: f(b"exp\0"), expm1: f(b"expm1\0"), log1p: f(b"log1p\0"), tanh: f(b"tanh\0"), exp2: f(b"exp2\0"), log2: f(b"log2\0") }
        })
    }
    pub fn erfc(x: f64) -> f64 { unsafe { (m().erfc)(x) } }
    pub fn exp(x: f64) -> f64 { unsafe { (m().exp)(x) } }
    pub fn expm1(x: f64) -> f64 { unsafe { (m().expm1)(x) } }
    pub fn log1p(x: f64) -> f64 { unsafe { (m().log1p)(x) } }
    pub fn tanh(x: f64) -> f64 { unsafe { (m().tanh)(x) } }
    pub fn exp2(x: f64) -> f64 { unsafe { (m().exp2)(x) } }
    pub fn log2(x: f64) -> f64 { unsafe { (m().log2)(x) } }
}

#[inline]
pub fn fexp(x: f64) -> f64 {
    let x = x.clamp(-700.0, 700.0);
    let kb = x.mul_add(1.4426950408889634, 6755399441055744.0);
    let k = kb - 6755399441055744.0;
    let r = (-k).mul_add(1.9082149292705877e-10, (-k).mul_add(0.6931471803691238, x));
    let mut e = 1.0 / 39916800.0 + r / 479001600.0;
    for c in [1.0 / 3628800.0, 1.0 / 362880.0, 1.0 / 40320.0, 1.0 / 5040.0, 1.0 / 720.0, 1.0 / 120.0, 1.0 / 24.0, 1.0 / 6.0, 0.5, 1.0, 1.0] {
        e = r.mul_add(e, c);
    }
    e * f64::from_bits(((k as i64 + 1023) as u64) << 52)
}

#[inline]
pub fn flog(x: f64) -> f64 {
    let b = x.to_bits();
    let mut ex = ((b >> 52) & 0x7ff) as i32 - 1023;
    let mut m = f64::from_bits((b & 0x000f_ffff_ffff_ffff) | 0x3ff0_0000_0000_0000);
    if m > 1.4142135623730951 {
        m *= 0.5;
        ex += 1;
    }
    let s = (m - 1.0) / (m + 1.0);
    let z = s * s;
    let mut l = 1.0 / 15.0 + z / 17.0;
    for c in [1.0 / 13.0, 1.0 / 11.0, 1.0 / 9.0, 1.0 / 7.0, 1.0 / 5.0, 1.0 / 3.0, 1.0] {
        l = z.mul_add(l, c);
    }
    (ex as f64).mul_add(0.6931471805599453, 2.0 * s * l)
}

fn logt() -> &'static [f64; 258] {
    static T: std::sync::OnceLock<[f64; 258]> = std::sync::OnceLock::new();
    T.get_or_init(|| std::array::from_fn(|i| crt::log1p(i as f64)))
}
#[inline]
fn log1p_r(r: i32) -> f64 { if r < 258 { logt()[r.max(0) as usize] } else { crt::log1p(r as f64) } }

pub const GATE: i32 = 100;
const SMOOTH: i32 = 40;
pub const SIGMA: f64 = 0.4;

#[inline]
fn rel_rank(c: Color, sq: Square) -> i32 { if c == BLACK { RANK_OF[sq] as i32 } else { 8 - RANK_OF[sq] as i32 } }
#[inline]
fn need(c: Color) -> i32 { if c == BLACK { 28 } else { 27 } }
#[inline]
fn big(pos: &Position, c: Color) -> Bb { pos.pieces(c, BH) | pos.pieces(c, RD) }
#[inline]
fn hc(h: Hand, pts: &[u8]) -> i32 { pts.iter().map(|&p| hand_count(h, p) as i32).sum() }
const SMALL: [u8; 5] = [PAWN, LANCE, KNIGHT, SILVER, GOLD];
static RANK_BB: [Bb; 9] = {
    let mut r = [Bb::ZERO; 9];
    let mut i = 0;
    while i < 9 {
        r[i] = crate::tables::rank_range(i as i32, i as i32);
        i += 1;
    }
    r
};

struct Core {
    hz: i32,
    hs: i32,
    in_c: i32,
    in_p: i32,
    hp: i32,
    dk: i32,
    ok: bool,
}

fn core(pos: &Position, c: Color, needc: i32) -> Core {
    let ksq = pos.king[c];
    let kr = rel_rank(c, ksq);
    let dk = if kr > 2 { kr - 2 } else { 0 };
    let zone = ZONE[c];
    let own = pos.by_color[c];
    let bg = big(pos, c);
    let in_c = (own & zone).count() as i32 - (kr <= 2) as i32;
    let big_in = (bg & zone).count() as i32;
    let in_p = in_c + 4 * big_in;
    let nc = own.count() as i32 - 1 - in_c;
    let big_o = bg.count() as i32 - big_in;
    let ne = pos.by_color[c ^ 1].count() as i32 - 1;
    let big_e = big(pos, c ^ 1).count() as i32;
    let hd = pos.hand[c];
    let mut nh = hc(hd, &SMALL);
    let nb = hc(hd, &[BISHOP, ROOK]);
    let hp = nh + nb * 5;
    nh += nb;
    let (mut dc, mut cost_c) = (10 - in_c, 0);
    if dc > 0 {
        let t = dc.min(nh);
        cost_c += t;
        dc -= t;
        if dc > 0 {
            let mut cnt = [0i32; 7];
            let kn = pos.pieces(c, KNIGHT as usize);
            let st = pos.pieces(c, PAWN as usize) | pos.pieces(c, SILVER as usize) | pos.pieces(c, GOLDS);
            cnt[1] = ((pos.pieces(c, LANCE as usize) | bg) & !zone).count() as i32;
            for d in 1..=6usize {
                let rb = RANK_BB[if c == BLACK { d + 2 } else { 6 - d }];
                cnt[d] += (st & rb).count() as i32;
                cnt[(d + 1) / 2] += (kn & rb).count() as i32;
            }
            for k in 1..=6 {
                if dc <= 0 {
                    break;
                }
                let u = dc.min(cnt[k]);
                cost_c += u * k as i32;
                dc -= u;
            }
            cost_c += dc;
        }
    }
    let hz = dk + cost_c;
    let mut hs = 0;
    let mut def = needc - in_p - hp;
    while def > 0 {
        if hs >= nc && hs >= ne {
            return Core { hz, hs, in_c, in_p, hp, dk, ok: false };
        }
        def -= (if hs < big_o { 5 } else if hs < nc { 1 } else { 0 }) + (if hs < big_e { 5 } else if hs < ne { 1 } else { 0 });
        hs += 1;
    }
    Core { hz, hs, in_c, in_p, hp, dk, ok: true }
}

fn feats(pos: &Position, c: Color) -> [i32; 19] {
    let o = c ^ 1;
    let mut f = [0i32; 19];
    let a = core(pos, c, need(c));
    let b = core(pos, o, need(o));
    f[2] = !a.ok as i32;
    f[14] = !b.ok as i32;
    f[0] = a.hz.min(30);
    f[1] = a.hs.min(30);
    f[3] = a.dk;
    f[12] = b.hz.min(30);
    f[13] = b.hs.min(30);
    f[15] = b.dk;
    if f[2] != 0 {
        f[0] = 30;
        f[1] = 30;
    }
    if f[14] != 0 {
        f[12] = 30;
        f[13] = 30;
    }
    let zone = ZONE[c];
    let (ksq, eks) = (pos.king[c], pos.king[o]);
    let ekz = (rel_rank(c, eks) <= 2) as i32;
    f[4] = (10 - a.in_c).max(0);
    f[5] = (need(c) - a.in_p - a.hp).max(0);
    f[6] = (pos.by_color[o] & zone).count() as i32 - ekz;
    f[7] = (big(pos, o) & zone).count() as i32;
    let a1 = if KINGS || ksq < SQ_NB { KING_ATK[ksq] } else { Bb::ZERO };
    let mut a2 = a1;
    for t in a1 {
        a2 |= KING_ATK[t];
    }
    let df = (FILE_OF[ksq] as i32 - FILE_OF[eks] as i32).abs();
    let dr = (RANK_OF[ksq] as i32 - RANK_OF[eks] as i32).abs();
    let ekn = (df.max(dr) <= 2) as i32;
    f[8] = (pos.by_color[o] & a2).count() as i32 - ekn;
    f[9] = (pos.by_color[c] & a1).count() as i32;
    let eh = pos.hand[o];
    f[11] = hc(eh, &[BISHOP, ROOK]);
    f[10] = hc(eh, &SMALL) + f[11];
    f[16] = (need(o) - b.in_p - b.hp).max(0);
    f[17] = (c == pos.side) as i32;
    f[18] = (pos.by_color[c].count() as i32 - 1) + 4 * big(pos, c).count() as i32 + a.hp - need(c);
    f
}

const LGW: [f64; 25] = [-16.62405, 3.12244, -1.32202, -2.13258, 0.0, -0.25825, 0.42109, 0.17313, -0.07872, 0.08603, 0.0726, -0.056, -0.02769, -0.11897, 0.16415, 0.07048, -0.02976, 0.30097, 0.00676, 0.55958, 0.07459, 0.10185, 0.94601, 1.56971, 0.62469];

fn lg_z(pos: &Position, c: Color, r: i32, av: i32, lh: f64) -> f64 {
    let f = feats(pos, c);
    let t = logt();
    let (lr, lz, ls) = (log1p_r(r), t[f[0] as usize], t[f[1] as usize]);
    let x: [f64; 25] = [
        1.0, lr, lz, ls, f[2] as f64, lr * lz, lr * ls, f[3] as f64, f[4] as f64, f[5] as f64, f[6] as f64, f[7] as f64, f[8] as f64,
        f[9] as f64, f[10] as f64, f[11] as f64, f[14] as f64, f[15] as f64, f[16] as f64, f[17] as f64, f[18].clamp(-10, 10) as f64,
        t[f[12] as usize], t[f[13] as usize], flog(1.0 + av as f64 / 100.0), lh,
    ];
    let mut z = 0.0;
    for i in 0..25 {
        z = LGW[i].mul_add(x[i], z);
    }
    z
}

pub fn bias_fnv(b: &[i16]) -> u64 {
    let mut u: Vec<u64> = b.chunks_exact(4).map(|x| x.iter().rev().fold(0u64, |a, &y| a << 16 | y as u16 as u64)).collect();
    assert_eq!(u.len() % 16, 0);
    for v in u.chunks_exact_mut(16) {
        let (t0, t1) = (v[2], v[3]);
        v[2] = v[4];
        v[3] = v[5];
        v[4] = v[8];
        v[5] = v[9];
        v[8] = t0;
        v[9] = t1;
        let (t0, t1) = (v[6], v[7]);
        v[6] = v[12];
        v[7] = v[13];
        v[12] = v[10];
        v[13] = v[11];
        v[10] = t0;
        v[11] = t1;
    }
    let mut h = 14695981039346656037u64;
    for x in u {
        for byte in x.to_le_bytes() {
            h = (h ^ byte as u64).wrapping_mul(1099511628211);
        }
    }
    h
}

const H: usize = MLH_NF / 2;
const HN: usize = HALF / 2;

pub struct PleNet {
    q: Vec<i16>,
    b: f64,
    s: f64,
    file: Vec<usize>,
}

impl PleNet {
    pub fn new(ft_b: &[i16], ord: Option<&[usize]>) -> Option<PleNet> {
        let keep: Vec<usize> = if HALF == MLH_NF {
            if bias_fnv(ft_b) != MLH_NET {
                return None;
            }
            (0..H).collect()
        } else if cfg!(any(feature = "w2048", feature = "w1792")) {
            let (drop, net): (&[u16], u64) = if cfg!(feature = "w2048") {
                (&crate::mlh_w::W2048_DROP, crate::mlh_w::W2048_NET)
            } else {
                (&crate::mlh_w::W1792_DROP, crate::mlh_w::W1792_NET)
            };
            if bias_fnv(ft_b) != net {
                return None;
            }
            (0..H).filter(|n| !drop.contains(&(*n as u16))).collect()
        } else {
            return None;
        };
        if keep.len() != HN {
            return None;
        }
        let (wt, mu) = (&MLH_W, &MLH_MU);
        let (mut b, mut mx, mut sa) = (wt[MLH_NH + MLH_NF] as f64, 0.0f64, 0.0f64);
        for i in 0..MLH_NF {
            let w = wt[MLH_NH + i] as f64 / 127.0;
            mx = mx.max(w.abs());
            sa += w.abs();
            b = (-(mu[MLH_NH + i] as f64)).mul_add(wt[MLH_NH + i] as f64, b);
        }
        if !(mx > 0.0) {
            return None;
        }
        let s = (32767.0 / mx).min(2.1e9 / (255.0 * sa));
        let file: Vec<usize> = (0..HN).map(|c| keep[ord.map_or(c, |o| o[c])]).collect();
        let q = (0..2 * HN).map(|i| ((wt[MLH_NH + i / HN * H + file[i % HN]] as f64 / 127.0 * s).round()) as i16).collect();
        Some(PleNet { q, b, s, file })
    }

    fn dot(&self, acc: &[[i16; HALF]; 2], stm: Color) -> i32 {
        let mut d = 0i32;
        for p in 0..2 {
            let r = &acc[if p == 0 { stm } else { stm ^ 1 }];
            let q = &self.q[p * HN..(p + 1) * HN];
            for e in 0..HN {
                let x = (r[e].clamp(0, 127) as i32 * r[HN + e].clamp(0, 127) as i32) >> 7;
                d = d.wrapping_add(x * q[e] as i32);
            }
        }
        d
    }

    fn p(&self, pos: &Position, gp: &Gp, acc: &[[i16; HALF]; 2], r: i32) -> (f64, f64) {
        let y = mlh_hand(pos, gp, self.b) + self.dot(acc, pos.side) as f64 / self.s;
        let z = (log1p_r(r) - y.clamp(0.0, 7.0)) / SIGMA;
        (0.5 * crt::erfc(-z * 0.7071067811865476), y)
    }

    pub fn head(&self, pos: &Position, gp: &Gp, acc: &[[i16; HALF]; 2]) -> f64 {
        let mut tf = [0u8; MLH_NF];
        for p in 0..2 {
            let r = &acc[if p == 0 { pos.side } else { pos.side ^ 1 }];
            for c in 0..HN {
                tf[p * H + self.file[c]] = ((r[c].clamp(0, 127) as i32 * r[HN + c].clamp(0, 127) as i32) >> 7) as u8;
            }
        }
        let mut y = mlh_hand(pos, gp, MLH_W[MLH_NH + MLH_NF] as f64);
        for i in 0..MLH_NF {
            y = (tf[i] as f64 / 127.0 - MLH_MU[MLH_NH + i] as f64).mul_add(MLH_W[MLH_NH + i] as f64, y);
        }
        y
    }

    pub fn horizon(&self, pos: &Position, gp: &Gp, acc: &[[i16; HALF]; 2]) -> i32 {
        40.max((MLH_C as f64 * crt::expm1(self.head(pos, gp, acc).clamp(0.0, 7.0))) as i32)
    }

    #[cold]
    #[inline(never)]
    pub fn apply(&self, max: i32, pos: &Position, gp: &Gp, acc: &[[i16; HALF]; 2], v: i32) -> i32 {
        let r = max - pos.ply + 1;
        if r > GATE + SMOOTH || v == 0 {
            return v;
        }
        let q = self.p(pos, gp, acc, r).0.clamp(1e-6, 1.0 - 1e-6);
        let lead = if v > 0 { pos.side } else { pos.side ^ 1 };
        let mut p = 1.0 / (1.0 + fexp(-lg_z(pos, lead, r, v.abs(), flog(q / (1.0 - q)))));
        if r > GATE {
            p = (-(((GATE + SMOOTH - r) as f64 / SMOOTH as f64).clamp(0.0, 1.0))).mul_add(1.0 - p, 1.0);
        }
        let e = fexp(-(v as f64) / 600.0);
        let o = ((1.0 - p).mul_add(e, 1.0 + p) / (1.0 + p).mul_add(e, 1.0 - p)).clamp(1e-9 / (1.0 - 1e-9), (1.0 - 1e-9) / 1e-9);
        let lv = 600.0 * flog(o);
        ((if lv < 0.0 { lv - 0.5 } else { lv + 0.5 }) as i32).clamp(-VALUE_MAX_EVAL, VALUE_MAX_EVAL)
    }

    pub fn root(&self, max: i32, pos: &Position, gp: &Gp, acc: &[[i16; HALF]; 2]) -> (i32, f64, f64) {
        let r = max - pos.ply + 1;
        let (p, y) = self.p(pos, gp, acc, r);
        (r, y, p)
    }
}

fn mlh_hand(pos: &Position, gp: &Gp, mut y: f64) -> f64 {
    let ply = pos.ply as f64;
    let g = (gp.game_phase(pos) * 1e6).round();
    let hand = hc(pos.hand[0], &[PAWN, LANCE, KNIGHT, SILVER, BISHOP, ROOK, GOLD])
        + hc(pos.hand[1], &[PAWN, LANCE, KNIGHT, SILVER, BISHOP, ROOK, GOLD]);
    let h = [
        ply / 100.0,
        (ply / 100.0) * (ply / 100.0),
        g / 100.0,
        (g / 100.0) * (g / 100.0),
        g * ply / 1e4,
        (pos.occ().count() as i32 - 2) as f64 / 40.0,
        hand as f64 / 20.0,
    ];
    for i in 0..MLH_NH {
        y = (h[i] - MLH_MU[i] as f64).mul_add(MLH_W[i] as f64, y);
    }
    y
}

pub fn g6(x: f64) -> String {
    if x == 0.0 {
        return if x.is_sign_negative() { "-0" } else { "0" }.to_string();
    }
    if !x.is_finite() {
        return format!("{}", x);
    }
    let s = format!("{:.5e}", x);
    let (m, e) = s.split_once('e').unwrap();
    let e: i32 = e.parse().unwrap();
    let trim = |t: &str| -> String {
        if t.contains('.') { t.trim_end_matches('0').trim_end_matches('.').to_string() } else { t.to_string() }
    };
    if e < -4 || e >= 6 {
        format!("{}e{}{:02}", trim(m), if e < 0 { '-' } else { '+' }, e.abs())
    } else {
        trim(&format!("{:.*}", (5 - e) as usize, x))
    }
}
