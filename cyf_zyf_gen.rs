#![allow(static_mut_refs, clippy::missing_safety_doc, clippy::needless_range_loop, clippy::collapsible_if, clippy::too_many_arguments)]
use crate::zyf::pos::*;

const RD8: [[i32; 2]; 8] = [[-1, 0], [1, 0], [0, -1], [0, 1], [-1, -1], [-1, 1], [1, -1], [1, 1]];
const DROP_ORDER: [i32; 7] = [PAWN, LANCE, KNIGHT, SILVER, GOLD, BISHOP, ROOK];
pub type Lines = [i8; 81];
#[inline(always)] unsafe fn on_line(k: i32, to: i32, l: i8) -> bool { let r = at!(RD8, l - 1); (rnk(to) - rnk(k)) * r[1] == (col(to) - col(k)) * r[0] }
#[inline(always)]
pub fn slides(pc: i32, d: i32, by: i32) -> bool {
    if pcolor(pc) != by { return false; }
    let t = ptype(pc);
    if d < 4 { t == ROOK || t == DRAGON || (t == LANCE && d == lance_in(by)) } else { t == BISHOP || t == HORSE }
}

impl Pos {
    #[inline(always)] pub unsafe fn sliders(&self, by: i32, d: i32) -> Bb { if d < 4 { at!(self.slo, by) } else { at!(self.sld, by) } }
    #[inline]
    pub unsafe fn lines(&self, k: i32, own: i32, by: i32) -> Lines {
        let mut l = [0i8; 81];
        if !crate::types::KINGS && k < 0 { return l; }
        let occ = self.occ();
        for d in 0..8 {
            let ray = at!(TAB.raybb, k, d);
            if self.sliders(by, d) & ray == 0 { continue; }
            let m = occ & ray;
            let c = first(m, d);
            if at!(self.occc, own) & sqbb(c) == 0 { continue; }
            let m = m & !sqbb(c);
            if m != 0 && slides(at!(self.b, first(m, d)), d, by) { atm!(l, c) = d as i8 + 1; }
        }
        l
    }
    #[inline] pub unsafe fn pins(&self, me: i32) -> Lines { self.lines(at!(self.ksq, me), me, me ^ 1) }
    #[inline] pub unsafe fn discs(&self, att: i32) -> Lines { self.lines(at!(self.ksq, att ^ 1), att, att) }
    #[inline(always)]
    pub unsafe fn board_legal(&self, side: i32, k: i32, from: i32, to: i32, pin: &Lines) -> bool {
        if ptype(at!(self.b, from)) == KING { return self.king_move_safe(from, to, side); }
        let l = at!(pin, from);
        l == 0 || on_line(k, to, l)
    }
    #[inline(always)] pub unsafe fn type_after(&self, m: i32) -> i32 { if is_drop(m) { m_drop(m) } else { let t = ptype(at!(self.b, m_from(m))); if m_promo(m) != 0 { at!(PROMO_T, t) } else { t } } }
    #[inline(always)]
    pub unsafe fn hits(t: i32, att: i32, to: i32, r: i32, occ: Bb) -> bool {
        let rb = sqbb(r);
        if at!(TAB.mvstbb, att, t, to) & rb != 0 { return true; }
        if at!(TAB.mvreach, att, t, to) & rb == 0 { return false; }
        let o = occ | rb;
        for i in 0..at!(TAB.mv_sdn, att, t) {
            let d = at!(TAB.mv_sdir, att, t, i);
            let m = o & at!(TAB.raybb, to, d);
            if m != 0 && first(m, d) == r { return true; }
        }
        false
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
        let (mut n, mut c) = (0, -1);
        for q in Sqs(at!(self.occc, by) & at!(TAB.stepbb, by, k)) {
            if (1u64 << at!(self.b, q)) & at!(TAB.step_rel, by, q - k + 19) != 0 { n += 1; c = q; }
        }
        let occ = self.occ();
        for d in 0..8 {
            let ray = at!(TAB.raybb, k, d);
            if self.sliders(by, d) & ray == 0 { continue; }
            let s = first(occ & ray, d);
            if slides(at!(self.b, s), d, by) { n += 1; c = s; }
        }
        (n, c)
    }
    #[inline]
    unsafe fn between(&self, k: i32, c: i32, out: &mut [i32; 8]) -> usize {
        for d in 0..8 {
            if at!(TAB.raybb, k, d) & sqbb(c) == 0 { continue; }
            let ray = &at!(TAB.ray, k, d);
            let mut n = 0;
            while at!(ray, n) != c { atm!(out, n) = at!(ray, n); n += 1; }
            return n;
        }
        0
    }
    #[inline(always)]
    unsafe fn movers(&self, side: i32, t: i32, k: i32, pin: &Lines, mut f: impl FnMut(i32) -> bool) -> bool {
        let tp = at!(self.b, t);
        if tp != 0 && (pcolor(tp) == side || ptype(tp) == KING) { return false; }
        let free = |s: i32| { let l = at!(pin, s); l == 0 || on_line(k, t, l) };
        for s in Sqs(at!(self.occc, side) & at!(TAB.stepbb, side, t)) {
            let pc = at!(self.b, s);
            if ptype(pc) == KING || at!(TAB.step_rel, side, s - t + 19) & (1u64 << pc) == 0 || !free(s) { continue; }
            if f(s) { return true; }
        }
        let occ = self.occ();
        for d in 0..8 {
            let ray = at!(TAB.raybb, t, d);
            if self.sliders(side, d) & ray == 0 { continue; }
            let s = first(occ & ray, d);
            if slides(at!(self.b, s), d, side) && free(s) && f(s) { return true; }
        }
        false
    }
    #[inline(always)]
    unsafe fn king_steps(&self, side: i32, k: i32, mut f: impl FnMut(i32) -> bool) -> bool {
        let sa = self.ring_step_att(k, side ^ 1);
        let occ = self.occ() & !sqbb(k);
        for i in 0..at!(TAB.mv_stn, side, KING, k) {
            let to = at!(TAB.mv_st, side, KING, k)[i as usize & 7];
            let tp = at!(self.b, to);
            if tp != 0 && (pcolor(tp) == side || ptype(tp) == KING) { continue; }
            if sa & sqbb(to) == 0 && !self.slide_att_occ(to, side ^ 1, occ) && f(to) { return true; }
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
        let k = at!(self.ksq, side);
        let (nc, c) = if crate::types::KINGS || k >= 0 { self.checkers(side, k) } else { (0, -1) };
        if nc == 0 { return self.legal_quiet(side, k, out); }
        self.king_evasions(side, k, out);
        if nc == 1 { self.other_evasions(side, k, c, out); }
    }
    #[inline] pub unsafe fn king_evasions(&self, side: i32, k: i32, out: &mut Moves) { self.king_steps(side, k, |to| { out.push(mv(k, to, 0, 0)); false }); }
    pub unsafe fn other_evasions(&self, side: i32, k: i32, c: i32, out: &mut Moves) {
        let pin = self.pins(side);
        let mut btw = [0i32; 8];
        let nb = self.between(k, c, &mut btw);
        for t in std::iter::once(c).chain(btw[..nb].iter().copied()) {
            self.movers(side, t, k, &pin, |s| { emit(s, t, ptype(at!(self.b, s)), side, out); false });
        }
        for &s in &btw[..nb] {
            for t in DROP_ORDER { if at!(self.hand, side, t) != 0 && self.droppable_at(side, t, s) { out.push(mv(DROP_FROM, s, 0, t)); } }
        }
    }
    #[inline(never)]
    unsafe fn mated_quiet(&self, side: i32, k: i32) -> bool { let mut l = Moves::new(); self.legal_quiet(side, k, &mut l); l.n == 0 }
    pub unsafe fn is_mated(&self) -> bool {
        let side = self.side;
        let k = at!(self.ksq, side);
        let (nc, c) = if crate::types::KINGS || k >= 0 { self.checkers(side, k) } else { (0, -1) };
        if nc == 0 { return self.mated_quiet(side, k); }
        if self.king_steps(side, k, |_| true) { return false; }
        if nc > 1 { return true; }
        let pin = self.pins(side);
        if self.movers(side, c, k, &pin, |_| true) { return false; }
        let mut btw = [0i32; 8];
        let nb = self.between(k, c, &mut btw);
        for &s in &btw[..nb] {
            if self.movers(side, s, k, &pin, |_| true) { return false; }
            for t in DROP_ORDER { if at!(self.hand, side, t) != 0 && self.droppable_at(side, t, s) { return false; } }
        }
        true
    }
    unsafe fn pawn_mates(&mut self, m: i32) -> bool { let u = self.make(m); let r = self.is_mated(); self.unmake(&u); r }
    #[inline(never)]
    unsafe fn checks_in_check(&mut self, att: i32, dk: i32, nc: i32, c: i32, out: &mut Moves) {
        let k = at!(self.ksq, att);
        let mut block: Bb = 0;
        if nc == 1 {
            let mut btw = [0i32; 8];
            let nb = self.between(k, c, &mut btw);
            block = btw[..nb].iter().fold(sqbb(c), |b, &s| b | sqbb(s));
        }
        let (pin, disc) = (self.pins(att), self.discs(att));
        self.gen_pseudo(att, out);
        out.retain(|m| {
            let (from, to) = (m_from(m), m_to(m));
            let king = from != DROP_FROM && ptype(at!(self.b, from)) == KING;
            (king || block & sqbb(to) != 0)
                && (from == DROP_FROM || self.board_legal(att, k, from, to, &pin))
                && self.gives_check(m, att, dk, &disc)
                && !(from == DROP_FROM && m_drop(m) == PAWN && self.pawn_mates(m))
        });
    }
    pub unsafe fn gen_checks(&mut self, out: &mut Moves) {
        out.n = 0;
        let att = self.side;
        let (k, dk) = (at!(self.ksq, att), at!(self.ksq, att ^ 1));
        if !crate::types::KINGS && dk < 0 { return; }
        if crate::types::KINGS || k >= 0 {
            let (nc, c) = self.checkers(att, k);
            if nc > 0 { return self.checks_in_check(att, dk, nc, c, out); }
        }
        let (pin, disc) = (self.pins(att), self.discs(att));
        let zone = at!(TAB.raybb, dk).iter().fold(at!(TAB.stepbb, att, dk), |z, r| z | r);
        self.gen_board_z(att, out, zone, Some(&disc));
        out.retain(|m| {
            let (from, to) = (m_from(m), m_to(m));
            (zone & sqbb(to) != 0 || at!(disc, from) != 0) && self.board_legal(att, k, from, to, &pin) && self.gives_check(m, att, dk, &disc)
        });
        let hand = at!(self.hand, att);
        let has = |t: i32| at!(hand, t) != 0;
        for i in 0..at!(TAB.step_atk_n, att, dk) {
            let StepAtk { q, mask } = at!(TAB.step_atk, att, dk, i);
            if at!(self.b, q) != 0 { continue; }
            for t in [PAWN, KNIGHT, SILVER, GOLD] {
                if mask & (1u64 << mkpc(t, att)) == 0 || !has(t) || (t <= KNIGHT && !self.droppable_at(att, t, q)) { continue; }
                let m = mv(DROP_FROM, q, 0, t);
                if t != PAWN || !self.pawn_mates(m) { out.push(m); }
            }
        }
        for (t, d0, d1) in [(LANCE, lance_in(att), lance_in(att) + 1), (ROOK, 0, 4), (BISHOP, 4, 8)] {
            if !has(t) { continue; }
            for d in d0..d1 {
                for i in 0..at!(TAB.rayn, dk, d) {
                    let q = at!(TAB.ray, dk, d, i);
                    if at!(self.b, q) != 0 { break; }
                    if t != LANCE || self.droppable_at(att, LANCE, q) { out.push(mv(DROP_FROM, q, 0, t)); }
                }
            }
        }
    }
}
