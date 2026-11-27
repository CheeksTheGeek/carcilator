// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Equalization configuration mode registers (JESD79-4C §4.34).
//!
//! Rx CTLE is an optional DRAM feature: MR1 [A13, A6, A5] = Rx CTLE control (Table 105): 000 = vendor optimized
//! setting (the default), 001-111 = vendor defined. There is no disable option, and the settings are not linear
//! ("the host may walk through all the provided options"). The model stores the three bits only - they have no
//! functional effect; the feature records every setting the host programs, so a test or a shell can read the
//! settings the host swept ([`Equalization::settings`]) and the current one ([`Equalization::current`]).

use crate::feature::{Ctx, Feature};
use crate::mr::ModeRegisters;

/// The Rx CTLE code of an MR1 opcode: A13 A6 A5 as a 3-bit value (A13 is the MSB).
pub fn ctle_code(mr1: u32) -> u8 {
    (((mr1 >> 13) & 1) << 2 | ((mr1 >> 6) & 1) << 1 | ((mr1 >> 5) & 1)) as u8
}

/// The Rx CTLE code held by the mode registers.
pub fn ctle(mr: &ModeRegisters) -> u8 {
    ctle_code(mr.op[1])
}

/// The vendor optimized setting (000, the default).
pub const CTLE_VENDOR_OPTIMIZED: u8 = 0;

#[derive(Clone, Debug, Default)]
pub struct Equalization {
    current: u8,
    history: Vec<u8>,
}

impl Equalization {
    /// The Rx CTLE setting now programmed (000 until MR1 is written: the vendor optimized default).
    pub fn current(&self) -> u8 {
        self.current
    }
    /// Every setting programmed since the reset, in order (one entry per MR1 write that changed it).
    pub fn settings(&self) -> &[u8] {
        &self.history
    }
}

impl Feature for Equalization {
    fn name(&self) -> &'static str {
        "equalization"
    }
    crate::features::feature_any!();

    fn on_mrs(&mut self, _ctx: &mut Ctx, mr: u32, _old: u32, new: u32) {
        if mr == 1 {
            let c = ctle_code(new);
            if c != self.current {
                self.current = c;
                self.history.push(c);
            }
        }
    }

    fn on_reset(&mut self) {
        self.current = CTLE_VENDOR_OPTIMIZED;
        self.history.clear();
    }
}
