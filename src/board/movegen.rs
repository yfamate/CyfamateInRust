use crate::bb::{Bb, P0_ALL, P1_ALL};
use crate::position::Position;
use crate::tables::*;
use crate::types::*;
use std::mem::MaybeUninit;

pub const NON_EVASIONS: u8 = 0;
pub const CAPTURES_PRO_PLUS: u8 = 1;
pub const QUIETS_PRO_MINUS: u8 = 2;
pub const QUIETS: u8 = 3;
pub const CAPTURES: u8 = 4;
pub const QUIETS_BOARD: u8 = 6;

pub const MAX_MOVES: usize = 600;
const SLACK: usize = 64;

const PB: u32 = MOVE_PROMOTE | ((PROMOTE as u32) << 16);

#[cfg_attr(simd_native, repr(C, align(64)))]
#[cfg_attr(not(simd_native), repr(C, align(16)))]
pub struct MoveList {
    moves: [MaybeUninit<Move>; MAX_MOVES + SLACK],
    len: usize,
}

impl Default for MoveList {
    fn default() -> Self { Self::new() }
}

impl MoveList {
    #[inline(always)]
    pub fn new() -> MoveList { MoveList { moves: unsafe { MaybeUninit::<[MaybeUninit<Move>; MAX_MOVES + SLACK]>::uninit().assume_init() }, len: 0 } }
    #[inline(always)]
    fn end(&mut self) -> *mut u32 {
        debug_assert!(self.len <= MAX_MOVES);
        unsafe { (self.moves.as_mut_ptr() as *mut u32).add(self.len) }
    }
    #[inline(always)]
    unsafe fn set_end(&mut self, p: *mut u32) {
        self.len = p.offset_from(self.moves.as_ptr() as *const u32) as usize;
        debug_assert!(self.len <= MAX_MOVES);
    }
    #[inline(always)]
    #[allow(dead_code)]
    fn push(&mut self, m: Move) {
        unsafe { *self.end() = m };
        self.len += 1;
    }
    #[inline(always)]
    #[allow(dead_code)]
    fn push2(&mut self, a: Move, b: Move, n: usize) {
        unsafe {
            let p = self.end();
            *p = a;
            *p.add(1) = b;
        }
        self.len += n;
    }
    #[inline(always)]
    pub fn len(&self) -> usize { self.len }
    #[inline(always)]
    pub fn as_slice(&self) -> &[Move] { unsafe { std::slice::from_raw_parts(self.moves.as_ptr() as *const Move, self.len) } }
}

#[cfg(all(target_feature = "avx512vbmi2", target_feature = "avx512bw", target_feature = "avx512vl"))]
mod simd {
    use core::arch::x86_64::*;

    #[repr(align(64))]
    struct A64([u8; 64]);
    #[repr(align(64))]
    struct I16([i32; 16]);
    static IDX_LO: A64 = A64({
        let mut a = [0u8; 64];
        let mut i = 0;
        while i < 64 {
            a[i] = i as u8;
            i += 1;
        }
        a
    });
    static IDX_HI: A64 = A64({
        let mut a = [0u8; 64];
        let mut i = 0;
        while i < 64 {
            a[i] = (63 + i) as u8;
            i += 1;
        }
        a
    });
    static ILV_LO: I16 = I16([0, 16, 1, 17, 2, 18, 3, 19, 4, 20, 5, 21, 6, 22, 7, 23]);
    static ILV_HI: I16 = I16([8, 24, 9, 25, 10, 26, 11, 27, 12, 28, 13, 29, 14, 30, 15, 31]);

    #[inline(always)]
    unsafe fn idx(hi: bool) -> __m512i { _mm512_load_si512(if hi { IDX_HI.0.as_ptr() } else { IDX_LO.0.as_ptr() } as *const _) }

    #[inline(always)]
    pub unsafe fn half(dst: *mut u32, bits: u64, hi: bool, base: u32) -> usize {
        let n = bits.count_ones() as usize;
        let c = _mm512_maskz_compress_epi8(bits, idx(hi));
        let b = _mm512_set1_epi32(base as i32);
        _mm512_storeu_si512(dst as *mut _, _mm512_or_si512(_mm512_cvtepu8_epi32(_mm512_castsi512_si128(c)), b));
        if n > 16 {
            _mm512_storeu_si512(dst.add(16) as *mut _, _mm512_or_si512(_mm512_cvtepu8_epi32(_mm512_extracti32x4_epi32::<1>(c)), b));
            if n > 32 {
                _mm512_storeu_si512(dst.add(32) as *mut _, _mm512_or_si512(_mm512_cvtepu8_epi32(_mm512_extracti32x4_epi32::<2>(c)), b));
                if n > 48 {
                    _mm512_storeu_si512(dst.add(48) as *mut _, _mm512_or_si512(_mm512_cvtepu8_epi32(_mm512_extracti32x4_epi32::<3>(c)), b));
                }
            }
        }
        n
    }

    #[inline(always)]
    pub unsafe fn half_pairs(dst: *mut u32, bits: u64, hi: bool, a: u32, b: u32) -> usize {
        let n = bits.count_ones() as usize;
        debug_assert!(n <= 16);
        let c = _mm512_maskz_compress_epi8(bits, idx(hi));
        let d = _mm512_cvtepu8_epi32(_mm512_castsi512_si128(c));
        let p = _mm512_or_si512(d, _mm512_set1_epi32(a as i32));
        let q = _mm512_or_si512(d, _mm512_set1_epi32(b as i32));
        _mm512_storeu_si512(dst as *mut _, _mm512_permutex2var_epi32(p, _mm512_load_si512(ILV_LO.0.as_ptr() as *const _), q));
        if n > 8 {
            _mm512_storeu_si512(dst.add(16) as *mut _, _mm512_permutex2var_epi32(p, _mm512_load_si512(ILV_HI.0.as_ptr() as *const _), q));
        }
        2 * n
    }
}

#[inline(always)]
fn push_bb(out: &mut *mut u32, t: Bb, base: u32) {
    unsafe {
        let mut p = *out;
        #[cfg(all(target_feature = "avx512vbmi2", target_feature = "avx512bw", target_feature = "avx512vl"))]
        {
            p = p.add(simd::half(p, t.0[0], false, base));
            p = p.add(simd::half(p, t.0[1], true, base));
        }
        #[cfg(not(all(target_feature = "avx512vbmi2", target_feature = "avx512bw", target_feature = "avx512vl")))]
        for to in t {
            *p = base | to as u32;
            p = p.add(1);
        }
        *out = p;
    }
}

#[inline(always)]
fn push_pairs(out: &mut *mut u32, t: Bb, a: u32, b: u32) {
    unsafe {
        let mut p = *out;
        #[cfg(all(target_feature = "avx512vbmi2", target_feature = "avx512bw", target_feature = "avx512vl"))]
        {
            p = p.add(simd::half_pairs(p, t.0[0], false, a, b));
            p = p.add(simd::half_pairs(p, t.0[1], true, a, b));
        }
        #[cfg(not(all(target_feature = "avx512vbmi2", target_feature = "avx512bw", target_feature = "avx512vl")))]
        for to in t {
            *p = a | to as u32;
            *p.add(1) = b | to as u32;
            p = p.add(2);
        }
        *out = p;
    }
}

#[inline(always)]
fn rank(sq: Square) -> usize { at!(RANK_OF, sq) as usize }
#[inline(always)]
fn in_zone<const US: usize>(r: usize) -> bool { if US == BLACK { r < 3 } else { r > 5 } }

#[inline(always)]
fn pawn_fwd<const US: usize>(p: Bb) -> Bb {
    if US == BLACK {
        Bb([p.0[0] >> 1, p.0[1] >> 1])
    } else {
        Bb([(p.0[0] << 1) & P0_ALL, (p.0[1] << 1) & P1_ALL])
    }
}

#[inline(always)]
fn gen_pawn<const US: usize, const ALL: bool>(pos: &Position, out: &mut *mut u32, target: Bb) {
    let t = pawn_fwd::<US>(pos.pieces(US, PAWN as usize)) & target;
    let pc = make_piece(US, PAWN);
    let mut p = *out;
    for to in t {
        let from = if US == BLACK { to + 1 } else { to - 1 };
        let r = rank(to);
        let z = in_zone::<US>(r);
        let r1 = if US == BLACK { r == 0 } else { r == 8 };
        let plain = mv_normal(from, to, pc);
        unsafe {
            *p = plain | if z { PB } else { 0 };
            *p.add(1) = plain;
            p = p.add(1 + (ALL && z && !r1) as usize);
        }
    }
    *out = p;
}

#[inline(always)]
fn gen_lance<const US: usize, const ALL: bool>(pos: &Position, out: &mut *mut u32, target: Bb, occ: Bb) {
    let pc = make_piece(US, LANCE);
    let zone = at!(ZONE, US);
    let plain_ok = !if ALL { at!(RANK_LAST, US) } else { at!(RANK_LAST2, US) };
    for from in pos.pieces(US, LANCE as usize) {
        let t = lance_att(US, from, occ) & target;
        if t.is_empty() {
            continue;
        }
        let base = mv_normal(from, 0, pc);
        push_bb(out, t & zone, base | PB);
        push_bb(out, t & plain_ok, base);
    }
}

#[inline(always)]
fn gen_knight<const US: usize>(pos: &Position, out: &mut *mut u32, target: Bb) {
    let pc = make_piece(US, KNIGHT);
    let mut p = *out;
    for from in pos.pieces(US, KNIGHT as usize) {
        let t = at2!(KNIGHT_ATK, US, from) & target;
        for to in t {
            let r = rank(to);
            let z = in_zone::<US>(r);
            let ok = if US == BLACK { r >= 2 } else { r <= 6 };
            let plain = mv_normal(from, to, pc);
            unsafe {
                *p = plain | if z { PB } else { 0 };
                *p.add(1) = plain;
                p = p.add(1 + (z && ok) as usize);
            }
        }
    }
    *out = p;
}

#[inline(always)]
fn gen_silver<const US: usize>(pos: &Position, out: &mut *mut u32, target: Bb) {
    let pc = make_piece(US, SILVER);
    let zone = at!(ZONE, US);
    for from in pos.pieces(US, SILVER as usize) {
        let t = at2!(SILVER_ATK, US, from) & target;
        if t.is_empty() {
            continue;
        }
        let base = mv_normal(from, 0, pc);
        if zone.test(from) {
            push_pairs(out, t, base | PB, base);
        } else {
            push_pairs(out, t & zone, base | PB, base);
            push_bb(out, t.andnot(zone), base);
        }
    }
}

#[inline(always)]
fn gen_br<const US: usize, const ALL: bool>(pos: &Position, out: &mut *mut u32, target: Bb, occ: Bb) {
    let zone = at!(ZONE, US);
    let bt = &pos.by_type;
    for from in (bt[BISHOP as usize] | bt[ROOK as usize]) & pos.by_color[US] {
        let pc = pos.piece_on(from);
        let t = if type_of(pc) == BISHOP { bishop_att(from, occ) } else { rook_att(from, occ) } & target;
        if t.is_empty() {
            continue;
        }
        let base = mv_normal(from, 0, pc);
        if zone.test(from) {
            if ALL {
                push_pairs(out, t, base | PB, base)
            } else {
                push_bb(out, t, base | PB)
            }
        } else {
            let tz = t & zone;
            if ALL {
                push_pairs(out, tz, base | PB, base)
            } else {
                push_bb(out, tz, base | PB)
            }
            push_bb(out, t.andnot(zone), base);
        }
    }
}

#[inline(always)]
fn gen_ghdk<const US: usize, const K: bool>(pos: &Position, out: &mut *mut u32, target: Bb, occ: Bb) {
    const GOLD_CLASS: u32 = (1 << GOLD) | (1 << PRO_PAWN) | (1 << PRO_LANCE) | (1 << PRO_KNIGHT) | (1 << PRO_SILVER);
    let bt = &pos.by_type;
    let set = if K { bt[GOLDS] | bt[HDK] } else { bt[GOLDS] | bt[HORSE as usize] | bt[DRAGON as usize] };
    for from in set & pos.by_color[US] {
        let pc = pos.piece_on(from);
        let pt = type_of(pc);
        let e = if (1u32 << pt) & GOLD_CLASS != 0 {
            at2!(GOLD_ATK, US, from)
        } else if pt == HORSE {
            horse_att(from, occ)
        } else if pt == DRAGON {
            dragon_att(from, occ)
        } else {
            at!(KING_ATK, from)
        };
        push_bb(out, e & target, mv_normal(from, 0, pc));
    }
}

#[inline(always)]
fn pawn_drop_mask<const US: usize>(pawns: Bb) -> Bb {
    const H0: u64 = (1 << 8) | (1 << 17) | (1 << 26) | (1 << 35) | (1 << 44) | (1 << 53) | (1 << 62);
    const H1: u64 = (1 << 8) | (1 << 17);
    let (q0, q1) = if US == BLACK { (pawns.0[0] >> 1, pawns.0[1] >> 1) } else { (pawns.0[0], pawns.0[1]) };
    let h0 = H0.wrapping_sub(q0) & H0;
    let h1 = H1.wrapping_sub(q1) & H1;
    Bb([(h0 - (h0 >> 8)) | h0, (h1 - (h1 >> 8)) | h1]).andnot(at!(RANK_LAST, US))
}

#[inline(never)]
pub(crate) fn pawn_drop_mates(pos: &Position, us: Color, to: Square) -> bool {
    let them = us ^ 1;
    let k = pos.king[them];
    let occ = pos.occ() | at!(SQ_BB, to);
    let takers = pos.attackers_to(them, to, occ).andnot(at!(SQ_BB, k));
    for from in takers {
        if pos.slider_attackers(us, k, occ ^ at!(SQ_BB, from)).is_empty() {
            return false;
        }
    }
    let occ_nok = occ ^ at!(SQ_BB, k);
    for s in at!(KING_ATK, k).andnot(pos.by_color[them]) {
        if !pos.is_attacked(us, s, occ_nok) {
            return false;
        }
    }
    true
}

#[inline(always)]
fn emit_drops(out: &mut *mut u32, d: &[u32], n: usize, t: Bb) {
    debug_assert!(d.len() >= 8);
    if n == 1 {
        push_bb(out, t, d[0]);
        return;
    }
    let mut p = *out;
    #[cfg(target_feature = "avx2")]
    unsafe {
        use core::arch::x86_64::*;
        let v = _mm256_loadu_si256(d.as_ptr() as *const __m256i);
        for sq in t {
            _mm256_storeu_si256(p as *mut __m256i, _mm256_or_si256(v, _mm256_set1_epi32(sq as i32)));
            p = p.add(n);
        }
    }
    #[cfg(not(target_feature = "avx2"))]
    for sq in t {
        for &m in &d[..n] {
            unsafe {
                *p = m | sq as u32;
                p = p.add(1);
            }
        }
    }
    *out = p;
}

#[inline(always)]
fn gen_drops<const US: usize>(pos: &Position, out: &mut *mut u32, target: Bb) {
    let h = pos.hand[US];
    if h == 0 || target.is_empty() {
        return;
    }
    let held = hand_held(h);
    if held & 1 << 5 != 0 {
        let mut t = target & pawn_drop_mask::<US>(pos.pieces(US, PAWN as usize));
        let ek = pos.king[US ^ 1];
        let pe = if KINGS || ek < SQ_NB { at2!(PAWN_ATK, US ^ 1, ek) } else { Bb::ZERO };
        if (pe & t).any() && pawn_drop_mates(pos, US, pe.lsb()) {
            t ^= pe;
        }
        push_bb(out, t, mv_drop(PAWN, 0, make_piece(US, PAWN)));
    }
    let rest = held & !(1 << 5);
    if rest == 0 {
        return;
    }
    let mut d = [0u32; 16];
    let mut num = 0;
    for pt in HeldKinds(rest) {
        d[num] = mv_drop(pt, 0, make_piece(US, pt));
        num += 1;
    }
    let nk = (rest >> 9 & 1) as usize;
    let nl = nk + (rest >> 13 & 1) as usize;
    if nl == 0 {
        emit_drops(out, &d, num, target);
    } else {
        if num > nl {
            emit_drops(out, &d[nl..], num - nl, target & at!(RANK_LAST, US));
        }
        if num > nk {
            emit_drops(out, &d[nk..], num - nk, target & at!(RANK_2ND, US));
        }
        emit_drops(out, &d, num, target.andnot(at!(RANK_LAST2, US)));
    }
}

#[inline(always)]
pub fn gen_drops_ext<const US: usize>(pos: &Position, out: *mut crate::movepick::ExtMove, mut n: usize, pl: *const i32, check_sq: &[Bb; 16], cip: *mut u16, nck: &mut usize) -> usize {
    let h = pos.hand[US];
    let empties = !pos.occ();
    if h == 0 || empties.is_empty() {
        return n;
    }
    #[inline(always)]
    fn rank(g: Bb, sq: Square) -> usize {
        if sq < 63 { (g.0[0] & ((1u64 << sq) - 1)).count_ones() as usize } else { (g.0[0].count_ones() + (g.0[1] & ((1u64 << (sq - 63)) - 1)).count_ones()) as usize }
    }
    let mut group = |g: Bb, d: &[u32], pts: &[u8], n: &mut usize| {
        let k = d.len();
        let jb = *n;
        if k == 0 {
            return;
        }
        debug_assert!(k <= 8 && pts.len() >= k);
        let mut pre = [(std::ptr::null::<i32>(), 0u32); 8];
        for t in 0..k {
            unsafe {
                *pre.get_unchecked_mut(t) = (pl.add(*pts.get_unchecked(t) as usize * 96), *d.get_unchecked(t));
            }
        }
        let mut w = unsafe { out.add(jb) };
        for sq in g {
            for t in 0..k {
                unsafe {
                    let (p_pt, mv_base) = *pre.get_unchecked(t);
                    *w = crate::movepick::ExtMove { mv: mv_base | sq as u32, value: *p_pt.add(sq) };
                    w = w.add(1);
                }
            }
        }
        *n = jb + g.count() as usize * k;
        for t in 0..k {
            for sq in check_sq[pts[t] as usize] & g {
                unsafe { *cip.add(*nck) = (jb + rank(g, sq) * k + t) as u16 };
                *nck += 1;
            }
        }
    };
    let held = hand_held(h);
    if held & 1 << 5 != 0 {
        let mut t = empties & pawn_drop_mask::<US>(pos.pieces(US, PAWN as usize));
        let ek = pos.king[US ^ 1];
        let pe = if KINGS || ek < SQ_NB { at2!(PAWN_ATK, US ^ 1, ek) } else { Bb::ZERO };
        if (pe & t).any() && pawn_drop_mates(pos, US, pe.lsb()) {
            t ^= pe;
        }
        group(t, &[mv_drop(PAWN, 0, make_piece(US, PAWN))], &[PAWN], &mut n);
    }
    let rest = held & !(1 << 5);
    if rest == 0 {
        return n;
    }
    let mut d = [0u32; 8];
    let mut pts = [0u8; 8];
    let mut num = 0;
    for pt in HeldKinds(rest) {
        d[num] = mv_drop(pt, 0, make_piece(US, pt));
        pts[num] = pt;
        num += 1;
    }
    let nk = (rest >> 9 & 1) as usize;
    let nl = nk + (rest >> 13 & 1) as usize;
    if nl == 0 {
        group(empties, &d[..num], &pts[..num], &mut n);
    } else {
        if num > nl {
            group(empties & at!(RANK_LAST, US), &d[nl..num], &pts[nl..num], &mut n);
        }
        if num > nk {
            group(empties & at!(RANK_2ND, US), &d[nk..num], &pts[nk..num], &mut n);
        }
        group(empties.andnot(at!(RANK_LAST2, US)), &d[..num], &pts[..num], &mut n);
    }
    n
}

#[inline(always)]
pub fn generate_general<const US: usize, const T: u8, const ALL: bool>(pos: &Position, list: &mut MoveList, recap: Square) {
    let own = pos.by_color[US];
    let them = pos.by_color[US ^ 1];
    let occ = pos.occ();
    let empties = !occ;
    let zone = at!(ZONE, US);
    let target = match T {
        QUIETS | QUIETS_PRO_MINUS | QUIETS_BOARD => empties,
        CAPTURES | CAPTURES_PRO_PLUS => them,
        NON_EVASIONS => !own,
        _ => at!(SQ_BB, recap),
    };
    let tpawn = match T {
        QUIETS_PRO_MINUS => empties.andnot(zone),
        CAPTURES_PRO_PLUS => zone.andnot(own) | them,
        _ => target,
    };
    let mut out = list.end();
    gen_pawn::<US, ALL>(pos, &mut out, tpawn);
    gen_lance::<US, ALL>(pos, &mut out, target, occ);
    gen_knight::<US>(pos, &mut out, target);
    gen_silver::<US>(pos, &mut out, target);
    gen_br::<US, ALL>(pos, &mut out, target, occ);
    gen_ghdk::<US, true>(pos, &mut out, target, occ);
    if T == QUIETS || T == QUIETS_PRO_MINUS || T == NON_EVASIONS {
        gen_drops::<US>(pos, &mut out, empties);
    }
    unsafe { list.set_end(out) };
}

#[inline(always)]
pub fn generate_evasions<const US: usize, const ALL: bool>(pos: &Position, list: &mut MoveList) {
    let ksq = pos.king[US];
    let occ_nok = pos.occ() ^ at!(SQ_BB, ksq);
    let mut att = Bb::ZERO;
    let mut cnt = 0;
    let mut csq = 0;
    for s in pos.checkers() {
        cnt += 1;
        csq = s;
        att |= attacks(type_of(pos.piece_on(s)), US ^ 1, s, occ_nok);
    }
    let mut out = list.end();
    push_bb(&mut out, at!(KING_ATK, ksq).andnot(pos.by_color[US] | att), mv_normal(ksq, 0, make_piece(US, KING)));
    if cnt <= 1 {
        let occ = pos.occ();
        let t1 = at2!(BETWEEN, csq, ksq);
        let t2 = t1 | at!(SQ_BB, csq);
        gen_pawn::<US, ALL>(pos, &mut out, t2);
        gen_lance::<US, ALL>(pos, &mut out, t2, occ);
        gen_knight::<US>(pos, &mut out, t2);
        gen_silver::<US>(pos, &mut out, t2);
        gen_br::<US, ALL>(pos, &mut out, t2, occ);
        gen_ghdk::<US, false>(pos, &mut out, t2, occ);
        gen_drops::<US>(pos, &mut out, t1);
    }
    unsafe { list.set_end(out) };
}

#[inline(always)]
fn legal_all_us<const US: usize, const ALL: bool>(pos: &Position, list: &mut MoveList) {
    if pos.in_check() {
        generate_evasions::<US, ALL>(pos, list);
    } else {
        generate_general::<US, NON_EVASIONS, ALL>(pos, list, 0);
    }
    legal_filter::<US>(pos, list);
}

#[inline(always)]
fn legal_filter<const US: usize>(pos: &Position, list: &mut MoveList) {
    let n = list.len;
    let ksq = pos.king[US];
    if !KINGS && ksq >= SQ_NB {
        return;
    }
    let pinned = pos.blk().pinned;
    let occ_nok = pos.occ() ^ at!(SQ_BB, ksq);
    let p = list.moves.as_mut_ptr() as *mut u32;
    let legal = |m: u32| -> bool {
        let from = mv_from(m);
        if from == ksq {
            !pos.is_attacked_fast(US ^ 1, mv_to(m), occ_nok)
        } else {
            at2!(LINE, ksq, from).test(mv_to(m))
        }
    };
    let mut ill = [0u64; (MAX_MOVES + 63) / 64];
    let mut any = 0u64;
    #[cfg(all(target_feature = "avx512vbmi2", target_feature = "avx512bw", target_feature = "avx512vl"))]
    unsafe {
        use core::arch::x86_64::*;
        let mut ps = [0u32; 8];
        let mut np = 0;
        for s in pinned {
            ps[np & 7] = s as u32;
            np += 1;
        }
        debug_assert!(np <= 8);
        let vk = _mm512_set1_epi32(ksq as i32);
        let vdrop = _mm512_set1_epi32(MOVE_DROP as i32);
        let m7f = _mm512_set1_epi32(0x7f);
        let mut i = 0;
        while i < n {
            let valid: u16 = if n - i >= 16 { 0xffff } else { (1u16 << (n - i)) - 1 };
            let v = _mm512_maskz_loadu_epi32(valid, p.add(i) as *const i32);
            let from = _mm512_and_si512(_mm512_srli_epi32::<7>(v), m7f);
            let nd = _mm512_mask_testn_epi32_mask(valid, v, vdrop);
            let mut s = _mm512_mask_cmpeq_epi32_mask(nd, from, vk);
            for &q in &ps[..np] {
                s |= _mm512_mask_cmpeq_epi32_mask(nd, from, _mm512_set1_epi32(q as i32));
            }
            while s != 0 {
                let j = i + s.trailing_zeros() as usize;
                s &= s - 1;
                if !legal(*p.add(j)) {
                    *ill.get_unchecked_mut(j >> 6) |= 1 << (j & 63);
                    any = 1;
                }
            }
            i += 16;
        }
    }
    #[cfg(not(all(target_feature = "avx512vbmi2", target_feature = "avx512bw", target_feature = "avx512vl")))]
    for j in 0..n {
        let m = unsafe { *p.add(j) };
        if !mv_is_drop(m) && (mv_from(m) == ksq || pinned.test(mv_from(m))) && !legal(m) {
            ill[j >> 6] |= 1 << (j & 63);
            any = 1;
        }
    }
    if any == 0 {
        return;
    }
    let mut last = n;
    let mut i = 0;
    unsafe {
        loop {
            let mut w = i >> 6;
            let mut bits = *ill.get_unchecked(w) & (!0u64 << (i & 63));
            while bits == 0 {
                w += 1;
                if w * 64 >= last {
                    list.len = last;
                    return;
                }
                bits = *ill.get_unchecked(w);
            }
            i = w * 64 + bits.trailing_zeros() as usize;
            if i >= last {
                break;
            }
            last -= 1;
            *p.add(i) = *p.add(last);
            if *ill.get_unchecked(last >> 6) & (1 << (last & 63)) == 0 {
                *ill.get_unchecked_mut(i >> 6) &= !(1 << (i & 63));
            }
        }
    }
    list.len = last;
}

pub fn gen_legal(pos: &Position, list: &mut MoveList) {
    if pos.side == BLACK {
        legal_all_us::<BLACK, true>(pos, list)
    } else {
        legal_all_us::<WHITE, true>(pos, list)
    }
}

pub fn gen_legal_noall(pos: &Position, list: &mut MoveList) {
    if pos.side == BLACK {
        legal_all_us::<BLACK, false>(pos, list)
    } else {
        legal_all_us::<WHITE, false>(pos, list)
    }
}

pub fn legal_moves(pos: &Position) -> Vec<Move> {
    let mut l = MoveList::new();
    gen_legal(pos, &mut l);
    l.as_slice().to_vec()
}

