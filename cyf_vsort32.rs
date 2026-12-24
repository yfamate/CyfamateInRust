#![allow(unused_unsafe)]
use crate::movepick::{ExtMove, MP_SLOT};
use core::arch::x86_64::*;
use std::mem::MaybeUninit;

const _: () = assert!(MP_SLOT <= 1023);

#[inline(always)]
unsafe fn mm(a: __m256i, b: __m256i) -> (__m256i, __m256i) { (_mm256_max_epi32(a, b), _mm256_min_epi32(a, b)) }
#[inline(always)]
unsafe fn rev(v: __m256i) -> __m256i { _mm256_permute4x64_epi64::<0x4E>(_mm256_shuffle_epi32::<0x1B>(v)) }

#[inline(always)]
unsafe fn clean(v: __m256i) -> __m256i {
    let (a, b) = mm(v, _mm256_permute4x64_epi64::<0x4E>(v));
    let v = _mm256_blend_epi32::<0xF0>(a, b);
    let (a, b) = mm(v, _mm256_shuffle_epi32::<0x4E>(v));
    let v = _mm256_blend_epi32::<0xCC>(a, b);
    let (a, b) = mm(v, _mm256_shuffle_epi32::<0xB1>(v));
    _mm256_blend_epi32::<0xAA>(a, b)
}
#[inline(always)]
unsafe fn sort8(v: __m256i) -> __m256i {
    let (a, b) = mm(v, _mm256_shuffle_epi32::<0xB1>(v));
    let v = _mm256_blend_epi32::<0xAA>(a, b);
    let (a, b) = mm(v, _mm256_shuffle_epi32::<0x1B>(v));
    let v = _mm256_blend_epi32::<0xCC>(a, b);
    let (a, b) = mm(v, _mm256_shuffle_epi32::<0xB1>(v));
    let v = _mm256_blend_epi32::<0xAA>(a, b);
    let (a, b) = mm(v, rev(v));
    let v = _mm256_blend_epi32::<0xF0>(a, b);
    let (a, b) = mm(v, _mm256_shuffle_epi32::<0x4E>(v));
    let v = _mm256_blend_epi32::<0xCC>(a, b);
    let (a, b) = mm(v, _mm256_shuffle_epi32::<0xB1>(v));
    _mm256_blend_epi32::<0xAA>(a, b)
}
#[inline(always)]
unsafe fn merge2(v: &mut [__m256i; 8], i: usize) {
    let (h, l) = mm(v[i], rev(v[i + 1]));
    v[i] = clean(h);
    v[i + 1] = clean(l);
}
#[inline(always)]
unsafe fn merge4(v: &mut [__m256i; 8], i: usize) {
    let (h0, l0) = mm(v[i], rev(v[i + 3]));
    let (h1, l1) = mm(v[i + 1], rev(v[i + 2]));
    let (a, b) = mm(h0, h1);
    let (c, d) = mm(l0, l1);
    v[i] = clean(a);
    v[i + 1] = clean(b);
    v[i + 2] = clean(c);
    v[i + 3] = clean(d);
}
#[inline(always)]
unsafe fn merge8(v: &mut [__m256i; 8]) {
    let (h0, l0) = mm(v[0], rev(v[7]));
    let (h1, l1) = mm(v[1], rev(v[6]));
    let (h2, l2) = mm(v[2], rev(v[5]));
    let (h3, l3) = mm(v[3], rev(v[4]));
    let (a0, a2) = mm(h0, h2);
    let (a1, a3) = mm(h1, h3);
    let (b0, b2) = mm(l0, l2);
    let (b1, b3) = mm(l1, l3);
    let (x, y) = mm(a0, a1);
    v[0] = clean(x);
    v[1] = clean(y);
    let (x, y) = mm(a2, a3);
    v[2] = clean(x);
    v[3] = clean(y);
    let (x, y) = mm(b0, b1);
    v[4] = clean(x);
    v[5] = clean(y);
    let (x, y) = mm(b2, b3);
    v[6] = clean(x);
    v[7] = clean(y);
}
#[inline(always)]
unsafe fn columns(v: &mut [__m256i; 8]) {
    macro_rules! c { ($($a:literal $b:literal),*) => { $( (v[$a], v[$b]) = mm(v[$a], v[$b]); )* } }
    c!(0 2, 1 3, 4 6, 5 7, 0 4, 1 5, 2 6, 3 7, 0 1, 2 3, 4 5, 6 7, 2 4, 3 5, 1 4, 3 6, 1 2, 3 4, 5 6);
    let (a0, a1) = (_mm256_unpacklo_epi32(v[0], v[1]), _mm256_unpackhi_epi32(v[0], v[1]));
    let (a2, a3) = (_mm256_unpacklo_epi32(v[2], v[3]), _mm256_unpackhi_epi32(v[2], v[3]));
    let (a4, a5) = (_mm256_unpacklo_epi32(v[4], v[5]), _mm256_unpackhi_epi32(v[4], v[5]));
    let (a6, a7) = (_mm256_unpacklo_epi32(v[6], v[7]), _mm256_unpackhi_epi32(v[6], v[7]));
    let (b0, b1) = (_mm256_unpacklo_epi64(a0, a2), _mm256_unpackhi_epi64(a0, a2));
    let (b2, b3) = (_mm256_unpacklo_epi64(a1, a3), _mm256_unpackhi_epi64(a1, a3));
    let (b4, b5) = (_mm256_unpacklo_epi64(a4, a6), _mm256_unpackhi_epi64(a4, a6));
    let (b6, b7) = (_mm256_unpacklo_epi64(a5, a7), _mm256_unpackhi_epi64(a5, a7));
    v[0] = _mm256_permute2x128_si256::<0x20>(b0, b4);
    v[1] = _mm256_permute2x128_si256::<0x20>(b1, b5);
    v[2] = _mm256_permute2x128_si256::<0x20>(b2, b6);
    v[3] = _mm256_permute2x128_si256::<0x20>(b3, b7);
    v[4] = _mm256_permute2x128_si256::<0x31>(b0, b4);
    v[5] = _mm256_permute2x128_si256::<0x31>(b1, b5);
    v[6] = _mm256_permute2x128_si256::<0x31>(b2, b6);
    v[7] = _mm256_permute2x128_si256::<0x31>(b3, b7);
}

#[inline(always)]
unsafe fn block(k: *mut i32, nr: usize) {
    let q = k as *mut __m256i;
    let mut v = [_mm256_set1_epi32(i32::MIN); 8];
    if nr <= 2 {
        for r in 0..nr { v[r] = _mm256_load_si256(q.add(r)); }
        v[0] = sort8(v[0]);
        if nr == 2 {
            v[1] = sort8(v[1]);
            merge2(&mut v, 0);
        }
    } else if nr <= 4 {
        for r in 0..nr { v[r] = _mm256_load_si256(q.add(r)); }
        for r in 0..4 { v[r] = sort8(v[r]); }
        merge2(&mut v, 0);
        merge2(&mut v, 2);
        merge4(&mut v, 0);
    } else {
        for r in 0..nr { v[r] = _mm256_load_si256(q.add(r)); }
        columns(&mut v);
        merge2(&mut v, 0);
        merge2(&mut v, 2);
        merge2(&mut v, 4);
        merge2(&mut v, 6);
        merge4(&mut v, 0);
        merge4(&mut v, 4);
        merge8(&mut v);
    }
    for r in 0..nr { _mm256_store_si256(q.add(r), v[r]); }
}

#[inline(always)]
unsafe fn merge(a: *const i32, na: usize, b: *const i32, nb: usize, mut out: *mut i32) {
    let mut c = _mm256_load_si256(a as *const __m256i);
    let mut d = _mm256_load_si256(b as *const __m256i);
    let (mut ia, mut ib) = (8usize, 8usize);
    let mut m = (na + nb) / 8 - 1;
    loop {
        let (h, l) = mm(c, rev(d));
        _mm256_store_si256(out as *mut __m256i, clean(h));
        c = clean(l);
        out = out.add(8);
        m -= 1;
        if m == 0 {
            break;
        }
        let ka = *a.add(if ia < na { ia } else { na - 1 });
        let kb = *b.add(if ib < nb { ib } else { nb - 1 });
        let take_a = (ib == nb) | ((ia < na) & (ka > kb));
        d = _mm256_load_si256(if take_a { a.add(ia) } else { b.add(ib) } as *const __m256i);
        if take_a { ia += 8 } else { ib += 8 }
    }
    _mm256_store_si256(out as *mut __m256i, c);
}

#[repr(C, align(64))]
struct Buf<T>(MaybeUninit<[T; MP_SLOT + 24]>);
impl<T> Buf<T> {
    #[inline(always)]
    fn new() -> Buf<T> { Buf(MaybeUninit::uninit()) }
    #[inline(always)]
    fn p(&mut self) -> *mut T { self.0.as_mut_ptr() as *mut T }
}

#[inline(never)]
pub unsafe fn sort(p: *mut ExtMove, n: usize) -> bool {
    let (mut b0, mut b1, mut bm) = (Buf::<i32>::new(), Buf::<i32>::new(), Buf::<u64>::new());
    let (mut src, mut dst, mv) = (b0.p(), b1.p(), bm.p());
    let half = _mm256_set1_epi32(1 << 21);
    let mut idx = _mm256_setr_epi32(1023, 1022, 1021, 1020, 1019, 1018, 1017, 1016);
    let mut bad = _mm256_setzero_si256();
    let mut i = 0;
    while i + 8 <= n {
        let a = _mm256_loadu_si256(p.add(i) as *const __m256i);
        let b = _mm256_loadu_si256(p.add(i + 4) as *const __m256i);
        _mm256_store_si256(mv.add(i) as *mut __m256i, a);
        _mm256_store_si256(mv.add(i + 4) as *mut __m256i, b);
        let v = _mm256_permute4x64_epi64::<0xD8>(_mm256_castps_si256(_mm256_shuffle_ps::<0xDD>(_mm256_castsi256_ps(a), _mm256_castsi256_ps(b))));
        bad = _mm256_or_si256(bad, _mm256_add_epi32(v, half));
        _mm256_store_si256(src.add(i) as *mut __m256i, _mm256_or_si256(_mm256_slli_epi32::<10>(v), idx));
        idx = _mm256_sub_epi32(idx, _mm256_set1_epi32(8));
        i += 8;
    }
    let n8 = (n + 7) & !7;
    if i < n {
        _mm256_store_si256(src.add(i) as *mut __m256i, _mm256_set1_epi32(i32::MIN));
        let mut o = 0u32;
        while i < n {
            let e = *p.add(i);
            *mv.add(i) = *(p.add(i) as *const u64);
            o |= (e.value as u32).wrapping_add(1 << 21);
            *src.add(i) = (e.value << 10) | (1023 - i) as i32;
            i += 1;
        }
        bad = _mm256_or_si256(bad, _mm256_set1_epi32(o as i32));
    }
    if _mm256_testz_si256(bad, _mm256_set1_epi32(!((1 << 22) - 1))) == 0 {
        return false;
    }
    let mut j = 0;
    while j < n8 {
        block(src.add(j), (n8 - j).min(64) / 8);
        j += 64;
    }
    let mut w = 64;
    while w < n8 {
        let mut lo = 0;
        while lo < n8 {
            let na = w.min(n8 - lo);
            let nb = w.min(n8 - lo - na);
            if nb > 0 {
                merge(src.add(lo), na, src.add(lo + na), nb, dst.add(lo));
            } else {
                for k in 0..na / 8 { _mm256_store_si256((dst.add(lo) as *mut __m256i).add(k), _mm256_load_si256((src.add(lo) as *const __m256i).add(k))); }
            }
            lo += 2 * w;
        }
        std::mem::swap(&mut src, &mut dst);
        w *= 2;
    }
    let q = p as *mut u64;
    for i in 0..n {
        *q.add(i) = *mv.add(1023 - (*src.add(i) & 1023) as usize);
    }
    true
}

