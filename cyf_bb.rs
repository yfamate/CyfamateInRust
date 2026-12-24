use std::ops::{BitAnd, BitAndAssign, BitOr, BitOrAssign, BitXor, BitXorAssign, Not};

#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
#[repr(C, align(16))]
pub struct Bb(pub [u64; 2]);

pub const P0_ALL: u64 = 0x7FFF_FFFF_FFFF_FFFF;
pub const P1_ALL: u64 = 0x3FFFF;

impl Bb {
    pub const ZERO: Bb = Bb([0, 0]);
    pub const ALL: Bb = Bb([P0_ALL, P1_ALL]);

    #[inline(always)]
    pub const fn sq(s: usize) -> Bb {
        if s < 63 { Bb([1u64 << s, 0]) } else { Bb([0, 1u64 << (s - 63)]) }
    }
    #[inline(always)]
    pub const fn or(self, o: Bb) -> Bb { Bb([self.0[0] | o.0[0], self.0[1] | o.0[1]]) }
    #[inline(always)]
    pub const fn is_empty(self) -> bool { (self.0[0] | self.0[1]) == 0 }
    #[inline(always)]
    pub const fn any(self) -> bool { (self.0[0] | self.0[1]) != 0 }
    #[inline(always)]
    pub const fn test(self, s: usize) -> bool {
        let h = (s >= 63) as usize;
        (self.0[h] >> ((s + h) & 63)) & 1 != 0
    }
    #[inline(always)]
    pub fn count(self) -> u32 { self.0[0].count_ones() + self.0[1].count_ones() }
    #[inline(always)]
    pub fn more_than_one(self) -> bool {
        let (a, b) = (self.0[0], self.0[1]);
        (a & a.wrapping_sub(1)) != 0 || (b & b.wrapping_sub(1)) != 0 || (a != 0 && b != 0)
    }
    #[inline(always)]
    pub const fn lsb(self) -> usize {
        if self.0[0] != 0 { self.0[0].trailing_zeros() as usize } else { 63 + self.0[1].trailing_zeros() as usize }
    }
    #[inline(always)]
    pub const fn andnot(self, o: Bb) -> Bb { Bb([self.0[0] & !o.0[0], self.0[1] & !o.0[1]]) }
    #[inline(always)]
    pub const fn and(self, o: Bb) -> Bb { Bb([self.0[0] & o.0[0], self.0[1] & o.0[1]]) }
    #[inline(always)]
    pub const fn pop_lsb(self) -> Bb {
        if self.0[0] != 0 { Bb([self.0[0] & (self.0[0] - 1), self.0[1]]) } else { Bb([0, self.0[1] & self.0[1].wrapping_sub(1)]) }
    }
}

pub struct BbIter(Bb);

impl Iterator for BbIter {
    type Item = usize;
    #[inline(always)]
    fn next(&mut self) -> Option<usize> {
        let p = &mut (self.0).0;
        if p[0] != 0 {
            let s = p[0].trailing_zeros() as usize;
            p[0] &= p[0] - 1;
            Some(s)
        } else if p[1] != 0 {
            let s = p[1].trailing_zeros() as usize;
            p[1] &= p[1] - 1;
            Some(63 + s)
        } else {
            None
        }
    }
}

impl IntoIterator for Bb {
    type Item = usize;
    type IntoIter = BbIter;
    #[inline(always)]
    fn into_iter(self) -> BbIter { BbIter(self) }
}

macro_rules! binop {
    ($tr:ident, $f:ident, $tra:ident, $fa:ident, $op:tt) => {
        impl $tr for Bb {
            type Output = Bb;
            #[inline(always)]
            fn $f(self, o: Bb) -> Bb { Bb([self.0[0] $op o.0[0], self.0[1] $op o.0[1]]) }
        }
        impl $tra for Bb {
            #[inline(always)]
            fn $fa(&mut self, o: Bb) { self.0[0] = self.0[0] $op o.0[0]; self.0[1] = self.0[1] $op o.0[1]; }
        }
    };
}
binop!(BitAnd, bitand, BitAndAssign, bitand_assign, &);
binop!(BitOr, bitor, BitOrAssign, bitor_assign, |);
binop!(BitXor, bitxor, BitXorAssign, bitxor_assign, ^);

impl Not for Bb {
    type Output = Bb;
    #[inline(always)]
    fn not(self) -> Bb { Bb([!self.0[0] & P0_ALL, !self.0[1] & P1_ALL]) }
}
