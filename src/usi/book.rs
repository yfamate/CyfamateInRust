use crate::movegen::legal_moves;
use crate::position::{Position, Rep};
use crate::types::*;
use std::collections::HashMap;
use std::fs::File;
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom};
use std::sync::Mutex;

pub const POOL_NB: usize = 10;
const MAX_PLY: i32 = 246;

fn is_ok16(m: u32) -> bool {
    let m = m & 0xffff;
    (m >> 7) != (m & 0x7f)
}

const USI_PIECE: &str = ". P L N S B R G K +P+L+N+S+B+R+G+.p l n s b r g k +p+l+n+s+b+r+g+k";

pub fn usi16(m: u32) -> String {
    let m = m & 0xffff;
    if !is_ok16(m) {
        return match m {
            258 => "resign",
            387 => "win",
            129 => "null",
            0 => "none",
            _ => "",
        }
        .to_string();
    }
    let to = (m & 0x7f) as usize;
    let fr = ((m >> 7) & 0x7f) as usize;
    if m & MOVE_DROP != 0 {
        let p = USI_PIECE.get(fr * 2..fr * 2 + 2).unwrap_or("").trim_end();
        format!("{}*{}", p, sq_str(to))
    } else {
        format!("{}{}{}", sq_str(fr), sq_str(to), if m & MOVE_PROMOTE != 0 { "+" } else { "" })
    }
}

fn sq_str(sq: usize) -> String {
    format!("{}{}", (b'1'.wrapping_add((sq / 9) as u8)) as char, (b'a'.wrapping_add((sq % 9) as u8)) as char)
}

pub fn to_move(pos: &Position, m: u32) -> Move {
    let m = m & 0xffff;
    if !is_ok16(m) {
        return m;
    }
    if m & MOVE_DROP != 0 {
        let pt = ((m >> 7) & 0x7f) as u8;
        return m + ((make_piece(pos.side, pt) as u32) << 16);
    }
    let from = mv_from(m);
    if from >= 81 {
        return MOVE_NONE;
    }
    let pc = pos.board[from];
    if pc == NO_PIECE || color_of(pc) != pos.side {
        return MOVE_NONE;
    }
    if m & MOVE_PROMOTE != 0 {
        if type_of(pc) >= GOLD {
            return MOVE_NONE;
        }
        return m + (((pc + PROMOTE) as u32) << 16);
    }
    m + ((pc as u32) << 16)
}

fn is_legal(pos: &Position, m: Move) -> bool {
    is_ok16(m) && legal_moves(pos).contains(&m)
}

fn usi_to_sq(f: u8, r: u8) -> Option<u32> {
    let f = f.wrapping_sub(b'1');
    let r = r.wrapping_sub(b'a');
    if f <= 8 && r <= 8 { Some(f as u32 * 9 + r as u32) } else { None }
}

fn to_move16(s: &[u8]) -> u32 {
    if s.len() <= 3 {
        return 0;
    }
    let Some(to) = usi_to_sq(s[2], s[3]) else { return 0 };
    let promote = s.len() == 5 && s[4] == b'+';
    if s[1] == b'*' {
        return match b"PLNSBRG".iter().position(|&c| c == s[0]) {
            Some(i) => to | ((i as u32 + 1) << 7) | MOVE_DROP,
            None => 0,
        };
    }
    match usi_to_sq(s[0], s[1]) {
        Some(from) => to | (from << 7) | if promote { MOVE_PROMOTE } else { 0 },
        None => 0,
    }
}

fn flip_move(m: u16) -> u16 {
    if m == 0 {
        return m;
    }
    let m = m as i32;
    let to = 80 - (m & 0x7f);
    let fr = (m >> 7) & 0x7f;
    let r = if m & MOVE_DROP as i32 != 0 {
        to + (fr << 7) + MOVE_DROP as i32
    } else if m & MOVE_PROMOTE as i32 != 0 {
        to + ((80 - fr) << 7) + MOVE_PROMOTE as i32
    } else {
        to + ((80 - fr) << 7)
    };
    r as u16
}

#[derive(Clone, Copy, Debug)]
struct BM {
    mv: u16,
    ponder: u16,
    value: i32,
    depth: i32,
    count: u64,
}

type Moves = Option<Vec<BM>>;

fn sort_moves(v: &mut [BM]) {
    v.sort_by(|a, b| if a.count != b.count { b.count.cmp(&a.count) } else { b.value.cmp(&a.value) });
}

fn atoll(s: &[u8]) -> i64 {
    let mut i = 0;
    while i < s.len() && matches!(s[i], b' ' | b'\t' | b'\n' | b'\x0b' | b'\x0c' | b'\r') {
        i += 1;
    }
    let mut neg = false;
    if i < s.len() && (s[i] == b'+' || s[i] == b'-') {
        neg = s[i] == b'-';
        i += 1;
    }
    let mut v: i128 = 0;
    while i < s.len() && s[i].is_ascii_digit() {
        v = (v * 10 + (s[i] - b'0') as i128).min(1 << 70);
        i += 1;
    }
    let v = if neg { -v } else { v };
    v.clamp(i64::MIN as i128, i64::MAX as i128) as i64
}

fn bm_from_line(line: &[u8]) -> BM {
    let mut toks = line.split(|&c| c == b' ').filter(|t| !t.is_empty());
    let mv = toks.next().unwrap_or(b"");
    let po = toks.next().unwrap_or(b"");
    let num = |t: Option<&[u8]>, d: i64| t.map_or(d, atoll);
    let value = num(toks.next(), 0) as i32;
    let depth = num(toks.next(), 0) as i32;
    let count = num(toks.next(), 1) as u64;
    let m16 = |s: &[u8]| if s == b"none" || s == b"None" || s == b"resign" { 0 } else { to_move16(s) as u16 };
    BM { mv: m16(mv), ponder: m16(po), value, depth, count }
}

fn flipped(v: Vec<BM>) -> Vec<BM> {
    let mut r: Vec<BM> = v.into_iter().map(|b| BM { mv: flip_move(b.mv), ponder: flip_move(b.ponder), ..b }).collect();
    sort_moves(&mut r);
    r
}

fn trim_number(s: &[u8]) -> &[u8] {
    let ws = |c: u8| matches!(c, b'\r' | b'\n' | b' ' | b'\t');
    let mut e = s.len();
    while e > 0 && ws(s[e - 1]) {
        e -= 1;
    }
    while e > 0 && s[e - 1].is_ascii_digit() {
        e -= 1;
    }
    while e > 0 && ws(s[e - 1]) {
        e -= 1;
    }
    &s[..e]
}

struct Board {
    b: [Piece; 81],
    side: Color,
    hand: [Hand; 2],
}

impl Board {
    fn of(pos: &Position) -> Board {
        Board { b: pos.board, side: pos.side, hand: pos.hand }
    }

    fn flip(&self) -> Board {
        let mut b = [NO_PIECE; 81];
        for sq in 0..81 {
            let pc = self.b[sq];
            b[80 - sq] = if pc == NO_PIECE { NO_PIECE } else { pc ^ 16 };
        }
        Board { b, side: self.side ^ 1, hand: [self.hand[1], self.hand[0]] }
    }

    fn sfen(&self) -> String {
        let mut out = String::new();
        for r in 0..9 {
            let mut empty = 0;
            for f in (0..9).rev() {
                let pc = self.b[f * 9 + r];
                if pc == NO_PIECE {
                    empty += 1;
                    continue;
                }
                if empty > 0 {
                    out.push_str(&empty.to_string());
                    empty = 0;
                }
                let mut pt = type_of(pc);
                if pt > KING {
                    out.push('+');
                    pt -= PROMOTE;
                }
                let ch = PIECE_CHARS[pt as usize] as char;
                out.push(if color_of(pc) == BLACK { ch } else { ch.to_ascii_lowercase() });
            }
            if empty > 0 {
                out.push_str(&empty.to_string());
            }
            if r < 8 {
                out.push('/');
            }
        }
        out.push_str(if self.side == BLACK { " b " } else { " w " });
        let mut h = String::new();
        for c in 0..2 {
            for pt in [ROOK, BISHOP, GOLD, SILVER, KNIGHT, LANCE, PAWN] {
                let n = hand_count(self.hand[c], pt);
                if n == 0 {
                    continue;
                }
                if n > 1 {
                    h.push_str(&n.to_string());
                }
                let ch = PIECE_CHARS[pt as usize] as char;
                h.push(if c == BLACK { ch } else { ch.to_ascii_lowercase() });
            }
        }
        out.push_str(if h.is_empty() { "-" } else { &h });
        out
    }

    fn pack(&self) -> [u8; 32] {
        const HUF: [(u32, u32); 8] = [(0, 1), (1, 2), (3, 4), (0x0b, 4), (7, 4), (0x1f, 6), (0x3f, 6), (0x0f, 5)];
        const BOX: [(u32, u32); 8] = [(0, 0), (2, 2), (9, 4), (0x0d, 4), (0x0b, 4), (0x2f, 6), (0x3f, 6), (0x1b, 5)];
        const ORDER: [u8; 7] = [PAWN, LANCE, KNIGHT, SILVER, GOLD, BISHOP, ROOK];
        let mut d = [0u8; 32];
        let mut c = 0usize;
        let mut put = |d: &mut [u8; 32], v: u32, n: u32| {
            for i in 0..n {
                if c < 256 && (v >> i) & 1 != 0 {
                    d[c / 8] |= 1 << (c & 7);
                }
                c += 1;
            }
        };
        let mut hp: [i32; 8] = [0, 18, 4, 4, 4, 2, 2, 4];
        put(&mut d, self.side as u32, 1);
        for col in [BLACK, WHITE] {
            let k = (0..81).find(|&s| self.b[s] == make_piece(col, KING)).unwrap_or(SQ_NB);
            put(&mut d, k as u32, 7);
        }
        for sq in 0..81 {
            let pc = self.b[sq];
            if type_of(pc) == KING {
                continue;
            }
            let raw = raw_type(type_of(pc)) as usize;
            let (code, bits) = HUF[raw & 7];
            put(&mut d, code, bits);
            if pc == NO_PIECE {
                continue;
            }
            if raw != GOLD as usize {
                put(&mut d, (type_of(pc) > KING) as u32, 1);
            }
            put(&mut d, color_of(pc) as u32, 1);
            hp[raw & 7] -= 1;
        }
        for col in [BLACK, WHITE] {
            for pt in ORDER {
                let n = hand_count(self.hand[col], pt);
                let (code, bits) = HUF[pt as usize];
                for _ in 0..n {
                    put(&mut d, code >> 1, bits - 1);
                    if pt != GOLD {
                        put(&mut d, 0, 1);
                    }
                    put(&mut d, col as u32, 1);
                }
                hp[pt as usize] -= n as i32;
            }
        }
        for pt in ORDER {
            let (code, bits) = BOX[pt as usize];
            for _ in 0..hp[pt as usize].max(0) {
                put(&mut d, code, bits);
                if pt != GOLD {
                    put(&mut d, 0, 1);
                }
            }
        }
        d
    }
}

struct Zob {
    piece: Vec<[u64; 81]>,
    hand: Vec<[u64; 19]>,
    turn: u64,
}

struct Mt64 {
    mt: [u64; 312],
    i: usize,
}

impl Mt64 {
    fn new(seed: u64) -> Mt64 {
        let mut mt = [0u64; 312];
        mt[0] = seed;
        for i in 1..312 {
            mt[i] = 6364136223846793005u64.wrapping_mul(mt[i - 1] ^ (mt[i - 1] >> 62)).wrapping_add(i as u64);
        }
        Mt64 { mt, i: 312 }
    }

    fn next(&mut self) -> u64 {
        if self.i >= 312 {
            for k in 0..312 {
                let x = (self.mt[k] & 0xFFFF_FFFF_8000_0000) | (self.mt[(k + 1) % 312] & 0x7FFF_FFFF);
                let mut xa = x >> 1;
                if x & 1 != 0 {
                    xa ^= 0xB502_6F5A_A966_19E9;
                }
                self.mt[k] = self.mt[(k + 156) % 312] ^ xa;
            }
            self.i = 0;
        }
        let mut x = self.mt[self.i];
        self.i += 1;
        x ^= (x >> 29) & 0x5555_5555_5555_5555;
        x ^= (x << 17) & 0x71D6_7FFF_EDA6_0000;
        x ^= (x << 37) & 0xFFF7_EEE0_0000_0000;
        x ^ (x >> 43)
    }
}

fn zob() -> &'static Zob {
    static Z: std::sync::OnceLock<Zob> = std::sync::OnceLock::new();
    Z.get_or_init(|| {
        let mut mt = Mt64::new(5489);
        let mut piece = vec![[0u64; 81]; 31];
        for (p, row) in piece.iter_mut().enumerate() {
            for v in row.iter_mut() {
                *v = mt.next().wrapping_mul((p != 0) as u64);
            }
        }
        let mut hand = vec![[0u64; 19]; 7];
        for row in hand.iter_mut() {
            for v in row.iter_mut() {
                *v = mt.next();
            }
        }
        Zob { piece, hand, turn: mt.next() }
    })
}

type AperyMap = HashMap<u64, Vec<(u16, u16, i32)>>;
static APERY: Mutex<Option<AperyMap>> = Mutex::new(None);

fn apery_key(pos: &Position) -> u64 {
    const MAP: [usize; 8] = [usize::MAX, 0, 1, 2, 3, 5, 6, 4];
    let z = zob();
    let mut k = 0u64;
    for sq in 0..81 {
        k ^= z.piece.get(pos.board[sq] as usize).map_or(0, |r| r[sq]);
    }
    let h = pos.hand[pos.side];
    for pt in PAWN..=GOLD {
        k ^= z.hand[MAP[pt as usize]][(hand_count(h, pt) as usize).min(18)];
    }
    if pos.side == WHITE {
        k ^= z.turn;
    }
    k
}

fn apery_load(path: &str) {
    let mut m = AperyMap::new();
    match open_file(path) {
        Some(f) => {
            let mut r = BufReader::new(f);
            let mut e = [0u8; 16];
            while r.read_exact(&mut e).is_ok() {
                let key = u64::from_le_bytes(e[0..8].try_into().unwrap());
                let ftp = u16::from_le_bytes([e[8], e[9]]);
                let cnt = u16::from_le_bytes([e[10], e[11]]);
                let sc = i32::from_le_bytes(e[12..16].try_into().unwrap());
                m.entry(key).or_default().push((ftp, cnt, sc));
            }
        }
        None => println!("info string could not open an apery book file. {}", path),
    }
    *APERY.lock().unwrap() = Some(m);
}

fn apery_conv(a: u16) -> u16 {
    let to = a & 0x7f;
    let from = (a >> 7) & 0x7f;
    if a & (1 << 14) != 0 {
        to + (from << 7) + MOVE_PROMOTE as u16
    } else if from >= 81 {
        to + ((from - 80) << 7) + MOVE_DROP as u16
    } else {
        to + (from << 7)
    }
}

fn open_file(path: &str) -> Option<File> {
    let f = File::open(path).ok()?;
    if f.metadata().map_or(true, |m| m.is_dir()) {
        return None;
    }
    Some(f)
}

fn exists(path: &str) -> bool {
    open_file(path).is_some()
}

pub fn file_name(p: &str) -> &str {
    match p.rfind(['\\', '/']) {
        Some(i) => &p[i + 1..],
        None => p,
    }
}

fn is_absolute(p: &str) -> bool {
    let b = p.as_bytes();
    !b.is_empty() && (matches!(b[0], b'\\' | b'/' | b'~') || (b.len() >= 2 && b[1] == b':'))
}

pub fn combine(folder: &str, f: &str) -> String {
    if is_absolute(f) {
        f.to_string()
    } else if !folder.is_empty() && !folder.ends_with('/') && !folder.ends_with('\\') {
        format!("{}/{}", folder, f)
    } else {
        format!("{}{}", folder, f)
    }
}

pub fn binary_folder() -> String {
    let a0 = std::env::args_os().next().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let mut b = match a0.rfind(['\\', '/']) {
        Some(p) => a0[..=p].to_string(),
        None => ".\\".to_string(),
    };
    if b.starts_with(".\\") {
        let wd = std::env::current_dir().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default();
        b.replace_range(0..1, &wd);
    }
    b
}

fn priority_name(base: &str, idx: usize) -> String {
    let (stem, ybb) = if let Some(s) = base.strip_suffix(".db") {
        (s, false)
    } else if let Some(s) = base.strip_suffix(".ybb") {
        (s, true)
    } else {
        return String::new();
    };
    let (e1, e2) = if ybb { (".ybb", ".db") } else { (".db", ".ybb") };
    let p = format!("{}-{:03}{}", stem, idx, e1);
    let s = format!("{}-{:03}{}", stem, idx, e2);
    if exists(&p) {
        if exists(&s) {
            println!("info string priority book file exists twice. use : {}", p);
        }
        return p;
    }
    if exists(&s) {
        return s;
    }
    String::new()
}

struct TextRd {
    r: BufReader<File>,
    eof: bool,
}

impl TextRd {
    fn at(f: &File, pos: u64) -> Option<TextRd> {
        let mut f = f.try_clone().ok()?;
        f.seek(SeekFrom::Start(pos)).ok()?;
        Some(TextRd { r: BufReader::with_capacity(1 << 14, f), eof: false })
    }

    fn getline(&mut self) -> Option<Vec<u8>> {
        if self.eof {
            return None;
        }
        let mut raw = Vec::new();
        let mut got_lf = false;
        loop {
            let buf = match self.r.fill_buf() {
                Ok(b) => b,
                Err(_) => break,
            };
            if buf.is_empty() {
                break;
            }
            let stop = buf.iter().position(|&c| c == b'\n' || c == 0x1a);
            match stop {
                Some(i) => {
                    raw.extend_from_slice(&buf[..i]);
                    let lf = buf[i] == b'\n';
                    self.r.consume(i + 1);
                    if lf {
                        got_lf = true;
                    }
                    break;
                }
                None => {
                    let n = buf.len();
                    raw.extend_from_slice(buf);
                    self.r.consume(n);
                }
            }
        }
        if got_lf {
            if raw.last() == Some(&b'\r') {
                raw.pop();
            }
            return Some(raw);
        }
        self.eof = true;
        if raw.is_empty() { None } else { Some(raw) }
    }
}

enum MemBook {
    NoBook,
    Apery,
    Ybb { f: File, count: u64, flags: u64, base: u64 },
    Db { f: File },
}

impl MemBook {
    fn read(filename: &str) -> Option<MemBook> {
        let pure = file_name(filename);
        if pure == "no_book" {
            return Some(MemBook::NoBook);
        }
        if pure == "book.bin" {
            apery_load(filename);
            println!("info string read book done. number of positions = 0");
            return Some(MemBook::Apery);
        }
        let mut actual = filename.to_string();
        if !exists(filename) {
            if let Some(stem) = filename.strip_suffix(".db") {
                let y = format!("{}.ybb", stem);
                if exists(&y) {
                    actual = y;
                }
            }
        }
        if actual != filename {
            println!("info string book file fallback : {} -> {}", filename, actual);
        }
        let cant = || println!("info string Error! : can't read file : {}", actual);
        if file_name(&actual).ends_with(".ybb") {
            let Some(mut f) = open_file(&actual) else {
                cant();
                return None;
            };
            let mut h = [0u8; 32];
            let ok = f.read_exact(&mut h).is_ok() && &h[..16] == b"YANE-BINBOOK-V1\0";
            let count = u64::from_le_bytes(h[16..24].try_into().unwrap());
            let flags = u64::from_le_bytes(h[24..32].try_into().unwrap());
            if !ok || flags & !1 != 0 || count > (u64::MAX - 32) / 44 {
                println!("info string Error! : invalid ybb file : {}", actual);
                return None;
            }
            return Some(MemBook::Ybb { f, count, flags, base: 32 + 44 * count });
        }
        match open_file(&actual) {
            Some(f) => Some(MemBook::Db { f }),
            None => {
                cant();
                None
            }
        }
    }

    fn find(&self, pos: &Position) -> Moves {
        match self {
            MemBook::NoBook => None,
            MemBook::Apery => {
                let g = APERY.lock().unwrap();
                let mut v: Vec<BM> = Vec::new();
                if let Some(es) = g.as_ref().and_then(|m| m.get(&apery_key(pos))) {
                    for &(ftp, cnt, sc) in es {
                        let b = BM { mv: apery_conv(ftp), ponder: 0, value: sc, depth: 256, count: cnt as u64 };
                        match v.iter_mut().find(|x| x.mv == b.mv) {
                            Some(x) => {
                                let c = x.count;
                                *x = b;
                                x.count = x.count.wrapping_add(c);
                            }
                            None => v.push(b),
                        }
                    }
                }
                sort_moves(&mut v);
                Some(v)
            }
            MemBook::Ybb { f, count, flags, base } => {
                let b = Board::of(pos);
                let r = ybb_find(f, *count, *flags, *base, &b.pack());
                if r.is_some() {
                    return r;
                }
                ybb_find(f, *count, *flags, *base, &b.flip().pack()).map(flipped)
            }
            MemBook::Db { f } => {
                let b = Board::of(pos);
                let r = db_find(f, b.sfen().as_bytes());
                if r.is_some() {
                    return r;
                }
                db_find(f, b.flip().sfen().as_bytes()).map(flipped)
            }
        }
    }
}

fn read_at(f: &File, off: u64, buf: &mut [u8]) -> bool {
    let Ok(mut g) = f.try_clone() else { return false };
    off <= i64::MAX as u64 && g.seek(SeekFrom::Start(off)).is_ok() && g.read_exact(buf).is_ok()
}

fn ybb_find(f: &File, count: u64, flags: u64, base: u64, target: &[u8; 32]) -> Moves {
    let (mut l, mut r) = (0u64, count);
    while l < r {
        let mid = l + (r - l) / 2;
        let mut e = [0u8; 44];
        if !read_at(f, 32 + mid * 44, &mut e) {
            return None;
        }
        match target[..].cmp(&e[..32]) {
            std::cmp::Ordering::Less => r = mid,
            std::cmp::Ordering::Greater => l = mid + 1,
            std::cmp::Ordering::Equal => {
                let off = u64::from_le_bytes(e[32..40].try_into().unwrap());
                let n = u16::from_le_bytes([e[42], e[43]]) as usize;
                let rec = if flags & 1 != 0 { 6 } else { 4 };
                let at = base.checked_add(off)?;
                let mut buf = vec![0u8; n * rec];
                if !read_at(f, at, &mut buf) {
                    return None;
                }
                let mut v: Vec<BM> = buf
                    .chunks(rec)
                    .map(|c| BM {
                        mv: u16::from_le_bytes([c[0], c[1]]),
                        ponder: 0,
                        value: i16::from_le_bytes([c[2], c[3]]) as i32,
                        depth: if rec == 6 { u16::from_le_bytes([c[4], c[5]]) as i32 } else { 0 },
                        count: 0,
                    })
                    .collect();
                sort_moves(&mut v);
                return Some(v);
            }
        }
    }
    None
}

fn db_find(f: &File, sfen: &[u8]) -> Moves {
    let sfen = trim_number(sfen);
    let Ok(md) = f.metadata() else { return None };
    let size = md.len() as i64;
    let mut rd: Option<TextRd> = None;
    let next_sfen = |from: i64, last: &mut i64, rd: &mut Option<TextRd>| -> Vec<u8> {
        let from = (from - 2).max(0);
        *rd = TextRd::at(f, from as u64);
        let Some(r) = rd.as_mut() else {
            *last = from + 1;
            return Vec::new();
        };
        let l = r.getline().unwrap_or_default();
        *last = from + l.len() as i64 + 1;
        while let Some(l) = r.getline() {
            *last += l.len() as i64 + 1;
            if l.len() >= 4 && &l[..4] == b"sfen" {
                return trim_number(l.get(5..).unwrap_or(b"")).to_vec();
            }
        }
        Vec::new()
    };
    let (mut s, mut e, mut last) = (0i64, size, 0i64);
    loop {
        let m = (s + e) / 2;
        let s2 = next_sfen(m, &mut last, &mut rd);
        if s2.is_empty() || sfen < &s2[..] {
            e = m;
        } else if sfen > &s2[..] {
            s = last;
        } else {
            break;
        }
        if s + 40 > e {
            if next_sfen(s, &mut last, &mut rd) == sfen {
                break;
            }
            return None;
        }
    }
    let mut v = Vec::new();
    if let Some(r) = rd.as_mut() {
        while !r.eof {
            let line = r.getline().unwrap_or_default();
            if line.first() == Some(&b'#') || line.starts_with(b"//") {
                continue;
            }
            if line.starts_with(b"sfen ") || line.is_empty() {
                break;
            }
            v.push(bm_from_line(&line));
        }
    }
    sort_moves(&mut v);
    Some(v)
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Opts {
    pub own_book: bool,
    pub book_moves: i32,
    pub eval_diff: i32,
    pub black_limit: i32,
    pub white_limit: i32,
    pub depth_limit: i32,
    pub rep_skip: bool,
    pub dv: [i32; 2],
}

impl Opts {
    pub fn from(get: &dyn Fn(&str) -> String) -> Opts {
        let i = |k: &str| atoll(get(k).as_bytes()) as i32;
        Opts {
            own_book: get("USI_OwnBook") == "true",
            book_moves: i("BookMoves"),
            eval_diff: i("BookEvalDiff"),
            black_limit: i("BookEvalBlackLimit"),
            white_limit: i("BookEvalWhiteLimit"),
            depth_limit: i("BookDepthLimit"),
            rep_skip: get("Cyf_BookRepSkip") == "true",
            dv: [i("DrawValueBlack"), i("DrawValueWhite")],
        }
    }
}

struct Sel {
    book_names: Vec<String>,
    chain: Vec<MemBook>,
    pool_names: Vec<String>,
    pool_books: Vec<Option<MemBook>>,
    order: [Vec<i32>; 2],
    book_us: Color,
    book_root_slot: i32,
    book_hit_slot: i32,
    probe_hit_slot: i32,
    pool_from: usize,
    rng: u64,
    out: Vec<String>,
}

static SEL: Mutex<Option<Sel>> = Mutex::new(None);

fn parse_pool_order(s: &str) -> Vec<i32> {
    let mut r: Vec<i32> = Vec::new();
    for tok in s.split([',', ';', ' ', '\t']).filter(|t| !t.is_empty()) {
        let b = tok.as_bytes();
        let v = if tok == "base" {
            -1
        } else if b.len() == 1 && b[0].is_ascii_digit() {
            (b[0] - b'0') as i32
        } else {
            println!("info string Error! book order token ignored : {}", tok);
            continue;
        };
        if !r.contains(&v) {
            r.push(v);
        }
    }
    if !r.is_empty() && !r.contains(&-1) {
        r.push(-1);
    }
    r
}

pub fn read_book(get: &dyn Fn(&str) -> String) {
    let mut g = SEL.lock().unwrap();
    let s = g.get_or_insert_with(|| Sel {
        book_names: Vec::new(),
        chain: Vec::new(),
        pool_names: Vec::new(),
        pool_books: Vec::new(),
        order: [Vec::new(), Vec::new()],
        book_us: BLACK,
        book_root_slot: -2,
        book_hit_slot: -2,
        probe_hit_slot: -2,
        pool_from: 0,
        rng: std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0x9E37_79B9_7F4A_7C15, |d| d.as_nanos() as u64)
            | 1,
        out: Vec::new(),
    });
    let abs_dir = combine(&binary_folder(), &get("BookDir"));
    let base = combine(&abs_dir, &get("BookFile"));
    let mut names = Vec::new();
    for idx in 0.. {
        let p = priority_name(&base, idx);
        if p.is_empty() {
            break;
        }
        names.push(p);
    }
    names.push(base);
    let pool_names: Vec<String> = (0..POOL_NB)
        .map(|i| {
            let f = get(&format!("Book_Pool_{}_BookFile", i));
            if !f.is_empty() && f != "no_book" { combine(&abs_dir, &f) } else { String::new() }
        })
        .collect();
    s.order[BLACK] = parse_pool_order(&get("Book_Sente_Order"));
    s.order[WHITE] = parse_pool_order(&get("Book_Gote_Order"));
    if s.book_names == names && s.pool_names == pool_names {
        return;
    }
    s.chain.clear();
    s.book_names.clear();
    for n in names {
        if let Some(b) = MemBook::read(&n) {
            s.chain.push(b);
            s.book_names.push(n);
        }
    }
    s.pool_books = (0..POOL_NB).map(|_| None).collect();
    s.pool_names = pool_names;
    for i in 0..POOL_NB {
        let n = &s.pool_names[i];
        if n.is_empty() {
            continue;
        }
        match MemBook::read(n) {
            Some(b) => {
                println!("info string book pool {} : {} (0 positions)", i, n);
                s.pool_books[i] = Some(b);
            }
            None => println!("info string Error! book pool {} not read : {}", i, n),
        }
    }
}

fn child_repeats(pos: &mut Position, m: Move) -> bool {
    pos.do_move(m);
    let cur = *pos.state();
    let mut rep = false;
    let mut i = 2;
    while i <= cur.plies_from_null && pos.sp >= i as usize {
        let p = &pos.st[pos.sp - i as usize];
        if p.board_key == cur.board_key && p.hand == cur.hand {
            rep = true;
            break;
        }
        i += 2;
    }
    pos.undo_move(m);
    rep
}

fn pct(x: f64) -> String {
    format!(" ({:.2}%)", x)
}

impl Sel {
    fn rand(&mut self, n: u64) -> u64 {
        self.rng ^= self.rng >> 12;
        self.rng ^= self.rng << 25;
        self.rng ^= self.rng >> 27;
        self.rng.wrapping_mul(2685821657736338717) % n
    }

    fn find_in_chain(&self, pos: &Position) -> Moves {
        self.chain.iter().filter_map(|b| b.find(pos)).find(|v| !v.is_empty())
    }

    fn find_in_books(&mut self, pos: &Position) -> Moves {
        self.book_hit_slot = -2;
        let order = self.order[self.book_us].clone();
        if order.is_empty() {
            let r = self.find_in_chain(pos);
            if r.is_some() {
                self.book_hit_slot = -1;
            }
            return r;
        }
        for &slot in order.iter().skip(self.pool_from) {
            let r = if slot < 0 {
                self.find_in_chain(pos)
            } else {
                match self.pool_books.get(slot as usize) {
                    Some(Some(b)) => b.find(pos).filter(|v| !v.is_empty()),
                    _ => None,
                }
            };
            if r.is_some() {
                self.book_hit_slot = slot;
                return r;
            }
        }
        None
    }

    fn pv_builder(&mut self, pos: &mut Position, m16: u16, mut rest: i32, o: &Opts) -> String {
        let mv = to_move(pos, m16 as u32);
        if !is_legal(pos, mv) {
            return String::new();
        }
        pos.do_move(mv);
        let mut result = usi16(m16 as u32);
        rest -= 1;
        let rep = match pos.is_repetition(MAX_PLY) {
            Rep::None => "",
            Rep::Win => "rep_win",
            Rep::Lose => "rep_lose",
            Rep::Draw => "rep_draw",
            Rep::Superior => "rep_sup",
            Rep::Inferior => "rep_inf",
        };
        if !rep.is_empty() {
            result.push(' ');
            result.push_str(rep);
        } else if let Some((b, p, _)) = self.probe_impl(pos, false, true, o) {
            if rest >= 1 {
                let r2 = self.pv_builder(pos, b, rest, o);
                if r2.is_empty() {
                    if p != 0 {
                        result.push_str("  ");
                        result.push_str(&usi16(p as u32));
                    }
                } else {
                    result.push(' ');
                    result.push_str(&r2);
                }
            }
        }
        pos.undo_move(mv);
        result
    }

    fn probe_impl(&mut self, pos: &mut Position, is_root: bool, force: bool, o: &Opts) -> Option<(u16, u16, i32)> {
        let pf0 = self.pool_from;
        let ph0 = self.probe_hit_slot;
        self.pool_from = 0;
        let r = loop {
            let r = self.probe_slot(pos, is_root, force, o);
            let order = &self.order[self.book_us];
            if r.is_some() || self.probe_hit_slot == -2 || order.is_empty() {
                break r;
            }
            let p = order.iter().skip(self.pool_from).position(|&x| x == self.probe_hit_slot);
            match p.map(|i| i + self.pool_from) {
                Some(i) if i + 1 < order.len() => {
                    self.pool_from = i + 1;
                    self.out.push(format!("info string book pool {} all moves filtered -> next slot", self.probe_hit_slot));
                }
                _ => break r,
            }
        };
        self.pool_from = pf0;
        self.probe_hit_slot = ph0;
        r
    }

    fn probe_slot(&mut self, pos: &mut Position, is_root: bool, force: bool, o: &Opts) -> Option<(u16, u16, i32)> {
        self.probe_hit_slot = -2;
        if !force && self.pool_from == 0 && pos.ply > o.book_moves {
            return None;
        }
        let it = self.find_in_books(pos);
        self.probe_hit_slot = self.book_hit_slot;
        if is_root {
            self.book_root_slot = self.book_hit_slot;
        }
        let mut list = it.filter(|v| !v.is_empty())?;
        let dv = o.dv[pos.side];
        let out = &mut self.out;
        list.retain(|m| {
            let mv = to_move(pos, m.mv as u32);
            let legal = is_legal(pos, mv);
            if !legal {
                out.push(format!("info string Error! : Illegal Move In Book DB : move = {} , sfen = {}", usi16(mv), pos.sfen()));
            }
            if legal && o.rep_skip && m.value > dv && child_repeats(pos, mv) {
                if is_root {
                    out.push(format!("info string book repetition skip {}", usi16(mv)));
                }
                return false;
            }
            legal
        });
        if list.is_empty() {
            return None;
        }
        let total = list.iter().fold(0u64, |a, m| a.wrapping_add(m.count));
        if is_root {
            for (i, m) in list.clone().iter().enumerate() {
                let prob = if total != 0 { pct(100u64.wrapping_mul(m.count) as f64 / total as f64) } else { String::new() };
                let pv = self.pv_builder(pos, m.mv, 8, o);
                self.out.push(format!(
                    "info depth {} multipv {} score cp {} nodes 0 nps 0 hashfull 0 time 0 pv {}{}",
                    m.depth,
                    i + 1,
                    m.value,
                    pv,
                    prob
                ));
            }
        }
        if force {
            let mx = list.iter().map(|m| m.value).max().unwrap();
            list.retain(|m| m.value >= mx);
        } else {
            let mut best = list[0];
            for m in &list {
                if best.value < m.value {
                    best = *m;
                }
            }
            if o.depth_limit != 0 && best.depth < o.depth_limit {
                self.out.push("info string info string BookDepthLimit is lower than the depth of this node.".to_string());
                list.clear();
            } else {
                let (name, l2) = if pos.side == BLACK {
                    ("BookEvalBlackLimit", o.black_limit)
                } else {
                    ("BookEvalWhiteLimit", o.white_limit)
                };
                let limit = best.value.wrapping_sub(o.eval_diff).max(l2);
                let n = list.len();
                list.retain(|m| m.value >= limit);
                if n != list.len() {
                    self.out.push(format!(
                        "info string BookEvalDiff = {} , {} = {} , {} moves to {} moves.",
                        o.eval_diff,
                        name,
                        l2,
                        n,
                        list.len()
                    ));
                }
            }
        }
        if list.is_empty() {
            return None;
        }
        let mut pick = list[self.rand(list.len() as u64) as usize];
        if force {
            let sum = list.iter().fold(0u64, |a, m| a.wrapping_add(m.count));
            let mut acc = 0u64;
            for m in list.clone() {
                let w = if sum == 0 { 1 } else { m.count };
                acc = acc.wrapping_add(w);
                if acc != 0 && self.rand(acc) < w {
                    pick = m;
                }
            }
        }
        let mut ponder = pick.ponder;
        if !is_ok16(ponder as u32) {
            let best = to_move(pos, pick.mv as u32);
            if is_legal(pos, best) {
                pos.do_move(best);
                if let Some(v) = self.find_in_books(pos).filter(|v| !v.is_empty()) {
                    ponder = v[0].mv;
                }
                pos.undo_move(best);
            }
        }
        Some((pick.mv, ponder, pick.value))
    }
}

pub fn probe(pos: &mut Position, o: &Opts) -> (Option<(Move, Move, i32)>, Vec<String>) {
    if !o.own_book {
        return (None, Vec::new());
    }
    let mut g = SEL.lock().unwrap();
    let Some(s) = g.as_mut() else { return (None, Vec::new()) };
    s.out.clear();
    s.book_us = pos.side;
    s.book_root_slot = -2;
    let Some((b16, p16, v)) = s.probe_impl(pos, true, false, o) else { return (None, std::mem::take(&mut s.out)) };
    let bm = to_move(pos, b16 as u32);
    if !s.order[s.book_us].is_empty() {
        let slot = if s.book_root_slot < 0 { "base".to_string() } else { s.book_root_slot.to_string() };
        s.out.push(format!("info string book pool hit {}", slot));
    }
    pos.do_move(bm);
    let pm = to_move(pos, p16 as u32);
    let pm = if is_legal(pos, pm) { pm } else { MOVE_NONE };
    pos.undo_move(bm);
    (Some((bm, pm, v)), std::mem::take(&mut s.out))
}

const FIXED_BOOKS: [&str; 10] = [
    "no_book",
    "standard_book.db",
    "yaneura_book1.db",
    "yaneura_book2.db",
    "yaneura_book3.db",
    "yaneura_book4.db",
    "user_book1.db",
    "user_book2.db",
    "user_book3.db",
    "book.bin",
];

const SPINS: [(&str, i64, i64, i64); 5] = [
    ("BookMoves", 999, 0, 10000),
    ("BookEvalDiff", 0, 0, 99999),
    ("BookEvalBlackLimit", 0, -99999, 99999),
    ("BookEvalWhiteLimit", -140, -99999, 99999),
    ("BookDepthLimit", 0, 0, 99999),
];

fn book_list() -> Vec<String> {
    let mut v: Vec<String> = FIXED_BOOKS.iter().map(|s| s.to_string()).collect();
    let dir = combine(&binary_folder(), "book");
    let mut found = Vec::new();
    if let Ok(rd) = std::fs::read_dir(&dir) {
        for e in rd.flatten() {
            if !std::fs::metadata(e.path()).map_or(false, |m| m.is_file()) {
                continue;
            }
            let n = e.file_name().to_string_lossy().into_owned();
            let bk = n.len() > 3 && (n.ends_with(".db") || n.ends_with(".ybb") || n.ends_with(".bin"));
            if bk && !n.contains(' ') && !v.contains(&n) {
                found.push(n);
            }
        }
    }
    found.sort();
    v.extend(found);
    v
}

pub fn usi_lines() -> Vec<String> {
    let mut r = vec!["option name USI_OwnBook type check default true".to_string()];
    r.push("option name BookMoves type spin default 999 min 0 max 10000".to_string());
    let list = book_list();
    let vars: Vec<String> = list.iter().map(|b| format!(" var {}", b)).collect();
    r.push(format!("option name BookFile type combo default no_book{}", vars.concat()));
    r.push("option name BookDir type string default book".to_string());
    for (n, d, lo, hi) in &SPINS[1..] {
        r.push(format!("option name {} type spin default {} min {} max {}", n, d, lo, hi));
    }
    for i in 0..POOL_NB {
        r.push(format!("option name Book_Pool_{}_BookFile type string default <empty>", i));
    }
    r.push("option name Book_Sente_Order type string default <empty>".to_string());
    r.push("option name Book_Gote_Order type string default <empty>".to_string());
    r
}

pub fn defaults() -> Vec<(String, String)> {
    let mut v: Vec<(String, String)> = vec![
        ("USI_OwnBook".into(), "true".into()),
        ("Cyf_BookRepSkip".into(), "true".into()),
        ("BookFile".into(), "no_book".into()),
        ("BookDir".into(), "book".into()),
        ("Book_Sente_Order".into(), String::new()),
        ("Book_Gote_Order".into(), String::new()),
    ];
    for (n, d, _, _) in SPINS {
        v.push((n.into(), d.to_string()));
    }
    for i in 0..POOL_NB {
        v.push((format!("Book_Pool_{}_BookFile", i), String::new()));
    }
    v
}

pub fn is_book(name: &str) -> bool {
    defaults().iter().any(|(n, _)| n.eq_ignore_ascii_case(name))
}

fn stoll_full(v: &str) -> Option<i64> {
    let b = v.as_bytes();
    let mut i = 0;
    while i < b.len() && matches!(b[i], b' ' | b'\t' | b'\n' | b'\x0b' | b'\x0c' | b'\r') {
        i += 1;
    }
    let t = &v[i..];
    let d = t.strip_prefix(['+', '-']).unwrap_or(t);
    if d.is_empty() || !d.bytes().all(|c| c.is_ascii_digit()) {
        return None;
    }
    t.parse::<i64>().ok()
}

pub fn assign(name: &str, v: &str) -> Option<String> {
    let n = defaults().into_iter().find(|(n, _)| n.eq_ignore_ascii_case(name))?.0;
    if let Some((_, _, lo, hi)) = SPINS.iter().find(|s| s.0 == n) {
        if v.is_empty() {
            return None;
        }
        let Some(x) = stoll_full(v) else {
            println!("info string Error! : spin value is not a number, value = `{}`", v);
            return None;
        };
        return if x < *lo || x > *hi { None } else { Some(v.to_string()) };
    }
    match n.as_str() {
        "USI_OwnBook" | "Cyf_BookRepSkip" => (v == "true" || v == "false").then(|| v.to_string()),
        "BookFile" => (!v.is_empty()).then(|| v.to_string()),
        _ => Some(if v == "<empty>" { String::new() } else { v.to_string() }),
    }
}

pub fn attribution() -> (i32, String) {
    let g = SEL.lock().unwrap();
    let Some(s) = g.as_ref() else { return (-2, "-".to_string()) };
    let sl = s.book_root_slot;
    let f = if sl == -1 {
        "base".to_string()
    } else if sl < 0 || sl as usize >= s.pool_names.len() || s.pool_names[sl as usize].is_empty() {
        "-".to_string()
    } else {
        let p = &s.pool_names[sl as usize];
        p.rsplit(|c| c == '/' || c == '\\').next().unwrap_or(p).to_string()
    };
    (sl, f)
}

pub fn cp_to_value(v: i32) -> i32 {
    if v.abs() < crate::search::VALUE_MATE - crate::search::MAX_PLY { 90 * v / 100 } else { v }
}
