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
pub const fn color_of(pc: Piece) -> Color { (pc >> 4) as usize }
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
        Some(HELD_PT[((b - 5) >> 2) as usize])
    }
}
#[inline(always)]
pub fn hand_total(h: Hand) -> u32 { held_kinds(h).map(|pt| hand_count(h, pt)).sum() }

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
