#![allow(static_mut_refs, clippy::missing_safety_doc)]
use crate::zyf::pos::*;
use crate::zyf::table::*;
use std::sync::atomic::Ordering::Relaxed;

const LM_SIZE: usize = 1 << 22;
const LM_LIMIT: i64 = 200_000_000;
const NO_PROOF: u8 = 255;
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
    fn lm_get(&self, h: u64) -> Option<u8> { self.lm_slot(h).filter(|&x| unsafe { *self.lm_used.add(x) } != 0).map(|x| unsafe { *self.lm_val.add(x) }) }
    fn lm_put(&mut self, h: u64, v: u8) {
        let x = self.lm_slot(h).unwrap_or(h as usize & (LM_SIZE - 1));
        unsafe { *self.lm_used.add(x) = 1; *self.lm_key.add(x) = h; *self.lm_val.add(x) = v; }
    }

    unsafe fn proof_len(&mut self, p: &mut Pos, cap: i32) -> Result<i32, Miss> {
        if stopped() || self.lm_late() || cap < 0 { return Err(Miss::Cut); }
        let h = p.key ^ 0xD6E8FEB86659FD93;
        match self.lm_get(h) {
            Some(NO_PROOF) => return Err(Miss::Proof),
            Some(v) if v < 100 => return Ok(v as i32),
            Some(v) if cap <= v as i32 - 100 => return Err(Miss::Cut),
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
        if cap == 0 { self.lm_put(h, 100); return Err(Miss::Cut); }
        let mut res = Err(Miss::Proof);
        for &m in l.all() {
            let u = p.make(m);
            let r = if self.tt_read(p.key).0 == 0 { self.proof_len(p, cap - 1) } else { Err(Miss::Proof) };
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
        self.lm_put(h, match res { Ok(n) => n as u8, Err(Miss::Cut) => 100 + cap as u8, Err(Miss::Proof) => NO_PROOF });
        res
    }
    pub fn mate_len(&mut self, p: &Pos, maxd: i32, budget: f64) -> Option<i32> {
        self.lm_start(budget, true);
        if let Ok(n @ 1..) = unsafe { self.proof_len(&mut p.clone(), maxd.min(99)) } { return Some(n); }
        self.lm_start(budget, true);
        let saved = self.pathlen;
        let mut r = None;
        for d in (1..=maxd).step_by(2) {
            self.pathlen = 0;
            self.push(p.key);
            match unsafe { self.can_mate(&mut p.clone(), d, &mut false) } {
                Ok(true) => { r = Some(d); break; }
                Ok(false) => {}
                Err(Abort) => break,
            }
        }
        self.pathlen = saved;
        r
    }

    unsafe fn can_mate(&mut self, p: &mut Pos, rem: i32, rep: &mut bool) -> Result<bool, Abort> {
        if self.lm_honor_stop && (stopped() || self.lm_late()) { return Err(Abort); }
        *rep = false;
        self.lm_nodes += 1;
        if self.lm_nodes & 16383 == 0 && (self.lm_nodes > self.lm_limit || self.lm_late()) { return Err(Abort); }
        let h = p.key ^ 0x9E3779B97F4A7C15u64.wrapping_mul((rem + 1) as u64);
        if let Some(v) = self.lm_get(h) { return Ok(v != 0); }
        let or = p.side == self.attacker;
        let mut l = Moves::new();
        if !or {
            p.gen_legal(&mut l);
            if l.n == 0 { self.lm_put(h, 1); return Ok(true); }
        }
        let disproved = || { let (pn, dn) = self.tt_read(p.key); dn == 0 && pn >= INF && self.twin_find(p.key).is_none() };
        if rem <= 0 || disproved() { self.lm_put(h, 0); return Ok(false); }
        if or { p.gen_checks(&mut l); }
        let (mut res, mut dep) = (!or, false);
        for &m in l.all() {
            let u = p.make(m);
            let mut sub = true;
            let r = !self.on_path(p.key) && {
                self.push(p.key);
                let r = self.can_mate(p, rem - 1, &mut sub)?;
                self.pop();
                r
            };
            dep |= sub;
            p.unmake(&u);
            if r == or { res = or; break; }
        }
        *rep = dep;
        if !dep { self.lm_put(h, res as u8); }
        Ok(res)
    }
    unsafe fn dist(&mut self, p: &mut Pos, cap: i32) -> Result<Option<i32>, Abort> {
        for d in 0..=cap {
            self.pathlen = 0;
            self.push(p.key);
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
    pub fn pv(&mut self, p: &Pos, len: i32, budget: f64, honor_stop: bool) -> Vec<i32> {
        let mut out = Vec::new();
        if honor_stop && stopped() { return out; }
        self.lm_start(budget, honor_stop);
        let saved = self.pathlen;
        let (mut p, mut cur) = (p.clone(), len);
        while cur > 0 && out.len() < 2000 && !(honor_stop && stopped()) && !self.lm_late() {
            let Ok(Some((m, d))) = (unsafe { self.pv_next(&mut p, cur) }) else { break };
            out.push(m);
            unsafe { p.make(m) };
            cur = d;
        }
        self.pathlen = saved;
        out
    }
    pub fn first_mate_move(&mut self, p: &Pos, honor_stop: bool) -> Option<i32> {
        if honor_stop && stopped() { return None; }
        let mut p = p.clone();
        let mut l = Moves::new();
        unsafe { p.gen_checks(&mut l) };
        let mut found = None;
        for &m in l.all() {
            if honor_stop && stopped() { return None; }
            let (proved, mated) = unsafe {
                let u = p.make(m);
                let mut r = Moves::new();
                p.gen_legal(&mut r);
                let x = (self.tt_read(p.key).0 == 0, r.n == 0);
                p.unmake(&u);
                x
            };
            if mated { return Some(m); }
            if proved && found.is_none() { found = Some(m); }
        }
        found
    }

    fn is_tsumero(&mut self, p: &Pos, nodes: i64, secs: f64) -> bool {
        if unsafe { p.in_check(p.side) } { return false; }
        let mut w = p.clone();
        w.pass();
        let left = self.tes_deadline - now();
        self.solve(&mut w, nodes, if secs > left { left.max(0.001) } else { secs }) == 1
    }
    pub fn tesuki(&mut self, p: &mut Pos, maxn: i32, nodes: i64, secs: f64) -> i32 {
        if now() > self.tes_deadline { return -2; }
        let mut l = Moves::new();
        if unsafe { p.in_check(p.side) } {
            unsafe { p.gen_legal(&mut l) };
            if l.n == 0 { return 0; }
        }
        if self.is_tsumero(p, nodes, secs) { return 1; }
        if maxn <= 1 { return -1; }
        p.pass();
        l.n = 0;
        unsafe { p.gen_legal(&mut l) };
        let (mut best, mut late) = (i32::MAX, false);
        for &m in l.all() {
            if now() > self.tes_deadline { late = true; break; }
            let u = unsafe { p.make(m) };
            let t = self.tesuki(p, maxn - 1, nodes, secs);
            unsafe { p.unmake(&u) };
            if t == -2 { late = true; }
            if t >= 1 { best = best.min(t + 1); if best == 2 { break; } }
        }
        p.pass();
        if best != i32::MAX { best } else if late { -2 } else { -1 }
    }
}
