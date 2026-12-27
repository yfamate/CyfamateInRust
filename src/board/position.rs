use crate::bb::Bb;
use crate::tables::*;
use crate::types::*;
use crate::nnue::{GP_CAMP_BY_PT, GP_HAND_BY_PT};

#[derive(Clone, Copy, Default)]
pub struct State {
    pub checkers: Bb,
    pub board_key: u64,
    pub hand_key: u64,
    pub hand: Hand,
    pub plies_from_null: i32,
    pub continuous_check: [i32; 2],
    pub captured: Piece,
    pub mv: Move,
    pub gp_s: i32,
    pub pawn_key: u64,
    pub minor_key: u64,
    pub major_key: u64,
    pub nonpawn_key: [u64; 2],
    pub kz: [u64; 2],
}

#[derive(Clone, Copy, Default)]
pub struct Blk {
    pub ready: bool,
    pub pinned: Bb,
    pub blockers: [Bb; 2],
    pub pinners: [Bb; 2],
}

#[derive(Clone, Copy, Default)]
pub struct Chk {
    pub ready: bool,
    pub sq: [Bb; 16],
}

pub struct Lazy<T>(std::cell::UnsafeCell<T>);
impl<T: Copy> Clone for Lazy<T> {
    fn clone(&self) -> Self { Lazy(std::cell::UnsafeCell::new(unsafe { *self.0.get() })) }
}
impl<T: Default> Default for Lazy<T> {
    fn default() -> Self { Lazy(std::cell::UnsafeCell::new(T::default())) }
}

const MINOR: [bool; 16] = [false, false, true, true, true, false, false, true, false, true, true, true, true, false, false, false];

#[inline(always)]
fn pk_xor(st: &mut State, pc: Piece, sq: Square) {
    let k = at2!(ZOB.psq, pc as usize, sq);
    let pt = type_of(pc);
    if pt == PAWN {
        st.pawn_key ^= k;
        return;
    }
    if MINOR[pt as usize] {
        st.minor_key ^= k;
    }
    if matches!(pt, BISHOP | ROOK | KING | HORSE | DRAGON) {
        st.major_key ^= k;
    }
    st.nonpawn_key[color_of(pc) & 1] ^= k;
}

impl State {
    #[inline(always)]
    pub fn key(&self) -> u64 { self.board_key ^ self.hand_key }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Rep {
    None,
    Draw,
    Lose,
    Win,
    Superior,
    Inferior,
}

pub const HAND_BORROW_MASK: u32 = HAND_FREE;
#[inline(always)]
pub const fn hand_ge(h1: Hand, h2: Hand) -> bool { h1.wrapping_sub(h2) & HAND_BORROW_MASK == 0 }

#[derive(Clone)]
pub struct Position {
    pub board: [Piece; 81],
    pub by_color: [Bb; 2],
    pub by_type: [Bb; BB_TYPES],
    pub hand: [Hand; 2],
    pub side: Color,
    pub king: [Square; 2],
    pub ply: i32,
    pub st: Box<[State]>,
    pub rep_bk: Box<[u64]>,
    pub rep_hand: Box<[Hand]>,
    pub sp: usize,
    blk: Box<[Lazy<Blk>]>,
    chk: Box<[Lazy<Chk>]>,
    rep_tri: [u64; 16],
    rep_n: i32,
    rep_root: i32,
}

pub const MAX_STATES: usize = 4096;

const COMPOSITE: [[usize; 2]; 16] = [
    [0, 0],
    [0, 0],
    [0, 0],
    [0, 0],
    [0, 0],
    [BH, 0],
    [RD, 0],
    [GOLDS, 0],
    [HDK, 0],
    [GOLDS, 0],
    [GOLDS, 0],
    [GOLDS, 0],
    [GOLDS, 0],
    [HDK, BH],
    [HDK, RD],
    [0, 0],
];

pub const STARTPOS: &str = "lnsgkgsnl/1r5b1/ppppppppp/9/9/9/PPPPPPPPP/1B5R1/LNSGKGSNL b - 1";

impl Default for Position {
    fn default() -> Self { Self::new() }
}

impl Position {
    pub fn new() -> Position {
        let mut p = Position {
            board: [NO_PIECE; 81],
            by_color: [Bb::ZERO; 2],
            by_type: [Bb::ZERO; BB_TYPES],
            hand: [0; 2],
            side: BLACK,
            king: [0; 2],
            ply: 1,
            st: vec![State::default(); MAX_STATES].into_boxed_slice(),
            rep_bk: vec![0u64; MAX_STATES].into_boxed_slice(),
            rep_hand: vec![0 as Hand; MAX_STATES].into_boxed_slice(),
            sp: 0,
            blk: (0..MAX_STATES).map(|_| Lazy::default()).collect(),
            chk: (0..MAX_STATES).map(|_| Lazy::default()).collect(),
            rep_tri: [0; 16],
            rep_n: 0,
            rep_root: -1,
        };
        p.set_sfen(STARTPOS).unwrap();
        p
    }

    pub fn copy_from(&mut self, o: &Position) {
        let n = o.sp + 1;
        (self.board, self.by_color, self.by_type, self.hand, self.side, self.king, self.ply) = (o.board, o.by_color, o.by_type, o.hand, o.side, o.king, o.ply);
        self.st[..n].copy_from_slice(&o.st[..n]);
        self.rep_bk[..n].copy_from_slice(&o.rep_bk[..n]);
        self.rep_hand[..n].copy_from_slice(&o.rep_hand[..n]);
        self.blk[..n].clone_from_slice(&o.blk[..n]);
        self.chk[..n].clone_from_slice(&o.chk[..n]);
        (self.sp, self.rep_tri, self.rep_n, self.rep_root) = (o.sp, o.rep_tri, o.rep_n, o.rep_root);
    }

    #[inline(always)]
    pub fn occ(&self) -> Bb { self.by_color[0] | self.by_color[1] }
    #[inline(always)]
    pub fn pieces(&self, c: Color, slot: usize) -> Bb {
        debug_assert!(c < 2 && slot < BB_TYPES);
        unsafe { *self.by_color.get_unchecked(c) & *self.by_type.get_unchecked(slot) }
    }
    #[inline(always)]
    pub fn state(&self) -> &State {
        debug_assert!(self.sp < MAX_STATES);
        unsafe { self.st.get_unchecked(self.sp) }
    }
    #[inline(always)]
    pub fn checkers(&self) -> Bb { self.state().checkers }
    #[inline(always)]
    pub fn blk(&self) -> &Blk {
        unsafe {
            let p = self.blk.get_unchecked(self.sp).0.get();
            if !(*p).ready {
                self.fill_blk(&mut *p);
            }
            &*p
        }
    }
    #[inline(always)]
    pub fn chk(&self) -> &Chk {
        unsafe {
            let p = self.chk.get_unchecked(self.sp).0.get();
            if !(*p).ready {
                self.fill_chk(&mut *p);
            }
            &*p
        }
    }
    #[inline(always)]
    fn reset_lazy(&mut self) {
        unsafe {
            self.blk.get_unchecked_mut(self.sp).0.get_mut().ready = false;
            self.chk.get_unchecked_mut(self.sp).0.get_mut().ready = false;
        }
    }
    #[inline(always)]
    pub fn in_check(&self) -> bool { self.state().checkers.any() }

    #[inline]
    pub fn declaration_win(&self) -> Move {
        let us = self.side;
        let ef = ZONE[us];
        if !ef.test(self.king[us]) || self.in_check() {
            return MOVE_NONE;
        }
        let mine = self.by_color[us] & ef;
        let p1 = mine.count() as u32;
        if p1 < 11 {
            return MOVE_NONE;
        }
        let p2 = (mine & (self.by_type[BH] | self.by_type[RD])).count() as u32;
        let h = self.hand[us];
        let score = p1 + p2 * 4 - 1 + hand_points(h);
        if score < if us == BLACK { 28 } else { 27 } { MOVE_NONE } else { MOVE_WIN }
    }
    #[inline(always)]
    pub fn key(&self) -> u64 { self.state().key() }
    #[inline(always)]
    pub fn tt_key(&self) -> u64 { self.key() }

    #[inline(always)]
    pub fn piece_on(&self, sq: Square) -> Piece {
        let pc = at!(self.board, sq);
        debug_assert!(pc < 32);
        unsafe { std::hint::assert_unchecked(pc < 32); }
        pc
    }
    #[inline(always)]
    fn xor_piece(&mut self, sq: Square, pc: Piece) {
        let b = at!(SQ_BB, sq);
        let pt = (pc & 15) as usize;
        self.by_color[((pc >> 4) & 1) as usize] ^= b;
        self.by_type[pt] ^= b;
        let cs = COMPOSITE[pt];
        unsafe {
            *self.by_type.get_unchecked_mut(cs[0]) ^= b;
            *self.by_type.get_unchecked_mut(cs[1]) ^= b;
        }
    }
    #[inline(always)]
    fn put(&mut self, sq: Square, pc: Piece) {
        debug_assert!(sq < 81);
        unsafe { *self.board.get_unchecked_mut(sq) = pc };
        self.xor_piece(sq, pc);
    }
    #[inline(always)]
    fn remove(&mut self, sq: Square, pc: Piece) {
        debug_assert!(sq < 81);
        unsafe { *self.board.get_unchecked_mut(sq) = NO_PIECE };
        self.xor_piece(sq, pc);
    }

    #[inline(always)]
    pub fn attackers_to(&self, c: Color, sq: Square, occ: Bb) -> Bb {
        let t = c ^ 1;
        let bt = &self.by_type;
        ((at2!(PAWN_ATK, t, sq) & bt[PAWN as usize])
            | (at2!(KNIGHT_ATK, t, sq) & bt[KNIGHT as usize])
            | (at2!(SILVER_ATK, t, sq) & bt[SILVER as usize])
            | (at2!(GOLD_ATK, t, sq) & bt[GOLDS])
            | (at!(KING_ATK, sq) & bt[HDK])
            | (lance_att(t, sq, occ) & bt[LANCE as usize])
            | (bishop_att(sq, occ) & bt[BH])
            | (rook_att(sq, occ) & bt[RD]))
            & self.by_color[c]
    }

    #[inline(always)]
    pub fn is_attacked(&self, c: Color, sq: Square, occ: Bb) -> bool {
        self.has_attacker(c, sq, occ, Bb::ZERO)
    }

    #[inline(always)]
    pub fn is_attacked_fast(&self, c: Color, sq: Square, occ: Bb) -> bool { self.has_attacker(c, sq, occ, Bb::ZERO) }

    #[inline(never)]
    pub fn has_slider_attacker(&self, c: Color, sq: Square, occ: Bb, exclude: Bb) -> bool {
        let t = c ^ 1;
        let bt = &self.by_type;
        let mine = self.by_color[c].andnot(exclude);
        let bh = at!(BISHOP_EMPTY, sq) & bt[BH] & mine;
        if bh.any() {
            let da = &at!(DIAG_A, sq);
            if ((bh.0[0] & da.m0) | (bh.0[1] & da.m1)) != 0 && diag_hits(sq, 0, occ, bh) {
                return true;
            }
            let db = &at!(DIAG_B, sq);
            if ((bh.0[0] & db.m0) | (bh.0[1] & db.m1)) != 0 && diag_hits(sq, 1, occ, bh) {
                return true;
            }
        }
        let rl = ((at!(ROOK_EMPTY, sq) & bt[RD]) | (at2!(LANCE_EMPTY, t, sq) & bt[LANCE as usize])) & mine;
        if !rl.any() {
            return false;
        }
        let f_bb = at!(FILE_BB, at!(FILE_OF, sq) as usize);
        let fl = rl & f_bb;
        if fl.any() && file_att_hits(sq, occ, fl) {
            return true;
        }
        let rk = rl.andnot(f_bb);
        rk.any() && rank_hits(sq, occ, rk)
    }

    #[inline(always)]
    pub fn has_attacker(&self, c: Color, sq: Square, occ: Bb, exclude: Bb) -> bool {
        debug_assert!(c < 2);
        unsafe { std::hint::assert_unchecked(c < 2); }
        let t = c ^ 1;
        let bt = &self.by_type;
        let mine = self.by_color[c].andnot(exclude);
        let step = (at2!(PAWN_ATK, t, sq) & bt[PAWN as usize])
            | (at2!(KNIGHT_ATK, t, sq) & bt[KNIGHT as usize])
            | (at2!(SILVER_ATK, t, sq) & (bt[SILVER as usize] | bt[HDK]))
            | (at2!(GOLD_ATK, t, sq) & (bt[GOLDS] | bt[HDK]));
        if (step & mine).any() {
            return true;
        }
        self.has_slider_attacker(c, sq, occ, exclude)
    }

    #[inline(always)]
    pub fn slider_attackers(&self, c: Color, sq: Square, occ: Bb) -> Bb {
        let bt = &self.by_type;
        ((lance_att(c ^ 1, sq, occ) & bt[LANCE as usize]) | (bishop_att(sq, occ) & bt[BH]) | (rook_att(sq, occ) & bt[RD]))
            & self.by_color[c]
    }

    pub fn pinned_avoid(&self, c: Color, avoid: Square) -> Bb {
        let ksq = self.king[c];
        if !KINGS && ksq >= SQ_NB {
            return Bb::ZERO;
        }
        let bt = &self.by_type;
        let removed = at!(SQ_BB, avoid);
        let pinners = (((at!(ROOK_EMPTY, ksq) & bt[RD]) | (at!(BISHOP_EMPTY, ksq) & bt[BH]) | (at2!(LANCE_EMPTY, c, ksq) & bt[LANCE as usize]))
            & self.by_color[c ^ 1])
            .andnot(removed);
        let occ = self.occ().andnot(removed);
        let mut r = Bb::ZERO;
        for s in pinners {
            let b = at2!(BETWEEN, ksq, s) & occ;
            if !b.more_than_one() {
                r |= b & self.by_color[c];
            }
        }
        r
    }

    pub fn compute_keys(&self) -> (u64, u64) {
        let mut k = 0u64;
        for s in 0..81 {
            let pc = self.board[s];
            if pc != NO_PIECE {
                k ^= ZOB.psq[pc as usize][s];
            }
        }
        let mut h = 0u64;
        for c in 0..2 {
            for pt in PAWN..=GOLD {
                h = h.wrapping_add(ZOB.hand[c][pt as usize].wrapping_mul(hand_count(self.hand[c], pt) as u64));
            }
        }
        if self.side == WHITE {
            k ^= ZOB.side;
        }
        (k, h)
    }

    #[inline(always)]
    pub fn key_after(&self, m: Move) -> u64 {
        let us = self.side & 1;
        let st = self.state();
        let mut pk = st.board_key ^ ZOB.side;
        let mut ph = st.hand_key;
        let to = mv_to(m);
        if mv_is_drop(m) {
            let pt = mv_dropped(m);
            ph = ph.wrapping_sub(at2!(ZOB.hand, us, (pt & 7) as usize));
            pk ^= at2!(ZOB.psq, make_piece(us, pt) as usize, to);
        } else {
            let from = mv_from(m);
            let pc = self.piece_on(from);
            let cap = self.piece_on(to);
            if cap != NO_PIECE {
                pk ^= at2!(ZOB.psq, cap as usize, to);
                ph = ph.wrapping_add(at2!(ZOB.hand, us, (raw_type(type_of(cap)) & 7) as usize));
            }
            let npc = if mv_is_promote(m) { pc + PROMOTE } else { pc };
            pk ^= at2!(ZOB.psq, pc as usize, from) ^ at2!(ZOB.psq, npc as usize, to);
        }
        pk ^ ph
    }

    #[inline(always)]
    pub fn corr_keys_after(&self, m: Move) -> [u64; 6] {
        #[inline(always)]
        fn x(k: &mut [u64; 6], pc: Piece, sq: Square) {
            let z = at2!(ZOB.psq, pc as usize, sq);
            let pt = type_of(pc);
            if pt == PAWN {
                k[0] ^= z;
                return;
            }
            if MINOR[pt as usize] {
                k[1] ^= z;
            }
            if matches!(pt, BISHOP | ROOK | KING | HORSE | DRAGON) {
                k[5] ^= z;
            }
            k[if color_of(pc) & 1 == WHITE { 2 } else { 3 }] ^= z;
        }
        let us = self.side & 1;
        let st = self.state();
        let mut k = [st.pawn_key, st.minor_key, st.nonpawn_key[WHITE], st.nonpawn_key[BLACK], st.hand_key, st.major_key];
        let to = mv_to(m);
        if mv_is_drop(m) {
            let pt = mv_dropped(m);
            k[4] = k[4].wrapping_sub(at2!(ZOB.hand, us, (pt & 7) as usize));
            x(&mut k, make_piece(us, pt), to);
        } else {
            let from = mv_from(m);
            let pc = self.piece_on(from);
            let cap = self.piece_on(to);
            if cap != NO_PIECE {
                k[4] = k[4].wrapping_add(at2!(ZOB.hand, us, (raw_type(type_of(cap)) & 7) as usize));
                x(&mut k, cap, to);
            }
            x(&mut k, pc, from);
            x(&mut k, if mv_is_promote(m) { pc + PROMOTE } else { pc }, to);
        }
        k
    }

    #[inline(always)]
    pub fn kz_key_of(&self, c: Color) -> u64 {
        let k = self.king[c];
        let mut h = (k as u64 + 1).wrapping_mul(0x9E37_79B9_7F4A_7C15);
        let near = if KINGS || k < SQ_NB { crate::tables::KING_ATK[k] } else { Bb::ZERO };
        for s in near & self.by_color[c] {
            h = (h ^ (((self.piece_on(s) as u64) << 8) | s as u64)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
            h ^= h >> 29;
        }
        h ^ (h >> 32)
    }

    #[inline(always)]
    pub fn kz_key(&self) -> u64 {
        let c = self.side & 1;
        debug_assert_eq!(self.state().kz[c], self.kz_key_of(c));
        self.state().kz[c]
    }

    #[inline(always)]
    pub fn corr_keys(&self) -> [u64; 6] {
        let st = self.state();
        [st.pawn_key, st.minor_key, st.nonpawn_key[WHITE], st.nonpawn_key[BLACK], st.hand_key, st.major_key]
    }

    pub fn do_move(&mut self, m: Move) { self.do_move_gc(m, true) }

    pub fn do_move_gc(&mut self, m: Move, gc: bool) {
        debug_assert!(gc || !self.gives_check(m));
        let us = self.side & 1;
        let them = us ^ 1;
        let to = mv_to(m);
        let prev = *self.state();
        let mut key = prev.board_key ^ ZOB.side;
        let mut hk = prev.hand_key;
        let mut captured = NO_PIECE;
        let mut gs = prev.gp_s;
        if mv_is_drop(m) {
            let pt = mv_dropped(m);
            gs = gs.wrapping_sub(unsafe { debug_assert!((pt as usize) < 16); *GP_HAND_BY_PT.get_unchecked(pt as usize) });
            if ZONE[us].test(to) {
                gs = gs.wrapping_add(unsafe { debug_assert!((pt as usize) < 16); *GP_CAMP_BY_PT.get_unchecked(pt as usize) });
            }
            let pc = make_piece(us, pt);
            self.hand[us] -= hand_one(pt);
            hk = hk.wrapping_sub(at2!(ZOB.hand, us, (pt & 7) as usize));
            self.put(to, pc);
            key ^= at2!(ZOB.psq, pc as usize, to);
        } else {
            let from = mv_from(m);
            let pc = self.piece_on(from);
            captured = self.piece_on(to);
            if captured != NO_PIECE {
                self.remove(to, captured);
                key ^= at2!(ZOB.psq, captured as usize, to);
                let raw = raw_type(type_of(captured));
                if ZONE[them].test(to) {
                    gs = gs.wrapping_sub(unsafe { debug_assert!((type_of(captured) as usize) < 16); *GP_CAMP_BY_PT.get_unchecked(type_of(captured) as usize) });
                }
                gs = gs.wrapping_add(unsafe { debug_assert!((raw as usize) < 16); *GP_HAND_BY_PT.get_unchecked(raw as usize) });
                self.hand[us] += hand_one(raw);
                hk = hk.wrapping_add(at2!(ZOB.hand, us, (raw & 7) as usize));
            }
            self.remove(from, pc);
            key ^= at2!(ZOB.psq, pc as usize, from);
            let npc = if mv_is_promote(m) { pc + PROMOTE } else { pc };
            if ZONE[us].test(from) {
                gs = gs.wrapping_sub(unsafe { debug_assert!((type_of(pc) as usize) < 16); *GP_CAMP_BY_PT.get_unchecked(type_of(pc) as usize) });
            }
            if ZONE[us].test(to) {
                gs = gs.wrapping_add(unsafe { debug_assert!((type_of(npc) as usize) < 16); *GP_CAMP_BY_PT.get_unchecked(type_of(npc) as usize) });
            }
            self.put(to, npc);
            key ^= at2!(ZOB.psq, npc as usize, to);
            if type_of(pc) == KING {
                self.king[us] = to;
            }
        }
        self.side = them;
        self.ply += 1;
        let occ = self.occ();
        let k = self.king[them];
        let npc = self.piece_on(to);
        let mut checkers = Bb::ZERO;
        if gc {
            if attacks(type_of(npc), us, to, occ).test(k) {
                checkers = at!(SQ_BB, to);
            }
            if !mv_is_drop(m) && on_line(k, mv_from(m)) {
                checkers |= self.slider_attackers(us, k, occ);
            }
        }
        let hand = self.hand[them];
        self.sp += 1;
        debug_assert!(self.sp < MAX_STATES);
        let ns = unsafe { self.st.get_unchecked_mut(self.sp) };
        ns.checkers = checkers;
        ns.board_key = key;
        ns.hand_key = hk;
        ns.hand = hand;
        ns.plies_from_null = prev.plies_from_null + 1;
        ns.continuous_check[us] = if checkers.any() { prev.continuous_check[us] + 2 } else { 0 };
        ns.continuous_check[them] = prev.continuous_check[them];
        ns.captured = captured;
        ns.mv = m;
        ns.gp_s = gs;
        let mut pawn_k = prev.pawn_key;
        let mut minor_k = prev.minor_key;
        let mut major_k = prev.major_key;
        let mut np_k = prev.nonpawn_key;
        #[inline(always)]
        fn pk_xor_reg(pawn_k: &mut u64, minor_k: &mut u64, major_k: &mut u64, np_k: &mut [u64; 2], pc: Piece, sq: Square) {
            let k = at2!(ZOB.psq, pc as usize, sq);
            let pt = type_of(pc);
            if pt == PAWN {
                *pawn_k ^= k;
                return;
            }
            if MINOR[pt as usize] {
                *minor_k ^= k;
            }
            if matches!(pt, BISHOP | ROOK | KING | HORSE | DRAGON) {
                *major_k ^= k;
            }
            let w = (color_of(pc) as u64 & 1).wrapping_neg();
            np_k[0] ^= k & !w;
            np_k[1] ^= k & w;
        }
        if mv_is_drop(m) {
            pk_xor_reg(&mut pawn_k, &mut minor_k, &mut major_k, &mut np_k, npc, to);
        } else {
            if captured != NO_PIECE {
                pk_xor_reg(&mut pawn_k, &mut minor_k, &mut major_k, &mut np_k, captured, to);
            }
            let opc = if mv_is_promote(m) { npc - PROMOTE } else { npc };
            pk_xor_reg(&mut pawn_k, &mut minor_k, &mut major_k, &mut np_k, opc, mv_from(m));
            pk_xor_reg(&mut pawn_k, &mut minor_k, &mut major_k, &mut np_k, npc, to);
        }
        ns.pawn_key = pawn_k;
        ns.minor_key = minor_k;
        ns.major_key = major_k;
        ns.nonpawn_key = np_k;
        unsafe {
            *self.rep_bk.get_unchecked_mut(self.sp) = key;
            *self.rep_hand.get_unchecked_mut(self.sp) = hand;
        }
        let us_k = self.king[us];
        let them_k = self.king[them];
        let to_bb = at!(SQ_BB, to);
        let us_chg = if mv_is_drop(m) {
            (KINGS || us_k < SQ_NB) && (KING_ATK[us_k] & to_bb).any()
        } else {
            type_of(npc) == KING || ((KINGS || us_k < SQ_NB) && (KING_ATK[us_k] & (to_bb | at!(SQ_BB, mv_from(m)))).any())
        };
        let them_chg = captured != NO_PIECE && (KINGS || them_k < SQ_NB) && (KING_ATK[them_k] & to_bb).any();
        let kz_u = if us_chg { self.kz_key_of(us) } else { prev.kz[us] };
        let kz_t = if them_chg { self.kz_key_of(them) } else { prev.kz[them] };
        unsafe {
            let ns2 = self.st.get_unchecked_mut(self.sp);
            ns2.kz[us] = kz_u;
            ns2.kz[them] = kz_t;
        }
        self.reset_lazy();
    }

    pub fn do_null_move(&mut self) {
        debug_assert!(!self.in_check());
        let prev = *self.state();
        let them = (self.side ^ 1) & 1;
        let us = self.side & 1;
        self.side = them;
        let mut ns = prev;
        ns.checkers = Bb::ZERO;
        ns.board_key = prev.board_key ^ ZOB.side;
        ns.hand = self.hand[them];
        ns.plies_from_null = 0;
        ns.continuous_check[us] = 0;
        ns.captured = NO_PIECE;
        ns.mv = MOVE_NULL;
        self.sp += 1;
        unsafe {
            *self.st.get_unchecked_mut(self.sp) = ns;
            *self.rep_bk.get_unchecked_mut(self.sp) = ns.board_key;
            *self.rep_hand.get_unchecked_mut(self.sp) = ns.hand;
        }
        self.reset_lazy();
    }

    pub fn undo_null_move(&mut self) {
        self.sp -= 1;
        self.side ^= 1;
    }

    pub fn bind_repetition_root(&mut self) {
        let pfn = self.state().plies_from_null as usize;
        let keys: Vec<u64> = (0..=pfn).map(|k| self.st[self.sp - k].key()).collect();
        self.rep_n = 0;
        for (a, &k) in keys.iter().enumerate() {
            if keys[..a].contains(&k) || keys.iter().filter(|&&x| x == k).count() < 3 {
                continue;
            }
            if self.rep_n as usize == self.rep_tri.len() {
                self.rep_n = -1;
                break;
            }
            self.rep_tri[self.rep_n as usize] = k;
            self.rep_n += 1;
        }
        self.rep_root = self.ply;
    }

    pub fn is_repetition(&self, ply: i32) -> Rep {
        let st = self.state();
        let pfn = st.plies_from_null;
        let table_ok = self.rep_root >= 0 && ply == self.ply - self.rep_root;
        let walk = !table_ok || self.rep_n < 0 || self.rep_tri[..self.rep_n as usize].contains(&st.key());
        if !walk {
            let end = pfn.min(16).min(ply - 1);
            if end < 4 {
                return Rep::None;
            }
            let bk = st.board_key;
            let rp = self.rep_bk.as_ptr();
            let sp = self.sp;
            let end_u = end as usize;
            let mut i = 4usize;
            while i <= end_u {
                if unsafe { *rp.add(sp - i) } == bk {
                    let stp = unsafe { self.st.get_unchecked(sp - i) };
                    let h = st.hand;
                    if stp.hand == h {
                        let ii = i as i32;
                        if ii <= st.continuous_check[self.side] {
                            return Rep::Lose;
                        }
                        if ii <= st.continuous_check[self.side ^ 1] {
                            return Rep::Win;
                        }
                        return Rep::Draw;
                    }
                    if hand_ge(h, stp.hand) {
                        return Rep::Superior;
                    }
                    if hand_ge(stp.hand, h) {
                        return Rep::Inferior;
                    }
                }
                i += 2;
            }
            return Rep::None;
        }
        let mut end = pfn;
        if ply > end {
            end = end.min(16);
        }
        if end < 4 {
            return Rep::None;
        }
        let bk = st.board_key;
        let h = st.hand;
        let rp = self.rep_bk.as_ptr();
        let sp = self.sp;
        let mut hist = 0;
        let mut i = 4;
        while i <= end {
            let historical = i >= ply;
            if (historical || i <= 16) && unsafe { *rp.add(sp - i as usize) } == bk {
                let stp = unsafe { self.st.get_unchecked(sp - i as usize) };
                if stp.hand == h {
                    hist += historical as i32;
                    if !historical || hist >= 3 {
                        if i <= st.continuous_check[self.side] {
                            return Rep::Lose;
                        }
                        if i <= st.continuous_check[self.side ^ 1] {
                            return Rep::Win;
                        }
                        return Rep::Draw;
                    }
                } else if !historical {
                    if hand_ge(h, stp.hand) {
                        return Rep::Superior;
                    }
                    if hand_ge(stp.hand, h) {
                        return Rep::Inferior;
                    }
                }
            }
            i += 2;
        }
        Rep::None
    }

    pub fn undo_move(&mut self, m: Move) {
        let st = *self.state();
        self.sp -= 1;
        let us = (self.side ^ 1) & 1;
        self.side = us;
        self.ply -= 1;
        let to = mv_to(m);
        if mv_is_drop(m) {
            let pt = mv_dropped(m);
            self.remove(to, make_piece(us, pt));
            self.hand[us] += hand_one(pt);
        } else {
            let from = mv_from(m);
            let npc = self.piece_on(to);
            self.remove(to, npc);
            let pc = if mv_is_promote(m) { npc - PROMOTE } else { npc };
            self.put(from, pc);
            if type_of(pc) == KING {
                self.king[us] = from;
            }
            if st.captured != NO_PIECE {
                self.put(to, st.captured);
                self.hand[us] -= hand_one(raw_type(type_of(st.captured)));
            }
        }
    }

    pub fn set_sfen(&mut self, s: &str) -> Result<(), String> {
        const LIMIT: [u32; 9] = [0, 18, 4, 4, 4, 2, 2, 4, 2];
        let s = s.trim();
        let s = if s == "startpos" { STARTPOS } else { s.strip_prefix("sfen ").unwrap_or(s).trim() };
        let mut it = s.split_whitespace();
        let board = it.next().ok_or("no board")?;
        let side = match it.next().unwrap_or("b") {
            "b" => BLACK,
            "w" => WHITE,
            x => return Err(format!("bad side {x}")),
        };
        let hand = it.next().unwrap_or("-");
        let ply = it.next().unwrap_or("");

        let mut stock = [0u32; 9];
        let mut kings = [0u32; 2];
        let mut cells = [NO_PIECE; 81];
        let (mut f, mut r) = (8i32, 0i32);
        let mut promo = false;
        for ch in board.chars() {
            match ch {
                '/' => {
                    if f != -1 || r == 8 || promo {
                        return Err("rank ended early".into());
                    }
                    r += 1;
                    f = 8;
                }
                '1'..='9' => {
                    let n = ch as i32 - '0' as i32;
                    if promo || f - n < -1 {
                        return Err("bad skip".into());
                    }
                    f -= n;
                }
                '+' => {
                    if promo {
                        return Err("double +".into());
                    }
                    promo = true;
                }
                _ => {
                    let pt = piece_type_of_char(ch.to_ascii_uppercase()).ok_or(format!("bad piece {ch}"))?;
                    let c = if ch.is_ascii_uppercase() { BLACK } else { WHITE };
                    if f < 0 {
                        return Err("board overflow".into());
                    }
                    if promo && (pt == GOLD || pt == KING) {
                        return Err(format!("bad promoted piece +{ch}"));
                    }
                    if pt == KING {
                        kings[c] += 1;
                    }
                    stock[pt as usize] += 1;
                    if stock[pt as usize] > LIMIT[pt as usize] {
                        return Err(format!("piece stock exceeded {ch}"));
                    }
                    cells[(f * 9 + r) as usize] = make_piece(c, if promo { pt + PROMOTE } else { pt });
                    promo = false;
                    f -= 1;
                }
            }
        }
        if r != 8 || f != -1 || promo {
            return Err("board ended early".into());
        }
        debug_assert!(kings[0] <= 1 && kings[1] <= 1);
        if KINGS && (kings[0] == 0 || kings[1] == 0) {
            return Err("missing king (this build plays positions with both kings only)".into());
        }
        let mut hands: [Hand; 2] = [0; 2];
        if hand != "-" {
            let mut seen = [[false; 8]; 2];
            let mut n = 0u32;
            for ch in hand.chars() {
                if let Some(d) = ch.to_digit(10) {
                    if (n == 0 && d == 0) || n * 10 + d > 18 {
                        return Err("bad hand count".into());
                    }
                    n = n * 10 + d;
                    continue;
                }
                let pt = piece_type_of_char(ch.to_ascii_uppercase()).filter(|&p| p != KING).ok_or(format!("bad hand {ch}"))?;
                let c = if ch.is_ascii_uppercase() { BLACK } else { WHITE };
                if std::mem::replace(&mut seen[c][pt as usize], true) {
                    return Err(format!("duplicate hand piece {ch}"));
                }
                let k = n.max(1);
                stock[pt as usize] += k;
                if stock[pt as usize] > LIMIT[pt as usize] {
                    return Err(format!("piece stock exceeded {ch}"));
                }
                hands[c] += hand_one(pt) * k;
                n = 0;
            }
            if n != 0 {
                return Err("hand count without piece".into());
            }
        }

        self.board = [NO_PIECE; 81];
        self.by_color = [Bb::ZERO; 2];
        self.by_type = [Bb::ZERO; BB_TYPES];
        self.king = [SQ_NB; 2];
        for (sq, &pc) in cells.iter().enumerate() {
            if pc != NO_PIECE {
                self.put(sq, pc);
                if type_of(pc) == KING {
                    self.king[color_of(pc)] = sq;
                }
            }
        }
        self.side = side;
        self.hand = hands;
        self.ply = {
            let t = ply.as_bytes();
            let sg = usize::from(matches!(t.first(), Some(b'+' | b'-')));
            let nd = t[sg..].iter().take_while(|c| c.is_ascii_digit()).count();
            ply[..sg + nd].parse::<i64>().map_or(if nd > 0 { if t[0] == b'-' { i32::MIN } else { i32::MAX } } else { 0 }, |v| v.clamp(i32::MIN as i64, i32::MAX as i64) as i32)
        };
        self.sp = 0;
        self.rep_root = -1;
        let us = self.side;
        let occ = self.occ();
        let checkers = if self.king[us] < SQ_NB { self.attackers_to(us ^ 1, self.king[us], occ) } else { Bb::ZERO };
        let (board_key, hand_key) = self.compute_keys();
        let mut ns = State {
            checkers,
            board_key,
            hand_key,
            hand: self.hand[us],
            captured: NO_PIECE,
            mv: MOVE_NONE,
            gp_s: crate::nnue::Gp::gp_s(self),
            pawn_key: ZOB.no_pawns,
            ..Default::default()
        };
        for sq in occ {
            pk_xor(&mut ns, self.board[sq], sq);
        }
        ns.kz = [self.kz_key_of(0), self.kz_key_of(1)];
        self.st[0] = ns;
        self.rep_bk[0] = board_key;
        self.rep_hand[0] = ns.hand;
        self.reset_lazy();
        Ok(())
    }

    pub fn unplayable(&self) -> Option<&'static str> {
        let us = self.side;
        if (KINGS || self.king[us ^ 1] < SQ_NB) && self.is_attacked(us, self.king[us ^ 1], self.occ()) {
            return Some("side to move can capture the king");
        }
        for c in [BLACK, WHITE] {
            for sq in 0..81 {
                let pc = self.board[sq];
                if pc == NO_PIECE || color_of(pc) != c {
                    continue;
                }
                let (pt, r) = (type_of(pc), sq % 9);
                let far = if c == BLACK { r } else { 8 - r };
                if ((pt == PAWN || pt == LANCE) && far == 0) || (pt == KNIGHT && far <= 1) {
                    return Some("a piece with no move (pawn / lance on the last rank or knight on the last 2)");
                }
            }
            for f in 0..9 {
                if (0..9).filter(|&r| self.board[f * 9 + r] == make_piece(c, PAWN)).count() > 1 {
                    return Some("two pawns on one file");
                }
            }
        }
        None
    }

    pub fn sfen(&self) -> String {
        let mut out = String::new();
        for r in 0..9 {
            let mut empty = 0;
            for f in (0..9).rev() {
                let pc = self.board[f * 9 + r];
                if pc == NO_PIECE {
                    empty += 1;
                    continue;
                }
                if empty > 0 {
                    out.push_str(&empty.to_string());
                    empty = 0;
                }
                let mut pt = type_of(pc);
                if pt > KING {
                    out.push('+');
                    pt -= PROMOTE;
                }
                let ch = PIECE_CHARS[pt as usize] as char;
                out.push(if color_of(pc) == BLACK { ch } else { ch.to_ascii_lowercase() });
            }
            if empty > 0 {
                out.push_str(&empty.to_string());
            }
            if r < 8 {
                out.push('/');
            }
        }
        out.push_str(if self.side == BLACK { " b " } else { " w " });
        let mut h = String::new();
        for c in 0..2 {
            for pt in [ROOK, BISHOP, GOLD, SILVER, KNIGHT, LANCE, PAWN] {
                let n = hand_count(self.hand[c], pt);
                if n == 0 {
                    continue;
                }
                if n > 1 {
                    h.push_str(&n.to_string());
                }
                let ch = PIECE_CHARS[pt as usize] as char;
                h.push(if c == BLACK { ch } else { ch.to_ascii_lowercase() });
            }
        }
        out.push_str(if h.is_empty() { "-" } else { &h });
        out.push_str(&format!(" {}", self.ply));
        out
    }
}

pub fn sfen_check(s: &str) -> Result<(), String> {
    const LIMIT: [i32; 9] = [0, 18, 4, 4, 4, 2, 2, 4, 2];
    const BW: &[u8] = b" PLNSBRGK        plnsbrgk";
    let e = |m: &str| Err(format!("Invalid SFEN. {m}"));
    let sp = |c: u8| matches!(c, b' ' | b'\t'..=b'\r');
    let b = s.as_bytes();
    let mut i = 0usize;
    let (mut f, mut r, mut promote) = (8i32, 0i32, false);
    let mut cnt = [0i32; 9];
    let mut kings = [0i32; 2];
    loop {
        let Some(&t) = b.get(i) else { return e("Unexpected end of stream.") };
        i += 1;
        if sp(t) {
            break;
        }
        if t.is_ascii_digit() {
            let skip = (t - b'0') as i32;
            if !(1..=9).contains(&skip) {
                return e("Invalid number of squares to skip.");
            }
            if f - skip < -1 {
                return e("Invalid file reached.");
            }
            if promote {
                return e("Unexpected promoted marker.");
            }
            f -= skip;
        } else if t == b'/' {
            if f != -1 {
                return e("Trying to end rank when not at the end of it.");
            }
            if r == 8 {
                return e("Invalid rank reached.");
            }
            if promote {
                return e("Unexpected promoted marker.");
            }
            f = 8;
            r += 1;
        } else if t == b'+' {
            if promote {
                return e("Unexpected promoted marker.");
            }
            promote = true;
        } else if let Some(idx) = BW.iter().position(|&c| c == t) {
            if !(0..9).contains(&f) || !(0..9).contains(&r) {
                return e("Invalid file reached.");
            }
            let (c, pt) = (idx / 16, idx % 16);
            if promote && (pt == 7 || pt == 8) {
                return e("Invalid promoted piece.");
            }
            if pt == 8 {
                kings[c] += 1;
                if kings[c] > 1 {
                    return e("Duplicate king.");
                }
            }
            cnt[pt] += 1;
            if cnt[pt] > LIMIT[pt] {
                return e("Piece stock exceeded.");
            }
            f -= 1;
            promote = false;
        } else {
            return e(&format!("Invalid piece: {}", t as char));
        }
    }
    if r != 8 || f != -1 {
        return e("Board state encoding ended but cursor not at end.");
    }
    if promote {
        return e("Unexpected promoted marker.");
    }
    let Some(&t) = b.get(i) else { return e("Unexpected end of stream.") };
    i += 1;
    if t != b'b' && t != b'w' {
        return e(&format!("Invalid side to move: {}", t as char));
    }
    match b.get(i) {
        Some(&t) if sp(t) => i += 1,
        _ => return e("Expected whitespace after side to move."),
    }
    let (mut ct, mut read, mut any) = (0i32, false, false);
    let mut seen = [[false; 9]; 2];
    loop {
        let Some(&t) = b.get(i) else {
            if read {
                break;
            }
            return e("Unexpected end of stream.");
        };
        i += 1;
        read = true;
        if sp(t) {
            break;
        }
        if t == b'-' {
            if ct != 0 || any || b.get(i).is_some_and(|&c| !sp(c)) {
                return e("Invalid empty hand marker.");
            }
            break;
        }
        if t.is_ascii_digit() {
            let d = (t - b'0') as i32;
            if (ct == 0 && t == b'0') || ct > (18 - d) / 10 {
                return e("Invalid hand count.");
            }
            ct = d + ct * 10;
        } else if let Some(idx) = BW.iter().position(|&c| c == t) {
            ct = ct.max(1);
            let (c, pt) = (idx / 16, idx % 16);
            if !(1..8).contains(&pt) {
                return e(&format!("Invalid hand piece: {}", t as char));
            }
            if std::mem::replace(&mut seen[c][pt], true) {
                return e("Duplicate hand piece token.");
            }
            any = true;
            if ct > LIMIT[pt] - cnt[pt] {
                return e("Piece stock exceeded.");
            }
            cnt[pt] += ct;
            ct = 0;
        } else {
            return e(&format!("Invalid hand piece: {}", t as char));
        }
    }
    if ct != 0 {
        return e("Missing hand piece after count.");
    }
    Ok(())
}

fn piece_type_of_char(ch: char) -> Option<u8> {
    Some(match ch {
        'P' => PAWN,
        'L' => LANCE,
        'N' => KNIGHT,
        'S' => SILVER,
        'B' => BISHOP,
        'R' => ROOK,
        'G' => GOLD,
        'K' => KING,
        _ => return None,
    })
}

#[allow(dead_code)]
#[inline(always)]
fn see_gather_scalar(board: &[Piece; 81], ri: &[u8; 64], rr: &mut [u8; 64]) -> (u64, u64, u64) {
    let t = &RAYSEE;
    let (mut o, mut a0, mut w) = (0u64, 0u64, 0u64);
    for s in 0..64 {
        let q = ri[s] as usize;
        let pc = if q < 81 { board[q] } else { 0 };
        rr[s] = pc;
        if pc != 0 {
            o |= 1 << s;
            if pc & 16 != 0 {
                w |= 1 << s;
            }
        }
        let rev = t.revv[s];
        if (s & 7 == 0 && t.nearv[pc as usize] & rev != 0) || t.slidev[pc as usize] & rev != 0 {
            a0 |= 1 << s;
        }
    }
    (o, a0, w)
}

#[cfg(all(target_arch = "x86_64", target_feature = "avx2"))]
#[allow(dead_code)]
#[inline(always)]
unsafe fn see_gather_avx2(board: &[Piece; 81], ri: &[u8; 64], rr: &mut [u8; 64]) -> (u64, u64, u64) {
    use std::arch::x86_64::*;
    let t = &RAYSEE;
    let bp = board.as_ptr() as *const u8;
    let c0 = _mm256_broadcastsi128_si256(_mm_loadu_si128(bp as *const __m128i));
    let c1 = _mm256_broadcastsi128_si256(_mm_loadu_si128(bp.add(16) as *const __m128i));
    let c2 = _mm256_broadcastsi128_si256(_mm_loadu_si128(bp.add(32) as *const __m128i));
    let c3 = _mm256_broadcastsi128_si256(_mm_loadu_si128(bp.add(48) as *const __m128i));
    let c4 = _mm256_broadcastsi128_si256(_mm_loadu_si128(bp.add(64) as *const __m128i));
    let b80 = _mm256_set1_epi8(*bp.add(80) as i8);
    let vn0 = _mm256_broadcastsi128_si256(_mm_loadu_si128(t.nearv.as_ptr() as *const __m128i));
    let vn1 = _mm256_broadcastsi128_si256(_mm_loadu_si128(t.nearv.as_ptr().add(16) as *const __m128i));
    let vs0 = _mm256_broadcastsi128_si256(_mm_loadu_si128(t.slidev.as_ptr() as *const __m128i));
    let vs1 = _mm256_broadcastsi128_si256(_mm_loadu_si128(t.slidev.as_ptr().add(16) as *const __m128i));
    let z = _mm256_setzero_si256();
    let (mut o, mut a0, mut w, mut nr) = (0u64, 0u64, 0u64, 0u64);
    for h in 0..2 {
        let idx = _mm256_loadu_si256(ri.as_ptr().add(32 * h) as *const __m256i);
        let s4 = _mm256_slli_epi16::<3>(idx);
        let s5 = _mm256_slli_epi16::<2>(idx);
        let s6 = _mm256_slli_epi16::<1>(idx);
        let lo01 = _mm256_blendv_epi8(_mm256_shuffle_epi8(c0, idx), _mm256_shuffle_epi8(c1, idx), s4);
        let lo23 = _mm256_blendv_epi8(_mm256_shuffle_epi8(c2, idx), _mm256_shuffle_epi8(c3, idx), s4);
        let lo03 = _mm256_blendv_epi8(lo01, lo23, s5);
        let hi45 = _mm256_blendv_epi8(_mm256_shuffle_epi8(c4, idx), b80, s4);
        let r = _mm256_blendv_epi8(lo03, _mm256_blendv_epi8(hi45, z, s5), s6);
        _mm256_storeu_si256(rr.as_mut_ptr().add(32 * h) as *mut __m256i, r);
        let rev = _mm256_loadu_si256(t.revv.as_ptr().add(32 * h) as *const __m256i);
        let bits = |x: __m256i| (!(_mm256_movemask_epi8(_mm256_cmpeq_epi8(x, z)) as u32)) as u64;
        o |= bits(r) << (32 * h);
        let r4 = _mm256_slli_epi16::<3>(r);
        w |= (_mm256_movemask_epi8(r4) as u32 as u64) << (32 * h);
        let near = _mm256_blendv_epi8(_mm256_shuffle_epi8(vn0, r), _mm256_shuffle_epi8(vn1, r), r4);
        let slide = _mm256_blendv_epi8(_mm256_shuffle_epi8(vs0, r), _mm256_shuffle_epi8(vs1, r), r4);
        nr |= bits(_mm256_and_si256(near, rev)) << (32 * h);
        a0 |= bits(_mm256_and_si256(slide, rev)) << (32 * h);
    }
    (o, a0 | (nr & 0x0101_0101_0101_0101), w)
}

#[repr(C, align(64))]
pub struct RaySee {
    pub idx: [[u8; 64]; 81],
    pub nearv: [u8; 64],
    pub slidev: [u8; 64],
    pub revv: [u8; 64],
    pub rank: [u8; 32],
    pub pos: [[u8; 82]; 81],
    pub kn: [[u8; 4]; 81],
    pub knbb: [Bb; 81],
}

pub static RAYSEE: RaySee = {
    let mut t = RaySee { idx: [[127; 64]; 81], nearv: [0; 64], slidev: [0; 64], revv: [0; 64], rank: [0; 32], pos: [[0xFF; 82]; 81], kn: [[81; 4]; 81], knbb: [Bb::ZERO; 81] };
    let df: [i32; 8] = [0, 1, 1, 1, 0, -1, -1, -1];
    let dr: [i32; 8] = [-1, -1, 0, 1, 1, 1, 0, -1];
    let mut c = 0;
    while c < 81 {
        let f0 = (c / 9) as i32;
        let r0 = (c % 9) as i32;
        let mut d = 0;
        while d < 8 {
            let mut k = 0;
            while k < 8 {
                let f = f0 + df[d] * (k as i32 + 1);
                let r = r0 + dr[d] * (k as i32 + 1);
                if f >= 0 && f < 9 && r >= 0 && r < 9 {
                    t.idx[c][d * 8 + k] = (f * 9 + r) as u8;
                    t.pos[c][(f * 9 + r) as usize] = (d * 8 + k) as u8;
                }
                k += 1;
            }
            d += 1;
        }
        let kf = [f0 - 1, f0 + 1, f0 - 1, f0 + 1];
        let kr = [r0 + 2, r0 + 2, r0 - 2, r0 - 2];
        let mut i = 0;
        while i < 4 {
            if kf[i] >= 0 && kf[i] < 9 && kr[i] >= 0 && kr[i] < 9 {
                let q = (kf[i] * 9 + kr[i]) as usize;
                t.kn[c][i] = q as u8;
                if q < 63 {
                    t.knbb[c].0[0] |= 1 << q;
                } else {
                    t.knbb[c].0[1] |= 1 << (q - 63);
                }
            }
            i += 1;
        }
        c += 1;
    }
    let mut i = 0;
    while i < 64 {
        t.revv[i] = 1u8 << ((i / 8) ^ 4);
        i += 1;
    }
    let mut i = 1;
    while i < 32 {
        let pt = i & 15;
        let (mut st, mut sl, rk): (u32, u32, u8) = match pt {
            1 => (0x01, 0, 0),
            2 => (0, 0x01, 1),
            3 => (0, 0, 2),
            4 => (0x01 | 0x02 | 0x80 | 0x08 | 0x20, 0, 3),
            7 | 9 | 10 | 11 | 12 => (0x01 | 0x02 | 0x80 | 0x04 | 0x40 | 0x10, 0, 4),
            5 => (0, 0xAA, 5),
            6 => (0, 0x55, 7),
            13 => (0x55, 0xAA, 6),
            14 => (0xAA, 0x55, 8),
            8 => (0xFF, 0, 9),
            _ => (0, 0, 0),
        };
        let valid = pt != 0 && pt != 15;
        if valid {
            if i >> 4 != 0 {
                st = ((st << 4) | (st >> 4)) & 0xFF;
                sl = ((sl << 4) | (sl >> 4)) & 0xFF;
            }
            t.nearv[i] = (st | sl) as u8;
            t.slidev[i] = sl as u8;
            t.rank[i] = rk;
        }
        i += 1;
    }
    t
};

impl Position {
    #[inline(always)]
    pub fn slider_blockers(&self, c: Color) -> (Bb, Bb) {
        let ksq = self.king[c];
        if !KINGS && ksq >= SQ_NB {
            return (Bb::ZERO, Bb::ZERO);
        }
        let bt = &self.by_type;
        let snipers = ((at2!(LANCE_EMPTY, c, ksq) & bt[LANCE as usize]) | (at!(BISHOP_EMPTY, ksq) & bt[BH]) | (at!(ROOK_EMPTY, ksq) & bt[RD]))
            & self.by_color[c ^ 1];
        let occ = self.occ() ^ snipers;
        let mut blockers = Bb::ZERO;
        let mut pinners = Bb::ZERO;
        for s in snipers {
            let b = at2!(BETWEEN, ksq, s) & occ;
            if b.count() == 1 {
                blockers |= b;
                if (b & self.by_color[c]).any() {
                    pinners |= at!(SQ_BB, s);
                }
            }
        }
        (blockers, pinners)
    }

    #[inline(never)]
    fn fill_blk(&self, st: &mut Blk) {
        let (b0, p1) = self.slider_blockers(BLACK);
        let (b1, p0) = self.slider_blockers(WHITE);
        st.blockers = [b0, b1];
        st.pinners = [p0, p1];
        let us = self.side & 1;
        st.pinned = st.blockers[us] & self.by_color[us];
        st.ready = true;
    }

    #[inline(never)]
    fn fill_chk(&self, st: &mut Chk) {
        let them = (self.side & 1) ^ 1;
        let ksq = self.king[them];
        if !KINGS && ksq >= SQ_NB {
            st.sq = [Bb::ZERO; 16];
            st.ready = true;
            return;
        }
        let occ = self.occ();
        let bc = bishop_att(ksq, occ);
        let rc = rook_att(ksq, occ);
        let gc = at2!(GOLD_ATK, them, ksq);
        let ka = at!(KING_ATK, ksq);
        let cs = &mut st.sq;
        cs[PAWN as usize] = at2!(PAWN_ATK, them, ksq);
        cs[KNIGHT as usize] = at2!(KNIGHT_ATK, them, ksq);
        cs[SILVER as usize] = at2!(SILVER_ATK, them, ksq);
        cs[BISHOP as usize] = bc;
        cs[ROOK as usize] = rc;
        cs[GOLD as usize] = gc;
        cs[LANCE as usize] = rc & at2!(LANCE_EMPTY, them, ksq);
        cs[KING as usize] = Bb::ZERO;
        cs[PRO_PAWN as usize] = gc;
        cs[PRO_LANCE as usize] = gc;
        cs[PRO_KNIGHT as usize] = gc;
        cs[PRO_SILVER as usize] = gc;
        cs[HORSE as usize] = bc | ka;
        cs[DRAGON as usize] = rc | ka;
        st.ready = true;
    }

    #[inline(always)]
    pub fn moved_piece(m: Move) -> Piece { (m >> 16) as Piece }

    #[inline(always)]
    pub fn capture(&self, m: Move) -> bool { !mv_is_drop(m) && self.piece_on(mv_to(m)) != NO_PIECE }

    #[inline(always)]
    pub fn capture_stage(&self, m: Move) -> bool { self.capture(m) || rb_promo(m) }

    #[inline(always)]
    pub fn gives_check(&self, m: Move) -> bool {
        debug_assert!(self.side < 2);
        unsafe { std::hint::assert_unchecked(self.side < 2); }
        let to = mv_to(m);
        if self.chk().sq[(Self::moved_piece(m) & 15) as usize].test(to) {
            return true;
        }
        if mv_is_drop(m) {
            return false;
        }
        let from = mv_from(m);
        let them = (self.side ^ 1) & 1;
        self.blk().blockers[them].test(from) && !aligned(from, to, self.king[them])
    }

    #[inline(always)]
    pub fn legal(&self, m: Move) -> bool {
        if mv_is_drop(m) {
            return true;
        }
        debug_assert!(self.side < 2);
        unsafe { std::hint::assert_unchecked(self.side < 2); }
        let us = self.side;
        let from = mv_from(m);
        let to = mv_to(m);
        if from == self.king[us] {
            return !self.is_attacked(us ^ 1, to, self.occ() ^ at!(SQ_BB, from));
        }
        !self.blk().blockers[us].test(from) || aligned(from, to, self.king[us])
    }

    pub fn legal_pawn_drop(&self, us: Color, to: Square) -> bool {
        let ff = (self.pieces(us, PAWN as usize) & at!(FILE_BB, at!(FILE_OF, to) as usize)).any();
        !(ff || (at2!(PAWN_ATK, us, to).test(self.king[us ^ 1]) && crate::movegen::pawn_drop_mates(self, us, to)))
    }

    #[inline(always)]
    pub fn pseudo_legal_a(&self, m: Move, all: bool) -> bool {
        if all {
            self.pseudo_legal_s::<true>(m)
        } else {
            self.pseudo_legal_s::<false>(m)
        }
    }

    pub fn pseudo_legal_s<const ALL: bool>(&self, m: Move) -> bool {
        let us = self.side;
        let to = mv_to(m);
        let after = Self::moved_piece(m);
        if mv_is_drop(m) {
            let pr = mv_dropped(m);
            if pr < PAWN || pr > GOLD || after != make_piece(us, pr) {
                return false;
            }
            if self.piece_on(to) != NO_PIECE || hand_count(self.hand[us], pr) == 0 {
                return false;
            }
            let ch = self.checkers();
            if ch.any() {
                if ch.more_than_one() || !at2!(BETWEEN, ch.lsb(), self.king[us]).test(to) {
                    return false;
                }
            }
            if pr == PAWN && !self.legal_pawn_drop(us, to) {
                return false;
            }
        } else {
            let from = mv_from(m);
            let pc = self.piece_on(from);
            if pc == NO_PIECE || color_of(pc) != us {
                return false;
            }
            let pt = type_of(pc);
            if !attacks(pt, us, from, self.occ()).test(to) || self.by_color[us].test(to) {
                return false;
            }
            if mv_is_promote(m) {
                if pt >= GOLD || after != pc + PROMOTE {
                    return false;
                }
            } else {
                if after != pc {
                    return false;
                }
                let r = at!(RANK_OF, to);
                if ALL {
                    if (pt == PAWN || pt == LANCE) && ((us == BLACK && r == 0) || (us == WHITE && r == 8)) {
                        return false;
                    }
                } else {
                match pt {
                    PAWN => {
                        if at!(ZONE, us).test(to) {
                            return false;
                        }
                    }
                    LANCE => {
                        if (us == BLACK && r <= 1) || (us == WHITE && r >= 7) {
                            return false;
                        }
                    }
                    BISHOP | ROOK => {
                        if at!(ZONE, us).test(from) || at!(ZONE, us).test(to) {
                            return false;
                        }
                    }
                    _ => {}
                }
                }
            }
            let ch = self.checkers();
            if ch.any() && pt != KING {
                if ch.more_than_one() || !(at2!(BETWEEN, ch.lsb(), self.king[us]) | ch).test(to) {
                    return false;
                }
            }
        }
        true
    }

    #[inline(always)]
    pub fn to_move(&self, m16: u16) -> Move {
        let m = m16 as u32;
        if (m >> 7) == (m & 0x7f) {
            return m;
        }
        let to = mv_to(m);
        if to >= SQ_NB {
            return MOVE_NONE;
        }
        if mv_is_drop(m) {
            let pt = mv_dropped(m);
            if !(PAWN..=GOLD).contains(&pt) {
                return MOVE_NONE;
            }
            return m + ((make_piece(self.side, pt) as u32) << 16);
        }
        let from = mv_from(m);
        if from >= SQ_NB {
            return MOVE_NONE;
        }
        let pc = self.piece_on(from);
        if pc == NO_PIECE || color_of(pc) != self.side {
            return MOVE_NONE;
        }
        if mv_is_promote(m) {
            if type_of(pc) >= GOLD {
                return MOVE_NONE;
            }
            return m + (((pc + PROMOTE) as u32) << 16);
        }
        m + ((pc as u32) << 16)
    }

    #[inline(always)]
    pub fn see_ge(&self, m: Move, threshold: i32) -> bool { self.see_ge_t(m, threshold, Bb::ALL) }

    #[inline(always)]
    pub fn see_ge_t(&self, m: Move, threshold: i32, thr: Bb) -> bool {
        use crate::values::VAL;
        let drop = mv_is_drop(m);
        let to = mv_to(m);
        let from = if drop { SQ_NB } else { mv_from(m) };
        let pg = if mv_is_promote(m) { *unsafe { VAL.pro_diff.get_unchecked(self.piece_on(from) as usize) } } else { 0 };
        let mut swap = *unsafe { VAL.piece.get_unchecked(self.piece_on(to) as usize) } + pg - threshold;
        if swap < 0 {
            return false;
        }
        let from_pt = if drop { mv_dropped(m) } else { type_of(self.piece_on(from)) };
        swap = *unsafe { VAL.piece.get_unchecked(from_pt as usize) } + pg - swap;
        if swap <= 0 {
            return true;
        }
        if !(thr.test(to) || (!drop && thr.test(from))) {
            return true;
        }
        self.see_exchange(from, to, swap)
    }

    pub fn see_exchange(&self, from: Square, to: Square, mut swap: i32) -> bool {
        const KL: u64 = 0x0101_0101_0101_0101;
        const KH: u64 = 0x8080_8080_8080_8080;
        let t = &RAYSEE;
        let ri = &t.idx[to];
        let kn = &t.kn[to];
        #[cfg_attr(all(target_arch = "x86_64", target_feature = "avx512vbmi", target_feature = "avx512bw"), repr(C, align(64)))]
        #[cfg_attr(not(all(target_arch = "x86_64", target_feature = "avx512vbmi", target_feature = "avx512bw")), repr(C, align(16)))]
        struct R64([u8; 64]);
        let mut rr = std::mem::MaybeUninit::<R64>::uninit();
        let rr_arr: &mut [u8; 64] = unsafe { &mut *(rr.as_mut_ptr() as *mut [u8; 64]) };
        let (mut occ, att0, wh): (u64, u64, u64);
        #[cfg(all(target_arch = "x86_64", target_feature = "avx512vbmi", target_feature = "avx512bw"))]
        #[allow(unused_unsafe)]
        unsafe {
            use std::arch::x86_64::*;
            const KL: u64 = 0x0101_0101_0101_0101;
            let bd = self.board.as_ptr() as *const i8;
            let r = _mm512_permutex2var_epi8(
                _mm512_loadu_si512(bd as *const _),
                _mm512_loadu_si512(ri.as_ptr() as *const _),
                _mm512_maskz_loadu_epi8(0x1FFFF, bd.add(64)),
            );
            let vrev = _mm512_load_si512(t.revv.as_ptr() as *const _);
            occ = _mm512_test_epi8_mask(r, r);
            att0 = (_mm512_test_epi8_mask(_mm512_permutexvar_epi8(r, _mm512_load_si512(t.nearv.as_ptr() as *const _)), vrev) & KL)
                | _mm512_test_epi8_mask(_mm512_permutexvar_epi8(r, _mm512_load_si512(t.slidev.as_ptr() as *const _)), vrev);
            wh = _mm512_test_epi8_mask(r, _mm512_set1_epi8(16));
            _mm512_store_si512(rr_arr.as_mut_ptr() as *mut _, r);
        }
        #[cfg(all(target_arch = "x86_64", target_feature = "avx2", not(all(target_feature = "avx512vbmi", target_feature = "avx512bw"))))]
        {
            (occ, att0, wh) = unsafe { see_gather_avx2(&self.board, ri, rr_arr) };
        }
        #[cfg(not(any(all(target_arch = "x86_64", target_feature = "avx512vbmi", target_feature = "avx512bw"), all(target_arch = "x86_64", target_feature = "avx2"))))]
        {
            (occ, att0, wh) = see_gather_scalar(&self.board, ri, rr_arr);
        }
        let r: &[u8; 64] = unsafe { &(*rr.as_ptr()).0 };
        let p = *unsafe { t.pos.get_unchecked(to).get_unchecked(from) };
        if p < 64 {
            occ &= !(1u64 << p);
        }
        let mut kna = 0u32;
        for i in if (self.by_type[KNIGHT as usize] & *unsafe { t.knbb.get_unchecked(to) }).any() { 0..4 } else { 0..0 } {
            let q = *unsafe { kn.get_unchecked(i) } as usize;
            if q < 81 && q != from && *unsafe { self.board.get_unchecked(q) } == if i < 2 { KNIGHT } else { KNIGHT | 16 } {
                kna |= 1 << i;
            }
        }
        let mut occupied = self.occ() ^ at!(SQ_BB, from) ^ at!(SQ_BB, to);
        let mut stm = self.side;
        let mut res = 1i32;
        let st = self.blk();
        loop {
            stm ^= 1;
            let clo = occ & !((occ | KH).wrapping_sub(KL));
            let att = clo & att0;
            let cm = if stm == WHITE { wh } else { !wh };
            let mut sa = att & cm;
            let mut ka = kna & if stm == WHITE { 0xC } else { 0x3 };
            if sa == 0 && ka == 0 {
                break;
            }
            if (st.pinners[stm ^ 1] & occupied).any() {
                let blk = st.blockers[stm];
                let ks = self.king[stm];
                let mut m = sa;
                while m != 0 {
                    let s_ = ri[m.trailing_zeros() as usize] as usize;
                    if blk.test(s_) && !aligned(s_, to, ks) {
                        sa ^= m & m.wrapping_neg();
                    }
                    m &= m - 1;
                }
                let mut m = ka;
                while m != 0 {
                    if blk.test(kn[m.trailing_zeros() as usize] as usize) {
                        ka ^= m & m.wrapping_neg();
                    }
                    m &= m - 1;
                }
                if sa == 0 && ka == 0 {
                    break;
                }
            }
            res ^= 1;
            let mut best = 0xFFFFu32;
            let mut bslot = 64usize;
            let mut bkn = 4usize;
            let mut m = sa;
            while m != 0 {
                let s = m.trailing_zeros() as usize;
                let key = unsafe { ((*t.rank.get_unchecked(*r.get_unchecked(s) as usize) as u32) << 8) | *ri.get_unchecked(s) as u32 };
                if key < best {
                    best = key;
                    bslot = s;
                }
                m &= m - 1;
            }
            if ka != 0 {
                let i = ka.trailing_zeros() as usize;
                let key = (2u32 << 8) | (*unsafe { kn.get_unchecked(i) } as u32);
                if key < best {
                    best = key;
                    bkn = i;
                }
            }
            let rk = (best >> 8) as usize;
            if rk == 9 {
                let opp = (att & !cm) != 0 || (kna & if stm == WHITE { 0x3 } else { 0xC }) != 0;
                return if opp { res ^ 1 != 0 } else { res != 0 };
            }
            swap = *unsafe { crate::values::SEE_CHAIN.get_unchecked(if rk == 6 { 7 } else if rk == 7 { 6 } else { rk }) } - swap;
            if swap < res {
                break;
            }
            if bkn < 4 {
                kna &= !(1u32 << bkn);
                occupied ^= *unsafe { SQ_BB.get_unchecked(*kn.get_unchecked(bkn) as usize) };
                continue;
            }
            occ &= !(1u64 << bslot);
            occupied ^= *unsafe { SQ_BB.get_unchecked(*ri.get_unchecked(bslot) as usize) };
        }
        res != 0
    }

    #[inline(always)]
    pub fn pawn_attacks(&self, c: Color) -> Bb {
        let p = self.pieces(c, PAWN as usize).andnot(at!(RANK_LAST, c));
        if c == BLACK {
            Bb([p.0[0] >> 1, p.0[1] >> 1])
        } else {
            Bb([p.0[0] << 1, p.0[1] << 1])
        }
    }

    #[inline(always)]
    pub fn attacks_by(&self, c: Color, slot: usize) -> Bb {
        if slot == PAWN as usize {
            return self.pawn_attacks(c);
        }
        let mut a = Bb::ZERO;
        match slot {
            s if s == KNIGHT as usize => {
                for sq in self.pieces(c, KNIGHT as usize) { a |= at2!(KNIGHT_ATK, c, sq); }
            }
            s if s == SILVER as usize => {
                for sq in self.pieces(c, SILVER as usize) { a |= at2!(SILVER_ATK, c, sq); }
            }
            GOLDS => {
                for sq in self.pieces(c, GOLDS) { a |= at2!(GOLD_ATK, c, sq); }
            }
            s if s == LANCE as usize => {
                let occ = self.occ();
                for sq in self.pieces(c, LANCE as usize) { a |= lance_att(c, sq, occ); }
            }
            s if s == BISHOP as usize => {
                let occ = self.occ();
                for sq in self.pieces(c, BISHOP as usize) { a |= bishop_att(sq, occ); }
            }
            s if s == ROOK as usize => {
                let occ = self.occ();
                for sq in self.pieces(c, ROOK as usize) { a |= rook_att(sq, occ); }
            }
            HDK => {
                let occ = self.occ();
                for sq in self.pieces(c, HDK) { a |= at!(KING_ATK, sq); }
                for sq in self.pieces(c, HORSE as usize) { a |= bishop_att(sq, occ); }
                for sq in self.pieces(c, DRAGON as usize) { a |= rook_att(sq, occ); }
            }
            _ => {
                let occ = self.occ();
                for sq in self.pieces(c, slot) { a |= attacks(type_of(self.piece_on(sq)), c, sq, occ); }
            }
        }
        a
    }
}

#[inline(always)]
pub fn rb_promo(m: Move) -> bool {
    let t = ((m >> 16) & 15) as u8;
    mv_is_promote(m) && (t == HORSE || t == DRAGON)
}

