// SPDX-License-Identifier: GPL-3.0-or-later
//! Transaction-layer pass-through (docs/design/pcie-tl-shell.md, decision TL4). Everything here is NEW (no C counterpart):
//! the options default off and change no existing behaviour. consts.rs mirrors the C headers, so the new configuration
//! constants live here, at values >= 200 (the C range ends below that).
//!
//! * [`CONFIG_TL_PASSTHROUGH`]: received TLPs (except endpoint Type-0 config requests) go to the [`TlCallback`] as header and
//!   payload DWs, with no internal RAM service and no automatic completion.
//! * [`CONFIG_TL_FC_BY_CONSUMPTION`]: receive credits are returned by `Engine::consume_credits`, not by the periodic timer.
//! * `Engine::send_raw_tlp` / `send_raw_tlp_q`: transmit an arbitrary TLP through the normal sequence/ECRC/LCRC/credit path.
//! * [`tlp_fields`]: decode a header.

/// `CONFIG_TL_PASSTHROUGH` (`configure_pcie` value 1 = on, 0 = off).
pub const CONFIG_TL_PASSTHROUGH: i32 = 200;
/// `CONFIG_TL_FC_BY_CONSUMPTION` (`configure_pcie` value 1 = on, 0 = off).
pub const CONFIG_TL_FC_BY_CONSUMPTION: i32 = 201;

/// A received TLP as delivered to the [`TlCallback`] in pass-through mode.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TlTlp {
    /// The 3 or 4 header DWs, big-endian as on the wire (byte 0 of the header is bits 31:24 of `hdr[0]`).
    pub hdr: Vec<u32>,
    /// The payload DWs (empty when the TLP carries no data).
    pub payload: Vec<u32>,
    /// The received ECRC when the TD bit is set.
    pub digest: Option<u32>,
    /// `PKT_STATUS_*` bits, as the old packet callback would have been given.
    pub status: i32,
}

/// The TL callback registered with `Engine::register_tl_callback`.
pub type TlCallback = Box<dyn FnMut(TlTlp)>;

/// Flow-control class of a TLP.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TlpClass {
    /// Memory write, Msg, MsgD.
    Posted,
    /// Memory read (also locked), I/O, configuration, atomics: expects a completion.
    NonPosted,
    /// Cpl, CplD, CplLk, CplDLk.
    Completion,
}

/// Classify a TLP by its header `fmt` and `type` fields; `None` for anything the engine cannot frame (prefixes, reserved).
pub fn classify(fmt: u8, type_: u8) -> Option<TlpClass> {
    let has_data = fmt & 2 != 0;
    if fmt > 3 {
        return None;
    }
    match type_ & 0x1f {
        0b00000 => Some(if has_data { TlpClass::Posted } else { TlpClass::NonPosted }),
        0b00001 if !has_data => Some(TlpClass::NonPosted),
        0b00010 | 0b00100 | 0b00101 => Some(TlpClass::NonPosted),
        0b01100..=0b01110 if has_data => Some(TlpClass::NonPosted),
        0b01010 | 0b01011 => Some(TlpClass::Completion),
        t if t >> 3 == 0b10 && fmt & 1 != 0 => Some(TlpClass::Posted),
        _ => None,
    }
}

/// The decoded fields of a TLP header (fields that do not apply to the TLP's kind are 0).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TlpFields {
    /// Fmt (header DW0 bits 31:29).
    pub fmt: u8,
    /// Type (DW0 bits 28:24).
    pub type_: u8,
    /// Traffic class.
    pub tc: u8,
    /// Attr[2:0] (ID-based ordering, relaxed ordering, no snoop).
    pub attr: u8,
    /// TLP digest present.
    pub td: bool,
    /// Poisoned.
    pub ep: bool,
    /// Length in DWs; the encoded 0 means 1024.
    pub length_dw: u32,
    /// Requester ID (requests, messages) or the requester ID a completion answers.
    pub requester_id: u16,
    /// 10-bit tag: T9 (DW0 bit 23), T8 (DW0 bit 19) and Tag[7:0].
    pub tag: u16,
    /// First DW byte enables (memory, I/O, configuration requests).
    pub first_be: u8,
    /// Last DW byte enables.
    pub last_be: u8,
    /// Memory/I/O address (bits 1:0 cleared; 3DW headers give a 32-bit value, 4DW headers 64-bit), the configuration
    /// register byte address (DW2 bits 11:2) for configuration requests, or the DW2:DW3 address field of a message.
    pub address: u64,
    /// Completer ID of a completion, or the target bus/device/function of a configuration request.
    pub completer_id: u16,
    /// Completion status (0 SC, 1 UR, 2 CRS/RRS, 4 CA).
    pub cpl_status: u8,
    /// The raw 12-bit Byte Count of a completion (0 encodes 4096).
    pub byte_count: u16,
    /// Lower Address of a completion (7 bits).
    pub lower_addr: u8,
    /// Message code (Msg/MsgD).
    pub msg_code: u8,
}

/// Decode the header DWs (3 or 4, big-endian wire order; missing DWs read as 0).
pub fn tlp_fields(hdr: &[u32]) -> TlpFields {
    let dw = |i: usize| hdr.get(i).copied().unwrap_or(0);
    let (d0, d1, d2, d3) = (dw(0), dw(1), dw(2), dw(3));
    let fmt = (d0 >> 29) as u8 & 7;
    let type_ = (d0 >> 24) as u8 & 0x1f;
    let t9 = (d0 >> 23) & 1;
    let t8 = (d0 >> 19) & 1;
    let attr = ((((d0 >> 18) & 1) << 2) | ((d0 >> 12) & 3)) as u8;
    let len = d0 & 0x3ff;
    let mut f = TlpFields {
        fmt,
        type_,
        tc: (d0 >> 20) as u8 & 7,
        attr,
        td: d0 & (1 << 15) != 0,
        ep: d0 & (1 << 14) != 0,
        length_dw: if len == 0 { 1024 } else { len },
        ..Default::default()
    };
    let tag10 = |tag8: u32| ((t9 << 9) | (t8 << 8) | tag8) as u16;
    match type_ {
        0b01010 | 0b01011 => {
            f.completer_id = (d1 >> 16) as u16;
            f.cpl_status = (d1 >> 13) as u8 & 7;
            f.byte_count = (d1 & 0xfff) as u16;
            f.requester_id = (d2 >> 16) as u16;
            f.tag = tag10((d2 >> 8) & 0xff);
            f.lower_addr = (d2 & 0x7f) as u8;
        }
        t if t >> 3 == 0b10 => {
            f.requester_id = (d1 >> 16) as u16;
            f.tag = tag10((d1 >> 8) & 0xff);
            f.msg_code = (d1 & 0xff) as u8;
            f.address = (u64::from(d2) << 32) | u64::from(d3);
        }
        t => {
            f.requester_id = (d1 >> 16) as u16;
            f.tag = tag10((d1 >> 8) & 0xff);
            f.last_be = ((d1 >> 4) & 0xf) as u8;
            f.first_be = (d1 & 0xf) as u8;
            if t == 0b00100 || t == 0b00101 {
                f.completer_id = (d2 >> 16) as u16;
                f.address = u64::from(d2 & 0xffc);
            } else if fmt & 1 != 0 {
                f.address = (u64::from(d2) << 32) | u64::from(d3 & !3);
            } else {
                f.address = u64::from(d2 & !3);
            }
        }
    }
    f
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mwr32() {
        // MWr 32-bit, TC 3, attr 0b101, TD, EP, length 4, rid 0x0100, tag 0x2a, lbe 0xf fbe 0x3, addr 0x1234_5678
        let d0 = (0b010 << 29) | (3 << 20) | (1 << 18) | (1 << 12) | (1 << 15) | (1 << 14) | 4;
        let f = tlp_fields(&[d0, 0x0100_2af3, 0x1234_567c]);
        assert_eq!((f.fmt, f.type_, f.tc, f.attr), (2, 0, 3, 0b101));
        assert!(f.td && f.ep);
        assert_eq!(f.length_dw, 4);
        assert_eq!((f.requester_id, f.tag, f.first_be, f.last_be), (0x0100, 0x2a, 3, 0xf));
        assert_eq!(f.address, 0x1234_567c);
        assert_eq!(classify(f.fmt, f.type_), Some(TlpClass::Posted));
    }

    #[test]
    fn mrd64_length0_tag10() {
        // MRd 64-bit, length 0 (=1024), T9 and T8 set, tag[7:0] 0x05
        let d0 = (0b001 << 29) | (1 << 23) | (1 << 19);
        let f = tlp_fields(&[d0, 0xbeef_050f, 0x0000_0001, 0xcafe_f00d]);
        assert_eq!(f.length_dw, 1024);
        assert_eq!(f.tag, 0x305);
        assert_eq!((f.last_be, f.first_be), (0, 0xf));
        assert_eq!(f.address, 0x0000_0001_cafe_f00c);
        assert!(!f.td && !f.ep);
        assert_eq!(classify(f.fmt, f.type_), Some(TlpClass::NonPosted));
    }

    #[test]
    fn cfg_and_io() {
        let f = tlp_fields(&[0x0400_0001, 0x0001_0f0f, 0x0108_0b50]);
        assert_eq!((f.type_, f.fmt), (0b00100, 0));
        assert_eq!(f.completer_id, 0x0108);
        assert_eq!(f.address, 0xb50);
        let f = tlp_fields(&[0x4200_0001, 0x0001_000f, 0x0000_cf81]);
        assert_eq!((f.type_, f.fmt), (0b00010, 2));
        assert_eq!(f.address, 0xcf80);
        assert_eq!(classify(f.fmt, f.type_), Some(TlpClass::NonPosted));
    }

    #[test]
    fn completion() {
        // CplD, length 2, completer 0x0200, status UR(1), byte count 8, rid 0x0100, tag 0x2b, lower addr 0x44
        let f = tlp_fields(&[0x4a00_0002, 0x0200_2008, 0x0100_2b44]);
        assert_eq!((f.fmt, f.type_), (2, 0b01010));
        assert_eq!((f.completer_id, f.cpl_status, f.byte_count), (0x0200, 1, 8));
        assert_eq!((f.requester_id, f.tag, f.lower_addr), (0x0100, 0x2b, 0x44));
        assert_eq!(classify(f.fmt, f.type_), Some(TlpClass::Completion));
        // BCM does not leak into the byte count
        assert_eq!(tlp_fields(&[0x0a00_0000, 0x0000_1008, 0]).byte_count, 8);
    }

    #[test]
    fn message() {
        // Msg routed to root (type 10100), code 0x30 (ERR_COR is 0x30), rid 0x0300, tag 7
        let f = tlp_fields(&[0x3400_0000, 0x0300_0730, 0xdead_beef, 0x1234_5678]);
        assert_eq!((f.fmt, f.type_, f.msg_code), (1, 0b10100, 0x30));
        assert_eq!((f.requester_id, f.tag), (0x0300, 7));
        assert_eq!(f.address, 0xdead_beef_1234_5678);
        assert_eq!(classify(f.fmt, f.type_), Some(TlpClass::Posted));
        assert_eq!(classify(3, 0b10000), Some(TlpClass::Posted));
        assert_eq!(classify(4, 0), None);
        assert_eq!(classify(2, 0b01100), Some(TlpClass::NonPosted));
        assert_eq!(classify(0, 0b01100), None);
    }
}
