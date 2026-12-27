use crate::bb::Bb;
use crate::position::Position;
use crate::tables::*;
use crate::types::*;

const CK_PAWN_NOPRO: usize = 0;
const CK_PAWN_PRO: usize = 1;
const CK_LANCE: usize = 2;
const CK_KNIGHT: usize = 3;
const CK_SILVER: usize = 4;
const CK_GOLD: usize = 5;
const CK_NON_SLIDER: usize = 6;

pub static CHECK_CAND: [[[Bb; 8]; 81]; 2] = {
    let pawn = [step_table(&D_PAWN, 0), step_table(&D_PAWN, 1)];
    let knight = [step_table(&D_KNIGHT, 0), step_table(&D_KNIGHT, 1)];
    let silver = [step_table(&D_SILVER, 0), step_table(&D_SILVER, 1)];
    let gold = [step_table(&D_GOLD, 0), step_table(&D_GOLD, 1)];
    let king = step_table(&D_KING, 0);
    let zone = [rank_range(0, 2), rank_range(6, 8)];
    let mut lance = [[Bb::ZERO; 81]; 2];
    let mut bish = [Bb::ZERO; 81];
    let mut s = 0;
    while s < 81 {
        let (f, r) = ((s / 9) as i32, (s % 9) as i32);
        let mut k = 1;
        while r - k >= 0 { lance[0][s] = lance[0][s].or(Bb::sq(s - k as usize)); k += 1; }
        k = 1;
        while r + k <= 8 { lance[1][s] = lance[1][s].or(Bb::sq(s + k as usize)); k += 1; }
        let mut d = 0;
        while d < 4 {
            let (df, dr) = [(1, 1), (1, -1), (-1, 1), (-1, -1)][d];
            let (nf, nr) = (f + df, r + dr);
            if nf >= 0 && nf < 9 && nr >= 0 && nr < 9 { bish[s] = bish[s].or(Bb::sq((nf * 9 + nr) as usize)); }
            d += 1;
        }
        s += 1;
    }
    let _ = king;
    let mut t = [[[Bb::ZERO; 8]; 81]; 2];
    let mut c = 0;
    while c < 2 {
        let nc = c ^ 1;
        let enemy = zone[c];
        let mut sq = 0;
        while sq < 81 {
            let file = sq / 9;
            let rank = sq % 9;
            let b = pawn[nc][sq].andnot(enemy);
            t[c][sq][CK_PAWN_NOPRO] = if b.any() { pawn[nc][b.lsb()] } else { Bb::ZERO };
            let mut b = gold[nc][sq].and(enemy);
            let mut acc = Bb::ZERO;
            while b.any() { acc = acc.or(pawn[nc][b.lsb()]); b = b.pop_lsb(); }
            t[c][sq][CK_PAWN_PRO] = acc;
            let mut acc = lance[nc][sq];
            if enemy.test(sq) {
                if file != 0 { acc = acc.or(lance[nc][sq - 9]); }
                if file != 8 { acc = acc.or(lance[nc][sq + 9]); }
            }
            t[c][sq][CK_LANCE] = acc;
            let mut acc = Bb::ZERO;
            let mut b = knight[nc][sq];
            while b.any() { acc = acc.or(knight[nc][b.lsb()]); b = b.pop_lsb(); }
            let mut b = gold[nc][sq].and(enemy);
            while b.any() { acc = acc.or(knight[nc][b.lsb()]); b = b.pop_lsb(); }
            t[c][sq][CK_KNIGHT] = acc;
            let mut acc = Bb::ZERO;
            let mut b = silver[nc][sq];
            while b.any() { acc = acc.or(silver[nc][b.lsb()]); b = b.pop_lsb(); }
            let mut b = gold[nc][sq].and(enemy);
            while b.any() { acc = acc.or(silver[nc][b.lsb()]); b = b.pop_lsb(); }
            if rank == (if c == 0 { 3 } else { 5 }) {
                let to = file * 9 + if c == 0 { 2 } else { 6 };
                acc = acc.or(Bb::sq(to)).or(bish[to]);
                if to / 9 >= 2 { acc = acc.or(Bb::sq(to - 18)); }
                if to / 9 <= 6 { acc = acc.or(Bb::sq(to + 18)); }
            }
            if rank == 4 { acc = acc.or(knight[c][sq]); }
            t[c][sq][CK_SILVER] = acc;
            let mut acc = Bb::ZERO;
            let mut b = gold[nc][sq];
            while b.any() { acc = acc.or(gold[nc][b.lsb()]); b = b.pop_lsb(); }
            t[c][sq][CK_GOLD] = acc;
            let mut k = 0;
            while k < CK_NON_SLIDER {
                t[c][sq][k] = t[c][sq][k].andnot(Bb::sq(sq));
                k += 1;
            }
            t[c][sq][CK_NON_SLIDER] = t[c][sq][CK_GOLD]
                .or(t[c][sq][CK_KNIGHT])
                .or(t[c][sq][CK_SILVER])
                .or(t[c][sq][CK_PAWN_NOPRO])
                .or(t[c][sq][CK_PAWN_PRO]);
            sq += 1;
        }
        c += 1;
    }
    t
};

#[inline(always)]
fn cross45(sq: Square) -> Bb { at!(BISHOP_EMPTY, sq) & at!(KING_ATK, sq) }

#[inline(always)]
fn can_promote<const US: usize>(sq: Square) -> bool {
    let r = at!(RANK_OF, sq);
    if US == BLACK { r <= 2 } else { r >= 6 }
}

#[inline(always)]
fn can_promote2<const US: usize>(from: Square, to: Square) -> bool { can_promote::<US>(from) || can_promote::<US>(to) }

#[inline(always)]
fn aligned(from: Square, to: Square, ksq: Square) -> bool { at2!(LINE, ksq, from).test(to) }

#[inline(always)]
fn discovered(from: Square, to: Square, our_king: Square, our_pinned: Bb) -> bool {
    our_pinned.test(from) && !aligned(from, to, our_king)
}

#[inline(never)]
fn king_escape_move(pos: &Position, def: Color, from: Square, to: Square, avoid: Bb, slide: Bb, memo_safe: Bb) -> bool {
    let ksq = pos.king[def];
    let bb = at!(KING_ATK, ksq).andnot(avoid | at!(SQ_BB, to) | pos.by_color[def]);
    if !bb.any() {
        return false;
    }
    let known_safe = bb & memo_safe;
    for e in known_safe {
        if !on_line(e, from) {
            return true;
        }
    }
    let slide = (slide | at!(SQ_BB, to)) ^ at!(SQ_BB, ksq);
    let ex = at!(SQ_BB, from);
    for e in bb {
        if !pos.has_attacker(def ^ 1, e, slide, ex) {
            return true;
        }
    }
    false
}

#[inline(never)]
fn can_piece_capture(pos: &Position, def: Color, to: Square, pinned: Bb, slide: Bb) -> bool {
    let mut ex = pos.by_type[KING as usize];
    if pinned.any() {
        let ksq = pos.king[def];
        for p in pinned {
            if !aligned(p, to, ksq) {
                ex |= at!(SQ_BB, p);
            }
        }
    }
    pos.has_attacker(def, to, slide, ex)
}

struct DropMemo {
    known: Bb,
    safe: Bb,
    step: Bb,
    king_targets: Bb,
}

impl DropMemo {
    #[inline(always)]
    fn probe(&mut self, pos: &Position, us: Color, sq: Square) {
        if self.known.test(sq) {
            return;
        }
        let sqb = at!(SQ_BB, sq);
        self.known |= sqb;
        let t = us ^ 1;
        let bt = &pos.by_type;
        let mine = pos.by_color[us];
        let step = (at2!(PAWN_ATK, t, sq) & bt[PAWN as usize])
            | (at2!(KNIGHT_ATK, t, sq) & bt[KNIGHT as usize])
            | (at2!(SILVER_ATK, t, sq) & (bt[SILVER as usize] | bt[HDK]))
            | (at2!(GOLD_ATK, t, sq) & (bt[GOLDS] | bt[HDK]));
        if (step & mine).any() {
            self.step |= sqb;
        } else if !pos.has_slider_attacker(us, sq, pos.occ(), Bb::ZERO) {
            self.safe |= sqb;
        }
    }
    #[inline(always)]
    fn escapes(&self, to: Square, avoid: Bb) -> bool { self.safe.andnot(avoid | at!(SQ_BB, to)).any() }
    #[inline(always)]
    fn attacked(&mut self, pos: &Position, us: Color, sq: Square) -> bool {
        self.probe(pos, us, sq);
        !self.safe.test(sq)
    }
    #[inline(always)]
    fn king_escape(&mut self, pos: &Position, us: Color, to: Square, avoid: Bb) -> bool {
        let targets = self.king_targets.andnot(avoid | at!(SQ_BB, to));
        if !targets.any() {
            return false;
        }
        if (targets & self.safe).any() {
            return true;
        }
        for e in targets.andnot(self.known) {
            self.probe(pos, us, e);
            if self.safe.test(e) {
                return true;
            }
        }
        let rem = targets.andnot(self.step);
        if rem.any() {
            let occ2 = pos.occ() | at!(SQ_BB, to);
            for e in rem {
                if on_line(e, to) && !pos.has_slider_attacker(us, e, occ2, Bb::ZERO) {
                    return true;
                }
            }
        }
        false
    }
}

macro_rules! sec {
    ($g:ident, $s:expr) => {
    };
}

pub fn mate_1ply_h(pos: &Position, sup: Bb) -> Move {
    debug_assert!(!pos.in_check());
    if !KINGS && pos.king[pos.side ^ 1] >= SQ_NB {
        return MOVE_NONE;
    }
    if pos.side == BLACK { imp::<0>(pos, sup) } else { imp::<1>(pos, sup) }
}

#[inline(never)]
fn imp<const US: usize>(pos: &Position, sup: Bb) -> Move {
    let them = US ^ 1;
    let k = pos.king[them];
    let occ = pos.occ();
    let bk = pos.blk();
    let blk = bk.blockers[them];
    let dc = blk & pos.by_color[US];
    let pinned = blk & pos.by_color[them];
    let bb_drop = !occ;
    let hand = pos.hand[US];

    sec!(_g, 1);
    let king_targets = at!(KING_ATK, k).andnot(pos.by_color[them]);
    let safe0 = king_targets.andnot(sup);
    let mut memo_safe = safe0;
    if (hand >> 6) != 0 {
        let mut memo = DropMemo { known: safe0, safe: safe0, step: Bb::ZERO, king_targets };
        let mut bb_drop = bb_drop;

        if hand_count(hand, ROOK) != 0 {
            for to in at!(ROOK_EMPTY, k) & at!(KING_ATK, k) & bb_drop {
                if memo.escapes(to, at!(ROOK_EMPTY, to)) {
                    continue;
                }
                if !memo.attacked(pos, US, to) {
                    bb_drop &= !at!(SQ_BB, to);
                    continue;
                }
                if memo.king_escape(pos, US, to, at!(ROOK_EMPTY, to)) {
                    continue;
                }
                if can_piece_capture(pos, them, to, pinned, occ) {
                    continue;
                }
                return mv_drop(ROOK, to, make_piece(US, ROOK));
            }
        }

        if hand_count(hand, LANCE) != 0 && hand_count(hand, ROOK) == 0 {
            let bb = at2!(PAWN_ATK, them, k) & bb_drop;
            if bb.any() {
                let to = bb.lsb();
                if !memo.escapes(to, at2!(LANCE_EMPTY, US, to))
                    && memo.attacked(pos, US, to)
                    && !memo.king_escape(pos, US, to, at2!(LANCE_EMPTY, US, to))
                    && !can_piece_capture(pos, them, to, pinned, occ)
                {
                    return mv_drop(LANCE, to, make_piece(US, LANCE));
                }
            }
        }

        if hand_count(hand, BISHOP) != 0 {
            for to in cross45(k) & bb_drop {
                if memo.escapes(to, at!(BISHOP_EMPTY, to)) {
                    continue;
                }
                if !memo.attacked(pos, US, to) {
                    bb_drop &= !at!(SQ_BB, to);
                    continue;
                }
                if memo.king_escape(pos, US, to, at!(BISHOP_EMPTY, to)) {
                    continue;
                }
                if can_piece_capture(pos, them, to, pinned, occ) {
                    continue;
                }
                return mv_drop(BISHOP, to, make_piece(US, BISHOP));
            }
        }

        if hand_count(hand, GOLD) != 0 {
            let mut bb = at2!(GOLD_ATK, them, k) & bb_drop;
            if hand_count(hand, ROOK) != 0 {
                bb = bb.andnot(at2!(PAWN_ATK, US, k));
            }
            for to in bb {
                if memo.escapes(to, at2!(GOLD_ATK, US, to)) {
                    continue;
                }
                if !memo.attacked(pos, US, to) {
                    bb_drop &= !at!(SQ_BB, to);
                    continue;
                }
                if memo.king_escape(pos, US, to, at2!(GOLD_ATK, US, to)) {
                    continue;
                }
                if can_piece_capture(pos, them, to, pinned, occ) {
                    continue;
                }
                return mv_drop(GOLD, to, make_piece(US, GOLD));
            }
        }

        if hand_count(hand, SILVER) != 0 && !(hand_count(hand, GOLD) != 0 && hand_count(hand, BISHOP) != 0) {
            let bb = if hand_count(hand, GOLD) != 0 {
                at2!(SILVER_ATK, them, k) & bb_drop.andnot(at2!(GOLD_ATK, them, k))
            } else if hand_count(hand, BISHOP) != 0 {
                at2!(SILVER_ATK, them, k) & at2!(GOLD_ATK, them, k) & bb_drop
            } else {
                at2!(SILVER_ATK, them, k) & bb_drop
            };
            for to in bb {
                if memo.escapes(to, at2!(SILVER_ATK, US, to)) {
                    continue;
                }
                if !memo.attacked(pos, US, to) {
                    continue;
                }
                if memo.king_escape(pos, US, to, at2!(SILVER_ATK, US, to)) {
                    continue;
                }
                if can_piece_capture(pos, them, to, pinned, occ) {
                    continue;
                }
                return mv_drop(SILVER, to, make_piece(US, SILVER));
            }
        }

        if hand_count(hand, KNIGHT) != 0 && !memo.safe.any() {
            for to in at2!(KNIGHT_ATK, them, k) & bb_drop {
                if memo.king_escape(pos, US, to, Bb::ZERO) {
                    continue;
                }
                if can_piece_capture(pos, them, to, pinned, occ) {
                    continue;
                }
                return mv_drop(KNIGHT, to, make_piece(US, KNIGHT));
            }
        }
        memo_safe = memo.safe;
    }

    sec!(_g, 2);
    let bb_move = !pos.by_color[US];
    let our_pinned = bk.pinned;
    let our_king = pos.king[US];
    let king_k = at!(KING_ATK, k);
    let king_near = king_k & bb_move;
    let escapes = |from: Square, to: Square, att: Bb| memo_safe.andnot(att | at!(SQ_BB, to)).into_iter().any(|e| !on_line(e, from));
    let new_pin_of = |from: Square| if on_line(k, from) { pos.pinned_avoid(them, from) } else { pinned };

    for from in pos.pieces(US, DRAGON as usize) {
        if !((at!(ROOK_EMPTY, from) | at!(KING_ATK, from)) & king_near).any() {
            continue;
        }
        let slide = occ ^ at!(SQ_BB, from);
        let bb_check = dragon_att(from, slide) & bb_move & king_k;
        if !bb_check.any() {
            continue;
        }
        let ex = at!(SQ_BB, from);
        let mut pin_c: Option<Bb> = None;
        for to in bb_check {
            if escapes(from, to, at!(ROOK_EMPTY, to) | at!(KING_ATK, to)) {
                continue;
            }
            if !pos.has_attacker(US, to, slide, ex) {
                continue;
            }
            if discovered(from, to, our_king, our_pinned) {
                continue;
            }
            let att = if cross45(k).test(to) { dragon_att(to, slide) } else { at!(ROOK_EMPTY, to) | at!(KING_ATK, to) };
            if king_escape_move(pos, them, from, to, att, slide, memo_safe) {
                continue;
            }
            let np = *pin_c.get_or_insert_with(|| new_pin_of(from));
            if can_piece_capture(pos, them, to, np, slide) {
                continue;
            }
            return mv_normal(from, to, make_piece(US, DRAGON));
        }
    }

    for from in pos.pieces(US, ROOK as usize) {
        if !(at!(ROOK_EMPTY, from) & king_near).any() {
            continue;
        }
        let slide = occ ^ at!(SQ_BB, from);
        let bb_check = rook_att(from, slide) & bb_move & king_k;
        if !bb_check.any() {
            continue;
        }
        let ex = at!(SQ_BB, from);
        let mut pin_c: Option<Bb> = None;
        for to in bb_check {
            let pro = can_promote2::<US>(from, to);
            if !pro && !at!(ROOK_EMPTY, to).test(k) {
                continue;
            }
            if escapes(from, to, if pro { at!(ROOK_EMPTY, to) | at!(KING_ATK, to) } else { at!(ROOK_EMPTY, to) }) {
                continue;
            }
            if !pos.has_attacker(US, to, slide, ex) {
                continue;
            }
            let att = if pro {
                if cross45(k).test(to) { dragon_att(to, slide) } else { at!(ROOK_EMPTY, to) | at!(KING_ATK, to) }
            } else {
                at!(ROOK_EMPTY, to)
            };
            if !att.test(k) {
                continue;
            }
            if discovered(from, to, our_king, our_pinned) {
                continue;
            }
            if king_escape_move(pos, them, from, to, att, slide, memo_safe) {
                continue;
            }
            if !dc.test(from) {
                let np = *pin_c.get_or_insert_with(|| new_pin_of(from));
                if can_piece_capture(pos, them, to, np, slide) {
                    continue;
                }
            }
            return if pro { mv_promote(from, to, make_piece(US, DRAGON)) } else { mv_normal(from, to, make_piece(US, ROOK)) };
        }
    }

    for from in pos.pieces(US, HORSE as usize) {
        if !((at!(BISHOP_EMPTY, from) | at!(KING_ATK, from)) & king_near).any() {
            continue;
        }
        let slide = occ ^ at!(SQ_BB, from);
        let bb_check = horse_att(from, slide) & bb_move & king_k;
        if !bb_check.any() {
            continue;
        }
        let ex = at!(SQ_BB, from);
        let mut pin_c: Option<Bb> = None;
        for to in bb_check {
            if escapes(from, to, at!(BISHOP_EMPTY, to) | at!(KING_ATK, to)) {
                continue;
            }
            if !pos.has_attacker(US, to, slide, ex) {
                continue;
            }
            if discovered(from, to, our_king, our_pinned) {
                continue;
            }
            let att = at!(BISHOP_EMPTY, to) | at!(KING_ATK, to);
            if king_escape_move(pos, them, from, to, att, slide, memo_safe) {
                continue;
            }
            if !(dc.test(from) && !aligned(from, to, k)) {
                let np = *pin_c.get_or_insert_with(|| new_pin_of(from));
                if can_piece_capture(pos, them, to, np, slide) {
                    continue;
                }
            }
            return mv_normal(from, to, make_piece(US, HORSE));
        }
    }

    for from in pos.pieces(US, BISHOP as usize) {
        if !(at!(BISHOP_EMPTY, from) & king_near).any() {
            continue;
        }
        let slide = occ ^ at!(SQ_BB, from);
        let bb_check = bishop_att(from, slide) & bb_move & king_k;
        if !bb_check.any() {
            continue;
        }
        let ex = at!(SQ_BB, from);
        let mut pin_c: Option<Bb> = None;
        for to in bb_check {
            let pro = can_promote2::<US>(from, to);
            if !pro && !at!(BISHOP_EMPTY, to).test(k) {
                continue;
            }
            if escapes(from, to, if pro { at!(BISHOP_EMPTY, to) | at!(KING_ATK, to) } else { at!(BISHOP_EMPTY, to) }) {
                continue;
            }
            if !pos.has_attacker(US, to, slide, ex) {
                continue;
            }
            let att = if pro { at!(BISHOP_EMPTY, to) | at!(KING_ATK, to) } else { at!(BISHOP_EMPTY, to) };
            if !att.test(k) {
                continue;
            }
            if discovered(from, to, our_king, our_pinned) {
                continue;
            }
            if king_escape_move(pos, them, from, to, att, slide, memo_safe) {
                continue;
            }
            if !dc.test(from) {
                let np = *pin_c.get_or_insert_with(|| new_pin_of(from));
                if can_piece_capture(pos, them, to, np, slide) {
                    continue;
                }
            }
            return if pro { mv_promote(from, to, make_piece(US, HORSE)) } else { mv_normal(from, to, make_piece(US, BISHOP)) };
        }
    }

    sec!(_g, 3);
    let rank3 = if US == BLACK { 2 } else { 6 };
    for from in at2!(CHECK_CAND, US, k)[CK_LANCE] & pos.pieces(US, LANCE as usize) {
        let slide = occ ^ at!(SQ_BB, from);
        let ex = at!(SQ_BB, from);
        let bb_check = lance_att(US, from, slide) & bb_move & at2!(GOLD_ATK, them, k);
        for to in bb_check {
            let pro = can_promote::<US>(to);
            let att = if pro { at2!(GOLD_ATK, US, to) } else { at2!(LANCE_EMPTY, US, to) };
            if att.test(k)
                && pos.has_attacker(US, to, slide, ex)
                && !discovered(from, to, our_king, our_pinned)
                && !king_escape_move(pos, them, from, to, att, slide, memo_safe)
                && (dc.test(from) || !can_piece_capture(pos, them, to, pinned, slide))
            {
                return if pro { mv_promote(from, to, make_piece(US, PRO_LANCE)) } else { mv_normal(from, to, make_piece(US, LANCE)) };
            }
            if at!(RANK_OF, to) as usize == rank3 {
                let att = at2!(LANCE_EMPTY, US, to);
                if !att.test(k) {
                    continue;
                }
                if !pos.has_attacker(US, to, slide, ex) {
                    continue;
                }
                if discovered(from, to, our_king, our_pinned) {
                    continue;
                }
                if king_escape_move(pos, them, from, to, att, slide, memo_safe) {
                    continue;
                }
                if can_piece_capture(pos, them, to, pinned, slide) {
                    continue;
                }
                return mv_normal(from, to, make_piece(US, LANCE));
            }
        }
    }

    sec!(_g, 4);
    let cand = at2!(CHECK_CAND, US, k);
    let bt = &pos.by_type;
    let steps = (bt[GOLDS] | bt[SILVER as usize] | bt[KNIGHT as usize] | bt[PAWN as usize]) & pos.by_color[US];
    if !(cand[CK_NON_SLIDER] & steps).any() {
        return MOVE_NONE;
    }

    for from in cand[CK_GOLD] & pos.pieces(US, GOLDS) {
        let bb_check = at2!(GOLD_ATK, US, from) & bb_move & at2!(GOLD_ATK, them, k);
        if !bb_check.any() {
            continue;
        }
        let slide = occ ^ at!(SQ_BB, from);
        let ex = at!(SQ_BB, from);
        let mut pin_c: Option<Bb> = None;
        for to in bb_check {
            if escapes(from, to, at2!(GOLD_ATK, US, to)) {
                continue;
            }
            if !pos.has_attacker(US, to, slide, ex) {
                continue;
            }
            if discovered(from, to, our_king, our_pinned) {
                continue;
            }
            let att = at2!(GOLD_ATK, US, to);
            if king_escape_move(pos, them, from, to, att, slide, memo_safe) {
                continue;
            }
            if !(dc.test(from) && !aligned(from, to, k)) {
                let np = *pin_c.get_or_insert_with(|| new_pin_of(from));
                if can_piece_capture(pos, them, to, np, slide) {
                    continue;
                }
            }
            return mv_normal(from, to, pos.piece_on(from));
        }
    }

    for from in cand[CK_SILVER] & pos.pieces(US, SILVER as usize) {
        let bb_check = at2!(SILVER_ATK, US, from) & bb_move & king_k;
        if !bb_check.any() {
            continue;
        }
        let slide = occ ^ at!(SQ_BB, from);
        let ex = at!(SQ_BB, from);
        let dcf = dc.test(from);
        let mut pin_c: Option<Bb> = None;
        for to in bb_check {
            let att = at2!(SILVER_ATK, US, to);
            if att.test(k)
                && !escapes(from, to, att)
                && pos.has_attacker(US, to, slide, ex)
                && !discovered(from, to, our_king, our_pinned)
                && !king_escape_move(pos, them, from, to, att, slide, memo_safe)
                && ((dcf && !aligned(from, to, k)) || !can_piece_capture(pos, them, to, *pin_c.get_or_insert_with(|| new_pin_of(from)), slide))
            {
                return mv_normal(from, to, make_piece(US, SILVER));
            }
            if !can_promote2::<US>(from, to) {
                continue;
            }
            let att = at2!(GOLD_ATK, US, to);
            if !att.test(k) {
                continue;
            }
            if escapes(from, to, att) {
                continue;
            }
            if !pos.has_attacker(US, to, slide, ex) {
                continue;
            }
            if discovered(from, to, our_king, our_pinned) {
                continue;
            }
            if king_escape_move(pos, them, from, to, att, slide, memo_safe) {
                continue;
            }
            if !(dcf && !aligned(from, to, k)) {
                let np = *pin_c.get_or_insert_with(|| new_pin_of(from));
                if can_piece_capture(pos, them, to, np, slide) {
                    continue;
                }
            }
            return mv_promote(from, to, make_piece(US, PRO_SILVER));
        }
    }

    for from in cand[CK_KNIGHT] & pos.pieces(US, KNIGHT as usize) {
        let bb_check = at2!(KNIGHT_ATK, US, from) & bb_move;
        if !bb_check.any() {
            continue;
        }
        let slide = occ ^ at!(SQ_BB, from);
        let ex = at!(SQ_BB, from);
        let dcf = dc.test(from);
        let mut pin_c: Option<Bb> = None;
        for to in bb_check {
            let att = at2!(KNIGHT_ATK, US, to);
            if att.test(k) {
                if discovered(from, to, our_king, our_pinned) {
                    continue;
                }
                if king_escape_move(pos, them, from, to, att, slide, memo_safe) {
                    continue;
                }
                if !dcf && can_piece_capture(pos, them, to, *pin_c.get_or_insert_with(|| new_pin_of(from)), slide) {
                    continue;
                }
                return mv_normal(from, to, make_piece(US, KNIGHT));
            }
            if !can_promote2::<US>(from, to) {
                continue;
            }
            let att = at2!(GOLD_ATK, US, to);
            if !att.test(k) {
                continue;
            }
            if escapes(from, to, att) {
                continue;
            }
            if !pos.has_attacker(US, to, slide, ex) {
                continue;
            }
            if discovered(from, to, our_king, our_pinned) {
                continue;
            }
            if king_escape_move(pos, them, from, to, att, slide, memo_safe) {
                continue;
            }
            if !dcf && can_piece_capture(pos, them, to, *pin_c.get_or_insert_with(|| new_pin_of(from)), slide) {
                continue;
            }
            return mv_promote(from, to, make_piece(US, PRO_KNIGHT));
        }
    }

    'pawn: {
        if !(cand[CK_PAWN_NOPRO] & pos.pieces(US, PAWN as usize)).any() {
            break 'pawn;
        }
        let to = if US == BLACK { k + 1 } else { k - 1 };
        let pc = pos.piece_on(to);
        if pc != NO_PIECE && color_of(pc) != them {
            break 'pawn;
        }
        let from = if US == BLACK { to + 1 } else { to - 1 };
        if can_promote::<US>(to) {
            break 'pawn;
        }
        let slide = occ ^ at!(SQ_BB, from);
        if escapes(from, to, Bb::ZERO)
            || !pos.has_attacker(US, to, slide, at!(SQ_BB, from))
            || discovered(from, to, our_king, our_pinned)
            || king_escape_move(pos, them, from, to, Bb::ZERO, slide, memo_safe)
            || can_piece_capture(pos, them, to, pinned, slide)
        {
            break 'pawn;
        }
        return mv_normal(from, to, make_piece(US, PAWN));
    }

    for from in cand[CK_PAWN_PRO] & pos.pieces(US, PAWN as usize) {
        let to = if US == BLACK { from - 1 } else { from + 1 };
        let pc = pos.piece_on(to);
        if pc != NO_PIECE && color_of(pc) != them {
            continue;
        }
        let att = at2!(GOLD_ATK, US, to);
        if !att.test(k) {
            continue;
        }
        let slide = occ ^ at!(SQ_BB, from);
        if escapes(from, to, att) {
            continue;
        }
        if !pos.has_attacker(US, to, slide, at!(SQ_BB, from)) {
            continue;
        }
        if discovered(from, to, our_king, our_pinned) {
            continue;
        }
        if king_escape_move(pos, them, from, to, att, slide, memo_safe) {
            continue;
        }
        if can_piece_capture(pos, them, to, pinned, slide) {
            continue;
        }
        return mv_promote(from, to, make_piece(US, PRO_PAWN));
    }

    MOVE_NONE
}

