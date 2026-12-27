#[cfg(all(feature = "ferret", any(feature = "sirius", feature = "w1024", feature = "w1792", feature = "w2048", feature = "w3072")))]
compile_error!("ferret is the 2304 net: build the 2048 net with w2048, the 3072 net with tied or ti13, the 1024 net with sirius");
#[cfg(all(feature = "ngs", any(feature = "ferret", feature = "sirius")))]
compile_error!("ngs nets are a release of their own: build them apart from ferret / sirius");
#[cfg(all(cyf_universal, feature = "tournament"))]
compile_error!("universal builds cannot enable feature tournament; build single-target tour (target-cpu=native + PGO) instead");
#[cfg(all(feature = "sirius", not(feature = "tournament")))]
macro_rules! println {
    ($($t:tt)*) => { crate::sirius_out(&format!($($t)*)) };
}
#[cfg(feature = "tournament")]
macro_rules! println {
    ($f:literal $($t:tt)*) => {{
        if !const { crate::dev_line($f.as_bytes()) } {
            crate::tour_out(&format!($f $($t)*))
        }
    }};
    ($($t:tt)*) => { crate::tour_out(&format!($($t)*)) };
}

pub const fn dev_line(s: &[u8]) -> bool {
    const P: &[u8] = b"info string ";
    const DEV: [&[u8]; 11] = [b"cyf", b"zyf", b"csm ", b"l3pin", b"tmdbg", b"ep ponderhit", b"ana skip", b"sp skip", b"sp pskip", b"wdl link", b"sp drawsign"];
    if s.len() < P.len() {
        return false;
    }
    let mut i = 0;
    while i < P.len() {
        if s[i] != P[i] {
            return false;
        }
        i += 1;
    }
    let mut k = 0;
    while k < DEV.len() {
        let d = DEV[k];
        if s.len() >= P.len() + d.len() {
            let mut j = 0;
            while j < d.len() && s[P.len() + j].to_ascii_lowercase() == d[j] {
                j += 1;
            }
            if j == d.len() {
                return true;
            }
        }
        k += 1;
    }
    false
}

#[cfg(feature = "tournament")]
pub fn tour_out(s: &str) {
    if dev_line(s.as_bytes()) {
        return;
    }
    #[cfg(feature = "sirius")]
    sirius_out(s);
    #[cfg(not(feature = "sirius"))]
    std::println!("{}", s);
}
#[cfg(feature = "sirius")]
pub fn sirius_out(s: &str) {
    let l = s.strip_prefix("info string ").unwrap_or("");
    let dev = |p: &str| l.get(..p.len()).is_some_and(|x| x.eq_ignore_ascii_case(p));
    if ["cyf", "zyf", "csm ", "L3PIN"].into_iter().any(dev) {
        return;
    }
    std::println!("{}", s.replace("Cyf_", "Sirius_").replace("Zyf_", "Sirius_").replace("Pyf_", "Sirius_").replace("Cyfamate", "Sirius").replace("Zyfamate", "Sirius").replace("cyfamate", "Sirius"));
}

#[path = "board/types.rs"]
mod types;
#[path = "board/bb.rs"]
mod bb;
#[macro_use]
#[path = "board/tables.rs"]
mod tables;
#[path = "board/values.rs"]
mod values;
#[path = "board/position.rs"]
mod position;
#[path = "board/movegen.rs"]
mod movegen;
#[path = "board/cyflegal.rs"]
mod cyflegal;

#[path = "eval/nnue.rs"]
mod nnue;
#[path = "eval/nnue_fast.rs"]
mod nnue_fast;
#[cfg(feature = "tied")]
#[path = "eval/tied_id.rs"]
mod tied_id;
#[path = "eval/simd.rs"]
mod simd;
#[path = "eval/mlh_w.rs"]
mod mlh_w;
#[path = "eval/ple.rs"]
mod ple;

#[path = "search/search.rs"]
mod search;
#[path = "search/tt.rs"]
mod tt;
#[path = "search/hist.rs"]
mod hist;
#[path = "search/movepick.rs"]
mod movepick;
#[cfg(simd_native)]
#[path = "search/vsort.rs"]
mod vsort;
#[cfg(any(simd_native, simd_x2))]
#[path = "search/vsort32.rs"]
mod vsort32;
#[cfg(not(simd_native))]
#[path = "search/vsort_sc.rs"]
mod vsort;
#[path = "search/pf.rs"]
mod pf;
#[path = "search/pftune.rs"]
mod pftune;
#[path = "search/mate.rs"]
mod mate;
#[path = "search/tm.rs"]
mod tm;
#[path = "search/tune.rs"]
mod tune;

#[path = "usi/usi.rs"]
mod usi;
#[path = "usi/book.rs"]
mod book;

#[path = "sys/lp.rs"]
mod lp;
#[path = "sys/pool.rs"]
mod pool;

#[cfg(feature = "zyf")]
mod zyf;

fn main() {
    usi::run(None)
}
