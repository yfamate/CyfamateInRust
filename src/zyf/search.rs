// Credit: 1+eps threshold: J. Pawlewicz, L. Lew, "Improving Depth-First PN-Search: 1 + eps Trick", CG 2006;
#![allow(static_mut_refs, clippy::missing_safety_doc, clippy::needless_range_loop, clippy::collapsible_if, clippy::too_many_arguments)]
use crate::zyf::pos::*;
use crate::zyf::probe::{pack_mv, unpack_mv};
use crate::zyf::table::*;
use std::mem::MaybeUninit;
use std::sync::atomic::Ordering::Relaxed;

const MAX_DEPTH: usize = 3900;
const ABORT: i32 = i32::MIN;
const PASS1_BUDGET: i64 = 65_536;
const DENSE_OCC: u32 = 26;

#[inline(always)]
fn pat_mix(k: u64) -> u64 {
    (0x1E05_0779_2D55_5565u64.wrapping_mul(k)) ^ ((k >> 2).wrapping_mul(0x3D52_B541_E372_C351))
}

impl Ctx {
    #[inline]
    pub unsafe fn block_kinds32(&self, p: &Pos, a: u32, d: u32) -> u32 {
        if !self.sup_ok { return a; }
        let def = self.attacker ^ 1;
        let ks = at!(p.ksq, def) as i32;
        if ks < 0 { return ph_keep_where_zero(a, d); }
        if !p.slide_att_occ(ks, self.attacker, p.occ()) { 0 } else { ph_keep_where_zero(a, d) }
    }
    #[inline(always)]
    pub fn hand_of(&self, p: &Pos, c: i32) -> u32 {
        if self.sup_ok { hand_pack32(p, c) } else { hand_hash28(p, c) }
    }
    #[inline(always)]
    unsafe fn init_pn_dn_or<const DEEP: bool>(
        &self, p: &Pos, m: i32, occ: Bb, dk: i32,
        atk_seen: &mut Bb, atk_cache: &mut [MaybeUninit<u8>; 81],
    ) -> (i32, i32) {
        let to = m_to(m);
        if DEEP {
            let dr = (*RANK_SH.get_unchecked(to as usize) as i32 - *RANK_SH.get_unchecked(dk as usize) as i32).abs() / 9;
            let dc = (*COL_OF.get_unchecked(to as usize) as i32 - *COL_OF.get_unchecked(dk as usize) as i32).abs();
            let dist = dr.max(dc).max(1);
            let pn = if is_drop(m) && m_drop(m) == KNIGHT { 1 } else { dist };
            return (pn, 1);
        }
        let att = self.attacker;
        let tb = sqbb(to);
        let (ours_b, theirs) = if (*atk_seen & tb) != 0 {
            let v = atk_cache.get_unchecked(to as usize).assume_init();
            ((v >> 4) as u32, (v & 0xF) as u32)
        } else {
            let (o, t) = p.attacker_counts(to, att, occ);
            *atk_seen |= tb;
            atk_cache.get_unchecked_mut(to as usize).write(((o.min(15) as u8) << 4) | (t.min(15) as u8));
            (o, t)
        };
        let ours = ours_b + is_drop(m) as u32;
        let mut pn = 2;
        let mut dn = 2;
        if theirs >= 2 { pn += 2; }
        let cap = at!(p.b, to) as i32;
        let cap_gs = cap != 0 && matches!(at!(DEMO_T, ptype(cap)), GOLD | SILVER);
        if ours > theirs || cap_gs { dn += 2; } else { pn += 2; }
        (pn, dn)
    }
    #[inline(always)]
    unsafe fn king_flights(&self, p: &Pos, old_k: i32, to: i32, def: i32, occ: Bb) -> i32 {
        let att = def ^ 1;
        let occ2 = (occ & !sqbb(old_k)) | sqbb(to);
        let ring = at!(TAB.mvstbb, def, KING, to) & !(at!(p.occc, def) & !sqbb(old_k));
        let cand = ring & !p.ring_step_att(to, att);
        let mut n = 0;
        for r in Sqs(cand) {
            if !p.slide_att_occ(r, att, occ2) { n += 1; }
        }
        n
    }
    #[inline(always)]
    unsafe fn pat_sig_short(&self, dk: i32, ply: usize) -> u64 {
        if ply < 4 { return 0; }
        let mut k = (dk + 1) as u64;
        for i in (ply - 4)..ply {
            let mv = *self.pat_moves.get_unchecked(i) as u64;
            k = k.wrapping_mul(1_000_033).wrapping_add(mv & 0x7F);
        }
        pat_mix(k)
    }
    #[inline(always)]
    unsafe fn pat_sig_long(&self, dk: i32, ply: usize) -> u64 {
        if ply < 10 { return 0; }
        let mut k = ((dk + 1) as u64) ^ 0x55AA_55AA;
        let mut i = ply - 10;
        while i < ply {
            let mv = *self.pat_moves.get_unchecked(i) as u64;
            k = k.wrapping_mul(1_000_033).wrapping_add(mv);
            i += 2;
        }
        pat_mix(k)
    }
    #[inline(always)]
    unsafe fn pat_get(&self, sig: u64) -> u16 {
        if sig == 0 { return 0; }
        let e = *self.pat_hints.add((sig >> 48) as usize);
        if (e & !0xFFFFu64) == (sig << 16) { (e & 0xFFFF) as u16 } else { 0 }
    }
    #[inline(always)]
    unsafe fn pat_put(&mut self, sig: u64, mv: u16) {
        if sig == 0 || mv == 0 { return; }
        self.pat_dirty = true;
        *self.pat_hints.add((sig >> 48) as usize) = (sig << 16) | (mv as u64);
    }
    #[inline(always)]
    unsafe fn hand_before32(&self, p: &Pos, m: i32, h: u32, own: bool) -> u32 {
        if !own || !self.sup_ok { return h; }
        if is_drop(m) { return h + (1u32 << at!(PH_SHIFT, m_drop(m))); }
        let cap = at!(p.b, m_to(m)) as i32;
        if cap == 0 { return h; }
        let bt = at!(DEMO_T, ptype(cap));
        let sh = at!(PH_SHIFT, bt);
        if (h >> sh) & at!(PH_MASK, bt) != 0 { h - (1u32 << sh) } else { h }
    }
    #[inline(always)]
    unsafe fn attacker_hand_after32(&self, p: &Pos, m: i32, a: u32, own: bool) -> u32 {
        if !own { return a; }
        if !self.sup_ok {
            let mut tmp = p.hand[self.attacker as usize & 1];
            if is_drop(m) {
                tmp[m_drop(m) as usize] -= 1;
            } else {
                let cap = at!(p.b, m_to(m)) as i32;
                if cap != 0 { tmp[at!(DEMO_T, ptype(cap)) as usize] += 1; }
            }
            let mut x = 0x9E37_79B9_7F4A_7C15u64;
            for t in 1..8usize {
                x = (x ^ (tmp[t] as u64).wrapping_add(t as u64 * 131)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
            }
            return ((x ^ (x >> 32)) as u32) & PH_VAL_MASK;
        }
        if is_drop(m) { return a - (1u32 << at!(PH_SHIFT, m_drop(m))); }
        let cap = at!(p.b, m_to(m)) as i32;
        if cap == 0 { return a; }
        a + (1u32 << at!(PH_SHIFT, at!(DEMO_T, ptype(cap))))
    }
    #[cold]
    fn poll(&mut self) -> bool {
        self.stop_reason = if STOP.load(Relaxed) != 0 { 3 } else if self.nodes > self.limit { 1 } else if now() - self.t0 > self.tlimit { 2 } else { return false };
        true
    }
    #[inline(always)]
    unsafe fn finish_win(&mut self, bkey: u64, h: u32, best_mv: u16, plies: u16, effort: i64, cur_ply: usize) -> i32 {
        let dn = if plies == PLIES_NONE { INF } else { sh_dn(plies as i32) };
        self.tt_store_win(bkey, h, best_mv, plies, effort, cur_ply);
        self.ret_pn = 0;
        self.ret_dn = dn;
        self.ret_hand = h;
        self.ret_hand_ok = true;
        self.ret_lo = NO_REP;
        self.ret_hi = 0;
        self.ret_plies = plies;
        self.ret_best = best_mv;
        0
    }
    #[inline(always)]
    unsafe fn finish_loss(&mut self, bkey: u64, h: u32, best_mv: u16, lo: u16, hi: u16, effort: i64, cur_ply: usize) -> i32 {
        if lo == NO_REP {
            self.tt_store_loss(bkey, h, best_mv, effort, cur_ply);
        } else {
            self.tt_store_cond(bkey, h, lo, hi, cur_ply);
        }
        self.ret_pn = INF;
        self.ret_dn = 0;
        self.ret_hand = h;
        self.ret_hand_ok = true;
        self.ret_lo = lo;
        self.ret_hi = hi;
        self.ret_plies = PLIES_NONE;
        self.ret_best = best_mv;
        0
    }
    unsafe fn mid<const OR: bool, const DEEP: bool>(&mut self, p: &mut Pos, thpn: i32, thdn: i32, first_visit: bool) -> i32 {
        if STOP.load(Relaxed) != 0 { self.stop_reason = 3; return ABORT; }
        let start_nodes = self.nodes;
        self.nodes = start_nodes + 1;
        if self.nodes & self.poll_mask as i64 == 0 && self.poll() { return ABORT; }
        if self.pathlen >= MAX_DEPTH { self.stop_reason = 4; return ABORT; }
        if self.tt_used > self.tt_grow_thresh && self.tt_bmask < self.tt_full_mask {
            self.tt_grow();
        }
        let cur_ply = self.pathlen - 1;
        let bkey = p.bkey;
        let mlh_k = Ctx::mlh_key(p, OR);
        if !first_visit { self.mlh_prefetch(mlh_k); }
        let (a, d) = (self.hand_of(p, self.attacker), if self.sup_ok { hand_pack32(p, self.attacker ^ 1) } else { 0 });
        if cur_ply > 0 && !first_visit {
            let pr = self.tt_probe(bkey, a, cur_ply);
            if pr.hit {
                if pr.pn == 0 {
                    self.ret_pn = 0; self.ret_dn = pr.dn; self.ret_hand = pr.hand; self.ret_hand_ok = true;
                    self.ret_lo = NO_REP; self.ret_hi = 0; self.ret_plies = pr.plies; self.ret_best = pr.best_mv;
                    return 0;
                }
                if pr.dn == 0 {
                    self.ret_pn = INF; self.ret_dn = 0; self.ret_hand = pr.hand; self.ret_hand_ok = true;
                    self.ret_lo = pr.lo; self.ret_hi = pr.hi; self.ret_plies = PLIES_NONE; self.ret_best = pr.best_mv;
                    return 0;
                }
                if pr.pn >= thpn || pr.dn >= thdn {
                    self.ret_pn = pr.pn; self.ret_dn = pr.dn; self.ret_hand_ok = false;
                    self.ret_lo = NO_REP; self.ret_hi = 0; self.ret_plies = PLIES_NONE; self.ret_best = 0;
                    return 0;
                }
            }
        }

        let mv_ptr = self.mv_buf;
        self.moves_of(p, &mut *mv_ptr, OR, first_visit);
        let nm = (*mv_ptr).n;
        let dk = at!(p.ksq, self.attacker ^ 1) as i32;
        if OR {
            if nm == 0 {
                let h = if self.sup_ok { ph_fill_owned(a, d) } else { a };
                return self.finish_loss(bkey, h, 0, NO_REP, 0, 1, cur_ply);
            }
            if first_visit && self.mate1_with(p, (*mv_ptr).all()) {
                let h = if self.sup_ok { self.hand_before32(p, self.probe_mv, self.probe_hand, true) } else { a };
                debug_assert!(!self.sup_ok || ph_le(h, a));
                let pmv = pack_mv(self.probe_mv);
                if DEEP && cur_ply >= 4 {
                    self.pat_put(self.pat_sig_short(dk, cur_ply), pmv);
                    if cur_ply >= 10 { self.pat_put(self.pat_sig_long(dk, cur_ply), pmv); }
                }
                return self.finish_win(bkey, h, pmv, 1, 1, cur_ply);
            }
        } else if nm == 0 {
            let h = self.block_kinds32(p, a, d);
            debug_assert!(!self.sup_ok || ph_le(h, a));
            return self.finish_win(bkey, h, 0, 0, 1, cur_ply);
        }

        let occ = p.occ();
        let dense = DEEP && (occ.count_ones() >= DENSE_OCC);
        let f_lazy_full = dense;
        let f_lazy_unsup = DEEP && !dense;
        let cap: i64 = if DEEP { 1 } else { 2 };
        let eps: i64 = if DEEP { 64 } else { 32 };

        let start = self.child_pool.len();
        self.child_pool.reserve(nm);
        let dst = self.child_pool.as_mut_ptr().add(start);
        let src = (*mv_ptr).m.as_ptr() as *const i32;

        let def = self.attacker ^ 1;
        let (mut head_to, mut tail, mut head_unsup) = (-1, 0usize, false);
        for i in 0..nm {
            let m = *src.add(i);
            let cbk = p.child_bkey(m);
            let mut pl_fl = CHILD_PL_NONE;
            if !OR && is_drop(m) {
                let to = m_to(m);
                if head_to == to {
                    (*dst.add(tail)).next = i as u16;
                    if !f_lazy_full { pl_fl |= CF_WAIT; }
                    if head_unsup { pl_fl |= CF_UNSUP; }
                } else if f_lazy_unsup {
                    head_unsup = !p.is_attacked_occ(to, def, occ);
                    if head_unsup { pl_fl |= CF_UNSUP; }
                } else {
                    head_unsup = false;
                }
                head_to = to;
                tail = i;
            } else {
                head_to = -1;
                head_unsup = false;
            }
            dst.add(i).write(Child {
                bkey: cbk, mv: m, pn: 1, dn: 1, hand: 0,
                next: CHILD_NONE, lo: NO_REP, hi: 0, pl_fl,
            });
            if (pl_fl & CF_WAIT) == 0 {
                self.tt_prefetch(cbk);
            }
        }
        self.child_pool.set_len(start + nm);

        let pat_hint = if OR && DEEP && self.pat_dirty && nm > 1 && cur_ply >= 4 {
            let h1 = if cur_ply >= 10 { self.pat_get(self.pat_sig_long(dk, cur_ply)) } else { 0 };
            if h1 != 0 { h1 } else { self.pat_get(self.pat_sig_short(dk, cur_ply)) }
        } else { 0 };

        let child_ply = self.pathlen;
        let exact_rep = !self.sup_ok;
        let mut pat_idx = usize::MAX;
        let mut atk_seen: Bb = 0;
        let mut atk_cache = [MaybeUninit::<u8>::uninit(); 81];
        for i in 0..nm {
            let slot = self.child_pool.as_mut_ptr().add(start + i);
            if ((*slot).pl_fl & CF_WAIT) != 0 {
                continue;
            }
            let m = (*slot).mv;
            let cbk = (*slot).bkey;
            let ca = self.attacker_hand_after32(p, m, a, OR);
            if OR && pat_hint != 0 && pack_mv(m) == pat_hint { pat_idx = i; }
            let rep = self.path_repeat(cbk, ca, exact_rep);
            if rep >= 0 {
                let rh = self.path.get_unchecked(rep as usize).hand;
                (*slot).pn = INF;
                (*slot).dn = 0;
                (*slot).hand = rh;
                (*slot).lo = rep as u16;
                (*slot).hi = rep as u16;
                (*slot).pl_fl |= CF_SEEN | CF_HAND;
                if !OR {
                    let (mut lo, mut hi) = (rep as u16, rep as u16);
                    if lo >= cur_ply as u16 { lo = NO_REP; hi = 0; }
                    else if hi >= cur_ply as u16 { hi = (cur_ply - 1) as u16; }
                    let h = if self.sup_ok {
                        let mut pool = a + d;
                        if is_drop(m) { pool -= 1u32 << at!(PH_SHIFT, m_drop(m)); }
                        ph_min(pool, rh)
                    } else { a };
                    debug_assert!(!self.sup_ok || ph_le(a, h));
                    self.child_pool.truncate(start);
                    return self.finish_loss(bkey, h, pack_mv(m), lo, hi, self.nodes - start_nodes, cur_ply);
                }
                continue;
            }
            let pr = self.tt_probe(cbk, ca, child_ply);
            if pr.hit {
                (*slot).pn = pr.pn;
                (*slot).dn = pr.dn;
                (*slot).hand = pr.hand;
                (*slot).lo = pr.lo;
                (*slot).hi = pr.hi;
                (*slot).pl_fl = c_set_plies((*slot).pl_fl, pr.plies) | CF_SEEN | if pr.has_hand { CF_HAND } else { 0 };
                if OR && pr.pn == 0 {
                    let h = if self.sup_ok { self.hand_before32(p, m, pr.hand, true) } else { a };
                    debug_assert!(!self.sup_ok || ph_le(h, a));
                    let pl = if pr.plies == PLIES_NONE { PLIES_NONE } else { pr.plies.saturating_add(1).min(SH_MAX as u16) };
                    let pmv = pack_mv(m);
                    if DEEP && cur_ply >= 4 {
                        self.pat_put(self.pat_sig_short(dk, cur_ply), pmv);
                        if cur_ply >= 10 { self.pat_put(self.pat_sig_long(dk, cur_ply), pmv); }
                    }
                    self.child_pool.truncate(start);
                    return self.finish_win(bkey, h, pmv, pl, self.nodes - start_nodes, cur_ply);
                }
                if !OR && pr.dn == 0 {
                    let (mut lo, mut hi) = (pr.lo, pr.hi);
                    if lo != NO_REP {
                        if lo >= cur_ply as u16 { lo = NO_REP; hi = 0; }
                        else if hi >= cur_ply as u16 { hi = (cur_ply - 1) as u16; }
                    }
                    let h = if self.sup_ok {
                        let mut pool = a + d;
                        if is_drop(m) { pool -= 1u32 << at!(PH_SHIFT, m_drop(m)); }
                        ph_min(pool, pr.hand)
                    } else { a };
                    debug_assert!(!self.sup_ok || ph_le(a, h));
                    self.child_pool.truncate(start);
                    return self.finish_loss(bkey, h, pack_mv(m), lo, hi, self.nodes - start_nodes, cur_ply);
                }
            } else if OR {
                let (ipn, idn) = self.init_pn_dn_or::<DEEP>(p, m, occ, dk, &mut atk_seen, &mut atk_cache);
                (*slot).pn = ipn;
                (*slot).dn = idn;

            } else if dense && !is_drop(m) && m_from(m) == dk {
                let fl = self.king_flights(p, dk, m_to(m), def, occ);
                (*slot).pn = (fl + 1).max(1);
            }
        }

        loop {
            let (mut best, mut best2, mut sum, mut big, mut max_y, mut capped, mut open_cnt, mut plies, mut has_wait);
            let (x, mut best_cy) = loop {
                (best, best2, sum, big, max_y, capped, open_cnt, plies, has_wait) =
                    (usize::MAX, INF, 0i64, 0i32, 0i32, 0i64, 0i64, if OR { SH_MAX + 1 } else { -1 }, false);
                let mut again = false;
                let base_ptr = self.child_pool.as_ptr().add(start);
                let mut top = ((INF as u64) << 32) | INF as u64;
                if OR {
                    for i in 0..nm {
                        let c = &*base_ptr.add(i);
                        let (cpn, cdn) = (c.pn, c.dn);
                        debug_assert!(cpn != 0 && (cdn != 0 || cpn == INF) && c.next == CHILD_NONE && c.pl_fl & CF_WAIT == 0);
                        max_y = max_y.max(cdn);
                        capped += (cdn as i64).min(cap);
                        let k = ((cpn as u64) << 32) | (INF - cdn) as u64;
                        best2 = best2.min(cpn.max((top >> 32) as i32));
                        best = std::hint::select_unpredictable(k < top, i, best);
                        top = top.min(k);
                    }
                    break ((top >> 32) as i32, INF - top as u32 as i32);
                }
                for i in 0..nm {
                    let c = &*base_ptr.add(i);
                    let pf = c.pl_fl;
                    if (pf & CF_WAIT) != 0 { has_wait = true; continue; }
                    let (cpn, cdn) = (c.pn, c.dn);
                    if cpn == 0 {
                        let pl = c_plies(pf);
                        let l = if pl == CHILD_PL_NONE { -1 } else { pl as i32 };
                        if if OR { l >= 0 && l < plies } else { l > plies } { plies = l; }
                    }
                    let (cx, cy) = if OR { (cpn, cdn) } else { (cdn, cpn) };
                    if cy == 0 {
                        if !f_lazy_full && c.next != CHILD_NONE {
                            let nxt = c.next as usize;
                            let (nmv, nbk, was_wait) = {
                                let n = self.child_pool.get_unchecked_mut(start + nxt);
                                let ww = (n.pl_fl & CF_WAIT) != 0;
                                if ww { n.pl_fl &= !CF_WAIT; }
                                (n.mv, n.bkey, ww)
                            };
                            if was_wait {
                                again = true;
                                let rep = self.path_repeat(nbk, a, exact_rep);
                                if rep >= 0 {
                                    let rh = self.path.get_unchecked(rep as usize).hand;
                                    let (mut lo, mut hi) = (rep as u16, rep as u16);
                                    if lo >= cur_ply as u16 { lo = NO_REP; hi = 0; }
                                    else if hi >= cur_ply as u16 { hi = (cur_ply - 1) as u16; }
                                    let h = if self.sup_ok {
                                        let mut pool = a + d;
                                        if is_drop(nmv) { pool -= 1u32 << at!(PH_SHIFT, m_drop(nmv)); }
                                        ph_min(pool, rh)
                                    } else { a };
                                    debug_assert!(!self.sup_ok || ph_le(a, h));
                                    self.child_pool.truncate(start);
                                    return self.finish_loss(bkey, h, pack_mv(nmv), lo, hi, self.nodes - start_nodes, cur_ply);
                                }
                                let pr = self.tt_probe(nbk, a, child_ply);
                                if pr.hit {
                                    if pr.dn == 0 {
                                        let (mut lo, mut hi) = (pr.lo, pr.hi);
                                        if lo != NO_REP {
                                            if lo >= cur_ply as u16 { lo = NO_REP; hi = 0; }
                                            else if hi >= cur_ply as u16 { hi = (cur_ply - 1) as u16; }
                                        }
                                        let h = if self.sup_ok {
                                            let mut pool = a + d;
                                            if is_drop(nmv) { pool -= 1u32 << at!(PH_SHIFT, m_drop(nmv)); }
                                            ph_min(pool, pr.hand)
                                        } else { a };
                                        debug_assert!(!self.sup_ok || ph_le(a, h));
                                        self.child_pool.truncate(start);
                                        return self.finish_loss(bkey, h, pack_mv(nmv), lo, hi, self.nodes - start_nodes, cur_ply);
                                    }
                                    let n = self.child_pool.get_unchecked_mut(start + nxt);
                                    n.pn = pr.pn;
                                    n.dn = pr.dn;
                                    n.hand = pr.hand;
                                    n.lo = pr.lo;
                                    n.hi = pr.hi;
                                    n.pl_fl = c_set_plies(n.pl_fl, pr.plies) | CF_SEEN | if pr.has_hand { CF_HAND } else { 0 };
                                } else if dense && !is_drop(nmv) && m_from(nmv) == dk {
                                    let fl = self.king_flights(p, dk, m_to(nmv), def, occ);
                                    self.child_pool.get_unchecked_mut(start + nxt).pn = (fl + 1).max(1);
                                }
                            }
                        }
                        continue;
                    }
                    if !OR && f_lazy_full && is_drop(c.mv) && open_cnt >= 1 {
                        has_wait = true;
                        break;
                    }
                    if !OR && f_lazy_unsup && (pf & CF_UNSUP) != 0 && open_cnt >= 1 {
                        has_wait = true;
                        continue;
                    }
                    open_cnt += 1;
                    if OR || DEEP {
                        if cy > max_y { max_y = cy; }
                        capped += (cy as i64).min(cap);
                    } else if cy > INF / 16 {
                        big = big.max(cy);
                    } else {
                        sum += cy as i64;
                    }
                    let k = ((cx as u64) << 32) | (INF - cy) as u64;
                    best2 = best2.min(cx.max((top >> 32) as i32));
                    best = std::hint::select_unpredictable(k < top, i, best);
                    top = top.min(k);
                }
                if !again { break ((top >> 32) as i32, INF - top as u32 as i32); }
            };

            let mut pat_boost = 0i32;
            if OR && pat_idx != usize::MAX && best != usize::MAX && pat_idx != best {
                let pc = *self.child_pool.get_unchecked(start + pat_idx);
                if pc.pn > 0 && pc.dn > 0 && pc.pn <= 4 && pc.pn < thpn {
                    best2 = best2.min(x);
                    best = pat_idx;
                    best_cy = pc.dn;
                    pat_boost = pc.pn + 1;
                }
            }

            let s = if OR || DEEP {
                if !OR && open_cnt == 0 { 0 }
                else if max_y >= INF { INF as i64 }
                else { max_y as i64 + (capped - (max_y as i64).min(cap)) }
            } else {
                sum + big as i64
            };
            let mut y = if s >= INF as i64 { if x == 0 { INF } else { INF - 1 } } else { s as i32 };
            if has_wait && y < INF - 1 { y += 1; }
            let (pn, dn) = if OR { (x, y) } else { (y, x) };
            if pn >= thpn || dn >= thdn {
                let effort = self.nodes - start_nodes;
                if pn == 0 {
                    let pl = if (0..=SH_MAX).contains(&plies) { (plies + 1).min(SH_MAX) as u16 } else { PLIES_NONE };
                    let (h, bmv) = if OR {
                        let c = *self.child_pool.get_unchecked(start + best);
                        let ch = if (c.pl_fl & CF_HAND) != 0 { c.hand } else { self.attacker_hand_after32(p, c.mv, a, true) };
                        (if self.sup_ok { self.hand_before32(p, c.mv, ch, true) } else { a }, pack_mv(c.mv))
                    } else {
                        let mut h = self.block_kinds32(p, a, d);
                        if self.sup_ok {
                            for i in 0..nm {
                                let c = *self.child_pool.get_unchecked(start + i);
                                let ch = if (c.pl_fl & CF_HAND) != 0 { c.hand } else { a };
                                h = ph_max(h, ch);
                            }
                        }
                        (h, 0)
                    };
                    debug_assert!(!self.sup_ok || ph_le(h, a));
                    if OR && DEEP && cur_ply >= 4 && bmv != 0 {
                        self.pat_put(self.pat_sig_short(dk, cur_ply), bmv);
                        if cur_ply >= 10 { self.pat_put(self.pat_sig_long(dk, cur_ply), bmv); }
                    }
                    self.child_pool.truncate(start);
                    return self.finish_win(bkey, h, bmv, pl, effort, cur_ply);
                } else if dn == 0 {
                    let (mut lo, mut hi) = (NO_REP, 0u16);
                    let (h, bmv) = if OR {
                        let mut h = if self.sup_ok { a + d } else { a };
                        for i in 0..nm {
                            let c = *self.child_pool.get_unchecked(start + i);
                            if c.lo != NO_REP && c.lo < cur_ply as u16 {
                                lo = lo.min(c.lo);
                                hi = hi.max(c.hi.min((cur_ply - 1) as u16));
                            }
                            if self.sup_ok {
                                let ch = if (c.pl_fl & CF_HAND) != 0 { c.hand } else { self.attacker_hand_after32(p, c.mv, a, true) };
                                h = ph_min(h, self.hand_before32(p, c.mv, ch, true));
                            }
                        }
                        if self.sup_ok { h = ph_zero_where_zero(h, a); }
                        (h, 0)
                    } else {
                        let c = *self.child_pool.get_unchecked(start + best);
                        if c.lo != NO_REP && c.lo < cur_ply as u16 {
                            lo = c.lo;
                            hi = c.hi.min((cur_ply - 1) as u16);
                        }
                        let h = if self.sup_ok {
                            let mut pool = a + d;
                            if is_drop(c.mv) { pool -= 1u32 << at!(PH_SHIFT, m_drop(c.mv)); }
                            let ch = if (c.pl_fl & CF_HAND) != 0 { c.hand } else { a };
                            ph_min(pool, ch)
                        } else { a };
                        (h, pack_mv(c.mv))
                    };
                    debug_assert!(!self.sup_ok || ph_le(a, h));
                    self.child_pool.truncate(start);
                    return self.finish_loss(bkey, h, bmv, lo, hi, effort, cur_ply);
                } else {
                    self.tt_store_open(bkey, a, pn, dn, effort, cur_ply);
                    if first_visit {
                        self.mlh_store(mlh_k, start, nm);
                    }
                    self.ret_pn = pn;
                    self.ret_dn = dn;
                    self.ret_hand_ok = false;
                    self.ret_lo = NO_REP;
                    self.ret_hi = 0;
                    self.ret_plies = PLIES_NONE;
                    self.ret_best = 0;
                    self.child_pool.truncate(start);
                    return 0;
                }
            }
            let b = *self.child_pool.get_unchecked(start + best);
            let room = ((best2 as i64 + 1 + ((best2 as i64 * eps) >> 8)).min(INF as i64) as i32).max(pat_boost);
            let (ctp, ctd) = if OR {
                let td = if thdn >= INF {
                    INF
                } else {
                    let need_small = best_cy as i64 + (thdn as i64 - y as i64);
                    let other_capped = capped - (best_cy as i64).min(cap) + has_wait as i64;
                    let raw = if need_small <= cap { need_small } else { thdn as i64 - other_capped };
                    raw.max(best_cy as i64 + 1).min(INF as i64) as i32
                };
                (thpn.min(room), td)
            } else if DEEP {
                let tp = if thpn >= INF {
                    INF
                } else {
                    let need_small = best_cy as i64 + (thpn as i64 - y as i64);
                    let other_capped = capped - (best_cy as i64).min(cap) + has_wait as i64;
                    let raw = if need_small <= cap { need_small } else { thpn as i64 - other_capped };
                    raw.max(best_cy as i64 + 1).min(INF as i64) as i32
                };
                (tp, thdn.min(room))
            } else {
                let tp = (thpn as i64 - (pn - best_cy) as i64).min(INF as i64) as i32;
                (tp, thdn.min(room))
            };
            let fv = (b.pl_fl & CF_SEEN) == 0;
            self.child_pool.get_unchecked_mut(start + best).pl_fl |= CF_SEEN;
            if DEEP { *self.pat_moves.get_unchecked_mut(cur_ply) = pack_mv(b.mv); }
            let u = p.make(b.mv);
            let ca = self.hand_of(p, self.attacker);
            self.path_push(p.bkey, ca);
            let crn = if OR { self.mid::<false, DEEP>(p, ctp, ctd, fv) } else { self.mid::<true, DEEP>(p, ctp, ctd, fv) };
            self.path_pop();
            p.unmake(&u);
            if crn == ABORT { self.child_pool.truncate(start); return ABORT; }

            if OR && self.ret_pn == 0 {
                let ch = if self.ret_hand_ok { self.ret_hand } else { ca };
                let h = if self.sup_ok { self.hand_before32(p, b.mv, ch, true) } else { a };
                debug_assert!(!self.sup_ok || ph_le(h, a));
                let pl = if self.ret_plies == PLIES_NONE { PLIES_NONE } else { self.ret_plies.saturating_add(1).min(SH_MAX as u16) };
                let pmv = pack_mv(b.mv);
                if DEEP && cur_ply >= 4 {
                    self.pat_put(self.pat_sig_short(dk, cur_ply), pmv);
                    if cur_ply >= 10 { self.pat_put(self.pat_sig_long(dk, cur_ply), pmv); }
                }
                self.child_pool.truncate(start);
                return self.finish_win(bkey, h, pmv, pl, self.nodes - start_nodes, cur_ply);
            }
            if !OR && self.ret_dn == 0 {
                let (mut lo, mut hi) = (self.ret_lo, self.ret_hi);
                if lo != NO_REP {
                    if lo >= cur_ply as u16 { lo = NO_REP; hi = 0; }
                    else if hi >= cur_ply as u16 { hi = (cur_ply - 1) as u16; }
                }
                let ch = if self.ret_hand_ok { self.ret_hand } else { a };
                let h = if self.sup_ok {
                    let mut pool = a + d;
                    if is_drop(b.mv) { pool -= 1u32 << at!(PH_SHIFT, m_drop(b.mv)); }
                    ph_min(pool, ch)
                } else { a };
                debug_assert!(!self.sup_ok || ph_le(a, h));
                self.child_pool.truncate(start);
                return self.finish_loss(bkey, h, pack_mv(b.mv), lo, hi, self.nodes - start_nodes, cur_ply);
            }

            {
                let slot = self.child_pool.get_unchecked_mut(start + best);
                slot.pn = self.ret_pn;
                slot.dn = self.ret_dn;
                slot.hand = self.ret_hand;
                slot.lo = self.ret_lo;
                slot.hi = self.ret_hi;
                slot.pl_fl = c_set_plies(slot.pl_fl, self.ret_plies);
                if self.ret_hand_ok { slot.pl_fl |= CF_HAND; } else { slot.pl_fl &= !CF_HAND; }
            }

            if !OR && self.sup_ok && self.ret_pn == 0 && is_drop(b.mv) && self.ret_best != 0 && b.next != CHILD_NONE {
                let take = unpack_mv(self.ret_best);
                let to = m_to(b.mv);
                if !is_drop(take) && m_to(take) == to {
                    let src = m_from(take);
                    let moved = at!(p.b, src) as i32;
                    if moved != 0 && pcolor(moved) == self.attacker {
                        let mt = ptype(moved);
                        let npc = mkpc(if m_promo(take) != 0 { at!(PROMO_T, mt) } else { mt }, self.attacker);
                        let take_bkey = bkey ^ at!(TAB.z_piece, moved, src) ^ at!(TAB.z_piece, npc, to);
                        #[cfg(debug_assertions)]
                        {
                            let u1 = p.make(b.mv);
                            let u2 = p.make(take);
                            debug_assert_eq!(take_bkey, p.bkey);
                            p.unmake(&u2);
                            p.unmake(&u1);
                        }
                        if let Some((qh, qpl)) = self.tt_probe_win(take_bkey, a) {
                            let sh_pl = if qpl == PLIES_NONE { PLIES_NONE } else { qpl.saturating_add(1).min(SH_MAX as u16) };
                            let sh_dn_v = if sh_pl == PLIES_NONE { INF } else { sh_dn(sh_pl as i32) };
                            let mut nxt = b.next;
                            while nxt != CHILD_NONE {
                                let ns = self.child_pool.get_unchecked_mut(start + nxt as usize);
                                let next_nxt = ns.next;
                                if ns.pn != 0 {
                                    let dt = m_drop(ns.mv);
                                    let sh = at!(PH_SHIFT, dt);
                                    let h_share = if (qh >> sh) & at!(PH_MASK, dt) != 0 { qh - (1u32 << sh) } else { qh };
                                    debug_assert!(ph_le(h_share, a));
                                    ns.pn = 0;
                                    ns.dn = sh_dn_v;
                                    ns.hand = h_share;
                                    ns.pl_fl = (c_set_plies(ns.pl_fl, sh_pl) & !CF_WAIT) | CF_SEEN | CF_HAND;
                                    let nbk = ns.bkey;
                                    self.tt_store_win(nbk, h_share, self.ret_best, sh_pl, 1, child_ply);
                                }
                                nxt = next_nxt;
                            }
                        }
                    }
                }
            }
        }
    }

    pub fn solve(&mut self, p: &mut Pos, limit: i64, tlimit: f64) -> i32 {
        self.solve_inner(p, limit, tlimit, false)
    }

    pub fn solve_inner(&mut self, p: &mut Pos, limit: i64, tlimit: f64, keep_lemmas: bool) -> i32 {
        self.attacker = p.side;
        self.sup_ok = sup_fits(p);
        if keep_lemmas && !self.tt.is_null() && self.gen != 0 {
            unsafe { self.clear_open_cond(); }
            if self.pat_dirty {
                unsafe { std::ptr::write_bytes(self.pat_hints, 0, 1 << 16); }
                self.pat_dirty = false;
            }
        } else {
            self.reset_solve_tt();
        }
        self.child_pool.clear();
        self.stop_reason = 0;
        self.poll_mask = if tlimit <= 0.02 { 63 } else if tlimit <= 0.05 { 255 } else if tlimit <= 0.25 { 1023 } else { 8191 };
        self.nodes = 0;
        self.t0 = now();
        self.tlimit = tlimit;
        let a = self.hand_of(p, self.attacker);
        let need_p2 = if p.occ().count_ones() >= 22 { limit >= PASS1_BUDGET * 2 } else { limit > PASS1_BUDGET };
        self.limit = if need_p2 { PASS1_BUDGET } else { limit };
        let r1 = unsafe {
            self.path_clear();
            self.path_push(p.bkey, a);
            let r = self.mid::<true, false>(p, INF, INF, true);
            self.path_clear();
            r
        };
        self.child_pool.clear();
        if r1 != ABORT {
            return if self.ret_pn == 0 { 1 } else if self.ret_dn == 0 { 0 } else { 2 };
        }
        if !need_p2 || self.stop_reason != 1 || now() - self.t0 >= self.tlimit || STOP.load(Relaxed) != 0 {
            return 2;
        }
        unsafe { self.clear_open_cond(); }
        self.stop_reason = 0;
        self.limit = limit;
        let r2 = unsafe {
            self.path_clear();
            self.path_push(p.bkey, a);
            let r = self.mid::<true, true>(p, INF, INF, true);
            self.path_clear();
            r
        };
        self.child_pool.clear();
        if r2 == ABORT { return 2; }
        if self.ret_pn == 0 { 1 } else if self.ret_dn == 0 { 0 } else { 2 }
    }
}
