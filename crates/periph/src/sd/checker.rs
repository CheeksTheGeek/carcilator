// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The SD bus protocol checker: a passive monitor on CLK, CMD and DAT0-3 (and the output enables of the host and the card, for the
//! contention, hold and output delay rules). Rules and sources: `docs/ref/sd/rules.md`, scope: `docs/ref/sd/README.md` ("Checker scope").
//!
//! It works on rising clock edges like the devices: it samples the bus at the edge (the values before any change of that instant), follows
//! the traffic (host command, card response, data blocks, CRC status, busy) and tracks the card state with Table 4-11. In SPI mode (CMD0
//! with DAT3 low) it follows the byte stream of DI (CMD) and DO (DAT0).

use super::cmds::timing::*;
use super::cmds::{CmdDef, Resp, SpiResp, State, lookup, next_state, status};
use super::crc::{Crc16, crc16, frame_crc7};
use super::mutation::{lim, rule_off};
use super::regs::{OCR_READY, crc_ok};
use super::rule::Rule;
use super::{Bus, Drive};
use crate::{Ps, Violation};

#[derive(Clone, Debug)]
pub struct CheckerCfg {
    /// Knows the layer 2.00 commands (CMD6, CMD8, CMD23).
    pub v2: bool,
    /// Minimum clock period outside card identification.
    pub fpp_period_ps: Ps,
    pub read_timeout_ps: Ps,
    pub write_timeout_ps: Ps,
    /// Check the identification phase rules (T6) from the start until the CSD was read.
    pub ident_rules: bool,
}

impl Default for CheckerCfg {
    fn default() -> CheckerCfg {
        CheckerCfg { v2: false, fpp_period_ps: FPP_MIN_PERIOD_PS, read_timeout_ps: READ_TIMEOUT_PS, write_timeout_ps: WRITE_TIMEOUT_PS, ident_rules: true }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Side {
    Host,
    Card,
}

struct Frame {
    owner: Side,
    bits: Vec<bool>,
    start_n: u64,
    len: usize,
}

#[derive(Clone)]
struct Pend {
    idx: u8,
    app: bool,
    is_acmd: bool,
    arg: u32,
    crc_ok: bool,
    def: Option<&'static CmdDef>,
    legal: bool,
    expect_resp: bool,
    resp: Resp,
    st_before: Option<State>,
    end_n: u64,
    resp_started: bool,
    resp_seen: bool,
    missing_reported: bool,
    ident: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Dir {
    Read,
    Write,
}

#[derive(Clone)]
struct DatExp {
    dir: Dir,
    len: usize,
    multi: bool,
    left: Option<u32>,
    idx: u8,
    app: bool,
    cmd_end_n: u64,
    cmd_end_t: Ps,
    resp_end_n: u64,
    first: bool,
}

struct DatRx {
    cycles: Vec<u8>,
    need: usize,
    start_n: u64,
    host: bool,
}

#[derive(Default)]
struct Chg {
    t: Option<Ps>,
    by_host: bool,
}

// ---------------------------------------------------------------------------------------------------------------- SPI mode state

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum HostSp {
    Idle,
    Cmd,
    WrWait,
    WrData,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum CardSp {
    Idle,
    AwaitR1,
    Extra,
    AwaitTok,
    Data,
    AwaitResp,
    BusyAfterR1,
    Busy,
    AfterStop,
}

struct SpiCtx {
    host: HostSp,
    card: CardSp,
    hbuf: Vec<u8>,
    cbuf: Vec<u8>,
    need: usize,
    slot: u64,
    // the command in flight
    idx: u8,
    app: bool,
    arg: u32,
    cmd_slot: u64,
    def: Option<&'static CmdDef>,
    legal: bool,
    expect_r1: bool,
    crc_bad_checked: bool,
    r1_waited: u32,
    extra_left: u32,
    r1: u8,
    r1_slot: u64,
    first_token: bool,
    reading: bool,
    read_len: usize,
    read_multi: bool,
    wr_multi: bool,
    wr_len: usize,
    wr_good: bool,
    wr_end_slot: u64,
    busy_t0: Option<Ps>,
    busy: bool,
    stop_slot: u64,
    idle: Option<bool>,
    crc_on: bool,
    saw_idle0: bool,
    rd_t0: Option<Ps>,
    resp_wait: u32,
    bits: u32,
    h_sh: u8,
    c_sh: u8,
    cs_prev_low: bool,
    r1_is_spi_entry: bool,
    ocr_wait: bool,
    is_acmd: bool,
    r1_ok: bool,
    left: Option<u32>,
    tok_bad: bool,
    hung: bool,
}

impl SpiCtx {
    fn new() -> SpiCtx {
        SpiCtx {
            host: HostSp::Idle,
            card: CardSp::Idle,
            hbuf: Vec::new(),
            cbuf: Vec::new(),
            need: 0,
            slot: 0,
            idx: 0,
            app: false,
            arg: 0,
            cmd_slot: 0,
            def: None,
            legal: false,
            expect_r1: false,
            crc_bad_checked: false,
            r1_waited: 0,
            extra_left: 0,
            r1: 0,
            r1_slot: 0,
            first_token: false,
            reading: false,
            read_len: 512,
            read_multi: false,
            wr_multi: false,
            wr_len: 512,
            wr_good: true,
            wr_end_slot: 0,
            busy_t0: None,
            busy: false,
            stop_slot: 0,
            idle: None,
            crc_on: false,
            saw_idle0: false,
            rd_t0: None,
            resp_wait: 0,
            bits: 0,
            h_sh: 0,
            c_sh: 0,
            cs_prev_low: false,
            r1_is_spi_entry: false,
            ocr_wait: false,
            is_acmd: false,
            r1_ok: false,
            left: None,
            tok_bad: false,
            hung: false,
        }
    }
}

pub struct Checker {
    cfg: CheckerCfg,
    v: Vec<Violation<Rule>>,
    prev: Bus,
    ph: Drive,
    pc: Drive,
    started: bool,
    n: u64,
    t_rise: Option<Ps>,
    t_fall: Option<Ps>,
    chg: [Chg; 5],
    // sd mode
    rx: Option<Frame>,
    pend: Option<Pend>,
    last_end: Option<(bool, u64)>,
    st: Option<State>,
    rca: Option<u16>,
    app_pending: bool,
    crc_owed: bool,
    ill_owed: bool,
    bus4: bool,
    blocklen: usize,
    ident: bool,
    ocr_window: Option<u32>,
    ocr_ready: bool,
    cmds_seen: u32,
    dat_exp: Option<DatExp>,
    dat_rx: Option<DatRx>,
    status_wait: Option<(u64, bool)>,
    status_rx: Option<(Vec<bool>, u64)>,
    busy_wait: Option<u64>,
    busy_since: Option<Ps>,
    busy_reported: bool,
    stop_watch: Option<u64>,
    stop_reported: bool,
    rd_t0: Option<Ps>,
    marker_n: u64,
    last_period: Option<Ps>,
    spi: bool,
    sp: SpiCtx,
    reported_edge: Vec<Rule>,
    edge_t: Ps,
    last_wr_good: bool,
    blk_count: Option<u32>,
}

impl Checker {
    pub fn new(cfg: CheckerCfg) -> Checker {
        Checker {
            cfg,
            v: Vec::new(),
            prev: Bus::default(),
            ph: Drive::default(),
            pc: Drive::default(),
            started: false,
            n: 0,
            t_rise: None,
            t_fall: None,
            chg: Default::default(),
            rx: None,
            pend: None,
            last_end: None,
            st: None,
            rca: None,
            app_pending: false,
            crc_owed: false,
            ill_owed: false,
            bus4: false,
            blocklen: 512,
            ident: true,
            ocr_window: None,
            ocr_ready: false,
            cmds_seen: 0,
            dat_exp: None,
            dat_rx: None,
            status_wait: None,
            status_rx: None,
            busy_wait: None,
            busy_since: None,
            busy_reported: false,
            stop_watch: None,
            stop_reported: false,
            rd_t0: None,
            marker_n: 0,
            last_period: None,
            spi: false,
            sp: SpiCtx::new(),
            reported_edge: Vec::new(),
            edge_t: 0,
            last_wr_good: true,
            blk_count: None,
        }
    }

    pub fn take_violations(&mut self) -> Vec<Violation<Rule>> {
        std::mem::take(&mut self.v)
    }

    fn rep(&mut self, rule: Rule, t: Ps, msg: String) {
        if rule_off(rule.id()) {
            return;
        }
        self.v.push(Violation { rule, t, msg });
    }

    /// Evaluate at time `t`: `bus` the resolved lines, `h` and `c` what the host and the card drive.
    pub fn eval(&mut self, t: Ps, bus: &Bus, h: &Drive, c: &Drive) {
        if !self.started {
            self.started = true;
            self.prev = *bus;
            self.ph = *h;
            self.pc = *c;
            return;
        }
        let (ph, pc, prev) = (self.ph, self.pc, self.prev);
        if bus.clk != prev.clk {
            if bus.clk {
                self.rising(t, &prev, &ph, &pc);
            } else {
                self.falling(t);
            }
        }
        self.line_changes(t, bus, h, c);
        self.time_watch(t);
        self.prev = *bus;
        self.ph = *h;
        self.pc = *c;
    }

    // ------------------------------------------------------------------------------------------------------------- clock and timing

    fn falling(&mut self, t: Ps) {
        if let Some(tr) = self.t_rise {
            let high = t - tr;
            if high < lim("twh", TWH_MIN_PS) {
                self.rep(Rule::Twh, t, format!("clock HIGH for {high} ps"));
            }
        }
        self.t_fall = Some(t);
    }

    fn line_changes(&mut self, t: Ps, bus: &Bus, h: &Drive, c: &Drive) {
        let prev = self.prev;
        for l in 0..5usize {
            let (now, was) = if l == 0 { (bus.cmd, prev.cmd) } else { ((bus.dat >> (l - 1)) & 1 != 0, (prev.dat >> (l - 1)) & 1 != 0) };
            if now == was {
                continue;
            }
            let oe = |d: &Drive| if l == 0 { d.cmd_oe } else { (d.dat_oe >> (l - 1)) & 1 != 0 };
            let host = oe(h) || oe(&self.ph);
            let card = oe(c) || oe(&self.pc);
            let by_host = host && !card;
            let by_card = card && !host;
            if by_host {
                if let Some(tr) = self.t_rise {
                    let dt = t - tr;
                    if dt < lim("tih", TIH_PS) {
                        self.rep(Rule::Tih, t, format!("host-driven line {l} changed {dt} ps after the clock edge"));
                    }
                }
            } else if by_card && let Some(tr) = self.t_rise {
                let dt = t - tr;
                let max = if self.ident { 50_000 } else { lim("todly", TODLY_MAX_PS) };
                if dt > max {
                    self.rep(Rule::Todly, t, format!("card-driven line {l} changed {dt} ps after the clock edge"));
                }
            }
            self.chg[l] = Chg { t: Some(t), by_host };
        }
    }

    fn time_watch(&mut self, t: Ps) {
        if let Some(t0) = self.rd_t0
            && t.saturating_sub(t0) > lim("read_timeout", self.cfg.read_timeout_ps)
        {
            self.rd_t0 = None;
            self.rep(Rule::ReadTimeout, t, "no read data within the time-out".into());
        }
        if let Some(t0) = self.sp.rd_t0
            && t.saturating_sub(t0) > lim("read_timeout", self.cfg.read_timeout_ps)
        {
            self.sp.rd_t0 = None;
            self.sp.hung = true;
            self.rep(Rule::SpiReadTimeout, t, "no read data token within the time-out".into());
        }
        if let Some(t0) = self.busy_since
            && !self.busy_reported
            && t.saturating_sub(t0) > lim("write_timeout", self.cfg.write_timeout_ps)
        {
            self.busy_reported = true;
            self.rep(Rule::BusyTimeout, t, "busy longer than the write time-out".into());
        }
        if let Some(t0) = self.sp.busy_t0
            && t.saturating_sub(t0) > lim("write_timeout", self.cfg.write_timeout_ps)
        {
            self.sp.busy_t0 = None;
            self.sp.hung = true;
            self.rep(Rule::SpiBusyTimeout, t, "busy longer than the write time-out".into());
        }
    }

    fn rising(&mut self, t: Ps, b: &Bus, h: &Drive, c: &Drive) {
        self.n += 1;
        self.edge_t = t;
        // clock width and period
        if let Some(tf) = self.t_fall {
            let low = t - tf;
            if low < lim("twl", TWL_MIN_PS) {
                self.rep(Rule::Twl, t, format!("clock LOW for {low} ps"));
            }
        }
        let mut stopped = false;
        if let Some(tr) = self.t_rise {
            let p = t - tr;
            let min = if self.ident && self.cfg.ident_rules { lim("fod_period", FOD_MIN_PERIOD_PS) } else { lim("fpp_period", self.cfg.fpp_period_ps) };
            if p < min {
                let rule = if self.ident && self.cfg.ident_rules { Rule::FreqOd } else { Rule::FreqPp };
                self.rep(rule, t, format!("clock period {p} ps"));
            }
            if let Some(lp) = self.last_period
                && p > 3 * lp
                && self.n - self.marker_n < u64::from(lim("clk8", u64::from(TRAILING_CLOCKS)) as u32)
                && self.marker_n > 0
            {
                stopped = true;
            }
            self.last_period = Some(p);
        }
        if stopped {
            self.rep(Rule::Clk8, t, format!("the clock stopped {} clocks after the end of a transaction", self.n - self.marker_n));
        }
        // setup of host-driven lines against this edge
        let tisu = lim("tisu", TISU_PS);
        let mut late = false;
        for l in 0..5usize {
            if let (Some(tc), true) = (self.chg[l].t, self.chg[l].by_host)
                && self.t_rise.is_none_or(|tr| tc > tr)
                && t - tc < tisu
            {
                late = true;
            }
        }
        if late {
            self.rep(Rule::Tisu, t, "a host-driven line changed less than tISU before the clock edge".into());
        }
        self.t_rise = Some(t);
        // contention and lanes
        if (h.cmd_oe && c.cmd_oe) || (h.dat_oe & c.dat_oe) != 0 {
            self.rep(Rule::Contention, t, "host and card drive the same line".into());
        }
        if !self.spi && !self.bus4 && ((h.dat_oe | c.dat_oe) & 0b0110) != 0 {
            self.rep(Rule::DatLanes, t, "DAT1 / DAT2 driven in 1-bit mode".into());
        }
        if self.spi {
            self.spi_edge(t, b, h, c);
        } else {
            self.sd_edge(t, b, h, c);
        }
    }

    // ------------------------------------------------------------------------------------------------------------- SD bus mode

    fn sd_edge(&mut self, t: Ps, b: &Bus, h: &Drive, c: &Drive) {
        self.cmd_edge(t, b, h, c);
        if self.spi {
            return;
        }
        self.dat_edge(t, b, h, c);
        // a missing response
        if let Some(p) = self.pend.as_mut()
            && p.expect_resp
            && !p.resp_seen
            && !p.resp_started
            && !p.missing_reported
            && self.n > p.end_n + u64::from(lim("ncr_max", u64::from(NCR_MAX))) + 1
        {
            p.missing_reported = true;
            let idx = p.idx;
            self.rep(Rule::MissingResponse, t, format!("no response to CMD{idx}"));
        }
    }

    fn cmd_edge(&mut self, t: Ps, b: &Bus, h: &Drive, c: &Drive) {
        if self.rx.is_none() {
            if !b.cmd {
                // a start bit: who drives it?
                let owner = if c.cmd_oe && !h.cmd_oe { Side::Card } else { Side::Host };
                let len = if owner == Side::Card && self.pend.as_ref().is_some_and(|p| p.resp == Resp::R2 && p.expect_resp && !p.resp_seen) { 136 } else { 48 };
                if owner == Side::Card
                    && let Some(p) = self.pend.as_mut()
                {
                    p.resp_started = true;
                }
                self.rx = Some(Frame { owner, bits: vec![false], start_n: self.n, len });
            }
            return;
        }
        let f = self.rx.as_mut().unwrap();
        f.bits.push(b.cmd);
        if f.bits.len() < f.len {
            return;
        }
        let f = self.rx.take().unwrap();
        match f.owner {
            Side::Host => self.host_frame(t, f, b),
            Side::Card => self.card_frame(t, f),
        }
    }

    fn host_frame(&mut self, t: Ps, f: Frame, b: &Bus) {
        let v = |lo: usize, n: usize| f.bits[lo..lo + n].iter().fold(0u64, |a, &x| (a << 1) | u64::from(x));
        if !f.bits[1] {
            self.rep(Rule::CmdTxBit, t, "transmitter bit of a command is 0".into());
        }
        let end = *f.bits.last().unwrap();
        if !end {
            self.rep(Rule::CmdEndBit, t, "end bit of a command is 0".into());
        }
        let idx = v(2, 6) as u8;
        let arg = v(8, 32) as u32;
        let crc = v(40, 7) as u8;
        let crc_good = frame_crc7(true, idx, arg) == crc;
        if !crc_good {
            self.rep(Rule::CmdCrc7, t, format!("CRC7 of CMD{idx} is {crc:02x}"));
        }
        // gaps
        match self.last_end {
            None => {
                let before = f.start_n - 1;
                if before < lim("powerup", u64::from(POWERUP_CLOCKS)) {
                    self.rep(Rule::PowerUpClocks, t, format!("{before} clocks before the first command"));
                }
            }
            Some((after_resp, e)) => {
                let gap = f.start_n - e - 1;
                if after_resp {
                    if gap < lim("nrc", u64::from(NRC_MIN)) {
                        self.rep(Rule::Nrc, t, format!("{gap} clocks between a response and the next command"));
                    }
                } else if gap < lim("ncc", u64::from(NCC_MIN)) {
                    self.rep(Rule::Ncc, t, format!("{gap} clocks between two commands"));
                }
            }
        }
        // the previous command had no response in time: close it
        self.pend = None;
        self.cmds_seen += 1;
        let end_n = self.n;
        // stop of a transfer
        self.dat_edge_cmd_hook(idx, end_n);
        let cs_low = b.dat & 8 == 0;
        self.track_cmd(t, idx, arg, crc_good && f.bits[1] && end, end_n, cs_low);
    }

    fn dat_edge_cmd_hook(&mut self, idx: u8, end_n: u64) {
        let app = self.app_pending;
        if idx == 12 && !app {
            if let Some(e) = &self.dat_exp
                && e.dir == Dir::Read
            {
                self.stop_watch = Some(end_n);
                self.stop_reported = false;
            }
            self.dat_exp = None;
            self.dat_rx = None;
            self.status_wait = None;
            self.status_rx = None;
            self.rd_t0 = None;
        }
    }

    #[allow(clippy::too_many_lines)]
    fn track_cmd(&mut self, t: Ps, idx: u8, arg: u32, crc_good: bool, end_n: u64, cs_low: bool) {
        let app_prefix = std::mem::take(&mut self.app_pending);
        let (def, is_acmd) = if app_prefix {
            match lookup(idx, true, self.cfg.v2) {
                Some(d) => (Some(d), true),
                None => (lookup(idx, false, self.cfg.v2), false),
            }
        } else {
            (lookup(idx, false, self.cfg.v2), false)
        };
        let mut p = Pend {
            idx,
            app: app_prefix,
            is_acmd,
            arg,
            crc_ok: crc_good,
            def,
            legal: false,
            expect_resp: false,
            resp: def.map_or(Resp::None, |d| d.resp),
            st_before: self.st,
            end_n,
            resp_started: false,
            resp_seen: false,
            missing_reported: false,
            ident: (idx == 2 && !is_acmd) || (idx == 41 && is_acmd),
        };
        self.marker_n = end_n;
        if idx == 0 && !is_acmd {
            // SD-PM 5.1.1: CMD0 with chip select LOW selects SPI mode
            self.st = Some(State::Idle);
            self.rca = None;
            self.bus4 = false;
            self.ocr_window = None;
            self.ocr_ready = false;
            self.dat_exp = None;
            self.dat_rx = None;
            self.busy_wait = None;
            self.busy_since = None;
            if crc_good && cs_low {
                self.enter_spi(t);
                self.pend = None;
                return;
            }
            p.legal = crc_good;
            p.expect_resp = false;
            p.resp = Resp::None;
            self.finish_track(p, crc_good);
            return;
        }
        if !crc_good {
            self.crc_owed = true;
            self.finish_track(p, false);
            return;
        }
        let Some(d) = def.filter(|d| d.supported) else {
            self.ill_owed = true;
            self.finish_track(p, false);
            return;
        };
        if self.st.is_none() {
            // not synchronised: the response rules do not apply
            self.finish_track(p, false);
            return;
        }
        let st = self.st.unwrap();
        let rca_known = self.rca;
        let own = |a: u32, r: Option<u16>| Some((a >> 16) as u16) == r.or(Some(0));
        let addressed = idx == 7 && !is_acmd && rca_known.is_some_and(|r| (arg >> 16) as u16 == r);
        let ignored = matches!((idx, is_acmd), (9 | 10 | 13 | 15 | 55, false)) && !own(arg, rca_known);
        if ignored {
            self.finish_track(p, false);
            return;
        }
        match next_state(idx, is_acmd, st, addressed) {
            None => {
                self.ill_owed = true;
                p.legal = false;
                self.finish_track(p, false);
            }
            Some(next) => {
                p.legal = true;
                p.expect_resp = d.resp != Resp::None && (idx != 7 || is_acmd || addressed);
                p.resp = d.resp;
                if !(is_acmd && idx == 41) {
                    self.st = Some(next);
                }
                if idx == 55 && !is_acmd {
                    self.app_pending = true;
                }
                // a read starts on DAT as soon as the command has ended (it may overlap the response)
                if let Some((Dir::Read, len, multi)) = self.data_kind(idx, is_acmd) {
                    let left = if idx == 18 { self.blk_count.take() } else { None };
                    self.dat_exp = Some(DatExp { dir: Dir::Read, len, multi, left, idx, app: is_acmd, cmd_end_n: end_n, cmd_end_t: t, resp_end_n: end_n, first: true });
                    self.rd_t0 = Some(t);
                }
                self.finish_track(p, true);
            }
        }
    }

    fn finish_track(&mut self, p: Pend, legal: bool) {
        let _ = legal;
        let no_resp_cmd = !p.expect_resp;
        let end_n = p.end_n;
        self.pend = Some(p);
        self.last_end = Some((false, end_n));
        if no_resp_cmd {
            // a command that is not answered: the gap to the next command is NCC
        }
    }

    fn enter_spi(&mut self, _t: Ps) {
        self.spi = true;
        self.sp = SpiCtx::new();
        self.sp.idle = Some(true);
        self.sp.card = CardSp::AwaitR1;
        self.sp.idx = 0;
        self.sp.expect_r1 = true;
        self.sp.legal = true;
        self.sp.r1_is_spi_entry = true;
        self.sp.def = lookup(0, false, self.cfg.v2);
        self.sp.slot = 0;
        self.sp.cmd_slot = 0;
        self.sp.bits = 0;
        self.sp.cs_prev_low = true;
        self.marker_n = self.n;
    }

    // ---- card response

    #[allow(clippy::too_many_lines)]
    fn card_frame(&mut self, t: Ps, f: Frame) {
        let v = |lo: usize, n: usize| f.bits[lo..lo + n].iter().fold(0u64, |a, &x| (a << 1) | u64::from(x));
        let end_n = self.n;
        self.marker_n = end_n;
        let Some(p) = self.pend.clone() else {
            self.rep(Rule::RespToIllegal, t, "a response without a command".into());
            self.last_end = Some((true, end_n));
            return;
        };
        if f.bits[1] {
            self.rep(Rule::RespTxBit, t, "transmission bit of a response is 1".into());
        }
        if !*f.bits.last().unwrap() {
            self.rep(Rule::RespEndBit, t, "end bit of a response is 0".into());
        }
        // an answer that should not exist
        if !p.expect_resp || p.resp_seen {
            let rule = if !p.crc_ok {
                Rule::RespToBadCrc
            } else if p.def.is_some_and(|d| d.resp == Resp::None) && p.legal {
                Rule::RespToNoRespCmd
            } else {
                Rule::RespToIllegal
            };
            self.rep(rule, t, format!("response to CMD{}", p.idx));
        }
        // delay
        let ncr = f.start_n.saturating_sub(p.end_n + 1);
        if p.ident && p.legal {
            if ncr != u64::from(lim("nid", u64::from(NID))) {
                self.rep(Rule::Ncr, t, format!("NID = {ncr}"));
            }
        } else if ncr < u64::from(lim("ncr_min", u64::from(NCR_MIN))) || ncr > u64::from(lim("ncr_max", u64::from(NCR_MAX))) {
            self.rep(Rule::Ncr, t, format!("NCR = {ncr}"));
        }
        let mut st_report = None;
        if f.len == 136 {
            let mut reg = 0u128;
            for &x in &f.bits[8..135] {
                reg = (reg << 1) | u128::from(x);
            }
            reg = (reg << 1) | 1;
            if !crc_ok(reg) {
                self.rep(Rule::RespCrc7, t, "CRC7 inside the CID / CSD".into());
            }
            if v(2, 6) != 0x3f {
                self.rep(Rule::RespIndex, t, "reserved field of an R2 is not 111111".into());
            }
            if p.idx == 9 && !p.is_acmd {
                self.ident = false;
            }
        } else {
            let idx = v(2, 6) as u8;
            let arg = v(8, 32) as u32;
            let crc = v(40, 7) as u8;
            let eff = if p.expect_resp { p.resp } else { Resp::R1 };
            match eff {
                Resp::R3 => {
                    if idx != 0x3f {
                        self.rep(Rule::RespIndex, t, "reserved field of an R3 is not 111111".into());
                    }
                    if crc != 0x7f {
                        self.rep(Rule::R3Fixed, t, format!("R3 CRC field {crc:02x}"));
                    }
                    self.check_ocr(t, arg, &p);
                }
                other => {
                    let want = match other {
                        Resp::R6 => 3,
                        Resp::R7 => 8,
                        _ => p.idx,
                    };
                    if idx != want {
                        self.rep(Rule::RespIndex, t, format!("response index {idx} for CMD{}", p.idx));
                    }
                    if frame_crc7(false, idx, arg) != crc {
                        self.rep(Rule::RespCrc7, t, "CRC7 of the response".into());
                    }
                    if matches!(other, Resp::R1 | Resp::R1b) {
                        st_report = Some(arg);
                    }
                    if other == Resp::R6 {
                        self.r6_checks(t, arg);
                    }
                }
            }
            if let Some(s) = st_report {
                self.r1_checks(t, s, &p);
            }
        }
        if let Some(pp) = self.pend.as_mut() {
            pp.resp_seen = true;
        }
        self.last_end = Some((true, end_n));
        // what follows the response
        if p.legal && p.resp == Resp::R1b {
            self.busy_wait = Some(end_n);
        }
        if let Some(s) = st_report {
            self.start_data(&p, s, end_n, t);
        }
    }

    fn r6_checks(&mut self, t: Ps, arg: u32) {
        let rca = (arg >> 16) as u16;
        if rca == 0 {
            self.rep(Rule::RcaNonZero, t, "RCA 0 published".into());
        }
        self.rca = Some(rca);
        let bits = arg as u16;
        self.owed_checks(t, bits & 0x8000 != 0, bits & 0x4000 != 0);
    }

    fn owed_checks(&mut self, t: Ps, crc_bit: bool, ill_bit: bool) {
        if self.crc_owed {
            if !crc_bit {
                self.rep(Rule::CrcErrorBit, t, "COM_CRC_ERROR not set after a command with a bad CRC".into());
            }
            self.crc_owed = false;
        }
        if self.ill_owed {
            if !ill_bit {
                self.rep(Rule::IllegalBit, t, "ILLEGAL_COMMAND not set after an illegal command".into());
            }
            self.ill_owed = false;
        }
    }

    fn r1_checks(&mut self, t: Ps, s: u32, p: &Pend) {
        if let (Some(b), Some(field)) = (p.st_before, State::from_code(status::state_field(s)))
            && b != State::Ina
            && field != b
        {
            self.rep(Rule::StateField, t, format!("CURRENT_STATE {field:?}, expected {b:?} before CMD{}", p.idx));
        }
        let want_app = (p.idx == 55 && !p.is_acmd) || p.is_acmd;
        if (s & status::APP_CMD != 0) != want_app {
            self.rep(Rule::AppCmdBit, t, format!("APP_CMD = {} in the response to CMD{}", s & status::APP_CMD != 0, p.idx));
        }
        self.owed_checks(t, s & status::COM_CRC_ERROR != 0, s & status::ILLEGAL_COMMAND != 0);
    }

    fn check_ocr(&mut self, t: Ps, ocr: u32, p: &Pend) {
        let window = ocr & 0x00ff_ffff;
        if let Some(w) = self.ocr_window {
            if w != window {
                self.rep(Rule::OcrConstant, t, "the voltage window of the OCR changed".into());
            }
        } else {
            self.ocr_window = Some(window);
        }
        let ready = ocr & OCR_READY != 0;
        if self.ocr_ready && !ready {
            self.rep(Rule::OcrConstant, t, "the OCR busy bit went back to busy".into());
        }
        self.ocr_ready |= ready;
        if p.legal && p.idx == 41 && p.is_acmd && ready {
            self.st = Some(State::Ready);
        }
    }

    /// After a response: the data phase that follows, or the state change of a data-less command.
    fn start_data(&mut self, p: &Pend, s: u32, end_n: u64, t: Ps) {
        if !p.legal {
            return;
        }
        if p.idx == 16 && !p.is_acmd && s & status::BLOCK_LEN_ERROR == 0 && p.arg > 0 && p.arg <= 512 {
            self.blocklen = p.arg as usize;
        }
        if p.idx == 6 && p.is_acmd {
            self.bus4 = p.arg & 3 == 2;
        }
        if p.idx == 23 && !p.is_acmd && self.cfg.v2 {
            self.blk_count = if p.arg & 0xffff == 0 { None } else { Some(p.arg & 0xffff) };
        }
        let errs = s & (status::OUT_OF_RANGE | status::ADDRESS_ERROR | status::BLOCK_LEN_ERROR | status::ERASE_SEQ_ERROR | status::ERASE_PARAM);
        if let Some((dir, len, multi)) = self.data_kind(p.idx, p.is_acmd) {
            if errs != 0 {
                // no data follows an error response: the card stays in (or is back in) the transfer state
                if self.st == Some(State::Data) || self.st == Some(State::Rcv) {
                    self.st = Some(State::Tran);
                }
                self.dat_exp = None;
                self.rd_t0 = None;
                return;
            }
            if dir == Dir::Write {
                let left = if p.idx == 25 { self.blk_count.take() } else { None };
                self.dat_exp = Some(DatExp { dir, len, multi, left, idx: p.idx, app: p.is_acmd, cmd_end_n: p.end_n, cmd_end_t: t, resp_end_n: end_n, first: true });
            } else if let Some(e) = self.dat_exp.as_mut() {
                e.resp_end_n = end_n;
            }
        }
    }

    /// The data phase of a command: direction, block length, multiple blocks (until CMD12).
    fn data_kind(&self, idx: u8, is_acmd: bool) -> Option<(Dir, usize, bool)> {
        match (idx, is_acmd) {
            (17, false) => Some((Dir::Read, self.blocklen, false)),
            (18, false) => Some((Dir::Read, self.blocklen, self.blk_count.is_none())),
            (30, false) => Some((Dir::Read, 4, false)),
            (13, true) => Some((Dir::Read, 64, false)),
            (22, true) => Some((Dir::Read, 4, false)),
            (51, true) => Some((Dir::Read, 8, false)),
            (6, false) if self.cfg.v2 => Some((Dir::Read, 64, false)),
            (24, false) => Some((Dir::Write, 512, false)),
            (25, false) => Some((Dir::Write, 512, self.blk_count.is_none())),
            (27, false) => Some((Dir::Write, 16, false)),
            _ => None,
        }
    }

    // ---- data lines

    fn dat_edge(&mut self, t: Ps, b: &Bus, h: &Drive, c: &Drive) {
        let wide = self.bus4;
        let mask = if wide { 0xf } else { 1 };
        // a read stream that should have stopped (SD-D11)
        if let Some(e) = self.stop_watch {
            if self.n >= e + u64::from(lim("stop_gap", 3)) && !self.stop_reported {
                if c.dat_oe & 1 != 0 && b.dat & mask != mask {
                    self.stop_reported = true;
                    self.rep(Rule::StopRead, t, "the card still sends data after CMD12".into());
                }
                if self.n > e + 40 {
                    self.stop_watch = None;
                }
            }
        }
        // busy after an R1b response / after the CRC status
        if let Some(e) = self.busy_wait {
            if self.n > e {
                if c.dat_oe & 1 != 0 && b.dat & 1 == 0 {
                    self.busy_wait = None;
                    self.busy_since = Some(t);
                    self.busy_reported = false;
                    self.marker_n = self.n;
                } else {
                    self.busy_wait = None;
                    self.busy_end();
                }
            }
        } else if self.busy_since.is_some() && b.dat & 1 != 0 {
            self.busy_since = None;
            self.busy_end();
        }
        // CRC status token (card, DAT0)
        if let Some((e, good)) = self.status_wait {
            let off = self.n - e;
            if c.dat_oe & 1 != 0 && b.dat & 1 == 0 && self.status_rx.is_none() && off >= 1 {
                let gap = off - 1;
                if gap != u64::from(lim("crcst_gap", 2)) {
                    self.rep(Rule::CrcStatusPos, t, format!("CRC status {gap} clocks after the data end bit"));
                }
                self.status_rx = Some((vec![false], self.n));
                self.status_wait = None;
            } else if off > 12 {
                self.status_wait = None;
            }
            let _ = good;
        } else if let Some((mut bits, sn)) = self.status_rx.take() {
            bits.push(b.dat & 1 != 0);
            if bits.len() < 5 {
                self.status_rx = Some((bits, sn));
            } else {
                let tok = (u8::from(bits[1]) << 2) | (u8::from(bits[2]) << 1) | u8::from(bits[3]);
                let good = self.last_wr_good;
                let want = if good { 0b010 } else { 0b101 };
                if tok != want || !bits[4] {
                    self.rep(Rule::CrcStatusValue, t, format!("CRC status {tok:03b}, expected {want:03b}"));
                }
                self.marker_n = self.n;
                if good {
                    // busy follows the status end bit
                    self.busy_wait = Some(self.n);
                    self.write_accepted();
                }
            }
        }
        // data blocks
        if let Some(mut rx) = self.dat_rx.take() {
            rx.cycles.push(b.dat & mask);
            if rx.cycles.len() < rx.need {
                self.dat_rx = Some(rx);
            } else {
                self.block_done(t, rx);
            }
            return;
        }
        let Some(exp) = self.dat_exp.clone() else {
            // no transfer expected: the host must not start a block
            if h.dat_oe & 1 != 0 && b.dat & 1 == 0 && self.busy_since.is_none() && self.status_rx.is_none() && !self.is_spi_entry_cs(b) {
                self.rep(Rule::HostDatIdle, t, "the host drives a start bit with no write expected".into());
            }
            return;
        };
        let need = if wide { exp.len * 2 + 16 + 1 } else { exp.len * 8 + 16 + 1 };
        match exp.dir {
            Dir::Read => {
                if c.dat_oe & 1 != 0 && b.dat & 1 == 0 {
                    // start of a read block
                    if wide && b.dat & 0xf != 0 {
                        self.rep(Rule::DatStart, t, "start bit not on all four DAT lines".into());
                    }
                    if exp.first {
                        let nac = self.n - exp.cmd_end_n - 1;
                        if nac < u64::from(lim("nac_min", u64::from(NAC_MIN))) {
                            self.rep(Rule::Nac, t, format!("NAC = {nac}"));
                        }
                    }
                    self.rd_t0 = None;
                    self.dat_rx = Some(DatRx { cycles: Vec::new(), need, start_n: self.n, host: false });
                    if let Some(e) = self.dat_exp.as_mut() {
                        e.first = false;
                    }
                }
            }
            Dir::Write => {
                if h.dat_oe & 1 != 0 && b.dat & 1 == 0 {
                    if self.busy_since.is_some() || self.status_rx.is_some() || (c.dat_oe & 1 != 0) {
                        self.rep(Rule::WriteWhileBusy, t, "the host starts a data block while DAT0 is busy".into());
                    }
                    if wide && b.dat & 0xf != 0 {
                        self.rep(Rule::DatStart, t, "start bit not on all four DAT lines".into());
                    }
                    if exp.first {
                        let nwr = self.n - exp.resp_end_n - 1;
                        if nwr < u64::from(lim("nwr_min", u64::from(NWR_MIN))) {
                            self.rep(Rule::Nwr, t, format!("NWR = {nwr}"));
                        }
                    }
                    self.dat_rx = Some(DatRx { cycles: Vec::new(), need, start_n: self.n, host: true });
                    if let Some(e) = self.dat_exp.as_mut() {
                        e.first = false;
                    }
                }
            }
        }
    }

    fn is_spi_entry_cs(&self, _b: &Bus) -> bool {
        false
    }

    fn block_done(&mut self, t: Ps, rx: DatRx) {
        let wide = self.bus4;
        let exp = self.dat_exp.clone();
        let len = exp.as_ref().map_or(512, |e| e.len);
        let n_data = if wide { len * 2 } else { len * 8 };
        let lanes = if wide { 4 } else { 1 };
        let mut lane = [Crc16::default(); 4];
        let mut got = [0u16; 4];
        let body = &rx.cycles;
        for &cy in &body[..n_data] {
            for (l, lc) in lane.iter_mut().enumerate().take(lanes) {
                lc.bit((cy >> l) & 1 != 0);
            }
        }
        for &cy in &body[n_data..n_data + 16] {
            for (l, g) in got.iter_mut().enumerate().take(lanes) {
                *g = (*g << 1) | u16::from((cy >> l) & 1);
            }
        }
        let all_ones = if wide { 0xf } else { 1 };
        let end_ok = body[n_data + 16] == all_ones;
        if !end_ok {
            self.rep(Rule::DatEnd, t, "end bit of a data block is not 1 on every lane".into());
        }
        let crc_good = (0..lanes).all(|l| lane[l].0 == got[l]);
        if !crc_good {
            self.rep(Rule::DatCrc16, t, "CRC16 of a data block".into());
        }
        self.marker_n = self.n;
        let Some(exp) = exp else { return };
        match exp.dir {
            Dir::Read => {
                let mut exp = exp;
                if let Some(n) = exp.left.as_mut() {
                    *n -= 1;
                    exp.multi = *n > 0;
                    if let Some(e) = self.dat_exp.as_mut() {
                        e.left = Some(*n);
                        e.multi = exp.multi;
                    }
                }
                if !exp.multi {
                    self.dat_exp = None;
                    if self.st == Some(State::Data) {
                        self.st = Some(State::Tran);
                    }
                    self.marker_n = self.n;
                }
            }
            Dir::Write => {
                self.last_wr_good = crc_good && end_ok;
                self.status_wait = Some((self.n, crc_good && end_ok));
                let _ = rx.host;
            }
        }
    }

    fn write_accepted(&mut self) {
        let Some(mut exp) = self.dat_exp.clone() else { return };
        if let Some(n) = exp.left.as_mut() {
            *n -= 1;
            exp.multi = *n > 0;
            if let Some(e) = self.dat_exp.as_mut() {
                e.left = Some(*n);
                e.multi = exp.multi;
            }
        }
        if !exp.multi {
            self.dat_exp = None;
            if self.st == Some(State::Rcv) {
                self.st = Some(State::Prg);
            }
        }
    }

    fn busy_end(&mut self) {
        match self.st {
            Some(State::Prg) => self.st = Some(State::Tran),
            Some(State::Dis) => self.st = Some(State::Stby),
            _ => {}
        }
        self.marker_n = self.n;
    }

    // ------------------------------------------------------------------------------------------------------------- SPI mode

    fn spi_edge(&mut self, t: Ps, b: &Bus, _h: &Drive, _c: &Drive) {
        if self.sp.hung {
            return;
        }
        let cs_low = b.dat & 8 == 0;
        if !cs_low {
            if self.sp.cs_prev_low && self.sp.bits % 8 != 0 {
                self.rep(Rule::SpiCsAligned, t, format!("chip select rose after {} clocks", self.sp.bits));
            }
            self.sp.cs_prev_low = false;
            self.sp.bits = 0;
            // a deselected card does not shift; the byte machines restart at the next select
            self.sp.hbuf.clear();
            if self.sp.host != HostSp::WrWait {
                self.sp.host = HostSp::Idle;
            }
            return;
        }
        if !self.sp.cs_prev_low {
            self.sp.bits = 0;
        }
        self.sp.cs_prev_low = true;
        self.sp.h_sh = (self.sp.h_sh << 1) | u8::from(b.cmd);
        self.sp.c_sh = (self.sp.c_sh << 1) | (b.dat & 1);
        self.sp.bits += 1;
        if self.sp.bits % 8 == 0 {
            let (hb, cb) = (self.sp.h_sh, self.sp.c_sh);
            self.sp.slot += 1;
            self.spi_slot(t, hb, cb);
        }
    }

    fn spi_slot(&mut self, t: Ps, hb: u8, cb: u8) {
        // marker for the clock rule
        self.marker_n = self.n;
        // busy as the host starts a byte: the card byte of the previous slot
        let busy_now = self.sp.busy;
        self.spi_host(t, hb, busy_now);
        self.spi_card(t, cb);
    }

    fn spi_host(&mut self, t: Ps, hb: u8, busy_now: bool) {
        let slot = self.sp.slot;
        match self.sp.host {
            HostSp::Idle => {
                if hb == 0xff {
                    return;
                }
                if self.sp.host_expects_token() {
                    return;
                }
                if hb & 0xc0 != 0x40 {
                    self.rep(Rule::SpiCmdStart, t, format!("command byte {hb:02x}"));
                    return;
                }
                if busy_now || self.sp.busy {
                    self.rep(Rule::SpiCmdWhileBusy, t, "a command while the card holds DO low".into());
                }
                self.sp.hbuf = vec![hb];
                self.sp.host = HostSp::Cmd;
            }
            HostSp::Cmd => {
                self.sp.hbuf.push(hb);
                if self.sp.hbuf.len() == 6 {
                    let buf = std::mem::take(&mut self.sp.hbuf);
                    self.sp.host = HostSp::Idle;
                    self.spi_cmd_done(t, &buf, slot);
                }
            }
            HostSp::WrWait => {
                if hb == 0xff {
                    return;
                }
                if hb & 0xc0 == 0x40 && !self.sp.busy {
                    // a command instead of the data token: the write is over
                    self.sp.host = HostSp::Idle;
                    self.spi_host(t, hb, busy_now);
                    return;
                }
                if hb & 0xc0 == 0x40 {
                    // a command while the card is busy
                    self.rep(Rule::SpiCmdWhileBusy, t, "a command while the card holds DO low".into());
                    self.sp.hbuf = vec![hb];
                    self.sp.host = HostSp::Cmd;
                    return;
                }
                let want = if self.sp.wr_multi { 0xfc } else { 0xfe };
                if self.sp.first_token {
                    let nwr = slot - self.sp.r1_slot - 1;
                    if nwr < u64::from(lim("spi_nwr_min", u64::from(SPI_NWR_MIN))) {
                        self.rep(Rule::SpiNwr, t, format!("NWR = {nwr} bytes"));
                    }
                    self.sp.first_token = false;
                }
                if hb == 0xfd && self.sp.wr_multi {
                    self.sp.stop_slot = slot;
                    self.sp.host = HostSp::Idle;
                    self.sp.card = CardSp::AfterStop;
                    self.sp.busy = false;
                    return;
                }
                self.sp.tok_bad = hb != want;
                if hb != want {
                    self.rep(Rule::SpiWriteToken, t, format!("write token {hb:02x}, expected {want:02x}"));
                }
                self.sp.hbuf.clear();
                self.sp.need = self.sp.wr_len + 2;
                self.sp.host = HostSp::WrData;
            }
            HostSp::WrData => {
                self.sp.hbuf.push(hb);
                if self.sp.hbuf.len() == self.sp.need {
                    let len = self.sp.wr_len;
                    let crc = u16::from_be_bytes([self.sp.hbuf[len], self.sp.hbuf[len + 1]]);
                    self.sp.wr_good = crc16(&self.sp.hbuf[..len]) == crc;
                    self.sp.wr_end_slot = slot;
                    self.sp.card = CardSp::AwaitResp;
                    self.sp.resp_wait = 0;
                    self.sp.host = if self.sp.wr_multi { HostSp::WrWait } else { HostSp::Idle };
                    self.sp.hbuf.clear();
                }
            }
        }
    }

    fn spi_cmd_done(&mut self, t: Ps, buf: &[u8], slot: u64) {
        let idx = buf[0] & 0x3f;
        let arg = u32::from_be_bytes([buf[1], buf[2], buf[3], buf[4]]);
        let crc = buf[5] >> 1;
        if buf[5] & 1 == 0 {
            self.rep(Rule::SpiCmdEnd, t, "end bit of the CRC byte is 0".into());
        }
        let app = self.sp.app;
        let good = frame_crc7(true, idx, arg) == crc;
        let crc_needed = idx == 0 || (idx == 8 && self.cfg.v2) || self.sp.crc_on;
        if !good && crc_needed {
            self.rep(Rule::SpiCmdCrc, t, format!("CRC7 of CMD{idx}"));
        }
        let (def, is_acmd) = if app {
            match lookup(idx, true, self.cfg.v2) {
                Some(d) => (Some(d), true),
                None => (lookup(idx, false, self.cfg.v2), false),
            }
        } else {
            (lookup(idx, false, self.cfg.v2), false)
        };
        // commands during a read
        if self.sp.reading && !(idx == 12 && !is_acmd) {
            self.rep(Rule::SpiCmdWhileRead, t, format!("CMD{idx} during a read"));
            // the card's answer is mixed into the data stream (SD-PM 5.1.9.1): the checker gives the stream up
            self.sp.reading = false;
            self.sp.card = CardSp::Idle;
            self.sp.rd_t0 = None;
            self.sp.host = HostSp::Idle;
            return;
        }
        // idle state
        if self.sp.idle == Some(true) && !matches!((idx, is_acmd), (0 | 1 | 8 | 55 | 58 | 59, false) | (41, true)) {
            self.rep(Rule::SpiIdleCommands, t, format!("CMD{idx} in the idle state"));
        }
        if idx == 12 && !is_acmd {
            // the card leaves the read stream
            self.sp.reading = false;
            self.sp.rd_t0 = None;
        }
        self.sp.idx = idx;
        self.sp.arg = arg;
        self.sp.cmd_slot = slot;
        self.sp.def = def;
        self.sp.legal = def.is_some_and(|d| d.supported && d.spi.is_some());
        self.sp.expect_r1 = true;
        self.sp.crc_bad_checked = !good && crc_needed;
        self.sp.card = CardSp::AwaitR1;
        self.sp.r1_waited = 0;
        self.sp.r1_is_spi_entry = false;
        self.sp.cs_prev_low = true;
        self.sp.app = idx == 55 && !is_acmd;
        self.sp.ocr_wait = idx == 58 && !is_acmd;
        self.sp.wr_len = 512;
        self.sp.is_acmd = is_acmd;
        let _ = (app, t);
    }

    fn spi_card(&mut self, t: Ps, cb: u8) {
        let slot = self.sp.slot;
        match self.sp.card {
            CardSp::Idle => {
                if cb == 0x00 && self.sp.busy_t0.is_some() {
                    self.sp.busy = true;
                }
            }
            CardSp::AwaitR1 => {
                if slot <= self.sp.cmd_slot {
                    return;
                }
                if cb == 0xff {
                    self.sp.r1_waited += 1;
                    if self.sp.r1_waited == lim("spi_ncr_max", u64::from(SPI_NCR_MAX)) as u32 + 1 {
                        let rule = if self.sp.r1_is_spi_entry { Rule::SpiEntry } else { Rule::SpiNcr };
                        self.rep(rule, t, "no R1 within NCR".into());
                    }
                    if self.sp.r1_waited > 64 {
                        self.sp.card = CardSp::Idle;
                    }
                    return;
                }
                self.spi_r1(t, cb);
            }
            CardSp::Extra => {
                self.sp.cbuf.push(cb);
                self.sp.extra_left -= 1;
                if self.sp.extra_left == 0 {
                    if self.sp.ocr_wait {
                        let ocr = u32::from_be_bytes([self.sp.cbuf[0], self.sp.cbuf[1], self.sp.cbuf[2], self.sp.cbuf[3]]);
                        let ready = ocr & OCR_READY != 0;
                        let idle = self.sp.r1 & 1 != 0;
                        if ready == idle {
                            self.rep(Rule::SpiOcrReady, t, format!("OCR bit 31 = {ready} with idle = {idle}"));
                        }
                    }
                    self.spi_after_resp(t);
                }
            }
            CardSp::AwaitTok => {
                if cb == 0xff {
                    return;
                }
                self.sp.rd_t0 = None;
                if cb == 0xfe {
                    self.sp.cbuf.clear();
                    self.sp.need = self.sp.read_len + 2;
                    self.sp.card = CardSp::Data;
                } else if cb & 0xe0 == 0 && cb != 0 {
                    // data error token: the read failed, no block follows
                    self.sp.reading = false;
                    self.sp.card = CardSp::Idle;
                } else {
                    self.rep(Rule::SpiToken, t, format!("read data token {cb:02x}"));
                    self.sp.reading = false;
                    self.sp.card = CardSp::Idle;
                }
            }
            CardSp::Data => {
                self.sp.cbuf.push(cb);
                if self.sp.cbuf.len() == self.sp.need {
                    let len = self.sp.read_len;
                    let crc = u16::from_be_bytes([self.sp.cbuf[len], self.sp.cbuf[len + 1]]);
                    if self.sp.crc_on && crc16(&self.sp.cbuf[..len]) != crc {
                        self.rep(Rule::SpiReadCrc, t, "CRC16 of a read block".into());
                    }
                    self.sp.cbuf.clear();
                    if let Some(n) = self.sp.left.as_mut() {
                        *n -= 1;
                        self.sp.read_multi = *n > 0;
                    }
                    if self.sp.read_multi {
                        self.sp.card = CardSp::AwaitTok;
                    } else {
                        self.sp.reading = false;
                        self.sp.card = CardSp::Idle;
                    }
                }
            }
            CardSp::AwaitResp if self.sp.tok_bad => {
                // the card was not given a proper start token: what it answers is not specified
                if cb != 0xff {
                    self.sp.card = CardSp::Idle;
                }
            }
            CardSp::AwaitResp => {
                if cb == 0xff {
                    self.sp.resp_wait += 1;
                    if self.sp.resp_wait > 8 {
                        if !self.sp.tok_bad {
                            self.rep(Rule::SpiDataResp, t, "no data response token".into());
                        }
                        self.sp.card = CardSp::Idle;
                    }
                    return;
                }
                let fmt_ok = cb & 0x11 == 0x01 && matches!((cb >> 1) & 7, 2 | 5 | 6);
                if !fmt_ok {
                    self.rep(Rule::SpiDataResp, t, format!("data response {cb:02x}"));
                } else if self.sp.crc_on {
                    let want = if self.sp.wr_good { 2 } else { 5 };
                    if (cb >> 1) & 7 != want && (cb >> 1) & 7 != 6 {
                        self.rep(Rule::SpiDataRespValue, t, format!("data response {cb:02x} for a block with CRC ok = {}", self.sp.wr_good));
                    }
                }
                if (cb >> 1) & 7 == 2 {
                    self.sp.card = CardSp::BusyAfterR1;
                    self.sp.busy_t0 = None;
                } else {
                    self.sp.card = CardSp::Idle;
                }
            }
            CardSp::BusyAfterR1 | CardSp::Busy => {
                if cb == 0x00 {
                    if self.sp.busy_t0.is_none() {
                        self.sp.busy_t0 = Some(t);
                    }
                    self.sp.busy = true;
                    self.sp.card = CardSp::Busy;
                } else {
                    self.sp.busy = false;
                    self.sp.busy_t0 = None;
                    self.sp.card = CardSp::Idle;
                    let _ = slot;
                }
            }
            CardSp::AfterStop => {
                let k = slot - self.sp.stop_slot;
                if cb == 0x00 {
                    if k > 1 + lim("spi_nbr_max", u64::from(SPI_NBR_MAX)) {
                        self.rep(Rule::SpiNbr, t, format!("busy started {k} bytes after the stop token"));
                    }
                    self.sp.busy = true;
                    self.sp.busy_t0 = Some(t);
                    self.sp.card = CardSp::Busy;
                } else if k > 8 {
                    self.sp.card = CardSp::Idle;
                }
            }
        }
    }

    fn spi_r1(&mut self, t: Ps, cb: u8) {
        self.sp.r1 = cb;
        self.sp.r1_slot = self.sp.slot;
        if cb & 0x80 != 0 {
            self.rep(Rule::SpiR1Msb, t, format!("R1 = {cb:02x}"));
        }
        let idx = self.sp.idx;
        // entry into SPI mode
        // the idle bit
        let idle = cb & 1 != 0;
        if idx == 0 && !self.sp.app_cmd_flag() {
            if !idle {
                self.rep(Rule::SpiIdleBit, t, "R1 of CMD0 has the idle bit clear".into());
            }
            self.sp.idle = Some(true);
            self.sp.saw_idle0 = false;
            self.sp.crc_on = false;
        } else {
            if self.sp.saw_idle0 && idle {
                self.rep(Rule::SpiIdleBit, t, "the idle bit is set again without CMD0".into());
            }
            if !idle {
                self.sp.saw_idle0 = true;
            }
            self.sp.idle = Some(idle);
        }
        if !self.sp.legal && cb & 4 == 0 {
            self.rep(Rule::SpiIllegalFlag, t, format!("CMD{idx} not supported in SPI mode but R1 = {cb:02x}"));
        }
        if self.sp.crc_bad_checked && cb & 8 == 0 {
            self.rep(Rule::SpiRejectsBadCrc, t, "a command with a bad CRC was not rejected".into());
        }
        if idx == 59 && cb & 0x4c == 0 && !self.sp.app_cmd_flag() {
            self.sp.crc_on = self.sp.arg & 1 != 0;
        }
        self.sp.r1_ok = cb & 0x7e == 0;
        if !idle && matches!(idx, 1 | 41) {
            self.ident = false;
        }
        let extra = match self.sp.def.and_then(|d| d.spi) {
            Some(SpiResp::R2) if self.sp.legal => 1,
            Some(SpiResp::R3 | SpiResp::R7) if self.sp.legal => 4,
            _ => 0,
        };
        self.sp.cbuf.clear();
        if extra > 0 {
            self.sp.extra_left = extra;
            self.sp.card = CardSp::Extra;
        } else {
            self.spi_after_resp(t);
        }
    }

    fn spi_after_resp(&mut self, t: Ps) {
        let idx = self.sp.idx;
        let is_acmd = self.sp.is_acmd;
        self.sp.card = CardSp::Idle;
        if !self.sp.legal || !self.sp.r1_ok {
            return;
        }
        let read = matches!((idx, is_acmd), (9 | 10 | 17 | 18 | 30, false) | (13 | 22 | 51, true)) || (idx == 6 && !is_acmd && self.cfg.v2);
        let write = matches!((idx, is_acmd), (24 | 25 | 27, false));
        if read {
            self.sp.reading = true;
            self.sp.left = if idx == 18 && !is_acmd { self.blk_count.take() } else { None };
            self.sp.read_multi = idx == 18 && !is_acmd && self.sp.left.is_none();
            self.sp.read_len = match (idx, is_acmd) {
                (9 | 10, false) => 16,
                (30, false) | (22, true) => 4,
                (51, true) => 8,
                (13, true) | (6, false) => 64,
                _ => self.blocklen,
            };
            self.sp.card = CardSp::AwaitTok;
            self.sp.rd_t0 = Some(t);
        } else if write {
            self.sp.host = HostSp::WrWait;
            self.sp.wr_multi = idx == 25;
            self.sp.wr_len = if idx == 27 { 16 } else { 512 };
            self.sp.first_token = true;
        } else if self.sp.def.is_some_and(|d| d.spi == Some(SpiResp::R1b)) {
            self.sp.card = CardSp::BusyAfterR1;
        }
        if idx == 16 && !is_acmd && self.sp.arg > 0 && self.sp.arg <= 512 {
            self.blocklen = self.sp.arg as usize;
        }
        if idx == 23 && !is_acmd && self.cfg.v2 {
            self.blk_count = if self.sp.arg & 0xffff == 0 { None } else { Some(self.sp.arg & 0xffff) };
        }
        let _ = t;
    }
}

impl SpiCtx {
    /// Is the host in the middle of a write that expects a data token (so that a byte other than FF is a token and not a command)?
    fn host_expects_token(&self) -> bool {
        false
    }
    fn app_cmd_flag(&self) -> bool {
        self.is_acmd
    }
}
