// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! The run-time half of the IEEE 1800-2023 clause 21.7.1 dump tasks, shared by the interpreter
//! and natively generated models: the lazily opened four-state VCD file and the request queue
//! (`$dumpvars`, `$dumpoff`, ...). The writer is [`carcilator_trace::lrm::LrmVcd`]; the caller
//! supplies the design walk and a sampler reading variable `i`.

use crate::context::Context;
use carcilator_trace::lrm::{LrmItem, LrmVcd, Req, Sampled, date_text};

pub use carcilator_trace::lrm;

/// `$timescale` text of a power-of-ten exponent of a second (`-9` is `1 ns`, `-10` `100 ps`).
pub fn timescale_text(exp: i32) -> String {
    let e = exp.clamp(-15, 2);
    let (unit, base) = match e {
        0.. => ("s", e),
        -3.. => ("ms", e + 3),
        -6.. => ("us", e + 6),
        -9.. => ("ns", e + 9),
        -12.. => ("ps", e + 12),
        _ => ("fs", e + 15),
    };
    format!("{} {unit}", 10u32.pow(base as u32))
}

/// The dump state of one run.
#[derive(Default)]
pub struct LrmCtl {
    vcd: Option<LrmVcd>,
    /// `$dumplimit` seen before the file was opened.
    limit: Option<u64>,
    /// Opening failed once: later calls do nothing.
    failed: bool,
}

impl LrmCtl {
    /// Whether the file is open (a `$dumpvars` ran).
    pub fn is_open(&self) -> bool {
        self.vcd.is_some()
    }

    /// Whether the next [`step`](Self::step) has anything to do.
    #[inline]
    pub fn active(&self) -> bool {
        self.vcd.is_some()
    }

    /// `$dumpvars(levels, targets)`. The first call opens `ctx.dumpfile` (default `dump.vcd`) and
    /// declares the design `items()` returns.
    pub fn vars(
        &mut self,
        ctx: &mut Context,
        items: impl FnOnce() -> Vec<LrmItem>,
        levels: u32,
        targets: Vec<String>,
    ) {
        if self.vcd.is_none() && !self.failed {
            let name = if ctx.dumpfile.is_empty() {
                "dump.vcd".to_string()
            } else {
                ctx.dumpfile.clone()
            };
            match std::fs::File::create(&name) {
                Ok(f) => {
                    let mut v = LrmVcd::new(
                        Box::new(std::io::BufWriter::new(f)),
                        items(),
                        &timescale_text(ctx.time_precision),
                        &format!("$dumpfile(\"{name}\")"),
                    );
                    if let Some(n) = self.limit {
                        v.request(Req::Limit(n));
                    }
                    self.vcd = Some(v);
                }
                Err(e) => {
                    self.failed = true;
                    eprintln!("%Error: Cannot open {name}: {e}");
                }
            }
        }
        if let Some(v) = &mut self.vcd {
            v.request(Req::Vars { levels, targets });
        }
    }

    /// `$dumpoff`, `$dumpon`, `$dumpall`, `$dumplimit`, `$dumpflush`.
    pub fn ctl(&mut self, r: Req) {
        match (&mut self.vcd, r) {
            // 21.7.1.6: what was dumped so far is in the file when the task returns.
            (Some(v), Req::Flush) => v.flush(),
            (Some(v), r) => v.request(r),
            (None, Req::Limit(n)) => self.limit = Some(n),
            // Before the first `$dumpvars` there is nothing to stop, resume or checkpoint.
            (None, _) => {}
        }
    }

    /// The end of the time step at `time`.
    pub fn step(&mut self, time: u64, sample: &mut dyn FnMut(usize, &mut Sampled)) {
        if let Some(v) = &mut self.vcd {
            v.end_step(time, &date_text(), sample);
        }
    }

    /// Flush and close the file.
    pub fn close(&mut self) {
        if let Some(mut v) = self.vcd.take()
            && let Err(e) = v.close()
        {
            eprintln!("%Error: waveform write failed: {e}");
        }
    }
}

impl Drop for LrmCtl {
    fn drop(&mut self) {
        self.close();
    }
}

#[cfg(test)]
mod tests {
    use super::timescale_text;

    #[test]
    fn timescale_is_one_ten_or_a_hundred() {
        assert_eq!(timescale_text(-9), "1 ns");
        assert_eq!(timescale_text(-12), "1 ps");
        assert_eq!(timescale_text(-10), "100 ps");
        assert_eq!(timescale_text(-8), "10 ns");
        assert_eq!(timescale_text(0), "1 s");
        assert_eq!(timescale_text(-15), "1 fs");
        assert_eq!(timescale_text(-3), "1 ms");
        assert_eq!(timescale_text(-4), "100 us");
    }
}
