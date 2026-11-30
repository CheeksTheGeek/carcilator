// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Host scripts: the initialisation sequence (SD bus and SPI mode), a read / write / erase / register test with a scoreboard, and a
//! FAT file reader. A script is a state machine over the outcomes of the previous steps (`host::Script`).

use super::cmds::status;
use super::fat::{self, Kind};
use super::host::{Outcome, Script, Step};
use super::regs::{Cid, OCR_CCS, OCR_READY, OCR_WINDOW, Scr, SdStatus};
use std::collections::VecDeque;

/// What the host does and what it learned about the card.
#[derive(Clone, Debug, Default)]
pub struct Opts {
    pub spi: bool,
    /// Send CMD8 (a layer 2.00 host) and ACMD41 with HCS.
    pub v2: bool,
    pub bus4: bool,
    /// SPI: turn CRC protection on (CMD59) after the initialisation.
    pub crc_on: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Tag {
    Plain,
    Cmd0,
    If,
    Acmd41,
    Cid,
    Rca,
    Csd,
    Ocr,
}

pub struct InitScript {
    pub opts: Opts,
    q: VecDeque<(Step, Tag)>,
    pending: Tag,
    polls: u32,
    pub rca: u16,
    pub csd: u128,
    pub cid: u128,
    pub ocr: u32,
    pub high_capacity: bool,
    pub v2_card: bool,
    pub problems: Vec<String>,
}

fn cmd(idx: u8, arg: u32) -> Step {
    Step::Cmd { idx, arg, app: false, cs: false }
}

fn acmd(idx: u8, arg: u32) -> Step {
    Step::Cmd { idx, arg, app: true, cs: false }
}

impl InitScript {
    pub fn new(opts: Opts) -> InitScript {
        let mut q = VecDeque::new();
        q.push_back((Step::Cmd { idx: 0, arg: 0, app: false, cs: opts.spi }, Tag::Cmd0));
        if opts.v2 {
            q.push_back((cmd(8, 0x1aa), Tag::If));
        } else {
            q.push_back((cmd(55, 0), Tag::Plain));
            q.push_back((acmd(41, OCR_WINDOW), Tag::Acmd41));
        }
        InitScript { opts, q, pending: Tag::Plain, polls: 0, rca: 0, csd: 0, cid: 0, ocr: 0, high_capacity: false, v2_card: false, problems: Vec::new() }
    }

    fn acmd41_arg(&self) -> u32 {
        OCR_WINDOW | if self.opts.v2 { super::regs::ACMD41_HCS } else { 0 }
    }

    fn digest(&mut self, o: &Outcome) {
        let spi = self.opts.spi;
        if o.timeout && self.pending != Tag::If {
            self.problems.push(format!("CMD{} timed out", o.idx));
            self.q.clear();
            return;
        }
        match self.pending {
            Tag::Plain => {}
            Tag::Cmd0 => {
                if spi && o.r1() != 0x01 {
                    self.problems.push(format!("CMD0 in SPI mode answered {:02x}", o.r1()));
                }
            }
            Tag::If => {
                // a layer 1.01 card does not answer (SD bus) or answers illegal command (SPI)
                let echo = if spi { o.spi_arg() } else { o.arg };
                self.v2_card = !o.timeout && echo & 0xfff == 0x1aa && (!spi || o.r1() & 4 == 0);
                if !o.timeout && !self.v2_card && !spi {
                    self.problems.push(format!("CMD8 echo {:03x}", echo & 0xfff));
                }
                self.q.push_back((cmd(55, 0), Tag::Plain));
                let arg = if self.v2_card { self.acmd41_arg() } else { OCR_WINDOW };
                self.q.push_back((acmd(41, arg), Tag::Acmd41));
            }
            Tag::Acmd41 => {
                let ready = if spi { o.r1() == 0 } else { o.arg & OCR_READY != 0 };
                if !ready {
                    self.polls += 1;
                    if self.polls > 200 {
                        self.problems.push("the card never became ready".into());
                        self.q.clear();
                        return;
                    }
                    self.q.push_back((cmd(55, 0), Tag::Plain));
                    let arg = if self.v2_card { self.acmd41_arg() } else { OCR_WINDOW };
                    self.q.push_back((acmd(41, arg), Tag::Acmd41));
                } else if spi {
                    self.q.push_back((cmd(58, 0), Tag::Ocr));
                } else {
                    self.ocr = o.arg;
                    self.high_capacity = o.arg & OCR_CCS != 0;
                    self.q.push_back((cmd(2, 0), Tag::Cid));
                }
            }
            Tag::Cid => {
                self.cid = o.reg;
                if !o.reg_ok {
                    self.problems.push("CID CRC7".into());
                }
                self.q.push_back((cmd(3, 0), Tag::Rca));
            }
            Tag::Rca => {
                self.rca = (o.arg >> 16) as u16;
                if self.rca == 0 {
                    self.problems.push("RCA 0".into());
                }
                self.q.push_back((cmd(9, u32::from(self.rca) << 16), Tag::Csd));
            }
            Tag::Csd => {
                self.csd = o.reg;
                if !o.reg_ok {
                    self.problems.push("CSD CRC7".into());
                }
                let rca = u32::from(self.rca) << 16;
                self.q.push_back((Step::FastClock(true), Tag::Plain));
                self.q.push_back((cmd(7, rca), Tag::Plain));
                if self.opts.bus4 {
                    self.q.push_back((cmd(55, rca), Tag::Plain));
                    self.q.push_back((acmd(6, 2), Tag::Plain));
                    self.q.push_back((Step::Bus4(true), Tag::Plain));
                }
                if !self.high_capacity {
                    self.q.push_back((cmd(16, 512), Tag::Plain));
                }
            }
            Tag::Ocr => {
                self.ocr = o.spi_arg();
                self.high_capacity = self.ocr & OCR_CCS != 0;
                if self.ocr & OCR_READY == 0 {
                    self.problems.push("OCR power-up bit not set after the card left idle".into());
                }
                if self.opts.crc_on {
                    self.q.push_back((cmd(59, 1), Tag::Plain));
                }
                self.q.push_back((Step::FastClock(true), Tag::Plain));
                if !self.high_capacity {
                    self.q.push_back((cmd(16, 512), Tag::Plain));
                }
            }
        }
    }
}

impl Script for InitScript {
    fn next(&mut self, last: Option<&Outcome>) -> Option<Step> {
        if let Some(o) = last {
            // SPI: the first command is CMD0 with chip select low; later R1 errors other than idle are problems
            self.digest(o);
        }
        let (s, t) = self.q.pop_front()?;
        self.pending = t;
        Some(s)
    }
    fn problems(&self) -> Vec<String> {
        self.problems.clone()
    }
}

// ---------------------------------------------------------------------------------------------------------------------------

/// A script followed by another one.
pub struct Chain {
    pub first: Box<dyn Script>,
    pub then: Box<dyn Script>,
    switched: bool,
}

impl Chain {
    pub fn new(first: Box<dyn Script>, then: Box<dyn Script>) -> Chain {
        Chain { first, then, switched: false }
    }
}

impl Script for Chain {
    fn next(&mut self, last: Option<&Outcome>) -> Option<Step> {
        if !self.switched {
            let s = self.first.next(last);
            if !self.first.problems().is_empty() {
                // the initialisation failed: nothing else can work
                return None;
            }
            if let Some(s) = s {
                return Some(s);
            }
            self.switched = true;
            return self.then.next(None);
        }
        self.then.next(last)
    }
    fn problems(&self) -> Vec<String> {
        let mut p = self.first.problems();
        p.extend(self.then.problems());
        p
    }
}

/// A fixed list of steps.
pub struct Seq {
    q: VecDeque<Step>,
}

impl Seq {
    pub fn new(steps: Vec<Step>) -> Seq {
        Seq { q: steps.into() }
    }
}

impl Script for Seq {
    fn next(&mut self, _last: Option<&Outcome>) -> Option<Step> {
        self.q.pop_front()
    }
}

// ---------------------------------------------------------------------------------------------------------------------------

#[derive(Clone, Debug)]
enum Exp {
    None,
    /// R1 / SPI R1 without error bits.
    Ok,
    Read(Vec<u8>),
    Wr(usize),
    Zero(usize),
    Cid(u128),
    Scr(bool),
    Ssr(bool),
    NumWr(u32),
    /// The command must be answered with these status bits set (SD bus: card status, SPI: R1 bits).
    Err(u32),
    /// An illegal command on the SD bus: no response at all.
    Silent,
}

/// Read / write / erase / register scoreboard test over the first blocks of the card.
pub struct RwScript {
    spi: bool,
    hc: bool,
    q: VecDeque<(Step, Exp)>,
    pending: Exp,
    problems: Vec<String>,
    pub checked: u32,
}

impl RwScript {
    /// `init`: the finished initialisation (RCA, CID, capability); `base`: first test block; `v2`: also CMD6 and CMD23.
    pub fn new(init: &InitScript, base: u32, v2: bool) -> RwScript {
        let spi = init.opts.spi;
        let hc = init.high_capacity;
        let a = |b: u32| if hc { b } else { b * 512 };
        let rca = u32::from(init.rca) << 16;
        let mut q: VecDeque<(Step, Exp)> = VecDeque::new();
        let d4 = fat::pattern(3, 2048);
        let d1 = fat::pattern(9, 512);
        let rd = |idx: u8, arg: u32, len: usize, blocks: u32, stop: bool| Step::Read { idx, arg, app: false, len, blocks, stop };
        let wr = |idx: u8, arg: u32, data: Vec<u8>, stop: bool| Step::Write { idx, arg, data, blk: 512, stop };
        // multiple block write, read back
        q.push_back((wr(25, a(base), d4.clone(), true), Exp::Wr(4)));
        if !spi {
            q.push_back((cmd(55, rca), Exp::None));
        } else {
            q.push_back((cmd(55, 0), Exp::None));
        }
        q.push_back((Step::Read { idx: 22, arg: 0, app: true, len: 4, blocks: 1, stop: false }, Exp::NumWr(4)));
        q.push_back((rd(18, a(base), 512, 4, true), Exp::Read(d4.clone())));
        // single block write, read back (an SD bus card needs the transfer state back: CMD13)
        q.push_back((wr(24, a(base + 10), d1.clone(), false), Exp::Wr(1)));
        q.push_back((rd(17, a(base + 10), 512, 1, false), Exp::Read(d1.clone())));
        q.push_back((cmd(13, rca), Exp::Ok));
        // partial read (READ_BL_PARTIAL = 1) at a byte offset, SDSC only
        if !hc {
            q.push_back((cmd(16, 100), Exp::Ok));
            q.push_back((rd(17, a(base + 10) + 10, 100, 1, false), Exp::Read(d1[10..110].to_vec())));
            q.push_back((cmd(16, 512), Exp::Ok));
        }
        // erase blocks base .. base+3: they read back as 0
        q.push_back((cmd(32, a(base)), Exp::Ok));
        q.push_back((cmd(33, a(base + 3)), Exp::Ok));
        q.push_back((cmd(38, 0), Exp::Ok));
        q.push_back((rd(18, a(base), 512, 4, true), Exp::Zero(2048)));
        // registers
        if !spi {
            // CMD10 is legal in the stand-by state only (Table 4-11): deselect, read, select again
            q.push_back((Step::Raw { idx: 7, arg: 0 }, Exp::None));
            q.push_back((cmd(10, rca), Exp::Cid(init.cid)));
            q.push_back((cmd(7, rca), Exp::Ok));
        } else {
            q.push_back((rd(10, 0, 16, 1, false), Exp::Cid(init.cid)));
        }
        if !spi {
            q.push_back((cmd(55, rca), Exp::None));
        } else {
            q.push_back((cmd(55, 0), Exp::None));
        }
        q.push_back((Step::Read { idx: 51, arg: 0, app: true, len: 8, blocks: 1, stop: false }, Exp::Scr(v2)));
        if !spi {
            q.push_back((cmd(55, rca), Exp::None));
        } else {
            q.push_back((cmd(55, 0), Exp::None));
        }
        q.push_back((Step::Read { idx: 13, arg: 0, app: true, len: 64, blocks: 1, stop: false }, Exp::Ssr(init.opts.bus4 && !spi)));
        if v2 {
            // CMD23: the block count of the multiple block transfer, no CMD12 needed
            q.push_back((wr(24, a(base + 20), fat::pattern(4, 512), false), Exp::Wr(1)));
            q.push_back((cmd(23, 1), Exp::Ok));
            q.push_back((rd(18, a(base + 20), 512, 1, false), Exp::Read(fat::pattern(4, 512))));
            // CMD6: switch to high speed, status block says function 1 selected
            q.push_back((rd(6, 0x80ff_fff1, 64, 1, false), Exp::None));
        }
        // errors: out of range read, erase sequence error
        let end = if hc { 0xffff_fff0 } else { 0xffff_fe00 };
        q.push_back((cmd(17, end), Exp::Err(if spi { 0x40 } else { status::OUT_OF_RANGE })));
        q.push_back((cmd(33, a(base)), Exp::Err(if spi { 0x10 } else { status::ERASE_SEQ_ERROR })));
        if !spi {
            q.push_back((cmd(13, rca), Exp::Ok));
            // CMD9 is illegal in the transfer state (the manual's own example, 4.7.1): no response, ILLEGAL_COMMAND in the next one
            q.push_back((cmd(9, rca), Exp::Silent));
            q.push_back((cmd(13, rca), Exp::Err(status::ILLEGAL_COMMAND)));
        } else {
            // CMD2 does not exist in SPI mode: R1 with the illegal command bit
            q.push_back((cmd(2, 0), Exp::Err(0x04)));
        }
        RwScript { spi, hc, q, pending: Exp::None, problems: Vec::new(), checked: 0 }
    }

    fn check(&mut self, o: &Outcome) {
        self.checked += 1;
        let ctx = format!("step {} CMD{}", self.checked, o.idx);
        if matches!(self.pending, Exp::Silent) {
            self.pending = Exp::None;
            if !o.timeout {
                self.problems.push(format!("{ctx}: an illegal command was answered"));
            }
            return;
        }
        if o.timeout {
            self.problems.push(format!("{ctx}: timed out"));
            return;
        }
        let err_bits = if self.spi { u32::from(o.r1() & 0x7e) } else { o.arg & status::CLEARED_ON_READ };
        let exp = std::mem::replace(&mut self.pending, Exp::None);
        match exp {
            Exp::None | Exp::Silent => {}
            Exp::Ok => {
                if err_bits != 0 {
                    self.problems.push(format!("{ctx}: error bits {err_bits:08x}"));
                }
            }
            Exp::Read(d) => {
                if o.data != d || !o.data_ok {
                    self.problems.push(format!("{ctx}: read data mismatch (len {} want {}, crc ok {})", o.data.len(), d.len(), o.data_ok));
                }
            }
            Exp::Zero(n) => {
                if o.data != vec![0u8; n] {
                    self.problems.push(format!("{ctx}: erased blocks do not read as 0"));
                }
            }
            Exp::Wr(n) => {
                let good = |s: &u8| if self.spi { s & 0x1f == 0x05 } else { *s == 2 };
                if o.wr_status.len() != n || !o.wr_status.iter().all(good) {
                    self.problems.push(format!("{ctx}: write status {:?}", o.wr_status));
                }
            }
            Exp::Cid(c) => {
                let got = if self.spi {
                    let mut b = [0u8; 16];
                    if o.data.len() == 16 {
                        b.copy_from_slice(&o.data);
                    }
                    u128::from_be_bytes(b)
                } else {
                    o.reg
                };
                if got != c || Cid::decode(got).pnm != Cid::decode(c).pnm {
                    self.problems.push(format!("{ctx}: CID differs"));
                }
            }
            Exp::Scr(v2) => {
                let mut b = [0u8; 8];
                if o.data.len() == 8 {
                    b.copy_from_slice(&o.data);
                }
                let s = Scr::decode(&b);
                if s.bus_widths != 5 || s.spec != u8::from(v2) {
                    self.problems.push(format!("{ctx}: SCR {s:?}"));
                }
            }
            Exp::Ssr(b4) => {
                let mut b = [0u8; 64];
                if o.data.len() == 64 {
                    b.copy_from_slice(&o.data);
                }
                if SdStatus::decode(&b).bus_width != if b4 { 2 } else { 0 } {
                    self.problems.push(format!("{ctx}: SD status bus width"));
                }
            }
            Exp::NumWr(n) => {
                if o.data.len() != 4 || u32::from_be_bytes([o.data[0], o.data[1], o.data[2], o.data[3]]) != n {
                    self.problems.push(format!("{ctx}: number of written blocks {:?} want {n}", o.data));
                }
            }
            Exp::Err(bits) => {
                if err_bits & bits != bits {
                    self.problems.push(format!("{ctx}: status {err_bits:08x} lacks {bits:08x}"));
                }
            }
        }
    }
}

impl Script for RwScript {
    fn next(&mut self, last: Option<&Outcome>) -> Option<Step> {
        if let Some(o) = last {
            self.check(o);
        }
        let (s, e) = self.q.pop_front()?;
        self.pending = e;
        let _ = self.hc;
        Some(s)
    }
    fn problems(&self) -> Vec<String> {
        self.problems.clone()
    }
}

// ---------------------------------------------------------------------------------------------------------------------------

enum Want {
    Sector0,
    Dir,
    Fat(u32),
    Cluster(u32),
    Done,
}

/// Read a file out of the root directory of a FAT16 / FAT32 volume through the card and compare it with the expected content.
pub struct FatReader {
    hc: bool,
    name: String,
    expect: Vec<u8>,
    vol: Option<fat::Vol>,
    want: Want,
    first: u32,
    size: u32,
    data: Vec<u8>,
    cur: u32,
    problems: Vec<String>,
    pub done: bool,
    pub kind: Option<Kind>,
    started: bool,
}

impl FatReader {
    pub fn new(high_capacity: bool, name: &str, expect: Vec<u8>) -> FatReader {
        FatReader {
            hc: high_capacity,
            name: name.into(),
            expect,
            vol: None,
            want: Want::Sector0,
            first: 0,
            size: 0,
            data: Vec::new(),
            cur: 0,
            problems: Vec::new(),
            done: false,
            kind: None,
            started: false,
        }
    }

    fn read(&self, sector: u32, n: u32) -> Step {
        let arg = if self.hc { sector } else { sector * 512 };
        if n == 1 {
            Step::Read { idx: 17, arg, app: false, len: 512, blocks: 1, stop: false }
        } else {
            Step::Read { idx: 18, arg, app: false, len: 512, blocks: n, stop: true }
        }
    }

    fn fail(&mut self, m: &str) -> Option<Step> {
        self.problems.push(m.to_string());
        self.done = true;
        self.want = Want::Done;
        None
    }
}

impl Script for FatReader {
    fn next(&mut self, last: Option<&Outcome>) -> Option<Step> {
        if !self.started {
            self.started = true;
            return Some(self.read(0, 1));
        }
        let o = last?;
        if o.timeout || !o.data_ok {
            return self.fail(&format!("read failed (timeout {}, crc ok {})", o.timeout, o.data_ok));
        }
        match self.want {
            Want::Sector0 => {
                let Some(v) = fat::Vol::parse(&o.data) else {
                    return self.fail("sector 0 is not a FAT16 / FAT32 boot sector");
                };
                self.vol = Some(v);
                self.kind = Some(v.kind);
                self.want = Want::Dir;
                if v.kind == Kind::Fat16 {
                    Some(self.read(v.rsvd + v.nfats * v.fat_sz, v.root_dir_sectors))
                } else {
                    Some(self.read(v.cluster_sector(v.root_clus), 1))
                }
            }
            Want::Dir => {
                let v = self.vol?;
                let Some((c, sz)) = fat::find_entry(&o.data, &self.name) else {
                    return self.fail(&format!("{} not found in the root directory", self.name));
                };
                self.first = c;
                self.size = sz;
                self.cur = c;
                self.want = Want::Cluster(c);
                Some(self.read(v.cluster_sector(c), v.spc))
            }
            Want::Cluster(c) => {
                let v = self.vol?;
                self.data.extend_from_slice(&o.data);
                if self.data.len() as u32 >= self.size {
                    self.data.truncate(self.size as usize);
                    if self.data != self.expect {
                        self.problems.push(format!("file content differs ({} bytes, want {})", self.data.len(), self.expect.len()));
                    }
                    self.done = true;
                    self.want = Want::Done;
                    return None;
                }
                let (fs, _) = v.fat_pos(c);
                self.want = Want::Fat(c);
                Some(self.read(fs, 1))
            }
            Want::Fat(c) => {
                let v = self.vol?;
                let n = v.fat_entry(&o.data, c);
                if v.is_eoc(n) || n < 2 {
                    return self.fail("the chain ended before the file size was reached");
                }
                self.cur = n;
                self.want = Want::Cluster(n);
                Some(self.read(v.cluster_sector(n), v.spc))
            }
            Want::Done => None,
        }
    }
    fn problems(&self) -> Vec<String> {
        let mut p = self.problems.clone();
        if !self.done {
            p.push("the file was not read to the end".into());
        }
        p
    }
}
