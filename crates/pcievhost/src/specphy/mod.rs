// SPDX-License-Identifier: GPL-3.0-or-later
//! Spec-correct physical layer for 8.0 / 16.0 / 32.0 GT/s (128b/130b) and 64.0 GT/s (1b/1b, PAM4, flit mode), written from the
//! PCI Express Base Specification 6.0 chapter 4.2 (see `docs/ref/pcie-phy/README.md` for the extraction and the KAT sources).
//!
//! This is an opt-in layer: the C-exact default path (`codec_gen3`, `framing_gen3`) is untouched. The lane-level interface is
//! PIPE shaped: per lane and symbol time a byte, with the 2-bit sync header presented on the first symbol of a block
//! ([`pins`]).

pub mod block;
pub mod checker;
pub mod checker8;
pub mod compl;
pub mod enc8;
pub mod flit;
pub mod flitio;
pub mod link;
pub mod l0plink;
pub mod link6;
pub mod os;
pub mod pipeblk;
pub mod pam4;
pub mod retfwd;
pub mod retltssm;
pub mod scrambler;
pub mod stream;
pub mod shell;
pub mod tokens;
pub mod train;
pub mod trainnode;
pub mod tsx;

/// Pin encoding of the spec-mode lane interface (10 bits per lane and symbol time, like the legacy `LinkIn`/`LinkOut`): bits 7:0
/// the byte, bits 9:8 the sync header on the first byte of a block (`10b` Data, `01b` Ordered Set, `00b` = not a block start).
pub mod pins {
    /// Pack a byte and the sync header.
    pub fn pack(sync: u8, byte: u8) -> u16 {
        ((sync as u16 & 3) << 8) | byte as u16
    }

    /// Split a pin value.
    pub fn unpack(v: u16) -> (u8, u8) {
        (((v >> 8) & 3) as u8, v as u8)
    }
}

/// Wrapper register (outside the C map and outside `link_opts` 202..211): reads 1 when the shell turned the spec-mode physical layer
/// on for this node.
pub const REG_EN: u32 = 240;
/// Wrapper register: the coding mode the engine last published ([`PhyMode::to_reg`]).
pub const REG_MODE: u32 = 241;

/// The coding the engine is in, as published to the shell (the shim reads it every clock).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PhyMode {
    /// 128b/130b (or flit) coding on.
    pub block: bool,
    /// Generation of the committed data rate (3 = 8.0, 4 = 16.0, 5 = 32.0, 6 = 64.0 GT/s).
    pub rate_gen: u8,
    /// Flit Mode enabled.
    pub flit: bool,
    /// Transmitter precoding on / receiver de-precoding on (32 GT/s).
    pub tx_precode: bool,
    pub rx_precode: bool,
}

impl PhyMode {
    pub fn to_reg(self) -> u32 {
        u32::from(self.block) | (u32::from(self.rate_gen) & 0xF) << 1 | u32::from(self.flit) << 5 | u32::from(self.tx_precode) << 6 | u32::from(self.rx_precode) << 7
    }

    pub fn from_reg(v: u32) -> PhyMode {
        PhyMode { block: v & 1 != 0, rate_gen: ((v >> 1) & 0xF) as u8, flit: v & 0x20 != 0, tx_precode: v & 0x40 != 0, rx_precode: v & 0x80 != 0 }
    }
}

/// Called by the engine after every `configure_pcie`: with the shell's spec-mode flag on, the engine hands raw symbols to the shim
/// (no engine scrambler / precoder in 128b/130b) and publishes its coding mode.
pub(crate) fn publish(e: &mut crate::node::Engine) {
    let on = e.port.access_now(REG_EN, 0, false) != 0;
    e.codec.spec_raw = on;
    if !on {
        return;
    }
    let m = PhyMode {
        block: e.usrconf.use_128b130b != 0,
        rate_gen: crate::ltssm_rate::ts_rate_to_gen(e.usrconf.data_rate) as u8,
        flit: e.usrconf.flit_mode_enable != 0,
        tx_precode: e.usrconf.tx_precode_on != 0,
        rx_precode: e.usrconf.rx_deprecode_on != 0,
    };
    e.port.access_now(REG_MODE, m.to_reg(), true);
}
