use crate::movegen::legal_moves;
use crate::nnue::{Net, FV_SCALE};
use crate::nnue_fast::FastNet;
use crate::search::*;
use crate::types::*;
use std::collections::{HashMap, HashSet};
use std::io::BufRead;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::sync::atomic::Ordering::Relaxed;

static QUIET_BM: AtomicBool = AtomicBool::new(false);

const OPTS: [(&str, &str, &str); 27] = [
    ("Threads", "spin min 1 max 1024", "2"),
    ("USI_Ponder", "check", if cfg!(any(feature = "ferret", feature = "w2048", feature = "w3072")) { "true" } else { "false" }),
    ("Stochastic_Ponder", "check", "true"),
    ("DepthLimit", "spin min 0 max 2147483647", "0"),
    ("NodesLimit", "spin min 0 max 9223372036854775807", "0"),
    ("USI_Hash", "spin min 1 max 33554432", "256"),
    ("MultiPV", "spin min 1 max 600", "1"),
    ("DrawValueBlack", "spin min -30000 max 30000", "-33"),
    ("DrawValueWhite", "spin min -30000 max 30000", "-33"),
    ("ResignValue", "spin min 0 max 99999", "99999"),
    ("MaxMovesToDraw", "spin min 0 max 100000", "320"),
    ("PvInterval", "spin min 0 max 100000000", "300"),
    ("Zyf_Mate_Threads", "spin min 0 max 64", "0"),
    ("NetworkDelay","spin min 0 max 10000", "10"),
    ("NetworkDelay2", "spin min 0 max 10000", "120"),
    ("MinimumThinkingTime", "spin min 1 max 100000", "100"),
    ("MinimumThinkingTime_S", "spin min 1 max 100000", "100"),
    ("MinimumThinkingTime_G", "spin min 1 max 100000", "100"),
    ("EvalDir", "string", "eval"),
    ("EvalFile", "string", "nn.bin"),
    ("FV_SCALE", "spin min 1 max 128", "26"),
    ("Cyf_TcCutMs", "spin min -1 max 600000", "300"),
    ("Cyf_CorrKz", "spin min 0 max 1", "1"),
    ("Pyf_TM_Fischer_MaxPct", "spin min 0 max 100", "95"),
    ("Pyf_TM_Fischer_Guard", "spin min 0 max 5000", "120"),
    ("Cyf_SP_SkipD", "spin min 0 max 16", "4"),
    ("Cyf_SP_PSkipD", "spin min 0 max 16", "4"),
];

fn option_ok(k: &str, v: &str) -> bool {
    let t = match OPTS.iter().find(|(n, _, _)| n.eq_ignore_ascii_case(k)) {
        Some((_, t, _)) => t.to_string(),
        None => match crate::tune::find_opt(k) {
            Some((_, lo, hi)) => format!("spin min {} max {}", lo, hi),
            None => return true,
        },
    };
    if t == "check" {
        return v == "true" || v == "false";
    }
    let Some((lo, hi)) = t.strip_prefix("spin min ").and_then(|r| r.split_once(" max ")) else { return true };
    match v.parse::<i64>() {
        Ok(x) => lo.parse::<i64>().is_ok_and(|lo| lo <= x) && hi.parse::<i64>().is_ok_and(|hi| x <= hi),
        Err(_) => {
            if !v.is_empty() {
                println!("info string Error! : spin value is not a number, value = `{v}`");
            }
            false
        }
    }
}

fn opt_dev(n: &str) -> bool {
    n.starts_with("Cyf_") || n.starts_with("Zyf_") || n.starts_with("Pyf_")
}

fn known(k: &str) -> bool {
    if cfg!(feature = "tournament") {
        return OPTS.iter().any(|(n, _, _)| n.eq_ignore_ascii_case(k) && !opt_dev(n)) || crate::book::is_book(&k.to_ascii_lowercase());
    }
    crate::tune::find_opt(k).is_some()
        || OPTS.iter().any(|(n, _, _)| n.eq_ignore_ascii_case(k))
        || crate::book::is_book(&k.to_ascii_lowercase())
}

fn stoll_ok(s: &str) -> bool {
    let b = s.trim_start_matches([' ', '\t', '\n', '\r', '\x0b', '\x0c']);
    let sg = usize::from(b.starts_with(['+', '-']));
    let d = b[sg..].bytes().take_while(u8::is_ascii_digit).count();
    d > 0 && b[..sg + d].parse::<i64>().is_ok()
}

fn path_combine(folder: &str, file: &str) -> String {
    let b = file.as_bytes();
    if b.first().is_some_and(|&c| c == b'\\' || c == b'/' || c == b'~') || b.get(1) == Some(&b':') {
        file.to_string()
    } else if !folder.is_empty() && !folder.ends_with(['/', '\\']) {
        format!("{}/{}", folder, file)
    } else {
        format!("{}{}", folder, file)
    }
}

fn bin_path(p: &str) -> String {
    let d = std::env::current_exe().ok().and_then(|e| e.parent().map(|d| d.to_string_lossy().into_owned())).unwrap_or_default();
    path_combine(&d, p)
}

#[derive(Clone, Default, Debug)]
struct Go {
    time: [i64; 2],
    inc: [i64; 2],
    byo: [i64; 2],
    movetime: i64,
    nodes: u64,
    depth: i32,
    infinite: bool,
    ponder: bool,
    mate: i64,
    rtime: i64,
    searchmoves: Vec<String>,
}

fn replay_tokens<'a>(gt: &'a [String], ph: &[&'a str]) -> Vec<&'a str> {
    let mut t: Vec<&str> = gt.iter().map(String::as_str).filter(|&x| x != "ponder").collect();
    let mut over: Vec<(&str, &str)> = Vec::new();
    let mut i = 0;
    while i + 1 < ph.len() {
        let num = !ph[i + 1].is_empty() && ph[i + 1].len() <= 18 && ph[i + 1].bytes().all(|c| c.is_ascii_digit());
        if matches!(ph[i], "btime" | "wtime" | "binc" | "winc" | "byoyomi") && num {
            over.push((ph[i], ph[i + 1]));
            i += 1;
        }
        i += 1;
    }
    let split = t.iter().position(|&x| x == "searchmoves").unwrap_or(t.len());
    let moves = t.split_off(split);
    for (key, value) in over {
        if let Some(i) = t.iter().position(|&x| x == key).filter(|&i| i + 1 < t.len()) {
            t[i + 1] = value;
        } else {
            t.extend_from_slice(&[key, value]);
        }
    }
    t.extend(moves);
    t
}

fn parse_go(t: &[&str]) -> Go {
    let mut g = Go::default();
    let mut i = 0;
    let num = |i: usize| t.get(i + 1).and_then(|x| x.parse::<i64>().ok()).unwrap_or(0);
    while i < t.len() {
        match t[i] {
            "btime" => g.time[BLACK] = num(i),
            "wtime" => g.time[WHITE] = num(i),
            "binc" => g.inc[BLACK] = num(i),
            "winc" => g.inc[WHITE] = num(i),
            "byoyomi" => g.byo = [num(i); 2],
            "movetime" => g.movetime = num(i),
            "nodes" => g.nodes = num(i) as u64,
            "depth" => g.depth = num(i) as i32,
            "infinite" => g.infinite = true,
            "ponder" => g.ponder = true,
            "rtime" => g.rtime = num(i),
            "searchmoves" => {
                g.searchmoves = t[i + 1..].iter().map(|x| x.to_string()).collect();
                break;
            }
            "mate" => {
                let stoi = |x: &str| {
                    let s = usize::from(x.starts_with(['+', '-']));
                    let d = x[s..].bytes().take_while(u8::is_ascii_digit).count();
                    if d == 0 { None } else { x[..s + d].parse::<i32>().ok() }
                };
                g.mate = match t.get(i + 1) {
                    None | Some(&"infinite") => i32::MAX as i64,
                    Some(x) => stoi(x).map(|v| v as i64).unwrap_or_else(|| {
                        println!("info string go mate: bad time '{}' -> infinite", x);
                        i32::MAX as i64
                    }),
                };
            }
            _ => {
                i += 1;
                continue;
            }
        }
        i += if matches!(t[i], "infinite" | "ponder") { 1 } else { 2 };
    }
    g
}

const STARTPOS: &str = "lnsgkgsnl/1r5b1/ppppppppp/9/9/9/PPPPPPPPP/1B5R1/LNSGKGSNL b - 1";

struct P<T>(T);
unsafe impl<T> Send for P<T> {}
impl<T: Copy> P<T> {
    fn g(&self) -> T { self.0 }
}

fn clear_bound(w: &mut Worker<'static>) {
    w.h.clear();
    let _t: Vec<crate::pool::Ticket> = w
        .helpers
        .iter_mut()
        .map(|h| {
            let i = h.idx;
            unsafe { crate::pool::run(i, move || h.h.clear()) }
        })
        .collect();
}

struct Engine {
    vals: HashMap<String, String>,
    fixed: HashSet<String>,
    net: Option<Arc<FastNet>>,
    net_path: String,
    net_copy: Vec<(usize, Arc<FastNet>)>,
    w: Option<Box<Worker<'static>>>,
    hash_mb: usize,
    threads: usize,
    th: Option<crate::pool::Handle<Box<Worker<'static>>>>,
    game: Option<(String, Vec<Move>)>,
    pos_bad: bool,
    ready_seen: bool,
    sp_go: Option<Vec<String>>,
    ep: Option<(Go, usize, i32, [i32; 20], i32, crate::tm::TmState)>,
    inf_open: bool,
    last_opt: i64,
    tl_stop: u64,
    vpos: Option<crate::position::Position>,
}

impl Engine {
    fn opt(&self, k: &str) -> String { self.vals.get(&k.to_ascii_lowercase()).cloned().unwrap_or_default() }
    fn int(&self, k: &str) -> i64 { self.opt(k).trim().parse().unwrap_or(0) }
    fn flag(&self, k: &str) -> bool { self.opt(k).trim().eq_ignore_ascii_case("true") }

    fn set(&mut self, name: &str, v: &str, from_file: bool) {
        let k = name.to_ascii_lowercase();
        let was_fixed = self.fixed.contains(&k);
        if from_file {
            self.fixed.insert(k.clone());
        }
        if was_fixed || !option_ok(&k, v) {
            return;
        }
        let v = if v == "<empty>" && (crate::book::is_book(&k) || k == "evaldir" || k == "evalfile") { "" } else { v };
        let v = if crate::book::is_book(&k) {
            match crate::book::assign(&k, v) {
                Some(x) => x,
                None => return,
            }
        } else {
            v.to_string()
        };
        let v = v.as_str();
        if (k == "evaldir" || k == "evalfile") && self.vals.get(&k).map(String::as_str) != Some(v) {
            self.net = None;
        }
        self.vals.insert(k, v.to_string());
    }

    fn wait(&mut self) {
        if let Some(h) = self.th.take() {
            self.w = Some(h.join());
        }
        self.inf_open = false;
    }

    fn stop(&mut self) {
        STOP.store(true, Relaxed);
        self.wait();
    }

    fn read_opts_file(&mut self, path: &str) {
        let Ok(b) = std::fs::read(bin_path(path)) else { return };
        println!("info string read engine options, path = {}", path);
        let s = String::from_utf8_lossy(b.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(&b)).replace("\r\n", "\n");
        for l in s.split(['\r', '\n']) {
            self.build_option(l);
        }
    }

    fn build_option(&mut self, line: &str) {
        let l = line.replace('=', " ");
        let mut sc = l.split(' ').filter(|x| !x.is_empty());
        let Some(tok) = sc.next() else { return };
        let (name, value) = if tok != "option" {
            if !known(tok) {
                println!("info string engine_options: no option {} (line ignored)", tok);
                return;
            }
            (tok.to_string(), sc.next().unwrap_or("").to_string())
        } else {
            let (mut name, mut value) = (String::new(), String::new());
            while let Some(t) = sc.next() {
                match t {
                    "name" => name = sc.next().unwrap_or("").to_string(),
                    "type" | "var" => {
                        sc.next();
                    }
                    "default" => value = sc.next().unwrap_or("").to_string(),
                    "min" | "max" => {
                        if !stoll_ok(sc.next().unwrap_or("")) {
                            println!("info string engine_options: bad {}", t);
                        }
                    }
                    _ => println!("info string engine_options: bad token {}", t),
                }
            }
            if !known(&name) {
                println!("info string engine_options: no option {} (line ignored)", name);
                return;
            }
            (name, value)
        };
        self.set(&name, &value, true);
        println!("info string engine option override. name = {} , value = {}", name, value);
    }

    fn isready(&mut self) {
        self.ready_seen = true;
        self.read_opts_file("engine_options.txt");
        let eo = path_combine(&self.opt("EvalDir"), "eval_options.txt");
        self.read_opts_file(&eo);
        if self.net.is_none() {
            if !crate::nnue::NGS && self.int("FV_SCALE") != FV_SCALE as i64 {
                println!("info string Error! FV_SCALE {} unsupported (cyfrs FV_SCALE {})", self.int("FV_SCALE"), FV_SCALE);
            }
            let path = std::path::PathBuf::from(path_combine(&bin_path(&self.opt("EvalDir")), &self.opt("EvalFile")));
            println!("info string loading eval file : {}", path.to_string_lossy().replace(char::from(92), "/"));
            match Net::load(&path.to_string_lossy()) {
                Ok(n) => {
                    let miss = crate::lp::LP_MISS.load(Relaxed);
                    let f = FastNet::new(n);
                    if crate::lp::LP_MISS.load(Relaxed) == miss {
                        println!("info string NNUE weights on large pages");
                    } else {
                        println!("info string NNUE weights on 4 KB pages");
                    }
                    self.net = Some(Arc::new(f));
                    self.net_path = path.to_string_lossy().into_owned();
                    self.w = None;
                    self.net_copy.clear();
                    println!("info string loaded {}", self.net_path);
                }
                Err(e) => {
                    println!("Error! : failed to read {} : {}", path.to_string_lossy().replace(char::from(92), "/"), e);
                    std::thread::sleep(std::time::Duration::from_millis(3000));
                    std::process::exit(1);
                }
            }
        }
        let nt = (self.int("Threads").max(1) as usize).min(crate::search::MAX_THREADS);
        let mb = self.int("USI_Hash").max(1) as usize;
        if let Some(net) = self.net.clone() {
            crate::pf::init(net.thr.lp, crate::nnue::HALF, mb);
            if cfg!(feature = "tournament") || (std::env::var_os("CYF_PF_PROFILE").is_none() && std::env::var("CYF_PFTUNE").map_or(true, |x| x != "0")) {
                crate::pftune::enable();
            }
            if self.w.is_none() || self.hash_mb != mb || self.threads != nt {
                let tms = self.w.as_ref().map(|w| w.tms.clone()).unwrap_or_default();
                self.w = None;
                crate::pool::warm(nt);
                let plan = crate::pool::plan();
                let mut w = if plan.len() == nt {
                    self.build_bound(net, mb, &plan)
                } else {
                    crate::hist::set_shared_mult(nt);
                    let mut w = Box::new(Worker::new_shared(net, mb));
                    w.helpers = (1..nt).map(|i| Box::new(w.new_helper(i))).collect();
                    w
                };
                w.tms = tms;
                self.w = Some(w);
                if crate::lp::LP_BYTES.load(Relaxed) > 0 {
                    println!("info string Large Pages are used.");
                }
                self.hash_mb = mb;
                self.threads = nt;
            }
            let w = self.w.as_mut().unwrap();
            if nt > 1 && crate::pool::plan().len() == nt {
                clear_bound(w);
            } else {
                w.clear_hist();
            }
            w.tt.clear();
            w.tmm = crate::tm::TmMain::new(VALUE_INF);
        }
        crate::book::read_book(&|k: &str| self.opt(k));
        #[cfg(feature = "zyf")]
        crate::zyf::isready(nt, |k| self.vals.get(&k.to_ascii_lowercase()).cloned());
        println!("readyok");
    }

    fn build_bound(&mut self, net: Arc<FastNet>, mb: usize, plan: &[usize]) -> Box<Worker<'static>> {
        let nt = plan.len();
        let nd = plan.iter().max().map_or(1, |&d| d + 1);
        let mut cnt = vec![0usize; nd];
        plan.iter().for_each(|&d| cnt[d] += 1);
        let per = cnt.iter().copied().max().unwrap_or(1);
        crate::hist::set_shared_mult(per);
        let nets = self.lane_nets(net, plan);
        let n0 = nets[0].clone();
        let mut main = crate::pool::spawn(0, move || Box::new(Worker::new_shared(n0, mb))).join();
        let first: Vec<usize> = (0..nd).map(|d| plan.iter().position(|&x| x == d).unwrap_or(0)).collect();
        let mut slots: Vec<Option<Box<Worker<'static>>>> = (0..nt).map(|_| None).collect();
        let mut owner: Vec<*const crate::hist::Hist> = vec![std::ptr::null(); nd];
        owner[plan[0]] = &*main.h;
        for phase in 0..2 {
            {
                let mp = P(&*main as *const Worker<'static>);
                let _t: Vec<crate::pool::Ticket> = slots
                    .iter_mut()
                    .enumerate()
                    .skip(1)
                    .filter(|(i, _)| (first[plan[*i]] == *i) == (phase == 0))
                    .map(|(i, s)| {
                        let (mp, n, sh, s) = (P(mp.g()), nets[i].clone(), P(owner[plan[i]]), P(s as *mut Option<Box<Worker<'static>>>));
                        let own = phase == 0;
                        unsafe {
                            crate::pool::run(i, move || {
                                let m = &*mp.g();
                                *s.g() = Some(Box::new(m.new_helper_on(i, n, if own { None } else { Some(&*sh.g()) })));
                            })
                        }
                    })
                    .collect();
            }
            if phase == 0 {
                for d in 0..nd {
                    if first[d] != 0 && cnt[d] > 0 {
                        owner[d] = &*slots[first[d]].as_ref().expect("domain owner built").h;
                    }
                }
            }
        }
        main.helpers = slots.into_iter().skip(1).map(|s| s.expect("helper built")).collect();
        let mut ns: Vec<usize> = plan.iter().map(|&d| crate::pool::dom_node(d)).collect();
        ns.sort_unstable();
        ns.dedup();
        println!(
            "info string bound {} threads to {} L3 domains on {} nodes; shared histories per domain x{}; net copies {}",
            nt,
            cnt.iter().filter(|&&c| c > 0).count(),
            ns.len(),
            per.next_power_of_two(),
            self.net_copy.len()
        );
        main
    }

    fn lane_nets(&mut self, net: Arc<FastNet>, plan: &[usize]) -> Vec<Arc<FastNet>> {
        let node: Vec<usize> = plan.iter().map(|&d| crate::pool::dom_node(d)).collect();
        let mut ns = node.clone();
        ns.sort_unstable();
        ns.dedup();
        if ns.len() < 2 {
            return vec![net; plan.len()];
        }
        let need: Vec<usize> = ns.iter().copied().filter(|n| !self.net_copy.iter().any(|c| c.0 == *n)).collect();
        let mut got: Vec<Option<Arc<FastNet>>> = vec![None; need.len()];
        {
            let _t: Vec<crate::pool::Ticket> = got
                .iter_mut()
                .zip(&need)
                .map(|(g, &n)| {
                    let lane = node.iter().position(|&x| x == n).unwrap_or(0);
                    let (path, g) = (self.net_path.clone(), P(g as *mut Option<Arc<FastNet>>));
                    unsafe {
                        crate::pool::run(lane, move || {
                            if let Ok(x) = Net::load(&path) {
                                let f = FastNet::new(x);
                                *g.g() = Some(Arc::new(f));
                            }
                        })
                    }
                })
                .collect();
        }
        for (g, &n) in got.into_iter().zip(&need) {
            match g {
                Some(f) => self.net_copy.push((n, f)),
                None => println!("info string net copy for node {} failed: its lanes use the loaded net", n),
            }
        }
        node.iter().map(|n| self.net_copy.iter().find(|c| c.0 == *n).map_or(&net, |c| &c.1).clone()).collect()
    }

    fn position(&mut self, t: &[&str]) {
        let mut p = self.vpos.take().unwrap_or_default();
        self.position_in(t, &mut p);
        self.vpos = Some(p);
    }

    fn position_in(&mut self, t: &[&str], p: &mut crate::position::Position) {
        if !self.ready_seen {
            println!("info string position before isready -> isready first");
            self.isready();
        }
        self.pos_bad = true;
        let (sfen_c, rest): (String, &[&str]) = match t.first() {
            Some(&"startpos") => (STARTPOS.to_string(), t.get(2..).unwrap_or(&[])),
            first => {
                let mut s = String::new();
                if first != Some(&"sfen") {
                    s += first.copied().unwrap_or("");
                    s.push(' ');
                }
                let mut k = t.len().min(1);
                while k < t.len() && t[k] != "moves" {
                    s += t[k];
                    s.push(' ');
                    k += 1;
                }
                (s, t.get(k + 1..).unwrap_or(&[]))
            }
        };
        let refuse = |what: &str| println!("info string Error! : {what} (position refused; the next go answers resign)");
        if let Err(e) = crate::position::sfen_check(&sfen_c) {
            refuse(&e);
            return;
        }
        let mut sfen = sfen_c.trim_end().to_string();
        if let Err(e) = p.set_sfen(&sfen) {
            refuse(&e);
            return;
        }
        if let Some(bad) = p.unplayable() {
            refuse(&format!("Illegal position: {bad}"));
            return;
        }
        let mut mv = Vec::new();
        for tok in rest {
            if mv.len() + 1024 >= crate::position::MAX_STATES {
                let replay = |s: &str, ms: &[Move]| {
                    let mut q = crate::position::Position::new();
                    q.set_sfen(s).ok()?;
                    for &m in ms {
                        if m == MOVE_NULL {
                            q.do_null_move();
                        } else {
                            q.do_move(m);
                        }
                    }
                    Some(q)
                };
                let Some(q) = replay(&sfen, &mv[..1024]).and_then(|q| replay(&q.sfen(), &mv[1024..]).map(|p| (q.sfen(), p))) else {
                    println!("info string Error! move list longer than {} moves: rebase failed", mv.len());
                    return;
                };
                (sfen, *p) = q;
                mv.drain(..1024);
            }
            if matches!(*tok, "resign" | "win") {
                break;
            }
            let m = if matches!(*tok, "pass" | "0000" | "null") {
                if p.checkers().any() {
                    refuse("Illegal position: pass while in check");
                    return;
                }
                p.do_null_move();
                MOVE_NULL
            } else if let Some(m) = usi_move(p, tok) {
                p.do_move(m);
                m
            } else {
                break;
            };
            mv.push(m);
        }
        if let Some(bad) = p.unplayable() {
            refuse(&format!("Illegal position: {bad}"));
            return;
        }
        self.game = Some((sfen, mv));
        self.pos_bad = false;
    }

    fn tm_init(&self, g: &Go, us: usize, ply: i32, k: &[i32; 20], mlh: i32, tms: &mut crate::tm::TmState) -> Limits {
        use crate::tm::*;
        let nd2 = self.int("NetworkDelay2");
        let mut l = Limits {
            depth: g.depth,
            nodes: g.nodes,
            movetime: g.movetime,
            infinite: g.infinite,
            use_tm: !(g.movetime > 0 || g.depth > 0 || g.nodes > 0 || g.infinite),
            mtt: k[MTT] as i64,
            nd: self.int("NetworkDelay"),
            tk: *k,
            ..Default::default()
        };
        let mut remain = (g.time[us] + g.byo[us] - nd2).max(1);
        if g.inc[us] > 0 && g.byo[us] == 0 {
            let fxg = self.int("Pyf_TM_Fischer_Guard");
            if fxg > nd2 {
                remain = remain.min(g.time[us] - fxg).max(1);
            }
        }
        l.remain = remain;
        if g.movetime > 0 {
            (l.remain, l.minimum, l.optimum, l.maximum) = (g.movetime, g.movetime, g.movetime, g.movetime);
            return l;
        }
        let mmd = match self.int("MaxMovesToDraw") {
            0 => 100000,
            x => x as i32,
        };
        let mut h = (202 - ply).max(64);
        if mlh > 0 && (g.inc[us] > 0 || g.byo[us] > 0) {
            h = h.min(mlh);
        }
        let n = 1.max((((h * k[MOVE_HORIZON]) as f64 / 160.0) as i32).min(mmd - ply + 2) / 2);
        if n == 1 {
            (l.minimum, l.optimum, l.maximum) = (remain, remain, remain);
            return l;
        }
        let mut minimum = (l.mtt - l.nd).max(1);
        let (r, f, y) = (g.time[us] as f64, g.inc[us] as f64, g.byo[us] as f64);
        let b = (f * k[INC_SPEND] as f64 / 100.0).mul_add((n - 1) as f64, r) / n as f64;
        let ta = k[TA_BASE] as f64 / 100.0 * tms.ta_scale(k, ply, r, if y > 0.0 { 0.0 } else { f });
        let mut maximum = remain.min(minimum.max((k[MAX_RATIO] as f64 / 500.0).mul_add((b * r).sqrt(), y) as i64));
        let mut optimum = maximum.min(minimum.max(ta.mul_add(b, y) as i64));
        let pct = self.int("Pyf_TM_Fischer_MaxPct");
        if f > 0.0 && y == 0.0 && pct > 0 {
            let cap = (g.time[us] * pct / 100 - nd2).max(1);
            maximum = maximum.min(cap);
            optimum = optimum.min(maximum);
            minimum = minimum.min(maximum);
        }
        let behind = k[BEHIND];
        if behind != 0 {
            let th = us ^ 1;
            if !tms.b0_set {
                (tms.b0[us], tms.b0[th], tms.b0_set) = (g.time[us], g.time[th], true);
            }
            let (c0u, c0t) = (tms.b0[us], tms.b0[th]);
            let odds = c0u > 0 && c0t > 0 && (c0u - c0t).abs() > (g.inc[us] + g.byo[us] + 1000).max(c0u.max(c0t) / 10);
            let rr = if g.time[th] <= 0 {
                1.0
            } else if odds {
                (g.time[us] as f64 / c0u as f64) / (g.time[th] as f64 / c0t as f64)
            } else {
                g.time[us] as f64 / g.time[th] as f64
            };
            if rr < 1.0 {
                let cut = (optimum as f64 * behind as f64 / 100.0 * (1.0 - rr)) as i64;
                optimum = if cut >= 0 { optimum.min(minimum.max(optimum - cut)) } else { optimum.max(maximum.min(optimum - cut)) };
                if !(g.byo[us] > 0 && g.time[us] < (g.byo[us] as f64 * 1.2) as i64) {
                    println!("info string cyf_tm behind=1 r={} cut={}{}", (rr * 100.0) as i32, cut, if odds { " odds=1" } else { "" });
                }
            }
        }
        if self.flag("USI_Ponder") && self.flag("Stochastic_Ponder") {
            optimum = maximum.min(optimum + optimum / 4);
        }
        if g.byo[us] > 0 && g.time[us] < (g.byo[us] as f64 * 1.2) as i64 {
            let t = g.byo[us] + g.time[us];
            (minimum, optimum, maximum) = (t, t, t);
            l.final_push = true;
        }
        l.minimum = l.round_up(minimum).min(remain);
        l.optimum = optimum.min(remain);
        l.maximum = l.round_up(maximum).min(remain);
        l
    }

    fn cur_pos(&self) -> crate::position::Position {
        let mut p = crate::position::Position::new();
        if let Some((sfen, mv)) = &self.game {
            p.set_sfen(sfen).unwrap();
            for &m in mv {
                if m == MOVE_NULL {
                    p.do_null_move();
                } else {
                    p.do_move(m);
                }
            }
        }
        p
    }

    fn go(&mut self, mut g: Go, t0: u64, replay: bool) {
        self.wait();
        #[cfg(feature = "zyf")]
        crate::zyf::go_mate_join(true);
        if g.mate != 0 {
            #[cfg(feature = "zyf")]
            if self.pos_bad || self.game.is_none() {
                println!("checkmate nomate");
            } else {
                crate::zyf::go_mate_start(self.cur_pos().sfen(), g.mate);
            }
            #[cfg(not(feature = "zyf"))]
            println!("checkmate notimplemented");
            return;
        }
        if g.depth == 0 {
            g.depth = self.int("DepthLimit").clamp(0, i32::MAX as i64) as i32;
        }
        if g.nodes == 0 {
            g.nodes = self.int("NodesLimit").max(0) as u64;
        }
        if !self.ready_seen || self.net.is_none() {
            println!("info string go before isready or after net change -> isready first");
            self.isready();
        }
        let Some(mut w) = self.w.take() else {
            println!("bestmove resign");
            return;
        };
        let refused = self.pos_bad || self.game.is_none();
        let (sfen, mv) = self.game.clone().unwrap_or_else(|| (STARTPOS.to_string(), Vec::new()));
        let sp = g.ponder && self.flag("Stochastic_Ponder");
        w.pos.set_sfen(&sfen).unwrap();
        let k = if sp && !mv.is_empty() { mv.len() - 1 } else { mv.len() };
        w.sp = sp;
        w.sp_rewound = sp && !mv.is_empty();
        if w.sp_rewound {
            g.searchmoves.clear();
        }
        if sp && mv.is_empty() {
            self.sp_go = None;
        }
        for &m in &mv[..k] {
            if m == MOVE_NULL {
                w.pos.do_null_move();
            } else {
                w.pos.do_move(m);
            }
        }
        w.root_only.clear();
        w.all_legal = false;
        if !g.searchmoves.is_empty() {
            let mut ml = crate::movegen::MoveList::new();
            crate::movegen::gen_legal_noall(&w.pos, &mut ml);
            for tok in &g.searchmoves {
                if matches!(tok.as_str(), "resign" | "win" | "pass" | "0000" | "null") {
                    continue;
                }
                let Some(m) = usi_move(&w.pos, tok) else { continue };
                if ml.as_slice().contains(&m) {
                    w.root_only.push(m);
                } else {
                    w.root_only.push(m);
                    w.all_legal = true;
                }
            }
        }
        if g.rtime > 0 {
            let (mut r, ply) = (g.rtime, w.pos.ply as i64);
            if ply > 0 {
                let wd = (r as f32 * 0.5).min(r as f32 * 10.0 / ply as f32) as i64;
                if wd > 0 {
                    let ns = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos() as u64).unwrap_or(0);
                    r += ((ns ^ (ns >> 29)).wrapping_mul(0x9E37_79B9_7F4A_7C15) >> 33) as i64 % wd;
                }
            }
            g.movetime = r;
        }
        w.ev.clear();
        STOP.store(false, Relaxed);
        STOP_ON_PH.store(false, Relaxed);
        QUIET_BM.store(false, Relaxed);
        EP_PEND.store(false, Relaxed);
        *EP_LIM.lock().unwrap() = None;
        PONDER.store(g.ponder, Relaxed);
        self.inf_open = g.infinite;
        let st = std::mem::take(&mut self.tl_stop);
        let mut t0 = t0;
        if !replay && !g.ponder {
            let (now, us) = (now_ms(), w.pos.side);
            let clock = g.time[us] + g.byo[us] + g.inc[us];
            let (mut wt, mut why) = (now.saturating_sub(t0), "go_wait");
            if st > 0 && now.saturating_sub(st) > wt && (now.saturating_sub(st) as i64) < clock {
                (wt, why, t0) = (now - st, "ponder_miss", st);
            }
            if wt > 50 {
                println!("info string cyf_tm wait_ms={} charged as elapsed ({})", wt, why);
            }
        }
        START_MS.store(t0, Relaxed);
        PH_MS.store(t0, Relaxed);
        let us = w.pos.side;
        {
            let p = &w.pos;
            let t = &mut w.tms;
            t.sur_now = crate::tm::TA_W_SURPRISE != 0 && t.sur_valid && p.sp > 0 && p.st[p.sp - 1].key() == t.sur_after && p.key() != t.sur_pred;
            if !g.ponder {
                t.sur_valid = false;
            }
            if t.sur_now {
                println!("info string cyf_tm surprise=1 w={}", crate::tm::TA_W_SURPRISE);
            }
            t.last_gp = w.ev.net.gp.game_phase(p);
        }
        let tune_get = |k: &str, def: i32| -> i32 {
            let lk = k.to_ascii_lowercase();
            self.vals.get(&lk).and_then(|s| s.trim().parse::<i32>().ok()).unwrap_or(def)
        };
        w.tune = crate::tune::Tune::from_lookup(tune_get);
        let mut tk = crate::tm::TMPC;
        crate::tune::apply_tm(&mut tk, tune_get);
        w.tms.sharp_mode = tune_get("Pyf_SharpMode", 0);
        w.tms.mom_mode = tune_get("Pyf_MomMode", 0);
        w.tms.gap_scale_x10 = tune_get("Pyf_SharpGapScale", 1129);
        w.tms.spread_scale_cp = tune_get("Pyf_SharpSpreadScale", 150);
        w.tms.lead_scale_cp = tune_get("Pyf_TaLeadScale", 1200);
        w.tms.ta_ceil = tune_get("Pyf_TaCeil", 322);
        w.tms.ta_floor = tune_get("Pyf_TaFloor", 1515);
        tk[crate::tm::MTT] = self.int(if us == BLACK { "MinimumThinkingTime_S" } else { "MinimumThinkingTime_G" }) as i32;
        let use_tm = !(g.movetime > 0 || g.depth > 0 || g.nodes > 0 || g.infinite);
        let mut mlh = 0;
        if use_tm {
            if let Some(pn) = w.ev.net.ple.as_ref() {
                let acc = w.ev.acc_of(&w.pos);
                mlh = pn.horizon(&w.pos, &w.ev.net.gp, &acc);
            }
        }
        if mlh > 0 {
            println!("info string cyf_tm mlh={}", mlh);
        }
        w.mmd = match self.int("MaxMovesToDraw") {
            0 => 100000,
            x => x as i32,
        };
        w.corr_kz = self.int("Cyf_CorrKz") != 0;
        w.ev.ple_max = if w.mmd < 100000 && w.ev.net.ple.is_some() { w.mmd } else { 0 };
        println!("info string cyf_ple max={} gate={} sigma={}{}", w.ev.ple_max, crate::ple::GATE, (crate::ple::SIGMA * 100.0).round() as i32,
                 if w.ev.ple_max != 0 { "" } else { " OFF (head ¬valid for net | MaxMovesToDraw 0)" });
        if w.ev.ple_max != 0 {
            ple_root(&mut w);
        }
        let mut tms = std::mem::take(&mut w.tms);
        w.lim = self.tm_init(&g, us, w.pos.ply, &tk, mlh, &mut tms);
        w.tms = tms;
        self.ep = g.ponder.then(|| (g.clone(), us, w.pos.ply, tk, mlh, w.tms.clone()));
        let opt = if w.lim.use_tm { w.lim.optimum } else { 0 };
        let bare = g.ponder && g.time == [0, 0] && g.inc == [0, 0] && g.byo == [0, 0];
        let bucket = if bare { self.last_opt } else { opt };
        if !g.ponder {
            self.last_opt = opt;
        }
        let cut = self.int("Cyf_TcCutMs");
        w.tcb = cut < 0 || (cut > 0 && bucket >= cut);
        #[cfg(feature = "zyf")]
        {
            let gp = if k < mv.len() {
                let m = mv[k];
                if m == MOVE_NULL {
                    w.pos.do_null_move();
                } else {
                    w.pos.do_move(m);
                }
                let x = w.ev.net.gp.game_phase(&w.pos);
                if m == MOVE_NULL {
                    w.pos.undo_null_move();
                } else {
                    w.pos.undo_move(m);
                }
                x
            } else {
                w.ev.net.gp.game_phase(&w.pos)
            };
            crate::zyf::arm_check(gp);
            let el = now_ms().saturating_sub(t0) as i64;
            crate::zyf::go_start(&w.pos, replay, g.ponder, g.movetime, w.lim.use_tm, w.lim.optimum, w.lim.maximum, el);
        }
        w.verbose = true;
        w.infinite = g.infinite;
        w.multi_pv = self.int("MultiPV").clamp(1, 600) as usize;
        w.vote = g.depth == 0;
        let (skd, pskd) = (self.int("Cyf_SP_SkipD").max(0) as i32, self.int("Cyf_SP_PSkipD").max(0) as i32);
        w.skip_k = if replay { skd } else { 0 };
        if g.infinite && !g.ponder && g.depth == 0 && g.nodes == 0 {
            w.skip_k = 4;
        }
        if sp && pskd > 0 {
            w.skip_k = pskd;
        }
        w.dvo = [self.int("DrawValueBlack") as i32, self.int("DrawValueWhite") as i32];
        w.pv_iv = if g.infinite { 0 } else { self.int("PvInterval").max(0) as u64 };
        (w.last_pv_ms, w.pv_sent) = (0, false);
        let resign_value = self.int("ResignValue") as i32;
        let decl = w.pos.declaration_win() != MOVE_NONE;
        let max_depth = if g.depth > 0 { g.depth.min(MAX_PLY - 1) } else { MAX_PLY - 1 };
        let wait_stop = g.ponder || g.infinite;
        let bo = crate::book::Opts::from(&|k: &str| self.opt(k));
        self.th = Some(
            crate::pool::spawn(0, move || {
                    let mut book = None;
                    if decl || refused {
                        skip_head(&mut w);
                        w.rm.clear();
                    } else {
                        book = book_go(&mut w, &bo);
                        if book.is_none() {
                            w.go_opts(max_depth, replay);
                        }
                    }
                    while wait_stop && !STOP.load(Relaxed) && (PONDER.load(Relaxed) || g.infinite) {
                        std::thread::sleep(std::time::Duration::from_millis(1));
                    }
                    #[cfg(feature = "zyf")]
                    let tes = {
                        let throwaway = PONDER.load(Relaxed);
                        crate::zyf::bestmove(&mut w.pos, &mut w.rm, throwaway, !g.searchmoves.is_empty());
                        let hint = if g.ponder || !w.lim.use_tm { 0 } else { w.lim.optimum };
                        let el = now_ms().saturating_sub(START_MS.load(Relaxed)) as i64;
                        match w.rm.first().and_then(|r| r.pv.first().copied()) {
                            Some(bm) if !decl => crate::zyf::tesuki(&mut w.pos, bm, throwaway, w.lim.use_tm, g.ponder, hint, w.lim.remain, el),
                            _ => -1,
                        }
                    };
                    #[cfg(not(feature = "zyf"))]
                    let tes = -1;
                    w.last_gap = -1;
                    if !decl && w.rm.first().is_some_and(|r| r.score.abs() != VALUE_INF) {
                        let (n, s1, s2) = w.root_gap();
                        if n > 0 {
                            w.last_gap = s1 - s2;
                        }
                    }
                    if let Some(r) = w.rm.first() {
                        let cp_ok = r.score.abs() != VALUE_INF;
                        let ply = w.pos.ply;
                        w.tms.post_move(ply, if cp_ok { 100 * r.score / 90 } else { 0 }, cp_ok, tes, w.last_gap);
                        use crate::ple::g6;
                        println!("info string csm trend={} sharpness={} gap={} tesuki={}", g6(w.tms.trend), g6(w.tms.sharp), w.last_gap, w.tms.tesuki);
                        if w.tms.sharp_mode != 0 || w.tms.mom_mode != 0 {
                            println!(
                                "info string csm_ext sharp_mode={} sharp_valid={} sharp_i={} sharp_t={} mom_mode={} dgp={}",
                                w.tms.sharp_mode, w.tms.sharp_valid, g6(w.tms.sharp_i), g6(w.tms.sharp_t), w.tms.mom_mode, g6(w.tms.dgp)
                            );
                        }
                        let (l, q) = (w.lim, w.rec5);
                        use crate::tm::r3;
                        let ba = if book.is_some() { crate::book::attribution() } else { (-2, "-".to_string()) };
                        println!(
                            "info string cyfrs_tm ply={} bm={} optimum_ms={} maximum_ms={} minimum_ms={} search_end_ms={} tm_n={} tt_ms={} fe={} red={} bmi={} hbe={} bmc={} stop={} stop_ms={} stop_d={} nodes={} book={} book_slot={} book_cp={} book_file={}",
                            ply, move_usi(book.map_or(r.pv[0], |b| b.0)), l.optimum, l.maximum, l.minimum, w.search_end, q.n, q.tt as i64, r3(q.fe), r3(q.red), r3(q.bmi), r3(q.hbe), r3(q.bmc), q.stop, q.stop_ms, q.stop_d, w.nodes, book.is_some() as i32, ba.0, book.map_or(0, |b| crate::book::cp_to_value(b.2)), ba.1
                        );
                    }
                    let mut pm = MOVE_NONE;
                    if let Some((bm, bpm, _)) = book {
                        let _ = bm;
                        pm = bpm;
                    } else if !decl && !w.rm.is_empty() {
                        let bm = w.rm[0].pv[0];
                        w.pos.do_move(bm);
                        let legal = legal_moves(&w.pos);
                        if w.rm[0].pv.len() == 1 {
                            let (hit, d, _) = w.tt.probe(w.pos.key(), &w.pos);
                            let c = if hit && d.mv != MOVE_NONE { d.mv } else { w.ponder_cand };
                            if c != MOVE_NONE && legal.contains(&c) {
                                w.rm[0].pv.push(c);
                                w.pv_sent = false;
                            }
                        }
                        if let Some(&m) = w.rm[0].pv.get(1) {
                            if legal.contains(&m) {
                                pm = m;
                            }
                        }
                        w.pos.undo_move(bm);
                    }
                    let resign = w.rm.first().is_some_and(|r| {
                        should_resign_by_value(decl, w.completed_depth, r.score, r.usi_score, resign_value)
                    });
                    if w.verbose && (decl || w.rm.is_empty() || !w.pv_sent || resign) {
                        let ms = now_ms().saturating_sub(START_MS.load(Relaxed)).max(1);
                        if let Some((bm, _, v)) = book {
                            let pv = if pm != MOVE_NONE { format!("{} {}", move_usi(bm), move_usi(pm)) } else { move_usi(bm) };
                            println!("info depth 0 multipv 1 score cp {} nodes 0 nps 0 hashfull {} time {} pv {}", v, w.tt.hashfull(0), ms, pv);
                        } else if decl || w.rm.is_empty() {
                            let (sc, mv) = if decl { ("mate 1", "win") } else { ("mate -1", "resign") };
                            println!("info depth 0 multipv 1 score {} nodes 0 nps 0 hashfull {} time {} pv {}", sc, w.tt.hashfull(0), ms, mv);
                        } else {
                            w.print_info(w.completed_depth, ms);
                        }
                    }
                    use crate::cyflegal as cl;
                    let cand = if decl {
                        MOVE_WIN
                    } else if let Some((bm, _, _)) = book {
                        bm
                    } else if resign || w.rm.is_empty() {
                        cl::MOVE_RESIGN
                    } else {
                        w.rm[0].pv[0]
                    };
                    let gm = cl::gate(&mut w.pos, cand, &w.rm);
                    let pm = if gm == cl::normalize(&w.pos, cand) { cl::ponder(&mut w.pos, gm, pm) } else { MOVE_NONE };
                    if crate::tm::TA_W_SURPRISE != 0 && !PONDER.load(Relaxed) {
                        w.tms.sur_valid = false;
                        if cl::is_ok(gm) && cl::is_ok(pm) && w.pos.pseudo_legal_s::<true>(gm) && w.pos.legal(gm) {
                            w.pos.do_move(gm);
                            if w.pos.pseudo_legal_s::<true>(pm) && w.pos.legal(pm) {
                                w.tms.sur_after = w.pos.key();
                                w.tms.sur_pred = w.pos.key_after(pm);
                                w.tms.sur_valid = true;
                            }
                            w.pos.undo_move(gm);
                        }
                    }
                    #[cfg(feature = "gpstat")]
                    if !QUIET_BM.load(Relaxed) {
                        let (rb, gc) = w.gp_report();
                        println!(
                            "info string gpstat root {} {} {} {} {} {} {} {} {}",
                            rb, gc[0], gc[1], gc[2], gc[3], gc[4], gc[5], gc[6], gc[7]
                        );
                    }
                    if !QUIET_BM.load(Relaxed) {
                        let p = if cl::is_ok(pm) { format!(" ponder {}", move_usi(pm)) } else { String::new() };
                        println!("bestmove {}{}", cl::usi(gm), p);
                    }
                    #[cfg(feature = "zyf")]
                    crate::zyf::report(QUIET_BM.load(Relaxed));
                    w
                }),
        );
    }

    fn ponderhit(&mut self, ph: &[&str], t0: u64) {
        if let Some(gt) = self.sp_go.take() {
            QUIET_BM.store(true, Relaxed);
            self.stop();
            let t = replay_tokens(&gt, ph);
            self.go(parse_go(&t), t0, true);
        } else {
            #[cfg(feature = "zyf")]
            crate::zyf::ponderhit();
            if let Some((mut g, us, ply, tk, mlh, mut tms)) = self.ep.take() {
                let mut any = false;
                let mut i = 0;
                while i < ph.len() {
                    let k = ph[i];
                    i += 1;
                    if !matches!(k, "btime" | "wtime" | "binc" | "winc" | "byoyomi") {
                        continue;
                    }
                    let Some(&v) = ph.get(i) else { break };
                    i += 1;
                    if v.is_empty() || v.len() > 18 || !v.bytes().all(|c| c.is_ascii_digit()) {
                        continue;
                    }
                    let t: i64 = v.parse().unwrap();
                    match k {
                        "btime" => g.time[BLACK] = t,
                        "wtime" => g.time[WHITE] = t,
                        "binc" => g.inc[BLACK] = t,
                        "winc" => g.inc[WHITE] = t,
                        _ => g.byo = [t; 2],
                    }
                    any = true;
                }
                if any {
                    let l = self.tm_init(&g, us, ply, &tk, mlh, &mut tms);
                    *EP_LIM.lock().unwrap() = Some((l, tms, ph.join(" ")));
                    EP_PEND.store(true, Relaxed);
                }
            }
            PH_MS.store(t0, Relaxed);
            PONDER.store(false, Relaxed);
        }
    }
}

fn print_usi() {
    println!(
        "id name {}",
        if cfg!(cyf_universal) {
            "ジャンカルロ・スーパー総一郎Re:SIMD・フィジケラ"
        } else if cfg!(feature = "ferret") {
            "Ferret"
        } else if cfg!(feature = "w3072") {
            "3072"
        } else if cfg!(feature = "w2048") {
            "2048"
        } else if cfg!(feature = "sirius") {
            "Sirius"
        } else if cfg!(feature = "ngsv5b") {
            "Cyfamate ngs_v5beta"
        } else if cfg!(feature = "ngsv5a") {
            "Cyfamate ngs_v5alpha"
        } else if cfg!(feature = "ngsb") {
            "Cyfamate ngs_v5b"
        } else if cfg!(feature = "ngsa") {
            "Cyfamate ngs_v5a"
        } else {
            "Cyfamate-rs"
        }
    );
    println!("id author{}", if cfg!(any(cyf_universal, feature = "sirius")) { "" } else { " yfamate" });
    for (n, t, d) in OPTS {
        if cfg!(feature = "sirius") && (n.ends_with("_S") || n.ends_with("_G")) {
            continue;
        }
        if cfg!(feature = "release") && opt_dev(n) || n == "Zyf_Mate_Threads" && !cfg!(feature = "zyf") {
            continue;
        }
        if n == "EvalDir" {
            for l in crate::book::usi_lines().into_iter().filter(|l| !cfg!(feature = "release") || !l.contains("name Book_")) {
                println!("{}", l);
            }
        }
        if t == "string" || t == "check" {
            println!("option name {} type {} default {}", n, t, d);
        } else {
            let (mm, rest) = t.split_once(' ').unwrap();
            println!("option name {} type {} default {} {}", n, mm, d, rest);
        }
    }
    if !cfg!(feature = "release") {
        for &(n, d, lo, hi) in crate::tune::SEARCH_TUNE_OPTS
            .iter()
            .chain(crate::tune::GP_TUNE_OPTS.iter())
            .chain(crate::tune::AX_TUNE_OPTS.iter()).chain(crate::tune::SIG_TUNE_OPTS.iter())
            .chain(crate::tune::TEMP_SCALE_OPTS.iter())
            .chain(crate::tune::MODE_OPTS.iter())
        {
            println!("option name {} type spin default {} min {} max {}", n, d, lo, hi);
        }
        for &(n, _, d, lo, hi) in crate::tune::TM_TUNE_OPTS.iter().chain(crate::tune::TA_TMPC_OPTS.iter()) {
            println!("option name {} type spin default {} min {} max {}", n, d, lo, hi);
        }
    }
    println!("usiok");
}

pub(crate) fn usi_move16(s: &str) -> u16 {
    let b = s.as_bytes();
    let sq = |f: u8, r: u8| ((b'1'..=b'9').contains(&f) && (b'a'..=b'i').contains(&r)).then(|| (f - b'1') as u32 * 9 + (r - b'a') as u32);
    if b.len() <= 3 {
        return 0;
    }
    let Some(to) = sq(b[2], b[3]) else { return 0 };
    if b[1] == b'*' {
        return match b"PLNSBRG".iter().position(|&c| c == b[0]) {
            Some(i) => (to | ((i as u32 + 1) << 7) | MOVE_DROP) as u16,
            None => 0,
        };
    }
    let pro = if b.len() == 5 && b[4] == b'+' { MOVE_PROMOTE } else { 0 };
    sq(b[0], b[1]).map_or(0, |from| (to | (from << 7) | pro) as u16)
}

fn usi_move(p: &crate::position::Position, tok: &str) -> Option<Move> {
    let m = p.to_move(usi_move16(tok));
    if p.pseudo_legal_s::<true>(m) && p.legal(m) {
        return Some(m);
    }
    println!("info string Error! : Illegal Input Move : {tok}");
    None
}

pub fn run(first: Option<String>) {
    let mut e = Engine {
        vals: OPTS
            .iter()
            .map(|(n, _, d)| (n.to_ascii_lowercase(), d.to_string()))
            .chain(
                crate::tune::SEARCH_TUNE_OPTS
                    .iter()
                    .chain(crate::tune::GP_TUNE_OPTS.iter())
            .chain(crate::tune::AX_TUNE_OPTS.iter()).chain(crate::tune::SIG_TUNE_OPTS.iter())
                    .chain(crate::tune::TEMP_SCALE_OPTS.iter())
                    .chain(crate::tune::MODE_OPTS.iter())
                    .map(|&(n, d, _, _)| (n.to_ascii_lowercase(), d.to_string())),
            )
            .chain(
                crate::tune::TM_TUNE_OPTS
                    .iter()
                    .chain(crate::tune::TA_TMPC_OPTS.iter())
                    .map(|&(n, _, d, _, _)| (n.to_ascii_lowercase(), d.to_string())),
            )
            .chain(crate::book::defaults().into_iter().map(|(n, d)| (n.to_ascii_lowercase(), d)))
            .collect(),
        fixed: HashSet::new(),
        net: None,
        net_path: String::new(),
        net_copy: Vec::new(),
        w: None,
        hash_mb: 0,
        threads: 0,
        th: None,
        game: Some((STARTPOS.to_string(), Vec::new())),
        pos_bad: false,
        ready_seen: false,
        sp_go: None,
        ep: None,
        inf_open: false,
        last_opt: 0,
        tl_stop: 0,
        vpos: None,
    };
    let stdin = std::io::stdin();
    let mut lines = first.into_iter().chain(stdin.lock().lines().map_while(Result::ok));
    while let Some(line) = lines.next() {
        let t0 = now_ms();
        let t: Vec<&str> = line.split_whitespace().collect();
        let Some(&cmd) = t.first() else { continue };
        match cmd {
            "usi" => print_usi(),
            "isready" => {
                if e.th.is_some() && !(PONDER.load(Relaxed) || e.inf_open) {
                    e.wait();
                }
                if e.th.is_none() {
                    e.isready();
                } else {
                    println!("readyok");
                }
            }
            "setoption" => {
                let (mut name, v) = parse_setoption(&line);
                if cfg!(feature = "sirius") && name.get(..7).is_some_and(|p| p.eq_ignore_ascii_case("Sirius_")) {
                    let rest = name[7..].to_string();
                    name = ["Cyf_", "Zyf_", "Pyf_"].iter().map(|p| format!("{p}{rest}")).find(|n| known(n)).unwrap_or(format!("Cyf_{rest}"));
                }
                let k = name.to_ascii_lowercase();
                if known(&k) {
                    e.set(&name, &v, false);
                } else {
                    println!("No such option: {}", name);
                }
            }
            "usinewgame" => {
                e.stop();
                e.tl_stop = 0;
                #[cfg(feature = "zyf")]
                crate::zyf::disarm();
                if let Some(w) = e.w.as_mut() {
                    w.tms.b0_set = false;
                }
            }
            "position" => e.position(&t[1..]),
            "go" => {
                if e.th.is_some() && e.inf_open && !PONDER.load(Relaxed) {
                    println!("info string implicit stop: go during go infinite");
                    #[cfg(feature = "zyf")]
                    crate::zyf::cancel();
                    e.tl_stop = 0;
                    e.sp_go = None;
                    e.stop();
                    #[cfg(feature = "zyf")]
                    crate::zyf::go_mate_join(true);
                }
                if e.th.is_some() && (e.inf_open || PONDER.load(Relaxed)) {
                    println!("info string go ignored: search in progress");
                    continue;
                }
                let g = parse_go(&t[1..]);
                e.sp_go = (g.ponder && e.flag("Stochastic_Ponder")).then(|| t[1..].iter().map(|x| x.to_string()).collect());
                e.go(g, t0, false);
            }
            "stop" | "gameover" => {
                #[cfg(feature = "zyf")]
                crate::zyf::cancel();
                e.tl_stop = if cmd == "stop" && e.th.is_some() && PONDER.load(Relaxed) { t0 } else { 0 };
                e.sp_go = None;
                e.stop();
                #[cfg(feature = "zyf")]
                crate::zyf::go_mate_join(true);
            }
            "ponderhit" => e.ponderhit(&t[1..], t0),
            #[cfg(not(feature = "tournament"))]
            "cyflegal" => {
                let mut p = e.cur_pos();
                crate::cyflegal::command(&mut p, t.get(1).copied().unwrap_or(""), t.get(2).copied().unwrap_or(""));
            }
            "quit" => {
                #[cfg(feature = "zyf")]
                crate::zyf::cancel();
                e.stop();
                break;
            }
            _ => println!("info string unknown command: {}", line),
        }
    }
    e.stop();
    #[cfg(feature = "zyf")]
    crate::zyf::go_mate_join(true);
}

fn skip_head(w: &mut Worker) {
    w.tt.new_search();
    let (us, dvo) = (w.pos.side, w.dvo);
    if w.verbose {
        if us == WHITE && w.pos.ply == WDL_PLY.load(Relaxed) + 2 && !w.sp {
            let lv = WDL_V.load(Relaxed);
            let vcp = lv * 100 / 90;
            println!("info string wdl link v {} draw {}", lv, (dvo[WHITE] - 86 * vcp / (vcp.abs() + 157)) * 90 / 100);
        }
        if w.sp_rewound {
            let me = us ^ 1;
            println!("info string sp drawsign me={} draw {}", if me == BLACK { "b" } else { "w" }, dvo[me] * 90 / 100);
        }
    }
}

fn book_go(w: &mut Worker, bo: &crate::book::Opts) -> Option<(Move, Move, i32)> {
    let (hit, lines) = crate::book::probe(&mut w.pos, bo);
    let Some(h) = hit else {
        for l in lines {
            println!("{}", l);
        }
        return None;
    };
    skip_head(w);
    for l in lines {
        println!("{}", l);
    }
    let mut ml = crate::movegen::MoveList::new();
    crate::movegen::gen_legal_noall(&w.pos, &mut ml);
    w.rm = (if w.root_only.is_empty() { ml.as_slice() } else { &w.root_only[..] })
        .iter()
        .map(|&m| RootMove { pv: vec![m], score: -VALUE_INF, prev: -VALUE_INF, avg: -VALUE_INF, msq: -(VALUE_INF as i64) * (VALUE_INF as i64), sel_depth: 0, effort: 0, usi_score: -VALUE_INF, lb: false, ub: false, keep: 0 })
        .collect();
    (w.nodes, w.completed_depth, w.search_end, w.rec5) = (0, 0, 0, crate::tm::Rec5::default());
    (w.tmm.best_prev, w.tmm.best_prev_avg, w.tmm.last_game_ply) = (-VALUE_INF, -VALUE_INF, w.pos.ply);
    Some(h)
}

fn ple_root(w: &mut Worker) {
    use crate::ple::g6;
    let net = w.ev.net;
    let pn = net.ple.as_ref().unwrap();
    let max = w.ev.ple_max;
    let mut keep = max;
    w.ev.ple_max = 0;
    let v = w.ev.evaluate(&w.pos).score;
    let acc = w.ev.acc_of(&w.pos);
    let (r, y, mut p) = pn.root(max, &w.pos, &net.gp, &acc);
    let ye = pn.head(&w.pos, &net.gp, &acc);
    if (y - ye).abs() > 0.01 {
        println!("info string cyf_ple head MISMATCH y={} ye={} -> off", g6(y), g6(ye));
        keep = 0;
    }
    if r > crate::ple::GATE {
        p = 1.0;
    }
    w.ev.ple_max = keep;
    let v2 = w.ev.evaluate(&w.pos).score;
    println!("info string cyf_ple root ply={} R={} y={} P={} v={} v2={} ye={}", w.pos.ply, r, g6(y), g6(p), v, v2, g6(ye));
}

fn parse_setoption(line: &str) -> (String, String) {
    let mut spans = Vec::new();
    let mut in_tok = false;
    let mut start = 0;
    for (i, ch) in line.char_indices() {
        if ch.is_whitespace() {
            if in_tok {
                spans.push((start, i));
                in_tok = false;
            }
        } else if !in_tok {
            start = i;
            in_tok = true;
        }
    }
    if in_tok {
        spans.push((start, line.len()));
    }
    let r = spans.get(2..).unwrap_or(&[]);
    let vi = r.iter().position(|&(s, e)| &line[s..e] == "value").unwrap_or(r.len());
    let name = r[..vi].iter().map(|&(s, e)| &line[s..e]).collect::<Vec<_>>().join(" ");
    let value = if vi < r.len() { line[r[vi].1..].trim().to_string() } else { String::new() };
    (name, value)
}

#[inline]
fn should_resign_by_value(decl: bool, completed_depth: i32, score: i32, usi_score: i32, resign_value: i32) -> bool {
    if decl || completed_depth < 1 || score == -VALUE_INF {
        return false;
    }
    let rs = if usi_score == -VALUE_INF { 0 } else { usi_score };
    100 * rs / 90 <= -resign_value
}

