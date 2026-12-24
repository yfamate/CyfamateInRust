use crate::bb::Bb;
use crate::types::*;

const fn on_board(f: i32, r: i32) -> bool { f >= 0 && f < 9 && r >= 0 && r < 9 }
const fn sqi(f: i32, r: i32) -> usize { (f * 9 + r) as usize }

pub static FILE_OF: [u8; 82] = {
    let mut t = [9u8; 82];
    let mut s = 0;
    while s < 81 { t[s] = (s / 9) as u8; s += 1; }
    t
};
pub static RANK_OF: [u8; 82] = {
    let mut t = [9u8; 82];
    let mut s = 0;
    while s < 81 { t[s] = (s % 9) as u8; s += 1; }
    t
};

pub static SQ_BB: [Bb; 82] = {
    let mut t = [Bb::ZERO; 82];
    let mut s = 0;
    while s < 81 { t[s] = Bb::sq(s); s += 1; }
    t
};

pub static FILE_BB: [Bb; 9] = {
    let mut t = [Bb::ZERO; 9];
    let mut f = 0;
    while f < 9 {
        let mut r = 0;
        while r < 9 { t[f as usize] = t[f as usize].or(Bb::sq(sqi(f, r))); r += 1; }
        f += 1;
    }
    t
};

pub static RANK_LAST: [Bb; 2] = [rank_range(0, 0), rank_range(8, 8)];
pub static RANK_LAST2: [Bb; 2] = [rank_range(0, 1), rank_range(7, 8)];
pub static RANK_2ND: [Bb; 2] = [rank_range(1, 1), rank_range(7, 7)];
pub static ZONE: [Bb; 2] = [rank_range(0, 2), rank_range(6, 8)];

pub(crate) const fn rank_range(lo: i32, hi: i32) -> Bb {
    let mut b = Bb::ZERO;
    let mut f = 0;
    while f < 9 {
        let mut r = lo;
        while r <= hi { b = b.or(Bb::sq(sqi(f, r))); r += 1; }
        f += 1;
    }
    b
}

pub(crate) const fn step_table(dirs: &[(i32, i32)], color: usize) -> [Bb; 81] {
    let mut t = [Bb::ZERO; 81];
    let mut s = 0;
    while s < 81 {
        let f = (s / 9) as i32;
        let r = (s % 9) as i32;
        let mut b = Bb::ZERO;
        let mut i = 0;
        while i < dirs.len() {
            let nf = f + dirs[i].0;
            let nr = r + if color == 0 { dirs[i].1 } else { -dirs[i].1 };
            if on_board(nf, nr) { b = b.or(Bb::sq(sqi(nf, nr))); }
            i += 1;
        }
        t[s] = b;
        s += 1;
    }
    t
}

pub(crate) const D_PAWN: [(i32, i32); 1] = [(0, -1)];
pub(crate) const D_KNIGHT: [(i32, i32); 2] = [(-1, -2), (1, -2)];
pub(crate) const D_SILVER: [(i32, i32); 5] = [(-1, -1), (0, -1), (1, -1), (-1, 1), (1, 1)];
pub(crate) const D_GOLD: [(i32, i32); 6] = [(-1, -1), (0, -1), (1, -1), (-1, 0), (1, 0), (0, 1)];
pub(crate) const D_KING: [(i32, i32); 8] = [(-1, -1), (0, -1), (1, -1), (-1, 0), (1, 0), (-1, 1), (0, 1), (1, 1)];

pub static PAWN_ATK: [[Bb; 81]; 2] = [step_table(&D_PAWN, 0), step_table(&D_PAWN, 1)];
pub static KNIGHT_ATK: [[Bb; 81]; 2] = [step_table(&D_KNIGHT, 0), step_table(&D_KNIGHT, 1)];
pub static SILVER_ATK: [[Bb; 81]; 2] = [step_table(&D_SILVER, 0), step_table(&D_SILVER, 1)];
pub static GOLD_ATK: [[Bb; 81]; 2] = [step_table(&D_GOLD, 0), step_table(&D_GOLD, 1)];
pub static KING_ATK: [Bb; 81] = step_table(&D_KING, 0);

const fn ray(s: usize, df: i32, dr: i32) -> Bb {
    let mut b = Bb::ZERO;
    let mut f = (s / 9) as i32 + df;
    let mut r = (s % 9) as i32 + dr;
    while on_board(f, r) {
        b = b.or(Bb::sq(sqi(f, r)));
        f += df;
        r += dr;
    }
    b
}

pub static LANCE_EMPTY: [[Bb; 81]; 2] = {
    let mut t = [[Bb::ZERO; 81]; 2];
    let mut s = 0;
    while s < 81 { t[0][s] = ray(s, 0, -1); t[1][s] = ray(s, 0, 1); s += 1; }
    t
};
pub static BISHOP_EMPTY: [Bb; 81] = {
    let mut t = [Bb::ZERO; 81];
    let mut s = 0;
    while s < 81 { t[s] = ray(s, 1, 1).or(ray(s, 1, -1)).or(ray(s, -1, 1)).or(ray(s, -1, -1)); s += 1; }
    t
};
pub static ROOK_EMPTY: [Bb; 81] = {
    let mut t = [Bb::ZERO; 81];
    let mut s = 0;
    while s < 81 { t[s] = ray(s, 1, 0).or(ray(s, -1, 0)).or(ray(s, 0, 1)).or(ray(s, 0, -1)); s += 1; }
    t
};

pub static DIR8: [[u8; 81]; 81] = {
    let mut t = [[0u8; 81]; 81];
    let dirs: [(i32, i32); 8] = [(-1, -1), (0, -1), (1, -1), (-1, 0), (1, 0), (-1, 1), (0, 1), (1, 1)];
    let mut k = 0;
    while k < 81 {
        let mut d = 0;
        while d < 8 {
            let mut f = (k / 9) as i32 + dirs[d].0;
            let mut r = (k % 9) as i32 + dirs[d].1;
            while on_board(f, r) {
                t[k][sqi(f, r)] = 1 << d;
                f += dirs[d].0;
                r += dirs[d].1;
            }
            d += 1;
        }
        k += 1;
    }
    t
};
#[inline(always)]
pub fn aligned(a: Square, b: Square, k: Square) -> bool { unsafe { (DIR8.get_unchecked(k).get_unchecked(a) & DIR8.get_unchecked(k).get_unchecked(b)) != 0 } }

pub static LINE_ID: [u32; 82] = {
    let mut t = [u32::MAX; 82];
    let mut s = 0;
    while s < 81 {
        let (f, r) = ((s / 9) as u32, (s % 9) as u32);
        t[s] = f | r << 8 | (f + 8 - r) << 16 | (f + r) << 24;
        s += 1;
    }
    t
};
#[inline(always)]
pub fn on_line(a: Square, b: Square) -> bool {
    let x = unsafe { *LINE_ID.get_unchecked(a) ^ *LINE_ID.get_unchecked(b) };
    a != b && (x.wrapping_sub(0x0101_0101) & !x & 0x8080_8080) != 0
}

pub static BETWEEN: [[Bb; 81]; 81] = between_line(false);
pub static LINE: [[Bb; 81]; 81] = between_line(true);

const fn between_line(full: bool) -> [[Bb; 81]; 81] {
    let mut t = [[Bb::ZERO; 81]; 81];
    let dirs: [(i32, i32); 8] = [(-1, -1), (0, -1), (1, -1), (-1, 0), (1, 0), (-1, 1), (0, 1), (1, 1)];
    let mut a = 0;
    while a < 81 {
        let mut d = 0;
        while d < 8 {
            let (df, dr) = dirs[d];
            let whole = ray(a, df, dr).or(ray(a, -df, -dr)).or(Bb::sq(a));
            let mut acc = Bb::ZERO;
            let mut f = (a / 9) as i32 + df;
            let mut r = (a % 9) as i32 + dr;
            while on_board(f, r) {
                let b = sqi(f, r);
                t[a][b] = if full { whole } else { acc };
                acc = acc.or(Bb::sq(b));
                f += df;
                r += dr;
            }
            d += 1;
        }
        a += 1;
    }
    t
}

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

#[derive(Clone, Copy)]
#[repr(C, align(32))]
pub struct LineInfo {
    pub m0: u64,
    pub m1: u64,
    pub n0: u32,
    pub idx: u32,
}

const fn make_lines(df: i32, dr: i32) -> [LineInfo; 81] {
    let mut t = [LineInfo { m0: 0, m1: 0, n0: 0, idx: 0 }; 81];
    let mut s = 0;
    while s < 81 {
        let mut f = (s / 9) as i32;
        let mut r = (s % 9) as i32;
        while on_board(f - df, r - dr) { f -= df; r -= dr; }
        let mut m = Bb::ZERO;
        let mut idx = 0u32;
        let mut n = 0u32;
        while on_board(f, r) {
            let q = sqi(f, r);
            if q == s { idx = n; }
            m = m.or(Bb::sq(q));
            n += 1;
            f += df;
            r += dr;
        }
        t[s] = LineInfo { m0: m.0[0], m1: m.0[1], n0: m.0[0].count_ones(), idx };
        s += 1;
    }
    t
}

pub static DIAG_A: [LineInfo; 81] = make_lines(1, 1);
pub static DIAG_B: [LineInfo; 81] = make_lines(1, -1);

macro_rules! at {
    ($t:expr, $i:expr) => {{
        let i = $i;
        debug_assert!(i < $t.len());
        #[allow(unused_unsafe)]
        let v = unsafe { *$t.get_unchecked(i) };
        v
    }};
}
#[allow(unused_imports)]
pub(crate) use at;

macro_rules! at2 {
    ($t:expr, $i:expr, $j:expr) => {{
        let (i, j) = ($i, $j);
        debug_assert!(i < $t.len() && j < $t[0].len());
        #[allow(unused_unsafe)]
        let v = unsafe { *$t.get_unchecked(i).get_unchecked(j) };
        v
    }};
}
#[allow(unused_imports)]
pub(crate) use at2;

#[derive(Clone, Copy)]
#[repr(C, align(32))]
pub struct Rays(pub [u64; 4]);
#[repr(C, align(64))]
pub struct Rays2(pub [Rays; 2]);

const fn make_rays(s: usize, df: i32, dr: i32) -> Rays {
    let mut r = [Bb::ZERO; 2];
    let mut k = 0;
    while k < 2 {
        let g = if k == 0 { 1 } else { -1 };
        let mut f = (s / 9) as i32 + g * df;
        let mut q = (s % 9) as i32 + g * dr;
        while on_board(f, q) {
            r[k] = r[k].or(Bb::sq(sqi(f, q)));
            f += g * df;
            q += g * dr;
        }
        k += 1;
    }
    Rays([r[0].0[0], r[0].0[1], r[1].0[1].swap_bytes(), r[1].0[0].swap_bytes()])
}
pub static RANK_RAYS: [Rays; 81] = {
    let mut t = [Rays([0; 4]); 81];
    let mut s = 0;
    while s < 81 { t[s] = make_rays(s, 1, 0); s += 1; }
    t
};
pub static DIAG_RAYS: [Rays2; 81] = {
    let mut t = [const { Rays2([Rays([0; 4]); 2]) }; 81];
    let mut s = 0;
    while s < 81 { t[s] = Rays2([make_rays(s, 1, 1), make_rays(s, 1, -1)]); s += 1; }
    t
};

#[cfg(target_feature = "avx2")]
mod ray {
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
    unsafe fn board(occ: Bb) -> __m256i { turn(_mm256_broadcastsi128_si256(_mm_set_epi64x(occ.0[1] as i64, occ.0[0] as i64))) }
    #[inline(always)]
    unsafe fn join(a: __m256i) -> __m128i {
        let a = turn(a);
        _mm_or_si128(_mm256_castsi256_si128(a), _mm256_extracti128_si256::<1>(a))
    }
    #[inline(always)]
    unsafe fn bb(a: __m128i) -> Bb { Bb([_mm_cvtsi128_si64(a) as u64, _mm_extract_epi64::<1>(a) as u64]) }
    #[inline(always)]
    pub fn one(r: &Rays, occ: Bb) -> Bb { unsafe { bb(join(both(board(occ), r))) } }
    #[inline(always)]
    pub fn two(r: &Rays2, occ: Bb) -> Bb {
        unsafe {
            let o = board(occ);
            bb(join(_mm256_or_si256(both(o, &r.0[0]), both(o, &r.0[1]))))
        }
    }
    #[inline(always)]
    pub fn hits(r: &Rays, occ: Bb, t: Bb) -> bool { unsafe { _mm256_testz_si256(both(board(occ), r), board(t)) == 0 } }
}
#[cfg(not(target_feature = "avx2"))]
mod ray {
    use super::*;
    #[inline(always)]
    pub fn one(r: &Rays, occ: Bb) -> Bb {
        let r = &r.0;
        let u = |x: u64, y: u64| x as u128 | (y as u128) << 64;
        let (mu, md) = (u(r[0], r[1]), u(r[2], r[3]));
        let f = |b: u128| b ^ b.wrapping_sub(1);
        let a = f(u(occ.0[0], occ.0[1]) & mu) & mu | (f(u(occ.0[1].swap_bytes(), occ.0[0].swap_bytes()) & md) & md).swap_bytes();
        Bb([a as u64, (a >> 64) as u64])
    }
    #[inline(always)]
    pub fn two(r: &Rays2, occ: Bb) -> Bb { one(&r.0[0], occ) | one(&r.0[1], occ) }
    #[inline(always)]
    pub fn hits(r: &Rays, occ: Bb, t: Bb) -> bool { (one(r, occ) & t).any() }
}
#[inline(always)]
pub fn rank_hits(sq: Square, occ: Bb, targets: Bb) -> bool { ray::hits(at_ref(&RANK_RAYS, sq), occ, targets) }
#[inline(always)]
pub fn diag_hits(sq: Square, k: usize, occ: Bb, targets: Bb) -> bool { ray::hits(&at_ref(&DIAG_RAYS, sq).0[k], occ, targets) }
#[inline(always)]
fn at_ref<T>(t: &'static [T; 81], sq: Square) -> &'static T {
    debug_assert!(sq < 81);
    unsafe { t.get_unchecked(sq) }
}

#[derive(Clone, Copy)]
#[repr(C, align(16))]
struct FileInfo { lo: u64, sh: u32, r: u32 }
static FILE_INFO: [FileInfo; 81] = {
    let mut t = [FileInfo { lo: 0, sh: 0, r: 0 }; 81];
    let mut s = 0;
    while s < 81 {
        let f = s / 9;
        t[s] = FileInfo { lo: if f < 7 { !0 } else { 0 }, sh: (if f < 7 { f } else { f - 7 } * 9) as u32, r: (s % 9) as u32 };
        s += 1;
    }
    t
};
#[inline(always)]
pub fn file_att_hits(sq: Square, occ: Bb, targets: Bb) -> bool { (file_att(sq, occ) & targets).any() }

#[inline(always)]
pub fn file_att(sq: Square, occ: Bb) -> Bb {
    let i = at_ref(&FILE_INFO, sq);
    let o = ((occ.0[1] ^ ((occ.0[0] ^ occ.0[1]) & i.lo)) >> (i.sh & 63)) & 0x1FF;
    let a = (at2!(LINE_ATT, i.r as usize, o as usize) as u64) << (i.sh & 63);
    Bb([a & i.lo, a & !i.lo])
}

#[inline(always)]
pub fn lance_att(c: Color, sq: Square, occ: Bb) -> Bb { file_att(sq, occ) & at2!(LANCE_EMPTY, c, sq) }
#[inline(always)]
pub fn rook_att(sq: Square, occ: Bb) -> Bb { file_att(sq, occ) | ray::one(at_ref(&RANK_RAYS, sq), occ) }
#[inline(always)]
pub fn bishop_att(sq: Square, occ: Bb) -> Bb { ray::two(at_ref(&DIAG_RAYS, sq), occ) }
#[inline(always)]
pub fn horse_att(sq: Square, occ: Bb) -> Bb { bishop_att(sq, occ) | at!(KING_ATK, sq) }
#[inline(always)]
pub fn dragon_att(sq: Square, occ: Bb) -> Bb { rook_att(sq, occ) | at!(KING_ATK, sq) }

static NO_ATK: [Bb; 81] = [Bb::ZERO; 81];
static STEP: [[&[Bb; 81]; 16]; 2] = {
    let mut t: [[&[Bb; 81]; 16]; 2] = [[&NO_ATK; 16]; 2];
    let mut c = 0;
    while c < 2 {
        t[c][PAWN as usize] = &PAWN_ATK[c];
        t[c][KNIGHT as usize] = &KNIGHT_ATK[c];
        t[c][SILVER as usize] = &SILVER_ATK[c];
        t[c][GOLD as usize] = &GOLD_ATK[c];
        t[c][PRO_PAWN as usize] = &GOLD_ATK[c];
        t[c][PRO_LANCE as usize] = &GOLD_ATK[c];
        t[c][PRO_KNIGHT as usize] = &GOLD_ATK[c];
        t[c][PRO_SILVER as usize] = &GOLD_ATK[c];
        t[c][KING as usize] = &KING_ATK;
        t[c][HORSE as usize] = &KING_ATK;
        t[c][DRAGON as usize] = &KING_ATK;
        c += 1;
    }
    t
};

#[inline(always)]
pub fn attacks(pt: u8, c: Color, sq: Square, occ: Bb) -> Bb {
    let a = unsafe { *STEP.get_unchecked(c & 1).get_unchecked((pt & 15) as usize).get_unchecked(sq) };
    const SL: u32 = 1 << LANCE | 1 << BISHOP | 1 << ROOK | 1 << HORSE | 1 << DRAGON;
    if (SL >> (pt & 15)) & 1 == 0 {
        return a;
    }
    if pt == LANCE {
        return lance_att(c, sq, occ);
    }
    a | if pt == BISHOP || pt == HORSE { bishop_att(sq, occ) } else { rook_att(sq, occ) }
}

pub struct Zob {
    pub side: u64,
    pub no_pawns: u64,
    pub psq: [[u64; 82]; 32],
    pub hand: [[u64; 8]; 2],
}
const fn prng(s: u64) -> (u64, u64) {
    let mut s = s;
    s ^= s >> 12;
    s ^= s << 25;
    s ^= s >> 27;
    (s, s.wrapping_mul(2685821657736338717))
}
const fn set_rand(s: u64) -> (u64, u64) {
    let (s, r1) = prng(s);
    let (s, _) = prng(s);
    let (s, _) = prng(s);
    let (s, _) = prng(s);
    (s, r1)
}
pub static ZOB: Zob = {
    let mut z = Zob { side: 0, no_pawns: 0, psq: [[0; 82]; 32], hand: [[0; 8]; 2] };
    let s = 20151225u64;
    let (s, k) = set_rand(s);
    z.side = k;
    let (mut s, k) = set_rand(s);
    z.no_pawns = k;
    let mut pc = 1;
    while pc < 32 {
        let mut sq = 0;
        while sq < 81 {
            let (n, k) = set_rand(s);
            s = n;
            z.psq[pc][sq] = k;
            sq += 1;
        }
        pc += 1;
    }
    let mut c = 0;
    while c < 2 {
        let mut pr = 1;
        while pr < 8 {
            let (n, k) = set_rand(s);
            s = n;
            z.hand[c][pr] = k;
            pr += 1;
        }
        c += 1;
    }
    z
};

