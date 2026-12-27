#![allow(non_camel_case_types, clippy::missing_safety_doc, clippy::too_many_arguments)]

#[cfg(simd_native)]
pub use core::arch::x86_64::*;
#[cfg(not(simd_native))]
pub use emu::*;

#[cfg(simd_native)]
#[inline(always)]
pub unsafe fn _mm512_dpbusd_u7(src: __m512i, a: __m512i, b: __m512i) -> __m512i { _mm512_dpbusd_epi32(src, a, b) }

#[cfg(simd_native)]
#[inline(always)]
pub unsafe fn _mm512_compress_storeu_epi16(dst: *mut u16, n: &mut usize, k: __mmask32, a: __m512i) {
    _mm512_storeu_si512(dst.add(*n) as *mut _, _mm512_maskz_compress_epi16(k, a));
    *n += k.count_ones() as usize;
}

#[cfg(all(target_arch = "x86_64", any(simd_native, simd_x2)))]
pub mod pack {
    use core::arch::{asm, x86_64::*};
    macro_rules! p {
        ($($name:ident $T:ty, $r:ident, $op:literal;)*) => {$(
            #[inline(always)]
            pub fn $name(a: $T, b: $T) -> $T {
                let r: $T;
                unsafe { asm!(concat!($op, " {}, {}, {}"), lateout($r) r, in($r) a, in($r) b, options(pure, nomem, nostack, preserves_flags)) };
                r
            }
        )*};
    }
    p! {
        packus_epi16_256 __m256i, ymm_reg, "vpackuswb";
        packs_epi16_256 __m256i, ymm_reg, "vpacksswb";
        packs_epi32_256 __m256i, ymm_reg, "vpackssdw";
    }
    #[cfg(simd_native)]
    p! {
        _mm512_packus_epi16 __m512i, zmm_reg, "vpackuswb";
        _mm512_packs_epi16 __m512i, zmm_reg, "vpacksswb";
        _mm512_packs_epi32 __m512i, zmm_reg, "vpackssdw";
    }
}
#[cfg(simd_native)]
pub use pack::{_mm512_packs_epi16, _mm512_packs_epi32, _mm512_packus_epi16};

#[allow(dead_code, unused_unsafe)]
pub mod emu {
    use core::array::from_fn as af;
    use core::mem::transmute;

    pub type __mmask8 = u8;
    pub type __mmask16 = u16;
    pub type __mmask32 = u32;
    pub type __mmask64 = u64;
    pub type _MM_PERM_ENUM = i32;
    pub const _MM_HINT_T0: i32 = 3;
    pub const _MM_HINT_T1: i32 = 2;
    pub const _MM_HINT_T2: i32 = 1;
    pub const _MM_HINT_NTA: i32 = 0;
    pub const _MM_PERM_BADC: _MM_PERM_ENUM = 0x4E;

    #[derive(Clone, Copy)]
    #[repr(C, align(16))]
    pub struct __m128i(pub [u8; 16]);
    #[derive(Clone, Copy)]
    #[repr(C, align(32))]
    pub struct __m256i(pub [u8; 32]);
    #[derive(Clone, Copy)]
    #[repr(C, align(32))]
    pub struct __m256(pub [u8; 32]);
    #[derive(Clone, Copy)]
    #[repr(C, align(64))]
    pub struct __m512i(pub [u8; 64]);

    macro_rules! views {
        ($T:ident, $B:expr) => {
            #[allow(dead_code)]
            impl $T {
                #[inline(always)] pub fn i8s(self) -> [i8; $B] { unsafe { transmute(self) } }
                #[inline(always)] pub fn u8s(self) -> [u8; $B] { self.0 }
                #[inline(always)] pub fn i16s(self) -> [i16; $B / 2] { unsafe { transmute(self) } }
                #[inline(always)] pub fn u16s(self) -> [u16; $B / 2] { unsafe { transmute(self) } }
                #[inline(always)] pub fn i32s(self) -> [i32; $B / 4] { unsafe { transmute(self) } }
                #[inline(always)] pub fn u32s(self) -> [u32; $B / 4] { unsafe { transmute(self) } }
                #[inline(always)] pub fn i64s(self) -> [i64; $B / 8] { unsafe { transmute(self) } }
                #[inline(always)] pub fn u64s(self) -> [u64; $B / 8] { unsafe { transmute(self) } }
                #[inline(always)] pub fn of_i8(a: [i8; $B]) -> Self { unsafe { transmute(a) } }
                #[inline(always)] pub fn of_u8(a: [u8; $B]) -> Self { $T(a) }
                #[inline(always)] pub fn of_i16(a: [i16; $B / 2]) -> Self { unsafe { transmute(a) } }
                #[inline(always)] pub fn of_u16(a: [u16; $B / 2]) -> Self { unsafe { transmute(a) } }
                #[inline(always)] pub fn of_i32(a: [i32; $B / 4]) -> Self { unsafe { transmute(a) } }
                #[inline(always)] pub fn of_u32(a: [u32; $B / 4]) -> Self { unsafe { transmute(a) } }
                #[inline(always)] pub fn of_i64(a: [i64; $B / 8]) -> Self { unsafe { transmute(a) } }
                #[inline(always)] pub fn of_u64(a: [u64; $B / 8]) -> Self { unsafe { transmute(a) } }
            }
        };
    }
    views!(__m128i, 16);
    views!(__m256i, 32);
    views!(__m512i, 64);

    #[inline(always)]
    fn kb(k: u64, i: usize) -> bool { (k >> i) & 1 != 0 }
    #[inline(always)]
    fn kmask<const N: usize>(f: impl Fn(usize) -> bool) -> u64 {
        let mut r = 0u64;
        for i in 0..N {
            r |= (f(i) as u64) << i;
        }
        r
    }
    #[inline(always)]
    fn sat8(x: i32) -> i8 { x.clamp(-128, 127) as i8 }
    #[inline(always)]
    fn sat16(x: i32) -> i16 { x.clamp(-32768, 32767) as i16 }

    #[cfg(simd_x2)]
    use core::arch::x86_64 as A;
    #[cfg(simd_x2)]
    mod x2 {
        use core::arch::x86_64::*;
        use core::mem::transmute;
        pub type Z = super::__m512i;
        type Y = __m256i;
        #[inline(always)]
        pub fn sp(a: Z) -> [Y; 2] { unsafe { transmute(a) } }
        #[inline(always)]
        pub fn jn(a: [Y; 2]) -> Z { unsafe { transmute(a) } }
        #[inline(always)]
        pub fn m1(a: Z, f: impl Fn(Y) -> Y) -> Z {
            let x = sp(a);
            jn([f(x[0]), f(x[1])])
        }
        #[inline(always)]
        pub fn m2(a: Z, b: Z, f: impl Fn(Y, Y) -> Y) -> Z {
            let (x, y) = (sp(a), sp(b));
            jn([f(x[0], y[0]), f(x[1], y[1])])
        }
        #[inline(always)]
        fn q4(a: Z) -> [__m128i; 4] { unsafe { transmute(a) } }
        #[inline(always)]
        fn mb(x: Y, y: Y) -> u64 { unsafe { (_mm256_movemask_epi8(x) as u32 as u64) | ((_mm256_movemask_epi8(y) as u32 as u64) << 32) } }
        #[inline(always)]
        fn md(x: Y, y: Y) -> u16 {
            unsafe { (_mm256_movemask_ps(_mm256_castsi256_ps(x)) as u16) | ((_mm256_movemask_ps(_mm256_castsi256_ps(y)) as u16) << 8) }
        }
        #[inline(always)]
        fn mq(x: Y, y: Y) -> u8 {
            unsafe { (_mm256_movemask_pd(_mm256_castsi256_pd(x)) as u8) | ((_mm256_movemask_pd(_mm256_castsi256_pd(y)) as u8) << 4) }
        }
        #[inline(always)]
        fn z8(a: Z, b: Z) -> [Y; 2] { let (x, y) = (sp(a), sp(b)); unsafe { [_mm256_and_si256(x[0], y[0]), _mm256_and_si256(x[1], y[1])] } }

        #[inline(always)]
        pub fn cmpeq_epi8(a: Z, b: Z) -> u64 { let (x, y) = (sp(a), sp(b)); unsafe { mb(_mm256_cmpeq_epi8(x[0], y[0]), _mm256_cmpeq_epi8(x[1], y[1])) } }
        #[inline(always)]
        pub fn cmpneq_epi8(a: Z, b: Z) -> u64 { !cmpeq_epi8(a, b) }
        #[inline(always)]
        pub fn cmpeq_epi32(a: Z, b: Z) -> u16 { let (x, y) = (sp(a), sp(b)); unsafe { md(_mm256_cmpeq_epi32(x[0], y[0]), _mm256_cmpeq_epi32(x[1], y[1])) } }
        #[inline(always)]
        pub fn cmpge_epu32(a: Z, b: Z) -> u16 {
            let (x, y) = (sp(a), sp(b));
            unsafe { md(_mm256_cmpeq_epi32(_mm256_max_epu32(x[0], y[0]), x[0]), _mm256_cmpeq_epi32(_mm256_max_epu32(x[1], y[1]), x[1])) }
        }
        #[inline(always)]
        pub fn test_epi8(a: Z, b: Z) -> u64 {
            let (t, z) = (z8(a, b), unsafe { _mm256_setzero_si256() });
            !unsafe { mb(_mm256_cmpeq_epi8(t[0], z), _mm256_cmpeq_epi8(t[1], z)) }
        }
        #[inline(always)]
        pub fn test_epi32(a: Z, b: Z) -> u16 {
            let (t, z) = (z8(a, b), unsafe { _mm256_setzero_si256() });
            !unsafe { md(_mm256_cmpeq_epi32(t[0], z), _mm256_cmpeq_epi32(t[1], z)) }
        }
        #[inline(always)]
        pub fn test_epi64(a: Z, b: Z) -> u8 {
            let (t, z) = (z8(a, b), unsafe { _mm256_setzero_si256() });
            !unsafe { mq(_mm256_cmpeq_epi64(t[0], z), _mm256_cmpeq_epi64(t[1], z)) }
        }
        #[inline(always)]
        pub fn movm8(k: u32) -> Y {
            unsafe {
                let s = _mm256_shuffle_epi8(
                    _mm256_set1_epi32(k as i32),
                    _mm256_setr_epi8(0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 1, 1, 1, 1, 2, 2, 2, 2, 2, 2, 2, 2, 3, 3, 3, 3, 3, 3, 3, 3),
                );
                let b = _mm256_set1_epi64x(0x8040_2010_0804_0201u64 as i64);
                _mm256_cmpeq_epi8(_mm256_and_si256(s, b), b)
            }
        }
        #[inline(always)]
        pub fn movm32(k: u8) -> Y {
            unsafe {
                let b = _mm256_setr_epi32(1, 2, 4, 8, 16, 32, 64, 128);
                _mm256_cmpeq_epi32(_mm256_and_si256(_mm256_set1_epi32(k as i32), b), b)
            }
        }
        #[inline(always)]
        pub fn movm64(k: u8) -> Y {
            unsafe {
                let b = _mm256_setr_epi64x(1, 2, 4, 8);
                _mm256_cmpeq_epi64(_mm256_and_si256(_mm256_set1_epi64x(k as i64), b), b)
            }
        }
        #[inline(always)]
        pub fn bl8(s: Z, k: u64, a: Z) -> Z {
            let (x, y) = (sp(s), sp(a));
            unsafe { jn([_mm256_blendv_epi8(x[0], y[0], movm8(k as u32)), _mm256_blendv_epi8(x[1], y[1], movm8((k >> 32) as u32))]) }
        }
        #[inline(always)]
        pub fn bl32(s: Z, k: u16, a: Z) -> Z {
            let (x, y) = (sp(s), sp(a));
            unsafe { jn([_mm256_blendv_epi8(x[0], y[0], movm32(k as u8)), _mm256_blendv_epi8(x[1], y[1], movm32((k >> 8) as u8))]) }
        }
        #[inline(always)]
        pub fn bl64(s: Z, k: u8, a: Z) -> Z {
            let (x, y) = (sp(s), sp(a));
            unsafe { jn([_mm256_blendv_epi8(x[0], y[0], movm64(k & 15)), _mm256_blendv_epi8(x[1], y[1], movm64(k >> 4))]) }
        }

        #[inline(always)]
        pub fn max_epi64(a: Y, b: Y) -> Y { unsafe { _mm256_blendv_epi8(b, a, _mm256_cmpgt_epi64(a, b)) } }
        #[inline(always)]
        pub fn min_epi64(a: Y, b: Y) -> Y { unsafe { _mm256_blendv_epi8(a, b, _mm256_cmpgt_epi64(a, b)) } }
        #[inline(always)]
        pub fn dpbusd(s: Z, a: Z, b: Z) -> Z {
            let (s, a, b) = (sp(s), sp(a), sp(b));
            let f = |h: usize| unsafe {
                let ae = _mm256_and_si256(a[h], _mm256_set1_epi16(0xFF));
                let ao = _mm256_srli_epi16::<8>(a[h]);
                let be = _mm256_srai_epi16::<8>(_mm256_slli_epi16::<8>(b[h]));
                let bo = _mm256_srai_epi16::<8>(b[h]);
                _mm256_add_epi32(s[h], _mm256_add_epi32(_mm256_madd_epi16(ae, be), _mm256_madd_epi16(ao, bo)))
            };
            jn([f(0), f(1)])
        }
        #[inline(always)]
        pub fn dpbusd_u7(s: Z, a: Z, b: Z) -> Z {
            let (s, a, b) = (sp(s), sp(a), sp(b));
            let f = |h: usize| unsafe { _mm256_add_epi32(s[h], _mm256_madd_epi16(_mm256_maddubs_epi16(a[h], b[h]), _mm256_set1_epi16(1))) };
            jn([f(0), f(1)])
        }

        static CW: [[u8; 16]; 256] = {
            let mut t = [[0x80u8; 16]; 256];
            let mut m = 0;
            while m < 256 {
                let (mut n, mut i) = (0, 0);
                while i < 8 {
                    if (m >> i) & 1 != 0 {
                        t[m][2 * n] = 2 * i as u8;
                        t[m][2 * n + 1] = 2 * i as u8 + 1;
                        n += 1;
                    }
                    i += 1;
                }
                m += 1;
            }
            t
        };
        static CD: [[u8; 16]; 16] = {
            let mut t = [[0x80u8; 16]; 16];
            let mut m = 0;
            while m < 16 {
                let (mut n, mut i) = (0, 0);
                while i < 4 {
                    if (m >> i) & 1 != 0 {
                        let mut b = 0;
                        while b < 4 {
                            t[m][4 * n + b] = (4 * i + b) as u8;
                            b += 1;
                        }
                        n += 1;
                    }
                    i += 1;
                }
                m += 1;
            }
            t
        };
        #[inline(always)]
        pub fn compress_epi16(k: u32, a: Z) -> Z {
            let c = q4(a);
            let mut r = super::__m512i([0; 64]);
            let p = r.0.as_mut_ptr() as *mut i16;
            let mut n = 0usize;
            for j in 0..4 {
                let m = ((k >> (8 * j)) & 0xFF) as usize;
                unsafe { _mm_storeu_si128(p.add(n) as *mut __m128i, _mm_shuffle_epi8(c[j], _mm_loadu_si128(CW[m].as_ptr() as *const __m128i))) };
                n += m.count_ones() as usize;
            }
            r
        }
        #[inline(always)]
        pub unsafe fn compress_storeu_epi16(dst: *mut u16, n: &mut usize, k: u32, a: Z) {
            let c = q4(a);
            for j in 0..4 {
                let m = ((k >> (8 * j)) & 0xFF) as usize;
                _mm_storeu_si128(dst.add(*n) as *mut __m128i, _mm_shuffle_epi8(c[j], _mm_loadu_si128(CW[m].as_ptr() as *const __m128i)));
                *n += m.count_ones() as usize;
            }
        }
        #[inline(always)]
        pub fn cvtsepi32_epi16(a: Z) -> super::__m256i {
            let x = sp(a);
            unsafe { transmute(_mm256_permute4x64_epi64::<0xD8>(_mm256_packs_epi32(x[0], x[1]))) }
        }
        #[inline(always)]
        pub fn cvtsepi16_epi8(a: super::__m256i) -> super::__m128i {
            unsafe {
                let y: Y = transmute(a);
                transmute(_mm_packs_epi16(_mm256_castsi256_si128(y), _mm256_extracti128_si256::<1>(y)))
            }
        }
        #[inline(always)]
        pub fn compress_epi32(k: u16, a: Z) -> Z {
            let c = q4(a);
            let mut r = super::__m512i([0; 64]);
            let p = r.0.as_mut_ptr() as *mut i32;
            let mut n = 0usize;
            for j in 0..4 {
                let m = ((k >> (4 * j)) & 15) as usize;
                unsafe { _mm_storeu_si128(p.add(n) as *mut __m128i, _mm_shuffle_epi8(c[j], _mm_loadu_si128(CD[m].as_ptr() as *const __m128i))) };
                n += m.count_ones() as usize;
            }
            r
        }

        #[inline(always)]
        fn pb64(t: &[Y; 4], i: Y) -> Y {
            unsafe {
                let (s4, s5) = (_mm256_slli_epi16::<3>(i), _mm256_slli_epi16::<2>(i));
                let lo = _mm256_blendv_epi8(_mm256_shuffle_epi8(t[0], i), _mm256_shuffle_epi8(t[1], i), s4);
                let hi = _mm256_blendv_epi8(_mm256_shuffle_epi8(t[2], i), _mm256_shuffle_epi8(t[3], i), s4);
                _mm256_blendv_epi8(lo, hi, s5)
            }
        }
        #[inline(always)]
        fn bc(a: Z) -> [Y; 4] { let c = q4(a); unsafe { [0, 1, 2, 3].map(|j| _mm256_broadcastsi128_si256(c[j])) } }
        #[inline(always)]
        pub fn permutexvar_epi8(idx: Z, a: Z) -> Z {
            let t = bc(a);
            m1(idx, |x| pb64(&t, unsafe { _mm256_and_si256(x, _mm256_set1_epi8(63)) }))
        }
        #[inline(always)]
        pub fn permutex2var_epi8(a: Z, idx: Z, b: Z) -> Z {
            let (ta, tb) = (bc(a), bc(b));
            m1(idx, |x| unsafe {
                let i = _mm256_and_si256(x, _mm256_set1_epi8(127));
                _mm256_blendv_epi8(pb64(&ta, i), pb64(&tb, i), _mm256_slli_epi16::<1>(i))
            })
        }
        #[inline(always)]
        pub fn permutex2var_epi16(a: Z, idx: Z, b: Z) -> Z {
            let bi = m1(idx, |x| unsafe {
                let w = _mm256_and_si256(x, _mm256_set1_epi16(63));
                _mm256_add_epi16(_mm256_add_epi16(_mm256_slli_epi16::<1>(w), _mm256_slli_epi16::<9>(w)), _mm256_set1_epi16(0x100))
            });
            permutex2var_epi8(a, bi, b)
        }
        #[inline(always)]
        fn pd(t: &[Y; 2], i: Y) -> Y {
            unsafe {
                _mm256_castps_si256(_mm256_blendv_ps(
                    _mm256_castsi256_ps(_mm256_permutevar8x32_epi32(t[0], i)),
                    _mm256_castsi256_ps(_mm256_permutevar8x32_epi32(t[1], i)),
                    _mm256_castsi256_ps(_mm256_slli_epi32::<28>(i)),
                ))
            }
        }
        #[inline(always)]
        pub fn permutexvar_epi32(idx: Z, a: Z) -> Z {
            let t = sp(a);
            m1(idx, |i| pd(&t, i))
        }
        #[inline(always)]
        pub fn permutex2var_epi32(a: Z, idx: Z, b: Z) -> Z {
            let (ta, tb) = (sp(a), sp(b));
            m1(idx, |i| unsafe {
                _mm256_castps_si256(_mm256_blendv_ps(
                    _mm256_castsi256_ps(pd(&ta, i)),
                    _mm256_castsi256_ps(pd(&tb, i)),
                    _mm256_castsi256_ps(_mm256_slli_epi32::<27>(i)),
                ))
            })
        }
        #[inline(always)]
        fn q2d(idx: Z, m: i64) -> Z {
            m1(idx, |x| unsafe {
                let q = _mm256_and_si256(x, _mm256_set1_epi64x(m));
                _mm256_add_epi64(_mm256_or_si256(_mm256_slli_epi64::<1>(q), _mm256_slli_epi64::<33>(q)), _mm256_set1_epi64x(1 << 32))
            })
        }
        #[inline(always)]
        pub fn permutexvar_epi64(idx: Z, a: Z) -> Z { permutexvar_epi32(q2d(idx, 7), a) }
        #[inline(always)]
        pub fn permutex2var_epi64(a: Z, idx: Z, b: Z) -> Z { permutex2var_epi32(a, q2d(idx, 15), b) }
    }

    #[cfg(simd_x4)]
    mod x4 {
        use core::arch::aarch64::*;
        use core::mem::{transmute, transmute_copy};
        use super::{__m128i, __m256i, __m512i};
        type Z = __m512i;
        #[inline(always)]
        fn sp<T: Copy>(a: Z) -> [T; 4] { unsafe { transmute_copy(&a) } }
        #[inline(always)]
        fn jn<T: Copy>(a: [T; 4]) -> Z { unsafe { transmute_copy(&a) } }
        #[inline(always)]
        fn m1<T: Copy, U: Copy>(a: Z, f: impl Fn(T) -> U) -> Z {
            let x = sp::<T>(a);
            jn([f(x[0]), f(x[1]), f(x[2]), f(x[3])])
        }
        #[inline(always)]
        fn z4<T: Copy, U: Copy>(a: Z, b: Z, f: impl Fn(T, T) -> U) -> [U; 4] {
            let (x, y) = (sp::<T>(a), sp::<T>(b));
            [f(x[0], y[0]), f(x[1], y[1]), f(x[2], y[2]), f(x[3], y[3])]
        }
        #[inline(always)]
        fn m2<T: Copy, U: Copy>(a: Z, b: Z, f: impl Fn(T, T) -> U) -> Z { jn(z4(a, b, f)) }
        #[inline(always)]
        fn zero() -> Z { __m512i([0; 64]) }

        #[inline(always)]
        unsafe fn max64(a: int64x2_t, b: int64x2_t) -> int64x2_t { vbslq_s64(vcgtq_s64(a, b), a, b) }
        #[inline(always)]
        unsafe fn min64(a: int64x2_t, b: int64x2_t) -> int64x2_t { vbslq_s64(vcgtq_s64(a, b), b, a) }
        #[inline(always)]
        unsafe fn mulhi16(a: int16x8_t, b: int16x8_t) -> int16x8_t {
            vuzp2q_s16(vreinterpretq_s16_s32(vmull_s16(vget_low_s16(a), vget_low_s16(b))), vreinterpretq_s16_s32(vmull_high_s16(a, b)))
        }
        #[inline(always)]
        unsafe fn srlv64(a: uint64x2_t, b: uint64x2_t) -> uint64x2_t {
            vbicq_u64(vshlq_u64(a, vnegq_s64(vreinterpretq_s64_u64(b))), vcgeq_u64(b, vdupq_n_u64(64)))
        }
        macro_rules! l2 {
            ($($name:ident: $T:ty, $f:expr;)*) => {$(
                #[inline(always)]
                pub fn $name(a: Z, b: Z) -> Z { m2::<$T, _>(a, b, |p, q| unsafe { $f(p, q) }) }
            )*};
        }
        l2! {
            _mm512_add_epi16: int16x8_t, vaddq_s16;
            _mm512_add_epi32: int32x4_t, vaddq_s32;
            _mm512_add_epi64: int64x2_t, vaddq_s64;
            _mm512_sub_epi8: int8x16_t, vsubq_s8;
            _mm512_sub_epi16: int16x8_t, vsubq_s16;
            _mm512_sub_epi32: int32x4_t, vsubq_s32;
            _mm512_sub_epi64: int64x2_t, vsubq_s64;
            _mm512_and_si512: uint8x16_t, vandq_u8;
            _mm512_or_si512: uint8x16_t, vorrq_u8;
            _mm512_max_epi8: int8x16_t, vmaxq_s8;
            _mm512_max_epi16: int16x8_t, vmaxq_s16;
            _mm512_max_epi32: int32x4_t, vmaxq_s32;
            _mm512_max_epi64: int64x2_t, max64;
            _mm512_min_epi16: int16x8_t, vminq_s16;
            _mm512_min_epi64: int64x2_t, min64;
            _mm512_mulhi_epi16: int16x8_t, mulhi16;
            _mm512_mullo_epi32: int32x4_t, vmulq_s32;
            _mm512_srlv_epi64: uint64x2_t, srlv64;
        }

        const W8: [u8; 16] = [1, 2, 4, 8, 16, 32, 64, 128, 1, 2, 4, 8, 16, 32, 64, 128];
        #[inline(always)]
        fn bm8(x: [uint8x16_t; 4]) -> u64 {
            unsafe {
                let w = vld1q_u8(W8.as_ptr());
                let p = vpaddq_u8(vandq_u8(x[0], w), vandq_u8(x[1], w));
                let q = vpaddq_u8(vandq_u8(x[2], w), vandq_u8(x[3], w));
                let r = vpaddq_u8(p, q);
                vgetq_lane_u64::<0>(vreinterpretq_u64_u8(vpaddq_u8(r, r)))
            }
        }
        #[inline(always)]
        fn bm32(x: [uint32x4_t; 4]) -> u16 {
            unsafe {
                let h0 = vuzp1q_u16(vreinterpretq_u16_u32(x[0]), vreinterpretq_u16_u32(x[1]));
                let h1 = vuzp1q_u16(vreinterpretq_u16_u32(x[2]), vreinterpretq_u16_u32(x[3]));
                let b = vandq_u8(vuzp1q_u8(vreinterpretq_u8_u16(h0), vreinterpretq_u8_u16(h1)), vld1q_u8(W8.as_ptr()));
                vaddv_u8(vget_low_u8(b)) as u16 | (vaddv_u8(vget_high_u8(b)) as u16) << 8
            }
        }
        #[inline(always)]
        fn bm64(x: [uint64x2_t; 4]) -> u8 {
            unsafe {
                let s0 = vuzp1q_u32(vreinterpretq_u32_u64(x[0]), vreinterpretq_u32_u64(x[1]));
                let s1 = vuzp1q_u32(vreinterpretq_u32_u64(x[2]), vreinterpretq_u32_u64(x[3]));
                let h = vuzp1q_u16(vreinterpretq_u16_u32(s0), vreinterpretq_u16_u32(s1));
                vaddv_u8(vand_u8(vmovn_u16(h), vld1_u8(W8.as_ptr())))
            }
        }
        #[inline(always)]
        pub fn _mm512_cmpeq_epi8_mask(a: Z, b: Z) -> u64 { bm8(z4(a, b, |p: uint8x16_t, q| unsafe { vceqq_u8(p, q) })) }
        #[inline(always)]
        pub fn _mm512_cmpneq_epi8_mask(a: Z, b: Z) -> u64 { !_mm512_cmpeq_epi8_mask(a, b) }
        #[inline(always)]
        pub fn _mm512_cmpeq_epi32_mask(a: Z, b: Z) -> u16 { bm32(z4(a, b, |p: uint32x4_t, q| unsafe { vceqq_u32(p, q) })) }
        #[inline(always)]
        pub fn _mm512_cmpge_epu32_mask(a: Z, b: Z) -> u16 { bm32(z4(a, b, |p: uint32x4_t, q| unsafe { vcgeq_u32(p, q) })) }
        #[inline(always)]
        pub fn _mm512_test_epi8_mask(a: Z, b: Z) -> u64 { bm8(z4(a, b, |p: uint8x16_t, q| unsafe { vtstq_u8(p, q) })) }
        #[inline(always)]
        pub fn _mm512_test_epi32_mask(a: Z, b: Z) -> u16 { bm32(z4(a, b, |p: uint32x4_t, q| unsafe { vtstq_u32(p, q) })) }
        #[inline(always)]
        pub fn _mm512_test_epi64_mask(a: Z, b: Z) -> u8 { bm64(z4(a, b, |p: uint64x2_t, q| unsafe { vtstq_u64(p, q) })) }

        #[inline(always)]
        fn mv8(k: u64) -> [uint8x16_t; 4] {
            unsafe {
                let (v, w) = (vreinterpretq_u8_u64(vdupq_n_u64(k)), vld1q_u8(W8.as_ptr()));
                let f = |j: u8| vtstq_u8(vqtbl1q_u8(v, vcombine_u8(vdup_n_u8(2 * j), vdup_n_u8(2 * j + 1))), w);
                [f(0), f(1), f(2), f(3)]
            }
        }
        #[inline(always)]
        fn mv32(k: u16) -> [uint32x4_t; 4] {
            unsafe {
                let v = vdupq_n_u32(k as u32);
                let f = |j: u32| {
                    let w: [u32; 4] = [1 << (4 * j), 2 << (4 * j), 4 << (4 * j), 8 << (4 * j)];
                    vtstq_u32(v, vld1q_u32(w.as_ptr()))
                };
                [f(0), f(1), f(2), f(3)]
            }
        }
        #[inline(always)]
        fn mv64(k: u8) -> [uint64x2_t; 4] {
            unsafe {
                let v = vdupq_n_u64(k as u64);
                let f = |j: u64| {
                    let w: [u64; 2] = [1 << (2 * j), 2 << (2 * j)];
                    vtstq_u64(v, vld1q_u64(w.as_ptr()))
                };
                [f(0), f(1), f(2), f(3)]
            }
        }
        #[inline(always)]
        pub fn _mm512_mask_mov_epi8(src: Z, k: u64, a: Z) -> Z {
            let (m, s, x) = (mv8(k), sp::<uint8x16_t>(src), sp::<uint8x16_t>(a));
            jn(unsafe { [vbslq_u8(m[0], x[0], s[0]), vbslq_u8(m[1], x[1], s[1]), vbslq_u8(m[2], x[2], s[2]), vbslq_u8(m[3], x[3], s[3])] })
        }
        #[inline(always)]
        pub fn _mm512_mask_mov_epi32(src: Z, k: u16, a: Z) -> Z {
            let (m, s, x) = (mv32(k), sp::<uint32x4_t>(src), sp::<uint32x4_t>(a));
            jn(unsafe { [vbslq_u32(m[0], x[0], s[0]), vbslq_u32(m[1], x[1], s[1]), vbslq_u32(m[2], x[2], s[2]), vbslq_u32(m[3], x[3], s[3])] })
        }
        #[inline(always)]
        pub fn _mm512_mask_mov_epi64(src: Z, k: u8, a: Z) -> Z {
            let (m, s, x) = (mv64(k), sp::<uint64x2_t>(src), sp::<uint64x2_t>(a));
            jn(unsafe { [vbslq_u64(m[0], x[0], s[0]), vbslq_u64(m[1], x[1], s[1]), vbslq_u64(m[2], x[2], s[2]), vbslq_u64(m[3], x[3], s[3])] })
        }
        #[inline(always)]
        pub fn _mm512_movm_epi8(k: u64) -> Z { jn(mv8(k)) }

        #[inline(always)]
        unsafe fn pr16(a: uint8x16_t, b: int8x16_t) -> (int16x8_t, int16x8_t) {
            (
                vmulq_s16(vreinterpretq_s16_u16(vmovl_u8(vget_low_u8(a))), vmovl_s8(vget_low_s8(b))),
                vmulq_s16(vreinterpretq_s16_u16(vmovl_high_u8(a)), vmovl_high_s8(b)),
            )
        }
        #[inline(always)]
        pub fn _mm512_maddubs_epi16(a: Z, b: Z) -> Z {
            m2::<uint8x16_t, _>(a, b, |p, q| unsafe {
                let (lo, hi) = pr16(p, vreinterpretq_s8_u8(q));
                vqaddq_s16(vuzp1q_s16(lo, hi), vuzp2q_s16(lo, hi))
            })
        }
        #[cfg(target_feature = "i8mm")]
        #[inline(always)]
        unsafe fn dp4(s: int32x4_t, a: uint8x16_t, b: int8x16_t) -> int32x4_t {
            let mut r = s;
            core::arch::asm!("usdot {0:v}.4s, {1:v}.16b, {2:v}.16b", inout(vreg) r, in(vreg) a, in(vreg) b,
                             options(pure, nomem, nostack, preserves_flags));
            r
        }
        #[cfg(not(target_feature = "i8mm"))]
        #[inline(always)]
        unsafe fn dp4(s: int32x4_t, a: uint8x16_t, b: int8x16_t) -> int32x4_t {
            let (lo, hi) = pr16(a, b);
            vaddq_s32(s, vpaddq_s32(vpaddlq_s16(lo), vpaddlq_s16(hi)))
        }
        #[inline(always)]
        pub fn _mm512_dpbusd_epi32(src: Z, a: Z, b: Z) -> Z {
            let (s, x, y) = (sp::<int32x4_t>(src), sp::<uint8x16_t>(a), sp::<int8x16_t>(b));
            jn(unsafe { [dp4(s[0], x[0], y[0]), dp4(s[1], x[1], y[1]), dp4(s[2], x[2], y[2]), dp4(s[3], x[3], y[3])] })
        }
        #[cfg(not(all(target_feature = "dotprod", not(target_feature = "i8mm"))))]
        #[inline(always)]
        pub fn _mm512_dpbusd_u7(src: Z, a: Z, b: Z) -> Z { _mm512_dpbusd_epi32(src, a, b) }
        #[cfg(all(target_feature = "dotprod", not(target_feature = "i8mm")))]
        #[inline(always)]
        pub fn _mm512_dpbusd_u7(src: Z, a: Z, b: Z) -> Z {
            let (mut s, x, y) = (sp::<int32x4_t>(src), sp::<uint8x16_t>(a), sp::<int8x16_t>(b));
            for i in 0..4 {
                unsafe {
                    core::arch::asm!("sdot {0:v}.4s, {1:v}.16b, {2:v}.16b", inout(vreg) s[i], in(vreg) x[i], in(vreg) y[i],
                                     options(pure, nomem, nostack, preserves_flags));
                }
            }
            jn(s)
        }

        static CW: [[u8; 16]; 256] = {
            let mut t = [[0x80u8; 16]; 256];
            let mut m = 0;
            while m < 256 {
                let (mut n, mut i) = (0, 0);
                while i < 8 {
                    if (m >> i) & 1 != 0 {
                        t[m][2 * n] = 2 * i as u8;
                        t[m][2 * n + 1] = 2 * i as u8 + 1;
                        n += 1;
                    }
                    i += 1;
                }
                m += 1;
            }
            t
        };
        static CD: [[u8; 16]; 16] = {
            let mut t = [[0x80u8; 16]; 16];
            let mut m = 0;
            while m < 16 {
                let (mut n, mut i) = (0, 0);
                while i < 4 {
                    if (m >> i) & 1 != 0 {
                        let mut b = 0;
                        while b < 4 {
                            t[m][4 * n + b] = (4 * i + b) as u8;
                            b += 1;
                        }
                        n += 1;
                    }
                    i += 1;
                }
                m += 1;
            }
            t
        };
        #[inline(always)]
        pub fn _mm512_madd_epi16(a: Z, b: Z) -> Z {
            m2::<int16x8_t, _>(a, b, |p, q| unsafe {
                let lo = vmull_s16(vget_low_s16(p), vget_low_s16(q));
                let hi = vmull_high_s16(p, q);
                vpaddq_s32(lo, hi)
            })
        }
        #[inline(always)]
        pub unsafe fn _mm512_compress_storeu_epi16(dst: *mut u16, n: &mut usize, k: u32, a: Z) {
            let c = sp::<uint8x16_t>(a);
            for j in 0..4 {
                let m = ((k >> (8 * j)) & 0xFF) as usize;
                vst1q_u8(dst.add(*n) as *mut u8, vqtbl1q_u8(c[j], vld1q_u8(CW[m].as_ptr())));
                *n += m.count_ones() as usize;
            }
        }
        #[inline(always)]
        pub fn _mm512_maskz_compress_epi16(k: u32, a: Z) -> Z {
            let c = sp::<uint8x16_t>(a);
            let mut r = zero();
            let p = r.0.as_mut_ptr();
            let mut n = 0usize;
            for j in 0..4 {
                let m = ((k >> (8 * j)) & 0xFF) as usize;
                unsafe { vst1q_u8(p.add(2 * n), vqtbl1q_u8(c[j], vld1q_u8(CW[m].as_ptr()))) };
                n += m.count_ones() as usize;
            }
            r
        }
        #[inline(always)]
        pub fn _mm512_maskz_compress_epi32(k: u16, a: Z) -> Z {
            let c = sp::<uint8x16_t>(a);
            let mut r = zero();
            let p = r.0.as_mut_ptr();
            let mut n = 0usize;
            for j in 0..4 {
                let m = ((k >> (4 * j)) & 15) as usize;
                unsafe { vst1q_u8(p.add(4 * n), vqtbl1q_u8(c[j], vld1q_u8(CD[m].as_ptr()))) };
                n += m.count_ones() as usize;
            }
            r
        }

        #[inline(always)]
        pub fn _mm512_cvtepi16_epi32(a: __m256i) -> Z {
            let x: [int16x8_t; 2] = unsafe { transmute(a) };
            jn(unsafe { [vmovl_s16(vget_low_s16(x[0])), vmovl_high_s16(x[0]), vmovl_s16(vget_low_s16(x[1])), vmovl_high_s16(x[1])] })
        }
        #[inline(always)]
        pub fn _mm512_cvtepi8_epi16(a: __m256i) -> Z {
            let x: [int8x16_t; 2] = unsafe { transmute(a) };
            jn(unsafe { [vmovl_s8(vget_low_s8(x[0])), vmovl_high_s8(x[0]), vmovl_s8(vget_low_s8(x[1])), vmovl_high_s8(x[1])] })
        }
        #[inline(always)]
        pub fn _mm512_cvtepu8_epi16(a: __m256i) -> Z {
            let x: [uint8x16_t; 2] = unsafe { transmute(a) };
            jn(unsafe { [vmovl_u8(vget_low_u8(x[0])), vmovl_high_u8(x[0]), vmovl_u8(vget_low_u8(x[1])), vmovl_high_u8(x[1])] })
        }
        #[inline(always)]
        pub fn _mm512_cvtepu8_epi32(a: __m128i) -> Z {
            let x: uint8x16_t = unsafe { transmute(a) };
            unsafe {
                let (l, h) = (vmovl_u8(vget_low_u8(x)), vmovl_high_u8(x));
                jn([vmovl_u16(vget_low_u16(l)), vmovl_high_u16(l), vmovl_u16(vget_low_u16(h)), vmovl_high_u16(h)])
            }
        }
        #[inline(always)]
        pub fn _mm512_cvtepu32_epi64(a: __m256i) -> Z {
            let x: [uint32x4_t; 2] = unsafe { transmute(a) };
            jn(unsafe { [vmovl_u32(vget_low_u32(x[0])), vmovl_high_u32(x[0]), vmovl_u32(vget_low_u32(x[1])), vmovl_high_u32(x[1])] })
        }
        #[inline(always)]
        pub fn _mm512_packs_epi16(a: Z, b: Z) -> Z { m2::<int16x8_t, _>(a, b, |p, q| unsafe { vcombine_s8(vqmovn_s16(p), vqmovn_s16(q)) }) }
        #[inline(always)]
        pub fn _mm512_packus_epi16(a: Z, b: Z) -> Z { m2::<int16x8_t, _>(a, b, |p, q| unsafe { vcombine_u8(vqmovun_s16(p), vqmovun_s16(q)) }) }
        #[inline(always)]
        pub fn _mm512_packs_epi32(a: Z, b: Z) -> Z { m2::<int32x4_t, _>(a, b, |p, q| unsafe { vcombine_s16(vqmovn_s32(p), vqmovn_s32(q)) }) }

        #[inline(always)]
        pub fn _mm512_slli_epi16<const IMM8: u32>(a: Z) -> Z {
            if IMM8 > 15 { return zero(); }
            m1::<uint16x8_t, _>(a, |p| unsafe { vshlq_u16(p, vdupq_n_s16(IMM8 as i16)) })
        }
        #[inline(always)]
        pub fn _mm512_slli_epi32<const IMM8: u32>(a: Z) -> Z {
            if IMM8 > 31 { return zero(); }
            m1::<uint32x4_t, _>(a, |p| unsafe { vshlq_u32(p, vdupq_n_s32(IMM8 as i32)) })
        }
        #[inline(always)]
        pub fn _mm512_srli_epi32<const IMM8: u32>(a: Z) -> Z {
            if IMM8 > 31 { return zero(); }
            m1::<uint32x4_t, _>(a, |p| unsafe { vshlq_u32(p, vdupq_n_s32(-(IMM8 as i32))) })
        }
        #[inline(always)]
        pub fn _mm512_srai_epi16<const IMM8: u32>(a: Z) -> Z {
            m1::<int16x8_t, _>(a, |p| unsafe { vshlq_s16(p, vdupq_n_s16(-(IMM8.min(15) as i16))) })
        }
        #[inline(always)]
        pub fn _mm512_srai_epi32<const IMM8: u32>(a: Z) -> Z {
            m1::<int32x4_t, _>(a, |p| unsafe { vshlq_s32(p, vdupq_n_s32(-(IMM8.min(31) as i32))) })
        }

        #[inline(always)]
        fn tb(a: Z) -> uint8x16x4_t { unsafe { transmute(a) } }
        #[inline(always)]
        pub fn _mm512_permutexvar_epi8(idx: Z, a: Z) -> Z {
            let t = tb(a);
            m1::<uint8x16_t, _>(idx, |i| unsafe { vqtbl4q_u8(t, vandq_u8(i, vdupq_n_u8(63))) })
        }
        #[inline(always)]
        pub fn _mm512_permutex2var_epi8(a: Z, idx: Z, b: Z) -> Z {
            let (ta, tq) = (tb(a), tb(b));
            m1::<uint8x16_t, _>(idx, |x| unsafe {
                let i = vandq_u8(x, vdupq_n_u8(127));
                vqtbx4q_u8(vqtbl4q_u8(ta, i), tq, vsubq_u8(i, vdupq_n_u8(64)))
            })
        }
        #[inline(always)]
        pub fn _mm512_permutex2var_epi16(a: Z, idx: Z, b: Z) -> Z {
            let bi = m1::<uint16x8_t, _>(idx, |x| unsafe {
                let w = vandq_u16(x, vdupq_n_u16(63));
                vaddq_u16(vaddq_u16(vshlq_n_u16::<1>(w), vshlq_n_u16::<9>(w)), vdupq_n_u16(0x100))
            });
            _mm512_permutex2var_epi8(a, bi, b)
        }
        #[inline(always)]
        fn d2b(x: uint32x4_t, m: u32) -> uint32x4_t {
            unsafe { vmlaq_u32(vdupq_n_u32(0x0302_0100), vandq_u32(x, vdupq_n_u32(m)), vdupq_n_u32(0x0404_0404)) }
        }
        #[inline(always)]
        pub fn _mm512_permutexvar_epi32(idx: Z, a: Z) -> Z { _mm512_permutexvar_epi8(m1::<uint32x4_t, _>(idx, |x| d2b(x, 15)), a) }
        #[inline(always)]
        pub fn _mm512_permutex2var_epi32(a: Z, idx: Z, b: Z) -> Z { _mm512_permutex2var_epi8(a, m1::<uint32x4_t, _>(idx, |x| d2b(x, 31)), b) }
        #[inline(always)]
        fn q2b(idx: Z, m: u64) -> Z {
            m1::<uint64x2_t, _>(idx, |x| unsafe {
                let q8 = vreinterpretq_u8_u64(vshlq_n_u64::<3>(vandq_u64(x, vdupq_n_u64(m))));
                let r: [u8; 16] = [0, 0, 0, 0, 0, 0, 0, 0, 8, 8, 8, 8, 8, 8, 8, 8];
                let o: [u8; 16] = [0, 1, 2, 3, 4, 5, 6, 7, 0, 1, 2, 3, 4, 5, 6, 7];
                vaddq_u8(vqtbl1q_u8(q8, vld1q_u8(r.as_ptr())), vld1q_u8(o.as_ptr()))
            })
        }
        #[inline(always)]
        pub fn _mm512_permutexvar_epi64(idx: Z, a: Z) -> Z { _mm512_permutexvar_epi8(q2b(idx, 7), a) }
        #[inline(always)]
        pub fn _mm512_permutex2var_epi64(a: Z, idx: Z, b: Z) -> Z { _mm512_permutex2var_epi8(a, q2b(idx, 15), b) }
    }

    #[cfg(simd_w4)]
    mod w4 {
        use core::arch::wasm32::*;
        use core::mem::{transmute, transmute_copy};
        use super::{__m128i, __m256i, __m512i};
        type Z = __m512i;
        #[inline(always)]
        fn sp<T: Copy>(a: Z) -> [T; 4] { unsafe { transmute_copy(&a) } }
        #[inline(always)]
        fn jn<T: Copy>(a: [T; 4]) -> Z { unsafe { transmute_copy(&a) } }
        #[inline(always)]
        fn m1(a: Z, f: impl Fn(v128) -> v128) -> Z {
            let x = sp::<v128>(a);
            jn([f(x[0]), f(x[1]), f(x[2]), f(x[3])])
        }
        #[inline(always)]
        fn z4<U: Copy>(a: Z, b: Z, f: impl Fn(v128, v128) -> U) -> [U; 4] {
            let (x, y) = (sp::<v128>(a), sp::<v128>(b));
            [f(x[0], y[0]), f(x[1], y[1]), f(x[2], y[2]), f(x[3], y[3])]
        }
        #[inline(always)]
        fn m2(a: Z, b: Z, f: impl Fn(v128, v128) -> v128) -> Z { jn(z4(a, b, f)) }
        #[inline(always)]
        fn zero() -> Z { __m512i([0; 64]) }

        #[inline(always)]
        fn max64(a: v128, b: v128) -> v128 { v128_bitselect(a, b, i64x2_gt(a, b)) }
        #[inline(always)]
        fn min64(a: v128, b: v128) -> v128 { v128_bitselect(b, a, i64x2_gt(a, b)) }
        #[inline(always)]
        fn mulhi16(a: v128, b: v128) -> v128 {
            let lo = i32x4_extmul_low_i16x8(a, b);
            let hi = i32x4_extmul_high_i16x8(a, b);
            i16x8_shuffle::<1, 3, 5, 7, 9, 11, 13, 15>(lo, hi)
        }
        #[inline(always)]
        fn srlv64(a: v128, b: v128) -> v128 {
            let s0 = u64x2_extract_lane::<0>(b);
            let s1 = u64x2_extract_lane::<1>(b);
            let v0 = if s0 >= 64 { 0 } else { u64x2_extract_lane::<0>(a) >> s0 };
            let v1 = if s1 >= 64 { 0 } else { u64x2_extract_lane::<1>(a) >> s1 };
            u64x2(v0, v1)
        }
        #[inline(always)]
        fn sel(m: v128, x: v128, s: v128) -> v128 {
            #[cfg(simd_w4_rel)]
            { return i8x16_relaxed_laneselect(x, s, m); }
            #[cfg(not(simd_w4_rel))]
            { v128_bitselect(x, s, m) }
        }

        macro_rules! l2 {
            ($($name:ident: $f:expr;)*) => {$(
                #[inline(always)]
                pub fn $name(a: Z, b: Z) -> Z { m2(a, b, |p, q| $f(p, q)) }
            )*};
        }
        l2! {
            _mm512_add_epi16: i16x8_add;
            _mm512_add_epi32: i32x4_add;
            _mm512_add_epi64: i64x2_add;
            _mm512_sub_epi8: i8x16_sub;
            _mm512_sub_epi16: i16x8_sub;
            _mm512_sub_epi32: i32x4_sub;
            _mm512_sub_epi64: i64x2_sub;
            _mm512_and_si512: v128_and;
            _mm512_or_si512: v128_or;
            _mm512_max_epi8: i8x16_max;
            _mm512_max_epi16: i16x8_max;
            _mm512_max_epi32: i32x4_max;
            _mm512_max_epi64: max64;
            _mm512_min_epi16: i16x8_min;
            _mm512_min_epi64: min64;
            _mm512_mulhi_epi16: mulhi16;
            _mm512_mullo_epi32: i32x4_mul;
            _mm512_srlv_epi64: srlv64;
        }

        #[inline(always)]
        fn bm8(x: [v128; 4]) -> u64 {
            (u8x16_bitmask(x[0]) as u64)
                | ((u8x16_bitmask(x[1]) as u64) << 16)
                | ((u8x16_bitmask(x[2]) as u64) << 32)
                | ((u8x16_bitmask(x[3]) as u64) << 48)
        }
        #[inline(always)]
        fn bm32(x: [v128; 4]) -> u16 {
            (i32x4_bitmask(x[0]) as u16)
                | ((i32x4_bitmask(x[1]) as u16) << 4)
                | ((i32x4_bitmask(x[2]) as u16) << 8)
                | ((i32x4_bitmask(x[3]) as u16) << 12)
        }
        #[inline(always)]
        fn bm64(x: [v128; 4]) -> u8 {
            (i64x2_bitmask(x[0]) as u8)
                | ((i64x2_bitmask(x[1]) as u8) << 2)
                | ((i64x2_bitmask(x[2]) as u8) << 4)
                | ((i64x2_bitmask(x[3]) as u8) << 6)
        }
        #[inline(always)]
        pub fn _mm512_cmpeq_epi8_mask(a: Z, b: Z) -> u64 { bm8(z4(a, b, |p, q| i8x16_eq(p, q))) }
        #[inline(always)]
        pub fn _mm512_cmpneq_epi8_mask(a: Z, b: Z) -> u64 { !_mm512_cmpeq_epi8_mask(a, b) }
        #[inline(always)]
        pub fn _mm512_cmpeq_epi32_mask(a: Z, b: Z) -> u16 { bm32(z4(a, b, |p, q| i32x4_eq(p, q))) }
        #[inline(always)]
        pub fn _mm512_cmpge_epu32_mask(a: Z, b: Z) -> u16 { bm32(z4(a, b, |p, q| u32x4_ge(p, q))) }
        #[inline(always)]
        pub fn _mm512_test_epi8_mask(a: Z, b: Z) -> u64 {
            let z = i32x4_splat(0);
            bm8(z4(a, b, |p, q| v128_not(i8x16_eq(v128_and(p, q), z))))
        }
        #[inline(always)]
        pub fn _mm512_test_epi32_mask(a: Z, b: Z) -> u16 {
            let z = i32x4_splat(0);
            bm32(z4(a, b, |p, q| v128_not(i32x4_eq(v128_and(p, q), z))))
        }
        #[inline(always)]
        pub fn _mm512_test_epi64_mask(a: Z, b: Z) -> u8 {
            let z = i64x2_splat(0);
            bm64(z4(a, b, |p, q| v128_not(i64x2_eq(v128_and(p, q), z))))
        }

        const W8: v128 = u8x16(1, 2, 4, 8, 16, 32, 64, 128, 1, 2, 4, 8, 16, 32, 64, 128);
        #[inline(always)]
        fn mv8(k: u64) -> [v128; 4] {
            let v = u64x2_splat(k);
            let z = u8x16_splat(0);
            let f = |lo: u8, hi: u8| {
                let idx = u8x16(lo, lo, lo, lo, lo, lo, lo, lo, hi, hi, hi, hi, hi, hi, hi, hi);
                v128_not(u8x16_eq(v128_and(u8x16_swizzle(v, idx), W8), z))
            };
            [f(0, 1), f(2, 3), f(4, 5), f(6, 7)]
        }
        #[inline(always)]
        fn mv32(k: u16) -> [v128; 4] {
            let v = u32x4_splat(k as u32);
            let z = u32x4_splat(0);
            let f = |j: u32| {
                let w = u32x4(1 << (4 * j), 2 << (4 * j), 4 << (4 * j), 8 << (4 * j));
                v128_not(u32x4_eq(v128_and(v, w), z))
            };
            [f(0), f(1), f(2), f(3)]
        }
        #[inline(always)]
        fn mv64(k: u8) -> [v128; 4] {
            let v = u64x2_splat(k as u64);
            let z = u64x2_splat(0);
            let f = |j: u64| {
                let w = u64x2(1 << (2 * j), 2 << (2 * j));
                v128_not(i64x2_eq(v128_and(v, w), z))
            };
            [f(0), f(1), f(2), f(3)]
        }
        #[inline(always)]
        pub fn _mm512_mask_mov_epi8(src: Z, k: u64, a: Z) -> Z {
            let (m, s, x) = (mv8(k), sp::<v128>(src), sp::<v128>(a));
            jn([sel(m[0], x[0], s[0]), sel(m[1], x[1], s[1]), sel(m[2], x[2], s[2]), sel(m[3], x[3], s[3])])
        }
        #[inline(always)]
        pub fn _mm512_mask_mov_epi32(src: Z, k: u16, a: Z) -> Z {
            let (m, s, x) = (mv32(k), sp::<v128>(src), sp::<v128>(a));
            jn([sel(m[0], x[0], s[0]), sel(m[1], x[1], s[1]), sel(m[2], x[2], s[2]), sel(m[3], x[3], s[3])])
        }
        #[inline(always)]
        pub fn _mm512_mask_mov_epi64(src: Z, k: u8, a: Z) -> Z {
            let (m, s, x) = (mv64(k), sp::<v128>(src), sp::<v128>(a));
            jn([sel(m[0], x[0], s[0]), sel(m[1], x[1], s[1]), sel(m[2], x[2], s[2]), sel(m[3], x[3], s[3])])
        }
        #[inline(always)]
        pub fn _mm512_movm_epi8(k: u64) -> Z { jn(mv8(k)) }

        #[inline(always)]
        fn pr16(a: v128, b: v128) -> (v128, v128) {
            (
                i16x8_mul(i16x8_extend_low_u8x16(a), i16x8_extend_low_i8x16(b)),
                i16x8_mul(i16x8_extend_high_u8x16(a), i16x8_extend_high_i8x16(b)),
            )
        }
        #[inline(always)]
        pub fn _mm512_maddubs_epi16(a: Z, b: Z) -> Z {
            m2(a, b, |p, q| {
                let (lo, hi) = pr16(p, q);
                let ev = i16x8_shuffle::<0, 2, 4, 6, 8, 10, 12, 14>(lo, hi);
                let od = i16x8_shuffle::<1, 3, 5, 7, 9, 11, 13, 15>(lo, hi);
                i16x8_add_sat(ev, od)
            })
        }
        #[inline(always)]
        fn dp4_exact(s: v128, a: v128, b: v128) -> v128 {
            let (lo, hi) = pr16(a, b);
            let p0 = i32x4_extadd_pairwise_i16x8(lo);
            let p1 = i32x4_extadd_pairwise_i16x8(hi);
            let ev = i32x4_shuffle::<0, 2, 4, 6>(p0, p1);
            let od = i32x4_shuffle::<1, 3, 5, 7>(p0, p1);
            i32x4_add(s, i32x4_add(ev, od))
        }
        #[inline(always)]
        pub fn _mm512_dpbusd_epi32(src: Z, a: Z, b: Z) -> Z {
            let (s, x, y) = (sp::<v128>(src), sp::<v128>(a), sp::<v128>(b));
            jn([dp4_exact(s[0], x[0], y[0]), dp4_exact(s[1], x[1], y[1]), dp4_exact(s[2], x[2], y[2]), dp4_exact(s[3], x[3], y[3])])
        }
        #[cfg(simd_w4_rel)]
        #[inline(always)]
        pub fn _mm512_dpbusd_u7(src: Z, a: Z, b: Z) -> Z {
            let (s, x, y) = (sp::<v128>(src), sp::<v128>(a), sp::<v128>(b));
            jn([
                i32x4_relaxed_dot_i8x16_i7x16_add(y[0], x[0], s[0]),
                i32x4_relaxed_dot_i8x16_i7x16_add(y[1], x[1], s[1]),
                i32x4_relaxed_dot_i8x16_i7x16_add(y[2], x[2], s[2]),
                i32x4_relaxed_dot_i8x16_i7x16_add(y[3], x[3], s[3]),
            ])
        }
        #[cfg(not(simd_w4_rel))]
        #[inline(always)]
        pub fn _mm512_dpbusd_u7(src: Z, a: Z, b: Z) -> Z { _mm512_dpbusd_epi32(src, a, b) }

        #[inline(always)]
        pub fn _mm512_madd_epi16(a: Z, b: Z) -> Z { m2(a, b, |p, q| i32x4_dot_i16x8(p, q)) }

        static CW: [[u8; 16]; 256] = {
            let mut t = [[0x80u8; 16]; 256];
            let mut m = 0;
            while m < 256 {
                let (mut n, mut i) = (0, 0);
                while i < 8 {
                    if (m >> i) & 1 != 0 {
                        t[m][2 * n] = 2 * i as u8;
                        t[m][2 * n + 1] = 2 * i as u8 + 1;
                        n += 1;
                    }
                    i += 1;
                }
                m += 1;
            }
            t
        };
        static CD: [[u8; 16]; 16] = {
            let mut t = [[0x80u8; 16]; 16];
            let mut m = 0;
            while m < 16 {
                let (mut n, mut i) = (0, 0);
                while i < 4 {
                    if (m >> i) & 1 != 0 {
                        let mut b = 0;
                        while b < 4 {
                            t[m][4 * n + b] = (4 * i + b) as u8;
                            b += 1;
                        }
                        n += 1;
                    }
                    i += 1;
                }
                m += 1;
            }
            t
        };
        #[inline(always)]
        pub unsafe fn _mm512_compress_storeu_epi16(dst: *mut u16, n: &mut usize, k: u32, a: Z) {
            let c = sp::<v128>(a);
            for j in 0..4 {
                let m = ((k >> (8 * j)) & 0xFF) as usize;
                let idx = v128_load(CW[m].as_ptr() as *const v128);
                v128_store(dst.add(*n) as *mut v128, u8x16_swizzle(c[j], idx));
                *n += m.count_ones() as usize;
            }
        }
        #[inline(always)]
        pub fn _mm512_maskz_compress_epi16(k: u32, a: Z) -> Z {
            let c = sp::<v128>(a);
            let mut r = zero();
            let p = r.0.as_mut_ptr();
            let mut n = 0usize;
            for j in 0..4 {
                let m = ((k >> (8 * j)) & 0xFF) as usize;
                unsafe {
                    let idx = v128_load(CW[m].as_ptr() as *const v128);
                    v128_store(p.add(2 * n) as *mut v128, u8x16_swizzle(c[j], idx));
                }
                n += m.count_ones() as usize;
            }
            r
        }
        #[inline(always)]
        pub fn _mm512_maskz_compress_epi32(k: u16, a: Z) -> Z {
            let c = sp::<v128>(a);
            let mut r = zero();
            let p = r.0.as_mut_ptr();
            let mut n = 0usize;
            for j in 0..4 {
                let m = ((k >> (4 * j)) & 15) as usize;
                unsafe {
                    let idx = v128_load(CD[m].as_ptr() as *const v128);
                    v128_store(p.add(4 * n) as *mut v128, u8x16_swizzle(c[j], idx));
                }
                n += m.count_ones() as usize;
            }
            r
        }

        #[inline(always)]
        pub fn _mm512_cvtepi16_epi32(a: __m256i) -> Z {
            let x: [v128; 2] = unsafe { transmute(a) };
            jn([i32x4_extend_low_i16x8(x[0]), i32x4_extend_high_i16x8(x[0]), i32x4_extend_low_i16x8(x[1]), i32x4_extend_high_i16x8(x[1])])
        }
        #[inline(always)]
        pub fn _mm512_cvtepi8_epi16(a: __m256i) -> Z {
            let x: [v128; 2] = unsafe { transmute(a) };
            jn([i16x8_extend_low_i8x16(x[0]), i16x8_extend_high_i8x16(x[0]), i16x8_extend_low_i8x16(x[1]), i16x8_extend_high_i8x16(x[1])])
        }
        #[inline(always)]
        pub fn _mm512_cvtepu8_epi16(a: __m256i) -> Z {
            let x: [v128; 2] = unsafe { transmute(a) };
            jn([i16x8_extend_low_u8x16(x[0]), i16x8_extend_high_u8x16(x[0]), i16x8_extend_low_u8x16(x[1]), i16x8_extend_high_u8x16(x[1])])
        }
        #[inline(always)]
        pub fn _mm512_cvtepu8_epi32(a: __m128i) -> Z {
            let x: v128 = unsafe { transmute(a) };
            let (l, h) = (i16x8_extend_low_u8x16(x), i16x8_extend_high_u8x16(x));
            jn([i32x4_extend_low_u16x8(l), i32x4_extend_high_u16x8(l), i32x4_extend_low_u16x8(h), i32x4_extend_high_u16x8(h)])
        }
        #[inline(always)]
        pub fn _mm512_cvtepu32_epi64(a: __m256i) -> Z {
            let x: [v128; 2] = unsafe { transmute(a) };
            jn([u64x2_extend_low_u32x4(x[0]), u64x2_extend_high_u32x4(x[0]), u64x2_extend_low_u32x4(x[1]), u64x2_extend_high_u32x4(x[1])])
        }
        #[inline(always)]
        pub fn _mm512_packs_epi16(a: Z, b: Z) -> Z { m2(a, b, |p, q| i8x16_narrow_i16x8(p, q)) }
        #[inline(always)]
        pub fn _mm512_packus_epi16(a: Z, b: Z) -> Z { m2(a, b, |p, q| u8x16_narrow_i16x8(p, q)) }
        #[inline(always)]
        pub fn _mm512_packs_epi32(a: Z, b: Z) -> Z { m2(a, b, |p, q| i16x8_narrow_i32x4(p, q)) }

        #[inline(always)]
        pub fn _mm512_slli_epi16<const IMM8: u32>(a: Z) -> Z {
            if IMM8 > 15 { return zero(); }
            m1(a, |p| i16x8_shl(p, IMM8))
        }
        #[inline(always)]
        pub fn _mm512_slli_epi32<const IMM8: u32>(a: Z) -> Z {
            if IMM8 > 31 { return zero(); }
            m1(a, |p| i32x4_shl(p, IMM8))
        }
        #[inline(always)]
        pub fn _mm512_srli_epi32<const IMM8: u32>(a: Z) -> Z {
            if IMM8 > 31 { return zero(); }
            m1(a, |p| u32x4_shr(p, IMM8))
        }
        #[inline(always)]
        pub fn _mm512_srai_epi16<const IMM8: u32>(a: Z) -> Z {
            let s = IMM8.min(15);
            m1(a, |p| i16x8_shr(p, s))
        }
        #[inline(always)]
        pub fn _mm512_srai_epi32<const IMM8: u32>(a: Z) -> Z {
            let s = IMM8.min(31);
            m1(a, |p| i32x4_shr(p, s))
        }

        #[inline(always)]
        fn swz4(t: [v128; 4], i: v128) -> v128 {
            let r0 = u8x16_swizzle(t[0], i);
            let r1 = u8x16_swizzle(t[1], i8x16_sub(i, u8x16_splat(16)));
            let r2 = u8x16_swizzle(t[2], i8x16_sub(i, u8x16_splat(32)));
            let r3 = u8x16_swizzle(t[3], i8x16_sub(i, u8x16_splat(48)));
            v128_or(v128_or(r0, r1), v128_or(r2, r3))
        }
        #[inline(always)]
        pub fn _mm512_permutexvar_epi8(idx: Z, a: Z) -> Z {
            let t = sp::<v128>(a);
            m1(idx, |i| swz4(t, v128_and(i, u8x16_splat(63))))
        }
        #[inline(always)]
        pub fn _mm512_permutex2var_epi8(a: Z, idx: Z, b: Z) -> Z {
            let (ta, tb) = (sp::<v128>(a), sp::<v128>(b));
            m1(idx, |x| {
                let i = v128_and(x, u8x16_splat(127));
                v128_or(swz4(ta, i), swz4(tb, i8x16_sub(i, u8x16_splat(64))))
            })
        }
        #[inline(always)]
        pub fn _mm512_permutex2var_epi16(a: Z, idx: Z, b: Z) -> Z {
            let bi = m1(idx, |x| {
                let w = v128_and(x, u16x8_splat(63));
                i16x8_add(i16x8_add(i16x8_shl(w, 1), i16x8_shl(w, 9)), u16x8_splat(0x100))
            });
            _mm512_permutex2var_epi8(a, bi, b)
        }
        #[inline(always)]
        fn d2b(x: v128, m: u32) -> v128 {
            i32x4_add(u32x4_splat(0x0302_0100), i32x4_mul(v128_and(x, u32x4_splat(m)), u32x4_splat(0x0404_0404)))
        }
        #[inline(always)]
        pub fn _mm512_permutexvar_epi32(idx: Z, a: Z) -> Z { _mm512_permutexvar_epi8(m1(idx, |x| d2b(x, 15)), a) }
        #[inline(always)]
        pub fn _mm512_permutex2var_epi32(a: Z, idx: Z, b: Z) -> Z { _mm512_permutex2var_epi8(a, m1(idx, |x| d2b(x, 31)), b) }
        #[inline(always)]
        fn q2b(idx: Z, m: u64) -> Z {
            let rep = u8x16(0, 0, 0, 0, 0, 0, 0, 0, 8, 8, 8, 8, 8, 8, 8, 8);
            let off = u8x16(0, 1, 2, 3, 4, 5, 6, 7, 0, 1, 2, 3, 4, 5, 6, 7);
            m1(idx, |x| {
                let q8 = i64x2_shl(v128_and(x, u64x2_splat(m)), 3);
                i8x16_add(u8x16_swizzle(q8, rep), off)
            })
        }
        #[inline(always)]
        pub fn _mm512_permutexvar_epi64(idx: Z, a: Z) -> Z { _mm512_permutexvar_epi8(q2b(idx, 7), a) }
        #[inline(always)]
        pub fn _mm512_permutex2var_epi64(a: Z, idx: Z, b: Z) -> Z { _mm512_permutex2var_epi8(a, q2b(idx, 15), b) }
    }

    #[inline(always)]
    pub fn _mm_prefetch<const STRATEGY: i32>(p: *const i8) {
        #[cfg(target_arch = "x86_64")]
        unsafe {
            match STRATEGY {
                0 => core::arch::x86_64::_mm_prefetch::<0>(p),
                1 => core::arch::x86_64::_mm_prefetch::<1>(p),
                2 => core::arch::x86_64::_mm_prefetch::<2>(p),
                _ => core::arch::x86_64::_mm_prefetch::<3>(p),
            }
        }
        #[cfg(target_arch = "aarch64")]
        unsafe {
            match STRATEGY {
                0 => core::arch::asm!("prfm pldl1strm, [{0}]", in(reg) p, options(nostack, readonly, preserves_flags)),
                1 => core::arch::asm!("prfm pldl3keep, [{0}]", in(reg) p, options(nostack, readonly, preserves_flags)),
                2 => core::arch::asm!("prfm pldl2keep, [{0}]", in(reg) p, options(nostack, readonly, preserves_flags)),
                _ => core::arch::asm!("prfm pldl1keep, [{0}]", in(reg) p, options(nostack, readonly, preserves_flags)),
            }
        }
        #[cfg(not(any(target_arch = "x86_64", target_arch = "aarch64")))]
        let _ = p;
    }

    #[inline(always)]
    pub unsafe fn _rdtsc() -> u64 {
        #[cfg(target_arch = "x86_64")]
        {
            core::arch::x86_64::_rdtsc()
        }
        #[cfg(target_arch = "aarch64")]
        {
            let t: u64;
            core::arch::asm!("mrs {0}, cntvct_el0", out(reg) t, options(nomem, nostack, preserves_flags));
            t
        }
        #[cfg(not(any(target_arch = "x86_64", target_arch = "aarch64")))]
        {
            0
        }
    }

    #[inline(always)]
    pub fn _pext_u64(a: u64, m: u64) -> u64 {
        #[cfg(all(target_arch = "x86_64", target_feature = "bmi2"))]
        {
            unsafe { core::arch::x86_64::_pext_u64(a, m) }
        }
        #[cfg(not(all(target_arch = "x86_64", target_feature = "bmi2")))]
        {
            let (mut m, mut r, mut bb) = (m, 0u64, 1u64);
            while m != 0 {
                if a & m & m.wrapping_neg() != 0 {
                    r |= bb;
                }
                m &= m - 1;
                bb <<= 1;
            }
            r
        }
    }

    #[inline(always)]
    pub fn _pdep_u64(a: u64, m: u64) -> u64 {
        #[cfg(all(target_arch = "x86_64", target_feature = "bmi2"))]
        {
            unsafe { core::arch::x86_64::_pdep_u64(a, m) }
        }
        #[cfg(not(all(target_arch = "x86_64", target_feature = "bmi2")))]
        {
            let (mut m, mut r, mut bb) = (m, 0u64, 1u64);
            while m != 0 {
                if a & bb != 0 {
                    r |= m & m.wrapping_neg();
                }
                m &= m - 1;
                bb <<= 1;
            }
            r
        }
    }

    #[inline(always)]
    pub fn _mm_setzero_si128() -> __m128i { __m128i([0; 16]) }
    #[inline(always)]
    pub fn _mm_add_epi32(a: __m128i, b: __m128i) -> __m128i {
        #[cfg(simd_x2)]
        let r = unsafe { transmute(A::_mm_add_epi32(transmute(a), transmute(b))) };
        #[cfg(not(simd_x2))]
        let r = {
            let (a, b) = (a.i32s(), b.i32s());
            __m128i::of_i32(af(|i| a[i].wrapping_add(b[i])))
        };
        r
    }
    #[inline(always)]
    pub fn _mm_bslli_si128<const IMM8: i32>(a: __m128i) -> __m128i {
        #[cfg(simd_x2)]
        let r = unsafe { transmute(A::_mm_bslli_si128::<IMM8>(transmute(a))) };
        #[cfg(not(simd_x2))]
        let r = {
            let (a, n) = (a.0, (IMM8 & 0xFF) as usize);
            __m128i(af(|i| if n < 16 && i >= n { a[i - n] } else { 0 }))
        };
        r
    }
    #[inline(always)]
    pub fn _mm_bsrli_si128<const IMM8: i32>(a: __m128i) -> __m128i {
        #[cfg(simd_x2)]
        let r = unsafe { transmute(A::_mm_bsrli_si128::<IMM8>(transmute(a))) };
        #[cfg(not(simd_x2))]
        let r = {
            let (a, n) = (a.0, (IMM8 & 0xFF) as usize);
            __m128i(af(|i| if i + n < 16 { a[i + n] } else { 0 }))
        };
        r
    }
    #[inline(always)]
    pub fn _mm_cvtsi128_si32(a: __m128i) -> i32 { a.i32s()[0] }
    #[inline(always)]
    pub fn _mm_extract_epi32<const IMM8: i32>(a: __m128i) -> i32 { a.i32s()[(IMM8 & 3) as usize] }
    #[inline(always)]
    pub unsafe fn _mm_loadu_si128(p: *const __m128i) -> __m128i { p.read_unaligned() }
    #[inline(always)]
    pub unsafe fn _mm_store_si128(p: *mut __m128i, a: __m128i) { p.write_unaligned(a) }
    #[inline(always)]
    pub fn _mm_mask_blend_epi8(k: __mmask16, a: __m128i, b: __m128i) -> __m128i {
        #[cfg(simd_x2)]
        let r = unsafe { transmute(A::_mm_blendv_epi8(transmute(a), transmute(b), A::_mm256_castsi256_si128(x2::movm8(k as u32)))) };
        #[cfg(not(simd_x2))]
        let r = {
            let (a, b) = (a.0, b.0);
            __m128i(af(|i| if kb(k as u64, i) { b[i] } else { a[i] }))
        };
        r
    }
    #[inline(always)]
    pub unsafe fn _mm_maskz_loadu_epi8(k: __mmask16, p: *const i8) -> __m128i {
        __m128i::of_i8(af(|i| if kb(k as u64, i) { *p.add(i) } else { 0 }))
    }
    #[inline(always)]
    pub fn _mm_maskz_mov_epi8(k: __mmask16, a: __m128i) -> __m128i {
        #[cfg(simd_x2)]
        let r = unsafe { transmute(A::_mm_and_si128(transmute(a), A::_mm256_castsi256_si128(x2::movm8(k as u32)))) };
        #[cfg(not(simd_x2))]
        let r = {
            let a = a.0;
            __m128i(af(|i| if kb(k as u64, i) { a[i] } else { 0 }))
        };
        r
    }
    #[inline(always)]
    pub fn _mm_max_epi8(a: __m128i, b: __m128i) -> __m128i {
        #[cfg(simd_x2)]
        let r = unsafe { transmute(A::_mm_max_epi8(transmute(a), transmute(b))) };
        #[cfg(not(simd_x2))]
        let r = {
            let (a, b) = (a.i8s(), b.i8s());
            __m128i::of_i8(af(|i| a[i].max(b[i])))
        };
        r
    }
    #[inline(always)]
    pub fn _mm_shuffle_epi32<const IMM8: i32>(a: __m128i) -> __m128i {
        #[cfg(simd_x2)]
        let r = unsafe { transmute(A::_mm_shuffle_epi32::<IMM8>(transmute(a))) };
        #[cfg(not(simd_x2))]
        let r = {
            let a = a.i32s();
            __m128i::of_i32(af(|i| a[((IMM8 >> (2 * i)) & 3) as usize]))
        };
        r
    }
    #[inline(always)]
    pub fn _mm_unpackhi_epi64(a: __m128i, b: __m128i) -> __m128i {
        #[cfg(simd_x2)]
        let r = unsafe { transmute(A::_mm_unpackhi_epi64(transmute(a), transmute(b))) };
        #[cfg(not(simd_x2))]
        let r = __m128i::of_i64([a.i64s()[1], b.i64s()[1]]);
        r
    }

    #[inline(always)]
    pub fn _mm256_add_epi16(a: __m256i, b: __m256i) -> __m256i {
        #[cfg(simd_x2)]
        let r = unsafe { transmute(A::_mm256_add_epi16(transmute(a), transmute(b))) };
        #[cfg(not(simd_x2))]
        let r = {
            let (a, b) = (a.i16s(), b.i16s());
            __m256i::of_i16(af(|i| a[i].wrapping_add(b[i])))
        };
        r
    }
    #[inline(always)]
    pub fn _mm256_add_epi32(a: __m256i, b: __m256i) -> __m256i {
        #[cfg(simd_x2)]
        let r = unsafe { transmute(A::_mm256_add_epi32(transmute(a), transmute(b))) };
        #[cfg(not(simd_x2))]
        let r = {
            let (a, b) = (a.i32s(), b.i32s());
            __m256i::of_i32(af(|i| a[i].wrapping_add(b[i])))
        };
        r
    }
    #[inline(always)]
    pub fn _mm256_castsi256_ps(a: __m256i) -> __m256 { __m256(a.0) }
    #[inline(always)]
    pub fn _mm256_castsi256_si128(a: __m256i) -> __m128i { __m128i(af(|i| a.0[i])) }
    #[inline(always)]
    pub fn _mm256_cmpgt_epi32(a: __m256i, b: __m256i) -> __m256i {
        #[cfg(simd_x2)]
        let r = unsafe { transmute(A::_mm256_cmpgt_epi32(transmute(a), transmute(b))) };
        #[cfg(not(simd_x2))]
        let r = {
            let (a, b) = (a.i32s(), b.i32s());
            __m256i::of_i32(af(|i| if a[i] > b[i] { -1 } else { 0 }))
        };
        r
    }
    #[inline(always)]
    pub fn _mm256_cvtepu8_epi16(a: __m128i) -> __m256i {
        #[cfg(simd_x2)]
        let r = unsafe { transmute(A::_mm256_cvtepu8_epi16(transmute(a))) };
        #[cfg(not(simd_x2))]
        let r = __m256i::of_i16(af(|i| a.0[i] as i16));
        r
    }
    #[inline(always)]
    pub fn _mm256_cvtsepi16_epi8(a: __m256i) -> __m128i {
        #[cfg(simd_x2)]
        let r = x2::cvtsepi16_epi8(a);
        #[cfg(not(simd_x2))]
        let r = {
            let a = a.i16s();
            __m128i::of_i8(af(|i| sat8(a[i] as i32)))
        };
        r
    }
    #[inline(always)]
    pub fn _mm256_extracti128_si256<const IMM1: i32>(a: __m256i) -> __m128i {
        let o = 16 * (IMM1 & 1) as usize;
        __m128i(af(|i| a.0[o + i]))
    }
    #[inline(always)]
    pub unsafe fn _mm256_loadu_si256(p: *const __m256i) -> __m256i { p.read_unaligned() }
    #[inline(always)]
    pub unsafe fn _mm256_storeu_si256(p: *mut __m256i, a: __m256i) { p.write_unaligned(a) }
    #[inline(always)]
    pub unsafe fn _mm256_maskz_loadu_epi16(k: __mmask16, p: *const i16) -> __m256i {
        __m256i::of_i16(af(|i| if kb(k as u64, i) { p.add(i).read_unaligned() } else { 0 }))
    }
    #[inline(always)]
    pub fn _mm256_movemask_ps(a: __m256) -> i32 {
        #[cfg(simd_x2)]
        let r = unsafe { A::_mm256_movemask_ps(transmute(a)) };
        #[cfg(not(simd_x2))]
        let r = {
            let a: [u32; 8] = unsafe { transmute(a) };
            kmask::<8>(|i| a[i] >> 31 != 0) as i32
        };
        r
    }
    #[inline(always)]
    pub fn _mm256_mulhi_epi16(a: __m256i, b: __m256i) -> __m256i {
        #[cfg(simd_x2)]
        let r = unsafe { transmute(A::_mm256_mulhi_epi16(transmute(a), transmute(b))) };
        #[cfg(not(simd_x2))]
        let r = {
            let (a, b) = (a.i16s(), b.i16s());
            __m256i::of_i16(af(|i| ((a[i] as i32 * b[i] as i32) >> 16) as i16))
        };
        r
    }
    #[inline(always)]
    pub fn _mm256_set1_epi32(a: i32) -> __m256i { __m256i::of_i32([a; 8]) }
    #[inline(always)]
    pub fn _mm256_setr_epi16(
        e00: i16, e01: i16, e02: i16, e03: i16, e04: i16, e05: i16, e06: i16, e07: i16,
        e08: i16, e09: i16, e10: i16, e11: i16, e12: i16, e13: i16, e14: i16, e15: i16,
    ) -> __m256i {
        __m256i::of_i16([e00, e01, e02, e03, e04, e05, e06, e07, e08, e09, e10, e11, e12, e13, e14, e15])
    }
    #[inline(always)]
    pub fn _mm256_srli_epi16<const IMM8: i32>(a: __m256i) -> __m256i {
        #[cfg(simd_x2)]
        let r = unsafe { transmute(A::_mm256_srl_epi16(transmute(a), A::_mm_cvtsi32_si128(IMM8 & 0xFF))) };
        #[cfg(not(simd_x2))]
        let r = {
            let (a, n) = (a.u16s(), (IMM8 & 0xFF) as u32);
            __m256i::of_u16(af(|i| if n > 15 { 0 } else { a[i] >> n }))
        };
        r
    }

    macro_rules! lanewise2 {
        ($($name:ident: $get:ident $of:ident |$a:ident, $b:ident| $e:expr, $x:expr;)*) => {$(
            #[inline(always)]
            pub fn $name(a: __m512i, b: __m512i) -> __m512i {
                #[cfg(simd_x2)]
                let r = x2::m2(a, b, |p, q| unsafe { $x(p, q) });
                #[cfg(simd_x4)]
                let r = x4::$name(a, b);
                #[cfg(simd_w4)]
                let r = w4::$name(a, b);
                #[cfg(not(any(simd_x2, simd_x4, simd_w4)))]
                let r = {
                    let (x, y) = (a.$get(), b.$get());
                    __m512i::$of(af(|i| { let ($a, $b) = (x[i], y[i]); $e }))
                };
                r
            }
        )*};
    }
    lanewise2! {
        _mm512_add_epi16: i16s of_i16 |a, b| a.wrapping_add(b), A::_mm256_add_epi16;
        _mm512_add_epi32: i32s of_i32 |a, b| a.wrapping_add(b), A::_mm256_add_epi32;
        _mm512_add_epi64: i64s of_i64 |a, b| a.wrapping_add(b), A::_mm256_add_epi64;
        _mm512_sub_epi8: i8s of_i8 |a, b| a.wrapping_sub(b), A::_mm256_sub_epi8;
        _mm512_sub_epi16: i16s of_i16 |a, b| a.wrapping_sub(b), A::_mm256_sub_epi16;
        _mm512_sub_epi32: i32s of_i32 |a, b| a.wrapping_sub(b), A::_mm256_sub_epi32;
        _mm512_sub_epi64: i64s of_i64 |a, b| a.wrapping_sub(b), A::_mm256_sub_epi64;
        _mm512_and_si512: u64s of_u64 |a, b| a & b, A::_mm256_and_si256;
        _mm512_or_si512: u64s of_u64 |a, b| a | b, A::_mm256_or_si256;
        _mm512_max_epi8: i8s of_i8 |a, b| a.max(b), A::_mm256_max_epi8;
        _mm512_max_epi16: i16s of_i16 |a, b| a.max(b), A::_mm256_max_epi16;
        _mm512_max_epi32: i32s of_i32 |a, b| a.max(b), A::_mm256_max_epi32;
        _mm512_max_epi64: i64s of_i64 |a, b| a.max(b), x2::max_epi64;
        _mm512_min_epi16: i16s of_i16 |a, b| a.min(b), A::_mm256_min_epi16;
        _mm512_min_epi64: i64s of_i64 |a, b| a.min(b), x2::min_epi64;
        _mm512_mulhi_epi16: i16s of_i16 |a, b| ((a as i32 * b as i32) >> 16) as i16, A::_mm256_mulhi_epi16;
        _mm512_mullo_epi32: i32s of_i32 |a, b| a.wrapping_mul(b), A::_mm256_mullo_epi32;
        _mm512_srlv_epi64: u64s of_u64 |a, b| if b < 64 { a >> b } else { 0 }, A::_mm256_srlv_epi64;
    }

    macro_rules! cmpmask {
        ($($name:ident: $get:ident $K:ty, $n:expr, |$a:ident, $b:ident| $e:expr, $x:expr;)*) => {$(
            #[inline(always)]
            pub fn $name(a: __m512i, b: __m512i) -> $K {
                #[cfg(simd_x2)]
                let r = $x(a, b);
                #[cfg(simd_x4)]
                let r = x4::$name(a, b);
                #[cfg(simd_w4)]
                let r = w4::$name(a, b);
                #[cfg(not(any(simd_x2, simd_x4, simd_w4)))]
                let r = {
                    let (x, y) = (a.$get(), b.$get());
                    kmask::<$n>(|i| { let ($a, $b) = (x[i], y[i]); $e }) as $K
                };
                r
            }
        )*};
    }
    cmpmask! {
        _mm512_cmpeq_epi8_mask: i8s __mmask64, 64, |a, b| a == b, x2::cmpeq_epi8;
        _mm512_cmpneq_epi8_mask: i8s __mmask64, 64, |a, b| a != b, x2::cmpneq_epi8;
        _mm512_cmpeq_epi32_mask: i32s __mmask16, 16, |a, b| a == b, x2::cmpeq_epi32;
        _mm512_cmpge_epu32_mask: u32s __mmask16, 16, |a, b| a >= b, x2::cmpge_epu32;
        _mm512_test_epi8_mask: u8s __mmask64, 64, |a, b| a & b != 0, x2::test_epi8;
        _mm512_test_epi32_mask: u32s __mmask16, 16, |a, b| a & b != 0, x2::test_epi32;
        _mm512_test_epi64_mask: u64s __mmask8, 8, |a, b| a & b != 0, x2::test_epi64;
    }
    #[inline(always)]
    pub fn _mm512_mask_cmpeq_epi32_mask(k: __mmask16, a: __m512i, b: __m512i) -> __mmask16 { k & _mm512_cmpeq_epi32_mask(a, b) }
    #[inline(always)]
    pub fn _mm512_mask_cmpneq_epi8_mask(k: __mmask64, a: __m512i, b: __m512i) -> __mmask64 { k & _mm512_cmpneq_epi8_mask(a, b) }
    #[inline(always)]
    pub fn _mm512_mask_test_epi32_mask(k: __mmask16, a: __m512i, b: __m512i) -> __mmask16 { k & _mm512_test_epi32_mask(a, b) }

    #[inline(always)]
    pub fn _mm512_madd_epi16(a: __m512i, b: __m512i) -> __m512i {
        #[cfg(simd_x2)]
        let r = x2::m2(a, b, |p, q| unsafe { A::_mm256_madd_epi16(p, q) });
        #[cfg(simd_x4)]
        let r = x4::_mm512_madd_epi16(a, b);
        #[cfg(simd_w4)]
        let r = w4::_mm512_madd_epi16(a, b);
        #[cfg(not(any(simd_x2, simd_x4, simd_w4)))]
        let r = {
            let (a, b) = (a.i16s(), b.i16s());
            __m512i::of_i32(af(|j| (a[2 * j] as i32 * b[2 * j] as i32).wrapping_add(a[2 * j + 1] as i32 * b[2 * j + 1] as i32)))
        };
        r
    }
    #[inline(always)]
    pub fn _mm512_maddubs_epi16(a: __m512i, b: __m512i) -> __m512i {
        #[cfg(simd_x2)]
        let r = x2::m2(a, b, |p, q| unsafe { A::_mm256_maddubs_epi16(p, q) });
        #[cfg(simd_x4)]
        let r = x4::_mm512_maddubs_epi16(a, b);
        #[cfg(simd_w4)]
        let r = w4::_mm512_maddubs_epi16(a, b);
        #[cfg(not(any(simd_x2, simd_x4, simd_w4)))]
        let r = {
            let (a, b) = (a.u8s(), b.i8s());
            __m512i::of_i16(af(|j| sat16(a[2 * j] as i32 * b[2 * j] as i32 + a[2 * j + 1] as i32 * b[2 * j + 1] as i32)))
        };
        r
    }
    #[inline(always)]
    pub fn _mm512_dpbusd_epi32(src: __m512i, a: __m512i, b: __m512i) -> __m512i {
        #[cfg(simd_x2)]
        let r = x2::dpbusd(src, a, b);
        #[cfg(simd_x4)]
        let r = x4::_mm512_dpbusd_epi32(src, a, b);
        #[cfg(simd_w4)]
        let r = w4::_mm512_dpbusd_epi32(src, a, b);
        #[cfg(not(any(simd_x2, simd_x4, simd_w4)))]
        let r = {
            let (s, a, b) = (src.i32s(), a.u8s(), b.i8s());
            __m512i::of_i32(af(|j| {
                let mut t = 0i32;
                for k in 0..4 {
                    t += a[4 * j + k] as i32 * b[4 * j + k] as i32;
                }
                s[j].wrapping_add(t)
            }))
        };
        r
    }

    #[inline(always)]
    pub fn _mm512_dpbusd_u7(src: __m512i, a: __m512i, b: __m512i) -> __m512i {
        #[cfg(simd_x2)]
        let r = x2::dpbusd_u7(src, a, b);
        #[cfg(simd_x4)]
        let r = x4::_mm512_dpbusd_u7(src, a, b);
        #[cfg(simd_w4)]
        let r = w4::_mm512_dpbusd_u7(src, a, b);
        #[cfg(not(any(simd_x2, simd_x4, simd_w4)))]
        let r = _mm512_dpbusd_epi32(src, a, b);
        r
    }

    #[inline(always)]
    pub fn _mm512_mask_add_epi32(src: __m512i, k: __mmask16, a: __m512i, b: __m512i) -> __m512i {
        _mm512_mask_mov_epi32(src, k, _mm512_add_epi32(a, b))
    }
    #[inline(always)]
    pub fn _mm512_mask_sub_epi32(src: __m512i, k: __mmask16, a: __m512i, b: __m512i) -> __m512i {
        _mm512_mask_mov_epi32(src, k, _mm512_sub_epi32(a, b))
    }
    #[inline(always)]
    fn _mm512_mask_mov_epi32(src: __m512i, k: __mmask16, a: __m512i) -> __m512i {
        #[cfg(simd_x2)]
        let r = x2::bl32(src, k, a);
        #[cfg(simd_x4)]
        let r = x4::_mm512_mask_mov_epi32(src, k, a);
        #[cfg(simd_w4)]
        let r = w4::_mm512_mask_mov_epi32(src, k, a);
        #[cfg(not(any(simd_x2, simd_x4, simd_w4)))]
        let r = {
            let (s, a) = (src.i32s(), a.i32s());
            __m512i::of_i32(af(|i| if kb(k as u64, i) { a[i] } else { s[i] }))
        };
        r
    }
    #[inline(always)]
    pub fn _mm512_mask_blend_epi32(k: __mmask16, a: __m512i, b: __m512i) -> __m512i { _mm512_mask_mov_epi32(a, k, b) }
    #[inline(always)]
    pub fn _mm512_mask_mov_epi64(src: __m512i, k: __mmask8, a: __m512i) -> __m512i {
        #[cfg(simd_x2)]
        let r = x2::bl64(src, k, a);
        #[cfg(simd_x4)]
        let r = x4::_mm512_mask_mov_epi64(src, k, a);
        #[cfg(simd_w4)]
        let r = w4::_mm512_mask_mov_epi64(src, k, a);
        #[cfg(not(any(simd_x2, simd_x4, simd_w4)))]
        let r = {
            let (s, a) = (src.i64s(), a.i64s());
            __m512i::of_i64(af(|i| if kb(k as u64, i) { a[i] } else { s[i] }))
        };
        r
    }
    #[inline(always)]
    pub fn _mm512_mask_blend_epi64(k: __mmask8, a: __m512i, b: __m512i) -> __m512i { _mm512_mask_mov_epi64(a, k, b) }
    #[inline(always)]
    pub fn _mm512_mask_mov_epi8(src: __m512i, k: __mmask64, a: __m512i) -> __m512i {
        #[cfg(simd_x2)]
        let r = x2::bl8(src, k, a);
        #[cfg(simd_x4)]
        let r = x4::_mm512_mask_mov_epi8(src, k, a);
        #[cfg(simd_w4)]
        let r = w4::_mm512_mask_mov_epi8(src, k, a);
        #[cfg(not(any(simd_x2, simd_x4, simd_w4)))]
        let r = {
            let (s, a) = (src.0, a.0);
            __m512i(af(|i| if kb(k, i) { a[i] } else { s[i] }))
        };
        r
    }
    #[inline(always)]
    pub fn _mm512_maskz_mov_epi32(k: __mmask16, a: __m512i) -> __m512i { _mm512_mask_mov_epi32(_mm512_setzero_si512(), k, a) }
    #[inline(always)]
    pub fn _mm512_movm_epi8(k: __mmask64) -> __m512i {
        #[cfg(simd_x2)]
        let r = x2::jn([x2::movm8(k as u32), x2::movm8((k >> 32) as u32)]);
        #[cfg(simd_x4)]
        let r = x4::_mm512_movm_epi8(k);
        #[cfg(simd_w4)]
        let r = w4::_mm512_movm_epi8(k);
        #[cfg(not(any(simd_x2, simd_x4, simd_w4)))]
        let r = __m512i::of_i8(af(|i| if kb(k, i) { -1 } else { 0 }));
        r
    }
    #[inline(always)]
    pub fn _mm512_mask_reduce_max_epi32(k: __mmask16, a: __m512i) -> i32 {
        let a = a.i32s();
        let mut m = i32::MIN;
        for i in 0..16 {
            if kb(k as u64, i) {
                m = m.max(a[i]);
            }
        }
        m
    }
    #[inline(always)]
    pub unsafe fn _mm512_compress_storeu_epi16(dst: *mut u16, n: &mut usize, k: __mmask32, a: __m512i) {
        #[cfg(simd_x2)]
        x2::compress_storeu_epi16(dst, n, k, a);
        #[cfg(simd_x4)]
        x4::_mm512_compress_storeu_epi16(dst, n, k, a);
        #[cfg(simd_w4)]
        w4::_mm512_compress_storeu_epi16(dst, n, k, a);
        #[cfg(not(any(simd_x2, simd_x4, simd_w4)))]
        {
            let a = a.u16s();
            for i in 0..32 {
                if kb(k as u64, i) {
                    *dst.add(*n) = a[i];
                    *n += 1;
                }
            }
        }
    }
    #[inline(always)]
    pub fn _mm512_maskz_compress_epi16(k: __mmask32, a: __m512i) -> __m512i {
        #[cfg(simd_x2)]
        let r = x2::compress_epi16(k, a);
        #[cfg(simd_x4)]
        let r = x4::_mm512_maskz_compress_epi16(k, a);
        #[cfg(simd_w4)]
        let r = w4::_mm512_maskz_compress_epi16(k, a);
        #[cfg(not(any(simd_x2, simd_x4, simd_w4)))]
        let r = {
            let a = a.i16s();
            let mut r = [0i16; 32];
            let mut n = 0;
            for i in 0..32 {
                if kb(k as u64, i) {
                    r[n] = a[i];
                    n += 1;
                }
            }
            __m512i::of_i16(r)
        };
        r
    }
    #[inline(always)]
    pub fn _mm512_maskz_compress_epi32(k: __mmask16, a: __m512i) -> __m512i {
        #[cfg(simd_x2)]
        let r = x2::compress_epi32(k, a);
        #[cfg(simd_x4)]
        let r = x4::_mm512_maskz_compress_epi32(k, a);
        #[cfg(simd_w4)]
        let r = w4::_mm512_maskz_compress_epi32(k, a);
        #[cfg(not(any(simd_x2, simd_x4, simd_w4)))]
        let r = {
            let a = a.i32s();
            let mut r = [0i32; 16];
            let mut n = 0;
            for i in 0..16 {
                if kb(k as u64, i) {
                    r[n] = a[i];
                    n += 1;
                }
            }
            __m512i::of_i32(r)
        };
        r
    }

    #[inline(always)]
    pub fn _mm512_setzero_si512() -> __m512i { __m512i([0; 64]) }
    #[inline(always)]
    pub fn _mm512_set1_epi8(a: i8) -> __m512i { __m512i::of_i8([a; 64]) }
    #[inline(always)]
    pub fn _mm512_set1_epi16(a: i16) -> __m512i { __m512i::of_i16([a; 32]) }
    #[inline(always)]
    pub fn _mm512_set1_epi32(a: i32) -> __m512i { __m512i::of_i32([a; 16]) }
    #[inline(always)]
    pub fn _mm512_set1_epi64(a: i64) -> __m512i { __m512i::of_i64([a; 8]) }
    #[inline(always)]
    pub fn _mm512_setr_epi32(
        e0: i32, e1: i32, e2: i32, e3: i32, e4: i32, e5: i32, e6: i32, e7: i32,
        e8: i32, e9: i32, e10: i32, e11: i32, e12: i32, e13: i32, e14: i32, e15: i32,
    ) -> __m512i {
        __m512i::of_i32([e0, e1, e2, e3, e4, e5, e6, e7, e8, e9, e10, e11, e12, e13, e14, e15])
    }
    #[inline(always)]
    pub fn _mm512_setr_epi64(e0: i64, e1: i64, e2: i64, e3: i64, e4: i64, e5: i64, e6: i64, e7: i64) -> __m512i {
        __m512i::of_i64([e0, e1, e2, e3, e4, e5, e6, e7])
    }
    #[inline(always)]
    pub fn _mm512_castsi256_si512(a: __m256i) -> __m512i { _mm512_zextsi256_si512(a) }
    #[inline(always)]
    pub fn _mm256_set_m128i(hi: __m128i, lo: __m128i) -> __m256i { unsafe { transmute([lo, hi]) } }
    #[inline(always)]
    pub fn _mm512_zextsi256_si512(a: __m256i) -> __m512i { __m512i(af(|i| if i < 32 { a.0[i] } else { 0 })) }
    #[inline(always)]
    pub fn _mm512_castsi512_si256(a: __m512i) -> __m256i { __m256i(af(|i| a.0[i])) }
    #[inline(always)]
    pub fn _mm512_extracti64x4_epi64<const IMM1: i32>(a: __m512i) -> __m256i {
        let o = 32 * (IMM1 & 1) as usize;
        __m256i(af(|i| a.0[o + i]))
    }
    #[inline(always)]
    pub fn _mm512_extracti32x4_epi32<const IMM2: i32>(a: __m512i) -> __m128i {
        let o = 16 * (IMM2 & 3) as usize;
        __m128i(af(|i| a.0[o + i]))
    }
    #[inline(always)]
    pub fn _mm512_inserti64x4<const IMM8: i32>(a: __m512i, b: __m256i) -> __m512i {
        let o = 32 * (IMM8 & 1) as usize;
        __m512i(af(|i| if i >= o && i < o + 32 { b.0[i - o] } else { a.0[i] }))
    }
    #[inline(always)]
    pub fn _mm512_cvtepi16_epi32(a: __m256i) -> __m512i {
        #[cfg(simd_x2)]
        let r = unsafe { let c: [A::__m128i; 2] = transmute(a); x2::jn([A::_mm256_cvtepi16_epi32(c[0]), A::_mm256_cvtepi16_epi32(c[1])]) };
        #[cfg(simd_x4)]
        let r = x4::_mm512_cvtepi16_epi32(a);
        #[cfg(simd_w4)]
        let r = w4::_mm512_cvtepi16_epi32(a);
        #[cfg(not(any(simd_x2, simd_x4, simd_w4)))]
        let r = {
            let a = a.i16s();
            __m512i::of_i32(af(|i| a[i] as i32))
        };
        r
    }
    #[inline(always)]
    pub fn _mm512_cvtepi32_epi16(a: __m512i) -> __m256i {
        let a = a.i32s();
        __m256i::of_i16(af(|i| a[i] as i16))
    }
    #[inline(always)]
    pub fn _mm512_cvtsepi32_epi16(a: __m512i) -> __m256i {
        #[cfg(simd_x2)]
        let r = x2::cvtsepi32_epi16(a);
        #[cfg(not(simd_x2))]
        let r = {
            let a = a.i32s();
            __m256i::of_i16(af(|i| sat16(a[i])))
        };
        r
    }
    #[inline(always)]
    pub fn _mm512_cvtsepi32_epi8(a: __m512i) -> __m128i {
        #[cfg(simd_x2)]
        let r = x2::cvtsepi16_epi8(x2::cvtsepi32_epi16(a));
        #[cfg(not(simd_x2))]
        let r = {
            let a = a.i32s();
            __m128i::of_i8(af(|i| sat8(a[i])))
        };
        r
    }
    #[inline(always)]
    pub fn _mm512_cvtepi8_epi16(a: __m256i) -> __m512i {
        #[cfg(simd_x2)]
        let r = unsafe { let c: [A::__m128i; 2] = transmute(a); x2::jn([A::_mm256_cvtepi8_epi16(c[0]), A::_mm256_cvtepi8_epi16(c[1])]) };
        #[cfg(simd_x4)]
        let r = x4::_mm512_cvtepi8_epi16(a);
        #[cfg(simd_w4)]
        let r = w4::_mm512_cvtepi8_epi16(a);
        #[cfg(not(any(simd_x2, simd_x4, simd_w4)))]
        let r = {
            let a = a.i8s();
            __m512i::of_i16(af(|i| a[i] as i16))
        };
        r
    }
    #[inline(always)]
    pub fn _mm512_cvtepu8_epi16(a: __m256i) -> __m512i {
        #[cfg(simd_x2)]
        let r = unsafe { let c: [A::__m128i; 2] = transmute(a); x2::jn([A::_mm256_cvtepu8_epi16(c[0]), A::_mm256_cvtepu8_epi16(c[1])]) };
        #[cfg(simd_x4)]
        let r = x4::_mm512_cvtepu8_epi16(a);
        #[cfg(simd_w4)]
        let r = w4::_mm512_cvtepu8_epi16(a);
        #[cfg(not(any(simd_x2, simd_x4, simd_w4)))]
        let r = __m512i::of_i16(af(|i| a.0[i] as i16));
        r
    }
    #[inline(always)]
    pub fn _mm512_cvtepu8_epi32(a: __m128i) -> __m512i {
        #[cfg(simd_x2)]
        let r = unsafe { let c: A::__m128i = transmute(a); x2::jn([A::_mm256_cvtepu8_epi32(c), A::_mm256_cvtepu8_epi32(A::_mm_srli_si128::<8>(c))]) };
        #[cfg(simd_x4)]
        let r = x4::_mm512_cvtepu8_epi32(a);
        #[cfg(simd_w4)]
        let r = w4::_mm512_cvtepu8_epi32(a);
        #[cfg(not(any(simd_x2, simd_x4, simd_w4)))]
        let r = {
            __m512i::of_i32(af(|i| a.0[i] as i32))
        };
        r
    }
    #[inline(always)]
    pub fn _mm512_cvtepu32_epi64(a: __m256i) -> __m512i {
        #[cfg(simd_x2)]
        let r = unsafe { let c: [A::__m128i; 2] = transmute(a); x2::jn([A::_mm256_cvtepu32_epi64(c[0]), A::_mm256_cvtepu32_epi64(c[1])]) };
        #[cfg(simd_x4)]
        let r = x4::_mm512_cvtepu32_epi64(a);
        #[cfg(simd_w4)]
        let r = w4::_mm512_cvtepu32_epi64(a);
        #[cfg(not(any(simd_x2, simd_x4, simd_w4)))]
        let r = {
            let a = a.u32s();
            __m512i::of_u64(af(|i| a[i] as u64))
        };
        r
    }
    #[inline(always)]
    pub fn _mm512_packs_epi16(a: __m512i, b: __m512i) -> __m512i {
        #[cfg(simd_x2)]
        let r = x2::m2(a, b, |p, q| super::pack::packs_epi16_256(p, q));
        #[cfg(simd_x4)]
        let r = x4::_mm512_packs_epi16(a, b);
        #[cfg(simd_w4)]
        let r = w4::_mm512_packs_epi16(a, b);
        #[cfg(not(any(simd_x2, simd_x4, simd_w4)))]
        let r = {
            let (a, b) = (a.i16s(), b.i16s());
            __m512i::of_i8(af(|i| {
                let (l, j) = (i / 16, i % 16);
                sat8(if j < 8 { a[8 * l + j] } else { b[8 * l + j - 8] } as i32)
            }))
        };
        r
    }
    #[inline(always)]
    pub fn _mm512_packus_epi16(a: __m512i, b: __m512i) -> __m512i {
        #[cfg(simd_x2)]
        let r = x2::m2(a, b, |p, q| super::pack::packus_epi16_256(p, q));
        #[cfg(simd_x4)]
        let r = x4::_mm512_packus_epi16(a, b);
        #[cfg(simd_w4)]
        let r = w4::_mm512_packus_epi16(a, b);
        #[cfg(not(any(simd_x2, simd_x4, simd_w4)))]
        let r = {
            let (a, b) = (a.i16s(), b.i16s());
            __m512i::of_u8(af(|i| {
                let (l, j) = (i / 16, i % 16);
                (if j < 8 { a[8 * l + j] } else { b[8 * l + j - 8] }).clamp(0, 255) as u8
            }))
        };
        r
    }
    #[inline(always)]
    pub fn _mm512_packs_epi32(a: __m512i, b: __m512i) -> __m512i {
        #[cfg(simd_x2)]
        let r = x2::m2(a, b, |p, q| super::pack::packs_epi32_256(p, q));
        #[cfg(simd_x4)]
        let r = x4::_mm512_packs_epi32(a, b);
        #[cfg(simd_w4)]
        let r = w4::_mm512_packs_epi32(a, b);
        #[cfg(not(any(simd_x2, simd_x4, simd_w4)))]
        let r = {
            let (a, b) = (a.i32s(), b.i32s());
            __m512i::of_i16(af(|i| {
                let (l, j) = (i / 8, i % 8);
                sat16(if j < 4 { a[4 * l + j] } else { b[4 * l + j - 4] })
            }))
        };
        r
    }

    #[inline(always)]
    pub fn _mm512_slli_epi16<const IMM8: u32>(a: __m512i) -> __m512i {
        #[cfg(simd_x2)]
        let r = x2::m1(a, |p| unsafe { A::_mm256_sll_epi16(p, A::_mm_cvtsi32_si128(IMM8 as i32)) });
        #[cfg(simd_x4)]
        let r = x4::_mm512_slli_epi16::<IMM8>(a);
        #[cfg(simd_w4)]
        let r = w4::_mm512_slli_epi16::<IMM8>(a);
        #[cfg(not(any(simd_x2, simd_x4, simd_w4)))]
        let r = {
            let a = a.u16s();
            __m512i::of_u16(af(|i| if IMM8 > 15 { 0 } else { a[i] << IMM8 }))
        };
        r
    }
    #[inline(always)]
    pub fn _mm512_slli_epi32<const IMM8: u32>(a: __m512i) -> __m512i {
        #[cfg(simd_x2)]
        let r = x2::m1(a, |p| unsafe { A::_mm256_sll_epi32(p, A::_mm_cvtsi32_si128(IMM8 as i32)) });
        #[cfg(simd_x4)]
        let r = x4::_mm512_slli_epi32::<IMM8>(a);
        #[cfg(simd_w4)]
        let r = w4::_mm512_slli_epi32::<IMM8>(a);
        #[cfg(not(any(simd_x2, simd_x4, simd_w4)))]
        let r = {
            let a = a.u32s();
            __m512i::of_u32(af(|i| if IMM8 > 31 { 0 } else { a[i] << IMM8 }))
        };
        r
    }
    #[inline(always)]
    pub fn _mm512_srli_epi32<const IMM8: u32>(a: __m512i) -> __m512i {
        #[cfg(simd_x2)]
        let r = x2::m1(a, |p| unsafe { A::_mm256_srl_epi32(p, A::_mm_cvtsi32_si128(IMM8 as i32)) });
        #[cfg(simd_x4)]
        let r = x4::_mm512_srli_epi32::<IMM8>(a);
        #[cfg(simd_w4)]
        let r = w4::_mm512_srli_epi32::<IMM8>(a);
        #[cfg(not(any(simd_x2, simd_x4, simd_w4)))]
        let r = {
            let a = a.u32s();
            __m512i::of_u32(af(|i| if IMM8 > 31 { 0 } else { a[i] >> IMM8 }))
        };
        r
    }
    #[inline(always)]
    pub fn _mm512_srai_epi16<const IMM8: u32>(a: __m512i) -> __m512i {
        #[cfg(simd_x2)]
        let r = x2::m1(a, |p| unsafe { A::_mm256_sra_epi16(p, A::_mm_cvtsi32_si128(IMM8 as i32)) });
        #[cfg(simd_x4)]
        let r = x4::_mm512_srai_epi16::<IMM8>(a);
        #[cfg(simd_w4)]
        let r = w4::_mm512_srai_epi16::<IMM8>(a);
        #[cfg(not(any(simd_x2, simd_x4, simd_w4)))]
        let r = {
            let a = a.i16s();
            __m512i::of_i16(af(|i| a[i] >> IMM8.min(15)))
        };
        r
    }
    #[inline(always)]
    pub fn _mm512_srai_epi32<const IMM8: u32>(a: __m512i) -> __m512i {
        #[cfg(simd_x2)]
        let r = x2::m1(a, |p| unsafe { A::_mm256_sra_epi32(p, A::_mm_cvtsi32_si128(IMM8 as i32)) });
        #[cfg(simd_x4)]
        let r = x4::_mm512_srai_epi32::<IMM8>(a);
        #[cfg(simd_w4)]
        let r = w4::_mm512_srai_epi32::<IMM8>(a);
        #[cfg(not(any(simd_x2, simd_x4, simd_w4)))]
        let r = {
            let a = a.i32s();
            __m512i::of_i32(af(|i| a[i] >> IMM8.min(31)))
        };
        r
    }

    #[inline(always)]
    pub fn _mm512_shuffle_epi32<const MASK: _MM_PERM_ENUM>(a: __m512i) -> __m512i {
        let a = a.i32s();
        __m512i::of_i32(af(|i| a[(i & !3) + ((MASK >> (2 * (i & 3))) & 3) as usize]))
    }
    #[inline(always)]
    pub fn _mm512_permutex_epi64<const MASK: i32>(a: __m512i) -> __m512i {
        let a = a.i64s();
        __m512i::of_i64(af(|i| a[(i & !3) + ((MASK >> (2 * (i & 3))) & 3) as usize]))
    }
    #[inline(always)]
    pub fn _mm512_shuffle_i32x4<const MASK: i32>(a: __m512i, b: __m512i) -> __m512i {
        let (a, b): ([[u8; 16]; 4], [[u8; 16]; 4]) = unsafe { (transmute(a), transmute(b)) };
        let r: [[u8; 16]; 4] = af(|l| {
            let s = ((MASK >> (2 * l)) & 3) as usize;
            if l < 2 { a[s] } else { b[s] }
        });
        unsafe { transmute(r) }
    }
    #[inline(always)]
    pub fn _mm512_shuffle_i64x2<const MASK: i32>(a: __m512i, b: __m512i) -> __m512i { _mm512_shuffle_i32x4::<MASK>(a, b) }
    #[inline(always)]
    pub fn _mm512_unpacklo_epi32(a: __m512i, b: __m512i) -> __m512i {
        let (a, b) = (a.i32s(), b.i32s());
        __m512i::of_i32(af(|i| {
            let j = (i & !3) + ((i & 3) >> 1);
            if i & 1 == 0 { a[j] } else { b[j] }
        }))
    }
    #[inline(always)]
    pub fn _mm512_unpackhi_epi32(a: __m512i, b: __m512i) -> __m512i {
        let (a, b) = (a.i32s(), b.i32s());
        __m512i::of_i32(af(|i| {
            let j = (i & !3) + 2 + ((i & 3) >> 1);
            if i & 1 == 0 { a[j] } else { b[j] }
        }))
    }
    #[inline(always)]
    pub fn _mm512_unpacklo_epi8(a: __m512i, b: __m512i) -> __m512i {
        #[cfg(simd_x2)]
        let r = x2::m2(a, b, |p, q| unsafe { A::_mm256_unpacklo_epi8(p, q) });
        #[cfg(not(simd_x2))]
        let r = {
            let (a, b) = (a.i8s(), b.i8s());
            __m512i::of_i8(af(|i| {
                let j = (i & !15) + ((i & 15) >> 1);
                if i & 1 == 0 { a[j] } else { b[j] }
            }))
        };
        r
    }
    #[inline(always)]
    pub fn _mm512_unpackhi_epi8(a: __m512i, b: __m512i) -> __m512i {
        #[cfg(simd_x2)]
        let r = x2::m2(a, b, |p, q| unsafe { A::_mm256_unpackhi_epi8(p, q) });
        #[cfg(not(simd_x2))]
        let r = {
            let (a, b) = (a.i8s(), b.i8s());
            __m512i::of_i8(af(|i| {
                let j = (i & !15) + 8 + ((i & 15) >> 1);
                if i & 1 == 0 { a[j] } else { b[j] }
            }))
        };
        r
    }
    #[inline(always)]
    pub fn _mm512_unpacklo_epi64(a: __m512i, b: __m512i) -> __m512i {
        let (a, b) = (a.i64s(), b.i64s());
        __m512i::of_i64(af(|i| if i & 1 == 0 { a[i & !1] } else { b[i & !1] }))
    }
    #[inline(always)]
    pub fn _mm512_unpackhi_epi64(a: __m512i, b: __m512i) -> __m512i {
        let (a, b) = (a.i64s(), b.i64s());
        __m512i::of_i64(af(|i| if i & 1 == 0 { a[i | 1] } else { b[i | 1] }))
    }
    #[inline(always)]
    pub fn _mm512_permutexvar_epi8(idx: __m512i, a: __m512i) -> __m512i {
        #[cfg(simd_x2)]
        let r = x2::permutexvar_epi8(idx, a);
        #[cfg(simd_x4)]
        let r = x4::_mm512_permutexvar_epi8(idx, a);
        #[cfg(simd_w4)]
        let r = w4::_mm512_permutexvar_epi8(idx, a);
        #[cfg(not(any(simd_x2, simd_x4, simd_w4)))]
        let r = {
            let (x, a) = (idx.0, a.0);
            __m512i(af(|i| a[(x[i] & 63) as usize]))
        };
        r
    }
    #[inline(always)]
    pub fn _mm512_permutexvar_epi32(idx: __m512i, a: __m512i) -> __m512i {
        #[cfg(simd_x2)]
        let r = x2::permutexvar_epi32(idx, a);
        #[cfg(simd_x4)]
        let r = x4::_mm512_permutexvar_epi32(idx, a);
        #[cfg(simd_w4)]
        let r = w4::_mm512_permutexvar_epi32(idx, a);
        #[cfg(not(any(simd_x2, simd_x4, simd_w4)))]
        let r = {
            let (x, a) = (idx.u32s(), a.i32s());
            __m512i::of_i32(af(|i| a[(x[i] & 15) as usize]))
        };
        r
    }
    #[inline(always)]
    pub fn _mm512_permutexvar_epi64(idx: __m512i, a: __m512i) -> __m512i {
        #[cfg(simd_x2)]
        let r = x2::permutexvar_epi64(idx, a);
        #[cfg(simd_x4)]
        let r = x4::_mm512_permutexvar_epi64(idx, a);
        #[cfg(simd_w4)]
        let r = w4::_mm512_permutexvar_epi64(idx, a);
        #[cfg(not(any(simd_x2, simd_x4, simd_w4)))]
        let r = {
            let (x, a) = (idx.u64s(), a.i64s());
            __m512i::of_i64(af(|i| a[(x[i] & 7) as usize]))
        };
        r
    }
    #[inline(always)]
    pub fn _mm512_permutex2var_epi8(a: __m512i, idx: __m512i, b: __m512i) -> __m512i {
        #[cfg(simd_x2)]
        let r = x2::permutex2var_epi8(a, idx, b);
        #[cfg(simd_x4)]
        let r = x4::_mm512_permutex2var_epi8(a, idx, b);
        #[cfg(simd_w4)]
        let r = w4::_mm512_permutex2var_epi8(a, idx, b);
        #[cfg(not(any(simd_x2, simd_x4, simd_w4)))]
        let r = {
            let (a, x, b) = (a.0, idx.0, b.0);
            __m512i(af(|i| {
                let j = x[i] as usize;
                if j & 64 != 0 { b[j & 63] } else { a[j & 63] }
            }))
        };
        r
    }
    #[inline(always)]
    pub fn _mm512_permutex2var_epi16(a: __m512i, idx: __m512i, b: __m512i) -> __m512i {
        #[cfg(simd_x2)]
        let r = x2::permutex2var_epi16(a, idx, b);
        #[cfg(simd_x4)]
        let r = x4::_mm512_permutex2var_epi16(a, idx, b);
        #[cfg(simd_w4)]
        let r = w4::_mm512_permutex2var_epi16(a, idx, b);
        #[cfg(not(any(simd_x2, simd_x4, simd_w4)))]
        let r = {
            let (a, x, b) = (a.i16s(), idx.u16s(), b.i16s());
            __m512i::of_i16(af(|i| {
                let j = x[i] as usize;
                if j & 32 != 0 { b[j & 31] } else { a[j & 31] }
            }))
        };
        r
    }
    #[inline(always)]
    pub fn _mm512_permutex2var_epi32(a: __m512i, idx: __m512i, b: __m512i) -> __m512i {
        #[cfg(simd_x2)]
        let r = x2::permutex2var_epi32(a, idx, b);
        #[cfg(simd_x4)]
        let r = x4::_mm512_permutex2var_epi32(a, idx, b);
        #[cfg(simd_w4)]
        let r = w4::_mm512_permutex2var_epi32(a, idx, b);
        #[cfg(not(any(simd_x2, simd_x4, simd_w4)))]
        let r = {
            let (a, x, b) = (a.i32s(), idx.u32s(), b.i32s());
            __m512i::of_i32(af(|i| {
                let j = x[i] as usize;
                if j & 16 != 0 { b[j & 15] } else { a[j & 15] }
            }))
        };
        r
    }
    #[inline(always)]
    pub fn _mm512_permutex2var_epi64(a: __m512i, idx: __m512i, b: __m512i) -> __m512i {
        #[cfg(simd_x2)]
        let r = x2::permutex2var_epi64(a, idx, b);
        #[cfg(simd_x4)]
        let r = x4::_mm512_permutex2var_epi64(a, idx, b);
        #[cfg(simd_w4)]
        let r = w4::_mm512_permutex2var_epi64(a, idx, b);
        #[cfg(not(any(simd_x2, simd_x4, simd_w4)))]
        let r = {
            let (a, x, b) = (a.i64s(), idx.u64s(), b.i64s());
            __m512i::of_i64(af(|i| {
                let j = x[i] as usize;
                if j & 8 != 0 { b[j & 7] } else { a[j & 7] }
            }))
        };
        r
    }

    #[inline(always)]
    pub unsafe fn _mm512_load_si512(p: *const __m512i) -> __m512i { p.read_unaligned() }
    #[inline(always)]
    pub unsafe fn _mm512_loadu_si512(p: *const __m512i) -> __m512i { p.read_unaligned() }
    #[inline(always)]
    pub unsafe fn _mm512_store_si512(p: *mut __m512i, a: __m512i) { p.write_unaligned(a) }
    #[inline(always)]
    pub unsafe fn _mm512_storeu_si512(p: *mut __m512i, a: __m512i) { p.write_unaligned(a) }
    #[inline(always)]
    pub unsafe fn _mm512_maskz_loadu_epi8(k: __mmask64, p: *const i8) -> __m512i {
        __m512i::of_i8(af(|i| if kb(k, i) { *p.add(i) } else { 0 }))
    }
    #[inline(always)]
    pub unsafe fn _mm512_maskz_loadu_epi16(k: __mmask32, p: *const i16) -> __m512i {
        __m512i::of_i16(af(|i| if kb(k as u64, i) { p.add(i).read_unaligned() } else { 0 }))
    }
    #[inline(always)]
    pub unsafe fn _mm512_maskz_loadu_epi32(k: __mmask16, p: *const i32) -> __m512i {
        __m512i::of_i32(af(|i| if kb(k as u64, i) { p.add(i).read_unaligned() } else { 0 }))
    }
    #[inline(always)]
    pub unsafe fn _mm512_maskz_loadu_epi64(k: __mmask8, p: *const i64) -> __m512i {
        __m512i::of_i64(af(|i| if kb(k as u64, i) { p.add(i).read_unaligned() } else { 0 }))
    }
    #[inline(always)]
    pub unsafe fn _mm512_mask_loadu_epi64(src: __m512i, k: __mmask8, p: *const i64) -> __m512i {
        let s = src.i64s();
        __m512i::of_i64(af(|i| if kb(k as u64, i) { p.add(i).read_unaligned() } else { s[i] }))
    }
    #[inline(always)]
    pub unsafe fn _mm512_mask_storeu_epi64(p: *mut i64, k: __mmask8, a: __m512i) {
        let a = a.i64s();
        for i in 0..8 {
            if kb(k as u64, i) {
                p.add(i).write_unaligned(a[i]);
            }
        }
    }
    #[inline(always)]
    pub unsafe fn _mm512_mask_cvtepi32_storeu_epi16(p: *mut i16, k: __mmask16, a: __m512i) {
        let a = a.i32s();
        for i in 0..16 {
            if kb(k as u64, i) {
                p.add(i).write_unaligned(a[i] as i16);
            }
        }
    }
    #[inline(always)]
    pub unsafe fn _mm512_mask_i32gather_epi32<const SCALE: i32>(
        src: __m512i,
        k: __mmask16,
        offsets: __m512i,
        slice: *const i32,
    ) -> __m512i {
        #[cfg(simd_x2)]
        let r = { let (s, o) = (x2::sp(src), x2::sp(offsets)); x2::jn([A::_mm256_mask_i32gather_epi32::<SCALE>(s[0], slice, o[0], x2::movm32(k as u8)), A::_mm256_mask_i32gather_epi32::<SCALE>(s[1], slice, o[1], x2::movm32((k >> 8) as u8))]) };
        #[cfg(not(simd_x2))]
        let r = {
            let (s, o, b) = (src.i32s(), offsets.i32s(), slice as *const u8);
            __m512i::of_i32(af(|i| {
                if kb(k as u64, i) { (b.offset(o[i] as isize * SCALE as isize) as *const i32).read_unaligned() } else { s[i] }
            }))
        };
        r
    }
    #[inline(always)]
    pub unsafe fn _mm512_mask_i64gather_epi64<const SCALE: i32>(
        src: __m512i,
        k: __mmask8,
        offsets: __m512i,
        slice: *const i64,
    ) -> __m512i {
        let (s, o, b) = (src.i64s(), offsets.i64s(), slice as *const u8);
        __m512i::of_i64(af(|i| {
            if kb(k as u64, i) { (b.offset(o[i] as isize * SCALE as isize) as *const i64).read_unaligned() } else { s[i] }
        }))
    }
}

