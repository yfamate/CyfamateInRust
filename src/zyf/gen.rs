#![allow(static_mut_refs, clippy::missing_safety_doc, clippy::needless_range_loop, clippy::collapsible_if, clippy::too_many_arguments)]
use crate::zyf::pos::*;

const RD8: [[i32; 2]; 8] = [[-1, 0], [1, 0], [0, -1], [0, 1], [-1, -1], [-1, 1], [1, -1], [1, 1]];
const DROP_ORDER: [i32; 7] = [PAWN, LANCE, KNIGHT, SILVER, GOLD, BISHOP, ROOK];
pub type Lines = [i8; 81];
#[inline(always)] unsafe fn on_line(k: i32, to: i32, l: i8) -> bool { let r = at!(RD8, l - 1); (rnk(to) - rnk(k)) * r[1] == (col(to) - col(k)) * r[0] }
#[inline(always)]
unsafe fn line_bb(k: i32, d: i32) -> Bb {
    let opp = if d < 4 { d ^ 1 } else { d ^ 3 };
    at!(TAB.raybb, k, d) | at!(TAB.raybb, k, opp)
}
#[inline(always)]
pub fn slides(pc: i32, d: i32, by: i32) -> bool {
    if pcolor(pc) != by { return false; }
    let t = ptype(pc);
    if d < 4 { t == ROOK || t == DRAGON || (t == LANCE && d == lance_in(by)) } else { t == BISHOP || t == HORSE }
}

impl Pos {
    #[inline(always)] pub unsafe fn sliders(&self, by: i32, d: i32) -> Bb { if d < 4 { self.rd(by) | self.lances(by) } else { self.sld(by) } }
    #[inline]
    pub unsafe fn lines(&self, k: i32, own: i32, by: i32) -> Lines {
        let mut l = [0i8; 81];
        if !crate::types::KINGS && k < 0 { return l; }
        let occ = self.occ();
        let slo = self.rd(by) | self.lances(by);
        if slo & at!(TAB.orthbb, k) != 0 {
            for d in 0..4 {
                let ray = at!(TAB.raybb, k, d);
                if slo & ray == 0 { continue; }
                let m = occ & ray;
                let c = first(m, d);
                if at!(self.occc, own) & sqbb(c) == 0 { continue; }
                let m = m & !sqbb(c);
                if m != 0 && slides(at!(self.b, first(m, d)) as i32, d, by) { atm!(l, c) = d as i8 + 1; }
            }
        }
        let sld = self.sld(by);
        if sld & at!(TAB.diagbb, k) != 0 {
            for d in 4..8 {
                let ray = at!(TAB.raybb, k, d);
                if sld & ray == 0 { continue; }
                let m = occ & ray;
                let c = first(m, d);
                if at!(self.occc, own) & sqbb(c) == 0 { continue; }
                let m = m & !sqbb(c);
                if m != 0 && slides(at!(self.b, first(m, d)) as i32, d, by) { atm!(l, c) = d as i8 + 1; }
            }
        }
        l
    }
    #[inline]
    pub unsafe fn lines_bb(&self, k: i32, own: i32, by: i32, out: &mut [std::mem::MaybeUninit<i8>; 81]) -> Bb {
        if !crate::types::KINGS && k < 0 { return 0; }
        let mut bb: Bb = 0;
        let occ = self.occ();
        let own_occ = at!(self.occc, own);
        let rd = self.rd(by);
        let ln = self.lances(by) & at!(TAB.lance_in_bb, k, by);
        let mut snipers = (rd & at!(TAB.orthbb, k)) | ln;
        if snipers != 0 {
            let direct = orth_att_masked(k, occ, snipers);
            snipers &= !direct;
            for sq in Sqs(snipers) {
                let btw = at!(TAB.between, k, sq) & occ;
                if btw != 0 && (btw & (btw - 1)) == 0 && (btw & own_occ) != 0 {
                    let c = lsb(btw);
                    bb |= btw;
                    let d = if c < k { if (k - c) < 9 { 2 } else { 0 } } else if (c - k) < 9 { 3 } else { 1 };
                    out.get_unchecked_mut(c as usize).write(d + 1);
                }
            }
        }
        let bh = self.sld(by);
        let mut dsnipers = bh & at!(TAB.diagbb, k);
        if dsnipers != 0 {
            let direct = diag_att(k, occ) & dsnipers;
            dsnipers &= !direct;
            for sq in Sqs(dsnipers) {
                let btw = at!(TAB.between, k, sq) & occ;
                if btw != 0 && (btw & (btw - 1)) == 0 && (btw & own_occ) != 0 {
                    let c = lsb(btw);
                    bb |= btw;
                    let dc = *COL_OF.get_unchecked(c as usize) as i32 - *COL_OF.get_unchecked(k as usize) as i32;
                    let d = if c < k { if dc < 0 { 4 } else { 5 } } else if dc < 0 { 6 } else { 7 };
                    out.get_unchecked_mut(c as usize).write(d + 1);
                }
            }
        }
        bb
    }
    #[inline] pub unsafe fn pins(&self, me: i32) -> Lines { self.lines(at!(self.ksq, me) as i32, me, me ^ 1) }
    #[inline] pub unsafe fn discs(&self, att: i32) -> Lines { self.lines(at!(self.ksq, att ^ 1) as i32, att, att) }
    #[inline(always)]
    pub unsafe fn board_legal(&self, side: i32, k: i32, from: i32, to: i32, pin: &Lines) -> bool {
        if ptype(at!(self.b, from) as i32) == KING { return self.king_move_safe(from, to, side); }
        let l = at!(pin, from);
        l == 0 || on_line(k, to, l)
    }
    #[inline(always)] pub unsafe fn type_after(&self, m: i32) -> i32 { if is_drop(m) { m_drop(m) } else { let t = ptype(at!(self.b, m_from(m)) as i32); if m_promo(m) != 0 { at!(PROMO_T, t) } else { t } } }
    #[inline(always)]
    pub unsafe fn hits(t: i32, att: i32, to: i32, r: i32, occ: Bb) -> bool {
        let rb = sqbb(r);
        if at!(TAB.mvstbb, att, t, to) & rb != 0 { return true; }
        at!(TAB.mvreach, att, t, to) & rb != 0 && (at!(TAB.between, r, to) & occ) == 0
    }
    pub unsafe fn gives_check(&self, m: i32, att: i32, dk: i32, disc: &Lines) -> bool {
        let (to, from) = (m_to(m), m_from(m));
        let mut occ = self.occ();
        if from != DROP_FROM {
            let l = at!(disc, from);
            if l != 0 && !on_line(dk, to, l) { return true; }
            occ &= !sqbb(from);
        }
        Pos::hits(self.type_after(m), att, to, dk, occ)
    }
    #[inline]
    pub unsafe fn checkers(&self, side: i32, k: i32) -> (i32, i32) {
        let by = side ^ 1;
        let mut chk = self.step_attackers_bb::<false>(k, by);
        let occ = self.occ();
        let orth_c = (self.rd(by) & at!(TAB.orthbb, k)) | (self.lances(by) & at!(TAB.lance_in_bb, k, by));
        if orth_c != 0 { chk |= orth_att_masked(k, occ, orth_c); }
        let bh = self.sld(by) & at!(TAB.diagbb, k);
        if bh != 0 { chk |= diag_att(k, occ) & bh; }
        if chk == 0 { (0, -1) } else { (chk.count_ones() as i32, lsb(chk)) }
    }
    #[inline(always)]
    unsafe fn between(&self, k: i32, c: i32, out: &mut [i32; 8]) -> usize {
        let mut b = at!(TAB.between, k, c);
        if b == 0 { return 0; }
        let mut n = 0;
        if k < c {
            for s in Sqs(b) { *out.get_unchecked_mut(n) = s; n += 1; }
        } else {
            while b != 0 {
                let s = msb(b);
                *out.get_unchecked_mut(n) = s;
                n += 1;
                b &= !sqbb(s);
            }
        }
        n
    }
    #[inline(always)]
    unsafe fn has_mover(&self, side: i32, t: i32, k: i32, pin_bb: Bb, pin: &[std::mem::MaybeUninit<i8>; 81], occ: Bb) -> bool {
        let tp = at!(self.b, t) as i32;
        if tp != 0 && (pcolor(tp) == side || ptype(tp) == KING) { return false; }
        let mut cand = self.step_attackers_bb::<false>(t, side);
        if (cand & !pin_bb) != 0 { return true; }
        let orth_c = (self.rd(side) & at!(TAB.orthbb, t)) | (self.lances(side) & at!(TAB.lance_in_bb, t, side));
        if orth_c != 0 { cand |= orth_att_masked(t, occ, orth_c); }
        let bh = self.sld(side) & at!(TAB.diagbb, t);
        if bh != 0 { cand |= diag_att(t, occ) & bh; }
        if (cand & !pin_bb) != 0 { return true; }
        for s in Sqs(cand) {
            if on_line(k, t, pin.get_unchecked(s as usize).assume_init()) { return true; }
        }
        false
    }
    #[inline(always)]
    unsafe fn movers_emit(&self, side: i32, t: i32, k: i32, pin_bb: Bb, pin: &[std::mem::MaybeUninit<i8>; 81], occ: Bb, out: &mut Moves) {
        let tp = at!(self.b, t) as i32;
        if tp != 0 && (pcolor(tp) == side || ptype(tp) == KING) { return; }
        let free = |s: i32| pin_bb & sqbb(s) == 0 || on_line(k, t, pin.get_unchecked(s as usize).assume_init());
        for s in Sqs(self.step_attackers_bb::<false>(t, side)) {
            if free(s) { emit(s, t, ptype(at!(self.b, s) as i32), side, out); }
        }
        let mut sc: Bb = 0;
        let orth_c = (self.rd(side) & at!(TAB.orthbb, t)) | (self.lances(side) & at!(TAB.lance_in_bb, t, side));
        if orth_c != 0 { sc |= orth_att_masked(t, occ, orth_c); }
        let bh = self.sld(side) & at!(TAB.diagbb, t);
        if bh != 0 { sc |= diag_att(t, occ) & bh; }
        for s in Sqs(sc) {
            if free(s) { emit(s, t, ptype(at!(self.b, s) as i32), side, out); }
        }
    }
    #[inline(always)]
    unsafe fn king_steps(&self, side: i32, k: i32, mut f: impl FnMut(i32) -> bool) -> bool {
        let sa = self.all_step_att(side ^ 1);
        let occ = self.occ() & !sqbb(k);
        let ek = at!(self.ksq, side ^ 1) as i32;
        let forbid = at!(self.occc, side) | if ek >= 0 { sqbb(ek) } else { 0 };
        let cand = at!(TAB.mvstbb, side, KING, k) & !forbid & !sa;
        for to in Sqs(cand) {
            if !self.slide_att_occ(to, side ^ 1, occ) && f(to) { return true; }
        }
        false
    }
    #[inline(never)]
    unsafe fn legal_quiet(&self, side: i32, k: i32, out: &mut Moves) {
        let pin = self.pins(side);
        self.gen_pseudo(side, out);
        out.retain(|m| is_drop(m) || self.board_legal(side, k, m_from(m), m_to(m), &pin));
    }
    pub unsafe fn gen_legal(&self, out: &mut Moves) {
        out.n = 0;
        let side = self.side;
        let k = at!(self.ksq, side) as i32;
        let (nc, c) = if crate::types::KINGS || k >= 0 { self.checkers(side, k) } else { (0, -1) };
        if nc == 0 { return self.legal_quiet(side, k, out); }
        self.king_evasions(side, k, out);
        if nc == 1 { self.other_evasions(side, k, c, out); }
    }
    #[inline] pub unsafe fn king_evasions(&self, side: i32, k: i32, out: &mut Moves) { self.king_steps(side, k, |to| { out.push(mv(k, to, 0, 0)); false }); }
    pub unsafe fn other_evasions(&self, side: i32, k: i32, c: i32, out: &mut Moves) {
        let mut pin = [std::mem::MaybeUninit::<i8>::uninit(); 81];
        let pin_bb = self.lines_bb(k, side, side ^ 1, &mut pin);
        let mut btw = [0i32; 8];
        let nb = self.between(k, c, &mut btw);
        let occ = self.occ();
        for t in std::iter::once(c).chain(btw[..nb].iter().copied()) {
            self.movers_emit(side, t, k, pin_bb, &pin, occ, out);
        }
        let hand = self.hand.get_unchecked(side as usize);
        for &s in &btw[..nb] {
            for t in DROP_ORDER { if *hand.get_unchecked(t as usize) != 0 && self.droppable_at(side, t, s) { out.push(mv(DROP_FROM, s, 0, t)); } }
        }
    }
    #[inline(never)]
    unsafe fn mated_quiet(&self, side: i32, k: i32) -> bool { let mut l = Moves::new(); self.legal_quiet(side, k, &mut l); l.n == 0 }
    pub unsafe fn is_mated(&self) -> bool {
        let side = self.side;
        let k = at!(self.ksq, side) as i32;
        let (nc, c) = if crate::types::KINGS || k >= 0 { self.checkers(side, k) } else { (0, -1) };
        if nc == 0 { return self.mated_quiet(side, k); }
        if self.king_steps(side, k, |_| true) { return false; }
        if nc > 1 { return true; }
        let btw = at!(TAB.between, k, c);
        let hand = self.hand.get_unchecked(side as usize);
        if btw != 0 && (*hand.get_unchecked(SILVER as usize) | *hand.get_unchecked(GOLD as usize) | *hand.get_unchecked(BISHOP as usize) | *hand.get_unchecked(ROOK as usize)) != 0 {
            return false;
        }
        let mut pin = [std::mem::MaybeUninit::<i8>::uninit(); 81];
        let pin_bb = self.lines_bb(k, side, side ^ 1, &mut pin);
        let occ = self.occ();
        if self.has_mover(side, c, k, pin_bb, &pin, occ) { return false; }
        if btw != 0 {
            for s in Sqs(btw) {
                if self.has_mover(side, s, k, pin_bb, &pin, occ) { return false; }
                for t in [PAWN, LANCE, KNIGHT] { if *hand.get_unchecked(t as usize) != 0 && self.droppable_at(side, t, s) { return false; } }
            }
        }
        true
    }
    unsafe fn pawn_mates(&mut self, m: i32) -> bool { let u = self.make(m); let r = self.is_mated(); self.unmake(&u); r }
    #[inline(never)]
    unsafe fn checks_in_check(&mut self, att: i32, dk: i32, nc: i32, c: i32, out: &mut Moves) {
        let k = at!(self.ksq, att) as i32;
        let block: Bb = if nc == 1 { sqbb(c) | at!(TAB.between, k, c) } else { 0 };
        let (pin, disc) = (self.pins(att), self.discs(att));
        self.gen_pseudo(att, out);
        out.retain(|m| {
            let (from, to) = (m_from(m), m_to(m));
            let king = from != DROP_FROM && ptype(at!(self.b, from) as i32) == KING;
            (king || block & sqbb(to) != 0)
                && (from == DROP_FROM || self.board_legal(att, k, from, to, &pin))
                && self.gives_check(m, att, dk, &disc)
                && !(from == DROP_FROM && m_drop(m) == PAWN && self.pawn_mates(m))
        });
    }
    pub unsafe fn gen_checks(&mut self, out: &mut Moves) {
        out.n = 0;
        let att = self.side;
        let (k, dk) = (at!(self.ksq, att) as i32, at!(self.ksq, att ^ 1) as i32);
        if !crate::types::KINGS && dk < 0 { return; }
        if crate::types::KINGS || k >= 0 {
            let (nc, c) = self.checkers(att, k);
            if nc > 0 { return self.checks_in_check(att, dk, nc, c, out); }
        }
        let occ = self.occ();
        let def = att ^ 1;
        let mut pin = [std::mem::MaybeUninit::<i8>::uninit(); 81];
        let mut disc = [std::mem::MaybeUninit::<i8>::uninit(); 81];
        let pin_bb = self.lines_bb(k, att, def, &mut pin);
        let disc_bb = self.lines_bb(dk, att, att, &mut disc);

        let orth_dk = orth_att(dk, occ);
        let diag_dk = diag_att(dk, occ);
        let lance_dk = orth_dk & at!(TAB.lance_in_bb, dk, att);
        let king_dk = at!(TAB.mvstbb, def, KING, dk);
        let gold_dk = at!(TAB.mvstbb, def, GOLD, dk);
        let chk_sq: [Bb; 15] = [
            0,
            at!(TAB.mvstbb, def, PAWN, dk),
            lance_dk,
            at!(TAB.mvstbb, def, KNIGHT, dk),
            at!(TAB.mvstbb, def, SILVER, dk),
            gold_dk,
            diag_dk,
            orth_dk,
            0,
            gold_dk,
            gold_dk,
            gold_dk,
            gold_dk,
            diag_dk | king_dk,
            orth_dk | king_dk,
        ];

        let forbid = at!(self.occc, att) | sqbb(dk);
        let zone = at!(TAB.zone_bb, att);
        let p_dst = at!(chk_sq, PAWN) | (gold_dk & zone);
        let p_src = if att == BLACK { p_dst << 9 } else { p_dst >> 9 };
        let cand_bb = (self.pawns(att) & p_src)
            | (self.knights(att) & at!(TAB.chk_src_n, att, dk))
            | (self.silvers(att) & at!(TAB.chk_src_s, att, dk))
            | (self.golds(att) & at!(TAB.chk_src_g, att, dk))
            | (self.lances(att) & at!(TAB.chk_src_l, att, dk))
            | self.rd(att)
            | self.sld(att)
            | (at!(self.occc, att) & disc_bb);
        for s in Sqs(cand_bb) {
            let t = ptype(at!(self.b, s) as i32);
            let sb = sqbb(s);
            let is_disc = disc_bb & sb != 0;
            if !is_disc {
                if t == KING { continue; }
                if t == BISHOP || t == ROOK || t == HORSE || t == DRAGON {
                    let mut reach = at!(chk_sq, t);
                    let up = at!(PROMO_T, t);
                    if up != 0 { reach |= at!(chk_sq, up); }
                    if at!(TAB.mvreach, att, t, s) & reach == 0 { continue; }
                }
            }
            let mut att_s = Pos::piece_att(t, att, s, occ) & !forbid;
            if pin_bb & sb != 0 { att_s &= line_bb(k, pin.get_unchecked(s as usize).assume_init() as i32 - 1); }
            if att_s == 0 { continue; }

            if is_disc {
                let off_ray = !line_bb(dk, disc.get_unchecked(s as usize).assume_init() as i32 - 1);
                if t == KING {
                    for to in Sqs(att_s & off_ray) {
                        if self.king_move_safe(s, to, att) { out.push(mv(s, to, 0, 0)); }
                    }
                    continue;
                }
                let dc_moves = att_s & off_ray;
                for to in Sqs(dc_moves) { emit(s, to, t, att, out); }
                att_s &= !off_ray;
                if att_s == 0 { continue; }
            }
            let unpro_chk = att_s & at!(chk_sq, t);
            let up = at!(PROMO_T, t);
            if up != 0 {
                let in_z = if zone & sb != 0 { att_s } else { att_s & zone };
                let pro_chk = in_z & at!(chk_sq, up);
                let both = pro_chk | unpro_chk;
                for to in Sqs(both) {
                    let tb = sqbb(to);
                    if pro_chk & tb != 0 { out.push(mv(s, to, 1, 0)); }
                    if unpro_chk & tb != 0 && !must_promote(t, to, att) { out.push(mv(s, to, 0, 0)); }
                }
            } else {
                for to in Sqs(unpro_chk) { out.push(mv(s, to, 0, 0)); }
            }
        }

        let hand = *self.hand.get_unchecked(att as usize);
        let empty = BOARD_BB & !occ;
        for t in [PAWN, KNIGHT, SILVER, GOLD, LANCE, ROOK, BISHOP] {
            if *hand.get_unchecked(t as usize) == 0 { continue; }
            let bb = at!(chk_sq, t) & empty & at!(TAB.drop_ok, att, t);
            if bb == 0 { continue; }
            if t == PAWN {
                let q = lsb(bb);
                if !self.nifu(att, *COL_OF.get_unchecked(q as usize) as i32) {
                    let m = mv(DROP_FROM, q, 0, PAWN);
                    if !self.pawn_mates(m) { out.push(m); }
                }
            } else {
                for q in Sqs(bb) { out.push(mv(DROP_FROM, q, 0, t)); }
            }
        }
    }
}
