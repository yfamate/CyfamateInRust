#![allow(static_mut_refs, clippy::missing_safety_doc, clippy::needless_range_loop, clippy::collapsible_if, clippy::too_many_arguments)]
use crate::zyf::pos::*;
use crate::zyf::gen::*;
use crate::zyf::table::*;

const MLH_SIZE: usize = 1 << 15;
const MLH_N: usize = 26;
#[derive(Clone, Copy)]
#[repr(C, align(64))]
pub struct MlhEnt { key: u64, gen: u16, n: u16, mv: [u16; MLH_N] }

#[inline(always)]
pub fn pack_mv(m: i32) -> u16 {
    if is_drop(m) { (0x8000 | (m_to(m) & 0x7F) | (m_drop(m) << 7)) as u16 } else { (m & 0x7FFF) as u16 }
}
#[inline(always)]
pub fn unpack_mv(v: u16) -> i32 {
    if v & 0x8000 != 0 { mv(DROP_FROM, (v & 0x7F) as i32, 0, ((v >> 7) & 7) as i32) } else { v as i32 }
}

struct Net { att: i32, f: Bb, occ_k: Bb }
impl Net {
    #[inline(always)]
    unsafe fn escapes(&self, p: &Pos, from: i32, to: i32, t: i32) -> bool {
        let mut occ = self.occ_k | sqbb(to);
        if from != DROP_FROM { occ &= !sqbb(from); }
        Sqs(self.f & !sqbb(to)).any(|r| !Pos::hits(t, self.att, to, r, occ) && (from == DROP_FROM || !p.opened(r, self.att, occ)))
    }
    #[inline(always)]
    unsafe fn cover(&self, t: i32, mut z: Bb) -> Bb {
        for r in Sqs(self.f) {
            if z == 0 { break; }
            z &= at!(TAB.mvreach, self.att ^ 1, t, r) | sqbb(r);
        }
        z
    }
}
struct Covers<'a> { net: &'a Net, seed: Bb, done: u32, z: [Bb; 15] }
impl Covers<'_> {
    #[inline(always)]
    unsafe fn get(&mut self, t: i32) -> Bb {
        if self.done >> t & 1 == 0 { self.done |= 1 << t; atm!(self.z, t) = self.net.cover(t, self.seed); }
        at!(self.z, t)
    }
}
impl Pos {
    #[inline(always)]
    unsafe fn opened(&self, sq: i32, by: i32, occ: Bb) -> bool {
        self.slide_att_occ(sq, by, occ)
    }
    unsafe fn gen_mate1(&self, dk: i32, net: &Net, out: &mut Moves) {
        let att = net.att;
        let disc = self.discs(att);
        let lines = at!(TAB.orthbb, dk) | at!(TAB.diagbb, dk);
        let zone = at!(TAB.stepbb, att, dk) | lines;
        let mine = at!(self.occc, att);
        let mut openers: Bb = 0;
        for r in Sqs(net.f) {
            for d in 0..8 {
                let ray = at!(TAB.raybb, r, d);
                if self.sliders(att, d) & ray == 0 { continue; }
                let m = net.occ_k & ray;
                if m == 0 { continue; }
                let s1 = sqbb(first(m, d));
                if mine & s1 == 0 { continue; }
                let m = m & !s1;
                if m != 0 && slides(at!(self.b, first(m, d)) as i32, d, att) { openers |= s1; }
            }
        }
        let mut cz = Covers { net, seed: zone & !mine, done: 0, z: [0; 15] };
        for s in Sqs(mine & (at!(TAB.m1n_near, att, dk) | self.rd(att) | self.lances(att) | self.sld(att) | lines)) {
            let t = ptype(at!(self.b, s) as i32);
            let open = openers & sqbb(s) != 0;
            let up = if promotable(t) { at!(PROMO_T, t) } else { t };
            let zk = if at!(disc, s) == 0 {
                if t == KING { continue; }
                if open { zone } else { cz.get(t) | cz.get(up) }
            } else if open { !0 } else { net.cover(t, !mine) | net.cover(up, !mine) };
            if at!(TAB.mvreach, att, t, s) & zk != 0 { self.gen_piece(s, t, att, zk, out); }
        }
        if out.n != 0 {
            let (k, pin) = (at!(self.ksq, att) as i32, self.pins(att));
            out.retain(|m| {
                let (from, to) = (m_from(m), m_to(m));
                (zone & sqbb(to) != 0 || at!(disc, from) != 0) && self.board_legal(att, k, from, to, &pin) && self.gives_check(m, att, dk, &disc)
                    && (net.f == 0 || !net.escapes(self, from, to, self.type_after(m)))
            });
        }
        let hand = at!(self.hand, att);
        let mut drop = |q: i32, t: i32, z: Bb| if z & sqbb(q) != 0 && (net.f == 0 || !net.escapes(self, DROP_FROM, q, t)) { out.push(mv(DROP_FROM, q, 0, t)) };
        let near = [KNIGHT, SILVER, GOLD].map(|t| if at!(hand, t) != 0 { cz.get(t) } else { 0 });
        if near[0] | near[1] | near[2] != 0 {
            for i in 0..at!(TAB.step_atk_n, att, dk) as usize {
                let StepAtk { q, mask } = at!(TAB.step_atk, att, dk, i);
                let q = q as i32;
                if at!(self.b, q) != 0 { continue; }
                for (j, t) in [KNIGHT, SILVER, GOLD].into_iter().enumerate() {
                    if mask & (1u32 << mkpc(t, att)) != 0 && near[j] != 0 && (t != KNIGHT || self.droppable_at(att, KNIGHT, q)) { drop(q, t, near[j]); }
                }
            }
        }
        for (t, d0, d1) in [(LANCE, lance_in(att), lance_in(att) + 1), (ROOK, 0, 4), (BISHOP, 4, 8)] {
            if at!(hand, t) == 0 { continue; }
            let z = cz.get(t);
            for d in d0..d1 {
                if z & at!(TAB.raybb, dk, d) == 0 { continue; }
                for i in 0..at!(TAB.rayn, dk, d) as usize {
                    let q = at!(TAB.ray, dk, d, i) as i32;
                    if at!(self.b, q) != 0 { break; }
                    if t != LANCE || self.droppable_at(att, LANCE, q) { drop(q, t, z); }
                }
            }
        }
    }
}

impl Ctx {
    pub unsafe fn mate1_with(&mut self, p: &mut Pos, cm: &[i32]) -> bool {
        let att = p.side;
        let def = att ^ 1;
        let dk = at!(p.ksq, def) as i32;
        if !crate::types::KINGS && dk < 0 { return self.mate_search_with(p, 1, cm); }
        let occ_k = p.occ() & !sqbb(dk);
        let king_ring = at!(TAB.mvstbb, def, KING, dk);
        let dk_lines = at!(TAB.orthbb, dk) | at!(TAB.diagbb, dk);
        let dist_ray_dk = dk_lines & !king_ring;
        let def_drop_bb: Bb = if self.pathlen > 1 {
            let dh = p.hand.get_unchecked(def as usize);
            if (*dh.get_unchecked(SILVER as usize) | *dh.get_unchecked(GOLD as usize) | *dh.get_unchecked(BISHOP as usize) | *dh.get_unchecked(ROOK as usize)) != 0 {
                BOARD_BB
            } else {
                let mut dbb: Bb = 0;
                if *dh.get_unchecked(LANCE as usize) != 0 { dbb |= at!(TAB.drop_ok, def, LANCE); }
                if *dh.get_unchecked(KNIGHT as usize) != 0 { dbb |= at!(TAB.drop_ok, def, KNIGHT); }
                if *dh.get_unchecked(PAWN as usize) != 0 {
                    let mut pbb = at!(TAB.drop_ok, def, PAWN);
                    let mut pw = p.pawns(def);
                    while pw != 0 {
                        let fb = at!(TAB.filebb, *COL_OF.get_unchecked(lsb(pw) as usize) as i32);
                        pbb &= !fb;
                        pw &= !fb;
                    }
                    dbb |= pbb;
                }
                dbb
            }
        } else {
            0
        };
        let mut f: Bb = 0;
        let mut f_init = false;
        let mut att_steps: Bb = 0;
        let mut att_steps_init = false;
        let mut openers: Bb = 0;
        let mut openers_init = false;
        let mut def_pin_bb: Bb = 0;
        let mut def_pin_init = false;
        let exact_rep = !self.sup_ok;
        let cur_ply = self.pathlen;
        for &m in cm {
            if is_drop(m) && m_drop(m) == PAWN { continue; }
            let (from, to) = (m_from(m), m_to(m));
            let tb = sqbb(to);
            let single_chk = self.pathlen > 1 && (from == DROP_FROM || (dk_lines & sqbb(from)) == 0);
            if single_chk && def_drop_bb != 0 && (dist_ray_dk & tb) != 0 {
                if def_drop_bb == BOARD_BB || (at!(TAB.between, dk, to) & def_drop_bb) != 0 {
                    #[cfg(debug_assertions)]
                    {
                        let u = p.make(m);
                        debug_assert!(!p.is_mated(), "false def_drop_bb rejection");
                        p.unmake(&u);
                    }
                    continue;
                }
            }
            if from == DROP_FROM && tb & king_ring != 0 {
                if !att_steps_init { att_steps_init = true; att_steps = p.all_step_att(att); }
                if att_steps & tb == 0 && !p.slide_att_occ(to, att, occ_k) {
                    #[cfg(debug_assertions)]
                    {
                        let u = p.make(m);
                        debug_assert!(!p.is_mated(), "false undefended king-capture rejection");
                        p.unmake(&u);
                    }
                    continue;
                }
            } else if (tb & king_ring) != 0 {
                if !p.is_attacked_excl(to, att, occ_k & !sqbb(from), sqbb(from)) {
                    #[cfg(debug_assertions)]
                    {
                        let u = p.make(m);
                        debug_assert!(!p.is_mated(), "false undefended king-capture rejection");
                        p.unmake(&u);
                    }
                    continue;
                }
            }
            if single_chk {
                let step_cap = p.step_attackers_bb::<false>(to, def);
                if step_cap != 0 {
                    if !def_pin_init {
                        def_pin_init = true;
                        let mut dummy = [std::mem::MaybeUninit::<i8>::uninit(); 81];
                        def_pin_bb = p.lines_bb(dk, def, att, &mut dummy);
                    }
                    if (step_cap & !def_pin_bb) != 0 {
                        #[cfg(debug_assertions)]
                        {
                            let u = p.make(m);
                            debug_assert!(!p.is_mated(), "false unpinned step-capture rejection");
                            p.unmake(&u);
                        }
                        continue;
                    }
                }
            }
            if !f_init {
                f_init = true;
                let ring = king_ring & !at!(p.occc, def);
                if ring != 0 {
                    if !att_steps_init { att_steps_init = true; att_steps = p.all_step_att(att); }
                    for r in Sqs(ring & !att_steps) {
                        if !p.slide_att_occ(r, att, occ_k) { f |= sqbb(r); }
                    }
                }
            }
            if f != 0 {
                let net = Net { att, f, occ_k };
                let t = p.type_after(m);
                let rem = (f & !tb) & !at!(TAB.mvreach, att, t, to);
                if rem != 0 {
                    if from == DROP_FROM || rem.count_ones() > 3 {
                        #[cfg(debug_assertions)]
                        {
                            let u = p.make(m);
                            debug_assert!(!p.is_mated(), "false rem>3/drop rejection");
                            p.unmake(&u);
                        }
                        continue;
                    }
                    if !openers_init {
                        openers_init = true;
                        let mine = at!(p.occc, att);
                        let rd = p.rd(att);
                        let ln = p.lances(att);
                        let bh = p.sld(att);
                        for r in Sqs(f) {
                            let snipers = (rd & at!(TAB.orthbb, r)) | (ln & at!(TAB.lance_in_bb, r, att));
                            if snipers != 0 {
                                for sq in Sqs(snipers) {
                                    let btw = at!(TAB.between, r, sq) & occ_k;
                                    if btw != 0 && (btw & (btw - 1)) == 0 && (btw & mine) != 0 { openers |= btw; }
                                }
                            }
                            let dsnipers = bh & at!(TAB.diagbb, r);
                            if dsnipers != 0 {
                                for sq in Sqs(dsnipers) {
                                    let btw = at!(TAB.between, r, sq) & occ_k;
                                    if btw != 0 && (btw & (btw - 1)) == 0 && (btw & mine) != 0 { openers |= btw; }
                                }
                            }
                        }
                    }
                    if openers & sqbb(from) == 0 { continue; }
                }
                if net.escapes(p, from, to, t) { continue; }
            }
            let u = p.make(m);
            let ca = self.hand_of(p, self.attacker);
            let r = self.path_repeat(p.bkey, ca, exact_rep) < 0 && p.is_mated();
            if r {
                let h = if self.sup_ok {
                    self.block_kinds32(p, ca, hand_pack32(p, self.attacker ^ 1))
                } else { ca };
                self.tt_store_win(p.bkey, h, 0, 0, 1, cur_ply);
                self.probe_hand = h;
            }
            p.unmake(&u);
            if r { self.probe_mv = m; return true; }
        }
        false
    }

    pub unsafe fn mate_search_with(&mut self, p: &mut Pos, depth: i32, cm: &[i32]) -> bool {
        let exact_rep = !self.sup_ok;
        for &m in cm {
            let u = p.make(m);
            let ca = self.hand_of(p, self.attacker);
            let r = self.path_repeat(p.bkey, ca, exact_rep) < 0 && if depth <= 1 { p.is_mated() } else {
                self.path_push(p.bkey, ca);
                let r = self.mate_and(p, depth - 1);
                self.path_pop();
                r
            };
            if r {
                let h = if depth <= 1 && self.sup_ok {
                    self.block_kinds32(p, ca, hand_pack32(p, self.attacker ^ 1))
                } else { ca };
                self.tt_store_win(p.bkey, h, 0, (depth - 1) as u16, 1, self.pathlen);
                if depth <= 1 { self.probe_hand = h; }
            }
            p.unmake(&u);
            if r { self.probe_mv = m; return true; }
        }
        false
    }
    unsafe fn mate_search(&mut self, p: &mut Pos, depth: i32) -> bool {
        let mut cm = Moves::new();
        if depth > 1 { p.gen_checks(&mut cm); return self.mate_search_with(p, depth, cm.all()); }
        let att = p.side;
        let (k, ka) = (at!(p.ksq, att ^ 1) as i32, at!(p.ksq, att) as i32);
        if (!crate::types::KINGS && k < 0) || ((crate::types::KINGS || ka >= 0) && p.is_attacked(ka, att ^ 1)) {
            p.gen_checks(&mut cm);
        } else {
            let mut net = Net { att, f: 0, occ_k: p.occ() & !sqbb(k) };
            let ring = at!(TAB.mvstbb, att ^ 1, KING, k) & !at!(p.occc, att ^ 1);
            if ring != 0 {
                for r in Sqs(ring & !p.ring_step_att(k, att)) { if !p.slide_att_occ(r, att, net.occ_k) { net.f |= sqbb(r); } }
            }
            p.gen_mate1(k, &net, &mut cm);
        }
        self.mate_search_with(p, 1, cm.all())
    }
    unsafe fn evasion_mated(&mut self, p: &mut Pos, depth: i32, m: i32) -> bool {
        let exact_rep = !self.sup_ok;
        let u = p.make(m);
        let ca = self.hand_of(p, self.attacker);
        let r = self.path_repeat(p.bkey, ca, exact_rep) < 0 && {
            self.path_push(p.bkey, ca);
            let r = self.mate_search(p, depth - 1);
            self.path_pop();
            r
        };
        if r { self.tt_store_win(p.bkey, ca, 0, (depth - 1) as u16, 1, self.pathlen); }
        p.unmake(&u);
        r
    }
    unsafe fn mate_and(&mut self, p: &mut Pos, depth: i32) -> bool {
        let mut dm = Moves::new();
        let side = p.side;
        let k = at!(p.ksq, side) as i32;
        let (nc, c) = if crate::types::KINGS || k >= 0 { p.checkers(side, k) } else { (0, -1) };
        let mut done = 0;
        if nc > 0 {
            p.king_evasions(side, k, &mut dm);
            for &m in dm.all() { if !self.evasion_mated(p, depth, m) { return false; } }
            done = dm.n;
            if nc == 1 { p.other_evasions(side, k, c, &mut dm); }
        } else {
            p.gen_legal(&mut dm);
        }
        if dm.n == 0 {
            let ca = self.hand_of(p, self.attacker);
            let h = if self.sup_ok { self.block_kinds32(p, ca, hand_pack32(p, self.attacker ^ 1)) } else { ca };
            self.tt_store_win(p.bkey, h, 0, 0, 1, self.pathlen);
            return true;
        }
        for &m in &dm.all()[done..] { if !self.evasion_mated(p, depth, m) { return false; } }
        true
    }

    pub fn m3_init(&mut self) {
        if self.mlh.is_null() {
            self.mlh = table(MLH_SIZE, "mlh_tab");
        }
    }
    #[inline(always)] pub fn mlh_prefetch(&self, k: u64) { prefetch(self.mlh.wrapping_add(k as usize & (MLH_SIZE - 1))); }
    pub fn m3_clear(&mut self) { unsafe { std::ptr::write_bytes(self.mlh, 0, MLH_SIZE); } }
    #[inline(always)]
    pub fn mlh_key(p: &Pos, is_or: bool) -> u64 {
        p.bkey ^ ((p.hand_mask(p.side) as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15)) ^ (is_or as u64)
    }
    #[inline]
    pub unsafe fn moves_of(&mut self, p: &mut Pos, out: &mut Moves, is_or: bool, first_visit: bool) {
        if !first_visit {
            let k = Ctx::mlh_key(p, is_or);
            let e = &*self.mlh.add(k as usize & (MLH_SIZE - 1));
            if e.gen == self.gen as u16 && e.key == k {
                let n = e.n as usize;
                let dst = out.m.as_mut_ptr() as *mut i32;
                for i in 0..n { *dst.add(i) = unpack_mv(*e.mv.get_unchecked(i)); }
                out.n = n;
                return;
            }
        }
        if is_or { p.gen_checks(out) } else { p.gen_legal(out) }
    }
    #[inline]
    pub unsafe fn mlh_store(&mut self, k: u64, pool_start: usize, nm: usize) {
        if nm == 0 || nm > MLH_N { return; }
        let e = &mut *self.mlh.add(k as usize & (MLH_SIZE - 1));
        e.key = k;
        e.gen = self.gen as u16;
        e.n = nm as u16;
        let src = self.child_pool.as_ptr().add(pool_start);
        for i in 0..nm { *e.mv.get_unchecked_mut(i) = pack_mv((*src.add(i)).mv); }
    }
}
