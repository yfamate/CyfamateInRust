const PV_B: [i32; 16] = [0, 87, 173, 321, 491, 677, 761, 589, 0, 433, 318, 401, 567, 990, 1230, 0];
const PV_H: [i32; 8] = [0, 93, 307, 352, 579, 807, 1098, 777];
const ROOT_PV: [i32; 16] = [0, 90, 315, 405, 495, 855, 990, 540, 15000, 540, 540, 540, 540, 945, 1395, 0];

pub struct Values {
    pub piece: [i32; 32],
    pub pro_diff: [i32; 32],
    pub capture: [i32; 32],
}

const VAL_C: Values = {
    let mut v = Values { piece: [0; 32], pro_diff: [0; 32], capture: [0; 32] };
    let mut i = 0;
    while i < 32 {
        let pt = i & 15;
        v.piece[i] = ROOT_PV[pt];
        v.pro_diff[i] = match pt {
            1 | 9 => 540 - 90,
            2 | 10 => 540 - 315,
            3 | 11 => 540 - 405,
            4 | 12 => 540 - 495,
            5 | 13 => 945 - 855,
            6 | 14 => 1395 - 990,
            _ => 0,
        };
        v.capture[i] = match pt {
            1..=7 => ROOT_PV[pt] * 2,
            9..=12 => 540 + ROOT_PV[pt - 8],
            13 => 945 + 855,
            14 => 1395 + 990,
            _ => 0,
        };
        i += 1;
    }
    let mut c = 0;
    while c < 2 {
        let mut pt = 1;
        while pt <= 14 {
            if pt != 8 {
                let raw = if pt >= 9 { pt - 8 } else { pt };
                let b = PV_B[pt];
                let h = PV_H[raw];
                let pg = if pt == 7 { 0 } else if pt >= 9 { b - PV_B[raw] } else { PV_B[pt + 8] - b };
                let pc = pt | (c << 4);
                v.piece[pc] = (b + h) / 2;
                v.capture[pc] = b + h;
                v.pro_diff[pc] = pg / 2;
            }
            pt += 1;
        }
        c += 1;
    }
    v
};

pub static VAL: Values = VAL_C;

impl Values {
    #[inline(always)]
    pub fn piece_pro_diff(&self, pc: u8) -> i32 { self.pro_diff[pc as usize] }
}

pub const SEE_CHAIN: [i32; 10] = [90, 315, 405, 495, 540, 855, 990, 945, 1395, 0];

pub const THR_CLS: [u8; 16] = [0, 0, 1, 1, 2, 3, 3, 2, 0, 2, 2, 2, 2, 4, 4, 0];
pub const THR_MIN: [u8; 16] = {
    let mut a = [0u8; 16];
    let mut i = 0;
    while i < 16 {
        a[i] = 5 - THR_CLS[i];
        i += 1;
    }
    a
};
pub const SHOGI_THREAT: i32 = 1508;
pub const THR_Q: [i32; 16] = {
    let mut a = [0i32; 16];
    let mut i = 0;
    while i < 16 {
        a[i] = if THR_CLS[i] != 0 { SHOGI_THREAT * VAL_C.piece[i] / 64 } else { 0 };
        i += 1;
    }
    a
};
