pub type Color = usize;
pub const BLACK: Color = 0;
pub const WHITE: Color = 1;

pub type Square = usize;
pub const SQ_NB: usize = 81;

pub const PAWN: u8 = 1;
pub const LANCE: u8 = 2;
pub const KNIGHT: u8 = 3;
pub const SILVER: u8 = 4;
pub const BISHOP: u8 = 5;
pub const ROOK: u8 = 6;
pub const GOLD: u8 = 7;
pub const KING: u8 = 8;
pub const PRO_PAWN: u8 = 9;
pub const PRO_LANCE: u8 = 10;
pub const PRO_KNIGHT: u8 = 11;
pub const PRO_SILVER: u8 = 12;
pub const HORSE: u8 = 13;
pub const DRAGON: u8 = 14;
pub const PROMOTE: u8 = 8;

pub const GOLDS: usize = 15;
pub const HDK: usize = 16;
pub const BH: usize = 17;
pub const RD: usize = 18;
pub const BB_TYPES: usize = 19;

pub type Piece = u8;
pub const NO_PIECE: Piece = 0;

#[inline(always)]
pub const fn make_piece(c: Color, pt: u8) -> Piece { pt | ((c as u8) << 4) }
#[inline(always)]
pub const fn color_of(pc: Piece) -> Color { ((pc >> 4) & 1) as usize }
#[inline(always)]
pub const fn type_of(pc: Piece) -> u8 { pc & 15 }
#[inline(always)]
pub const fn raw_type(pt: u8) -> u8 { if pt > KING { pt - PROMOTE } else { pt } }

pub type Move = u32;
pub const MOVE_NONE: Move = 0;
pub const MOVE_WIN: Move = (3 << 7) + 3;
pub const MOVE_NULL: Move = (1 << 7) + 1;
pub const MOVE_DROP: u32 = 1 << 14;
pub const MOVE_PROMOTE: u32 = 1 << 15;

#[inline(always)]
pub const fn mv_normal(from: Square, to: Square, after: Piece) -> Move {
    (to as u32) | ((from as u32) << 7) | ((after as u32) << 16)
}
#[inline(always)]
pub const fn mv_promote(from: Square, to: Square, after: Piece) -> Move {
    (to as u32) | ((from as u32) << 7) | MOVE_PROMOTE | ((after as u32) << 16)
}
#[inline(always)]
pub const fn mv_drop(pt: u8, to: Square, after: Piece) -> Move {
    (to as u32) | ((pt as u32) << 7) | MOVE_DROP | ((after as u32) << 16)
}
#[inline(always)]
pub const fn mv_to(m: Move) -> Square { (m & 0x7f) as usize }
#[inline(always)]
pub const fn mv_from(m: Move) -> Square { ((m >> 7) & 0x7f) as usize }
#[inline(always)]
pub const fn mv_dropped(m: Move) -> u8 { ((m >> 7) & 0x7f) as u8 }
#[inline(always)]
pub const fn mv_is_drop(m: Move) -> bool { m & MOVE_DROP != 0 }
#[inline(always)]
pub const fn mv_is_promote(m: Move) -> bool { m & MOVE_PROMOTE != 0 }

pub const KINGS: bool = cfg!(feature = "kings");

pub type Hand = u32;
pub const HAND_SHIFT: [u32; 8] = [0, 0, 10, 6, 14, 22, 26, 18];
pub const HAND_MASK: [u32; 8] = [0, 0x1f, 0x7, 0x7, 0x7, 0x7, 0x7, 0x7];
pub const HAND_FREE: u32 = 1 << 5 | 1 << 9 | 1 << 13 | 1 << 17 | 1 << 21 | 1 << 25 | 1 << 29;
const HAND_FILL: u32 = 0x1f | 7 << 6 | 7 << 10 | 7 << 14 | 7 << 18 | 7 << 22 | 7 << 26;
pub const HELD_PT: [u8; 7] = [PAWN, KNIGHT, LANCE, SILVER, GOLD, BISHOP, ROOK];

#[inline(always)]
pub const fn hand_held(h: Hand) -> u32 { h.wrapping_add(HAND_FILL) & HAND_FREE }
#[inline(always)]
pub const fn held_kinds(h: Hand) -> HeldKinds { HeldKinds(hand_held(h)) }
#[derive(Clone, Copy)]
pub struct HeldKinds(pub u32);
impl Iterator for HeldKinds {
    type Item = u8;
    #[inline(always)]
    fn next(&mut self) -> Option<u8> {
        if self.0 == 0 {
            return None;
        }
        let b = self.0.trailing_zeros();
        self.0 &= self.0 - 1;
        let idx = ((b - 5) >> 2) as usize;
        debug_assert!(idx < HELD_PT.len());
        Some(unsafe { *HELD_PT.get_unchecked(idx) })
    }
}
#[inline(always)]
pub const fn hand_np_u32(h: Hand) -> u32 {
    let x = h >> 6;
    let s8 = (x & 0x0007_0707) + ((x >> 4) & 0x0007_0707);
    (s8.wrapping_mul(0x0001_0101) >> 16) & 0xff
}

#[inline(always)]
pub const fn hand_total_swar(h: Hand) -> u32 { (h & 0x1f) + hand_np_u32(h) }

#[inline(always)]
pub const fn hand_points(h: Hand) -> u32 {
    let x = h >> 6;
    let s8 = (x & 0x0007_0707) + ((x >> 4) & 0x0007_0707);
    (h & 0x1f) + ((s8.wrapping_mul(0x0001_0105) >> 16) & 0xff)
}

#[inline(always)]
pub fn hand_total(h: Hand) -> u32 { hand_total_swar(h) }

#[inline(always)]
pub const fn hand_count(h: Hand, pt: u8) -> u32 { (h >> HAND_SHIFT[(pt & 7) as usize]) & HAND_MASK[(pt & 7) as usize] }
#[inline(always)]
pub const fn hand_one(pt: u8) -> u32 { 1 << HAND_SHIFT[(pt & 7) as usize] }

pub const PIECE_CHARS: &[u8; 15] = b".PLNSBRGK......";

pub fn square_usi(sq: Square) -> String {
    let f = sq / 9;
    let r = sq % 9;
    format!("{}{}", (b'1' + f as u8) as char, (b'a' + r as u8) as char)
}

pub fn move_usi(m: Move) -> String {
    if mv_is_drop(m) {
        format!("{}*{}", PIECE_CHARS[mv_dropped(m) as usize] as char, square_usi(mv_to(m)))
    } else {
        let p = if mv_is_promote(m) { "+" } else { "" };
        format!("{}{}{}", square_usi(mv_from(m)), square_usi(mv_to(m)), p)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FastDiv63 {
    pub d: i32,
    pub m: u64,
}

impl FastDiv63 {
    #[inline(always)]
    pub const fn new(d: i32) -> Self {
        debug_assert!(d > 0);
        let u = d as u64;
        Self { d, m: ((1u64 << 63) + u - 1) / u }
    }

    #[inline(always)]
    pub const fn from_table(d: i32, m: u64) -> Self { Self { d, m } }

    #[inline(always)]
    pub const fn div_u31(self, n: u32) -> i32 {
        debug_assert!(self.d > 0);
        ((n as u128 * self.m as u128) >> 63) as i32
    }

    #[inline(always)]
    pub const fn div_abs(self, v: i32) -> i32 { self.div_u31(v.unsigned_abs()) }

    #[inline(always)]
    pub const fn div_signed(self, v: i32) -> i32 {
        let q = self.div_u31(v.unsigned_abs());
        if v < 0 { -q } else { q }
    }
}

pub static RECIP63: [u64; 128] = {
    let mut t = [0u64; 128];
    let mut d = 1usize;
    while d < 128 {
        let u = d as u64;
        t[d] = ((1u64 << 63) + u - 1) / u;
        d += 1;
    }
    t
};

