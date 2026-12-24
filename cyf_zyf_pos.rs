#![allow(static_mut_refs, clippy::missing_safety_doc, clippy::needless_range_loop, clippy::collapsible_if, clippy::too_many_arguments)]

pub const MAXMOVES: usize = 1024;
pub const PAWN: i32 = 1;
pub const LANCE: i32 = 2;
pub const KNIGHT: i32 = 3;
pub const SILVER: i32 = 4;
pub const GOLD: i32 = 5;
pub const BISHOP: i32 = 6;
pub const ROOK: i32 = 7;
pub const KING: i32 = 8;
pub const PPAWN: i32 = 9;
pub const PLANCE: i32 = 10;
pub const PKNIGHT: i32 = 11;
pub const PSILVER: i32 = 12;
pub const HORSE: i32 = 13;
pub const DRAGON: i32 = 14;
pub const WOFF: i32 = 16;
pub const BLACK: i32 = 0;
pub const WHITE: i32 = 1;
pub const DROP_FROM: i32 = 0x7F;
use crate::types::KINGS;
pub const HN: usize = if KINGS { 19 } else { 40 };
const HAND_LIMIT: [i32; 8] = [0, 18, 4, 4, 4, 4, 2, 2];

#[inline(always)] pub const fn pcolor(pc: i32) -> i32 { (pc >= WOFF) as i32 }
#[inline(always)] pub const fn ptype(pc: i32) -> i32 { if pc >= WOFF { pc - WOFF } else { pc } }
#[inline(always)] pub const fn mkpc(pt: i32, col: i32) -> i32 { pt + if col == WHITE { WOFF } else { 0 } }
#[inline(always)] pub const fn mv(from: i32, to: i32, promo: i32, drop: i32) -> i32 { from | (to << 7) | (promo << 14) | (drop << 15) }
#[inline(always)] pub const fn m_from(m: i32) -> i32 { m & 0x7F }
#[inline(always)] pub const fn m_to(m: i32) -> i32 { (m >> 7) & 0x7F }
#[inline(always)] pub const fn m_promo(m: i32) -> i32 { (m >> 14) & 1 }
#[inline(always)] pub const fn m_drop(m: i32) -> i32 { (m >> 15) & 0xF }
#[inline(always)] pub const fn is_drop(m: i32) -> bool { m_from(m) == DROP_FROM }
#[inline(always)] pub const fn rnk(s: i32) -> i32 { s / 9 }
#[inline(always)] pub const fn col(s: i32) -> i32 { s % 9 }

pub const PROMO: [i32; 15] = [0, PPAWN, PLANCE, PKNIGHT, PSILVER, 0, HORSE, DRAGON, 0, 0, 0, 0, 0, 0, 0];
pub const DEMO: [i32; 15] = [0, 1, 2, 3, 4, 5, 6, 7, 8, PAWN, LANCE, KNIGHT, SILVER, BISHOP, ROOK];
pub static PROMO_T: [i32; 15] = PROMO;
pub static DEMO_T: [i32; 15] = DEMO;

const PAWN_D: [[i32; 2]; 1] = [[-1, 0]];
const KNIGHT_D: [[i32; 2]; 2] = [[-2, -1], [-2, 1]];
const SILVER_D: [[i32; 2]; 5] = [[-1, -1], [-1, 0], [-1, 1], [1, -1], [1, 1]];
const GOLD_D: [[i32; 2]; 6] = [[-1, -1], [-1, 0], [-1, 1], [0, -1], [0, 1], [1, 0]];
const KING_D: [[i32; 2]; 8] = [[-1, -1], [-1, 0], [-1, 1], [0, -1], [0, 1], [1, -1], [1, 0], [1, 1]];
const BISHOP_D: [[i32; 2]; 4] = [[-1, -1], [-1, 1], [1, -1], [1, 1]];
const ROOK_D: [[i32; 2]; 4] = [[-1, 0], [1, 0], [0, -1], [0, 1]];

pub type Bb = u128;
#[inline(always)] pub const fn ray_up(d: i32) -> bool { (0b1100_1010 >> d) & 1 != 0 }
#[inline(always)] pub fn lsb(m: Bb) -> i32 { let lo = m as u64; if lo != 0 { lo.trailing_zeros() as i32 } else { 64 + ((m >> 64) as u64).trailing_zeros() as i32 } }
#[inline(always)] pub fn msb(m: Bb) -> i32 { let hi = (m >> 64) as u64; if hi != 0 { 127 - hi.leading_zeros() as i32 } else { 63 - (m as u64).leading_zeros() as i32 } }
#[inline(always)] pub fn first(m: Bb, d: i32) -> i32 { if ray_up(d) { lsb(m) } else { msb(m) } }
#[inline(always)] pub const fn sqbb(s: i32) -> Bb { (1 as Bb) << s }
#[derive(Clone, Copy)]
pub struct Sqs(pub Bb);
impl Iterator for Sqs {
    type Item = i32;
    #[inline(always)]
    fn next(&mut self) -> Option<i32> {
        if self.0 == 0 { return None; }
        let s = lsb(self.0);
        self.0 &= self.0 - 1;
        Some(s)
    }
}

#[derive(Clone, Copy)]
pub struct StepAtk { pub q: i32, pub mask: u64 }

pub struct Tab {
    pub step_atk: [[[StepAtk; 16]; 81]; 2],
    pub step_atk_n: [[i32; 81]; 2],
    pub ray: [[[i32; 9]; 8]; 81],
    pub rayn: [[i32; 8]; 81],
    pub raybb: [[Bb; 8]; 81],
    pub stepbb: [[Bb; 81]; 2],
    pub mvstbb: [[[Bb; 81]; 15]; 2],
    pub mvreach: [[[Bb; 81]; 15]; 2],
    pub slom: [Bb; 32],
    pub sldm: [Bb; 32],
    pub orthbb: [Bb; 81],
    pub diagbb: [Bb; 81],
    pub step_rel: [[u64; 39]; 2],
    pub klzone: [[Bb; 81]; 2],
    pub mv_st: [[[[i32; 8]; 81]; 15]; 2],
    pub mv_stn: [[[i32; 81]; 15]; 2],
    pub mv_sdir: [[[i32; 4]; 15]; 2],
    pub mv_sdn: [[i32; 15]; 2],
    pub m1n_near: [[Bb; 81]; 2],
    pub z_piece: [[u64; 81]; 31],
    pub z_hand: [[[u64; HN]; 8]; 2],
    pub z_side: u64,
    pub y_psq: [[u64; 81]; 31],
    pub y_hand: [[u64; 8]; 2],
    pub y_side: u64,
}
pub static mut TAB: Tab = unsafe { std::mem::zeroed() };
pub const fn lance_in(by: i32) -> i32 { if by == BLACK { 1 } else { 0 } }

#[derive(Clone)]
pub struct Pos {
    pub b: [i32; 81],
    pub hand: [[i32; 8]; 2],
    pub side: i32,
    pub ksq: [i32; 2],
    pub key: u64,
    pub bkey: u64,
    pub ybk: u64,
    pub yhk: u64,
    pub occc: [Bb; 2],
    pub slo: [Bb; 2],
    pub sld: [Bb; 2],
}

#[derive(Clone, Copy)]
pub struct Undo { pub mv: i32, pub captured: i32, pub prevkey: u64, pub prev_bkey: u64, pub prev_ybk: u64, pub prev_yhk: u64 }

pub fn set_yo_keys(psq: &[[u64; 82]; 32], hand: &[[u64; 8]; 2], side: u64) {
    const YT: [usize; 15] = [0, 1, 2, 3, 4, 7, 5, 6, 8, 9, 10, 11, 12, 13, 14];
    unsafe {
        for pc in 0..31usize {
            for s in 0..81usize {
                let t = if pc >= 16 { pc - 16 } else { pc };
                TAB.y_psq[pc][s] = if !(1..=14).contains(&t) { 0 } else { psq[YT[t] + if pc >= 16 { 16 } else { 0 }][(8 - s % 9) * 9 + s / 9] };
            }
        }
        for c in 0..2 {
            for t in 0..8 {
                TAB.y_hand[c][t] = if (1..=7).contains(&t) { hand[c][YT[t]] } else { 0 };
            }
        }
        TAB.y_side = side;
    }
}

pub fn init_tables() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| unsafe { build_tables(&mut TAB) });
}

fn build_tables(t: &mut Tab) {
    let mut st = 0x1234567890ABCDEFu64;
    let mut next = || {
        st = st.wrapping_add(0x9E3779B97F4A7C15);
        let mut z = st;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58476D1CE4E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D049BB133111EB);
        z ^ (z >> 31)
    };
    for p in t.z_piece.iter_mut().flatten() { *p = next(); }
    for h in t.z_hand.iter_mut().flatten() { for n in 0..40 { let z = next(); if n < HN { h[n] = z; } } }
    t.z_side = next();

    let on = |r: i32, c: i32| (0..9).contains(&r) && (0..9).contains(&c);
    const RD: [[i32; 2]; 8] = [[-1, 0], [1, 0], [0, -1], [0, 1], [-1, -1], [-1, 1], [1, -1], [1, 1]];
    for s in 0..81usize {
        let (r, c) = (s as i32 / 9, s as i32 % 9);
        for d in 0..8 {
            let (mut n, mut rr, mut cc) = (0, r + RD[d][0], c + RD[d][1]);
            while on(rr, cc) {
                t.ray[s][d][n] = rr * 9 + cc;
                t.raybb[s][d] |= sqbb(rr * 9 + cc);
                n += 1;
                rr += RD[d][0];
                cc += RD[d][1];
            }
            t.rayn[s][d] = n as i32;
        }
        t.orthbb[s] = t.raybb[s][0] | t.raybb[s][1] | t.raybb[s][2] | t.raybb[s][3];
        t.diagbb[s] = t.raybb[s][4] | t.raybb[s][5] | t.raybb[s][6] | t.raybb[s][7];
    }
    for pc in 1..32 {
        let ty = ptype(pc);
        t.slom[pc as usize] = if ty == ROOK || ty == DRAGON || ty == LANCE { !0 } else { 0 };
        t.sldm[pc as usize] = if ty == BISHOP || ty == HORSE { !0 } else { 0 };
    }
    let gold = [GOLD, PPAWN, PLANCE, PKNIGHT, PSILVER];
    let mut steps: Vec<(i32, &[[i32; 2]])> = vec![(PAWN, &PAWN_D), (KNIGHT, &KNIGHT_D), (SILVER, &SILVER_D), (KING, &KING_D), (HORSE, &ROOK_D), (DRAGON, &BISHOP_D)];
    for g in gold { steps.push((g, &GOLD_D)); }
    for by in 0..2usize {
        let sgn = if by == 0 { 1 } else { -1 };
        for s in 0..81usize {
            let (r, c) = (s as i32 / 9, s as i32 % 9);
            let mut tmp = [0u64; 81];
            for (pt, d) in &steps {
                let mut n = 0;
                for d in d.iter() {
                    let (qr, qc) = (r - sgn * d[0], c - sgn * d[1]);
                    if on(qr, qc) { tmp[(qr * 9 + qc) as usize] |= 1u64 << mkpc(*pt, by as i32); }
                    let (nr, nc) = (r + sgn * d[0], c + sgn * d[1]);
                    if on(nr, nc) {
                        t.mv_st[by][*pt as usize][s][n] = nr * 9 + nc;
                        t.mvstbb[by][*pt as usize][s] |= sqbb(nr * 9 + nc);
                        n += 1;
                    }
                }
                t.mv_stn[by][*pt as usize][s] = n as i32;
            }
            let mut n = 0;
            for q in 0..81usize {
                if tmp[q] != 0 {
                    t.step_atk[by][s][n] = StepAtk { q: q as i32, mask: tmp[q] };
                    n += 1;
                    t.stepbb[by][s] |= sqbb(q as i32);
                    t.step_rel[by][q + 19 - s] = tmp[q];
                }
            }
            t.step_atk_n[by][s] = n as i32;
        }
        for s in 0..81usize {
            for d in KING_D {
                let (rr, cc) = (s as i32 / 9 + d[0], s as i32 % 9 + d[1]);
                if on(rr, cc) { t.klzone[by][s] |= t.stepbb[by][(rr * 9 + cc) as usize]; }
            }
        }
        t.mv_sdir[by][LANCE as usize][0] = by as i32;
        t.mv_sdn[by][LANCE as usize] = 1;
        for (pt, base) in [(BISHOP, 4), (HORSE, 4), (ROOK, 0), (DRAGON, 0)] {
            for i in 0..4 { t.mv_sdir[by][pt as usize][i] = base + i as i32; }
            t.mv_sdn[by][pt as usize] = 4;
        }
        for ty in 0..15usize {
            for s in 0..81usize {
                t.mvreach[by][ty][s] = t.mvstbb[by][ty][s];
                for di in 0..t.mv_sdn[by][ty] as usize { t.mvreach[by][ty][s] |= t.raybb[s][t.mv_sdir[by][ty][di] as usize]; }
            }
        }
        for dk in 0..81 {
            for s in 0..81usize {
                for ty in 1..15usize {
                    if ty as i32 == KING || t.mv_sdn[by][ty] != 0 { continue; }
                    let pt = PROMO[ty] as usize;
                    for k in 0..t.mv_stn[by][ty][s] as usize {
                        let to = t.mv_st[by][ty][s][k] as usize;
                        if t.mvstbb[by][ty][to] & sqbb(dk) != 0 || (pt != 0 && t.mvstbb[by][pt][to] & sqbb(dk) != 0) { t.m1n_near[by][dk as usize] |= sqbb(s as i32); }
                    }
                }
            }
        }
    }
}

fn char_type(c: u8) -> i32 {
    match c { b'P' => PAWN, b'L' => LANCE, b'N' => KNIGHT, b'S' => SILVER, b'G' => GOLD, b'B' => BISHOP, b'R' => ROOK, b'K' => KING, _ => 0 }
}

impl Pos {
    pub fn empty() -> Pos {
        Pos { b: [0; 81], hand: [[0; 8]; 2], side: 0, ksq: [-1; 2], key: 0, bkey: 0, ybk: 0, yhk: 0, occc: [0; 2], slo: [0; 2], sld: [0; 2] }
    }

    pub fn parse(sfen: &str) -> Option<Pos> {
        init_tables();
        let mut p = Pos::empty();
        let mut s = sfen.trim_start_matches(' ').as_bytes();
        let skip = |s: &mut &[u8]| while s.first() == Some(&b' ') { *s = &s[1..]; };
        if s.starts_with(b"sfen ") { s = &s[5..]; skip(&mut s); }
        let (mut r, mut c, mut promo) = (0i32, 0i32, false);
        while let Some(&ch) = s.first() {
            if ch == b' ' { break; }
            s = &s[1..];
            match ch {
                b'/' => { r += 1; c = 0; }
                b'+' => promo = true,
                b'1'..=b'9' => c += (ch - b'0') as i32,
                _ => {
                    let mut t = char_type(ch.to_ascii_uppercase());
                    if t == 0 { return None; }
                    if promo { t = PROMO[t as usize]; promo = false; if t == 0 { return None; } }
                    if !(0..=8).contains(&r) || !(0..=8).contains(&c) { return None; }
                    p.b[(r * 9 + c) as usize] = mkpc(t, if ch.is_ascii_uppercase() { BLACK } else { WHITE });
                    c += 1;
                }
            }
        }
        skip(&mut s);
        p.side = if s.first() == Some(&b'w') { WHITE } else { BLACK };
        if !s.is_empty() { s = &s[1..]; }
        skip(&mut s);
        if s.first() != Some(&b'-') {
            let mut num = 0i32;
            while let Some(&ch) = s.first() {
                if ch == b' ' { break; }
                s = &s[1..];
                if ch.is_ascii_digit() { num = (num * 10 + (ch - b'0') as i32).min(1000); continue; }
                let t = char_type(ch.to_ascii_uppercase());
                if t == 0 || t == KING { return None; }
                let h = &mut p.hand[if ch.is_ascii_uppercase() { 0 } else { 1 }][t as usize];
                *h += if num != 0 { num } else { 1 };
                if *h >= 39 || (KINGS && *h > HAND_LIMIT[t as usize]) { return None; }
                num = 0;
            }
        }
        p.refresh();
        if KINGS && (p.ksq[0] < 0 || p.ksq[1] < 0) { return None; }
        Some(p)
    }

    fn refresh(&mut self) {
        let t = unsafe { &TAB };
        let (mut b, mut yb, mut h, mut yh) = (0u64, 0u64, 0u64, 0u64);
        for s in 0..81usize {
            let pc = self.b[s];
            if pc == 0 { continue; }
            let (c, m) = (pcolor(pc) as usize, sqbb(s as i32));
            self.occc[c] |= m;
            self.slo[c] |= m & t.slom[pc as usize];
            self.sld[c] |= m & t.sldm[pc as usize];
            if ptype(pc) == KING { self.ksq[c] = s as i32; }
            b ^= t.z_piece[pc as usize][s];
            yb ^= t.y_psq[pc as usize][s];
        }
        for c in 0..2 {
            for ty in 1..8 {
                for n in 1..=self.hand[c][ty] as usize { h ^= t.z_hand[c][ty][n]; }
                yh = yh.wrapping_add(t.y_hand[c][ty].wrapping_mul(self.hand[c][ty] as u64));
            }
        }
        if self.side == WHITE { b ^= t.z_side; yb ^= t.y_side; }
        self.bkey = b;
        self.key = b ^ h;
        self.ybk = yb;
        self.yhk = yh;
    }

    pub fn pass(&mut self) {
        let t = unsafe { &TAB };
        self.side ^= 1;
        self.key ^= t.z_side;
        self.bkey ^= t.z_side;
        self.ybk ^= t.y_side;
    }
}

impl Pos {
    #[inline(always)] pub fn occ(&self) -> Bb { self.occc[0] | self.occc[1] }

    #[inline(always)]
    pub unsafe fn slide_att_occ(&self, sq: i32, by: i32, occ: Bb) -> bool {
        let slo = at!(self.slo, by);
        if slo & at!(TAB.orthbb, sq) != 0 {
            for d in 0..4 {
                let ray = at!(TAB.raybb, sq, d);
                if slo & ray == 0 { continue; }
                let pc = at!(self.b, first(occ & ray, d));
                if pcolor(pc) == by {
                    let t = ptype(pc);
                    if t == ROOK || t == DRAGON || (t == LANCE && d == lance_in(by)) { return true; }
                }
            }
        }
        let sld = at!(self.sld, by);
        if sld & at!(TAB.diagbb, sq) != 0 {
            for d in 4..8 {
                let ray = at!(TAB.raybb, sq, d);
                if sld & ray == 0 { continue; }
                let pc = at!(self.b, first(occ & ray, d));
                if pcolor(pc) == by {
                    let t = ptype(pc);
                    if t == BISHOP || t == HORSE { return true; }
                }
            }
        }
        false
    }
    #[inline(always)]
    pub unsafe fn step_att(&self, sq: i32, by: i32) -> bool {
        for q in Sqs(at!(self.occc, by) & at!(TAB.stepbb, by, sq)) {
            if (1u64 << at!(self.b, q)) & at!(TAB.step_rel, by, q - sq + 19) != 0 { return true; }
        }
        false
    }
    #[inline] pub unsafe fn is_attacked_occ(&self, sq: i32, by: i32, occ: Bb) -> bool { self.step_att(sq, by) || self.slide_att_occ(sq, by, occ) }
    #[inline(always)] pub unsafe fn is_attacked(&self, sq: i32, by: i32) -> bool { self.is_attacked_occ(sq, by, self.occ()) }
    #[inline(always)] pub unsafe fn king_move_safe(&self, from: i32, to: i32, side: i32) -> bool { !self.is_attacked_occ(to, side ^ 1, self.occ() & !sqbb(from)) }
    #[inline(always)]
    pub unsafe fn ring_step_att(&self, k: i32, by: i32) -> Bb {
        let mut sa = 0;
        for q in Sqs(at!(self.occc, by) & at!(TAB.klzone, by, k)) { sa |= at!(TAB.mvstbb, by, ptype(at!(self.b, q)), q); }
        sa
    }
    #[inline(always)] pub unsafe fn in_check(&self, c: i32) -> bool { let k = at!(self.ksq, c); (crate::types::KINGS || k >= 0) && self.is_attacked(k, c ^ 1) }

    pub unsafe fn nifu(&self, c: i32, file: i32) -> bool {
        let tg = mkpc(PAWN, c);
        (0..9).any(|r| at!(self.b, r * 9 + file) == tg)
    }
    #[inline]
    pub unsafe fn droppable_at(&self, c: i32, t: i32, to: i32) -> bool {
        match t {
            PAWN => !(last_rank(to, c) || self.nifu(c, col(to))),
            LANCE => !last_rank(to, c),
            KNIGHT => !last_two(to, c),
            _ => true,
        }
    }
}

#[inline(always)] pub const fn in_zone(s: i32, c: i32) -> bool { if c == BLACK { rnk(s) <= 2 } else { rnk(s) >= 6 } }
#[inline(always)] pub const fn last_rank(s: i32, c: i32) -> bool { if c == BLACK { rnk(s) == 0 } else { rnk(s) == 8 } }
#[inline(always)] pub const fn last_two(s: i32, c: i32) -> bool { if c == BLACK { rnk(s) <= 1 } else { rnk(s) >= 7 } }
#[inline(always)] pub const fn promotable(t: i32) -> bool { (0b1101_1110 >> t) & 1 != 0 && t < 8 }
#[inline(always)] pub const fn must_promote(t: i32, to: i32, c: i32) -> bool { ((t == PAWN || t == LANCE) && last_rank(to, c)) || (t == KNIGHT && last_two(to, c)) }

pub struct Moves { pub n: usize, pub m: [std::mem::MaybeUninit<i32>; MAXMOVES] }
impl Moves {
    #[inline(always)] pub fn new() -> Moves { Moves { n: 0, m: [std::mem::MaybeUninit::uninit(); MAXMOVES] } }
    #[inline(always)] pub fn push(&mut self, m: i32) { unsafe { self.m.get_unchecked_mut(self.n).write(m) }; self.n += 1; }
    #[inline(always)] pub fn all(&self) -> &[i32] { unsafe { std::slice::from_raw_parts(self.m.as_ptr() as *const i32, self.n) } }
    #[inline(always)] pub fn retain(&mut self, mut f: impl FnMut(i32) -> bool) {
        let mut k = 0;
        for i in 0..self.n {
            let m = unsafe { self.m.get_unchecked(i).assume_init() };
            if f(m) { unsafe { self.m.get_unchecked_mut(k).write(m) }; k += 1; }
        }
        self.n = k;
    }
}

#[inline(always)]
pub fn emit(from: i32, to: i32, t: i32, c: i32, out: &mut Moves) {
    if promotable(t) && (in_zone(from, c) || in_zone(to, c)) { out.push(mv(from, to, 1, 0)); }
    if !must_promote(t, to, c) { out.push(mv(from, to, 0, 0)); }
}

impl Pos {
    #[inline(always)]
    pub unsafe fn gen_board_z(&self, c: i32, out: &mut Moves, zone: Bb, disc: Option<&[i8; 81]>) {
        for s in Sqs(at!(self.occc, c)) {
            let t = ptype(at!(self.b, s));
            let mut zk = !0;
            if let Some(d) = disc {
                if at!(d, s) == 0 {
                    if at!(TAB.mvreach, c, t, s) & zone == 0 { continue; }
                    zk = zone;
                }
            }
            self.gen_piece(s, t, c, zk, out);
        }
    }
    #[inline(always)]
    pub unsafe fn gen_piece(&self, s: i32, t: i32, c: i32, zk: Bb, out: &mut Moves) {
        for k in 0..at!(TAB.mv_stn, c, t, s) {
            let to = at!(TAB.mv_st, c, t, s)[k as usize & 7];
            if zk & sqbb(to) == 0 { continue; }
            let tp = at!(self.b, to);
            if tp != 0 && (pcolor(tp) == c || ptype(tp) == KING) { continue; }
            emit(s, to, t, c, out);
        }
        for di in 0..at!(TAB.mv_sdn, c, t) {
            let dir = at!(TAB.mv_sdir, c, t, di);
            if zk & at!(TAB.raybb, s, dir) == 0 { continue; }
            for k in 0..at!(TAB.rayn, s, dir) {
                let to = at!(TAB.ray, s, dir, k);
                let tp = at!(self.b, to);
                if tp == 0 {
                    if zk & sqbb(to) != 0 { emit(s, to, t, c, out); }
                } else {
                    if pcolor(tp) != c && ptype(tp) != KING && zk & sqbb(to) != 0 { emit(s, to, t, c, out); }
                    break;
                }
            }
        }
    }
    pub unsafe fn gen_board(&self, c: i32, out: &mut Moves) { self.gen_board_z(c, out, !0, None) }
    pub unsafe fn gen_pseudo(&self, c: i32, out: &mut Moves) {
        self.gen_board(c, out);
        for t in PAWN..=ROOK {
            if at!(self.hand, c, t) == 0 { continue; }
            for to in 0..81 {
                if at!(self.b, to) == 0 && self.droppable_at(c, t, to) { out.push(mv(DROP_FROM, to, 0, t)); }
            }
        }
    }

    pub unsafe fn make(&mut self, m: i32) -> Undo {
        let c = self.side;
        let mut u = Undo { mv: m, captured: 0, prevkey: self.key, prev_bkey: self.bkey, prev_ybk: self.ybk, prev_yhk: self.yhk };
        let to = m_to(m);
        let tb = sqbb(to);
        if is_drop(m) {
            let dt = m_drop(m);
            let pc = mkpc(dt, c);
            let cnt = at!(self.hand, c, dt);
            self.key ^= at!(TAB.z_hand, c, dt, cnt);
            atm!(self.hand, c, dt) = cnt - 1;
            atm!(self.b, to) = pc;
            self.yhk = self.yhk.wrapping_sub(at!(TAB.y_hand, c, dt));
            atm!(self.occc, c) |= tb;
            atm!(self.slo, c) |= tb & at!(TAB.slom, pc);
            atm!(self.sld, c) |= tb & at!(TAB.sldm, pc);
            let z = at!(TAB.z_piece, pc, to);
            self.key ^= z;
            self.bkey ^= z;
            self.ybk ^= at!(TAB.y_psq, pc, to);
        } else {
            let from = m_from(m);
            let fb = sqbb(from);
            let moved = at!(self.b, from);
            let cap = at!(self.b, to);
            u.captured = cap;
            let z = at!(TAB.z_piece, moved, from);
            self.key ^= z;
            self.bkey ^= z;
            self.ybk ^= at!(TAB.y_psq, moved, from);
            atm!(self.b, from) = 0;
            atm!(self.occc, c) = (at!(self.occc, c) & !fb) | tb;
            atm!(self.slo, c) &= !fb;
            atm!(self.sld, c) &= !fb;
            if cap != 0 {
                let o = c ^ 1;
                atm!(self.occc, o) &= !tb;
                atm!(self.slo, o) &= !tb;
                atm!(self.sld, o) &= !tb;
                let z = at!(TAB.z_piece, cap, to);
                self.key ^= z;
                self.bkey ^= z;
                self.ybk ^= at!(TAB.y_psq, cap, to);
                let base = at!(DEMO_T, ptype(cap));
                let cnt = at!(self.hand, c, base);
                self.key ^= at!(TAB.z_hand, c, base, cnt + 1);
                atm!(self.hand, c, base) = cnt + 1;
                self.yhk = self.yhk.wrapping_add(at!(TAB.y_hand, c, base));
            }
            let mt = ptype(moved);
            let npc = mkpc(if m_promo(m) != 0 { at!(PROMO_T, mt) } else { mt }, c);
            atm!(self.b, to) = npc;
            let z = at!(TAB.z_piece, npc, to);
            self.key ^= z;
            self.bkey ^= z;
            self.ybk ^= at!(TAB.y_psq, npc, to);
            atm!(self.slo, c) |= tb & at!(TAB.slom, npc);
            atm!(self.sld, c) |= tb & at!(TAB.sldm, npc);
            if mt == KING { atm!(self.ksq, c) = to; }
        }
        self.side ^= 1;
        self.key ^= TAB.z_side;
        self.bkey ^= TAB.z_side;
        self.ybk ^= TAB.y_side;
        u
    }
    pub unsafe fn unmake(&mut self, u: &Undo) {
        self.side ^= 1;
        let c = self.side;
        let m = u.mv;
        let to = m_to(m);
        let tb = sqbb(to);
        self.key = u.prevkey;
        self.bkey = u.prev_bkey;
        self.ybk = u.prev_ybk;
        self.yhk = u.prev_yhk;
        if is_drop(m) {
            atm!(self.b, to) = 0;
            atm!(self.hand, c, m_drop(m)) += 1;
            atm!(self.occc, c) &= !tb;
            atm!(self.slo, c) &= !tb;
            atm!(self.sld, c) &= !tb;
        } else {
            let from = m_from(m);
            let fb = sqbb(from);
            let mut mt = ptype(at!(self.b, to));
            if m_promo(m) != 0 { mt = at!(DEMO_T, mt); }
            let pc = mkpc(mt, c);
            atm!(self.b, from) = pc;
            atm!(self.b, to) = u.captured;
            atm!(self.occc, c) = (at!(self.occc, c) & !tb) | fb;
            atm!(self.slo, c) = (at!(self.slo, c) & !tb) | (fb & at!(TAB.slom, pc));
            atm!(self.sld, c) = (at!(self.sld, c) & !tb) | (fb & at!(TAB.sldm, pc));
            if u.captured != 0 {
                let o = c ^ 1;
                atm!(self.occc, o) |= tb;
                atm!(self.slo, o) |= tb & at!(TAB.slom, u.captured);
                atm!(self.sld, o) |= tb & at!(TAB.sldm, u.captured);
                atm!(self.hand, c, at!(DEMO_T, ptype(u.captured))) -= 1;
            }
            if mt == KING { atm!(self.ksq, c) = from; }
        }
    }
    #[inline(always)]
    pub unsafe fn child_key(&self, m: i32) -> u64 {
        let c = self.side;
        let mut k = self.key ^ TAB.z_side;
        let to = m_to(m);
        if is_drop(m) {
            let dt = m_drop(m);
            return k ^ at!(TAB.z_hand, c, dt, at!(self.hand, c, dt)) ^ at!(TAB.z_piece, mkpc(dt, c), to);
        }
        let from = m_from(m);
        let (moved, cap) = (at!(self.b, from), at!(self.b, to));
        k ^= at!(TAB.z_piece, moved, from);
        if cap != 0 {
            let base = at!(DEMO_T, ptype(cap));
            k ^= at!(TAB.z_piece, cap, to) ^ at!(TAB.z_hand, c, base, at!(self.hand, c, base) + 1);
        }
        let mt = ptype(moved);
        k ^ at!(TAB.z_piece, mkpc(if m_promo(m) != 0 { at!(PROMO_T, mt) } else { mt }, c), to)
    }
}
