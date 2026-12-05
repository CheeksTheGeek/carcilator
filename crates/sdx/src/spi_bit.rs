// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The bit level SPI bus of an SDIO card in SPI mode (SD Physical Layer 9.10 chapter 7, SDIO 3.00 chapter 3): pins SCLK, DI / MOSI (host to card), DO / MISO
//! (card to host), CS (active low) and the interrupt pin (pin 8, DAT1), and three engines that put the byte level models of [`crate::sdio_spi`] on them:
//! [`SpiHostEng`] (the host program's bytes as clocked bits), [`SpiCardEng`] (the card behind the pins) and [`SpiMonEng`] (the bus decoder in front of the
//! rule checker). [`BitBench`] wires them in Rust (a 1 ns evaluation step, the same granularity as the `wake` clock of the testbench) so that the same program
//! runs against the byte level bench ([`crate::sdio_spi::SpiBench`]) and the bit level bench and gives the same verdicts.
//!
//! SPI mode 0 (the SD SPI mode: SCLK idles low, the host and the card change their output after the falling edge and the receiver samples at the rising
//! edge, most significant bit first). **Defined here** (the Simplified Specification removes the timing diagrams, PD 7.5): the SCLK period of 40 ns (25 MHz, the byte time
//! [`BYTE_PS`] = 8 bit times); the host changes MOSI and CS 3 ns after the falling edge that ends the previous bit (`HOST_DLY`), the card changes MISO 6 ns after
//! the falling edge (`CARD_DLY`), as the SD bus engines of this crate; a byte slot starts when the host program hands it over and follows the previous one
//! without a gap unless the seed adds idle bit times with SCLK low (a free choice of the host: SPI has no inter byte timing). CS is changed at slot start.
//! A receiver samples at the rising edge the value the line had at the evaluation before the edge was seen.

use crate::sdio_spi::{BYTE_PS, SpiChecker, SpiLink, SpiSdioCard};
use crate::seed::Rng;
use periph::Ps;
use std::collections::VecDeque;

/// One SCLK period (defined here): 25 MHz.
pub const BIT_PS: Ps = BYTE_PS / 8;
/// Host output delay after the falling edge of SCLK (defined here).
pub const HOST_DLY: Ps = 3_000;
/// Card output delay after the falling edge of SCLK (defined here).
pub const CARD_DLY: Ps = 6_000;

fn bit_ps() -> Ps {
    crate::mutation::lim("spi_bit_ps", BIT_PS)
}
fn host_dly() -> Ps {
    crate::mutation::lim("spi_host_dly", HOST_DLY)
}
fn card_dly() -> Ps {
    crate::mutation::lim("spi_card_dly", CARD_DLY)
}

/// The host's outputs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HostPins {
    pub sclk: bool,
    pub mosi: bool,
    pub cs_n: bool,
}

/// The byte a slot carried: DO as the host received it and the level of the interrupt pin (true = high) when the slot ended.
#[derive(Clone, Copy, Debug)]
pub struct SlotDone {
    pub miso: u8,
    pub irq_high: bool,
}

struct Slot {
    cs_low: bool,
    mosi: u8,
    start: Ps,
    rx: u8,
    ev: u32,
}

pub struct SpiHostEng {
    pub pins: HostPins,
    pub done: VecDeque<SlotDone>,
    queue: VecDeque<(bool, u8)>,
    cur: Option<Slot>,
    /// Earliest start of the next slot (the end of the last one plus the seeded gap).
    free_at: Ps,
    rng: Option<Rng>,
    prev_miso: bool,
    prev_irq: bool,
    /// Rising edges of SCLK put on the pins so far (the engine's own count, for the tests).
    pub edges: u64,
}

impl SpiHostEng {
    /// `seed` 0: back to back slots; otherwise 0 .. 4 idle bit times (SCLK low) before a slot, drawn from the seed.
    pub fn new(seed: u64) -> SpiHostEng {
        SpiHostEng {
            pins: HostPins { sclk: false, mosi: true, cs_n: true },
            done: VecDeque::new(),
            queue: VecDeque::new(),
            cur: None,
            free_at: 0,
            rng: (seed != 0).then(|| Rng::new(seed ^ 0x5b1)),
            prev_miso: true,
            prev_irq: true,
            edges: 0,
        }
    }

    /// Queue one byte slot: CS asserted or not, the byte on MOSI.
    pub fn submit(&mut self, cs_low: bool, mosi: u8) {
        self.queue.push_back((cs_low, mosi));
    }

    pub fn idle(&self) -> bool {
        self.cur.is_none() && self.queue.is_empty()
    }

    /// Advance to time `t` with the levels `miso` (DO) and `irq` (pin 8) the line had at this evaluation; every event due at or before `t` is performed in order.
    pub fn eval(&mut self, t: Ps, miso: bool, irq: bool) -> HostPins {
        loop {
            if self.cur.is_none() {
                let Some((cs_low, mosi)) = self.queue.pop_front() else { break };
                let gap = self.rng.as_mut().map_or(0, |g| g.below(5) * bit_ps());
                let start = (self.free_at + gap).max(t);
                self.cur = Some(Slot { cs_low, mosi, start, rx: 0, ev: 0 });
            }
            let Some(s) = self.cur.as_mut() else { break };
            // event e: 0 = outputs for bit 7 at start + host_dly(); for bit i (0 .. 8): 1 + 3 i rising edge, 2 + 3 i falling edge, 3 + 3 i next MOSI bit
            let (at, kind) = match s.ev {
                0 => (s.start + host_dly(), 0u8),
                e => {
                    let i = Ps::from((e - 1) / 3);
                    match (e - 1) % 3 {
                        0 => (s.start + i * bit_ps() + bit_ps() / 2, 1),
                        1 => (s.start + (i + 1) * bit_ps(), 2),
                        _ => (s.start + (i + 1) * bit_ps() + host_dly(), 3),
                    }
                }
            };
            if at > t {
                break;
            }
            let bit = |m: u8, i: u32| m >> (7 - i) & 1 != 0;
            match kind {
                0 => {
                    self.pins.cs_n = !s.cs_low;
                    self.pins.mosi = bit(s.mosi, 0);
                }
                1 => {
                    // rising edge: DO as the line was at the previous evaluation
                    self.pins.sclk = true;
                    self.edges += 1;
                    s.rx = s.rx << 1 | u8::from(self.prev_miso);
                }
                2 => {
                    self.pins.sclk = false;
                    if (s.ev - 2) / 3 == 7 {
                        // the 8th bit time is over: the slot is done
                        let d = SlotDone { miso: s.rx, irq_high: self.prev_irq };
                        self.free_at = s.start + 8 * bit_ps();
                        self.cur = None;
                        self.done.push_back(d);
                        continue;
                    }
                }
                _ => {
                    let i = (s.ev - 3) / 3 + 1;
                    self.pins.mosi = bit(s.mosi, i);
                }
            }
            s.ev += 1;
        }
        self.prev_miso = miso;
        self.prev_irq = irq;
        self.pins
    }
}

/// The card behind the pins.
pub struct SpiCardEng {
    pub card: SpiSdioCard,
    prev_sclk: bool,
    prev_mosi: bool,
    prev_cs_n: bool,
    bits: u32,
    rx: u8,
    out: u8,
    cs_low: bool,
    /// MISO level and the time it takes effect (CARD_DLY after the falling edge or the select).
    miso: bool,
    miso_at: Option<(Ps, bool)>,
}

impl SpiCardEng {
    pub fn new(card: SpiSdioCard) -> SpiCardEng {
        SpiCardEng { card, prev_sclk: false, prev_mosi: true, prev_cs_n: true, bits: 0, rx: 0, out: 0xff, cs_low: false, miso: true, miso_at: None }
    }

    /// One evaluation at `t`: the host's pins; returns (DO, interrupt pin level).
    pub fn eval(&mut self, t: Ps, sclk: bool, mosi: bool, cs_n: bool) -> (bool, bool) {
        if cs_n != self.prev_cs_n {
            if cs_n {
                // deselect: the card forgets a partial command / block and releases DO
                self.card.begin_byte(t, false);
                self.cs_low = false;
                self.miso = true;
                self.miso_at = None;
            } else {
                self.cs_low = true;
                self.bits = 0;
                self.out = self.card.begin_byte(t, true);
                self.miso_at = Some((t + card_dly(), self.out & 0x80 != 0));
            }
        }
        if self.cs_low && sclk && !self.prev_sclk {
            // rising edge: the host's bit as it was before the edge
            self.rx = self.rx << 1 | u8::from(self.prev_mosi);
            self.bits += 1;
            if self.bits == 8 {
                self.card.end_byte(true, self.rx);
                self.bits = 0;
                self.out = self.card.begin_byte(t, true);
            }
        }
        if self.cs_low && !sclk && self.prev_sclk {
            // falling edge: the next bit (bit 7 of the next byte after the 8th)
            self.miso_at = Some((t + card_dly(), self.out >> (7 - self.bits) & 1 != 0));
        }
        if let Some((at, v)) = self.miso_at
            && t >= at
        {
            self.miso = v;
            self.miso_at = None;
        }
        self.prev_sclk = sclk;
        self.prev_mosi = mosi;
        self.prev_cs_n = cs_n;
        (self.miso, self.card.irq_high(self.cs_low))
    }
}

/// The bus decoder: eight rising edges make a slot, handed to the byte level checker when the slot is over (at the falling edge after the 8th rising edge).
pub struct SpiMonEng {
    pub ck: SpiChecker,
    prev_sclk: bool,
    prev_mosi: bool,
    prev_miso: bool,
    prev_cs_n: bool,
    bits: u32,
    mosi: u8,
    miso: u8,
    cs_low: bool,
    t0: Ps,
    slot_over: bool,
    /// Slots handed to the checker.
    pub slots: u64,
}

impl Default for SpiMonEng {
    fn default() -> SpiMonEng {
        SpiMonEng::new()
    }
}

impl SpiMonEng {
    pub fn new() -> SpiMonEng {
        SpiMonEng { ck: SpiChecker::new(), prev_sclk: false, prev_mosi: true, prev_miso: true, prev_cs_n: true, bits: 0, mosi: 0, miso: 0, cs_low: false, t0: 0, slot_over: false, slots: 0 }
    }

    pub fn eval(&mut self, t: Ps, sclk: bool, mosi: bool, miso: bool, cs_n: bool, irq_n: bool) {
        if sclk && !self.prev_sclk {
            if self.bits == 0 {
                self.cs_low = !self.prev_cs_n;
                self.t0 = t;
                self.mosi = 0;
                self.miso = 0;
            }
            self.mosi = self.mosi << 1 | u8::from(self.prev_mosi);
            self.miso = self.miso << 1 | u8::from(self.prev_miso);
            self.bits += 1;
            if self.bits == 8 {
                self.bits = 0;
                self.slot_over = true;
            }
        }
        if !sclk && self.prev_sclk && self.slot_over {
            self.slot_over = false;
            self.slots += 1;
            self.ck.slot(self.t0, self.cs_low, self.mosi, self.miso, irq_n);
        }
        self.prev_sclk = sclk;
        self.prev_mosi = mosi;
        self.prev_miso = miso;
        self.prev_cs_n = cs_n;
    }
}

/// The three engines wired together in Rust: one evaluation every 1 ns (the `wake` clock of the testbench), the pins propagate within the step.
pub struct BitBench {
    pub host: SpiHostEng,
    pub card: SpiCardEng,
    pub mon: SpiMonEng,
    pub t: Ps,
    miso: bool,
    irq: bool,
    pub irq_high_level: bool,
}

impl BitBench {
    pub fn new(card: SpiSdioCard, seed: u64) -> BitBench {
        BitBench { host: SpiHostEng::new(seed), card: SpiCardEng::new(card), mon: SpiMonEng::new(), t: crate::sdio_spi::MS_PS, miso: true, irq: true, irq_high_level: true }
    }

    /// One 1 ns step.
    pub fn step(&mut self) {
        let p = self.host.eval(self.t, self.miso, self.irq);
        let (miso, irq) = self.card.eval(self.t, p.sclk, p.mosi, p.cs_n);
        self.mon.eval(self.t, p.sclk, p.mosi, miso, p.cs_n, irq);
        self.miso = miso;
        self.irq = irq;
        self.t += 1_000;
    }
}

impl SpiLink for BitBench {
    fn xfer(&mut self, cs_low: bool, mosi: u8) -> u8 {
        self.host.submit(cs_low, mosi);
        loop {
            self.step();
            if let Some(d) = self.host.done.pop_front() {
                self.irq_high_level = d.irq_high;
                return d.miso;
            }
        }
    }
    fn irq_high(&self) -> bool {
        self.irq_high_level
    }
}

/// The program, the card and the checker at bit level: (the scoreboard errors, the checker, the number of slots the monitor decoded).
pub fn bit_bench(fault: crate::fault::IFault, ncr: u32, seed: u64) -> (Vec<String>, SpiChecker, u64) {
    let mut b = BitBench::new(SpiSdioCard::new(fault, ncr), seed);
    let errs = crate::sdio_spi::SpiProg::new(&mut b).run();
    // let the monitor see the end of the last slot
    for _ in 0..40 {
        b.step();
    }
    (errs, b.mon.ck, b.mon.slots)
}
