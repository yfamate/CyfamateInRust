use crate::bb::Bb;
use crate::position::Position;
use crate::tables::ZONE;
use crate::types::*;
use std::io::Read;

#[cfg(all(feature = "w3072", feature = "w1024"))]
compile_error!("select one NNUE width");
#[cfg(all(any(feature = "w2048", feature = "w1792"), any(feature = "w3072", feature = "w1024")))]
compile_error!("select one NNUE width");
#[cfg(all(feature = "w2048", feature = "w1792"))]
compile_error!("select one NNUE width");
#[cfg(all(feature = "ngsv5b", any(feature = "w1024", feature = "w1792", feature = "w2048", feature = "w3072")))]
compile_error!("select one NNUE width");
pub const HALF: usize = if V5B { 1536 } else if V5A || cfg!(feature = "w1024") { 1024 } else if cfg!(feature = "w3072") { 3072 } else if cfg!(feature = "w2048") { 2048 } else if cfg!(feature = "w1792") { 1792 } else { 2304 };
pub const PAIRS: usize = HALF / 2;
pub const KA_ROWS: usize = 45 * E_KING;
pub const TI_CLS: usize = if cfg!(feature = "ti13") { 13 } else { 9 };
pub const THR_PAIR: usize = if cfg!(feature = "ti13") { 399_568 } else { 216_720 };
pub const THR_ROWS: usize = THR_PAIR + if V5 { V5B_EK } else { 1296 };
pub const NGS: bool = cfg!(feature = "ngs");
pub const V5A: bool = cfg!(feature = "ngsv5a");
pub const V5B: bool = cfg!(feature = "ngsv5b");
pub const V5: bool = V5A || V5B;
pub const V5B_EK: usize = 168 + 84;
#[cfg(all(feature = "ngsv5a", feature = "ngsv5b"))]
compile_error!("select one v5 net (ngsv5a or ngsv5b)");
#[cfg(all(feature = "ngsv5a", feature = "ngsdc"))]
compile_error!("ngsv5a uses DenseConcat 16x64, not ngsdc (32)");
#[cfg(all(feature = "dc16", any(feature = "dc32", feature = "ngsdc")))]
compile_error!("select one DenseConcat width");
#[cfg(all(feature = "ngs", any(feature = "dc16", feature = "dc32")))]
compile_error!("use ngsa/ngsb/ngsv5a/ngsv5b for 1024/1536 DenseConcat");
pub const DC: bool = cfg!(any(feature = "ngsdc", feature = "ngsv5a", feature = "dc16", feature = "dc32"));
pub const L1: usize = if cfg!(any(feature = "ngsdc", feature = "dc32")) { 32 } else { 16 };
pub const H1: usize = 15;
pub const L1P: usize = if L1 == 32 { 64 } else { 32 };
pub const L2: usize = if NGS && !V5 { 32 } else { 64 };
pub const L3IN: usize = if DC { 2 * L1 + 2 * L2 } else { L2 };
pub const FV_SCALE: i32 = 26;
pub const DEFAULT_FV: i32 = if V5 { 28 } else { FV_SCALE };
pub const THREAT_CAP: usize = if NGS { 1000 } else { 128 };
pub const OSK: bool = !NGS;

const ARCH_1024: &str = "ModelType=SFNNWithoutPsqt;Features=HalfKA2_hm(Friend)[73305->1024x2],Threat=218016,ThreatProfile=23,Network=SFNN_HALFKA2_1024_15_64_8GP{LayerStack=8;Bucket=GP(0.620586,0.820163,0.916409,0.961542,0.984851,0.996475,1.116108)}";

pub struct Stack {
    pub b0: [i32; L1],
    pub w0: Vec<i8>,
    pub b1: [i32; L2],
    pub w1: Vec<i8>,
    pub b2: i32,
    pub w2: [i8; L3IN],
}

pub struct Psqt {
    pub rows: Vec<i32>,
    pub ka_compact: bool,
    pub tables: ThreatTables,
}
impl Psqt {
    pub fn term(&self, pos: &Position, hm: bool, bucket: usize) -> i32 {
        let mut ka = Vec::with_capacity(40);
        let mut thr = [Vec::with_capacity(160), Vec::with_capacity(160)];
        threat_rows(&self.tables, pos, hm, &mut thr);
        let mut total = [0i64; 2];
        let ka_base = if self.ka_compact { 2322 } else { KA_ROWS };
        for c in 0..2 {
            halfka_rows(pos, c, &mut ka);
            for &row in &ka {
                let r = if self.ka_compact {
                    let k = row as usize / 2277;
                    let b = row as usize % 2277;
                    if b == 2196 + k { 2277 + k } else { b }
                } else {
                    row as usize
                };
                total[c] += self.rows[r * 8 + bucket] as i64;
            }
            for &row in &thr[c] { total[c] += self.rows[(ka_base + row as usize) * 8 + bucket] as i64; }
        }
        ((total[pos.side] - total[pos.side ^ 1]) / 2) as i32
    }
}

pub struct Net {
    pub psqt: Option<Box<Psqt>>,
    pub ka_compact: bool,
    pub ka_hm: bool,
    pub thr_map: Option<Vec<u32>>,
    pub ft_b: Vec<i16>,
    pub ft_w: Vec<i16>,
    pub thr_w: Vec<i8>,
    pub stacks: Vec<Stack>,
    pub gp: Gp,
    pub threat_hm: bool,
    pub prog: Vec<i32>,
    pub progf: Vec<f32>,
}

struct Rd<'a> {
    b: &'a [u8],
    p: usize,
}
impl<'a> Rd<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8], String> {
        if self.p + n > self.b.len() {
            return Err(format!("short file at {}", self.p));
        }
        let s = &self.b[self.p..self.p + n];
        self.p += n;
        Ok(s)
    }
    fn u32(&mut self) -> Result<u32, String> { Ok(u32::from_le_bytes(self.take(4)?.try_into().unwrap())) }
    fn i32(&mut self) -> Result<i32, String> { Ok(self.u32()? as i32) }
    fn i8s(&mut self, n: usize) -> Result<Vec<i8>, String> { Ok(self.take(n)?.iter().map(|&x| x as i8).collect()) }
    fn leb_i16(&mut self, count: usize) -> Result<Vec<i16>, String> {
        if self.take(17)? != b"COMPRESSED_LEB128" {
            return Err("bad LEB128 magic".into());
        }
        let n = self.u32()? as usize;
        let src = self.take(n)?;
        let mut out = Vec::with_capacity(count);
        let mut i = 0usize;
        while out.len() < count {
            let (mut r, mut shift) = (0u32, 0u32);
            let mut byte;
            loop {
                byte = *src.get(i).ok_or("LEB128 past block")?;
                i += 1;
                r |= ((byte & 0x7f) as u32) << (shift % 32);
                shift += 7;
                if byte & 0x80 == 0 {
                    break;
                }
            }
            if shift < 16 && byte & 0x40 != 0 {
                r |= !0u32 << shift;
            }
            out.push(r as u16 as i16);
        }
        Ok(out)
    }
}

impl Net {
    pub fn load(path: &str) -> Result<Net, String> {
        let mut f = std::fs::File::open(path).map_err(|e| format!("{path}: {e}"))?;
        if NGS {
            let mut buf = Vec::new();
            f.read_to_end(&mut buf).map_err(|e| e.to_string())?;
            return Net::load_ngs(path, &buf);
        }
        let mut ver_b = [0u8; 4];
        f.read_exact(&mut ver_b).map_err(|e| e.to_string())?;
        let ver = u32::from_le_bytes(ver_b);
        #[cfg(feature = "tied")]
        if ver == crate::tied_id::COMPACT_VER || ver == crate::tied_id::COMPACT_V2_VER {
            drop(f);
            return Net::load_compact(path);
        }
        if ver != 0x7af3_2f16 {
            return Err("bad version".into());
        }
        let mut r = std::io::BufReader::with_capacity(4 << 20, f);
        let ru32 = |r: &mut std::io::BufReader<std::fs::File>| -> Result<u32, String> {
            let mut b = [0u8; 4];
            r.read_exact(&mut b).map_err(|e| e.to_string())?;
            Ok(u32::from_le_bytes(b))
        };
        let ri32 = |r: &mut std::io::BufReader<std::fs::File>| -> Result<i32, String> { Ok(ru32(r)? as i32) };
        let rtake = |r: &mut std::io::BufReader<std::fs::File>, n: usize| -> Result<Vec<u8>, String> {
            let mut b = vec![0u8; n];
            r.read_exact(&mut b).map_err(|e| e.to_string())?;
            Ok(b)
        };
        let ri8s = |r: &mut std::io::BufReader<std::fs::File>, n: usize| -> Result<Vec<i8>, String> {
            let mut out = vec![0i8; n];
            let dst = unsafe { std::slice::from_raw_parts_mut(out.as_mut_ptr() as *mut u8, n) };
            for ch in dst.chunks_mut(4 << 20) {
                r.read_exact(ch).map_err(|e| format!("ri8s n={n}: {e}"))?;
            }
            Ok(out)
        };
        let rleb_i16 = |r: &mut std::io::BufReader<std::fs::File>, count: usize| -> Result<Vec<i16>, String> {
            let mut magic = [0u8; 17];
            r.read_exact(&mut magic).map_err(|e| e.to_string())?;
            if &magic != b"COMPRESSED_LEB128" {
                return Err("bad LEB128 magic".into());
            }
            let mut rem = ru32(r)? as usize;
            let mut chunk = vec![0u8; rem.min(64 << 10)];
            let (mut pos, mut len) = (0usize, 0usize);
            let mut out = Vec::with_capacity(count);
            while out.len() < count {
                let (mut v, mut shift) = (0u32, 0u32);
                let mut byte;
                loop {
                    if pos == len {
                        if rem == 0 {
                            return Err("LEB128 past block".into());
                        }
                        let want = rem.min(chunk.len());
                        r.read_exact(&mut chunk[..want]).map_err(|e| e.to_string())?;
                        pos = 0;
                        len = want;
                        rem -= want;
                    }
                    byte = chunk[pos];
                    pos += 1;
                    v |= ((byte & 0x7f) as u32) << (shift % 32);
                    shift += 7;
                    if byte & 0x80 == 0 {
                        break;
                    }
                }
                if shift < 16 && byte & 0x40 != 0 {
                    v |= !0u32 << shift;
                }
                out.push(v as u16 as i16);
            }
            if pos != len || rem != 0 {
                return Err("LEB128 trailing bytes".into());
            }
            Ok(out)
        };
        let _hash = ru32(&mut r)?;
        let alen = ru32(&mut r)? as usize;
        if alen > 65536 {
            return Err(format!("arch length {alen} too large"));
        }
        let mut arch = String::from_utf8_lossy(&rtake(&mut r, alen)?).to_string();
        if !NGS && arch.is_empty() && cfg!(feature = "w1024") {
            arch = ARCH_1024.into();
        }
        if !arch.contains(&format!("[{KA_ROWS}->{HALF}x2]")) || !arch.contains(&format!("Threat={THR_ROWS}")) || !arch.contains(&format!("SFNN_HALFKA2_{HALF}_15_64")) {
            let hint = if cfg!(cyf_universal) {
                " (universal build hint: set CYF_ENGINE=sirius|2048|3072|ngsv5a|ngsv5b, rename exe Sirius_*|*2048*|*3072*|*v5a*|*v5b*, or place eval/nn.bin beside exe)"
            } else {
                " (one build reads one width: features sirius = 1024, w2048, ferret = 2304, tied or ti13 = 3072)"
            };
            return Err(format!("unsupported arch {arch}{hint}"));
        }
        if arch.contains("Head=DenseConcat") != DC {
            return Err(format!("head mismatch in {arch}: build DC={DC}"));
        }
        let bounds = parse_gp_bounds(&arch)?;
        let threat_hm = !arch.contains("ThreatMirror=off");
        if cfg!(feature = "tournament") && !cfg!(feature = "tied") && !threat_hm {
            return Err("tournament build reads ThreatMirror=on nets only".into());
        }
        let _ft_hash = ru32(&mut r)?;
        let ft_b = rleb_i16(&mut r, HALF)?;
        let ft_w = rleb_i16(&mut r, HALF * KA_ROWS)?;
        let profile = ru32(&mut r)?;
        if profile != 23 && profile != 24 {
            return Err(format!("threat profile {profile}"));
        }
        let thr_w = ri8s(&mut r, THR_ROWS * HALF)?;
        let psqt = if arch.contains("PSQT=") {
            if !cfg!(feature = "w3072") || bounds.len() != 7 || !arch.split(',').any(|s| s == "PSQT=8") {
                return Err("unsupported PSQT layout".into());
            }
            let rows = (0..(KA_ROWS + THR_ROWS) * 8).map(|_| ri32(&mut r)).collect::<Result<Vec<_>, _>>()?;
            Some(Box::new(Psqt { rows, ka_compact: false, tables: ThreatTables::new() }))
        } else { None };
        let mut stacks = Vec::new();
        for _ in 0..bounds.len() + 1 {
            let _h = ru32(&mut r)?;
            let mut b0 = [0i32; L1];
            for x in b0.iter_mut() {
                *x = ri32(&mut r)?;
            }
            let w0 = ri8s(&mut r, L1 * HALF)?;
            let mut b1 = [0i32; L2];
            for x in b1.iter_mut() {
                *x = ri32(&mut r)?;
            }
            let w1 = ri8s(&mut r, L2 * L1P)?;
            let b2 = ri32(&mut r)?;
            let n_w2 = if DC { L3IN.div_ceil(32) * 32 } else { L2 };
            let mut w2 = [0i8; L3IN];
            for (x, &y) in w2.iter_mut().zip(&rtake(&mut r, n_w2)?[..L3IN]) {
                *x = y as i8;
            }
            stacks.push(Stack { b0, w0, b1, w1, b2, w2 });
        }
        let mut extra = [0u8; 1];
        if r.read(&mut extra).map_err(|e| e.to_string())? != 0 {
            return Err("trailing bytes".into());
        }
        Ok(Net { psqt, ka_compact: false, ka_hm: true, thr_map: None, ft_b, ft_w, thr_w, stacks, gp: Gp::new(&bounds), threat_hm, prog: Vec::new(), progf: Vec::new() })
    }

    fn load_ngs(path: &str, buf: &[u8]) -> Result<Net, String> {
        let mut r = Rd { b: buf, p: 0 };
        let ver = r.u32()?;
        if ver != 0x7af3_2f21 && ver != 0x7af3_2f20 {
            return Err(format!("not a tatara LayerStack net (version {ver:#x})"));
        }
        let _hash = r.u32()?;
        let alen = r.u32()? as usize;
        let arch = String::from_utf8_lossy(r.take(alen)?).to_string();
        let tok = |k: &str| arch.split(',').find_map(|t| t.strip_prefix(k)).map(str::to_string);
        let want = format!("Features=HalfKaHmMerged(Friend)[{}->{HALF}x2]", if V5 { 319_224 } else { 73_305 });
        if !arch.starts_with(&want) {
            return Err(format!("ngs build reads {want} nets only: {arch}"));
        }
        if tok("Threat=").as_deref() != Some("216720") || tok("ThreatProfile=").is_some() || tok("ThreatWidth=").is_some() {
            return Err(format!("ngs build reads FullThreat (Threat=216720, profile 0, full width) only: {arch}"));
        }
        if tok("PSQT=").is_some() || tok("EffectBucket=").is_some() || arch.contains("Factorizer") {
            return Err(format!("PSQT / EffectBucket / factorized nets are not supported: {arch}"));
        }
        if tok("qa=").is_some_and(|q| q != "127") {
            return Err(format!("ngs build reads QA 127 nets only: {arch}"));
        }
        let form = (tok("ls_bucket="), tok("ek_state="), tok("gold="));
        let form = (form.0.as_deref(), form.1.as_deref(), form.2.as_deref());
        if V5B && form != (Some("progress8_ek3"), Some("v2"), Some("split"))
            || V5A && !matches!(form, (None, None, None) | (Some("progress8_ek3"), Some("v2"), Some("split")))
            || !V5 && (form.1.is_some() || form.2.is_some())
        {
            return Err(format!("this build does not read these buckets / entering-king rows / gold planes: {arch}"));
        }
        let dc = tok("Head=").as_deref() == Some("DenseConcat");
        if dc != DC || tok("Head=").is_some_and(|h| h != "DenseConcat") {
            return Err(format!("this build reads {} nets: {arch}", if DC { "Head=DenseConcat" } else { "SplitSkip" }));
        }
        if !arch.contains(&format!("AffineTransform[{L1}<-{}]", 2 * HALF)) || !arch.contains(&format!("AffineTransform[{L2}<-")) {
            return Err(format!("this build reads fc_0 {L1} / fc_1 {L2} nets: {arch}"));
        }
        let fv: i32 = tok("fv_scale=").map(|v| v.parse().map_err(|_| format!("fv_scale {v}"))).transpose()?.unwrap_or(16);
        if fv <= 0 {
            return Err(format!("fv_scale {fv}"));
        }
        if cfg!(feature = "tournament") && V5 && fv != DEFAULT_FV {
            return Err(format!("tournament v5 build expects fv_scale={DEFAULT_FV}, got {fv}"));
        }
        let nb = if ver == 0x7af3_2f20 { 9 } else { r.u32()? as usize };
        if !(1..=32).contains(&nb) || V5 && nb != 11 {
            return Err(format!("num_buckets {nb}"));
        }
        let _ft_hash = r.u32()?;
        let ft_b = r.leb_i16(HALF)?;
        let mut ft_w = r.leb_i16(HALF * (KA_ROWS + if V5 { 39 } else { 0 }))?;
        let ek = ft_w.split_off(HALF * KA_ROWS);
        let mut thr_w = vec![0i8; THR_ROWS * HALF];
        for (d, &s) in thr_w[..THR_PAIR * HALF].iter_mut().zip(r.take(THR_PAIR * HALF)?) {
            *d = s as i8;
        }
        if V5 {
            let (_, d) = thr_w.split_at_mut(THR_PAIR * HALF);
            for (i, d) in d.chunks_exact_mut(HALF).enumerate() {
                let rows: [Option<usize>; 3] = if i < 168 {
                    [Some(i / 24), Some(14 + i / 2 % 12), (i & 1 != 0).then_some(38)]
                } else {
                    [Some(7 + (i - 168) / 12), Some(26 + (i - 168) % 12), None]
                };
                for (c, x) in d.iter_mut().enumerate() {
                    let v: i32 = rows.iter().flatten().map(|&r| ek[r * HALF + c] as i32).sum();
                    *x = i8::try_from(v).map_err(|_| format!("entering-king row sum {v} does not fit i8"))?;
                }
            }
        }
        let p32 = |n: usize| n.div_ceil(32) * 32;
        let mut stacks = Vec::new();
        for _ in 0..nb {
            let _h = r.u32()?;
            let mut b0 = [0i32; L1];
            for x in b0.iter_mut() {
                *x = r.i32()?;
            }
            let w0 = r.i8s(L1 * HALF)?;
            let mut b1 = [0i32; L2];
            for x in b1.iter_mut() {
                *x = r.i32()?;
            }
            let w1 = r.i8s(L2 * L1P)?;
            let b2 = r.i32()?;
            let mut w2 = [0i8; L3IN];
            for (x, &y) in w2.iter_mut().zip(r.take(p32(L3IN))?) {
                *x = y as i8;
            }
            stacks.push(Stack { b0, w0, b1, w1, b2, w2 });
        }
        if r.p != buf.len() {
            return Err(format!("{} trailing bytes", buf.len() - r.p));
        }
        let pp = std::path::Path::new(path).with_file_name("progress.bin");
        let pb = std::fs::read(&pp).map_err(|e| format!("{}: {e} (the ngs net needs its progress.bin beside it)", pp.display()))?;
        let prog = progress_q16(&pb)?;
        let progf: Vec<f32> = if V5 { pb.chunks_exact(8).map(|c| f64::from_le_bytes(c.try_into().unwrap()) as f32).collect() } else { Vec::new() };
        if progf.iter().any(|v| v.abs() > 1.0) {
            return Err("progress.bin: coefficient past 1".into());
        }
        let mut gp = Gp::new(&parse_gp_bounds(ARCH_1024)?);
        gp.set_fv(fv);
        Ok(Net { psqt: None, ka_compact: false, ka_hm: true, thr_map: None, ft_b, ft_w, thr_w, stacks, gp, threat_hm: true, prog, progf })
    }

    #[cfg(feature = "tied")]
    pub fn load_compact(path: &str) -> Result<Net, String> {
        use crate::tied_id::*;
        use std::io::{BufReader, Read};
        let mut f = BufReader::with_capacity(4 << 20, std::fs::File::open(path).map_err(|e| format!("{path}: {e}"))?);
        let ru32 = |r: &mut BufReader<std::fs::File>| -> Result<u32, String> {
            let mut b = [0u8; 4];
            r.read_exact(&mut b).map_err(|e| e.to_string())?;
            Ok(u32::from_le_bytes(b))
        };
        let ver = ru32(&mut f)?;
        if ver != COMPACT_VER && ver != COMPACT_V2_VER {
            return Err(format!("bad compact version {ver:#x}"));
        }
        let flags = ru32(&mut f)?;
        let half = ru32(&mut f)? as usize;
        let ka_rows = ru32(&mut f)? as usize;
        let thr_total = ru32(&mut f)? as usize;
        let thr_stored = ru32(&mut f)? as usize;
        if ver == COMPACT_V2_VER {
            let thr_classes = ru32(&mut f)? as usize;
            let ti_layout = ru32(&mut f)?;
            let m8_deltas = ru32(&mut f)?;
            let exp_cls = TI_CLS;
            let exp_layout = if cfg!(feature = "ti13") { 1u32 } else { 0u32 };
            if thr_classes != exp_cls || ti_layout != exp_layout || m8_deltas != 0 {
                return Err(format!("CYFDG2 layout mismatch cls={thr_classes}/{exp_cls} layout={ti_layout}/{exp_layout} deltas={m8_deltas}/0"));
            }
            if (flags & FLAG_W9_I4_DELTA_I8) != 0 {
                return Err("CYFDG2 FLAG_W9_I4_DELTA_I8 unsupported in flat i8 loader".into());
            }
        }
        if half != HALF || ka_rows != COMPACT || thr_total != THR_ROWS {
            return Err(format!("compact shape mismatch half={half} ka={ka_rows} thr={thr_total}"));
        }
        let alen = ru32(&mut f)? as usize;
        if alen > 65536 {
            return Err(format!("compact arch length {alen} too large"));
        }
        let mut arch_b = vec![0u8; alen];
        f.read_exact(&mut arch_b).map_err(|e| e.to_string())?;
        let arch = String::from_utf8_lossy(&arch_b).to_string();
        if (flags & FLAG_KING_LANES) != 0 {
            return Err("CYFDG2 FLAG_KING_LANES unsupported in flat loader".into());
        }
        let file_dc = (flags & FLAG_HEAD_DC) != 0 || arch.contains("Head=DenseConcat");
        if file_dc != DC {
            return Err(format!("CYFDG head mismatch: file_dc={file_dc} build_dc={DC}"));
        }
        let file_l1 = if (flags & FLAG_L1_32) != 0 || arch.contains(&format!("SFNN_{HALF}_32_")) { 32 } else { 16 };
        if file_l1 != L1 {
            return Err(format!("CYFDG L1 mismatch: file_l1={file_l1} build_l1={L1}"));
        }
        let bounds = parse_gp_bounds(&arch)?;
        let threat_hm = (flags & FLAG_THREAT_HM) != 0;
        let ka_hm = (flags & FLAG_KA_HM) != 0;
        let mut read_i16_vec = |n: usize| -> Result<Vec<i16>, String> {
            let mut raw = vec![0u8; n * 2];
            f.read_exact(&mut raw).map_err(|e| e.to_string())?;
            Ok(raw.chunks_exact(2).map(|c| i16::from_le_bytes([c[0], c[1]])).collect())
        };
        let ft_b = read_i16_vec(HALF)?;
        let ft_w = read_i16_vec(COMPACT * HALF)?;
        let thr_map = if (flags & FLAG_THR_COMPACT) != 0 {
            let mut raw = vec![0u8; THR_ROWS * 4];
            f.read_exact(&mut raw).map_err(|e| e.to_string())?;
            Some(raw.chunks_exact(4).map(|c| u32::from_le_bytes([c[0], c[1], c[2], c[3]])).collect())
        } else {
            None
        };
        let mut thr_raw = vec![0u8; thr_stored * HALF];
        f.read_exact(&mut thr_raw).map_err(|e| e.to_string())?;
        let thr_w: Vec<i8> = thr_raw.into_iter().map(|x| x as i8).collect();
        let psqt = if (flags & FLAG_HAS_PSQT) != 0 {
            let pc = (flags & FLAG_PSQT_COMPACT) != 0;
            let prows = (if pc { COMPACT } else { KA_ROWS }) + THR_ROWS;
            let mut raw = vec![0u8; prows * 8 * 4];
            f.read_exact(&mut raw).map_err(|e| e.to_string())?;
            let rows = raw.chunks_exact(4).map(|c| i32::from_le_bytes([c[0], c[1], c[2], c[3]])).collect();
            Some(Box::new(Psqt { rows, ka_compact: pc, tables: ThreatTables::new() }))
        } else {
            None
        };
        let mut stacks = Vec::new();
        for _ in 0..bounds.len() + 1 {
            let read_i32s = |r: &mut BufReader<std::fs::File>, n: usize| -> Result<Vec<i32>, String> {
                let mut raw = vec![0u8; n * 4];
                r.read_exact(&mut raw).map_err(|e| e.to_string())?;
                Ok(raw.chunks_exact(4).map(|c| i32::from_le_bytes([c[0], c[1], c[2], c[3]])).collect())
            };
            let b0v = read_i32s(&mut f, L1)?;
            let mut b0 = [0i32; L1];
            b0.copy_from_slice(&b0v);
            let mut w0b = vec![0u8; L1 * HALF];
            f.read_exact(&mut w0b).map_err(|e| e.to_string())?;
            let w0: Vec<i8> = w0b.into_iter().map(|x| x as i8).collect();
            let b1v = read_i32s(&mut f, L2)?;
            let mut b1 = [0i32; L2];
            b1.copy_from_slice(&b1v);
            let mut w1b = vec![0u8; L2 * L1P];
            f.read_exact(&mut w1b).map_err(|e| e.to_string())?;
            let w1: Vec<i8> = w1b.into_iter().map(|x| x as i8).collect();
            let b2 = read_i32s(&mut f, 1)?[0];
            let n_w2 = if DC { L3IN.div_ceil(32) * 32 } else { L2 };
            let mut w2b = vec![0u8; n_w2];
            f.read_exact(&mut w2b).map_err(|e| e.to_string())?;
            let mut w2 = [0i8; L3IN];
            for (x, &y) in w2.iter_mut().zip(w2b[..L3IN].iter()) {
                *x = y as i8;
            }
            stacks.push(Stack { b0, w0, b1, w1, b2, w2 });
        }
        Ok(Net { psqt, ka_compact: true, ka_hm, thr_map, ft_b, ft_w, thr_w, stacks, gp: Gp::new(&bounds), threat_hm, prog: Vec::new(), progf: Vec::new() })
    }

}

pub const PROG_ROW: usize = 1548;
pub const PROG_W: usize = 81 * PROG_ROW;
const PROG_ONE: f64 = if V5 { 268435456.0 } else { 65536.0 };

pub fn progress_q16(b: &[u8]) -> Result<Vec<i32>, String> {
    if b.len() != PROG_W * 8 {
        return Err(format!("progress.bin is {} bytes, want {}", b.len(), PROG_W * 8));
    }
    b.chunks_exact(8)
        .map(|c| {
            let v = f64::from_le_bytes(c.try_into().unwrap());
            if v.is_finite() { Ok(((if V5 { v as f32 as f64 } else { v }) * PROG_ONE).round() as i32) } else { Err("progress.bin: non-finite coefficient".to_string()) }
        })
        .collect()
}

pub fn progress_sum(w: &[i32], pos: &Position) -> i64 {
    let mut s = 0i64;
    for c in [BLACK, WHITE] {
        let k = pos.king[c];
        if k >= 81 {
            continue;
        }
        let ks = if c == WHITE { 80 - k } else { k };
        let row = &w[ks * PROG_ROW..(ks + 1) * PROG_ROW];
        for sq in 0..81 {
            let pc = pos.board[sq];
            if pc != NO_PIECE && type_of(pc) != KING {
                s += row[prog_board(pc, sq, c)] as i64;
            }
        }
        for hc in [BLACK, WHITE] {
            let h = pos.hand[hc];
            for pt in [PAWN, LANCE, KNIGHT, SILVER, GOLD, BISHOP, ROOK] {
                let b = if hc == c { HAND_F[pt as usize] } else { HAND_E[pt as usize] };
                for i in 0..hand_count(h, pt) as usize {
                    s += row[b + i] as i64;
                }
            }
        }
    }
    s
}

pub fn progress_sum_fast(w: &[i32], pos: &Position) -> i64 {
    if pos.king[0] >= 81 || pos.king[1] >= 81 {
        return progress_sum(w, pos);
    }
    static AT: [[u16; 2]; 32] = {
        let mut t = [[90u16; 2]; 32];
        let mut pc = 0;
        while pc < 32 {
            if pc & 15 < 15 {
                let p = 90 + PLANE[pc & 15] as u16 * 162;
                t[pc] = [p + (pc as u16 >> 4) * 81, p + (1 - (pc as u16 >> 4)) * 81];
            }
            pc += 1;
        }
        t
    };
    let (rb, rw) = (&w[pos.king[0] * PROG_ROW..][..PROG_ROW], &w[(80 - pos.king[1]) * PROG_ROW..][..PROG_ROW]);
    let mut s = 0i64;
    for sq in pos.by_color[0].or(pos.by_color[1]).andnot(Bb::sq(pos.king[0]).or(Bb::sq(pos.king[1]))) {
        let a = AT[(pos.board[sq] & 31) as usize];
        s += rb[a[0] as usize + sq] as i64 + rw[a[1] as usize + 80 - sq] as i64;
    }
    for pt in [PAWN, LANCE, KNIGHT, SILVER, GOLD, BISHOP, ROOK] {
        let (f, e) = (HAND_F[pt as usize], HAND_E[pt as usize]);
        for i in 0..hand_count(pos.hand[0], pt) as usize {
            s += rb[f + i] as i64 + rw[e + i] as i64;
        }
        for i in 0..hand_count(pos.hand[1], pt) as usize {
            s += rb[e + i] as i64 + rw[f + i] as i64;
        }
    }
    debug_assert_eq!(s, progress_sum(w, pos));
    s
}

#[inline(always)]
pub fn v5b_bucket(pf: &[f32], pos: &Position, sum: impl FnOnce() -> i64) -> usize {
    let e = [BLACK, WHITE].map(|c| pos.king[c] < 81 && ZONE[c].test(pos.king[c]));
    if e[0] || e[1] {
        return 7 + e[pos.side ^ 1] as usize + 2 * e[pos.side] as usize;
    }
    const T: [i64; 7] = [-522351278, -294906491, -137123709, 0, 137123709, 294906491, 522351278];
    let s = sum();
    let (mut b, mut near) = (0, false);
    for t in T {
        b += (s >= t) as usize;
        near |= (s - t).abs() <= 1 << 19;
    }
    if near { v5b_progress_exact(pf, pos) } else { b }
}

#[cold]
fn v5b_progress_exact(pf: &[f32], pos: &Position) -> usize {
    if pos.king[0] >= 81 || pos.king[1] >= 81 {
        return 4;
    }
    let row = [&pf[pos.king[0] * PROG_ROW..][..PROG_ROW], &pf[(80 - pos.king[1]) * PROG_ROW..][..PROG_ROW]];
    let mut s = 0f32;
    for pt in [PAWN, LANCE, KNIGHT, SILVER, GOLD, BISHOP, ROOK, PRO_PAWN, PRO_LANCE, PRO_KNIGHT, PRO_SILVER, HORSE, DRAGON] {
        for c in [BLACK, WHITE] {
            for sq in 0..81 {
                let pc = pos.board[sq];
                if pc != NO_PIECE && type_of(pc) == pt && color_of(pc) == c {
                    s += row[0][prog_board(pc, sq, BLACK)];
                    s += row[1][prog_board(pc, sq, WHITE)];
                }
            }
        }
    }
    for c in [BLACK, WHITE] {
        for pt in [PAWN, LANCE, KNIGHT, SILVER, GOLD, BISHOP, ROOK] {
            for i in 0..hand_count(pos.hand[c], pt) as usize {
                s += row[0][if c == BLACK { HAND_F } else { HAND_E }[pt as usize] + i];
                s += row[1][if c == WHITE { HAND_F } else { HAND_E }[pt as usize] + i];
            }
        }
    }
    ((1.0f32 / (1.0 + (-s).exp()) * 8.0) as usize).min(7)
}

pub fn progress_bucket(sum: i64, n: usize) -> usize {
    (1..n).take_while(|&i| ((i as f64 / (n - i) as f64).ln() * 65536.0).round() as i64 <= sum).count()
}

fn parse_gp_bounds(arch: &str) -> Result<Vec<f64>, String> {
    let i = arch.find("Bucket=GP(").ok_or("no GP bucket")? + 10;
    let j = i + arch[i..].find(')').ok_or("GP list")?;
    arch[i..j].split(',').map(|s| s.trim().parse::<f64>().map_err(|e| e.to_string())).collect()
}

pub(crate) const F_KING: usize = if cfg!(feature = "w3072") || V5 { 2196 } else { 1548 };
pub(crate) const E_KING: usize = F_KING + 81;
pub(crate) const HAND_F: [usize; 8] = [0, 1, 39, 49, 59, 79, 85, 69];
pub(crate) const HAND_E: [usize; 8] = [0, 20, 44, 54, 64, 82, 88, 74];
const PLANE: [u8; 15] = [0, 0, 1, 2, 3, 5, 7, 4, 9, 4, 4, 4, 4, 6, 8];

#[inline]
pub(crate) const fn mir(sq: usize) -> usize { (8 - sq / 9) * 9 + sq % 9 }

#[inline]
pub(crate) fn prog_board(pc: Piece, sq: usize, persp: Color) -> usize {
    let s = if persp == WHITE { 80 - sq } else { sq };
    let pt = type_of(pc) as usize;
    debug_assert!(pt < PLANE.len() && s < 81);
    unsafe { std::hint::assert_unchecked(s < 81); }
    90 + unsafe { *PLANE.get_unchecked(pt) } as usize * 162 + (color_of(pc) != persp) as usize * 81 + s
}

#[inline]
pub fn bona_board(pc: Piece, sq: usize, persp: Color) -> usize {
    let s = if persp == WHITE { 80 - sq } else { sq };
    let enemy = (color_of(pc) != persp) as usize;
    let pt = type_of(pc) as usize;
    debug_assert!(pt < PLANE.len() && s < 81);
    unsafe { std::hint::assert_unchecked(s < 81); }
    if (cfg!(feature = "w3072") || V5) && (9..=12).contains(&pt) {
        return 1548 + (pt - 9) * 162 + enemy * 81 + s;
    }
    let pl = unsafe { *PLANE.get_unchecked(pt) } as usize;
    if pl == 9 { F_KING + enemy * 81 + s } else { 90 + pl * 162 + enemy * 81 + s }
}

pub(crate) static MIRRORED: [u16; E_KING + 81] = side_rows(true);
pub(crate) static PLAIN: [u16; E_KING + 81] = side_rows(false);
const fn side_rows(m: bool) -> [u16; E_KING + 81] {
    let mut t = [0u16; E_KING + 81];
    let mut p = 0;
    while p < E_KING + 81 {
        let mut q = p;
        if m && p >= 90 {
            q = 90 + (p - 90) / 81 * 81 + mir((p - 90) % 81);
        }
        t[p] = if q >= E_KING { q - 81 } else { q } as u16;
        p += 1;
    }
    t
}

pub fn halfka_rows(pos: &Position, c: Color, out: &mut Vec<u32>) {
    out.clear();
    let kb = pos.pieces(c, KING as usize);
    if kb.is_empty() {
        return;
    }
    let k = kb.lsb();
    let mut ksq = if c == WHITE { 80 - k } else { k };
    let m = ksq >= 45;
    if m {
        ksq = mir(ksq);
    }
    let base = E_KING * ksq;
    let off = |b: usize| -> usize {
        if m { MIRRORED[b] as usize } else if b >= E_KING { b - 81 } else { b }
    };
    let mut n = 0;
    for sq in 0..81 {
        let pc = pos.board[sq];
        if pc != NO_PIECE {
            out.push((base + off(bona_board(pc, sq, c))) as u32);
            n += 1;
        }
    }
    for hc in [BLACK, WHITE] {
        let h = pos.hand[hc];
        for pt in [PAWN, LANCE, KNIGHT, SILVER, GOLD, BISHOP, ROOK] {
            let b = if hc == c { HAND_F[pt as usize] } else { HAND_E[pt as usize] };
            for i in 0..hand_count(h, pt) as usize {
                out.push((base + off(b + i)) as u32);
                n += 1;
            }
        }
    }
    while n < 40 {
        out.push(base as u32);
        n += 1;
    }
}

#[cfg(feature = "ti13")]
pub const K_ATT: [usize; 13] = [72, 324, 112, 328, 416, 816, 1296, 1104, 1552, 416, 416, 416, 416];
#[cfg(not(feature = "ti13"))]
pub const K_ATT: [usize; 9] = [72, 324, 112, 328, 416, 816, 1296, 1104, 1552];
#[cfg(feature = "ti13")]
pub(crate) const TCLS: [i8; 15] = [-1, 0, 1, 2, 3, 5, 6, 4, -1, 9, 10, 11, 12, 7, 8];
#[cfg(not(feature = "ti13"))]
pub(crate) const TCLS: [i8; 15] = [-1, 0, 1, 2, 3, 5, 6, 4, -1, 4, 4, 4, 4, 7, 8];
#[inline(always)]
pub(crate) const fn threat_mov_cls(cls: usize) -> usize {
    if cls >= 9 { 4 } else { cls }
}

pub struct ThreatTables {
    pub base: [[[[u32; TI_CLS]; 2]; TI_CLS]; 2],
    pub from_off: [[u32; 81]; 18],
    pub order: Vec<[[u8; 81]; 81]>,
}

pub fn empty_board_targets(cls: usize, white: bool, from: usize) -> Vec<usize> {
    let cls = threat_mov_cls(cls);
    let (file, rank) = ((from / 9) as i32, (from % 9) as i32);
    let fwd = if white { 1 } else { -1 };
    let mut out = Vec::new();
    let step = |df: i32, dr: i32, ray: bool, out: &mut Vec<usize>| {
        let (mut f, mut r) = (file + df, rank + dr);
        while (0..9).contains(&f) && (0..9).contains(&r) {
            out.push((f * 9 + r) as usize);
            if !ray {
                break;
            }
            f += df;
            r += dr;
        }
    };
    let d: &[(i32, i32, bool)] = match cls {
        0 => &[(0, 1, false)],
        1 => &[(0, 1, true)],
        2 => &[(-1, 2, false), (1, 2, false)],
        3 => &[(-1, 1, false), (0, 1, false), (1, 1, false), (-1, -1, false), (1, -1, false)],
        4 => &[(-1, 1, false), (0, 1, false), (1, 1, false), (-1, 0, false), (1, 0, false), (0, -1, false)],
        5 => &[(-1, -1, true), (-1, 1, true), (1, -1, true), (1, 1, true)],
        6 => &[(-1, 0, true), (1, 0, true), (0, -1, true), (0, 1, true)],
        7 => &[(-1, -1, true), (-1, 1, true), (1, -1, true), (1, 1, true), (-1, 0, false), (1, 0, false), (0, -1, false), (0, 1, false)],
        _ => &[(-1, 0, true), (1, 0, true), (0, -1, true), (0, 1, true), (-1, -1, false), (-1, 1, false), (1, -1, false), (1, 1, false)],
    };
    for &(df, dr, ray) in d {
        let dr = if cls <= 4 { dr * fwd } else { dr };
        step(df, dr, ray, &mut out);
    }
    out.sort_unstable();
    out
}

impl ThreatTables {
    pub fn new() -> ThreatTables {
        let mut t = ThreatTables { base: [[[[0; TI_CLS]; 2]; TI_CLS]; 2], from_off: [[0; 81]; 18], order: vec![[[0xff; 81]; 81]; 18] };
        for pat in 0..18 {
            let (cls, white) = (pat % 9, pat >= 9);
            let mut cum = 0u32;
            for from in 0..81 {
                t.from_off[pat][from] = cum;
                let tg = empty_board_targets(cls, white, from);
                for (k, &to) in tg.iter().enumerate() {
                    t.order[pat][from][to] = k as u8;
                }
                cum += tg.len() as u32;
            }
        }
        let mut cum = 0u32;
        for a_s in 0..2 {
            for ac in 0..TI_CLS {
                for ds in 0..2 {
                    for dc in 0..TI_CLS {
                        t.base[a_s][ac][ds][dc] = cum;
                        cum += K_ATT[ac] as u32;
                    }
                }
            }
        }
        assert_eq!(cum as usize, THR_PAIR);
        t
    }

    #[inline]
    pub fn row(&self, c: Color, m: bool, from: usize, to: usize, ac: usize, tc: usize, aw: usize, tw: usize) -> Option<u32> {
        let a_s = (aw != c) as usize;
        let ds = (tw != c) as usize;
        if OSK && a_s == 1 && ds == 1 {
            return None;
        }
        let (f, t) = if m { (mir(from), mir(to)) } else { (from, to) };
        let (f, t) = if c == WHITE { (80 - f, 80 - t) } else { (f, t) };
        let pat = a_s * 9 + threat_mov_cls(ac);
        let o = self.order[pat][f][t];
        debug_assert!(o != 0xff);
        Some(self.base[a_s][ac][ds][tc] + self.from_off[pat][f] + o as u32)
    }
}

#[inline]
pub fn hm_flag(ksq: usize, c: Color) -> bool {
    let f = ksq / 9;
    if c == WHITE { f <= 3 } else { f >= 5 }
}

pub fn ek_points(pos: &Position, c: Color) -> i32 {
    let camp = ZONE[c];
    let own = pos.by_color[c].andnot(pos.by_type[KING as usize]) & camp;
    let big = (pos.by_type[BH] | pos.by_type[RD]) & pos.by_color[c] & camp;
    let h = pos.hand[c];
    (own.count() + 4 * big.count() + hand_points(h)) as i32
}

#[inline]
pub fn ek_row(c: Color, col: Color, p: i32, k: usize, m: bool) -> u32 {
    let mut s = if c == WHITE { 80 - k as i32 } else { k as i32 };
    if m {
        s = if (0..81).contains(&s) { mir(s as usize) as i32 } else { 0 };
    }
    (THR_PAIR as i32 + ((((col != c) as i32) * 8 + (p / 4).min(7)) * 81) + s) as u32
}

#[inline]
pub fn v5b_ek(pos: &Position) -> [[u32; 2]; 2] {
    const CAMP: [u8; 41] = {
        let mut t = [6u8; 41];
        let mut k = 0;
        while k < 10 {
            t[k] = [0, 0, 0, 1, 1, 2, 2, 3, 4, 5][k];
            k += 1;
        }
        t
    };
    let mut camp = [0u32; 2];
    let mut marg = [0u32; 2];
    let mut bonus = [0u32; 2];
    for c in 0..2 {
        let own = pos.by_color[c].andnot(pos.by_type[KING as usize]);
        camp[c] = CAMP[(own & ZONE[c]).count() as usize] as u32;
        marg[c] = match ek_points(pos, c) - (28 - c as i32) {
            i32::MIN..=-10 => 0,
            -9..=-6 => 1,
            m @ -5..=2 => (m + 7) as u32,
            3..=5 => 10,
            _ => 11,
        };
        if pos.king[c] < 81 && ZONE[c].test(pos.king[c]) {
            let big = (pos.by_type[BH] | pos.by_type[RD]) & pos.by_color[c];
            bonus[c] = ((own.count() + 4 * big.count() + hand_points(pos.hand[c])) as i32 >= 28 - c as i32) as u32;
        }
    }
    [0, 1].map(|c| [THR_PAIR as u32 + camp[c] * 24 + marg[c] * 2 + bonus[c], THR_PAIR as u32 + 168 + camp[c ^ 1] * 12 + marg[c ^ 1]])
}

pub fn threat_rows(t: &ThreatTables, pos: &Position, hm: bool, out: &mut [Vec<u32>; 2]) {
    out[0].clear();
    out[1].clear();
    let k = pos.king;
    let mf = [hm && hm_flag(k[0], BLACK), hm && hm_flag(k[1], WHITE)];
    let share = mf[0] == mf[1];
    let occ = pos.occ();
    let tg = occ.andnot(pos.by_type[KING as usize]);
    for from in tg {
        let pc = pos.board[from];
        let aw = color_of(pc);
        let ac = TCLS[type_of(pc) as usize] as usize;
        let att = crate::tables::attacks(type_of(pc), aw, from, occ) & tg;
        for to in att {
            let tp = pos.board[to];
            let (tw, tc) = (color_of(tp), TCLS[type_of(tp) as usize] as usize);
            if share {
                if out[0].len() < THREAT_CAP && out[1].len() < THREAT_CAP {
                    for c in 0..2 {
                        if let Some(r) = t.row(c, mf[c], from, to, ac, tc, aw, tw) {
                            out[c].push(r);
                        }
                    }
                }
            } else {
                for c in 0..2 {
                    if out[c].len() < THREAT_CAP {
                        if let Some(r) = t.row(c, mf[c], from, to, ac, tc, aw, tw) {
                            out[c].push(r);
                        }
                    }
                }
            }
        }
    }
    if V5 {
        for (o, e) in out.iter_mut().zip(v5b_ek(pos)) {
            o.extend(e);
        }
        return;
    }
    let p = [ek_points(pos, BLACK), ek_points(pos, WHITE)];
    for c in 0..2 {
        out[c].push(ek_row(c, c, p[c], k[c], mf[c]));
        out[c].push(ek_row(c, 1 - c, p[1 - c], k[1 - c], mf[c]));
    }
}

const GP_HAND: [i32; 7] = [2759090, 7656785, 5700977, 8609847, 10791395, 12620730, 21694945];
const GP_HAND_PT: [u8; 7] = [PAWN, LANCE, KNIGHT, SILVER, GOLD, BISHOP, ROOK];
const GP_CAMP: [i32; 13] = [6237398, 5260384, 5575300, 5797877, 6452488, 4764672, 6296131, 2517497, 5300307, 4073846, 4556510, 2647140, 6513183];
const GP_CAMP_PT: [u8; 13] = [PAWN, LANCE, KNIGHT, SILVER, GOLD, BISHOP, ROOK, PRO_PAWN, PRO_LANCE, PRO_KNIGHT, PRO_SILVER, HORSE, DRAGON];
pub static GP_HAND_BY_PT: [i32; 16] = {
    let mut t = [0i32; 16];
    let mut i = 0;
    while i < 7 {
        t[GP_HAND_PT[i] as usize] = GP_HAND[i];
        i += 1;
    }
    t
};
pub static GP_CAMP_BY_PT: [i32; 16] = {
    let mut t = [0i32; 16];
    let mut i = 0;
    while i < 13 {
        t[GP_CAMP_PT[i] as usize] = GP_CAMP[i];
        i += 1;
    }
    t
};
const GP_SCALE: f64 = 1.285300;
pub const GPB_W: i64 = if cfg!(feature = "sirius") { 111 } else { 0 };
pub const GPB_WQ: i64 = (GPB_W as f64 * GP_SCALE * 16777.216) as i64;
#[inline(always)]
pub fn gpb_mix(a: i32, c: i32, t: i32) -> i32 { (a as i64 + ((c as i64 - a as i64) * t as i64) / 1024) as i32 }
const GP_W_KING: f64 = 0.540983;
const GP_REF_KING: f64 = 0.121706;
const GP_ONSET: f64 = 0.514070;
const GP_FULL: f64 = 4.757159;

pub struct Gp {
    pub top: usize,
    pub ib: [[i32; 8]; 105],
    pub support: [[Bb; 81]; 2],
    pub adv: [[u8; 82]; 2],
    pub fvq: [i32; 32],
    pub fvs: bool,
    pub fv: i32,
    pub fv_fd: crate::types::FastDiv63,
}

fn ordered(x: f64) -> u64 {
    let b = x.to_bits();
    if b & (1 << 63) != 0 { !b } else { b ^ (1 << 63) }
}
fn from_ordered(k: u64) -> f64 { f64::from_bits(if k & (1 << 63) != 0 { k ^ (1 << 63) } else { !k }) }

impl Gp {
    pub fn new(bounds: &[f64]) -> Gp {
        let top = bounds.len();
        let sb: Vec<f64> =
            bounds.iter().map(|&b| if b <= 0.0 { -1e300 } else if b >= 1.0 { 1e300 } else { -GP_SCALE * (1.0 - b).ln() }).collect();
        let bucket_of = |gp: f64| bounds.iter().take_while(|&&b| gp >= b).count();
        let reference = |sum: f64, bonus: f64| -> usize {
            if bonus == 0.0 && sum < 10.0 * GP_SCALE {
                let mut b = 0;
                while b < top && sum >= sb[b] {
                    b += 1;
                }
                return b;
            }
            let neg = -sum / GP_SCALE;
            let core = if neg < -10.0 { 1.0 } else { 1.0 - neg.exp() };
            let v = (core + bonus).clamp(0.0, 1.5);
            let mut b = 0;
            while b < top && v >= bounds[b] {
                b += 1;
            }
            let _ = bucket_of;
            b
        };
        let mut ib = [[i32::MAX; 8]; 105];
        for code in 0..105 {
            let king = code as f64 / 8.0;
            let offset = GP_W_KING * king / GP_REF_KING;
            let bonus = if king > GP_ONSET { 0.5 * (1.0f64).min((king - GP_ONSET) / (GP_FULL - GP_ONSET)) } else { 0.0 };
            for b in 0..top {
                let (mut lo, mut hi) = (ordered(f64::NEG_INFINITY), ordered(f64::INFINITY));
                while hi - lo > 1 {
                    let mid = lo + (hi - lo) / 2;
                    if reference(from_ordered(mid) + offset, bonus) > b {
                        hi = mid;
                    } else {
                        lo = mid;
                    }
                }
                let x = (from_ordered(hi) * (1u64 << 24) as f64).ceil();
                ib[code][b] = if x >= 2147483647.0 { i32::MAX } else if x <= -2147483648.0 { i32::MIN } else { x as i32 };
            }
        }
        let mut support = [[Bb::ZERO; 81]; 2];
        let mut adv = [[0u8; 82]; 2];
        for c in 0..2 {
            for k in 0..81 {
                let (kf, kr) = ((k / 9) as i32, (k % 9) as i32 + 1);
                for s in 0..81 {
                    let (sf, sr) = ((s / 9) as i32, (s % 9) as i32 + 1);
                    if s != k && (sf - kf).abs().max((sr - kr).abs()) <= 2 && (if c == 0 { sr <= kr + 1 } else { sr >= kr - 1 }) {
                        support[c][k] = support[c][k] | Bb::sq(s);
                    }
                }
                let rank = (k % 9) as i32;
                let a = if c == 0 { 6 - rank } else { rank - 2 };
                adv[c][k] = if a < 0 { 0 } else { (2 * a + 1) as u8 };
            }
        }
        Gp { top, ib, support, adv, fvq: [0; 32], fvs: false, fv: FV_SCALE, fv_fd: crate::types::FastDiv63::new(FV_SCALE) }
    }

    #[inline(always)]
    pub fn set_fv(&mut self, fv: i32) {
        self.fv = fv;
        self.fv_fd = crate::types::FastDiv63::new(fv);
    }

    pub fn gp_s(pos: &Position) -> i32 {
        let mut gi = 0i32;
        for c in 0..2 {
            let h = pos.hand[c];
            for i in 0..7 {
                gi = gi.wrapping_add(hand_count(h, GP_HAND_PT[i]) as i32 * GP_HAND[i]);
            }
            let ef = ZONE[c];
            for i in 0..13 {
                gi = gi.wrapping_add((pos.pieces(c, GP_CAMP_PT[i] as usize) & ef).count() as i32 * GP_CAMP[i]);
            }
        }
        gi
    }

    pub fn game_phase(&self, pos: &Position) -> f64 {
        let king = self.king_code(pos) as f64 / 8.0;
        let offset = GP_W_KING * king / GP_REF_KING;
        let bonus = if king > GP_ONSET { 0.5 * 1.0f64.min((king - GP_ONSET) / (GP_FULL - GP_ONSET)) } else { 0.0 };
        let sum = (pos.state().gp_s as f64).mul_add(1.0 / (1u64 << 24) as f64, offset);
        let neg = -sum / GP_SCALE;
        let core = if neg < -10.0 { 1.0 } else { 1.0 - crate::ple::crt::exp(neg) };
        (core + bonus).clamp(0.0, 1.5)
    }

    #[inline(always)]
    pub fn king_code(&self, pos: &Position) -> usize {
        let f = |c: usize| {
            let k = pos.king[c];
            debug_assert!(k <= SQ_NB);
            let a = unsafe { *self.adv[c].get_unchecked(k) } as usize;
            if a == 0 {
                0
            } else {
                debug_assert_eq!(k, pos.pieces(c, KING as usize).lsb());
                a * ((pos.by_color[c] & unsafe { *self.support[c].get_unchecked(k) }).count().min(3) as usize + 1)
            }
        };
        let code = f(0) + f(1);
        debug_assert!(code < self.ib.len());
        unsafe { std::hint::assert_unchecked(code < self.ib.len()); }
        code
    }

    #[inline(always)]
    pub fn fv_line_q(&self, pos: &Position, st: usize) -> i32 {
        let row = &self.ib[self.king_code(pos)];
        let (lo, hi) = (self.fvq[2 * st], self.fvq[2 * st + 1]);
        let x0 = if st == 0 { 0 } else { row[st - 1] as i64 };
        let x1 = if st >= self.top { i32::MAX as i64 } else { row[st] as i64 };
        if x1 == i32::MAX as i64 || x0 == i32::MAX as i64 || x1 <= x0 {
            return lo;
        }
        let s = (pos.state().gp_s as i64).clamp(x0, x1);
        (lo as i64 + (hi - lo) as i64 * (s - x0) / (x1 - x0)) as i32
    }

    #[cold]
    #[inline(never)]
    fn score_fvs(&self, pos: &Position, st: usize, raw: i32) -> i32 {
        let q = self.fv_line_q(pos, st);
        if q != 0 { (raw as i64 * 256 / q as i64) as i32 } else { self.fv_fd.div_signed(raw) }
    }

    #[inline(always)]
    pub fn score(&self, pos: &Position, st: usize, raw: i32) -> i32 {
        let v = if cfg!(feature = "tournament") && (!NGS || V5) {
            raw / DEFAULT_FV
        } else if cfg!(not(feature = "tournament")) && self.fvs {
            self.score_fvs(pos, st, raw)
        } else if self.fv == DEFAULT_FV {
            raw / DEFAULT_FV
        } else {
            self.fv_fd.div_signed(raw)
        };
        v.clamp(-VALUE_MAX_EVAL, VALUE_MAX_EVAL)
    }

    #[inline(always)]
    pub fn blend(&self, pos: &Position, b: usize, s: i64) -> (usize, i32) {
        if GPB_W == 0 {
            return (b, 0);
        }
        let row = &self.ib[self.king_code(pos)];
        let w = GPB_WQ;
        let (mut d, mut nb) = (w, b);
        if b < self.top && row[b] != i32::MAX && (row[b] as i64) - s < d {
            d = row[b] as i64 - s;
            nb = b + 1;
        }
        if b > 0 && s - (row[b - 1] as i64) < d {
            d = s - row[b - 1] as i64;
            nb = b - 1;
        }
        if w <= 0 || d >= w || d < 0 {
            return (b, 0);
        }
        (nb, (512 - 512 * d / w) as i32)
    }

    pub fn stack(&self, pos: &Position) -> usize { self.stack_of(pos, pos.state().gp_s) }

    #[inline(always)]
    fn stack_of(&self, pos: &Position, s: i32) -> usize {
        let row = &self.ib[self.king_code(pos)];
        #[cfg(target_arch = "x86_64")]
        unsafe {
            use core::arch::x86_64::*;
            let sv = _mm_set1_epi32(s);
            let p = row.as_ptr() as *const __m128i;
            let g0 = _mm_cmpgt_epi32(_mm_loadu_si128(p), sv);
            let g1 = _mm_cmpgt_epi32(_mm_loadu_si128(p.add(1)), sv);
            let m = (_mm_movemask_ps(_mm_castsi128_ps(g0)) as u32) | ((_mm_movemask_ps(_mm_castsi128_ps(g1)) as u32) << 4);
            8 - m.count_ones() as usize
        }
        #[cfg(not(target_arch = "x86_64"))]
        {
            row.iter().filter(|&&x| x <= s).count()
        }
    }
}

pub struct Eval {
    pub stack: usize,
    pub raw: i32,
    pub score: i32,
}

pub fn refresh(net: &Net, ka: &[u32], thr: &[u32], acc: &mut [i16; HALF]) {
    acc.copy_from_slice(&net.ft_b);
    for &r in ka {
        #[cfg(feature = "tied")]
        let ri = if net.ka_compact { crate::tied_id::tied_id(r as usize) } else { r as usize };
        #[cfg(not(feature = "tied"))]
        let ri = r as usize;
        let w = &net.ft_w[ri * HALF..][..HALF];
        for j in 0..HALF {
            acc[j] = acc[j].wrapping_add(w[j]);
        }
    }
    for &r in thr {
        if r as usize >= THR_ROWS {
            continue;
        }
        let ri = if let Some(ref m) = net.thr_map {
            let v = m[r as usize];
            if v == 0 { continue; }
            (v - 1) as usize
        } else {
            r as usize
        };
        let w = &net.thr_w[ri * HALF..][..HALF];
        for j in 0..HALF {
            acc[j] = acc[j].wrapping_add(w[j] as i16);
        }
    }
}

pub fn transform(acc: &[[i16; HALF]; 2], stm: Color, tf: &mut [u8; HALF]) {
    for (p, c) in [stm, stm ^ 1].into_iter().enumerate() {
        for j in 0..PAIRS {
            let a = acc[c][j].clamp(0, 127) as i32;
            let b = acc[c][j + PAIRS].clamp(0, 127) as i32;
            tf[p * PAIRS + j] = ((a * b) >> 7) as u8;
        }
    }
}

#[inline]
pub fn ss_tail(s: &Stack, h0: &[i32; L1]) -> i32 {
    let mut x1 = [0u8; L1P];
    for i in 0..H1 {
        let sq = (h0[i] as i64 * h0[i] as i64) >> 19;
        x1[i] = sq.min(127) as u8;
        x1[H1 + i] = (h0[i] >> 6).clamp(0, 127) as u8;
    }
    let mut a1 = [0u8; L2];
    for o in 0..L2 {
        let w = &s.w1[o * L1P..][..L1P];
        let mut v = s.b1[o];
        for i in 0..L1P {
            v += w[i] as i32 * x1[i] as i32;
        }
        a1[o] = (v >> 6).clamp(0, 127) as u8;
    }
    let mut out = s.b2;
    for i in 0..L2 {
        out += s.w2[i] as i32 * a1[i] as i32;
    }
    out + h0[H1]
}

#[inline]
pub fn dc_tail(s: &Stack, h0: &[i32; L1]) -> i32 {
    let sq = |v: i32| ((v as i64 * v as i64) >> 19).clamp(0, 127) as u8;
    let lin = |v: i32| (v >> 6).clamp(0, 127) as u8;
    let mut x = [0u8; L3IN];
    for i in 0..L1 {
        x[i] = sq(h0[i]);
        x[L1 + i] = lin(h0[i]);
    }
    for o in 0..L2 {
        let w = &s.w1[o * L1P..][..2 * L1];
        let mut v = s.b1[o];
        for i in 0..2 * L1 {
            v += w[i] as i32 * x[i] as i32;
        }
        x[2 * L1 + o] = sq(v);
        x[2 * L1 + L2 + o] = lin(v);
    }
    let mut out = s.b2;
    for i in 0..L3IN {
        out += s.w2[i] as i32 * x[i] as i32;
    }
    out + h0[L1 - 2] - h0[L1 - 1]
}

pub const VALUE_MAX_EVAL: i32 = 31753;

