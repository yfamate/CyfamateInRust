#![allow(static_mut_refs, clippy::missing_safety_doc, clippy::needless_range_loop, clippy::collapsible_if, clippy::too_many_arguments)]
use crate::zyf::pos::*;
use crate::zyf::gen::*;
use crate::zyf::table::*;

const MLH_SIZE: usize = 1 << 16;
const MLH_N: usize = 28;
#[derive(Clone, Copy)]
#[repr(C, align(64))]
pub struct MlhEnt { key: u64, gen: u32, n: i32, mv: [i32; MLH_N] }
const M3_SIZE: usize = 1 << 22;
const M3_MASK: usize = M3_SIZE - 1;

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
        (0..8).any(|d| {
            let ray = at!(TAB.raybb, sq, d);
            if self.sliders(by, d) & ray == 0 { return false; }
            let m = occ & ray;
            m != 0 && slides(at!(self.b, first(m, d)), d, by)
        })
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
                if m != 0 && slides(at!(self.b, first(m, d)), d, att) { openers |= s1; }
            }
        }
        let mut cz = Covers { net, seed: zone & !mine, done: 0, z: [0; 15] };
        for s in Sqs(mine & (at!(TAB.m1n_near, att, dk) | at!(self.slo, att) | at!(self.sld, att) | lines)) {
            let t = ptype(at!(self.b, s));
            let open = openers & sqbb(s) != 0;
            let up = if promotable(t) { at!(PROMO_T, t) } else { t };
            let zk = if at!(disc, s) == 0 {
                if t == KING { continue; }
                if open { zone } else { cz.get(t) | cz.get(up) }
            } else if open { !0 } else { net.cover(t, !mine) | net.cover(up, !mine) };
            if at!(TAB.mvreach, att, t, s) & zk != 0 { self.gen_piece(s, t, att, zk, out); }
        }
        if out.n != 0 {
            let (k, pin) = (at!(self.ksq, att), self.pins(att));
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
            for i in 0..at!(TAB.step_atk_n, att, dk) {
                let StepAtk { q, mask } = at!(TAB.step_atk, att, dk, i);
                if at!(self.b, q) != 0 { continue; }
                for (j, t) in [KNIGHT, SILVER, GOLD].into_iter().enumerate() {
                    if mask & (1u64 << mkpc(t, att)) != 0 && near[j] != 0 && (t != KNIGHT || self.droppable_at(att, KNIGHT, q)) { drop(q, t, near[j]); }
                }
            }
        }
        for (t, d0, d1) in [(LANCE, lance_in(att), lance_in(att) + 1), (ROOK, 0, 4), (BISHOP, 4, 8)] {
            if at!(hand, t) == 0 { continue; }
            let z = cz.get(t);
            for d in d0..d1 {
                if z & at!(TAB.raybb, dk, d) == 0 { continue; }
                for i in 0..at!(TAB.rayn, dk, d) {
                    let q = at!(TAB.ray, dk, d, i);
                    if at!(self.b, q) != 0 { break; }
                    if t != LANCE || self.droppable_at(att, LANCE, q) { drop(q, t, z); }
                }
            }
        }
    }
}

impl Ctx {
    #[inline(always)] pub fn push(&mut self, k: u64) { unsafe { *self.path.get_unchecked_mut(self.pathlen) = k }; self.pathlen += 1; }
    #[inline(always)] pub fn pop(&mut self) { self.pathlen -= 1; }
    #[inline(always)] pub fn store_proof(&mut self, k: u64, plies: i32) { self.tt_store(k, 0, sh_dn(plies)); self.twin_remove(k); }

    pub unsafe fn mate_search_with(&mut self, p: &mut Pos, depth: i32, cm: &[i32]) -> bool {
        for &m in cm {
            let u = p.make(m);
            let r = !self.on_path(p.key) && if depth <= 1 { p.is_mated() } else {
                self.push(p.key);
                let r = self.mate_and(p, depth - 1);
                self.pop();
                r
            };
            if r { self.store_proof(p.key, depth - 1); }
            p.unmake(&u);
            if r { self.probe_mv = m; return true; }
        }
        false
    }
    unsafe fn mate_search(&mut self, p: &mut Pos, depth: i32) -> bool {
        let mut cm = Moves::new();
        if depth > 1 { p.gen_checks(&mut cm); return self.mate_search_with(p, depth, cm.all()); }
        let att = p.side;
        let (k, ka) = (at!(p.ksq, att ^ 1), at!(p.ksq, att));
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
        let u = p.make(m);
        let r = !self.on_path(p.key) && {
            self.push(p.key);
            let r = self.mate_search(p, depth - 1);
            self.pop();
            r
        };
        if r { self.store_proof(p.key, depth - 1); }
        p.unmake(&u);
        r
    }
    unsafe fn mate_and(&mut self, p: &mut Pos, depth: i32) -> bool {
        let mut dm = Moves::new();
        let side = p.side;
        let k = at!(p.ksq, side);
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
        if dm.n == 0 { self.store_proof(p.key, 0); return true; }
        for &m in &dm.all()[done..] { if !self.evasion_mated(p, depth, m) { return false; } }
        true
    }

    pub fn m3_init(&mut self) {
        if self.m3_key.is_null() {
            self.m3_gen = table(M3_SIZE, "m3_gen");
            self.mlh = table(MLH_SIZE, "mlh_tab");
            self.m3_key = table(M3_SIZE, "m3_key");
        }
    }
    #[inline(always)] pub fn mlh_prefetch(&self, k: u64) { prefetch(self.mlh.wrapping_add(k as usize & (MLH_SIZE - 1))); }
    pub fn m3_clear(&mut self) { unsafe { std::ptr::write_bytes(self.m3_gen, 0, M3_SIZE); std::ptr::write_bytes(self.mlh, 0, MLH_SIZE); } }
    #[inline]
    pub unsafe fn moves_of(&mut self, p: &mut Pos, out: &mut Moves, is_or: bool) {
        let k = p.key ^ is_or as u64;
        let e = &mut *self.mlh.add(k as usize & (MLH_SIZE - 1));
        if e.gen == self.gen && e.key == k {
            out.m[..MLH_N].copy_from_slice(std::slice::from_raw_parts(e.mv.as_ptr() as *const std::mem::MaybeUninit<i32>, MLH_N));
            out.n = e.n as usize;
            return;
        }
        if is_or { p.gen_checks(out) } else { p.gen_legal(out) }
        if out.n > 0 && out.n <= MLH_N {
            (e.key, e.gen, e.n) = (k, self.gen, out.n as i32);
            e.mv[..out.n].copy_from_slice(out.all());
        }
    }
    #[inline]
    pub unsafe fn m3_seen(&self, k: u64) -> bool {
        (0..6).any(|j| { let x = (k as usize + j) & M3_MASK; *self.m3_gen.add(x) == self.gen && *self.m3_key.add(x) == k })
    }
    #[inline(always)]
    pub fn m3_prefetch(&self, k: u64) {
        let (a, b) = (k as usize & M3_MASK, (k as usize).wrapping_add(5) & M3_MASK);
        prefetch(self.m3_gen.wrapping_add(a));
        prefetch(self.m3_gen.wrapping_add(b));
        prefetch(self.m3_key.wrapping_add(a));
        prefetch(self.m3_key.wrapping_add(b));
    }
    pub unsafe fn m3_add(&mut self, k: u64) {
        let i = k as usize & M3_MASK;
        let mut slot = usize::MAX;
        for j in 0..6 {
            let x = (i + j) & M3_MASK;
            if *self.m3_gen.add(x) != self.gen { if slot == usize::MAX { slot = x; } } else if *self.m3_key.add(x) == k { slot = x; break; }
        }
        if slot == usize::MAX { slot = i; }
        *self.m3_gen.add(slot) = self.gen;
        *self.m3_key.add(slot) = k;
    }
}
