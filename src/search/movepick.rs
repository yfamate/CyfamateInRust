use crate::bb::Bb;
use crate::hist::*;
use crate::movegen::*;
use crate::position::{rb_promo, Position};
use crate::tables::*;
use crate::types::*;
use crate::values::{THR_MIN, THR_Q, VAL};

#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
#[repr(C)]
pub struct ExtMove {
    pub mv: Move,
    pub value: i32,
}

pub const MAIN_TT: i32 = 0;
pub const CAPTURE_INIT: i32 = 1;
pub const GOOD_CAPTURE: i32 = 2;
pub const QUIET_INIT: i32 = 3;
pub const GOOD_QUIET: i32 = 4;
pub const BAD_CAPTURE: i32 = 5;
pub const BAD_QUIET: i32 = 6;
pub const EVASION_TT: i32 = 7;
pub const EVASION_INIT: i32 = 8;
pub const EVASION: i32 = 9;
pub const PROBCUT_TT: i32 = 10;
pub const PROBCUT_INIT: i32 = 11;
pub const PROBCUT: i32 = 12;
pub const QSEARCH_TT: i32 = 13;
pub const QCAPTURE_INIT: i32 = 14;
pub const QCAPTURE: i32 = 15;

pub const MP_SLOT: usize = MAX_MOVES + 16;

const GOOD_QUIET_TH: i32 = -5907;
const LAZY_LIMIT: i32 = -5551;
const TIH_PICK: i32 = 1232;
const LOWPLY_W: i32 = 2560;
const CHK_SEE: i32 = -63;
const CHK_BONUS: i32 = 26355;
const EVA_CONT2: i32 = 11;

#[inline]
fn partial_insertion_select(a: &mut [ExtMove], limit: i32) -> usize {
    if a.is_empty() {
        return 0;
    }
    #[cfg(all(feature = "pisel", simd_native))]
    {
        return unsafe { partial_insertion_select_v(a, limit) };
    }
    #[cfg(all(feature = "pisel", not(simd_native), simd_x2))]
    {
        return unsafe { partial_insertion_select_avx2(a, limit) };
    }
    #[cfg(not(all(feature = "pisel", any(simd_native, simd_x2))))]
    {
        let mut se = 0usize;
        for p in 1..a.len() {
            if a[p].value >= limit {
                se += 1;
                a.swap(p, se);
            }
        }
        se + 1
    }
}

#[cfg(all(feature = "pisel", not(simd_native), simd_x2))]
unsafe fn partial_insertion_select_avx2(a: &mut [ExtMove], limit: i32) -> usize {
    use core::arch::x86_64::*;
    let n = a.len();
    let lim = _mm256_set1_epi32(limit);
    let mut se = 0usize;
    let mut base = 0usize;
    while base < n {
        let end = (base + 64).min(n);
        let src = a.as_ptr() as *const i32;
        let mut m = 0u64;
        let mut i = base;
        while i + 4 <= end {
            let v = _mm256_loadu_si256(src.add(2 * i) as *const __m256i);
            let lt = _mm256_movemask_pd(_mm256_castsi256_pd(_mm256_cmpgt_epi32(lim, v))) as u64;
            m |= (lt ^ 15) << (i - base);
            i += 4;
        }
        while i < end {
            if a.get_unchecked(i).value >= limit {
                m |= 1u64 << (i - base);
            }
            i += 1;
        }
        if base == 0 {
            m &= !1;
        }
        let p = a.as_mut_ptr();
        while m != 0 {
            let q = base + m.trailing_zeros() as usize;
            m &= m - 1;
            se += 1;
            std::ptr::swap(p.add(q), p.add(se));
        }
        base = end;
    }
    se + 1
}

#[cfg(all(feature = "pisel", simd_native))]
#[target_feature(enable = "avx512f,bmi2")]
unsafe fn partial_insertion_select_v(a: &mut [ExtMove], limit: i32) -> usize {
    use std::arch::x86_64::*;
    let n = a.len();
    let lim = _mm512_set1_epi32(limit);
    let mut se = 0usize;
    let mut base = 0usize;
    while base < n {
        let end = (base + 64).min(n);
        let src = a.as_ptr() as *const i32;
        let mut m = 0u64;
        let mut i = base;
        while i < end {
            let left = end - i;
            let k: __mmask16 = if left >= 8 { 0xffff } else { ((1u32 << (2 * left)) - 1) as u16 };
            let v = _mm512_maskz_loadu_epi32(k, src.add(2 * i));
            let ge = _mm512_mask_cmpge_epi32_mask(k & 0xaaaa, v, lim);
            m |= (_pext_u32(ge as u32, 0xaaaa) as u64) << (i - base);
            i += 8;
        }
        if base == 0 {
            m &= !1;
        }
        let p = a.as_mut_ptr();
        while m != 0 {
            let q = base + m.trailing_zeros() as usize;
            m &= m - 1;
            se += 1;
            std::ptr::swap(p.add(q), p.add(se));
        }
        base = end;
    }
    se + 1
}

pub fn stable_sort_desc(a: &mut [ExtMove]) {
    let n = a.len();
    if n <= 32 {
        for i in 1..n {
            let t = a[i];
            let mut j = i;
            while j > 0 && a[j - 1].value < t.value {
                a[j] = a[j - 1];
                j -= 1;
            }
            a[j] = t;
        }
        return;
    }
    const RUN: usize = 16;
    let mut lo = 0;
    while lo < n {
        stable_sort_desc(&mut a[lo..(lo + RUN).min(n)]);
        lo += RUN;
    }
    let mut buf = [ExtMove::default(); MP_SLOT];
    let mut w = RUN;
    let mut in_buf = false;
    while w < n {
        {
            let (src, dst): (&[ExtMove], &mut [ExtMove]) = if in_buf {
                (unsafe { std::slice::from_raw_parts(buf.as_ptr(), n) }, unsafe { std::slice::from_raw_parts_mut(a.as_mut_ptr(), n) })
            } else {
                (unsafe { std::slice::from_raw_parts(a.as_ptr(), n) }, unsafe { std::slice::from_raw_parts_mut(buf.as_mut_ptr(), n) })
            };
            let mut lo = 0;
            while lo < n {
                let (mut i, ie) = (lo, (lo + w).min(n));
                let (mut j, je) = (ie, (lo + 2 * w).min(n));
                let mut o = lo;
                while i < ie && j < je {
                    if src[j].value > src[i].value {
                        dst[o] = src[j];
                        j += 1;
                    } else {
                        dst[o] = src[i];
                        i += 1;
                    }
                    o += 1;
                }
                while i < ie {
                    dst[o] = src[i];
                    i += 1;
                    o += 1;
                }
                while j < je {
                    dst[o] = src[j];
                    j += 1;
                    o += 1;
                }
                lo += 2 * w;
            }
        }
        in_buf = !in_buf;
        w *= 2;
    }
    if in_buf {
        a.copy_from_slice(&buf[..n]);
    }
}

#[inline]
pub fn attacks_all(pos: &Position, c: Color) -> Bb {
    debug_assert!(c < 2);
    unsafe { std::hint::assert_unchecked(c < 2); }
    let occ = pos.occ();
    let mut a = pos.pawn_attacks(c);
    for s in pos.pieces(c, KNIGHT as usize) { a |= at2!(KNIGHT_ATK, c, s); }
    for s in pos.pieces(c, SILVER as usize) { a |= at2!(SILVER_ATK, c, s); }
    for s in pos.pieces(c, GOLDS) { a |= at2!(GOLD_ATK, c, s); }
    for s in pos.pieces(c, HDK) { a |= at!(KING_ATK, s); }
    for s in pos.pieces(c, LANCE as usize) { a |= lance_att(c, s, occ); }
    for s in pos.pieces(c, BH) { a |= bishop_att(s, occ); }
    for s in pos.pieces(c, RD) { a |= rook_att(s, occ); }
    a
}

#[allow(dead_code)]
#[inline(always)]
fn pf<T>(p: *const T) { crate::pf::hist(p) }

const MP_SIMD: bool = cfg!(simd_native);

#[cfg_attr(simd_native, repr(C, align(64)))]
#[cfg_attr(not(simd_native), repr(C, align(16)))]
struct Sqb([u8; 192]);
#[cfg_attr(simd_native, target_feature(enable = "avx512f,avx512bw"))]
unsafe fn sq_bytes(b: &mut Sqb, thr: &[Bb; 5], tih: Bb) {
    #[cfg(all(not(simd_native), simd_x2))]
    {
        use core::arch::x86_64::*;
        let shuf = _mm256_setr_epi8(0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 1, 1, 1, 1, 2, 2, 2, 2, 2, 2, 2, 2, 3, 3, 3, 3, 3, 3, 3, 3);
        let bitm = _mm256_set1_epi64x(0x8040_2010_0804_0201u64 as i64);
        let movm = |k: u32| -> __m256i {
            let s = _mm256_shuffle_epi8(_mm256_set1_epi32(k as i32), shuf);
            _mm256_cmpeq_epi8(_mm256_and_si256(s, bitm), bitm)
        };
        let v8 = _mm256_set1_epi8(8);
        let chunk = |tih_u: u32, t1: u32, t2: u32, t3: u32, t4: u32| -> __m256i {
            let mut k = _mm256_and_si256(movm(tih_u), v8);
            k = _mm256_sub_epi8(k, movm(t1));
            k = _mm256_sub_epi8(k, movm(t2));
            k = _mm256_sub_epi8(k, movm(t3));
            k = _mm256_sub_epi8(k, movm(t4));
            k
        };
        let p = b.0.as_mut_ptr();
        let lo0 = chunk(tih.0[0] as u32, thr[1].0[0] as u32, thr[2].0[0] as u32, thr[3].0[0] as u32, thr[4].0[0] as u32);
        let lo1 = chunk((tih.0[0] >> 32) as u32, (thr[1].0[0] >> 32) as u32, (thr[2].0[0] >> 32) as u32, (thr[3].0[0] >> 32) as u32, (thr[4].0[0] >> 32) as u32);
        let hi0 = chunk(tih.0[1] as u32, thr[1].0[1] as u32, thr[2].0[1] as u32, thr[3].0[1] as u32, thr[4].0[1] as u32);
        _mm256_storeu_si256(p as *mut __m256i, lo0);
        _mm256_storeu_si256(p.add(32) as *mut __m256i, lo1);
        _mm256_storeu_si256(p.add(63) as *mut __m256i, hi0);
        let z = _mm256_setzero_si256();
        _mm256_storeu_si256(p.add(95) as *mut __m256i, z);
        _mm256_storeu_si256(p.add(128) as *mut __m256i, z);
        _mm256_storeu_si256(p.add(160) as *mut __m256i, z);
        return;
    }
    #[cfg(not(all(not(simd_native), simd_x2)))]
    {
        use crate::simd::*;
        let half = |h: usize| {
            let mut k = _mm512_and_si512(_mm512_movm_epi8(tih.0[h]), _mm512_set1_epi8(8));
            for c in 1..5 {
                k = _mm512_sub_epi8(k, _mm512_movm_epi8(thr[c].0[h]));
            }
            k
        };
        let (lo, hi) = (half(0), half(1));
        let p = b.0.as_mut_ptr();
        _mm512_storeu_si512(p as *mut _, lo);
        _mm512_storeu_si512(p.add(64) as *mut _, _mm512_setzero_si512());
        _mm512_storeu_si512(p.add(63) as *mut _, hi);
        _mm512_storeu_si512(p.add(128) as *mut _, _mm512_setzero_si512());
    }
}

#[cfg(all(not(simd_native), simd_x2))]
#[inline(never)]
unsafe fn pv_row_avx2(out: *mut i32, mr: *const i16, c: [*const i16; 4], sqb: *const u8, mn: u32, q: i32) {
    use core::arch::x86_64::*;
    let w0 = _mm256_castsi256_ps(_mm256_set1_epi32(TIH_PICK));
    let w1 = _mm256_castsi256_ps(_mm256_set1_epi32(TIH_PICK << 16));
    let v7 = _mm256_set1_epi32(7);
    let vmn = _mm256_set1_epi32(mn as i32);
    let vq = _mm256_set1_epi32(q);
    let mut s = 0usize;
    while s < 80 {
        let m0 = _mm256_loadu_si256(mr.add(4 * s) as *const __m256i);
        let m1 = _mm256_loadu_si256(mr.add(4 * s + 16) as *const __m256i);
        let pairs = _mm256_permute4x64_epi64::<0xD8>(_mm256_castps_si256(_mm256_shuffle_ps::<0x88>(
            _mm256_castsi256_ps(m0),
            _mm256_castsi256_ps(m1),
        )));
        let bb = _mm256_cvtepu8_epi32(_mm_loadl_epi64(sqb.add(s) as *const __m128i));
        let w = _mm256_castps_si256(_mm256_blendv_ps(
            w0,
            w1,
            _mm256_castsi256_ps(_mm256_slli_epi32::<28>(bb)),
        ));
        let mut v = _mm256_madd_epi16(pairs, w);
        v = _mm256_srai_epi32::<10>(_mm256_add_epi32(v, _mm256_srli_epi32::<22>(_mm256_srai_epi32::<31>(v))));
        let lt = _mm256_cmpgt_epi32(vmn, _mm256_and_si256(bb, v7));
        v = _mm256_sub_epi32(v, _mm256_andnot_si256(lt, vq));
        for p in c {
            v = _mm256_add_epi32(v, _mm256_cvtepi16_epi32(_mm_loadu_si128(p.add(s) as *const __m128i)));
        }
        _mm256_storeu_si256(out.add(s) as *mut __m256i, v);
        s += 8;
    }
    let bt = *sqb.add(80) as u32;
    let mut v = (*mr.add(80 * 4 + (bt >> 3) as usize) as i32) * TIH_PICK / 1024;
    v -= ((bt & 7) >= mn) as i32 * q;
    v += *c[0].add(80) as i32 + *c[1].add(80) as i32 + *c[2].add(80) as i32 + *c[3].add(80) as i32;
    *out.add(80) = v;
}

#[cfg_attr(simd_native, repr(C, align(64)))]
#[cfg_attr(not(simd_native), repr(C, align(16)))]
struct Pl([i32; 8 * 96]);

#[cfg_attr(simd_native, target_feature(enable = "avx512f,avx512bw,avx512vl"))]
unsafe fn pv_row(out: *mut i32, mr: *const i16, c: [*const i16; 4], sqb: *const u8, mn: u32, q: i32) {
    use crate::simd::*;
    let iota4 = _mm256_setr_epi16(0, 4, 8, 12, 16, 20, 24, 28, 32, 36, 40, 44, 48, 52, 56, 60);
    let vt = _mm512_set1_epi32(TIH_PICK);
    let v1023 = _mm512_set1_epi32(1023);
    let v7 = _mm512_set1_epi32(7);
    let vmn = _mm512_set1_epi32(mn as i32);
    let vq = _mm512_set1_epi32(q);
    let mut s = 0usize;
    while s < 96 {
        let nv = if 81 - s < 16 { 81 - s } else { 16 };
        let w0 = 4 * nv.min(8);
        let w1 = 4 * nv.saturating_sub(8);
        let km: __mmask16 = if nv == 16 { 0xffff } else { ((1u32 << nv) - 1) as u16 };
        let kw0: __mmask32 = if w0 == 32 { !0 } else { (1u32 << w0) - 1 };
        let kw1: __mmask32 = if w1 == 32 { !0 } else { (1u32 << w1) - 1 };
        let a = _mm512_maskz_loadu_epi16(kw0, mr.add(s * 4));
        let b = _mm512_maskz_loadu_epi16(kw1, mr.add(s * 4 + 32));
        let bb = _mm_maskz_loadu_epi8(km, sqb.add(s) as *const i8);
        let ix = _mm256_add_epi16(iota4, _mm256_srli_epi16::<3>(_mm256_cvtepu8_epi16(bb)));
        let h = _mm512_permutex2var_epi16(a, _mm512_zextsi256_si512(ix), b);
        let mut v = mul_i16(_mm512_cvtepi16_epi32(_mm512_castsi512_si256(h)), vt);
        v = _mm512_srai_epi32::<10>(_mm512_add_epi32(v, _mm512_and_si512(_mm512_srai_epi32::<31>(v), v1023)));
        for p in c {
            v = _mm512_add_epi32(v, _mm512_cvtepi16_epi32(_mm256_maskz_loadu_epi16(km, p.add(s))));
        }
        let ge = _mm512_cmpge_epu32_mask(_mm512_and_si512(_mm512_cvtepu8_epi32(bb), v7), vmn);
        v = _mm512_mask_sub_epi32(v, ge, v, vq);
        _mm512_storeu_si512(out.add(s) as *mut _, v);
        s += 16;
    }
}

#[cfg_attr(simd_native, target_feature(enable = "avx512f,avx512bw,avx512vl"))]
unsafe fn bv_board(
    out: *mut ExtMove,
    mut n: usize,
    ml: &[Move],
    mh: *const i16,
    c: [*const i16; 4],
    sqb: *const u8,
    check_sq: *const Bb,
    cip: *mut u16,
    nck: &mut usize,
) -> usize {
    use crate::simd::*;
    let vq = _mm512_loadu_si512(THR_Q.as_ptr() as *const _);
    let vmn = _mm512_cvtepu8_epi32(_mm_loadu_si128(THR_MIN.as_ptr() as *const _));
    let vt = _mm512_set1_epi32(TIH_PICK);
    let v1023 = _mm512_set1_epi32(1023);
    let v7 = _mm512_set1_epi32(7);
    let v15 = _mm512_set1_epi32(15);
    let v7f = _mm512_set1_epi32(0x7f);
    let vffff = _mm512_set1_epi32(0xffff);
    let vff = _mm512_set1_epi32(0xff);
    let p0 = _mm512_loadu_si512(PC81.0.as_ptr() as *const _);
    let p1 = _mm512_loadu_si512(PC81.0.as_ptr().add(16) as *const _);
    let v63 = _mm512_set1_epi32(63);
    let v2 = _mm512_set1_epi32(2);
    let v1 = _mm512_set1_epi32(1);
    let v64 = _mm512_set1_epi32(64);
    let v16q = _mm512_set1_epi64(16);
    let one64 = _mm512_set1_epi64(1);
    let vpro = _mm512_set1_epi32(MOVE_PROMOTE as i32);
    let vhorse = _mm512_set1_epi32(HORSE as i32);
    let vdragon = _mm512_set1_epi32(DRAGON as i32);
    let z = _mm512_setzero_si512();
    let iota = _mm512_setr_epi32(0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15);
    let ilo = _mm512_setr_epi32(0, 16, 1, 17, 2, 18, 3, 19, 4, 20, 5, 21, 6, 22, 7, 23);
    let ihi = _mm512_setr_epi32(8, 24, 9, 25, 10, 26, 11, 27, 12, 28, 13, 29, 14, 30, 15, 31);
    let sx16 = |x: __m512i| _mm512_srai_epi32::<16>(_mm512_slli_epi32::<16>(x));
    let sw0 = _mm512_cvtepu8_epi16(_mm256_loadu_si256(sqb as *const _));
    let sw1 = _mm512_cvtepu8_epi16(_mm256_loadu_si256(sqb.add(32) as *const _));
    let sw2 = _mm512_cvtepu8_epi16(_mm256_loadu_si256(sqb.add(64) as *const _));
    let sw3 = _mm512_cvtepu8_epi16(_mm256_loadu_si256(sqb.add(96) as *const _));
    let cq = check_sq as *const __m512i;
    let (cq0, cq1, cq2, cq3) = (_mm512_loadu_si512(cq as *const _), _mm512_loadu_si512(cq.add(1) as *const _), _mm512_loadu_si512(cq.add(2) as *const _), _mm512_loadu_si512(cq.add(3) as *const _));
    let sqw = |ix: __m512i| {
        let lo = _mm512_permutex2var_epi16(sw0, ix, sw1);
        let hi = _mm512_permutex2var_epi16(sw2, ix, sw3);
        _mm512_and_si512(_mm512_mask_blend_epi32(_mm512_test_epi32_mask(ix, v64), lo, hi), vff)
    };
    let cqw = |w: __m512i| {
        _mm512_mask_blend_epi64(_mm512_test_epi64_mask(w, v16q), _mm512_permutex2var_epi64(cq0, w, cq1), _mm512_permutex2var_epi64(cq2, w, cq3))
    };
    let nm = ml.len();
    let mut i = 0;
    while i < nm {
        let nv = (nm - i).min(16);
        let mut kv: __mmask16 = ((1u32 << nv) - 1) as u16;
        let mut mv = _mm512_maskz_loadu_epi32(kv, ml.as_ptr().add(i) as *const i32);
        let t = _mm512_and_si512(_mm512_srli_epi32::<16>(mv), v15);
        let rb = _mm512_mask_test_epi32_mask(kv, mv, vpro) & (_mm512_cmpeq_epi32_mask(t, vhorse) | _mm512_cmpeq_epi32_mask(t, vdragon));
        if rb != 0 {
            mv = _mm512_maskz_compress_epi32(kv & !rb, mv);
            kv = ((1u32 << (kv & !rb).count_ones()) - 1) as u16;
        }
        i += 16;
        let cnt = kv.count_ones() as usize;
        if cnt == 0 {
            continue;
        }
        let to = _mm512_and_si512(mv, v7f);
        let raw = _mm512_and_si512(mv, vffff);
        let pc = _mm512_srli_epi32::<16>(mv);
        let pt = _mm512_and_si512(pc, v15);
        let fi = _mm512_and_si512(_mm512_srli_epi32::<7>(mv), vff);
        let bt = sqw(to);
        let bf = sqw(fi);
        let bk = _mm512_or_si512(_mm512_and_si512(_mm512_srli_epi32::<2>(bf), v2), _mm512_srli_epi32::<3>(bt));
        let hm = _mm512_mask_i32gather_epi32::<2>(z, kv, _mm512_add_epi32(_mm512_slli_epi32::<2>(raw), bk), mh as _);
        let mut v = mul_i16(sx16(hm), vt);
        v = _mm512_srai_epi32::<10>(_mm512_add_epi32(v, _mm512_and_si512(_mm512_srai_epi32::<31>(v), v1023)));
        let k = _mm512_add_epi32(_mm512_permutex2var_epi32(p0, pc, p1), to);
        for p in c {
            v = _mm512_add_epi32(v, sx16(_mm512_mask_i32gather_epi32::<2>(z, kv, k, p as _)));
        }
        let mn = _mm512_permutexvar_epi32(pt, vmn);
        let q = _mm512_permutexvar_epi32(pt, vq);
        let gf = _mm512_cmpge_epu32_mask(_mm512_and_si512(bf, v7), mn);
        let gt = _mm512_cmpge_epu32_mask(_mm512_and_si512(bt, v7), mn);
        v = _mm512_mask_add_epi32(v, gf, v, q);
        v = _mm512_mask_sub_epi32(v, gt, v, q);
        let hi = _mm512_cmpge_epu32_mask(to, v63);
        let wi = _mm512_add_epi32(_mm512_slli_epi32::<1>(pt), _mm512_maskz_mov_epi32(hi, v1));
        let sh = _mm512_sub_epi32(to, _mm512_maskz_mov_epi32(hi, v63));
        let q0 = cqw(_mm512_cvtepu32_epi64(_mm512_castsi512_si256(wi)));
        let q1 = cqw(_mm512_cvtepu32_epi64(_mm512_extracti64x4_epi64::<1>(wi)));
        let k0 = _mm512_test_epi64_mask(_mm512_srlv_epi64(q0, _mm512_cvtepu32_epi64(_mm512_castsi512_si256(sh))), one64);
        let k1 = _mm512_test_epi64_mask(_mm512_srlv_epi64(q1, _mm512_cvtepu32_epi64(_mm512_extracti64x4_epi64::<1>(sh))), one64);
        let kc = ((k0 as u16) | ((k1 as u16) << 8)) & kv;
        _mm512_mask_storeu_epi64(out.add(n) as *mut _, kv as u8, _mm512_permutex2var_epi32(mv, ilo, v));
        _mm512_mask_storeu_epi64(out.add(n + 8) as *mut _, (kv >> 8) as u8, _mm512_permutex2var_epi32(mv, ihi, v));
        if kc != 0 {
            let nk = kc.count_ones() as usize;
            let idx = _mm512_maskz_compress_epi32(kc, _mm512_add_epi32(_mm512_set1_epi32(n as i32), iota));
            _mm512_mask_cvtepi32_storeu_epi16(cip.add(*nck) as _, ((1u32 << nk) - 1) as u16, idx);
            *nck += nk;
        }
        n += cnt;
    }
    n
}

#[inline(always)]
pub fn tih(thr: Bb, m: Move) -> usize {
    let t = thr.test(mv_to(m)) as usize;
    if mv_is_drop(m) {
        t
    } else {
        ((thr.test(mv_from(m)) as usize) << 1) | t
    }
}

#[cfg(simd_native)]
#[inline(always)]
unsafe fn mul_i16(v: crate::simd::__m512i, m: crate::simd::__m512i) -> crate::simd::__m512i {
    use core::arch::x86_64::*;
    let m = _mm512_castsi512_si256(m);
    debug_assert!(_mm256_extract_epi32::<0>(m) >= 0);
    let (mut a, b) = (_mm256_madd_epi16(_mm512_castsi512_si256(v), m), _mm256_madd_epi16(_mm512_extracti64x4_epi64::<1>(v), m));
    core::arch::asm!("/* {0} */", inout(ymm_reg) a, options(pure, nomem, nostack, preserves_flags));
    _mm512_inserti64x4::<1>(_mm512_castsi256_si512(a), b)
}
#[cfg(not(simd_native))]
#[inline(always)]
unsafe fn mul_i16(v: crate::simd::__m512i, m: crate::simd::__m512i) -> crate::simd::__m512i { crate::simd::_mm512_mullo_epi32(v, m) }
struct Pc81([i32; 32]);
static PC81: Pc81 = {
    let mut t = [0; 32];
    let mut i = 0;
    while i < 32 {
        t[i] = 81 * i as i32;
        i += 1;
    }
    Pc81(t)
};

pub struct MovePicker {
    moves: *mut ExtMove,
    cur: usize,
    end_cur: usize,
    end_bad_caps: usize,
    end_caps: usize,
    end_gen: usize,
    pub stage: i32,
    threshold: i32,
    depth: i32,
    ply: i32,
    tt_move: Move,
    skip_quiets: bool,
    hist: *const Hist,
    ch: [usize; 4],
    lazy_cur: usize,
    lazy_end: usize,
    lazy_picks: i32,
    thr_bb: *mut Bb,
    thr_ok: *mut bool,
    all: bool,
}

static THR_T: [i32; 256] = {
    let mut a = [0i32; 256];
    let mut i = 0;
    while i < 256 {
        if (i & 7) as u8 >= THR_MIN[i >> 4] {
            a[i] = THR_Q[i >> 4];
        }
        i += 1;
    }
    a
};

#[inline(never)]
unsafe fn bs_mh_chk(
    mut out_cur: *mut ExtMove,
    n0: usize,
    all: &[Move],
    mh: *const i16,
    sb: *const u8,
    chk: *const Bb,
    mut cp: *mut u16,
) -> (usize, *mut u16) {
    let tt = THR_T.as_ptr();
    let mut n = n0;
    for &mv in all {
        if rb_promo(mv) {
            continue;
        }
        let to = mv_to(mv);
        let bf = *sb.add(((mv >> 7) & 0xff) as usize) as usize;
        let bt = *sb.add(to) as usize;
        let v = *mh.add((mv & 0xffff) as usize * 4 + (((bf >> 2) & 2) | (bt >> 3))) as i32 * TIH_PICK / 1024;
        let p16 = (Position::moved_piece(mv) & 15) as usize * 16;
        *out_cur = ExtMove { mv, value: v + *tt.add(p16 + bf) - *tt.add(p16 + bt) };
        out_cur = out_cur.add(1);
        *cp = n as u16;
        cp = cp.add((*((chk as *const u8).add(p16) as *const Bb)).test(to) as usize);
        n += 1;
    }
    (n, cp)
}

#[inline(never)]
unsafe fn bs_cont4(mut cur: *mut ExtMove, end: *mut ExtMove, c0: *const i16, c1: *const i16, c2: *const i16, c3: *const i16) {
    while cur < end {
        let mv = (*cur).mv;
        let k = pt_idx(Position::moved_piece(mv), mv_to(mv));
        (*cur).value += *c0.add(k) as i32 + *c1.add(k) as i32 + *c2.add(k) as i32 + *c3.add(k) as i32;
        cur = cur.add(1);
    }
}

#[allow(clippy::too_many_arguments)]
#[inline]
unsafe fn bs_board(
    out: *mut ExtMove,
    n0: usize,
    all: &[Move],
    mh: *const i16,
    c: [*const i16; 4],
    sqb: &Sqb,
    chk: &[Bb; 16],
    ci: *mut u16,
    nck: &mut usize,
) -> usize {
    let start = out.add(n0);
    let (n, cp) = bs_mh_chk(start, n0, all, mh, sqb.0.as_ptr(), chk.as_ptr(), ci.add(*nck));
    *nck = cp.offset_from(ci) as usize;
    bs_cont4(start, out.add(n), c[0], c[1], c[2], c[3]);
    n
}

impl MovePicker {
    #[allow(clippy::too_many_arguments)]
    pub fn new(pos: &Position, buf: *mut ExtMove, ttm: Move, depth: i32, hist: *const Hist, ch: [usize; 4], ply: i32, thr_bb: *mut Bb, thr_ok: *mut bool, all: bool) -> MovePicker {
        let ok = (ttm != MOVE_NONE && pos.pseudo_legal_a(ttm, all)) as i32;
        let stage = if pos.in_check() { EVASION_TT + 1 - ok } else { (if depth > 0 { MAIN_TT } else { QSEARCH_TT }) + 1 - ok };
        MovePicker {
            moves: buf,
            cur: 0,
            end_cur: 0,
            end_bad_caps: 0,
            end_caps: 0,
            end_gen: 0,
            stage,
            threshold: 0,
            depth,
            ply,
            tt_move: ttm,
            skip_quiets: false,
            hist,
            ch,
            lazy_cur: 0,
            lazy_end: 0,
            lazy_picks: 0,
            thr_bb,
            thr_ok,
            all,
        }
    }

    pub fn new_probcut(pos: &Position, buf: *mut ExtMove, ttm: Move, th: i32, hist: *const Hist, all: bool) -> MovePicker {
        let ok = (ttm != MOVE_NONE && pos.capture_stage(ttm) && pos.pseudo_legal_a(ttm, all)) as i32;
        let mut mp = MovePicker::new(pos, buf, MOVE_NONE, 1, hist, [0; 4], 0, std::ptr::null_mut(), std::ptr::null_mut(), all);
        mp.tt_move = ttm;
        mp.threshold = th;
        mp.stage = PROBCUT_TT + 1 - ok;
        mp
    }

    #[inline(always)]
    fn m(&self, i: usize) -> &mut ExtMove { unsafe { &mut *self.moves.add(i) } }
    #[inline(always)]
    fn sl(&self, a: usize, b: usize) -> &mut [ExtMove] { unsafe { std::slice::from_raw_parts_mut(self.moves.add(a), b - a) } }
    #[inline(always)]
    fn h(&self) -> &Hist { unsafe { &*self.hist } }

    pub fn skip_quiet_moves(&mut self) { self.skip_quiets = true; }

    #[inline(always)]
    fn thr_known(&self) -> Bb { unsafe { if !self.thr_ok.is_null() && *self.thr_ok { *self.thr_bb } else { Bb::ALL } } }

    fn tih_thr(&self, pos: &Position) -> Bb {
        if self.thr_ok.is_null() {
            return attacks_all(pos, pos.side ^ 1);
        }
        unsafe {
            if !*self.thr_ok {
                *self.thr_bb = attacks_all(pos, pos.side ^ 1);
                *self.thr_ok = true;
            }
            *self.thr_bb
        }
    }

    #[cold]
    #[inline(never)]
    fn gen_caps_all(pos: &Position, ml: &mut MoveList) {
        if pos.side == BLACK {
            generate_general::<BLACK, CAPTURES, true>(pos, ml, 0);
        } else {
            generate_general::<WHITE, CAPTURES, true>(pos, ml, 0);
        }
    }

    #[cold]
    #[inline(never)]
    fn gen_quiets_board_all(pos: &Position, ml: &mut MoveList) {
        if pos.side == BLACK {
            generate_general::<BLACK, QUIETS_BOARD, true>(pos, ml, 0);
        } else {
            generate_general::<WHITE, QUIETS_BOARD, true>(pos, ml, 0);
        }
    }

    #[cold]
    #[inline(never)]
    fn gen_evas_all(pos: &Position, ml: &mut MoveList) {
        if pos.side == BLACK {
            generate_evasions::<BLACK, true>(pos, ml);
        } else {
            generate_evasions::<WHITE, true>(pos, ml);
        }
    }

    #[inline(always)]
    fn lp_scale(ply: i32, x: i32) -> i32 {
        match ply {
            0 => 10 * x,
            1 => 5 * x,
            2 => 10 * x / 3,
            3 => 10 * x / 4,
            4 => 2 * x,
            _ => LOWPLY_W * x / (256 * (ply + 1)),
        }
    }

    #[inline(never)]
    fn init_caps(&mut self, pos: &Position) {
        self.cur = 0;
        self.end_bad_caps = 0;
        let mut ml = MoveList::new();
        let us = pos.side;
        if !self.all {
            if us == BLACK {
                generate_general::<BLACK, CAPTURES, false>(pos, &mut ml, 0);
            } else {
                generate_general::<WHITE, CAPTURES, false>(pos, &mut ml, 0);
            }
        } else {
            Self::gen_caps_all(pos, &mut ml);
        }
        let h = self.h();
        let mut n = 0;
        let thr = self.tih_thr(pos);
        for &mv in ml.as_slice() {
            let to = mv_to(mv);
            let v = h.capture_score(Hist::cap_idx(Position::moved_piece(mv), to, thr.test(to), type_of(pos.piece_on(to))));
            *self.m(n) = ExtMove { mv, value: v };
            n += 1;
        }
        let ef = at!(ZONE, us);
        let occ = pos.occ();
        let emp = Bb::ALL.andnot(occ);
        let rb = pos.by_color[us] & (pos.by_type[BISHOP as usize] | pos.by_type[ROOK as usize]);
        for fr in rb {
            let pc = pos.piece_on(fr);
            let mut to_bb = attacks(type_of(pc), us, fr, occ) & emp;
            if !ef.test(fr) {
                to_bb &= ef;
            }
            for t in to_bb {
                let mv = mv_promote(fr, t, pc + PROMOTE);
                let v = h.capture_score(Hist::cap_idx(pc + PROMOTE, t, thr.test(t), 0));
                *self.m(n) = ExtMove { mv, value: v };
                n += 1;
            }
        }
        self.end_cur = n;
        self.end_caps = n;
        crate::vsort::sort_desc(self.sl(0, n));
    }

    #[inline(never)]
    fn init_quiets(&mut self, pos: &Position) {
        if self.skip_quiets {
            return;
        }
        let us = pos.side;
        let them = us ^ 1;
        let ch = self.ch;
        let pfp = crate::pf::get();
        if self.ply > 0 && pfp.has(crate::pf::F_PLANEPF) {
            let h_hist = pfp.hist;
            let pad = if pfp.has(crate::pf::F_PLANEPF_EXACT) { 0 } else { 64 };
            let step = crate::pf::line_step();
            let h = self.h();
            let hd = pos.hand[us];
            for pt in held_kinds(hd) {
                let dp = make_piece(us, pt);
                let a = unsafe { h.main.ptr().add(Hist::main_idx(us, mv_drop(pt, 0, dp), 0)) } as *const i8;
                unsafe { crate::pf::emit_range(h_hist, step, a, 0, 81 * 8 + pad) };
                let k0 = pt_idx(dp, 0);
                for c in 0..4 {
                    let b = unsafe { h.cont.ptr().add(ch[c] + k0) } as *const i8;
                    unsafe { crate::pf::emit_range(h_hist, step, b, 0, 81 * 2 + pad) };
                }
            }
        }
        let p1 = pos.attacks_by(them, PAWN as usize);
        let t2 = p1 | pos.attacks_by(them, LANCE as usize) | pos.attacks_by(them, KNIGHT as usize);
        let t3 = t2 | pos.attacks_by(them, SILVER as usize) | pos.attacks_by(them, GOLDS);
        let t4 = t3 | pos.attacks_by(them, BISHOP as usize) | pos.attacks_by(them, ROOK as usize);
        let thr = [Bb::ZERO, p1, t2, t3, t4];
        let tihb = unsafe {
            if !self.thr_ok.is_null() && *self.thr_ok {
                *self.thr_bb
            } else {
                let m = t4 | pos.attacks_by(them, HDK);
                if !self.thr_ok.is_null() {
                    *self.thr_bb = m;
                    *self.thr_ok = true;
                }
                m
            }
        };
        let mut sqb = std::mem::MaybeUninit::<Sqb>::uninit();
        let sqb = unsafe {
            sq_bytes(&mut *sqb.as_mut_ptr(), &thr, tihb);
            sqb.assume_init_ref()
        };
        let start = self.cur;
        let mut cidx = std::mem::MaybeUninit::<[u16; MAX_MOVES]>::uninit();
        let cip = cidx.as_mut_ptr() as *mut u16;
        let mut nck = 0;
        let mut n = self.init_quiet_board(pos, pfp, sqb, cip, &mut nck);
        if pos.hand[us] != 0 {
            n = self.init_quiet_drops(pos, sqb, n, cip, &mut nck);
        }
        for i in 0..nck {
            let e = self.m(unsafe { *cip.add(i) } as usize);
            if pos.see_ge_t(e.mv, CHK_SEE, tihb) {
                e.value += CHK_BONUS;
            }
        }
        self.end_cur = n;
        self.end_gen = n;
        self.lazy_cur = start;
        self.lazy_end = start + partial_insertion_select(self.sl(start, n), LAZY_LIMIT * self.depth);
    }

    #[inline(never)]
    fn init_quiet_board(&mut self, pos: &Position, pfp: crate::pf::PfProfile, sqb: &Sqb, cip: *mut u16, nck: &mut usize) -> usize {
        let us = pos.side;
        let ch = self.ch;
        let mut ml = MoveList::new();
        if !self.all {
            if us == BLACK {
                generate_general::<BLACK, QUIETS_BOARD, false>(pos, &mut ml, 0);
            } else {
                generate_general::<WHITE, QUIETS_BOARD, false>(pos, &mut ml, 0);
            }
        } else {
            Self::gen_quiets_board_all(pos, &mut ml);
        }
        let h = self.h();
        if pfp.has(crate::pf::F_BX2) {
            let h_hist = pfp.hist;
            let pr = h.p_tab(ph_key(pos.state().pawn_key, pos.king[us ^ 1]));
            let (mh, ph, cp) = (h.main.ptr(), h.pawn.ptr(), h.cont.ptr());
            macro_rules! bx_loop {
                ($h:expr) => {
                    for &mv in ml.as_slice() {
                        let k = pt_idx(Position::moved_piece(mv), mv_to(mv));
                        unsafe {
                            crate::pf::emit_c::<$h, i16>(mh.add(Hist::main_idx(us, mv, 0)));
                            crate::pf::emit_c::<$h, i16>(ph.add(pr + k));
                            crate::pf::emit_c::<$h, i16>(cp.add(ch[0] + k));
                            crate::pf::emit_c::<$h, i16>(cp.add(ch[1] + k));
                            crate::pf::emit_c::<$h, i16>(cp.add(ch[2] + k));
                            crate::pf::emit_c::<$h, i16>(cp.add(ch[3] + k));
                        }
                    }
                };
            }
            if h_hist == crate::pf::Hint::T0 {
                bx_loop!({ crate::simd::_MM_HINT_T0 });
            } else {
                match h_hist {
                    crate::pf::Hint::Off => {}
                    crate::pf::Hint::Nta => bx_loop!({ crate::simd::_MM_HINT_NTA }),
                    crate::pf::Hint::T2 => bx_loop!({ crate::simd::_MM_HINT_T2 }),
                    crate::pf::Hint::T1 => bx_loop!({ crate::simd::_MM_HINT_T1 }),
                    crate::pf::Hint::T0 => bx_loop!({ crate::simd::_MM_HINT_T0 }),
                }
            }
        }
        let ply = self.ply;
        let lp_base = if (ply as usize) < LOW_PLY { Some(ply as usize * 65536) } else { None };
        let check_sq = &pos.chk().sq;
        let mut n = self.cur;
        let all = ml.as_slice();
        let nmain = all.len();
        if lp_base.is_none() && MP_SIMD {
            let mh = unsafe { h.main.ptr().add(Hist::main_idx(us, 0, 0)) } as *const i16;
            let cp = h.cont.ptr() as *const i16;
            n = unsafe {
                bv_board(
                    self.moves,
                    n,
                    &all[..nmain],
                    mh,
                    [cp.add(ch[0]), cp.add(ch[1]), cp.add(ch[2]), cp.add(ch[3])],
                    sqb.0.as_ptr(),
                    check_sq.as_ptr(),
                    cip,
                    nck,
                )
            };
        } else if lp_base.is_none() {
            let cp = h.cont.ptr() as *const i16;
            unsafe {
                let mh = h.main.ptr().add(Hist::main_idx(us, 0, 0)) as *const i16;
                let c = [cp.add(ch[0]), cp.add(ch[1]), cp.add(ch[2]), cp.add(ch[3])];
                n = bs_board(self.moves, n, all, mh, c, sqb, check_sq, cip, nck);
            }
        } else {
            for &mv in &all[..nmain] {
                if rb_promo(mv) {
                    continue;
                }
                let to = mv_to(mv);
                let pc = Position::moved_piece(mv);
                let pt = type_of(pc);
                let k = pt_idx(pc, to);
                let bf = unsafe { *sqb.0.get_unchecked(((mv >> 7) & 0xff) as usize) } as u32;
                let bt = unsafe { *sqb.0.get_unchecked(to) } as u32;
                let mut v = h.main.get(Hist::main_idx(us, mv, (((bf >> 2) & 2) | (bt >> 3)) as usize)) * TIH_PICK / 1024;
                v += h.cont.get(ch[0] + k) + h.cont.get(ch[1] + k) + h.cont.get(ch[2] + k) + h.cont.get(ch[3] + k);
                if let Some(b) = lp_base {
                    v += Self::lp_scale(ply, h.low_ply.get(b + (mv & 0xffff) as usize));
                }
                let mn = THR_MIN[pt as usize] as u32;
                v += (((bf & 7) >= mn) as i32 - ((bt & 7) >= mn) as i32) * THR_Q[pt as usize];
                unsafe { *cip.add(*nck) = n as u16 };
                *nck += check_sq[pt as usize].test(to) as usize;
                *self.m(n) = ExtMove { mv, value: v };
                n += 1;
            }
        }
        n
    }

    #[inline(never)]
    fn init_quiet_drops(&mut self, pos: &Position, sqb: &Sqb, n: usize, cip: *mut u16, nck: &mut usize) -> usize {
        let us = pos.side;
        let ch = self.ch;
        let h = self.h();
        let ply = self.ply;
        let lp_base = if (ply as usize) < LOW_PLY { Some(ply as usize * 65536) } else { None };
        let check_sq = &pos.chk().sq;
        let mut pl = std::mem::MaybeUninit::<Pl>::uninit();
        let plp = pl.as_mut_ptr() as *mut i32;
        let hd = pos.hand[us];
        let cp = h.cont.ptr() as *const i16;
        for pt in held_kinds(hd) {
            let dp = make_piece(us, pt);
            let r0 = Hist::main_idx(us, mv_drop(pt, 0, dp), 0);
            let k0 = pt_idx(dp, 0);
            let mn = THR_MIN[pt as usize] as u32;
            let q = THR_Q[pt as usize];
            let out = unsafe { plp.add(pt as usize * 96) };
            unsafe {
                match lp_base {
                    None if MP_SIMD => pv_row(
                        out,
                        h.main.ptr().add(r0),
                        [cp.add(ch[0] + k0), cp.add(ch[1] + k0), cp.add(ch[2] + k0), cp.add(ch[3] + k0)],
                        sqb.0.as_ptr(),
                        mn,
                        q,
                    ),
                    #[cfg(all(not(simd_native), simd_x2))]
                    None => pv_row_avx2(
                        out,
                        h.main.ptr().add(r0),
                        [cp.add(ch[0] + k0), cp.add(ch[1] + k0), cp.add(ch[2] + k0), cp.add(ch[3] + k0)],
                        sqb.0.as_ptr(),
                        mn,
                        q,
                    ),
                    lp => {
                        for sq in 0..81 {
                            let bt = sqb.0[sq] as u32;
                            let mut v = h.main.get(r0 + sq * 4 + (bt >> 3) as usize) * TIH_PICK / 1024;
                            v += h.cont.get(ch[0] + k0 + sq) + h.cont.get(ch[1] + k0 + sq) + h.cont.get(ch[2] + k0 + sq) + h.cont.get(ch[3] + k0 + sq);
                            if let Some(b) = lp {
                                v += Self::lp_scale(ply, h.low_ply.get(b + (mv_drop(pt, sq, dp) & 0xffff) as usize));
                            }
                            v -= ((bt & 7) >= mn) as i32 * q;
                            *out.add(sq) = v;
                        }
                    }
                }
            }
        }
        if us == BLACK {
            gen_drops_ext::<BLACK>(pos, self.moves, n, plp, check_sq, cip, nck)
        } else {
            gen_drops_ext::<WHITE>(pos, self.moves, n, plp, check_sq, cip, nck)
        }
    }

    #[inline(never)]
    fn init_evas(&mut self, pos: &Position) {
        let us = pos.side;
        let mut ml = MoveList::new();
        if !self.all {
            if us == BLACK {
                generate_evasions::<BLACK, false>(pos, &mut ml);
            } else {
                generate_evasions::<WHITE, false>(pos, &mut ml);
            }
        } else {
            Self::gen_evas_all(pos, &mut ml);
        }
        let h = self.h();
        let tihb = self.tih_thr(pos);
        let mut n = 0;
        for &mv in ml.as_slice() {
            let to = mv_to(mv);
            let v = if pos.capture_stage(mv) {
                VAL.piece[pos.piece_on(to) as usize] + (1 << 20)
            } else {
                let k = pt_idx(Position::moved_piece(mv), to);
                h.main.get(Hist::main_idx(us, mv, tih(tihb, mv)))
                    + h.cont.get(self.ch[0] + k)
                    + if self.depth > 0 { EVA_CONT2 * h.cont.get(self.ch[1] + k) / 8 } else { 0 }
            };
            *self.m(n) = ExtMove { mv, value: v };
            n += 1;
        }
        self.cur = 0;
        self.end_cur = n;
        self.end_gen = n;
        crate::vsort::sort_desc(self.sl(0, n));
    }

    fn finish_lazy(&mut self) {
        if self.lazy_cur != self.lazy_end {
            crate::vsort::sort_desc(self.sl(self.lazy_cur, self.lazy_end));
            self.lazy_cur = self.lazy_end;
        }
    }

    fn lazy_first(&mut self) -> i32 {
        let (c, e) = (self.cur, self.lazy_end);
        let b = c + crate::vsort::first_max(self.sl(c, e));
        crate::vsort::rot1(self.sl(c, b + 1));
        self.lazy_cur += 1;
        self.m(c).value
    }

    pub fn peek(&self) -> Move {
        match self.stage {
            GOOD_CAPTURE | BAD_CAPTURE | EVASION | QCAPTURE | PROBCUT => {
                for i in self.cur..self.end_cur {
                    let m = self.m(i).mv;
                    if m != self.tt_move {
                        return m;
                    }
                }
                MOVE_NONE
            }
            GOOD_QUIET | BAD_QUIET => {
                if self.skip_quiets || self.cur >= self.end_cur {
                    return MOVE_NONE;
                }
                if self.cur == self.lazy_cur && self.cur != self.lazy_end {
                    return self.m(self.cur + crate::vsort::first_max(self.sl(self.lazy_cur, self.lazy_end))).mv;
                }
                let good = self.stage == GOOD_QUIET;
                for i in self.cur..self.end_cur {
                    let e = self.m(i);
                    if e.mv != self.tt_move && (e.value > GOOD_QUIET_TH) == good {
                        return e.mv;
                    }
                }
                MOVE_NONE
            }
            _ => MOVE_NONE,
        }
    }

    #[cfg(feature = "nmfast")]
    #[inline(always)]
    pub fn next_move(&mut self, pos: &Position) -> Move {
        let c = self.cur;
        match self.stage {
            EVASION | QCAPTURE => {
                if c >= self.end_cur {
                    return MOVE_NONE;
                }
                let e = *self.m(c);
                if e.mv != self.tt_move {
                    self.cur = c + 1;
                    return e.mv;
                }
            }
            GOOD_QUIET | BAD_QUIET => {
                if !self.skip_quiets && c < self.end_cur && (c != self.lazy_cur || c == self.lazy_end) {
                    let e = *self.m(c);
                    if e.mv != self.tt_move && (e.value > GOOD_QUIET_TH) == (self.stage == GOOD_QUIET) {
                        self.cur = c + 1;
                        return e.mv;
                    }
                }
            }
            BAD_CAPTURE => {
                if c < self.end_cur {
                    let e = *self.m(c);
                    if e.mv != self.tt_move {
                        self.cur = c + 1;
                        return e.mv;
                    }
                }
            }
            _ => {}
        }
        self.next_move_slow(pos)
    }

    #[cfg(not(feature = "nmfast"))]
    #[inline(always)]
    pub fn next_move(&mut self, pos: &Position) -> Move {
        self.next_move_slow(pos)
    }

    #[cfg_attr(feature = "nmfast", inline(never))]
    fn next_move_slow(&mut self, pos: &Position) -> Move {
        loop {
            match self.stage {
                MAIN_TT | EVASION_TT | QSEARCH_TT | PROBCUT_TT => {
                    self.stage += 1;
                    return self.tt_move;
                }
                CAPTURE_INIT | PROBCUT_INIT | QCAPTURE_INIT => {
                    self.init_caps(pos);
                    self.stage += 1;
                }
                GOOD_CAPTURE => {
                    while self.cur < self.end_cur {
                        let e = *self.m(self.cur);
                        if e.mv != self.tt_move {
                            if pos.see_ge_t(e.mv, -e.value / 15, self.thr_known()) {
                                self.cur += 1;
                                return e.mv;
                            }
                            let b = self.end_bad_caps;
                            unsafe { std::ptr::swap(self.moves.add(b), self.moves.add(self.cur)) };
                            self.end_bad_caps += 1;
                        }
                        self.cur += 1;
                    }
                    self.stage = QUIET_INIT;
                }
                QUIET_INIT => {
                    self.init_quiets(pos);
                    self.stage = GOOD_QUIET;
                }
                GOOD_QUIET => {
                    if !self.skip_quiets {
                        while self.cur < self.end_cur {
                            if self.cur == self.lazy_cur && self.cur != self.lazy_end {
                                if self.lazy_picks < 1 {
                                    self.lazy_picks += 1;
                                    let v = self.lazy_first();
                                    if v <= GOOD_QUIET_TH {
                                        self.cur = self.lazy_end;
                                        continue;
                                    }
                                } else {
                                    self.lazy_picks += 1;
                                    self.finish_lazy();
                                }
                            }
                            let e = *self.m(self.cur);
                            self.cur += 1;
                            if e.mv != self.tt_move && e.value > GOOD_QUIET_TH {
                                return e.mv;
                            }
                        }
                    }
                    self.cur = 0;
                    self.end_cur = self.end_bad_caps;
                    self.stage = BAD_CAPTURE;
                }
                BAD_CAPTURE => {
                    while self.cur < self.end_cur {
                        let e = *self.m(self.cur);
                        self.cur += 1;
                        if e.mv != self.tt_move {
                            return e.mv;
                        }
                    }
                    self.cur = self.end_caps;
                    self.end_cur = self.end_gen;
                    self.stage = BAD_QUIET;
                }
                BAD_QUIET => {
                    if !self.skip_quiets {
                        while self.cur < self.end_cur {
                            if self.cur == self.lazy_cur && self.cur != self.lazy_end {
                                self.lazy_picks += 1;
                                if self.lazy_picks <= 1 {
                                    self.lazy_first();
                                } else {
                                    self.finish_lazy();
                                }
                            }
                            let e = *self.m(self.cur);
                            self.cur += 1;
                            if e.mv != self.tt_move && e.value <= GOOD_QUIET_TH {
                                return e.mv;
                            }
                        }
                    }
                    return MOVE_NONE;
                }
                EVASION_INIT => {
                    self.init_evas(pos);
                    self.stage = EVASION;
                }
                EVASION | QCAPTURE => {
                    while self.cur < self.end_cur {
                        let e = *self.m(self.cur);
                        self.cur += 1;
                        if e.mv != self.tt_move {
                            return e.mv;
                        }
                    }
                    return MOVE_NONE;
                }
                PROBCUT => {
                    while self.cur < self.end_cur {
                        let e = *self.m(self.cur);
                        self.cur += 1;
                        if e.mv != self.tt_move && pos.see_ge(e.mv, self.threshold) {
                            return e.mv;
                        }
                    }
                    return MOVE_NONE;
                }
                _ => unreachable!(),
            }
        }
    }
}
