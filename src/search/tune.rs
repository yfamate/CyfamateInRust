use crate::tm::{FE_BASE, HIGH_EFF, INC_SPEND, INST_COEF, MAX_RATIO, MOVE_HORIZON, TA_BASE, TA_DECAY, TA_GP, TA_MOM, TA_NORM, TA_SHARP, TMPC};

pub const SEARCH_TUNE_OPTS: [(&str, i32, i32, i32); 19] = [
    ("Cyf_LmrMcScale", 1024, 256, 1536),
    ("Cyf_RedBase", 1035, 512, 2048),
    ("Cyf_RedNotImp", 161, 32, 400),
    ("Cyf_LmrTtPvSub", 2328, 1000, 4000),
    ("Cyf_LmrBase", 893, 200, 2000),
    ("Cyf_LmrStatMul", 352, 128, 768),
    ("Cyf_RazorMul", 529, 200, 1000),
    ("Cyf_RfpMult", 108, 40, 220),
    ("Cyf_NmpMargin", 495, 200, 900),
    ("Cyf_ProbCutBeta", 226, 100, 450),
    ("Cyf_QuietFutMul", 59, 20, 120),
    ("Cyf_SeeQuietMul", 29, 10, 60),
    ("Cyf_HistPruneMul", 1769, 800, 3500),
    ("Cyf_HistLmrMul", 495, 262, 1048),
    ("Cyf_MalusRate", 142, 40, 512),
    ("Cyf_CorrPawnW", 10644, 4000, 20000),
    ("Cyf_CorrMinorW", 7093, 2000, 16000),
    ("Cyf_CorrNpW", 9107, 3000, 18000),
    ("Cyf_CorrContW", 14599, 6000, 28000),
];

pub const GP_TUNE_OPTS: [(&str, i32, i32, i32); 14] = [
    ("Cyf_GpO_Razor", 990, 500, 1600),
    ("Cyf_GpE_Razor", 1036, 500, 1600),
    ("Cyf_GpO_Rfp", 1068, 500, 1600),
    ("Cyf_GpE_Rfp", 1013, 500, 1600),
    ("Cyf_GpO_Nmp", 730, 450, 1600),
    ("Cyf_GpE_Nmp", 1271, 500, 1750),
    ("Cyf_GpO_ProbCut", 1098, 500, 1600),
    ("Cyf_GpE_ProbCut", 1131, 500, 1600),
    ("Cyf_GpO_Lmr", 962, 500, 1600),
    ("Cyf_GpE_Lmr", 1118, 500, 1600),
    ("Cyf_Phm0", 417, 200, 900),
    ("Cyf_Phm1", 907, 500, 1400),
    ("Cyf_Phm2", 1250, 800, 1800),
    ("Cyf_Phm3", 1712, 1100, 2400),
];

pub const AX_TUNE_OPTS: [(&str, i32, i32, i32); 9] = [
    ("Cyf_AxPruneOff", 0, -512, 512),
    ("Cyf_AxCorrScale", 1024, 512, 2048),
    ("Cyf_AxPhmScale", 1024, 640, 1640),
    ("Cyf_AxPhmTilt", 0, -400, 400),
    ("Cyf_AxGpTilt_Razor", 0, -400, 400),
    ("Cyf_AxGpTilt_Rfp", 0, -400, 400),
    ("Cyf_AxGpTilt_Nmp", 0, -400, 400),
    ("Cyf_AxGpTilt_ProbCut", 0, -400, 400),
    ("Cyf_AxGpTilt_Lmr", 0, -400, 400),
];

pub const SIG_TUNE_OPTS: [(&str, i32, i32, i32); 7] = [
    ("Cyf_RedMul", 1024, 512, 1536),
    ("Cyf_LmrCorrDiv", 31789, 8000, 64000),
    ("Cyf_StatCapMul", 1022, 256, 2048),
    ("Cyf_EdLo", 202, 40, 500),
    ("Cyf_QsFutBase", 326, 80, 700),
    ("Cyf_CorrUpdBest", 160, 40, 400),
    ("Cyf_DropThreatSee", 12, 0, 400),
];

pub const TM_TUNE_OPTS: [(&str, usize, i32, i32, i32); 7] = [
    ("Cyf_TM_TaBase", TA_BASE, TMPC[TA_BASE], 40, 160),
    ("Cyf_TM_IncSpend", INC_SPEND, TMPC[INC_SPEND], 40, 160),
    ("Cyf_TM_MoveHoriz", MOVE_HORIZON, TMPC[MOVE_HORIZON], 80, 260),
    ("Cyf_TM_MaxRatio", MAX_RATIO, TMPC[MAX_RATIO], 250, 900),
    ("Cyf_TM_FeBase", FE_BASE, TMPC[FE_BASE], 6000, 25000),
    ("Cyf_TM_InstCoef", INST_COEF, TMPC[INST_COEF], 8000, 35000),
    ("Cyf_TM_HighEff", HIGH_EFF, TMPC[HIGH_EFF], 350, 1100),
];

pub const TA_TMPC_OPTS: [(&str, usize, i32, i32, i32); 5] = [
    ("Cyf_TM_TaGP", TA_GP, TMPC[TA_GP], -1024, 1024),
    ("Cyf_TM_TaSharp", TA_SHARP, TMPC[TA_SHARP], -1024, 1024),
    ("Cyf_TM_TaMom", TA_MOM, TMPC[TA_MOM], -1024, 1024),
    ("Cyf_TM_TaDecay", TA_DECAY, TMPC[TA_DECAY], -1024, 1024),
    ("Cyf_TM_TaNorm", TA_NORM, TMPC[TA_NORM], -1024, 1024),
];

pub const TEMP_SCALE_OPTS: [(&str, i32, i32, i32); 5] = [
    ("Cyf_SharpGapScale", 1129, 300, 3000),
    ("Cyf_SharpSpreadScale", 150, 40, 600),
    ("Cyf_TaLeadScale", 1200, 400, 3000),
    ("Cyf_TaCeil", 322, 100, 1000),
    ("Cyf_TaFloor", 1515, 500, 3000),
];

pub const MODE_OPTS: [(&str, i32, i32, i32); 2] = [
    ("Cyf_SharpMode", 0, 0, 1),
    ("Cyf_MomMode", 0, 0, 1),
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Tune {
    pub lmr_mc_add: i32,
    pub red_base: i32,
    pub red_not_imp: i32,
    pub lmr_ttpv_sub: i32,
    pub lmr_base: i32,
    pub lmr_stat_mul: i32,
    pub razor_mul: i32,
    pub rfp_mult: i32,
    pub nmp_margin: i32,
    pub probcut_beta: i32,
    pub quiet_fut_mul: i32,
    pub see_quiet_mul: i32,
    pub hist_prune_mul: i32,
    pub hist_lmr_div: i32,
    pub hist_lmr_fd: crate::types::FastDiv63,
    pub malus_decay: i32,
    pub corr_pawn_w: i32,
    pub corr_minor_w: i32,
    pub corr_np_w: i32,
    pub corr_cont_w: i32,
    pub gp_o: [i32; 11],
    pub gp_e: [i32; 11],
    pub phm0: i32,
    pub phm1: i32,
    pub phm2: i32,
    pub phm3: i32,
    pub red_mul: i32,
    pub lmr_corr_div: i32,
    pub lmr_corr_fd: crate::types::FastDiv63,
    pub stat_cap_mul: i32,
    pub ed_lo: i32,
    pub qs_fut_base: i32,
    pub corr_upd_best: i32,
    pub drop_threat_see: i32,
}

impl Default for Tune {
    fn default() -> Self {
        Self {
            lmr_mc_add: 0,
            red_base: 1035,
            red_not_imp: 161,
            lmr_ttpv_sub: 2328,
            lmr_base: 893,
            lmr_stat_mul: 352,
            razor_mul: 529,
            rfp_mult: 108,
            nmp_margin: 495,
            probcut_beta: 226,
            quiet_fut_mul: 59,
            see_quiet_mul: 29,
            hist_prune_mul: 1769,
            hist_lmr_div: 2117,
            hist_lmr_fd: crate::types::FastDiv63::new(2117),
            malus_decay: 882,
            corr_pawn_w: 10644,
            corr_minor_w: 7093,
            corr_np_w: 9107,
            corr_cont_w: 14599,
            gp_o: [990, 1068, 730, 1098, 1067, 950, 1030, 1088, 953, 1024, 962],
            gp_e: [1036, 1013, 1271, 1131, 915, 993, 867, 1012, 954, 1024, 1118],
            phm0: 417,
            phm1: 907,
            phm2: 1250,
            phm3: 1712,
            red_mul: 1024,
            lmr_corr_div: 31789,
            lmr_corr_fd: crate::types::FastDiv63::new(31789),
            stat_cap_mul: 1022,
            ed_lo: 202,
            qs_fut_base: 326,
            corr_upd_best: 160,
            drop_threat_see: 12,
        }
    }
}

pub(crate) fn lmr_mc_add(scale: i32) -> i32 {
    (2601.0 / 128.0 * (scale.max(1) as f64 / 1024.0).ln() * 1024.0).round() as i32
}

impl Tune {
    pub fn from_lookup<F: Fn(&str, i32) -> i32>(get: F) -> Self {
        let hmul = get("Cyf_HistLmrMul", 495);
        let hist_lmr_div = if hmul == 495 { 2117 } else { (1_048_576 / hmul.max(1)).max(1) };
        let lmr_corr_div = get("Cyf_LmrCorrDiv", 31789).max(1);
        let malus_rate = get("Cyf_MalusRate", 142);
        Self {
            lmr_mc_add: lmr_mc_add(get("Cyf_LmrMcScale", 1024)),
            red_base: get("Cyf_RedBase", 1035),
            red_not_imp: get("Cyf_RedNotImp", 161),
            lmr_ttpv_sub: get("Cyf_LmrTtPvSub", 2328),
            lmr_base: get("Cyf_LmrBase", 893),
            lmr_stat_mul: get("Cyf_LmrStatMul", 352),
            razor_mul: get("Cyf_RazorMul", 529),
            rfp_mult: get("Cyf_RfpMult", 108),
            nmp_margin: get("Cyf_NmpMargin", 495),
            probcut_beta: get("Cyf_ProbCutBeta", 226),
            quiet_fut_mul: get("Cyf_QuietFutMul", 59),
            see_quiet_mul: get("Cyf_SeeQuietMul", 29),
            hist_prune_mul: get("Cyf_HistPruneMul", 1769),
            hist_lmr_div,
            hist_lmr_fd: crate::types::FastDiv63::new(hist_lmr_div),
            malus_decay: (1024 - malus_rate).clamp(0, 1024),
            corr_pawn_w: get("Cyf_CorrPawnW", 10644),
            corr_minor_w: get("Cyf_CorrMinorW", 7093),
            corr_np_w: get("Cyf_CorrNpW", 9107),
            corr_cont_w: get("Cyf_CorrContW", 14599),
            gp_o: [
                get("Cyf_GpO_Razor", 990),
                get("Cyf_GpO_Rfp", 1068),
                get("Cyf_GpO_Nmp", 730),
                get("Cyf_GpO_ProbCut", 1098),
                1067, 950, 1030, 1088, 953, 1024,
                get("Cyf_GpO_Lmr", 962),
            ],
            gp_e: [
                get("Cyf_GpE_Razor", 1036),
                get("Cyf_GpE_Rfp", 1013),
                get("Cyf_GpE_Nmp", 1271),
                get("Cyf_GpE_ProbCut", 1131),
                915, 993, 867, 1012, 954, 1024,
                get("Cyf_GpE_Lmr", 1118),
            ],
            phm0: get("Cyf_Phm0", 417),
            phm1: get("Cyf_Phm1", 907),
            phm2: get("Cyf_Phm2", 1250),
            phm3: get("Cyf_Phm3", 1712),
            red_mul: get("Cyf_RedMul", 1024),
            lmr_corr_div,
            lmr_corr_fd: crate::types::FastDiv63::new(lmr_corr_div),
            stat_cap_mul: get("Cyf_StatCapMul", 1022),
            ed_lo: get("Cyf_EdLo", 202),
            qs_fut_base: get("Cyf_QsFutBase", 326),
            corr_upd_best: get("Cyf_CorrUpdBest", 160),
            drop_threat_see: get("Cyf_DropThreatSee", 12),
        }
        .with_axes(get)
    }

    fn with_axes<F: Fn(&str, i32) -> i32>(mut self, get: F) -> Self {
        let sc = |v: i32, s: i32| ((v as i64 * s as i64 + 512) >> 10) as i32;
        let off = get("Cyf_AxPruneOff", 0);
        if off != 0 {
            self.red_base += off;
            self.lmr_base -= off;
        }
        let cs = get("Cyf_AxCorrScale", 1024);
        if cs != 1024 {
            for w in [&mut self.corr_pawn_w, &mut self.corr_minor_w, &mut self.corr_np_w, &mut self.corr_cont_w] {
                *w = sc(*w, cs);
            }
        }
        let ps = get("Cyf_AxPhmScale", 1024);
        let pt = get("Cyf_AxPhmTilt", 0);
        if ps != 1024 || pt != 0 {
            let k = [1024 - pt, 1024 - pt / 3, 1024 + pt / 3, 1024 + pt];
            self.phm0 = sc(sc(self.phm0, k[0]), ps);
            self.phm1 = sc(sc(self.phm1, k[1]), ps);
            self.phm2 = sc(sc(self.phm2, k[2]), ps);
            self.phm3 = sc(sc(self.phm3, k[3]), ps);
        }
        for (n, f) in [("Cyf_AxGpTilt_Razor", 0), ("Cyf_AxGpTilt_Rfp", 1), ("Cyf_AxGpTilt_Nmp", 2), ("Cyf_AxGpTilt_ProbCut", 3), ("Cyf_AxGpTilt_Lmr", 10)] {
            let t = get(n, 0);
            if t != 0 {
                self.gp_o[f] = sc(self.gp_o[f], 1024 - t);
                self.gp_e[f] = sc(self.gp_e[f], 1024 + t);
            }
        }
        self
    }

    pub fn gp_mul_table(&self) -> [[i32; 11]; 8] {
        let mut t = [[0; 11]; 8];
        for b in 0..8 {
            for f in 0..11 {
                t[b][f] = (self.gp_o[f] * (7 - b as i32) + self.gp_e[f] * b as i32) / 7;
            }
        }
        t
    }
}

pub fn find_opt(k: &str) -> Option<(i32, i32, i32)> {
    for &(n, d, lo, hi) in SEARCH_TUNE_OPTS.iter().chain(GP_TUNE_OPTS.iter()).chain(AX_TUNE_OPTS.iter()).chain(SIG_TUNE_OPTS.iter()).chain(TEMP_SCALE_OPTS.iter()).chain(MODE_OPTS.iter()) {
        if n.eq_ignore_ascii_case(k) {
            return Some((d, lo, hi));
        }
    }
    for &(n, _, d, lo, hi) in TM_TUNE_OPTS.iter().chain(TA_TMPC_OPTS.iter()) {
        if n.eq_ignore_ascii_case(k) {
            return Some((d, lo, hi));
        }
    }
    None
}

pub fn apply_tm<F: Fn(&str, i32) -> i32>(tk: &mut [i32; 20], get: F) {
    for &(n, idx, def, _, _) in TM_TUNE_OPTS.iter().chain(TA_TMPC_OPTS.iter()) {
        tk[idx] = get(n, def);
    }
}

