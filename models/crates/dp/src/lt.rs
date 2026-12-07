// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The DPTX side of 8b/10b link training (DP2 3.5.1.2, Figures 3-12 and 3-13): the clock recovery and channel equalization loops over AUX, the fallbacks and the end of training.
//! The source is a blocking procedure over two small traits (`Bus`: AUX transactions and waiting, `Tx`: the main-link transmitter), so the same code drives the unit-test harness
//! (`link.rs`). `LtFault` injects the defects the negative tests use.

use crate::aux::{Rep, Req};

pub const RATES: [u8; 4] = [0x1e, 0x14, 0x0a, 0x06];

pub trait Io {
    /// One AUX transaction; `None` = no reply.
    fn xfer(&mut self, req: &Req) -> Option<Rep>;
    fn wait_us(&mut self, us: u64);
    /// Transmit training pattern `p` (1, 2, 3, 4) or, with `None`, the Idle Pattern.
    fn pattern(&mut self, p: Option<u8>);
    /// The drive setting per lane (voltage swing, pre-emphasis).
    fn drive(&mut self, vs: [u8; 4], pe: [u8; 4]);
    /// The link configuration (link rate code, lane count).
    fn config(&mut self, bw: u8, lanes: usize);
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum LtFault {
    #[default]
    None,
    /// Training starts at VS 1 (L3).
    StartNonZero,
    /// Reads the status 10 us after the TPS1 write (L4).
    SkipCrWait,
    /// Reads the status right after the TPS2 write (L5).
    SkipEqWait,
    /// Keeps the previous lane settings instead of the requested ones (L6).
    IgnoreAdjust,
    /// Writes MAX_SWING_REACHED with a swing below level 3 (L7).
    BadCombo,
    /// Goes on with clock recovery after the loop limit (L8).
    EndlessCr,
    /// Goes on with equalization after six reads (L9).
    EndlessEq,
    /// After a clock recovery failure at HBR reduces the lane count instead of the rate (L10).
    WrongFallback,
    /// Uses TPS2 although the sink supports TPS4 (L11).
    Tps2Only,
    /// Writes TRAINING_PATTERN_SET with the wrong SCRAMBLING_DISABLE bit (L12).
    BadScramBit,
    /// Does not clear TRAINING_PATTERN_SET at the end (L13).
    NoClear,
    /// Changes LINK_BW_SET while training (L2).
    ConfigDuring,
    /// Does not read the receiver capability field before writing the configuration (H3).
    NoCaps,
    /// Writes TPS1 without the lane settings (L1).
    NoLaneSet,
    /// Writes LANE_COUNT_SET without ENHANCED_FRAME_EN (D5).
    NoEnhanced,
    /// Writes LINK_BW_SET 0Bh (D4).
    BadBw,
}

#[derive(Clone, Debug)]
pub struct SrcCfg {
    pub max_rate: u8,
    pub max_lanes: usize,
    pub fault: LtFault,
}

impl Default for SrcCfg {
    fn default() -> Self {
        SrcCfg { max_rate: 0x1e, max_lanes: 4, fault: LtFault::None }
    }
}

#[derive(Clone, Debug, Default)]
pub struct LtResult {
    pub ok: bool,
    pub bw: u8,
    pub lanes: usize,
    pub log: Vec<String>,
    /// Links configurations tried (rate, lanes) in order.
    pub tried: Vec<(u8, usize)>,
}

fn lane_byte(vs: u8, pe: u8) -> u8 {
    vs | u8::from(vs == 3) << 2 | pe << 3 | u8::from(pe == 3) << 5
}

fn rate_pos(bw: u8) -> usize {
    RATES.iter().position(|&r| r == bw).unwrap_or(3)
}

pub struct SourceLt {
    pub cfg: SrcCfg,
}

struct St {
    caps: [u8; 16],
}

impl SourceLt {
    pub fn new(cfg: SrcCfg) -> SourceLt {
        SourceLt { cfg }
    }

    fn read(io: &mut dyn Io, addr: u32, n: usize) -> Option<Vec<u8>> {
        for _ in 0..10 {
            match io.xfer(&Req::native_read(addr, n)) {
                Some(r) if r.native == 0 && r.data.len() == n => return Some(r.data),
                Some(r) if r.native == 2 => io.wait_us(500),
                _ => io.wait_us(500),
            }
        }
        None
    }

    fn write(io: &mut dyn Io, addr: u32, d: &[u8]) -> bool {
        for _ in 0..10 {
            match io.xfer(&Req::native_write(addr, d)) {
                Some(r) if r.native == 0 => return true,
                Some(r) if r.native == 1 => return false,
                _ => io.wait_us(500),
            }
        }
        false
    }

    /// Run link training. Returns the configuration that trained or the failure.
    pub fn run(&self, io: &mut dyn Io) -> LtResult {
        let mut res = LtResult::default();
        let f = self.cfg.fault;
        // receiver capability field
        let mut st = St { caps: [0; 16] };
        if f != LtFault::NoCaps {
            match Self::read(io, 0, 16) {
                Some(d) => st.caps.copy_from_slice(&d),
                None => {
                    res.log.push("no capability read".into());
                    return res;
                }
            }
        } else {
            st.caps = [0x14, 0x1e, 0x84, 0x80, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
        }
        let sink_rate = st.caps[1].min(self.cfg.max_rate);
        let sink_lanes = ((st.caps[2] & 0x1f) as usize).min(self.cfg.max_lanes);
        let tps3 = st.caps[2] & 0x40 != 0;
        let tps4 = st.caps[3] & 0x80 != 0;
        let enh = st.caps[2] & 0x80 != 0;
        let rd = st.caps[0x0e] & 0x7f;
        let eq_wait_us = if rd == 0 { 400 } else { u64::from(rd) * 4000 };
        let eq_pat = if f == LtFault::Tps2Only { 2 } else if tps4 { 7 } else if tps3 { 3 } else { 2 };
        let mut bw = sink_rate;
        let mut lanes = sink_lanes;
        let target_lanes = sink_lanes;
        let mut attempts = 0;
        'train: loop {
            attempts += 1;
            if attempts > 12 || lanes == 0 {
                res.log.push("giving up".into());
                return res;
            }
            res.tried.push((bw, lanes));
            io.config(bw, lanes);
            let bwb = if f == LtFault::BadBw && attempts == 1 { 0x0b } else { bw };
            let lc = lanes as u8 | if enh && f != LtFault::NoEnhanced { 0x80 } else { 0 };
            if !Self::write(io, 0x100, &[bwb, lc]) {
                res.log.push("config write failed".into());
                return res;
            }
            Self::write(io, 0x108, &[1]);
            // ---- clock recovery
            let mut vs = [if f == LtFault::StartNonZero { 1 } else { 0 }; 4];
            let mut pe = [0u8; 4];
            io.drive(vs, pe);
            io.pattern(Some(1));
            let mut b = vec![0x21u8];
            let mut lane_bytes: Vec<u8> = (0..lanes).map(|l| lane_byte(vs[l], pe[l])).collect();
            if f != LtFault::NoLaneSet {
                b.extend(&lane_bytes);
            }
            Self::write(io, 0x102, &b);
            if f == LtFault::NoLaneSet {
                // the lane registers follow later (after the status read the harness reports L1)
            }
            let (mut same, mut reads, mut last_adj) = (0u32, 0u32, None::<Vec<u8>>);
            let mut cr_ok = false;
            let locked;
            loop {
                io.wait_us(if f == LtFault::SkipCrWait { 10 } else { 120 });
                let Some(s) = Self::read(io, 0x202, 6) else {
                    res.log.push("status read failed".into());
                    return res;
                };
                let n_lock = (0..lanes).take_while(|&l| (s[l / 2] >> (4 * (l % 2))) & 1 != 0).count();
                if n_lock == lanes {
                    cr_ok = true;
                    locked = n_lock;
                    break;
                }
                reads += 1;
                let adj = vec![s[4], s[5]];
                if last_adj.as_ref() == Some(&adj) {
                    same += 1;
                } else {
                    same = 1;
                }
                last_adj = Some(adj.clone());
                let max_vs = (0..lanes).any(|l| vs[l] == 3);
                let limit = same >= 5 || max_vs || reads >= 10;
                if (limit && f != LtFault::EndlessCr) || (limit && reads >= 14) {
                    locked = n_lock;
                    break;
                }
                for l in 0..lanes {
                    let a = adj[l / 2] >> (4 * (l % 2));
                    if f != LtFault::IgnoreAdjust {
                        vs[l] = a & 3;
                        pe[l] = (a >> 2) & 3;
                        // a request beyond the transmitter's limits: the requested pre-emphasis and the highest swing it allows (DP2 3.5.1.2)
                        if vs[l] + pe[l] > 3 {
                            vs[l] = 3 - pe[l];
                        }
                    }
                }
                lane_bytes = (0..lanes).map(|l| lane_byte(vs[l], pe[l]) | if f == LtFault::BadCombo { 4 } else { 0 }).collect();
                io.drive(vs, pe);
                if f == LtFault::ConfigDuring && reads == 1 {
                    Self::write(io, 0x100, &[RATES[(rate_pos(bw) + 1).min(3)]]);
                }
                Self::write(io, 0x103, &lane_bytes);
            }
            if !cr_ok {
                // clock recovery failed: clear the pattern and fall back
                Self::write(io, 0x102, &[0]);
                io.pattern(None);
                res.log.push(format!("CR failed at {bw:02x} x{lanes}"));
                if f == LtFault::WrongFallback && lanes > 1 && attempts == 1 {
                    lanes /= 2;
                    continue 'train;
                }
                if rate_pos(bw) < 3 {
                    bw = RATES[rate_pos(bw) + 1];
                    continue 'train;
                }
                if locked >= 1 && locked < lanes {
                    lanes = if locked >= 2 { 2 } else { 1 };
                    bw = sink_rate;
                    continue 'train;
                }
                return res;
            }
            // ---- channel equalization
            let pat = eq_pat;
            io.pattern(Some(if pat == 7 { 4 } else { pat }));
            let scr = if f == LtFault::BadScramBit { if pat == 7 { 0x20 } else { 0 } } else if pat == 7 { 0 } else { 0x20 };
            let mut b = vec![pat | scr];
            b.extend((0..lanes).map(|l| lane_byte(vs[l], pe[l])));
            Self::write(io, 0x102, &b);
            let mut eq_reads = 0u32;
            let mut ok = false;
            loop {
                io.wait_us(if f == LtFault::SkipEqWait { 10 } else { eq_wait_us + 100 });
                let Some(s) = Self::read(io, 0x202, 6) else {
                    res.log.push("status read failed".into());
                    return res;
                };
                let all = (0..lanes).all(|l| (s[l / 2] >> (4 * (l % 2))) & 7 == 7) && s[2] & 1 != 0;
                if all {
                    ok = true;
                    break;
                }
                eq_reads += 1;
                if eq_reads >= 6 && f != LtFault::EndlessEq {
                    break;
                }
                if eq_reads >= 9 {
                    break;
                }
                for l in 0..lanes {
                    let a = s[4 + l / 2] >> (4 * (l % 2));
                    vs[l] = a & 3;
                    pe[l] = (a >> 2) & 3;
                }
                io.drive(vs, pe);
                let lb: Vec<u8> = (0..lanes).map(|l| lane_byte(vs[l], pe[l])).collect();
                Self::write(io, 0x103, &lb);
            }
            if ok {
                if f != LtFault::NoClear {
                    Self::write(io, 0x102, &[0]);
                }
                io.pattern(None);
                res.ok = true;
                res.bw = bw;
                res.lanes = lanes;
                return res;
            }
            Self::write(io, 0x102, &[0]);
            io.pattern(None);
            res.log.push(format!("EQ failed at {bw:02x} x{lanes}"));
            if lanes > 1 {
                lanes /= 2;
            } else if rate_pos(bw) < 3 {
                bw = RATES[rate_pos(bw) + 1];
                lanes = target_lanes;
            } else {
                return res;
            }
        }
    }
}

/// 128b/132b link training (DP2 3.5.2.16: the flow of 3.5.1.2 with the channel coding selected first, 128b/132b_TPS1 / TPS2 and TX FFE presets in TRAINING_LANEx_SET).
impl SourceLt {
    pub fn run128(&self, io: &mut dyn Io) -> LtResult {
        let mut res = LtResult::default();
        let f = self.cfg.fault;
        let Some(c) = Self::read(io, 0, 16) else { return res };
        let rates = Self::read(io, 0x2215, 1).map_or(0, |d| d[0]);
        let sink_lanes = ((c[2] & 0x1f) as usize).min(self.cfg.max_lanes);
        // UHBR20, UHBR13.5, UHBR10 as LINK_BW_SET codes
        let list: Vec<u8> = [(1u8, 0x02u8), (2, 0x04), (0, 0x01)].iter().filter(|(b, _)| rates >> b & 1 != 0).map(|x| x.1).collect();
        let mut lanes = sink_lanes;
        let mut ri = 0usize;
        let mut attempts = 0;
        while ri < list.len() && lanes > 0 && attempts < 8 {
            attempts += 1;
            let bw = list[ri];
            res.tried.push((bw, lanes));
            io.config(bw, lanes);
            if f != LtFault::None && f == LtFault::NoLaneSet {
                // (the ordering fault of the 128b/132b flow is `ConfigDuring`: the rate before the coding)
            }
            if f == LtFault::ConfigDuring {
                Self::write(io, 0x100, &[bw, lanes as u8 | 0x80]);
                Self::write(io, 0x108, &[2]);
            } else {
                Self::write(io, 0x108, &[2]);
                Self::write(io, 0x100, &[bw, lanes as u8 | 0x80]);
            }
            let mut preset = [0u8; 4];
            io.drive(preset, [0; 4]);
            io.pattern(Some(1));
            let mut b = vec![0x01u8];
            b.extend((0..lanes).map(|l| preset[l]));
            Self::write(io, 0x102, &b);
            let mut cr = false;
            let mut reads = 0;
            loop {
                io.wait_us(150);
                let Some(s) = Self::read(io, 0x202, 6) else { return res };
                if (0..lanes).all(|l| (s[l / 2] >> (4 * (l % 2))) & 1 != 0) {
                    cr = true;
                    break;
                }
                reads += 1;
                if reads >= 10 {
                    break;
                }
                for l in 0..lanes {
                    preset[l] = (s[4 + l / 2] >> (4 * (l % 2))) & 15;
                }
                io.drive(preset, [0; 4]);
                let lb: Vec<u8> = (0..lanes).map(|l| preset[l]).collect();
                Self::write(io, 0x103, &lb);
            }
            if cr {
                io.pattern(Some(2));
                let mut b = vec![if f == LtFault::Tps2Only { 0x03 } else { 0x02 }];
                b.extend((0..lanes).map(|l| preset[l]));
                Self::write(io, 0x102, &b);
                let mut eq_reads = 0;
                loop {
                    io.wait_us(500);
                    let Some(s) = Self::read(io, 0x202, 6) else { return res };
                    if (0..lanes).all(|l| (s[l / 2] >> (4 * (l % 2))) & 7 == 7) && s[2] & 1 != 0 {
                        io.pattern(None);
                        io.wait_us(100);
                        Self::write(io, 0x102, &[0]);
                        res.ok = true;
                        res.bw = bw;
                        res.lanes = lanes;
                        return res;
                    }
                    eq_reads += 1;
                    if eq_reads >= 6 {
                        break;
                    }
                    for l in 0..lanes {
                        preset[l] = (s[4 + l / 2] >> (4 * (l % 2))) & 15;
                    }
                    io.drive(preset, [0; 4]);
                    let lb: Vec<u8> = (0..lanes).map(|l| preset[l]).collect();
                    Self::write(io, 0x103, &lb);
                }
            }
            Self::write(io, 0x102, &[0]);
            io.pattern(None);
            res.log.push(format!("128b/132b training failed at {bw:02x} x{lanes}"));
            if lanes > 1 && cr {
                lanes /= 2;
            } else {
                ri += 1;
            }
        }
        res
    }
}
