// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The bus decoder: turns the pins (CLK, CMD, DAT0-3 and the output enables of both sides) into transaction events ([`Ev`]) that the rule
//! sets consume. The decoder checks no rule of the base SD protocol (framing, CRC, NCR, NAC, tISU: `periph::sd::Checker` does); it
//! only reports what it saw, with the clock-edge timestamp in ps and the distance in clock edges that the timing rules need.
//!
//! Sampling convention (the same in every model of this crate): a receiver samples a line at the rising clock edge with the value the
//! line had at the evaluation before the edge was seen, and every driver changes its outputs at least 2 ns after the edge it answers, so
//! the result does not depend on whether a model sees an edge at the edge or one evaluation later.

use crate::wire::*;

/// Direction of a data transfer as seen from the card.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dir {
    /// The card sends (read).
    Rd,
    /// The host sends (write).
    Wr,
}

/// What the decoder knows about the bus configuration (the rule sets update it from the events they see).
#[derive(Clone, Debug)]
#[derive(Default)]
pub struct Ctx {
    /// 4-bit bus.
    pub wide: bool,
    /// The card completed initialisation as an SDUC card (ACMD22 returns 8 bytes).
    pub sduc: bool,
    /// SDIO: block size per function (0 = not set); CMD53 data lengths follow it.
    pub sdio_blk: [u16; 8],
}


/// One decoded bus event.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Ev {
    /// A host command; `t` is the time of the end bit.
    Cmd { t: Ps, idx: u8, arg: u32, app: bool, tx_ok: bool, end_ok: bool, crc_ok: bool },
    /// A card response frame; `gap` = clock edges from the command's end bit to the start bit.
    Resp { t0: Ps, t1: Ps, kind: RespKind, idx: u8, arg: u32, r2: u128, tx_ok: bool, end_ok: bool, crc_ok: bool, gap: u32 },
    /// No response start bit within 64 edges of the command's end bit.
    NoResp { t: Ps, idx: u8 },
    /// A data block; `gap` = edges from the reference event (end bit of the response, of the previous block or end of the busy period)
    /// to the start bit.
    Block { t0: Ps, t1: Ps, dir: Dir, data: Vec<u8>, crc_ok: bool, se_ok: bool, gap: u32 },
    /// The CRC status token after a written block; `gap` = edges from the block's end bit to the start bit.
    CrcSt { t0: Ps, t1: Ps, status: u8, fmt_ok: bool, gap: u32 },
    /// No CRC status start bit within 8 edges of a written block's end bit.
    NoCrcSt { t: Ps },
    /// The card's DAT1 changed level outside a data block it sends (an SDIO interrupt; in 1-bit mode DAT1 is the interrupt line at all times).
    Irq { t: Ps, low: bool },
    /// The card started holding DAT0 low (the first low sample).
    BusyStart { t: Ps },
    /// A busy period on DAT0 (card holds the line low): from the first low sample to the first high sample.
    Busy { t0: Ps, t1: Ps },
}

/// The sample of the bus a receiver takes at a rising edge.
#[derive(Clone, Copy, Debug, Default)]
pub struct Samp {
    pub cmd: bool,
    pub dat: u8,
    pub h_cmd_oe: bool,
    pub c_cmd_oe: bool,
    pub h_dat_oe: u8,
    pub c_dat_oe: u8,
}

#[derive(Clone, Debug)]
enum CmdSt {
    Idle,
    Collect { bits: Vec<bool> },
    /// Waiting for the response start bit; `n` = edges since the end bit.
    WaitResp { n: u32, idx: u8, kind: RespKind },
    Resp { bits: Vec<bool>, kind: RespKind, gap: u32, t0: Ps, idx: u8 },
}

#[derive(Clone, Debug)]
enum DatSt {
    Off,
    /// Looking for the start bit; `n` = edges since the reference.
    Wait { dir: Dir, len: usize, n: u32 },
    Collect { dir: Dir, len: usize, cycles: Vec<u8>, t0: Ps, gap: u32 },
    /// After a written block: the CRC status token.
    CrcSt { len: usize, n: u32, bits: Vec<bool>, t0: Ps, gap: u32 },
    /// Busy period on DAT0 (after a CRC status or an R1b response); `then` = what follows.
    Busy { t0: Ps, then: Option<(Dir, usize)> },
    /// The edge after a CRC status token: busy or the next block.
    PostCrc { len: usize },
    /// After an R1b response: busy may begin within two edges.
    RbWait { n: u32 },
}

pub struct Decoder {
    pub ctx: Ctx,
    prev_clk: bool,
    prev: Samp,
    cur: Samp,
    cmd: CmdSt,
    dat: DatSt,
    /// Rising edges seen.
    pub edges: u64,
    /// Time of the rising edge of the last evaluation that saw one.
    pub t_edge: Ps,
    /// The card holds DAT0 low since this time (a busy period in progress).
    pub busy_since: Option<Ps>,
    app: bool,
    pending_data: Option<(Dir, usize)>,
    last_len: Option<(Dir, usize)>,
    irq_low: bool,
}

impl Default for Decoder {
    fn default() -> Decoder {
        Decoder::new()
    }
}

/// The data transfer a command starts, if any (Physical Layer 9.10 Tables 4-24 to 4-33; SDIO 3.00 Section 5.3 for CMD53).
pub fn data_spec(ctx: &Ctx, idx: u8, app: bool, arg: u32) -> Option<(Dir, usize)> {
    match (idx, app) {
        (17 | 18 | 48 | 58 | 46, false) => Some((Dir::Rd, 512)),
        (24 | 25 | 49 | 59 | 47, false) => Some((Dir::Wr, 512)),
        (6, false) | (13, true) => Some((Dir::Rd, 64)),
        (19, false) => Some((Dir::Rd, 64)),
        (22, true) => Some((Dir::Rd, if ctx.sduc { 8 } else { 4 })),
        (51, true) => Some((Dir::Rd, 8)),
        (53, false) => {
            let f = ((arg >> 28) & 7) as usize;
            let count = (arg & 0x1ff) as usize;
            let len = if arg & (1 << 27) != 0 {
                usize::from(ctx.sdio_blk[f])
            } else if count == 0 {
                512
            } else {
                count
            };
            if len == 0 { None } else { Some((if arg & (1 << 31) != 0 { Dir::Wr } else { Dir::Rd }, len)) }
        }
        _ => None,
    }
}

/// The response format of a command index (SD memory commands of Physical Layer 9.10 Table 4-24 ff.; CMD5 / CMD52 / CMD53 of SDIO 3.00).
pub fn resp_kind(idx: u8, app: bool) -> RespKind {
    match (idx, app) {
        (0 | 4 | 15, false) => RespKind::None,
        (2 | 9 | 10, false) => RespKind::R2,
        (41, true) => RespKind::R3,
        (3, false) => RespKind::R6,
        (8, false) => RespKind::R7,
        (5, false) => RespKind::R4,
        (52 | 53, false) => RespKind::R5,
        (7 | 12 | 20 | 28 | 29 | 38 | 39 | 43, false) => RespKind::R1b,
        _ => RespKind::R1,
    }
}

impl Decoder {
    pub fn new() -> Decoder {
        Decoder {
            ctx: Ctx::default(),
            prev_clk: false,
            prev: Samp { cmd: true, dat: 0xf, ..Samp::default() },
            cur: Samp { cmd: true, dat: 0xf, ..Samp::default() },
            cmd: CmdSt::Idle,
            dat: DatSt::Off,
            edges: 0,
            t_edge: 0,
            busy_since: None,
            app: false,
            pending_data: None,
            last_len: None,
            irq_low: false,
        }
    }

    /// Feed one evaluation of the bus. Events are appended to `out`.
    pub fn eval(&mut self, t: Ps, bus: &Bus, h: &Drive, c: &Drive, out: &mut Vec<Ev>) {
        if bus.clk && !self.prev_clk {
            self.edge(t, out);
        }
        if !bus.clk {
            // the sample a rising edge uses: the last evaluation before it (clock low)
            self.prev = self.cur;
        }
        self.cur = Samp { cmd: bus.cmd, dat: bus.dat, h_cmd_oe: h.cmd_oe, c_cmd_oe: c.cmd_oe, h_dat_oe: h.dat_oe, c_dat_oe: c.dat_oe };
        self.prev_clk = bus.clk;
    }

    fn edge(&mut self, t: Ps, out: &mut Vec<Ev>) {
        self.edges += 1;
        self.t_edge = t;
        let s = self.prev;
        self.cmd_edge(t, &s, out);
        let skip = self.ctx.wide && matches!(self.dat, DatSt::Collect { dir: Dir::Rd, .. });
        // a card driving DAT2 / DAT3 as well sends data (start bit of a block), not an interrupt
        let card_dat1 = s.c_dat_oe & 0xe == 2 && s.dat & 2 == 0;
        if !skip && card_dat1 != self.irq_low {
            self.irq_low = card_dat1;
            out.push(Ev::Irq { t, low: card_dat1 });
        }
        self.dat_edge(t, &s, out);
    }

    fn cmd_edge(&mut self, t: Ps, s: &Samp, out: &mut Vec<Ev>) {
        match std::mem::replace(&mut self.cmd, CmdSt::Idle) {
            CmdSt::Idle => {
                if !s.cmd && s.h_cmd_oe {
                    self.cmd = CmdSt::Collect { bits: vec![false] };
                }
            }
            CmdSt::Collect { mut bits } => {
                bits.push(s.cmd);
                if bits.len() < 48 {
                    self.cmd = CmdSt::Collect { bits };
                    return;
                }
                let f = parse48(&bits);
                let app = self.app;
                self.app = f.idx == 55 && !app;
                out.push(Ev::Cmd { t, idx: f.idx, arg: f.arg, app, tx_ok: f.tx, end_ok: f.end, crc_ok: f.crc_ok });
                self.pending_data = data_spec(&self.ctx, f.idx, app, f.arg);
                if matches!(f.idx, 0 | 12 | 7) && !app {
                    self.dat_abort(t, out);
                }
                let kind = resp_kind(f.idx, app);
                if kind == RespKind::None {
                    if let Some(d) = self.pending_data.take() {
                        self.start_data(d);
                    }
                } else {
                    self.cmd = CmdSt::WaitResp { n: 0, idx: f.idx, kind };
                }
            }
            CmdSt::WaitResp { n, idx, kind } => {
                let n = n + 1;
                if !s.cmd && s.c_cmd_oe {
                    self.cmd = CmdSt::Resp { bits: vec![false], kind, gap: n, t0: t, idx };
                } else if n > 64 {
                    out.push(Ev::NoResp { t, idx });
                    self.pending_data = None;
                } else {
                    self.cmd = CmdSt::WaitResp { n, idx, kind };
                }
            }
            CmdSt::Resp { mut bits, kind, gap, t0, idx } => {
                bits.push(s.cmd);
                if bits.len() < kind.bits() {
                    self.cmd = CmdSt::Resp { bits, kind, gap, t0, idx };
                    return;
                }
                let (tx_ok, end_ok, crc_ok, ridx, arg, r2) = if kind == RespKind::R2 {
                    let r = parse136(&bits);
                    (!bits[1], bits[135], reg_crc_ok(r | 1), 0x3f, 0, r)
                } else {
                    let f = parse48(&bits);
                    (!f.tx, f.end, kind.fixed_crc() && f.crc == 0x7f || !kind.fixed_crc() && f.crc_ok, f.idx, f.arg, 0)
                };
                out.push(Ev::Resp { t0, t1: t, kind, idx: ridx, arg, r2, tx_ok, end_ok, crc_ok, gap });
                let _ = idx;
                if kind == RespKind::R1b {
                    self.dat = DatSt::RbWait { n: 0 };
                    if let Some(d) = self.pending_data.take() {
                        self.last_len = Some(d);
                    }
                } else if let Some(d) = self.pending_data.take() {
                    self.start_data(d);
                } else if matches!(self.dat, DatSt::Off) {
                    // a command without data: busy may follow the response (CMD22 must not, SDX-U5)
                    self.dat = DatSt::RbWait { n: 0 };
                }
            }
        }
    }

    fn start_data(&mut self, d: (Dir, usize)) {
        self.last_len = Some(d);
        self.dat = DatSt::Wait { dir: d.0, len: d.1, n: 0 };
    }

    fn dat_abort(&mut self, _t: Ps, _out: &mut [Ev]) {
        if matches!(self.dat, DatSt::Wait { .. }) {
            self.dat = DatSt::Off;
        }
    }

    fn dat_edge(&mut self, t: Ps, s: &Samp, out: &mut Vec<Ev>) {
        let wide = self.ctx.wide;
        let mask = if wide { 0xf } else { 1 };
        // busy tracking on DAT0 (the card drives it low)
        let card_low = s.c_dat_oe & 1 != 0 && s.dat & 1 == 0;
        match std::mem::replace(&mut self.dat, DatSt::Off) {
            DatSt::Off => {}
            DatSt::RbWait { n } => {
                if card_low {
                    out.push(Ev::BusyStart { t });
                    self.busy_since = Some(t);
                    self.dat = DatSt::Busy { t0: t, then: None };
                } else if n >= 1 {
                    self.dat = DatSt::Off;
                } else {
                    self.dat = DatSt::RbWait { n: n + 1 };
                }
            }
            DatSt::Busy { t0, then } => {
                if card_low {
                    self.dat = DatSt::Busy { t0, then };
                } else {
                    self.busy_since = None;
                    out.push(Ev::Busy { t0, t1: t });
                    self.dat = match then {
                        Some((d, l)) => DatSt::Wait { dir: d, len: l, n: 0 },
                        None => DatSt::Off,
                    };
                }
            }
            DatSt::Wait { dir, len, n } => {
                let n = n + 1;
                let start = match dir {
                    Dir::Rd => s.c_dat_oe & mask == mask && s.dat & mask == 0,
                    Dir::Wr => s.h_dat_oe & mask == mask && s.dat & mask == 0,
                };
                if start {
                    self.dat = DatSt::Collect { dir, len, cycles: vec![s.dat & mask], t0: t, gap: n };
                } else {
                    self.dat = DatSt::Wait { dir, len, n };
                }
            }
            DatSt::Collect { dir, len, mut cycles, t0, gap } => {
                cycles.push(s.dat & mask);
                let need = 1 + if wide { 2 * len } else { 8 * len } + 16 + 1;
                if cycles.len() < need {
                    self.dat = DatSt::Collect { dir, len, cycles, t0, gap };
                    return;
                }
                let (data, crc_ok, se_ok) = decode_block(&cycles, wide, len).expect("length checked");
                out.push(Ev::Block { t0, t1: t, dir, data, crc_ok, se_ok, gap });
                self.dat = match dir {
                    Dir::Wr => DatSt::CrcSt { len, n: 0, bits: Vec::new(), t0: 0, gap: 0 },
                    Dir::Rd => DatSt::Wait { dir, len, n: 0 },
                };
            }
            DatSt::CrcSt { len, n, mut bits, t0, gap } => {
                if bits.is_empty() {
                    let n = n + 1;
                    if card_low {
                        self.dat = DatSt::CrcSt { len, n, bits: vec![false], t0: t, gap: n };
                    } else if n >= 8 {
                        out.push(Ev::NoCrcSt { t });
                        self.dat = DatSt::Wait { dir: Dir::Wr, len, n: 0 };
                    } else {
                        self.dat = DatSt::CrcSt { len, n, bits, t0, gap };
                    }
                } else {
                    bits.push(s.dat & 1 != 0);
                    if bits.len() < 5 {
                        self.dat = DatSt::CrcSt { len, n, bits, t0, gap };
                    } else {
                        let status = (u8::from(bits[1]) << 2) | (u8::from(bits[2]) << 1) | u8::from(bits[3]);
                        out.push(Ev::CrcSt { t0, t1: t, status, fmt_ok: !bits[0] && bits[4], gap });
                        self.dat = DatSt::PostCrc { len };
                    }
                }
            }
            DatSt::PostCrc { len } => {
                // busy follows the end bit of the CRC status token at once (the next sample), or the next block may start
                self.dat = if card_low {
                    out.push(Ev::BusyStart { t });
                    self.busy_since = Some(t);
                    DatSt::Busy { t0: t, then: Some((Dir::Wr, len)) }
                } else {
                    DatSt::Wait { dir: Dir::Wr, len, n: 0 }
                };
            }
        }
    }
}
