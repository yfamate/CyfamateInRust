#![allow(unused_unsafe)]

use crate::movepick::ExtMove;
use crate::simd::*;

#[inline(always)]
fn tail_mask(rem: isize) -> __mmask8 {
    if rem >= 8 {
        0xFF
    } else if rem <= 0 {
        0
    } else {
        ((1u32 << rem) - 1) as u8
    }
}

#[inline(always)]
fn net2(v: &mut [__m512i; 2]) {
    unsafe {
        { let s = _mm512_shuffle_epi32::<_MM_PERM_BADC>(v[0]); v[0] = _mm512_mask_blend_epi64(0x99, _mm512_min_epi64(v[0], s), _mm512_max_epi64(v[0], s)); }
        { let s = _mm512_shuffle_epi32::<_MM_PERM_BADC>(v[1]); v[1] = _mm512_mask_blend_epi64(0x99, _mm512_min_epi64(v[1], s), _mm512_max_epi64(v[1], s)); }
        { let s = _mm512_permutex_epi64::<0x4E>(v[0]); v[0] = _mm512_mask_blend_epi64(0xC3, _mm512_min_epi64(v[0], s), _mm512_max_epi64(v[0], s)); }
        { let s = _mm512_permutex_epi64::<0x4E>(v[1]); v[1] = _mm512_mask_blend_epi64(0xC3, _mm512_min_epi64(v[1], s), _mm512_max_epi64(v[1], s)); }
        { let s = _mm512_shuffle_epi32::<_MM_PERM_BADC>(v[0]); v[0] = _mm512_mask_blend_epi64(0xA5, _mm512_min_epi64(v[0], s), _mm512_max_epi64(v[0], s)); }
        { let s = _mm512_shuffle_epi32::<_MM_PERM_BADC>(v[1]); v[1] = _mm512_mask_blend_epi64(0xA5, _mm512_min_epi64(v[1], s), _mm512_max_epi64(v[1], s)); }
        { let s = _mm512_shuffle_i64x2::<0x4E>(v[0], v[0]); v[0] = _mm512_mask_blend_epi64(0x0F, _mm512_min_epi64(v[0], s), _mm512_max_epi64(v[0], s)); }
        { let s = _mm512_shuffle_i64x2::<0x4E>(v[1], v[1]); v[1] = _mm512_mask_blend_epi64(0xF0, _mm512_min_epi64(v[1], s), _mm512_max_epi64(v[1], s)); }
        { let s = _mm512_permutex_epi64::<0x4E>(v[0]); v[0] = _mm512_mask_blend_epi64(0x33, _mm512_min_epi64(v[0], s), _mm512_max_epi64(v[0], s)); }
        { let s = _mm512_permutex_epi64::<0x4E>(v[1]); v[1] = _mm512_mask_blend_epi64(0xCC, _mm512_min_epi64(v[1], s), _mm512_max_epi64(v[1], s)); }
        { let s = _mm512_shuffle_epi32::<_MM_PERM_BADC>(v[0]); v[0] = _mm512_mask_blend_epi64(0x55, _mm512_min_epi64(v[0], s), _mm512_max_epi64(v[0], s)); }
        { let s = _mm512_shuffle_epi32::<_MM_PERM_BADC>(v[1]); v[1] = _mm512_mask_blend_epi64(0xAA, _mm512_min_epi64(v[1], s), _mm512_max_epi64(v[1], s)); }
        { let mx = _mm512_max_epi64(v[0], v[1]); let mn = _mm512_min_epi64(v[0], v[1]); v[0] = mx; v[1] = mn; }
        { let s = _mm512_shuffle_i64x2::<0x4E>(v[0], v[0]); v[0] = _mm512_mask_blend_epi64(0x0F, _mm512_min_epi64(v[0], s), _mm512_max_epi64(v[0], s)); }
        { let s = _mm512_shuffle_i64x2::<0x4E>(v[1], v[1]); v[1] = _mm512_mask_blend_epi64(0x0F, _mm512_min_epi64(v[1], s), _mm512_max_epi64(v[1], s)); }
        { let s = _mm512_permutex_epi64::<0x4E>(v[0]); v[0] = _mm512_mask_blend_epi64(0x33, _mm512_min_epi64(v[0], s), _mm512_max_epi64(v[0], s)); }
        { let s = _mm512_permutex_epi64::<0x4E>(v[1]); v[1] = _mm512_mask_blend_epi64(0x33, _mm512_min_epi64(v[1], s), _mm512_max_epi64(v[1], s)); }
        { let s = _mm512_shuffle_epi32::<_MM_PERM_BADC>(v[0]); v[0] = _mm512_mask_blend_epi64(0x55, _mm512_min_epi64(v[0], s), _mm512_max_epi64(v[0], s)); }
        { let s = _mm512_shuffle_epi32::<_MM_PERM_BADC>(v[1]); v[1] = _mm512_mask_blend_epi64(0x55, _mm512_min_epi64(v[1], s), _mm512_max_epi64(v[1], s)); }
    }
}

#[inline(never)]
fn vsort2(first: *mut ExtMove, n: usize) {
    const NR: usize = 2;
    unsafe {
        let hi = _mm512_set1_epi64(0xFFFF_FFFF_0000_0000u64 as i64);
        let pad = _mm512_set1_epi64(i64::MIN);
        let lane = _mm512_setr_epi64(0, 1, 2, 3, 4, 5, 6, 7);
        let top = _mm512_set1_epi64(0xFFFF_FFFF);
        let p = first as *mut i64;
        let mut v = [pad; NR];
        for r in 0..NR {
            let k = tail_mask(n as isize - (r * 8) as isize);
            let x = _mm512_maskz_loadu_epi64(k, p.wrapping_add(r * 8));
            let idx = _mm512_add_epi64(lane, _mm512_set1_epi64((r * 8) as i64));
            v[r] = _mm512_mask_mov_epi64(pad, k, _mm512_or_si512(_mm512_and_si512(x, hi), _mm512_sub_epi64(top, idx)));
        }
        net2(&mut v);
        let nr = (n + 7) / 8;
        let mut out = [_mm512_setzero_si512(); NR];
        for r in 0..nr {
            let k = tail_mask(n as isize - (r * 8) as isize);
            let idx = _mm512_sub_epi64(top, _mm512_and_si512(v[r], top));
            out[r] = _mm512_mask_i64gather_epi64::<8>(_mm512_setzero_si512(), k, idx, p as *const _);
        }
        for r in 0..nr {
            let k = tail_mask(n as isize - (r * 8) as isize);
            _mm512_mask_storeu_epi64(p.add(r * 8), k, out[r]);
        }
    }
}

#[inline]
pub fn sort_desc(a: &mut [ExtMove]) {
    let n = a.len();
    if n <= 4 {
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
    let p = a.as_mut_ptr();
    if n <= 16 {
        vsort2(p, n)
    } else if !unsafe { crate::vsort32::sort(p, n) } {
        crate::movepick::stable_sort_desc(a)
    }
}

#[inline]
pub fn first_max(a: &[ExtMove]) -> usize {
    let n = a.len();
    let p = a.as_ptr() as *const i64;
    unsafe {
        let tail = ((1u32 << (n & 7)) - 1) as __mmask8;
        let low = _mm512_set1_epi32(i32::MIN);
        let mut vmax = low;
        let mut i = 0;
        while i + 8 <= n {
            vmax = _mm512_max_epi32(vmax, _mm512_loadu_si512(p.add(i) as *const _));
            i += 8;
        }
        if tail != 0 {
            vmax = _mm512_max_epi32(vmax, _mm512_mask_loadu_epi64(low, tail, p.add(i)));
        }
        let best = _mm512_set1_epi32(_mm512_mask_reduce_max_epi32(0xAAAA, vmax));
        let mut i = 0;
        loop {
            let v = if i + 8 <= n { _mm512_loadu_si512(p.add(i) as *const _) } else { _mm512_mask_loadu_epi64(low, tail, p.add(i)) };
            let eq = _mm512_mask_cmpeq_epi32_mask(0xAAAA, v, best);
            if eq != 0 {
                return i + (eq.trailing_zeros() >> 1) as usize;
            }
            i += 8;
        }
    }
}

#[inline(always)]
pub fn rot1(a: &mut [ExtMove]) {
    let n = a.len();
    if n < 2 {
        return;
    }
    unsafe {
        let p = a.as_mut_ptr() as *mut i64;
        let last = *p.add(n - 1);
        let mut hi = n - 1;
        while hi >= 8 {
            _mm512_storeu_si512(p.add(hi - 7) as *mut _, _mm512_loadu_si512(p.add(hi - 8) as *const _));
            hi -= 8;
        }
        if hi > 0 {
            let m = ((1u32 << hi) - 1) as __mmask8;
            _mm512_mask_storeu_epi64(p.add(1), m, _mm512_maskz_loadu_epi64(m, p as *const _));
        }
        *p = last;
    }
}
