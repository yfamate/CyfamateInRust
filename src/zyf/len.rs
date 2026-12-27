#![allow(static_mut_refs, clippy::missing_safety_doc)]
use crate::zyf::pos::*;
use crate::zyf::probe::unpack_mv;
use crate::zyf::table::*;
use std::sync::atomic::Ordering::Relaxed;

const LM_SIZE: usize = 1 << 22;
const LM_LIMIT: i64 = 200_000_000;
const NO_PROOF: u16 = 0xFFFF;
const CUT_BASE: u16 = 32768;
#[derive(Clone, Copy, PartialEq)]
enum Miss { Proof, Cut }
struct Abort;

fn stopped() -> bool { STOP.load(Relaxed) != 0 }

pub fn usi(m: i32) -> String {
    let sq = |s: i32| [b'1' + (8 - col(s)) as u8, b'a' + rnk(s) as u8];
    let t = sq(m_to(m));
    let mut v = if is_drop(m) { vec![b"?PLNSGBR"[m_drop(m) as usize & 7], b'*'] } else { sq(m_from(m)).to_vec() };
    v.extend(t);
    if !is_drop(m) && m_promo(m) != 0 { v.push(b'+'); }
    v.into_iter().map(char::from).collect()
}

impl Ctx {
    fn lm_start(&mut self, budget: f64, honor_stop: bool) {
        if self.lm_key.is_null() {
            self.lm_key = table(LM_SIZE, "lm_key");
            self.lm_val = table(LM_SIZE, "lm_val");
            self.lm_used = table(LM_SIZE, "lm_used");
        }
        unsafe { std::ptr::write_bytes(self.lm_used, 0, LM_SIZE) };
        self.lm_nodes = 0;
        self.lm_limit = LM_LIMIT;
        self.lm_honor_stop = honor_stop;
        self.lm_deadline = if budget > 0.0 { now() + budget } else { 0.0 };
    }
    fn lm_late(&self) -> bool { self.lm_deadline > 0.0 && now() >= self.lm_deadline }
    fn lm_slot(&self, h: u64) -> Option<usize> { (0..6).map(|j| (h as usize).wrapping_add(j) & (LM_SIZE - 1)).find(|&x| unsafe { *self.lm_used.add(x) == 0 || *self.lm_key.add(x) == h }) }
    fn lm_get(&self, h: u64) -> Option<u16> { self.lm_slot(h).filter(|&x| unsafe { *self.lm_used.add(x) } != 0).map(|x| unsafe { *self.lm_val.add(x) }) }
    fn lm_put(&mut self, h: u64, v: u16) {
        let x = self.lm_slot(h).unwrap_or(h as usize & (LM_SIZE - 1));
        unsafe { *self.lm_used.add(x) = 1; *self.lm_key.add(x) = h; *self.lm_val.add(x) = v; }
    }

    unsafe fn proof_len(&mut self, p: &mut Pos, cap: i32, cyc: &mut bool) -> Result<i32, Miss> {
        *cyc = false;
        if stopped() || self.lm_late() || cap < 0 { return Err(Miss::Cut); }
        self.lm_nodes += 1;
        if self.lm_nodes & 4095 == 0 && self.lm_late() { return Err(Miss::Cut); }
        let h = p.full_key() ^ 0xD6E8FEB86659FD93;
        match self.lm_get(h) {
            Some(NO_PROOF) => return Err(Miss::Proof),
            Some(v) if v < CUT_BASE => return Ok(v as i32),
            Some(v) if cap <= (v - CUT_BASE) as i32 => return Err(Miss::Cut),
            _ => {}
        }
        let or = p.side == self.attacker;
        let mut l = Moves::new();
        if or {
            if cap > 0 { p.gen_checks(&mut l); }
        } else {
            p.gen_legal(&mut l);
            if l.n == 0 { self.lm_put(h, 0); return Ok(0); }
        }
        if cap == 0 { self.lm_put(h, CUT_BASE); return Err(Miss::Cut); }
        let exact_rep = !self.sup_ok;
        let mut res = Err(Miss::Proof);
        let mut hit_cyc = false;
        let pref = if or {
            let a = self.hand_of(p, self.attacker);
            self.tt_is_proved(p.bkey, a).and_then(|(bm, _)| if bm != 0 { Some(unpack_mv(bm)) } else { None })
        } else { None };
        if let Some(pm) = pref {
            if l.all().contains(&pm) {
                let u = p.make(pm);
                let ca = self.hand_of(p, self.attacker);
                let r = if p.is_mated() {
                    Ok(0)
                } else if self.path_repeat(p.bkey, ca, exact_rep) >= 0 {
                    hit_cyc = true;
                    Err(Miss::Proof)
                } else if self.tt_is_proved(p.bkey, ca).is_some() {
                    self.path_push(p.bkey, ca);
                    let mut sc = false;
                    let rr = self.proof_len(p, cap - 1, &mut sc);
                    self.path_pop();
                    hit_cyc |= sc;
                    rr
                } else {
                    Err(Miss::Proof)
                };
                p.unmake(&u);
                if let Ok(n) = r {
                    let ans = n + 1;
                    if !hit_cyc { self.lm_put(h, ans as u16); }
                    return Ok(ans);
                }
            }
        }
        for &m in l.all() {
            if pref == Some(m) { continue; }
            let u = p.make(m);
            let ca = self.hand_of(p, self.attacker);
            let r = if or && p.is_mated() {
                Ok(0)
            } else if self.path_repeat(p.bkey, ca, exact_rep) >= 0 {
                hit_cyc = true;
                Err(Miss::Proof)
            } else if self.tt_is_proved(p.bkey, ca).is_some() {
                self.path_push(p.bkey, ca);
                let mut sc = false;
                let rr = self.proof_len(p, cap - 1, &mut sc);
                self.path_pop();
                hit_cyc |= sc;
                rr
            } else {
                Err(Miss::Proof)
            };
            p.unmake(&u);
            match (or, r) {
                (true, Ok(_)) => { res = r; break; }
                (true, Err(Miss::Cut)) => res = r,
                (true, _) => {}
                (false, Ok(n)) => res = Ok(res.map_or(n, |w| w.max(n))),
                (false, Err(_)) => { res = r; break; }
            }
        }
        let res = res.map(|n| n + 1);
        *cyc = hit_cyc;
        if !hit_cyc || res.is_ok() {
            self.lm_put(h, match res { Ok(n) => n as u16, Err(Miss::Cut) => CUT_BASE + cap.min(30000) as u16, Err(Miss::Proof) => NO_PROOF });
        }
        res
    }
    pub fn mate_len(&mut self, p: &Pos, maxd: i32, budget: f64) -> Option<i32> {
        let cap = maxd.min(3900);
        let a = self.hand_of(p, self.attacker);
        self.lm_start(budget.min(1.0), true);
        let proof_r = unsafe {
            self.path_clear();
            self.path_push(p.bkey, a);
            let r = self.proof_len(&mut p.clone(), cap, &mut false);
            self.path_clear();
            r
        };
        if let Ok(n @ 1..) = proof_r { return Some(n); }
        if let Some((_, pl)) = unsafe { self.tt_is_proved(p.bkey, a) } {
            if pl != PLIES_NONE && pl > 0 && (pl as i32) <= cap { return Some(pl as i32); }
        }
        self.lm_start(budget, true);
        let mut r = None;
        for d in (1..=maxd.min(25)).step_by(2) {
            unsafe {
                self.path_clear();
                self.path_push(p.bkey, a);
            }
            match unsafe { self.can_mate(&mut p.clone(), d, &mut false) } {
                Ok(true) => { r = Some(d); break; }
                Ok(false) => {}
                Err(Abort) => break,
            }
        }
        unsafe { self.path_clear(); }
        r
    }

    unsafe fn can_mate(&mut self, p: &mut Pos, rem: i32, rep: &mut bool) -> Result<bool, Abort> {
        if self.lm_honor_stop && (stopped() || self.lm_late()) { return Err(Abort); }
        *rep = false;
        self.lm_nodes += 1;
        if self.lm_nodes & 16383 == 0 && (self.lm_nodes > self.lm_limit || self.lm_late()) { return Err(Abort); }
        let h = p.full_key() ^ 0x9E3779B97F4A7C15u64.wrapping_mul((rem + 1) as u64);
        if let Some(v) = self.lm_get(h) { return Ok(v != 0); }
        let or = p.side == self.attacker;
        let mut l = Moves::new();
        if !or {
            p.gen_legal(&mut l);
            if l.n == 0 { self.lm_put(h, 1); return Ok(true); }
        }
        let ca = self.hand_of(p, self.attacker);
        if rem <= 0 || self.tt_is_uncond_disproved(p.bkey, ca) { self.lm_put(h, 0); return Ok(false); }
        if or { p.gen_checks(&mut l); }
        let (mut res, mut dep) = (!or, false);
        let exact_rep = !self.sup_ok;
        for &m in l.all() {
            let u = p.make(m);
            let cha = self.hand_of(p, self.attacker);
            let mut sub = true;
            let r = self.path_repeat(p.bkey, cha, exact_rep) < 0 && {
                self.path_push(p.bkey, cha);
                let r = self.can_mate(p, rem - 1, &mut sub)?;
                self.path_pop();
                r
            };
            dep |= sub;
            p.unmake(&u);
            if r == or { res = or; break; }
        }
        *rep = dep;
        if !dep { self.lm_put(h, res as u16); }
        Ok(res)
    }
    unsafe fn dist(&mut self, p: &mut Pos, cap: i32) -> Result<Option<i32>, Abort> {
        for d in 0..=cap {
            self.path_clear();
            self.path_push(p.bkey, self.hand_of(p, self.attacker));
            if self.can_mate(p, d, &mut false)? { return Ok(Some(d)); }
        }
        Ok(None)
    }
    unsafe fn pv_next(&mut self, p: &mut Pos, cur: i32) -> Result<Option<(i32, i32)>, Abort> {
        let att = p.side == self.attacker;
        let mut l = Moves::new();
        if att { p.gen_checks(&mut l) } else { p.gen_legal(&mut l) }
        let mut best: Option<(i32, i32)> = None;
        for &m in l.all() {
            let u = p.make(m);
            let d = self.dist(p, cur - 1)?;
            p.unmake(&u);
            if let Some(d) = d {
                if best.is_none_or(|(_, b)| if att { d < b } else { d > b }) { best = Some((m, d)); }
            }
        }
        Ok(best)
    }
    fn pv_from_tt(&mut self, p: &Pos, budget: f64, honor_stop: bool) -> Vec<i32> {
        let mut out = Vec::new();
        let mut cur_p = p.clone();
        let mut seen = std::collections::HashSet::new();
        let deadline = if budget > 0.0 { now() + budget } else { 0.0 };
        let mut re_solves = 0u32;
        let a0 = self.hand_of(&cur_p, self.attacker);
        let mut cur_pl = unsafe { self.tt_is_proved(cur_p.bkey, a0) }
            .map(|(_, pl)| if pl == PLIES_NONE { i32::MAX } else { pl as i32 })
            .unwrap_or(i32::MAX);
        for _ in 0..4000 {
            if honor_stop && stopped() { break; }
            if !seen.insert(cur_p.full_key()) { break; }
            let att = cur_p.side == self.attacker;
            let mut l = Moves::new();
            unsafe { if att { cur_p.gen_checks(&mut l) } else { cur_p.gen_legal(&mut l) } };
            if l.n == 0 { break; }
            let (pick, next_pl) = if att {
                let mut imm = None;
                for &m in l.all() {
                    let mated = unsafe {
                        let u = cur_p.make(m);
                        let ok = cur_p.is_mated();
                        cur_p.unmake(&u);
                        ok
                    };
                    if mated { imm = Some(m); break; }
                }
                if let Some(m) = imm {
                    (Some(m), 0)
                } else {
                    let a = self.hand_of(&cur_p, self.attacker);
                    let tt_mv = unsafe { self.tt_is_proved(cur_p.bkey, a) }
                        .and_then(|(bm, _)| if bm != 0 { Some(unpack_mv(bm)) } else { None })
                        .filter(|m| l.all().contains(m));
                    let mut chosen: Option<(i32, i32)> = None;
                    if let Some(m) = tt_mv {
                        let chk = unsafe {
                            let u = cur_p.make(m);
                            let ca = self.hand_of(&cur_p, self.attacker);
                            let fresh = !seen.contains(&cur_p.full_key());
                            let r = if fresh {
                                self.tt_is_proved(cur_p.bkey, ca).map(|(_, pl)| if pl == PLIES_NONE { i32::MAX - 1 } else { pl as i32 })
                            } else { None };
                            cur_p.unmake(&u);
                            r
                        };
                        if let Some(pl) = chk {
                            if pl < cur_pl || cur_pl == i32::MAX { chosen = Some((m, pl)); }
                        }
                    }
                    if chosen.is_none() {
                        let mut best_dec: Option<(i32, i32)> = None;
                        let mut best_any: Option<(i32, i32)> = None;
                        for &m in l.all() {
                            let chk = unsafe {
                                let u = cur_p.make(m);
                                let ca = self.hand_of(&cur_p, self.attacker);
                                let fresh = !seen.contains(&cur_p.full_key());
                                let r = if fresh {
                                    self.tt_is_proved(cur_p.bkey, ca).map(|(_, pl)| if pl == PLIES_NONE { i32::MAX - 1 } else { pl as i32 })
                                } else { None };
                                cur_p.unmake(&u);
                                r
                            };
                            if let Some(pl) = chk {
                                if pl < cur_pl && best_dec.is_none_or(|(_, b)| pl < b) { best_dec = Some((m, pl)); }
                                if best_any.is_none_or(|(_, b)| pl < b) { best_any = Some((m, pl)); }
                            }
                        }
                        chosen = best_dec.or(best_any);
                    }
                    if chosen.is_none() && re_solves < 8 && (deadline == 0.0 || now() < deadline) && !(honor_stop && stopped()) {
                        let rem = if deadline > 0.0 { (deadline - now()).max(0.05) } else { 2.0 };
                        if self.solve(&mut cur_p.clone(), 500_000, rem) == 1 {
                            re_solves += 1;
                            let a = self.hand_of(&cur_p, self.attacker);
                            if let Some((bm, pl)) = unsafe { self.tt_is_proved(cur_p.bkey, a) } {
                                cur_pl = if pl == PLIES_NONE { i32::MAX } else { pl as i32 };
                                if bm != 0 {
                                    let m = unpack_mv(bm);
                                    if l.all().contains(&m) {
                                        let npl = unsafe {
                                            let u = cur_p.make(m);
                                            let ca = self.hand_of(&cur_p, self.attacker);
                                            let r = self.tt_is_proved(cur_p.bkey, ca).map(|(_, p)| if p == PLIES_NONE { i32::MAX - 1 } else { p as i32 });
                                            cur_p.unmake(&u);
                                            r
                                        };
                                        chosen = Some((m, npl.unwrap_or(cur_pl.saturating_sub(1))));
                                    }
                                }
                            }
                            if chosen.is_none() {
                                if let Some(m) = self.first_mate_move(&cur_p, honor_stop) {
                                    chosen = Some((m, cur_pl.saturating_sub(1)));
                                }
                            }
                        }
                    }
                    match chosen { Some((m, pl)) => (Some(m), pl), None => (None, 0) }
                }
            } else {
                let mut best_dec: Option<(i32, i32, bool)> = None;
                let mut best_any: Option<(i32, i32, bool)> = None;
                for &m in l.all() {
                    let chk = unsafe {
                        let u = cur_p.make(m);
                        let ca = self.hand_of(&cur_p, self.attacker);
                        let fresh = !seen.contains(&cur_p.full_key());
                        let r = if fresh {
                            self.tt_is_proved(cur_p.bkey, ca).map(|(_, pl)| if pl == PLIES_NONE { 0 } else { pl as i32 })
                        } else { None };
                        cur_p.unmake(&u);
                        r
                    };
                    if let Some(pl) = chk {
                        let nd = !is_drop(m);
                        if pl < cur_pl && best_dec.is_none_or(|(_, bpl, bnd)| pl > bpl || (pl == bpl && nd && !bnd)) {
                            best_dec = Some((m, pl, nd));
                        }
                        if best_any.is_none_or(|(_, bpl, bnd)| pl > bpl || (pl == bpl && nd && !bnd)) {
                            best_any = Some((m, pl, nd));
                        }
                    }
                }
                match best_dec.or(best_any) {
                    Some((m, pl, _)) => (Some(m), pl),
                    None => (l.all().first().copied(), cur_pl.saturating_sub(1)),
                }
            };
            let Some(m) = pick else { break };
            out.push(m);
            unsafe { cur_p.make(m) };
            cur_pl = next_pl;
        }
        out
    }
    pub fn pv(&mut self, p: &Pos, len: i32, budget: f64, honor_stop: bool) -> Vec<i32> {
        let mut out = Vec::new();
        if honor_stop && stopped() { return out; }
        if len <= 11 {
            self.lm_start(budget.min(0.5), honor_stop);
            let (mut q, mut cur) = (p.clone(), len);
            while cur > 0 && out.len() < 2000 && !(honor_stop && stopped()) && !self.lm_late() {
                let Ok(Some((m, d))) = (unsafe { self.pv_next(&mut q, cur) }) else { break };
                out.push(m);
                unsafe { q.make(m) };
                cur = d;
            }
            unsafe { self.path_clear(); }
            if cur == 0 && !out.is_empty() { return out; }
        }
        self.pv_from_tt(p, budget, honor_stop)
    }
    pub fn first_mate_move(&mut self, p: &Pos, honor_stop: bool) -> Option<i32> {
        let mut copy = p.clone();
        self.first_mate_move_mut(&mut copy, honor_stop)
    }

    pub fn first_mate_move_mut(&mut self, p: &mut Pos, honor_stop: bool) -> Option<i32> {
        if honor_stop && stopped() { return None; }
        let mut l = Moves::new();
        unsafe { p.gen_checks(&mut l) };
        let a = self.hand_of(p, self.attacker);
        let pref = unsafe { self.tt_is_proved(p.bkey, a) }
            .and_then(|(bm, _)| if bm != 0 { Some(unpack_mv(bm)) } else { None })
            .filter(|m| l.all().contains(m));
        if let Some(m) = pref {
            let ok = unsafe {
                let u = p.make(m);
                let ca = self.hand_of(p, self.attacker);
                let v = self.tt_is_proved(p.bkey, ca).is_some() || p.is_mated();
                p.unmake(&u);
                v
            };
            if ok { return Some(m); }
        }
        let mut found = pref;
        for &m in l.all() {
            if honor_stop && stopped() { return None; }
            let (proved, mated) = unsafe {
                let u = p.make(m);
                let ca = self.hand_of(p, self.attacker);
                let x = (self.tt_is_proved(p.bkey, ca).is_some(), p.is_mated());
                p.unmake(&u);
                x
            };
            if mated { return Some(m); }
            if proved && found.is_none() { found = Some(m); }
        }
        found
    }

    fn is_tsumero(&mut self, p: &Pos, nodes: i64, secs: f64, keep_lemmas: &mut bool) -> bool {
        if unsafe { p.in_check(p.side) } { return false; }
        let mut w = p.clone();
        w.pass();
        let left = self.tes_deadline - now();
        let kl = *keep_lemmas;
        *keep_lemmas = true;
        self.solve_inner(&mut w, nodes, if secs > left { left.max(0.001) } else { secs }, kl) == 1
    }
    pub fn tesuki(&mut self, p: &mut Pos, maxn: i32, nodes: i64, secs: f64) -> i32 {
        let mut keep = false;
        self.tesuki_inner(p, maxn, nodes, secs, &mut keep)
    }
    fn tesuki_inner(&mut self, p: &mut Pos, maxn: i32, nodes: i64, secs: f64, keep_lemmas: &mut bool) -> i32 {
        if now() > self.tes_deadline { return -2; }
        let mut l = Moves::new();
        if unsafe { p.in_check(p.side) } {
            unsafe { p.gen_legal(&mut l) };
            if l.n == 0 { return 0; }
        }
        if self.is_tsumero(p, nodes, secs, keep_lemmas) { return 1; }
        if maxn <= 1 { return -1; }
        let dk = p.ksq[p.side as usize & 1] as i32;
        p.pass();
        l.n = 0;
        unsafe { p.gen_legal(&mut l) };
        if dk >= 0 && l.n >= 2 {
            let (dr0, dc0) = (rnk(dk), col(dk));
            l.all_mut().sort_by_key(|&m| {
                let to = m_to(m);
                let dist = (rnk(to) - dr0).abs().max((col(to) - dc0).abs());
                (dist.min(6) << 1) + is_drop(m) as i32
            });
        }
        let (mut best, mut late) = (i32::MAX, false);
        for &m in l.all() {
            if now() > self.tes_deadline { late = true; break; }
            let u = unsafe { p.make(m) };
            let t = self.tesuki_inner(p, maxn - 1, nodes, secs, keep_lemmas);
            unsafe { p.unmake(&u) };
            if t == -2 { late = true; }
            if t >= 1 { best = best.min(t + 1); if best == 2 { break; } }
        }
        p.pass();
        if best != i32::MAX { best } else if late { -2 } else { -1 }
    }
}
