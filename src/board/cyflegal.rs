use crate::movegen::{gen_legal_noall, legal_moves, MoveList};
use crate::position::Position;
use crate::search::RootMove;
use crate::tables::{attacks, FILE_BB};
use crate::types::*;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::Mutex;

pub const MOVE_RESIGN: Move = (2 << 7) + 2;
static REPLACED: AtomicU64 = AtomicU64::new(0);
static INJECT: Mutex<String> = Mutex::new(String::new());

pub fn is_ok(m: Move) -> bool { (m >> 7) != (m & 0x7f) }

fn rrank(us: Color, sq: Square) -> usize {
    let r = sq % 9;
    if us == BLACK { r } else { 8 - r }
}

pub fn usi(m: Move) -> String {
    let m16 = m & 0xffff;
    if (m16 >> 7) == (m16 & 0x7f) {
        return match m16 { MOVE_RESIGN => "resign", MOVE_WIN => "win", MOVE_NULL => "null", MOVE_NONE => "none", _ => "" }.to_string();
    }
    move_usi(m)
}

pub fn normalize(pos: &Position, m: Move) -> Move {
    if is_ok(m) { pos.to_move((m & 0xffff) as u16) } else { m }
}

fn from_usi(pos: &Position, s: &str) -> Move {
    match s {
        "resign" => MOVE_RESIGN,
        "win" => MOVE_WIN,
        _ => pos.to_move(crate::usi::usi_move16(s)),
    }
}

fn in_generator(pos: &Position, m: Move) -> bool { legal_moves(pos).contains(&m) }

pub fn rules_ok(pos: &mut Position, m: Move) -> Result<(), &'static str> {
    if !is_ok(m) {
        return Err("not_a_move");
    }
    let us = pos.side;
    let to = mv_to(m);
    if to >= SQ_NB {
        return Err("bad_square");
    }
    let after;
    if mv_is_drop(m) {
        let pt = mv_dropped(m);
        if !(PAWN..=GOLD).contains(&pt) {
            return Err("bad_drop_piece");
        }
        if pos.piece_on(to) != NO_PIECE {
            return Err("drop_on_piece");
        }
        if hand_count(pos.hand[us], pt) == 0 {
            return Err("not_in_hand");
        }
        if ((pt == PAWN || pt == LANCE) && rrank(us, to) == 0) || (pt == KNIGHT && rrank(us, to) <= 1) {
            return Err("dead_piece");
        }
        if pt == PAWN && (pos.pieces(us, PAWN as usize) & FILE_BB[to / 9]).any() {
            return Err("nifu");
        }
        after = make_piece(us, pt);
    } else {
        let from = mv_from(m);
        if from >= SQ_NB || from == to {
            return Err("bad_square");
        }
        let pc = pos.piece_on(from);
        if pc == NO_PIECE || color_of(pc) != us {
            return Err("not_own_piece");
        }
        let cap = pos.piece_on(to);
        if cap != NO_PIECE && (color_of(cap) == us || type_of(cap) == KING) {
            return Err("capture_own_or_king");
        }
        if !attacks(type_of(pc), us, from, pos.occ()).test(to) {
            return Err("unreachable");
        }
        let pt = type_of(pc);
        if mv_is_promote(m) {
            if pt >= GOLD || (rrank(us, from) > 2 && rrank(us, to) > 2) {
                return Err("bad_promotion");
            }
            after = pc + PROMOTE;
        } else {
            if ((pt == PAWN || pt == LANCE) && rrank(us, to) == 0) || (pt == KNIGHT && rrank(us, to) <= 1) {
                return Err("dead_piece");
            }
            after = pc;
        }
    }
    if Position::moved_piece(m) != after {
        return Err("piece_bits");
    }
    pos.do_move(m);
    let ksq = pos.king[us];
    let r = if ksq < SQ_NB && pos.is_attacked(us ^ 1, ksq, pos.occ()) {
        Err("own_king_attacked")
    } else if mv_is_drop(m) && mv_dropped(m) == PAWN && pos.checkers().any() && legal_moves(pos).is_empty() {
        Err("uchifuzume")
    } else {
        Ok(())
    };
    pos.undo_move(m);
    r
}

fn perpetual_check_foul(pos: &Position) -> bool {
    let cur = pos.state();
    if !cur.checkers.any() {
        return false;
    }
    let (mut seen, mut first) = (0, 0);
    let mut d = 2;
    while d as i32 <= cur.plies_from_null {
        if d > pos.sp {
            break;
        }
        let s = &pos.st[pos.sp - d];
        if s.board_key == cur.board_key && s.hand == cur.hand {
            seen += 1;
            if seen == 3 {
                first = d;
                break;
            }
        }
        d += 2;
    }
    if seen < 3 {
        return false;
    }
    (0..first).step_by(2).all(|d| pos.st[pos.sp - d].checkers.any())
}

fn playable(pos: &mut Position, m: Move) -> (bool, &'static str) {
    if m == MOVE_RESIGN {
        return (true, "");
    }
    if m == MOVE_WIN {
        return (pos.declaration_win() != MOVE_NONE, "bad_declaration");
    }
    if let Err(w) = rules_ok(pos, m) {
        return (false, w);
    }
    if !in_generator(pos, m) {
        return (false, "not_generated");
    }
    pos.do_move(m);
    let foul = perpetual_check_foul(pos);
    pos.undo_move(m);
    if foul { (false, "perpetual_check_sennichite") } else { (true, "") }
}

pub fn gate(pos: &mut Position, cand: Move, rms: &[RootMove]) -> Move {
    let mut cand = cand;
    {
        let mut inj = INJECT.lock().unwrap();
        if !inj.is_empty() {
            cand = from_usi(pos, &inj);
            inj.clear();
        }
    }
    let cand = normalize(pos, cand);
    let (ok, why0) = playable(pos, cand);
    if ok {
        return cand;
    }
    let mut alt = None;
    for r in rms {
        if let Some(&p) = r.pv.first() {
            if p != cand && p != MOVE_RESIGN {
                let m = normalize(pos, p);
                if playable(pos, m).0 {
                    alt = Some(m);
                    break;
                }
            }
        }
    }
    if alt.is_none() {
        let mut ml = MoveList::new();
        gen_legal_noall(pos, &mut ml);
        alt = ml.as_slice().iter().copied().find(|&m| playable(pos, m).0);
    }
    if alt.is_none() {
        alt = legal_moves(pos).into_iter().find(|&m| playable(pos, m).0);
    }
    let alt = alt.unwrap_or(MOVE_RESIGN);
    let n = REPLACED.fetch_add(1, Relaxed) + 1;
    println!("info string cyflegal replaced move={} reason={} with={} total={}", usi(cand), why0, usi(alt), n);
    alt
}

pub fn ponder(pos: &mut Position, best: Move, p: Move) -> Move {
    if !is_ok(best) || !is_ok(p) || best == MOVE_RESIGN || best == MOVE_WIN {
        return MOVE_NONE;
    }
    pos.do_move(best);
    let p = normalize(pos, p);
    let ok = rules_ok(pos, p).is_ok() && in_generator(pos, p);
    pos.undo_move(best);
    if ok { p } else { MOVE_NONE }
}

fn audit(pos: &mut Position, list: bool) {
    let mut gen = legal_moves(pos);
    gen.sort_unstable();
    let (mut tried, mut gen_hit, mut rules, mut bad) = (0u64, 0u64, 0u64, 0u64);
    let mut first = String::new();
    let mut one = |pos: &mut Position, m16: u32| {
        let m = pos.to_move(m16 as u16);
        let g = is_ok(m) && gen.binary_search(&m).is_ok();
        let r = rules_ok(pos, m);
        tried += 1;
        gen_hit += g as u64;
        rules += r.is_ok() as u64;
        if g != r.is_ok() {
            bad += 1;
            if bad <= 8 {
                first += &format!(" {}{}", usi(m16), if g { format!(":gen_only/{}", r.err().unwrap_or("")) } else { ":rules_only".to_string() });
            }
        }
    };
    for f in 0..SQ_NB as u32 {
        for t in 0..SQ_NB as u32 {
            one(pos, t | (f << 7));
            one(pos, t | (f << 7) | MOVE_PROMOTE);
        }
    }
    for pt in PAWN as u32..=GOLD as u32 {
        for t in 0..SQ_NB as u32 {
            one(pos, t | (pt << 7) | MOVE_DROP);
        }
    }
    println!("info string cyflegal audit tried={} gen={} gen_hit={} rules={} mismatch={}{}", tried, gen.len(), gen_hit, rules, bad, first);
    if list {
        let s: String = gen.iter().map(|&m| format!(" {}", usi(m))).collect();
        println!("info string cyflegal moves{}", s);
    }
}

pub fn command(pos: &mut Position, sub: &str, arg: &str) {
    match sub {
        "audit" => audit(pos, arg == "list"),
        "check" => {
            let m = normalize(pos, from_usi(pos, arg));
            let (p, why) = playable(pos, m);
            println!("info string cyflegal check move={} playable={} reason={}", arg, p as i32, why);
        }
        "inject" => *INJECT.lock().unwrap() = arg.to_string(),
        _ => println!("info string cyflegal replaced_total={}", REPLACED.load(Relaxed)),
    }
}
