// Credit: 1+eps threshold: J. Pawlewicz, L. Lew, "Improving Depth-First PN-Search: 1 + eps Trick", CG 2006;
#![allow(static_mut_refs, clippy::missing_safety_doc, clippy::needless_range_loop, clippy::collapsible_if, clippy::too_many_arguments)]
use crate::zyf::pos::*;
use crate::zyf::table::*;
use std::mem::MaybeUninit;
use std::sync::atomic::Ordering::Relaxed;

const MAX_DEPTH: usize = 3900;
const EPS: i64 = 32;
const ABORT: i32 = i32::MIN;

#[derive(Clone, Copy)]
struct Child { key: u64, mv: i32,
    next: u32,
    wait: bool,
    rep: bool }
const NONE: u32 = u32::MAX;

#[inline(always)]
fn bytes(a: u64, b: u64, f: impl Fn(u64, u64) -> u64) -> u64 { (0..7).fold(0, |r, t| r | f(a >> (8 * t) & 255, b >> (8 * t) & 255) << (8 * t)) }

impl Ctx {
    unsafe fn block_kinds(&self, p: &Pos, a: u64, d: u64) -> u64 {
        let ks = at!(p.ksq, self.attacker ^ 1);
        if ks >= 0 && !p.slide_att_occ(ks, self.attacker, p.occ()) { 0 } else { bytes(a, d, |x, y| if y == 0 { x } else { 0 }) }
    }
    unsafe fn child_hand(&self, p: &mut Pos, m: i32, proof: bool, mated: bool) -> u64 {
        let own = p.side == self.attacker;
        let u = p.make(m);
        let (a, d) = (hand_pack(p, self.attacker), hand_pack(p, self.attacker ^ 1));
        let h = if mated { self.block_kinds(p, a, d) } else { self.sup_hand(proof, p.bkey, a, d).unwrap_or(a) };
        p.unmake(&u);
        if !own { return h; }
        if is_drop(m) { return h + (1 << (8 * (m_drop(m) - 1))); }
        if u.captured == 0 { return h; }
        let one = 1u64 << (8 * (at!(DEMO_T, ptype(u.captured)) - 1));
        if h & (one * 255) != 0 { h - one } else { h }
    }
    #[cold]
    fn poll(&mut self) -> bool {
        self.stop_reason = if STOP.load(Relaxed) != 0 { 3 } else if self.nodes > self.limit { 1 } else if now() - self.t0 > self.tlimit { 2 } else { return false };
        true
    }
    unsafe fn mid<const OR: bool>(&mut self, p: &mut Pos, thpn: i32, thdn: i32, rtout: &mut [u64; TWK]) -> i32 {
        if STOP.load(Relaxed) != 0 { self.stop_reason = 3; return ABORT; }
        self.nodes += 1;
        if self.nodes & self.poll_mask as i64 == 0 && self.poll() { return ABORT; }
        if self.pathlen >= MAX_DEPTH { self.stop_reason = 4; return ABORT; }
        let key = p.key;
        let bkey = p.bkey;
        self.sup_prefetch(&self.proof, bkey);
        self.sup_prefetch(&self.nomate, bkey);
        if OR { self.m3_prefetch(key); }
        self.mlh_prefetch(key ^ OR as u64);
        let (a, d) = (hand_pack(p, self.attacker), hand_pack(p, self.attacker ^ 1));
        if self.sup_mate(bkey, a, d) { self.tt_store(key, 0, INF); self.twin_remove(key); return 0; }
        if self.sup_nomate(bkey, a, d) { self.tt_store(key, INF, 0); self.twin_remove(key); return 0; }
        let mut moves = Moves::new();
        self.moves_of(p, &mut moves, OR);
        let nm = moves.n;
        if OR {
            if nm == 0 {
                self.tt_store(key, INF, 0);
                self.twin_remove(key);
                let mut h = a;
                for t in 0..7 { if h >> (8 * t) & 255 != 0 { h += d & 255 << (8 * t); } }
                self.sup_rec(false, bkey, h, a + d - h);
                return 0;
            }
            if !self.m3_seen(key) {
                self.m3_add(key);
                if self.mate_search_with(p, 1, moves.all()) {
                    self.store_proof(key, 1);
                    let m = self.probe_mv;
                    let h = self.child_hand(p, m, true, true);
                    self.sup_rec(true, bkey, h, a + d - h);
                    return 0;
                }
            }
        } else if nm == 0 {
            self.store_proof(key, 0);
            let h = self.block_kinds(p, a, d);
            self.sup_rec(true, bkey, h, a + d - h);
            return 0;
        }

        let mut store = [const { MaybeUninit::<Child>::uninit() }; MAXMOVES];
        let (mut head_to, mut tail) = (-1, 0usize);
        for (i, &m) in moves.all().iter().enumerate() {
            let k = p.child_key(m);
            let mut wait = false;
            if !OR {
                if is_drop(m) {
                    if head_to == m_to(m) { store.get_unchecked_mut(tail).assume_init_mut().next = i as u32; wait = true; }
                    head_to = m_to(m);
                    tail = i;
                } else { head_to = -1; }
            }
            store.get_unchecked_mut(i).write(Child { key: k, mv: m, next: NONE, wait, rep: false });
            if !wait { self.tt_prefetch(k); self.twin_prefetch(k); }
        }
        let ch: &mut [Child] = std::slice::from_raw_parts_mut(store.as_mut_ptr() as *mut Child, nm);
        let mut rt = Causes::new();
        loop {
            let (mut x, mut best, mut best2, mut sum, mut big, mut plies);
            loop {
                (x, best, best2, sum, big, plies) = (INF, usize::MAX, INF, 0i64, 0i32, if OR { SH_MAX + 1 } else { -1 });
                let mut again = false;
                for i in 0..nm {
                    let c = *ch.get_unchecked(i);
                    if !OR && c.wait { continue; }
                    let (cpn, cdn) = if c.rep { (INF, 0) } else { self.tt_read_ghi(c.key, Some(&mut rt)) };
                    if cpn == 0 {
                        let l = dn_sh(cdn);
                        if if OR { l >= 0 && l < plies } else { l > plies } { plies = l; }
                    }
                    let (cx, cy) = if OR { (cpn, cdn) } else { (cdn, cpn) };
                    if cy > INF / 16 { big = big.max(cy); } else { sum += cy as i64; }
                    if cx < x { best2 = x; x = cx; best = i; } else if cx < best2 { best2 = cx; }
                    if !OR && cpn == 0 && c.next != NONE {
                        let n = ch.get_unchecked_mut(c.next as usize);
                        if n.wait {
                            n.wait = false;
                            again = true;
                        }
                    }
                }
                if OR || !again { break; }
            }
            let s = sum + big as i64;
            let mut y = if s >= INF as i64 { if x == 0 { INF } else { INF - 1 } } else { s as i32 };
            if !OR && y < INF - 1 && ch.iter().any(|c| c.wait) { y += 1; }
            let (pn, mut dn) = if OR { (x, y) } else { (y, x) };
            if pn >= thpn || dn >= thdn {
                if pn == 0 { dn = if !(0..=SH_MAX).contains(&plies) { INF } else { sh_dn(plies + 1) }; }
                let no = self.finalize_ghi(key, pn, dn, &rt, rtout);
                if pn == 0 {
                    let mut h;
                    if OR { h = self.child_hand(p, ch.get_unchecked(best).mv, true, false); } else {
                        h = self.block_kinds(p, a, d);
                        for c in ch.iter() { h = bytes(h, self.child_hand(p, c.mv, true, false), u64::max); }
                    }
                    debug_assert!(subseteq(h, a));
                    self.sup_rec(true, bkey, h, a + d - h);
                } else if dn == 0 && no == 0 {
                    let mut h = a + d;
                    if OR {
                        for c in ch.iter() { h = bytes(h, self.child_hand(p, c.mv, false, false), u64::min); }
                        h = bytes(h, a, |x, y| if y == 0 { 0 } else { x });
                    } else { h = bytes(h, self.child_hand(p, ch.get_unchecked(best).mv, false, false), u64::min); }
                    debug_assert!(subseteq(a, h));
                    self.sup_rec(false, bkey, h, a + d - h);
                }
                return no;
            }
            let b = *ch.get_unchecked(best);
            let (cpn, cdn) = if b.rep { (INF, 0) } else { self.tt_read_ghi(b.key, None) };
            let room = (best2 as i64 + 1 + ((best2 as i64 * EPS) >> 8)).min(INF as i64) as i32;
            let rest = |th: i32, all: i32, own: i32| (th as i64 - (all - own) as i64).min(INF as i64) as i32;
            let (ctp, ctd) = if OR { (thpn.min(room), rest(thdn, dn, cdn)) } else { (rest(thpn, pn, cpn), thdn.min(room)) };
            let u = p.make(b.mv);
            if self.on_path(p.key) {
                ch.get_unchecked_mut(best).rep = true;
                rt.add(p.key);
                p.unmake(&u);
                continue;
            }
            self.push(p.key);
            let mut crt = [0u64; TWK];
            let crn = if OR { self.mid::<false>(p, ctp, ctd, &mut crt) } else { self.mid::<true>(p, ctp, ctd, &mut crt) };
            self.pop();
            p.unmake(&u);
            if crn == ABORT { return ABORT; }
            if crn < 0 { rt.ovf = true; }
            for &c in &crt[..crn.max(0) as usize] { rt.add(c); }
        }
    }

    pub fn solve(&mut self, p: &mut Pos, limit: i64, tlimit: f64) -> i32 {
        self.attacker = p.side;
        self.window(limit);
        self.stop_reason = 0;
        self.poll_mask = if tlimit <= 0.02 { 63 } else if tlimit <= 0.05 { 255 } else if tlimit <= 0.25 { 1023 } else { 8191 };
        self.next_gen();
        self.nodes = 0;
        self.limit = limit;
        self.t0 = now();
        self.tlimit = tlimit;
        self.pathlen = 0;
        self.push(p.key);
        let r = unsafe { self.mid::<true>(p, INF, INF, &mut [0; TWK]) };
        self.pathlen = 0;
        if r == ABORT { return 2; }
        match self.tt_read_ghi(p.key, None) { (0, _) => 1, (_, 0) => 0, _ => 2 }
    }
}
