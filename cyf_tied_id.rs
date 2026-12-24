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

pub const COMPACT_VER: u32 = 0x7af3_2f30;
pub const COMPACT_V2_VER: u32 = 0x7af3_2f31;
pub const FLAG_HAS_PSQT: u32 = 1 << 1;
pub const FLAG_PSQT_COMPACT: u32 = 1 << 2;
pub const FLAG_THR_COMPACT: u32 = 1 << 3;
pub const FLAG_THREAT_HM: u32 = 1 << 4;
pub const FLAG_KA_HM: u32 = 1 << 5;
pub const FLAG_W9_I4_DELTA_I8: u32 = 1 << 6;
