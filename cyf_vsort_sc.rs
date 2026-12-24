use crate::movepick::ExtMove;
#[cfg(not(simd_x2))]
use crate::movepick::MP_SLOT;
#[cfg(not(simd_x2))]
use std::mem::MaybeUninit;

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
    #[cfg(simd_x2)]
    if !unsafe { crate::vsort32::sort(a.as_mut_ptr(), n) } {
        crate::movepick::stable_sort_desc(a);
    }
    #[cfg(not(simd_x2))]
    {
        if n <= 16 {
            return crate::movepick::stable_sort_desc(a);
        }
        sort_desc_keys_uninit(a);
    }
}

#[cfg(not(simd_x2))]
#[inline(never)]
fn sort_desc_keys_uninit(a: &mut [ExtMove]) {
    let n = a.len();
    debug_assert!(n <= MP_SLOT && n <= 0xFFFF);
    let mut k = MaybeUninit::<[u64; MP_SLOT]>::uninit();
    let mut m = MaybeUninit::<[u32; MP_SLOT]>::uninit();
    let kp = k.as_mut_ptr() as *mut u64;
    let mp = m.as_mut_ptr() as *mut u32;
    unsafe {
        for i in 0..n {
            let e = *a.get_unchecked(i);
            *kp.add(i) = (((e.value as u32) ^ 0x8000_0000) as u64) << 32 | (0xFFFF - i) as u64;
            *mp.add(i) = e.mv;
        }
        let ks = std::slice::from_raw_parts_mut(kp, n);
        ks.sort_unstable_by(|x, y| y.cmp(x));
        for i in 0..n {
            let ki = *kp.add(i);
            let j = 0xFFFF - (ki & 0xFFFF) as usize;
            *a.get_unchecked_mut(i) = ExtMove { mv: *mp.add(j), value: ((ki >> 32) as u32 ^ 0x8000_0000) as i32 };
        }
    }
}

#[inline]
pub fn first_max(a: &[ExtMove]) -> usize {
    let n = a.len();
    if n <= 1 {
        return 0;
    }
    #[cfg(simd_x2)]
    unsafe {
        use core::arch::x86_64::*;
        let p = a.as_ptr();
        let mut best_idx = 0usize;
        let mut best_val = (*p).value;
        if n >= 5 {
            let mut vmax = _mm256_set1_epi32(best_val);
            let mut i = 1usize;
            while i + 4 <= n {
                let v = _mm256_loadu_si256(p.add(i) as *const __m256i);
                let mut m = (_mm256_movemask_ps(_mm256_castsi256_ps(_mm256_cmpgt_epi32(v, vmax))) as u32) & 0xAA;
                if m != 0 {
                    while m != 0 {
                        let k = i + (m.trailing_zeros() as usize >> 1);
                        let val = (*p.add(k)).value;
                        if val > best_val {
                            best_val = val;
                            best_idx = k;
                        }
                        m &= m - 1;
                    }
                    vmax = _mm256_set1_epi32(best_val);
                }
                i += 4;
            }
            while i < n {
                let val = (*p.add(i)).value;
                if val > best_val {
                    best_val = val;
                    best_idx = i;
                }
                i += 1;
            }
            return best_idx;
        }
    }
    let mut b = 0;
    for i in 1..n {
        if a[i].value > a[b].value {
            b = i;
        }
    }
    b
}

#[inline(always)]
pub fn rot1(a: &mut [ExtMove]) {
    let n = a.len();
    if n < 2 {
        return;
    }
    #[cfg(simd_x2)]
    unsafe {
        use core::arch::x86_64::*;
        let p = a.as_mut_ptr();
        let last = *p.add(n - 1);
        let mut hi = n - 1;
        while hi >= 4 {
            let v = _mm256_loadu_si256(p.add(hi - 4) as *const __m256i);
            _mm256_storeu_si256(p.add(hi - 3) as *mut __m256i, v);
            hi -= 4;
        }
        while hi > 0 {
            *p.add(hi) = *p.add(hi - 1);
            hi -= 1;
        }
        *p = last;
        return;
    }
    #[cfg(not(simd_x2))]
    unsafe {
        let p = a.as_mut_ptr();
        let last = *p.add(n - 1);
        let mut hi = n - 1;
        while hi > 0 {
            *p.add(hi) = std::ptr::read_volatile(p.add(hi - 1));
            hi -= 1;
        }
        *p = last;
    }
}

