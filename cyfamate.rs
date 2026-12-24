#[cfg(all(feature = "ferret_id", feature = "sirius"))]
compile_error!("ferret and sirius are two releases: build them apart");
#[cfg(all(feature = "ngs", any(feature = "ferret_id", feature = "sirius")))]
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
    std::println!("{}", s.replace("Cyf_", "Sirius_").replace("Pyf_", "Sirius_").replace("Cyfamate", "Sirius").replace("Zyfamate", "Sirius").replace("cyfamate", "Sirius"));
}

#[path = "cyf_types.rs"]
mod types;
#[path = "cyf_bb.rs"]
mod bb;
#[macro_use]
#[path = "cyf_tables.rs"]
mod tables;
#[path = "cyf_values.rs"]
mod values;
#[path = "cyf_position.rs"]
mod position;
#[path = "cyf_movegen.rs"]
mod movegen;
#[path = "cyf_cyflegal.rs"]
mod cyflegal;

#[path = "cyf_nnue.rs"]
mod nnue;
#[path = "cyf_nnue_fast.rs"]
mod nnue_fast;
#[cfg(feature = "dg_tied")]
#[path = "cyf_tied_id.rs"]
mod tied_id;
#[path = "cyf_simd.rs"]
mod simd;
#[path = "cyf_mlh_w.rs"]
mod mlh_w;
#[path = "cyf_ple.rs"]
mod ple;

#[path = "cyf_search.rs"]
mod search;
#[path = "cyf_tt.rs"]
mod tt;
#[path = "cyf_hist.rs"]
mod hist;
#[path = "cyf_movepick.rs"]
mod movepick;
#[cfg(simd_native)]
#[path = "cyf_vsort.rs"]
mod vsort;
#[cfg(any(simd_native, simd_x2))]
#[path = "cyf_vsort32.rs"]
mod vsort32;
#[cfg(not(simd_native))]
#[path = "cyf_vsort_sc.rs"]
mod vsort;
#[path = "cyf_pf.rs"]
mod pf;
#[path = "cyf_mate.rs"]
mod mate;
#[path = "cyf_tm.rs"]
mod tm;
#[path = "cyf_tune.rs"]
mod tune;

#[path = "cyf_usi.rs"]
mod usi;
#[path = "cyf_book.rs"]
mod book;

#[path = "cyf_lp.rs"]
mod lp;
#[path = "cyf_pool.rs"]
mod pool;

#[cfg(feature = "zyf")]
#[path = "cyf_zyf.rs"]
mod zyf;

fn main() {
    usi::run(None)
}
