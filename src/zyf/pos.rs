#![allow(static_mut_refs, clippy::missing_safety_doc, clippy::needless_range_loop, clippy::collapsible_if, clippy::too_many_arguments)]

pub const MAXMOVES: usize = 600;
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
    pub static PROMO_PC: [u8; 32] = {
    let mut t = [0u8; 32];
    let mut pc = 0;
    while pc < 32 {
        let pt = if pc >= 16 { pc - 16 } else { pc };
        let up = if pt < 15 && PROMO[pt] != 0 { PROMO[pt] as usize } else { pt };
        t[pc] = (up + if pc >= 16 { 16 } else { 0 }) as u8;
        pc += 1;
    }
    t
};
pub static DEMO_PC: [u8; 32] = {
    let mut t = [0u8; 32];
    let mut pc = 0;
    while pc < 32 {
        let pt = if pc >= 16 { pc - 16 } else { pc };
        t[pc] = if pt < 15 { DEMO[pt] as u8 } else { 0 };
        pc += 1;
    }
    t
};

const PAWN_D: [[i32; 2]; 1] = [[-1, 0]];
const KNIGHT_D: [[i32; 2]; 2] = [[-2, -1], [-2, 1]];
const SILVER_D: [[i32; 2]; 5] = [[-1, -1], [-1, 0], [-1, 1], [1, -1], [1, 1]];
const GOLD_D: [[i32; 2]; 6] = [[-1, -1], [-1, 0], [-1, 1], [0, -1], [0, 1], [1, 0]];
const KING_D: [[i32; 2]; 8] = [[-1, -1], [-1, 0], [-1, 1], [0, -1], [0, 1], [1, -1], [1, 0], [1, 1]];
const BISHOP_D: [[i32; 2]; 4] = [[-1, -1], [-1, 1], [1, -1], [1, 1]];
const ROOK_D: [[i32; 2]; 4] = [[-1, 0], [1, 0], [0, -1], [0, 1]];

pub type Bb = u128;
pub const BOARD_BB: Bb = (1u128 << 81) - 1;
pub const NOT_COL0: Bb = {
    let mut m = 0u128;
    let mut s = 0;
    while s < 81 { if s % 9 != 0 { m |= 1u128 << s; } s += 1; }
    m
};
pub const NOT_COL8: Bb = {
    let mut m = 0u128;
    let mut s = 0;
    while s < 81 { if s % 9 != 8 { m |= 1u128 << s; } s += 1; }
    m
};

pub const AC_PAWN: usize = 0;
pub const AC_LANCE: usize = 1;
pub const AC_KNIGHT: usize = 2;
pub const AC_SILVER: usize = 3;
pub const AC_GOLD: usize = 4;
pub const AC_BISHOP: usize = 5;
pub const AC_ROOK: usize = 6;
pub const AC_KING: usize = 7;
pub const AC_HORSE: usize = 8;
pub const AC_DRAGON: usize = 9;
pub static AC_PC: [u8; 32] = {
    const PT: [u8; 16] = [0, 0, 1, 2, 3, 4, 5, 6, 7, 4, 4, 4, 4, 8, 9, 0];
    let mut t = [0u8; 32];
    let mut pc = 0;
    while pc < 32 {
        t[pc] = PT[if pc >= 16 { pc - 16 } else { pc }];
        pc += 1;
    }
    t
};

#[derive(Clone, Copy)]
#[repr(C, align(16))]
pub struct Step5 {
    pub fwd1: [Bb; 2],
    pub fdiag: [Bb; 2],
    pub sb_orth: [Bb; 2],
    pub bdiag: [Bb; 2],
    pub kjump: [Bb; 2],
}

pub static SQBB: [Bb; 81] = {
    let mut t = [0u128; 81];
    let mut s = 0;
    while s < 81 { t[s] = 1u128 << s; s += 1; }
    t
};
pub static RANK_SH: [u8; 81] = {
    let mut t = [0u8; 81];
    let mut s = 0;
    while s < 81 { t[s] = ((s / 9) * 9) as u8; s += 1; }
    t
};
pub static COL_OF: [u8; 81] = {
    let mut t = [0u8; 81];
    let mut s = 0;
    while s < 81 { t[s] = (s % 9) as u8; s += 1; }
    t
};
pub static LINE_ATT: [[u16; 512]; 9] = {
    let mut t = [[0u16; 512]; 9];
    let mut i = 0;
    while i < 9 {
        let mut o = 0usize;
        while o < 512 {
            let mut a = 0u16;
            let mut j = i as i32 + 1;
            while j < 9 { a |= 1 << j; if (o >> j) & 1 != 0 { break; } j += 1; }
            let mut j = i as i32 - 1;
            while j >= 0 { a |= 1 << j; if (o >> j) & 1 != 0 { break; } j -= 1; }
            t[i][o] = a;
            o += 1;
        }
        i += 1;
    }
    t
};

#[inline(always)] pub const fn ray_up(d: i32) -> bool { (0b1100_1010 >> d) & 1 != 0 }
#[inline(always)] pub fn lsb(m: Bb) -> i32 { let lo = m as u64; if lo != 0 { lo.trailing_zeros() as i32 } else { 64 + ((m >> 64) as u64).trailing_zeros() as i32 } }
#[inline(always)] pub fn msb(m: Bb) -> i32 { let hi = (m >> 64) as u64; if hi != 0 { 127 - hi.leading_zeros() as i32 } else { 63 - (m as u64).leading_zeros() as i32 } }
#[inline(always)] pub fn first(m: Bb, d: i32) -> i32 { if ray_up(d) { lsb(m) } else { msb(m) } }
#[inline(always)] pub fn sqbb(s: i32) -> Bb { unsafe { *SQBB.get_unchecked(s as usize) } }
#[inline(always)] pub const fn sqbb_const(s: i32) -> Bb { (1 as Bb) << s }

#[derive(Clone, Copy)]
pub struct SqsIter { lo: u64, hi: u64 }
#[inline(always)]
#[allow(non_snake_case)]
pub fn Sqs(b: Bb) -> SqsIter { SqsIter { lo: b as u64, hi: (b >> 64) as u64 } }
impl Iterator for SqsIter {
    type Item = i32;
    #[inline(always)]
    fn next(&mut self) -> Option<i32> {
        if self.lo != 0 {
            let s = self.lo.trailing_zeros() as i32;
            self.lo &= self.lo - 1;
            Some(s)
        } else if self.hi != 0 {
            let s = 64 + self.hi.trailing_zeros() as i32;
            self.hi &= self.hi - 1;
            Some(s)
        } else {
            None
        }
    }
}

#[derive(Clone, Copy)]
#[repr(C, align(32))]
pub struct Rays(pub [u64; 4]);
#[derive(Clone, Copy)]
#[repr(C, align(64))]
pub struct Rays2(pub [Rays; 2]);

#[cfg(target_feature = "avx2")]
mod hq {
    use super::*;
    use core::arch::x86_64::*;
    #[inline(always)]
    unsafe fn turn(v: __m256i) -> __m256i {
        _mm256_shuffle_epi8(v, _mm256_set_epi8(0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 15, 14, 13, 12, 11, 10, 9, 8, 7, 6, 5, 4, 3, 2, 1, 0))
    }
    #[inline(always)]
    unsafe fn both(o: __m256i, r: &Rays) -> __m256i {
        let m = _mm256_load_si256(r as *const Rays as *const __m256i);
        let b = _mm256_and_si256(o, m);
        let z = _mm256_cmpeq_epi64(b, _mm256_setzero_si256());
        let t = _mm256_add_epi64(b, _mm256_unpacklo_epi64(_mm256_set1_epi64x(-1), z));
        _mm256_and_si256(_mm256_xor_si256(b, t), m)
    }
    #[inline(always)]
    unsafe fn board(occ: Bb) -> __m256i {
        turn(_mm256_broadcastsi128_si256(_mm_set_epi64x((occ >> 64) as i64, occ as i64)))
    }
    #[inline(always)]
    unsafe fn join(a: __m256i) -> Bb {
        let a = turn(a);
        let r = _mm_or_si128(_mm256_castsi256_si128(a), _mm256_extracti128_si256::<1>(a));
        (_mm_cvtsi128_si64(r) as u64 as u128) | ((_mm_extract_epi64::<1>(r) as u64 as u128) << 64)
    }
    #[inline(always)]
    pub unsafe fn one(r: &Rays, occ: Bb) -> Bb { join(both(board(occ), r)) }
    #[inline(always)]
    pub unsafe fn two(r: &Rays2, occ: Bb) -> Bb {
        let o = board(occ);
        join(_mm256_or_si256(both(o, &r.0[0]), both(o, &r.0[1])))
    }
    #[inline(always)]
    pub unsafe fn file_diag(f: &Rays, d: &Rays2, occ: Bb) -> Bb {
        let o = board(occ);
        join(_mm256_or_si256(both(o, f), _mm256_or_si256(both(o, &d.0[0]), both(o, &d.0[1]))))
    }
    #[inline(always)]
    pub unsafe fn hits_one(r: &Rays, occ: Bb, mask: Bb) -> bool {
        _mm256_testz_si256(both(board(occ), r), board(mask)) == 0
    }
    #[inline(always)]
    pub unsafe fn hits_two(r: &Rays2, occ: Bb, mask: Bb) -> bool {
        let o = board(occ);
        let a = _mm256_or_si256(both(o, &r.0[0]), both(o, &r.0[1]));
        _mm256_testz_si256(a, board(mask)) == 0
    }
}
#[cfg(not(target_feature = "avx2"))]
mod hq {
    use super::*;
    #[inline(always)]
    pub unsafe fn one(r: &Rays, occ: Bb) -> Bb {
        let r = &r.0;
        let mu = r[0] as u128 | ((r[1] as u128) << 64);
        let md = r[2] as u128 | ((r[3] as u128) << 64);
        let f = |b: u128| b ^ b.wrapping_sub(1);
        (f(occ & mu) & mu) | (f(occ.swap_bytes() & md) & md).swap_bytes()
    }
    #[inline(always)]
    pub unsafe fn two(r: &Rays2, occ: Bb) -> Bb { one(&r.0[0], occ) | one(&r.0[1], occ) }
    #[inline(always)]
    pub unsafe fn hits_one(r: &Rays, occ: Bb, mask: Bb) -> bool { (one(r, occ) & mask) != 0 }
    #[inline(always)]
    pub unsafe fn hits_two(r: &Rays2, occ: Bb, mask: Bb) -> bool { (two(r, occ) & mask) != 0 }
}

#[inline(always)]
pub unsafe fn rank_att(sq: i32, occ: Bb) -> Bb {
    let sh = *RANK_SH.get_unchecked(sq as usize) as u32;
    let c = *COL_OF.get_unchecked(sq as usize) as usize;
    let o = ((occ >> sh) as usize) & 0x1FF;
    (*LINE_ATT.get_unchecked(c).get_unchecked(o) as u128) << sh
}
#[inline(always)]
pub unsafe fn file_att(sq: i32, occ: Bb) -> Bb { hq::one(TAB.file_rays.get_unchecked(sq as usize), occ) }
#[inline(always)]
pub unsafe fn orth_att(sq: i32, occ: Bb) -> Bb { rank_att(sq, occ) | file_att(sq, occ) }
#[inline(always)]
pub unsafe fn orth_att_masked(sq: i32, occ: Bb, mask: Bb) -> Bb {
    let mut r = 0;
    if (mask & at!(TAB.rank_bb_sq, sq)) != 0 { r |= rank_att(sq, occ); }
    if (mask & at!(TAB.file_bb_sq, sq)) != 0 { r |= file_att(sq, occ); }
    r & mask
}
#[inline(always)]
pub unsafe fn orth_hits(sq: i32, occ: Bb, mask: Bb) -> bool {
    let rm = mask & at!(TAB.rank_bb_sq, sq);
    if rm != 0 && (rank_att(sq, occ) & rm) != 0 { return true; }
    let fm = mask & at!(TAB.file_bb_sq, sq);
    fm != 0 && hq::hits_one(TAB.file_rays.get_unchecked(sq as usize), occ, fm)
}
#[inline(always)]
pub unsafe fn diag_att(sq: i32, occ: Bb) -> Bb { hq::two(TAB.diag_rays.get_unchecked(sq as usize), occ) }
#[inline(always)]
pub unsafe fn diag_hits(sq: i32, occ: Bb, mask: Bb) -> bool { hq::hits_two(TAB.diag_rays.get_unchecked(sq as usize), occ, mask) }
#[inline(always)]
pub unsafe fn lance_att(by: i32, sq: i32, occ: Bb) -> Bb { file_att(sq, occ) & at!(TAB.lance_out_bb, by, sq) }

#[derive(Clone, Copy)]
pub struct StepAtk { pub q: u32, pub mask: u32 }

pub struct Tab {
    pub step_atk: [[[StepAtk; 16]; 81]; 2],
    pub step_atk_n: [[u8; 81]; 2],
    pub ray: [[[u8; 9]; 8]; 81],
    pub rayn: [[u8; 8]; 81],
    pub raybb: [[Bb; 8]; 81],
    pub file_rays: [Rays; 81],
    pub diag_rays: [Rays2; 81],
    pub lance_in_bb: [[Bb; 2]; 81],
    pub lance_out_bb: [[Bb; 81]; 2],
    pub stepbb: [[Bb; 81]; 2],
    pub mvstbb: [[[Bb; 81]; 15]; 2],
    pub mvreach: [[[Bb; 81]; 15]; 2],
    pub sldm: [Bb; 32],
    pub rdm: [Bb; 32],
    pub lancem: [Bb; 32],
    pub pawnm: [Bb; 32],
    pub filebb: [Bb; 9],
    pub rank_bb_sq: [Bb; 81],
    pub file_bb_sq: [Bb; 81],
    pub zone_bb: [Bb; 2],
    pub drop_ok: [[Bb; 8]; 2],
    pub between: [[Bb; 81]; 81],
    pub orthbb: [Bb; 81],
    pub diagbb: [Bb; 81],
    pub step_rel: [[u32; 39]; 2],
    pub klzone: [[Bb; 81]; 2],
    pub mv_st: [[[[u8; 8]; 81]; 15]; 2],
    pub mv_stn: [[[u8; 81]; 15]; 2],
    pub mv_sdir: [[[u8; 4]; 15]; 2],
    pub mv_sdn: [[u8; 15]; 2],
    pub step5: [Step5; 81],
    pub chk_src_l: [[Bb; 81]; 2],
    pub chk_src_n: [[Bb; 81]; 2],
    pub chk_src_s: [[Bb; 81]; 2],
    pub chk_src_g: [[Bb; 81]; 2],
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
#[repr(C)]
pub struct Pos {
    pub b: [u8; 81],
    pub hand: [[u8; 8]; 2],
    pub side: i32,
    pub ksq: [i8; 2],
    pub bkey: u64,
    pub occc: [Bb; 2],
    pub abb: [[Bb; 2]; 10],
}

#[derive(Clone, Copy)]
pub struct Undo { pub mv: i32, pub captured: u8, pub moved: u8, pub prev_bkey: u64 }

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

fn make_rays(up: Bb, dn: Bb) -> Rays {
    let dr = dn.swap_bytes();
    Rays([up as u64, (up >> 64) as u64, dr as u64, (dr >> 64) as u64])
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
    t.z_piece[0] = [0u64; 81];

    let on = |r: i32, c: i32| (0..9).contains(&r) && (0..9).contains(&c);
    const RD: [[i32; 2]; 8] = [[-1, 0], [1, 0], [0, -1], [0, 1], [-1, -1], [-1, 1], [1, -1], [1, 1]];
    for s in 0..81usize {
        let (r, c) = (s as i32 / 9, s as i32 % 9);
        for d in 0..8 {
            let (mut n, mut rr, mut cc) = (0, r + RD[d][0], c + RD[d][1]);
            while on(rr, cc) {
                t.ray[s][d][n] = (rr * 9 + cc) as u8;
                t.raybb[s][d] |= sqbb_const(rr * 9 + cc);
                n += 1;
                rr += RD[d][0];
                cc += RD[d][1];
            }
            t.rayn[s][d] = n as u8;
        }
        t.orthbb[s] = t.raybb[s][0] | t.raybb[s][1] | t.raybb[s][2] | t.raybb[s][3];
        t.diagbb[s] = t.raybb[s][4] | t.raybb[s][5] | t.raybb[s][6] | t.raybb[s][7];
        t.file_rays[s] = make_rays(t.raybb[s][1], t.raybb[s][0]);
        t.diag_rays[s] = Rays2([make_rays(t.raybb[s][7], t.raybb[s][4]), make_rays(t.raybb[s][6], t.raybb[s][5])]);
        t.lance_in_bb[s][0] = t.raybb[s][1];
        t.lance_in_bb[s][1] = t.raybb[s][0];
        t.lance_out_bb[0][s] = t.raybb[s][0];
        t.lance_out_bb[1][s] = t.raybb[s][1];
        t.filebb[c as usize] |= sqbb_const(s as i32);
        if r <= 2 { t.zone_bb[0] |= sqbb_const(s as i32); }
        if r >= 6 { t.zone_bb[1] |= sqbb_const(s as i32); }
        for d in 0..8 {
            let mut btw: Bb = 0;
            for i in 0..t.rayn[s][d] as usize {
                let q = t.ray[s][d][i] as usize;
                t.between[s][q] = btw;
                btw |= sqbb_const(q as i32);
            }
        }
    }
    for s in 0..81usize {
        t.rank_bb_sq[s] = 0x1FFu128 << ((s / 9) * 9);
        t.file_bb_sq[s] = t.filebb[s % 9];
    }
    let rank0: Bb = 0x1FF;
    let rank8: Bb = 0x1FFu128 << 72;
    let rank01: Bb = (1u128 << 18) - 1;
    let rank78: Bb = rank01 << 63;
    for c in 0..2 {
        for ty in 1..8 { t.drop_ok[c][ty] = BOARD_BB; }
        let last = if c == 0 { rank0 } else { rank8 };
        let last2 = if c == 0 { rank01 } else { rank78 };
        t.drop_ok[c][PAWN as usize] = BOARD_BB & !last;
        t.drop_ok[c][LANCE as usize] = BOARD_BB & !last;
        t.drop_ok[c][KNIGHT as usize] = BOARD_BB & !last2;
    }
    for pc in 1..32 {
        let ty = ptype(pc);
        t.sldm[pc as usize] = if ty == BISHOP || ty == HORSE { !0 } else { 0 };
        t.rdm[pc as usize] = if ty == ROOK || ty == DRAGON { !0 } else { 0 };
        t.lancem[pc as usize] = if ty == LANCE { !0 } else { 0 };
        t.pawnm[pc as usize] = if ty == PAWN { !0 } else { 0 };
    }
    let gold = [GOLD, PPAWN, PLANCE, PKNIGHT, PSILVER];
    let mut steps: Vec<(i32, &[[i32; 2]])> = vec![(PAWN, &PAWN_D), (KNIGHT, &KNIGHT_D), (SILVER, &SILVER_D), (KING, &KING_D), (HORSE, &ROOK_D), (DRAGON, &BISHOP_D)];
    for g in gold { steps.push((g, &GOLD_D)); }
    for by in 0..2usize {
        let sgn = if by == 0 { 1 } else { -1 };
        for s in 0..81usize {
            let (r, c) = (s as i32 / 9, s as i32 % 9);
            let mut tmp = [0u32; 81];
            for (pt, d) in &steps {
                let mut n = 0;
                for d in d.iter() {
                    let (qr, qc) = (r - sgn * d[0], c - sgn * d[1]);
                    if on(qr, qc) { tmp[(qr * 9 + qc) as usize] |= 1u32 << mkpc(*pt, by as i32); }
                    let (nr, nc) = (r + sgn * d[0], c + sgn * d[1]);
                    if on(nr, nc) {
                        t.mv_st[by][*pt as usize][s][n] = (nr * 9 + nc) as u8;
                        t.mvstbb[by][*pt as usize][s] |= sqbb_const(nr * 9 + nc);
                        n += 1;
                    }
                }
                t.mv_stn[by][*pt as usize][s] = n as u8;
            }
            let mut n = 0;
            for q in 0..81usize {
                if tmp[q] != 0 {
                    t.step_atk[by][s][n] = StepAtk { q: q as u32, mask: tmp[q] };
                    n += 1;
                    t.stepbb[by][s] |= sqbb_const(q as i32);
                    t.step_rel[by][q + 19 - s] = tmp[q];
                }
            }
            t.step_atk_n[by][s] = n as u8;
        }
        for s in 0..81usize {
            for d in KING_D {
                let (rr, cc) = (s as i32 / 9 + d[0], s as i32 % 9 + d[1]);
                if on(rr, cc) { t.klzone[by][s] |= t.stepbb[by][(rr * 9 + cc) as usize]; }
            }
        }
        t.mv_sdir[by][LANCE as usize][0] = by as u8;
        t.mv_sdn[by][LANCE as usize] = 1;
        for (pt, base) in [(BISHOP, 4u8), (HORSE, 4), (ROOK, 0), (DRAGON, 0)] {
            for i in 0..4 { t.mv_sdir[by][pt as usize][i] = base + i as u8; }
            t.mv_sdn[by][pt as usize] = 4;
        }
        for ty in 0..15usize {
            for s in 0..81usize {
                t.mvreach[by][ty][s] = t.mvstbb[by][ty][s];
                for di in 0..t.mv_sdn[by][ty] as usize { t.mvreach[by][ty][s] |= t.raybb[s][t.mv_sdir[by][ty][di] as usize]; }
            }
        }
        for dk in 0..81 {
            for ty in 1..15usize {
                if ty as i32 == KING || t.mv_sdn[by][ty] != 0 { continue; }
                let pt = PROMO[ty] as usize;
                for s in 0..81usize {
                    for k in 0..t.mv_stn[by][ty][s] as usize {
                        let to = t.mv_st[by][ty][s][k] as usize;
                        if t.mvstbb[by][ty][to] & sqbb_const(dk) != 0 || (pt != 0 && t.mvstbb[by][pt][to] & sqbb_const(dk) != 0) {
                            t.m1n_near[by][dk as usize] |= sqbb_const(s as i32);
                        }
                    }
                }
            }
        }
        for s in 0..81usize {
            let (r, c) = (s as i32 / 9, s as i32 % 9);
            let mut m: (Bb, Bb, Bb, Bb, Bb) = (0, 0, 0, 0, 0);
            let add = | dst: &mut Bb, dr: i32, dc: i32 | {
                let (qr, qc) = (r - sgn * dr, c - sgn * dc);
                if on(qr, qc) { *dst |= sqbb_const(qr * 9 + qc); }
            };
            add(&mut m.0, -1, 0);
            add(&mut m.1, -1, -1);
            add(&mut m.1, -1, 1);
            add(&mut m.2, 0, -1);
            add(&mut m.2, 0, 1);
            add(&mut m.2, 1, 0);
            add(&mut m.3, 1, -1);
            add(&mut m.3, 1, 1);
            add(&mut m.4, -2, -1);
            add(&mut m.4, -2, 1);
            let n = &mut t.step5[s];
            (n.fwd1[by], n.fdiag[by], n.sb_orth[by], n.bdiag[by], n.kjump[by]) = (m.0, m.1, m.2, m.3, m.4);
        }
    }
    for by in 0..2usize {
        let def = by ^ 1;
        let zone = t.zone_bb[by];
        for dk in 0..81usize {
            let gold_dk = t.mvstbb[def][GOLD as usize][dk];
            let lance_dk = t.lance_in_bb[dk][by];
            let knight_dk = t.mvstbb[def][KNIGHT as usize][dk];
            let silver_dk = t.mvstbb[def][SILVER as usize][dk];
            for s in 0..81usize {
                let sb = sqbb_const(s as i32);
                let in_z = (zone & sb) != 0;
                let rn = t.mvreach[by][KNIGHT as usize][s];
                if (rn & knight_dk) != 0 || ((if in_z { rn } else { rn & zone }) & gold_dk) != 0 { t.chk_src_n[by][dk] |= sb; }
                let rs = t.mvreach[by][SILVER as usize][s];
                if (rs & silver_dk) != 0 || ((if in_z { rs } else { rs & zone }) & gold_dk) != 0 { t.chk_src_s[by][dk] |= sb; }
                if (t.mvreach[by][GOLD as usize][s] & gold_dk) != 0 { t.chk_src_g[by][dk] |= sb; }
                let rl = t.mvreach[by][LANCE as usize][s];
                if (rl & lance_dk) != 0 || ((if in_z { rl } else { rl & zone }) & gold_dk) != 0 { t.chk_src_l[by][dk] |= sb; }
            }
        }
    }
}

fn char_type(c: u8) -> i32 {
    match c { b'P' => PAWN, b'L' => LANCE, b'N' => KNIGHT, b'S' => SILVER, b'G' => GOLD, b'B' => BISHOP, b'R' => ROOK, b'K' => KING, _ => 0 }
}

impl Pos {
    pub fn empty() -> Pos {
        Pos { b: [0; 81], hand: [[0; 8]; 2], side: 0, ksq: [-1; 2], bkey: 0, occc: [0; 2], abb: [[0; 2]; 10] }
    }

    #[inline(always)] pub unsafe fn pawns(&self, c: i32) -> Bb { *self.abb.get_unchecked(AC_PAWN).get_unchecked(c as usize) }
    #[inline(always)] pub unsafe fn lances(&self, c: i32) -> Bb { *self.abb.get_unchecked(AC_LANCE).get_unchecked(c as usize) }
    #[inline(always)] pub unsafe fn knights(&self, c: i32) -> Bb { *self.abb.get_unchecked(AC_KNIGHT).get_unchecked(c as usize) }
    #[inline(always)] pub unsafe fn silvers(&self, c: i32) -> Bb { *self.abb.get_unchecked(AC_SILVER).get_unchecked(c as usize) }
    #[inline(always)] pub unsafe fn golds(&self, c: i32) -> Bb { *self.abb.get_unchecked(AC_GOLD).get_unchecked(c as usize) }
    #[inline(always)] pub unsafe fn sld(&self, c: i32) -> Bb {
        let a = |i: usize| *self.abb.get_unchecked(i).get_unchecked(c as usize);
        a(AC_BISHOP) | a(AC_HORSE)
    }
    #[inline(always)] pub unsafe fn rd(&self, c: i32) -> Bb {
        let a = |i: usize| *self.abb.get_unchecked(i).get_unchecked(c as usize);
        a(AC_ROOK) | a(AC_DRAGON)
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
                    p.b[(r * 9 + c) as usize] = mkpc(t, if ch.is_ascii_uppercase() { BLACK } else { WHITE }) as u8;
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
                let nv = *h as i32 + if num != 0 { num } else { 1 };
                if nv >= 39 || (KINGS && nv > HAND_LIMIT[t as usize]) { return None; }
                *h = nv as u8;
                num = 0;
            }
        }
        p.refresh();
        if KINGS && (p.ksq[0] < 0 || p.ksq[1] < 0) { return None; }
        Some(p)
    }

    pub fn refresh(&mut self) {
        let t = unsafe { &TAB };
        let mut b = 0u64;
        for s in 0..81usize {
            let pc = self.b[s] as i32;
            if pc == 0 { continue; }
            let (c, m) = (pcolor(pc) as usize, sqbb(s as i32));
            self.occc[c] |= m;
            self.abb[AC_PC[pc as usize] as usize][c] |= m;
            if ptype(pc) == KING { self.ksq[c] = s as i8; }
            b ^= t.z_piece[pc as usize][s];
        }
        if self.side == WHITE { b ^= t.z_side; }
        self.bkey = b;
    }

    #[inline]
    pub fn full_key(&self) -> u64 {
        let t = unsafe { &TAB };
        let mut h = 0u64;
        for c in 0..2 {
            for ty in 1..8 {
                let cnt = (self.hand[c][ty] as usize).min(HN - 1);
                for n in 1..=cnt { h ^= t.z_hand[c][ty][n]; }
            }
        }
        self.bkey ^ h
    }

    #[inline(always)]
    pub fn hand_mask(&self, c: i32) -> u8 {
        let h = &self.hand[c as usize & 1];
        ((h[1] != 0) as u8)
            | (((h[2] != 0) as u8) << 1)
            | (((h[3] != 0) as u8) << 2)
            | (((h[4] != 0) as u8) << 3)
            | (((h[5] != 0) as u8) << 4)
            | (((h[6] != 0) as u8) << 5)
            | (((h[7] != 0) as u8) << 6)
    }

    pub fn yo_key(&self) -> u64 {
        let t = unsafe { &TAB };
        let (mut yb, mut yh) = (0u64, 0u64);
        for s in 0..81usize {
            let pc = self.b[s] as usize;
            if pc != 0 { yb ^= t.y_psq[pc][s]; }
        }
        for c in 0..2 {
            for ty in 1..8 {
                yh = yh.wrapping_add(t.y_hand[c][ty].wrapping_mul(self.hand[c][ty] as u64));
            }
        }
        if self.side == WHITE { yb ^= t.y_side; }
        yb ^ yh
    }
    pub fn pass(&mut self) {
        let t = unsafe { &TAB };
        self.side ^= 1;
        self.bkey ^= t.z_side;
    }
}

impl Pos {
    #[inline(always)] pub fn occ(&self) -> Bb { self.occc[0] | self.occc[1] }

    #[inline(always)]
    pub unsafe fn step_attackers_bb<const INC_KING: bool>(&self, sq: i32, by: i32) -> Bb {
        let a = |i: usize| *self.abb.get_unchecked(i).get_unchecked(by as usize);
        let m = TAB.step5.get_unchecked(sq as usize);
        let k = if INC_KING { a(AC_KING) } else { 0 };
        let gk = a(AC_GOLD) | k;
        let ghk = gk | a(AC_HORSE);
        let s = a(AC_SILVER);
        let d = a(AC_DRAGON);
        ((a(AC_PAWN) | s | ghk) & *m.fwd1.get_unchecked(by as usize))
            | ((gk | s | d) & *m.fdiag.get_unchecked(by as usize))
            | (ghk & *m.sb_orth.get_unchecked(by as usize))
            | ((s | k | d) & *m.bdiag.get_unchecked(by as usize))
            | (a(AC_KNIGHT) & *m.kjump.get_unchecked(by as usize))
    }

    #[inline(always)]
    pub unsafe fn all_step_att(&self, by: i32) -> Bb {
        let a = |i: usize| *self.abb.get_unchecked(i).get_unchecked(by as usize);
        let k = a(AC_KING);
        let gk = a(AC_GOLD) | k;
        let ghk = gk | a(AC_HORSE);
        let s = a(AC_SILVER);
        let d = a(AC_DRAGON);
        let fwd = a(AC_PAWN) | s | ghk;
        let fd = gk | s | d;
        let bd = s | k | d;
        let kn = a(AC_KNIGHT);
        let lr = ((ghk & NOT_COL0) >> 1) | ((ghk & NOT_COL8) << 1);
        if by == BLACK {
            ((fwd >> 9)
                | (ghk << 9)
                | lr
                | ((fd & NOT_COL0) >> 10)
                | ((fd & NOT_COL8) >> 8)
                | ((bd & NOT_COL0) << 8)
                | ((bd & NOT_COL8) << 10)
                | ((kn & NOT_COL0) >> 19)
                | ((kn & NOT_COL8) >> 17)) & BOARD_BB
        } else {
            ((fwd << 9)
                | (ghk >> 9)
                | lr
                | ((fd & NOT_COL0) << 8)
                | ((fd & NOT_COL8) << 10)
                | ((bd & NOT_COL0) >> 10)
                | ((bd & NOT_COL8) >> 8)
                | ((kn & NOT_COL0) << 17)
                | ((kn & NOT_COL8) << 19)) & BOARD_BB
        }
    }

    #[inline(always)]
    pub unsafe fn slide_att_occ(&self, sq: i32, by: i32, occ: Bb) -> bool {
        let orth_c = (self.rd(by) & at!(TAB.orthbb, sq)) | (self.lances(by) & at!(TAB.lance_in_bb, sq, by));
        if orth_c != 0 && orth_hits(sq, occ, orth_c) { return true; }
        let bh = self.sld(by) & at!(TAB.diagbb, sq);
        bh != 0 && diag_hits(sq, occ, bh)
    }
    #[inline(always)]
    pub unsafe fn is_attacked_excl(&self, sq: i32, by: i32, occ: Bb, excl: Bb) -> bool {
        if (self.step_attackers_bb::<true>(sq, by) & !excl) != 0 { return true; }
        let orth_c = ((self.rd(by) & at!(TAB.orthbb, sq)) | (self.lances(by) & at!(TAB.lance_in_bb, sq, by))) & !excl;
        if orth_c != 0 && orth_hits(sq, occ, orth_c) { return true; }
        let bh = (self.sld(by) & !excl) & at!(TAB.diagbb, sq);
        bh != 0 && diag_hits(sq, occ, bh)
    }
    #[inline(always)]
    pub unsafe fn step_att(&self, sq: i32, by: i32) -> bool {
        self.step_attackers_bb::<true>(sq, by) != 0
    }
    #[cfg(target_feature = "avx2")]
    #[inline(always)]
    pub unsafe fn attacker_counts(&self, sq: i32, us: i32, occ: Bb) -> (u32, u32) {
        use core::arch::x86_64::*;
        let m = TAB.step5.get_unchecked(sq as usize);
        let two = |p: &[Bb; 2]| _mm256_loadu_si256(p as *const [Bb; 2] as *const __m256i);
        let ac = |i: usize| two(self.abb.get_unchecked(i));
        let all = |p: &Bb| _mm256_broadcastsi128_si256(_mm_load_si128(p as *const Bb as *const __m128i));
        let (and, or) = (|p, q| _mm256_and_si256(p, q), |p, q| _mm256_or_si256(p, q));
        let (s, d, h, k) = (ac(AC_SILVER), ac(AC_DRAGON), ac(AC_HORSE), ac(AC_KING));
        let gk = or(ac(AC_GOLD), k);
        let (ghk, sd) = (or(gk, h), or(s, d));
        let mut n = or(or(and(or(or(ac(AC_PAWN), s), ghk), two(&m.fwd1)), and(or(gk, sd), two(&m.fdiag))),
            or(or(and(ghk, two(&m.sb_orth)), and(or(sd, k), two(&m.bdiag))), and(ac(AC_KNIGHT), two(&m.kjump))));
        let line = or(and(or(ac(AC_ROOK), d), all(TAB.orthbb.get_unchecked(sq as usize))), and(ac(AC_LANCE), two(TAB.lance_in_bb.get_unchecked(sq as usize))));
        let diag = and(or(ac(AC_BISHOP), h), all(TAB.diagbb.get_unchecked(sq as usize)));
        let o = rank_att(sq, occ) | hq::file_diag(TAB.file_rays.get_unchecked(sq as usize), TAB.diag_rays.get_unchecked(sq as usize), occ);
        n = or(n, and(or(line, diag), _mm256_broadcastsi128_si256(std::mem::transmute(o))));
        let (n0, n1) = (_mm256_castsi256_si128(n), _mm256_extracti128_si256::<1>(n));
        let cnt = |v: __m128i| (_mm_cvtsi128_si64(v) as u64).count_ones() + (_mm_extract_epi64::<1>(v) as u64).count_ones();
        if us == 0 { (cnt(n0), cnt(n1)) } else { (cnt(n1), cnt(n0)) }
    }
    #[cfg(not(target_feature = "avx2"))]
    #[inline(always)]
    pub unsafe fn attacker_counts(&self, sq: i32, us: i32, occ: Bb) -> (u32, u32) {
        let orth_m = at!(TAB.orthbb, sq);
        let diag_m = at!(TAB.diagbb, sq);
        let line0 = (self.rd(0) & orth_m) | (self.lances(0) & at!(TAB.lance_in_bb, sq, 0));
        let line1 = (self.rd(1) & orth_m) | (self.lances(1) & at!(TAB.lance_in_bb, sq, 1));
        let diag0 = self.sld(0) & diag_m;
        let diag1 = self.sld(1) & diag_m;
        let all_line = line0 | line1;
        let o = if all_line != 0 { orth_att_masked(sq, occ, all_line) } else { 0 };
        let g = if (diag0 | diag1) != 0 { diag_att(sq, occ) } else { 0 };
        let n0 = (self.step_attackers_bb::<true>(sq, 0) | (o & line0) | (g & diag0)).count_ones();
        let n1 = (self.step_attackers_bb::<true>(sq, 1) | (o & line1) | (g & diag1)).count_ones();
        if us == 0 { (n0, n1) } else { (n1, n0) }
    }
    #[inline] pub unsafe fn is_attacked_occ(&self, sq: i32, by: i32, occ: Bb) -> bool { self.step_att(sq, by) || self.slide_att_occ(sq, by, occ) }
    #[inline(always)] pub unsafe fn is_attacked(&self, sq: i32, by: i32) -> bool { self.is_attacked_occ(sq, by, self.occ()) }
    #[inline(always)] pub unsafe fn king_move_safe(&self, from: i32, to: i32, side: i32) -> bool { !self.is_attacked_occ(to, side ^ 1, self.occ() & !sqbb(from)) }
    #[inline(always)]
    pub unsafe fn ring_step_att(&self, _k: i32, by: i32) -> Bb {
        self.all_step_att(by)
    }
    #[inline(always)] pub unsafe fn in_check(&self, c: i32) -> bool { let k = at!(self.ksq, c) as i32; (crate::types::KINGS || k >= 0) && self.is_attacked(k, c ^ 1) }

    #[inline(always)]
    pub unsafe fn nifu(&self, c: i32, file: i32) -> bool {
        (self.pawns(c) & at!(TAB.filebb, file)) != 0
    }
    #[inline]
    pub unsafe fn droppable_at(&self, c: i32, t: i32, to: i32) -> bool {
        match t {
            PAWN => !(last_rank(to, c) || self.nifu(c, *COL_OF.get_unchecked(to as usize) as i32)),
            LANCE => !last_rank(to, c),
            KNIGHT => !last_two(to, c),
            _ => true,
        }
    }
}

#[inline(always)] pub const fn in_zone(s: i32, c: i32) -> bool { if c == BLACK { s < 27 } else { s >= 54 } }
#[inline(always)] pub const fn last_rank(s: i32, c: i32) -> bool { if c == BLACK { s < 9 } else { s >= 72 } }
#[inline(always)] pub const fn last_two(s: i32, c: i32) -> bool { if c == BLACK { s < 18 } else { s >= 63 } }
#[inline(always)] pub const fn promotable(t: i32) -> bool { (0b1101_1110 >> t) & 1 != 0 && t < 8 }
#[inline(always)] pub const fn must_promote(t: i32, to: i32, c: i32) -> bool { ((t == PAWN || t == LANCE) && last_rank(to, c)) || (t == KNIGHT && last_two(to, c)) }

pub struct Moves { pub n: usize, pub m: [std::mem::MaybeUninit<i32>; MAXMOVES] }
impl Moves {
    #[inline(always)] pub fn new() -> Moves { Moves { n: 0, m: unsafe { std::mem::MaybeUninit::<[std::mem::MaybeUninit<i32>; MAXMOVES]>::uninit().assume_init() } } }
    #[inline(always)] pub fn push(&mut self, m: i32) { unsafe { self.m.get_unchecked_mut(self.n).write(m) }; self.n += 1; }
    #[inline(always)] pub fn all(&self) -> &[i32] { unsafe { std::slice::from_raw_parts(self.m.as_ptr() as *const i32, self.n) } }
    #[inline(always)] pub fn all_mut(&mut self) -> &mut [i32] { unsafe { std::slice::from_raw_parts_mut(self.m.as_mut_ptr() as *mut i32, self.n) } }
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
    pub unsafe fn piece_att(t: i32, c: i32, s: i32, occ: Bb) -> Bb {
        let st = at!(TAB.mvstbb, c, t, s);
        match t {
            LANCE => lance_att(c, s, occ),
            BISHOP => diag_att(s, occ),
            ROOK => orth_att(s, occ),
            HORSE => diag_att(s, occ) | st,
            DRAGON => orth_att(s, occ) | st,
            _ => st,
        }
    }
    #[inline(always)]
    pub unsafe fn gen_board_z(&self, c: i32, out: &mut Moves, zone: Bb, disc: Option<&[i8; 81]>) {
        let occ = self.occ();
        let dk = at!(self.ksq, c ^ 1) as i32;
        let forbid = at!(self.occc, c) | if dk >= 0 { sqbb(dk) } else { 0 };
        for s in Sqs(at!(self.occc, c)) {
            let t = ptype(at!(self.b, s) as i32);
            let mut zk = !0;
            if let Some(d) = disc {
                if at!(d, s) == 0 {
                    if at!(TAB.mvreach, c, t, s) & zone == 0 { continue; }
                    zk = zone;
                }
            }
            let targets = Pos::piece_att(t, c, s, occ) & zk & !forbid;
            for to in Sqs(targets) { emit(s, to, t, c, out); }
        }
    }
    #[inline(always)]
    pub unsafe fn gen_piece(&self, s: i32, t: i32, c: i32, zk: Bb, out: &mut Moves) {
        let dk = at!(self.ksq, c ^ 1) as i32;
        let forbid = at!(self.occc, c) | if dk >= 0 { sqbb(dk) } else { 0 };
        let targets = Pos::piece_att(t, c, s, self.occ()) & zk & !forbid;
        for to in Sqs(targets) { emit(s, to, t, c, out); }
    }
    pub unsafe fn gen_board(&self, c: i32, out: &mut Moves) { self.gen_board_z(c, out, !0, None) }
    pub unsafe fn gen_pseudo(&self, c: i32, out: &mut Moves) {
        self.gen_board(c, out);
        let empty = BOARD_BB & !self.occ();
        for t in PAWN..=ROOK {
            if at!(self.hand, c, t) == 0 { continue; }
            let mut bb = empty & at!(TAB.drop_ok, c, t);
            if t == PAWN {
                let mut pw = self.pawns(c);
                while pw != 0 {
                    let fb = at!(TAB.filebb, *COL_OF.get_unchecked(lsb(pw) as usize) as i32);
                    bb &= !fb;
                    pw &= !fb;
                }
            }
            for to in Sqs(bb) { out.push(mv(DROP_FROM, to, 0, t)); }
        }
    }

    #[inline]
    pub unsafe fn make(&mut self, m: i32) -> Undo {
        let c = self.side;
        let mut u = Undo { mv: m, captured: 0, moved: 0, prev_bkey: self.bkey };
        let to = m_to(m);
        let tb = sqbb(to);
        if is_drop(m) {
            let dt = m_drop(m);
            let pc = mkpc(dt, c);
            atm!(self.hand, c, dt) -= 1;
            atm!(self.b, to) = pc as u8;
            atm!(self.occc, c) |= tb;
            *self.abb.get_unchecked_mut(*AC_PC.get_unchecked(pc as usize) as usize).get_unchecked_mut(c as usize) |= tb;
            self.bkey ^= at!(TAB.z_piece, pc, to);
        } else {
            let from = m_from(m);
            let fb = sqbb(from);
            let ft = fb ^ tb;
            let moved = at!(self.b, from) as usize;
            u.moved = moved as u8;
            let cap = at!(self.b, to);
            u.captured = cap;
            self.bkey ^= at!(TAB.z_piece, moved, from);
            atm!(self.b, from) = 0;
            atm!(self.occc, c) ^= ft;
            if cap != 0 {
                let ci = cap as usize;
                let o = (c ^ 1) as usize;
                *self.occc.get_unchecked_mut(o) ^= tb;
                *self.abb.get_unchecked_mut(*AC_PC.get_unchecked(ci) as usize).get_unchecked_mut(o) ^= tb;
                self.bkey ^= at!(TAB.z_piece, ci, to);
                atm!(self.hand, c, *DEMO_PC.get_unchecked(ci) as usize) += 1;
            }
            let ac_m = *AC_PC.get_unchecked(moved) as usize;
            let npc = if m_promo(m) != 0 {
                let np = *PROMO_PC.get_unchecked(moved) as usize;
                let ac_n = *AC_PC.get_unchecked(np) as usize;
                *self.abb.get_unchecked_mut(ac_m).get_unchecked_mut(c as usize) ^= fb;
                *self.abb.get_unchecked_mut(ac_n).get_unchecked_mut(c as usize) |= tb;
                np
            } else {
                *self.abb.get_unchecked_mut(ac_m).get_unchecked_mut(c as usize) ^= ft;
                if ac_m == AC_KING { atm!(self.ksq, c) = to as i8; }
                moved
            };
            atm!(self.b, to) = npc as u8;
            self.bkey ^= at!(TAB.z_piece, npc, to);
        }
        self.side ^= 1;
        self.bkey ^= TAB.z_side;
        u
    }
    #[inline]
    pub unsafe fn unmake(&mut self, u: &Undo) {
        self.side ^= 1;
        let c = self.side;
        let m = u.mv;
        let to = m_to(m);
        let tb = sqbb(to);
        self.bkey = u.prev_bkey;
        if is_drop(m) {
            let dt = m_drop(m);
            let pc = mkpc(dt, c) as usize;
            atm!(self.b, to) = 0;
            atm!(self.hand, c, dt) += 1;
            atm!(self.occc, c) ^= tb;
            *self.abb.get_unchecked_mut(*AC_PC.get_unchecked(pc) as usize).get_unchecked_mut(c as usize) ^= tb;
        } else {
            let from = m_from(m);
            let fb = sqbb(from);
            let ft = fb ^ tb;
            let moved = u.moved as usize;
            let ac_m = *AC_PC.get_unchecked(moved) as usize;
            if m_promo(m) != 0 {
                let npc = at!(self.b, to) as usize;
                let ac_n = *AC_PC.get_unchecked(npc) as usize;
                *self.abb.get_unchecked_mut(ac_n).get_unchecked_mut(c as usize) ^= tb;
                *self.abb.get_unchecked_mut(ac_m).get_unchecked_mut(c as usize) |= fb;
            } else {
                *self.abb.get_unchecked_mut(ac_m).get_unchecked_mut(c as usize) ^= ft;
                if ac_m == AC_KING { atm!(self.ksq, c) = from as i8; }
            }
            atm!(self.b, from) = moved as u8;
            atm!(self.b, to) = u.captured;
            atm!(self.occc, c) ^= ft;
            if u.captured != 0 {
                let ci = u.captured as usize;
                let o = (c ^ 1) as usize;
                *self.occc.get_unchecked_mut(o) |= tb;
                *self.abb.get_unchecked_mut(*AC_PC.get_unchecked(ci) as usize).get_unchecked_mut(o) |= tb;
                atm!(self.hand, c, *DEMO_PC.get_unchecked(ci) as usize) -= 1;
            }
        }
    }
    #[inline(always)]
    pub unsafe fn child_bkey(&self, m: i32) -> u64 {
        let c = self.side;
        let k = self.bkey ^ TAB.z_side;
        let to = m_to(m);
        if is_drop(m) {
            return k ^ at!(TAB.z_piece, mkpc(m_drop(m), c), to);
        }
        let from = m_from(m);
        let moved = at!(self.b, from) as usize;
        let cap = at!(self.b, to) as usize;
        let npc = if m_promo(m) != 0 { *PROMO_PC.get_unchecked(moved) as usize } else { moved };
        k ^ at!(TAB.z_piece, moved, from) ^ at!(TAB.z_piece, cap, to) ^ at!(TAB.z_piece, npc, to)
    }
}

