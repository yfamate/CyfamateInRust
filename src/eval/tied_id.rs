pub const STRIDE: usize = 2277;
pub const F_KING_DG: usize = 2196;
pub const FULL: usize = 45 * STRIDE;
pub const COMPACT: usize = STRIDE + 45;

#[inline(always)]
pub const fn tied_id(merged: usize) -> usize {
    debug_assert!(merged < FULL);
    let k = merged / STRIDE;
    let b = merged % STRIDE;
    if b == F_KING_DG + k { STRIDE + k } else { b }
}

#[inline(always)]
pub const fn is_own_king(merged: usize) -> bool {
    let k = merged / STRIDE;
    let b = merged % STRIDE;
    b == F_KING_DG + k
}

#[inline(always)]
pub const fn own_king_id(k: usize) -> usize {
    debug_assert!(k < 45);
    STRIDE + k
}

pub const fn representative(id: usize) -> usize {
    assert!(id < COMPACT);
    if id >= STRIDE {
        let k = id - STRIDE;
        k * STRIDE + F_KING_DG + k
    } else if id == F_KING_DG {
        STRIDE + id
    } else {
        id
    }
}

pub fn compact_checked(full: &[i16], width: usize) -> Result<Vec<i16>, usize> {
    assert!(width > 0 && full.len() == FULL * width);
    let mut result = Vec::with_capacity(COMPACT * width);
    for id in 0..COMPACT {
        let start = representative(id) * width;
        result.extend_from_slice(&full[start..start + width]);
    }
    for (i, row) in full.chunks_exact(width).enumerate() {
        let start = tied_id(i) * width;
        if row != &result[start..start + width] {
            return Err(i);
        }
    }
    Ok(result)
}

pub fn compact_psqt_checked(full_psqt: &[i32], thr_rows: usize) -> Result<Vec<i32>, usize> {
    assert_eq!(full_psqt.len(), (FULL + thr_rows) * 8);
    let mut out = Vec::with_capacity((COMPACT + thr_rows) * 8);
    for id in 0..COMPACT {
        let s = representative(id) * 8;
        out.extend_from_slice(&full_psqt[s..s + 8]);
    }
    for i in 0..FULL {
        let got = &full_psqt[i * 8..(i + 1) * 8];
        let want = &out[tied_id(i) * 8..(tied_id(i) + 1) * 8];
        if got != want {
            return Err(i);
        }
    }
    out.extend_from_slice(&full_psqt[FULL * 8..]);
    Ok(out)
}

pub const COMPACT_VER: u32 = 0x7af3_2f30;
pub const COMPACT_V2_VER: u32 = 0x7af3_2f31;
pub const FLAG_FT_RAW_I16: u32 = 1 << 0;
pub const FLAG_HAS_PSQT: u32 = 1 << 1;
pub const FLAG_PSQT_COMPACT: u32 = 1 << 2;
pub const FLAG_THR_COMPACT: u32 = 1 << 3;
pub const FLAG_THREAT_HM: u32 = 1 << 4;
pub const FLAG_KA_HM: u32 = 1 << 5;
pub const FLAG_W9_I4_DELTA_I8: u32 = 1 << 6;
pub const FLAG_KING_LANES: u32 = 1 << 7;
pub const FLAG_HEAD_DC: u32 = 1 << 8;
pub const FLAG_L1_32: u32 = 1 << 9;

