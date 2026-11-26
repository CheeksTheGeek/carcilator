// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! KAT-TL: descriptor encode/decode against the PG213 bit tables of `docs/ref/pg213-axis.md` section 2.
//! Expected descriptors are built field by field at the documented `hi:lo` positions (independent of the encoder).

use pcie4_axis::desc::*;
use pcie4_axis::{Error, RequestType};

/// Set descriptor bits `hi:lo` (PG213 notation) to `v`.
fn set(d: &mut [u32], hi: usize, lo: usize, v: u64) {
    for i in 0..=(hi - lo) {
        let b = lo + i;
        let bit = ((v >> i) & 1) as u32;
        d[b / 32] = (d[b / 32] & !(1 << (b % 32))) | (bit << (b % 32));
    }
}

fn get(d: &[u32], hi: usize, lo: usize) -> u64 {
    (0..=(hi - lo)).fold(0, |a, i| a | u64::from((d[(lo + i) / 32] >> ((lo + i) % 32)) & 1) << i)
}

/// TLP DW0 per the PCIe header format: Fmt[31:29] Type[28:24] TC[22:20] Attr2[18] TD[15] EP[14] Attr[13:12] AT[11:10] Len[9:0].
#[allow(clippy::too_many_arguments)]
fn dw0(fmt: u32, typ: u32, tc: u32, attr: u32, at: u32, td: u32, ep: u32, len: u32) -> u32 {
    fmt << 29 | typ << 24 | tc << 20 | (attr >> 2) << 18 | td << 15 | ep << 14 | (attr & 3) << 12 | at << 10 | len
}

#[test]
fn request_type_table_both_directions() {
    // [A Table 6]
    let t = [
        (0b0000, RequestType::MemRead),
        (0b0001, RequestType::MemWrite),
        (0b0010, RequestType::IoRead),
        (0b0011, RequestType::IoWrite),
        (0b0100, RequestType::FetchAdd),
        (0b0101, RequestType::Swap),
        (0b0110, RequestType::CompareSwap),
        (0b0111, RequestType::LockedRead),
        (0b1000, RequestType::Cfg0Read),
        (0b1001, RequestType::Cfg1Read),
        (0b1010, RequestType::Cfg0Write),
        (0b1011, RequestType::Cfg1Write),
        (0b1100, RequestType::Message),
        (0b1101, RequestType::VendorMessage),
        (0b1110, RequestType::AtsMessage),
    ];
    for (b, r) in t {
        assert_eq!(RequestType::from_bits(b), Some(r));
        assert_eq!(r.bits(), b);
    }
    assert_eq!(RequestType::from_bits(0b1111), None); // reserved
    assert_eq!(RequestType::from_bits(16), None);
}

#[test]
fn cq_memory_read_32_literal() {
    // MRd, 3DW, TC3, RO, length 4, requester 0x0100, tag 0x5A, first_be F, address 0x12345678.
    let hdr = [dw0(0, 0, 3, 0b010, 0, 0, 0, 4), 0x0100_5A0F, 0x1234_5678];
    let d = cq_descriptor_from_tlp(&hdr, 2, 12, 0).unwrap();
    // [A CQ Table 1]: 1:0 AT, 63:2 address, 74:64 count, 78:75 type, 95:80 req id, 103:96 tag, 114:112 BAR ID,
    // 120:115 aperture, 123:121 TC, 126:124 attr.
    assert_eq!(d, [0x1234_5678, 0, 0x0100_0004, 0x2662_005A]);
}

#[test]
fn cq_memory_write_64_fields() {
    // MWr, 4DW, AT=10b (translated), length field 0 = 1024 DW, IDO+NS, TC 7, address 0x1_2345_6780.
    let hdr = [dw0(3, 0, 7, 0b101, 2, 0, 0, 0), 0xBEEF_77FF, 0x0000_0001, 0x2345_6780];
    let d = cq_descriptor_from_tlp(&hdr, 4, 20, 5).unwrap();
    let mut e = [0u32; 4];
    set(&mut e, 1, 0, 2);
    set(&mut e, 63, 2, 0x1_2345_6780 >> 2);
    set(&mut e, 74, 64, 1024);
    set(&mut e, 78, 75, 0b0001);
    set(&mut e, 95, 80, 0xBEEF);
    set(&mut e, 103, 96, 0x77);
    set(&mut e, 111, 104, 5);
    set(&mut e, 114, 112, 4);
    set(&mut e, 120, 115, 20);
    set(&mut e, 123, 121, 7);
    set(&mut e, 126, 124, 0b101);
    assert_eq!(d, e);
}

#[test]
fn cq_io_atomic_and_locked_types() {
    let io_wr = [dw0(2, 0b00010, 0, 0, 0, 0, 0, 1), 0x0010_0100 | 0x0F, 0x0000_1000];
    let d = cq_descriptor_from_tlp(&io_wr, 0, 8, 0).unwrap();
    assert_eq!(get(&d, 78, 75), 0b0011);
    assert_eq!(get(&d, 74, 64), 1);
    let cas = [dw0(3, 0b01110, 0, 0, 0, 0, 0, 4), 0x0001_01FF, 0, 0x4000];
    let d = cq_descriptor_from_tlp(&cas, 0, 8, 0).unwrap();
    assert_eq!(get(&d, 78, 75), 0b0110);
    assert_eq!(get(&d, 63, 2) << 2, 0x4000);
    let fa = [dw0(2, 0b01100, 0, 0, 0, 0, 0, 2), 0x0001_01FF, 0x4000];
    assert_eq!(get(&cq_descriptor_from_tlp(&fa, 0, 8, 0).unwrap(), 78, 75), 0b0100);
    let sw = [dw0(2, 0b01101, 0, 0, 0, 0, 0, 1), 0x0001_01FF, 0x4000];
    assert_eq!(get(&cq_descriptor_from_tlp(&sw, 0, 8, 0).unwrap(), 78, 75), 0b0101);
    let lk = [dw0(0, 0b00001, 0, 0, 0, 0, 0, 1), 0x0001_010F, 0x4000];
    assert_eq!(get(&cq_descriptor_from_tlp(&lk, 0, 8, 0).unwrap(), 78, 75), 0b0111);
}

#[test]
fn cq_config_request() {
    // CfgRd0, requester 0x0001, tag 9, completer ID bus 1 dev 2 fn 3 = 0x0113, ext reg 3, reg 0x10.
    let hdr = [dw0(0, 0b00100, 0, 0, 0, 0, 0, 1), 0x0001_090F, 0x0113_0340];
    let d = cq_descriptor_from_tlp(&hdr, 0, 0, 0).unwrap();
    // [A CQ Table 2]
    assert_eq!(get(&d, 7, 2), 0x10);
    assert_eq!(get(&d, 11, 8), 3);
    assert_eq!(get(&d, 63, 12), 0);
    assert_eq!(get(&d, 74, 64), 1);
    assert_eq!(get(&d, 78, 75), 0b1000);
    assert_eq!(get(&d, 95, 80), 1);
    assert_eq!(get(&d, 103, 96), 9);
    assert_eq!(get(&d, 119, 104), 0x0113);
}

#[test]
fn cq_vendor_defined_message() {
    // Msg routed by ID (r=010, Type 10010), code 0x7E, with data (Fmt 011), 2 DW payload, dest 0xAAAA vendor 0x1234.
    let hdr = [dw0(3, 0b10010, 1, 0, 0, 0, 0, 2), 0x0200_017E, 0xAAAA_1234, 0xDEAD_BEEF];
    let d = cq_descriptor_from_tlp(&hdr, 0, 0, 0).unwrap();
    // [A CQ Table 3]
    assert_eq!(get(&d, 15, 0), 0xAAAA);
    assert_eq!(get(&d, 31, 16), 0x1234);
    assert_eq!(get(&d, 63, 32), 0xDEAD_BEEF);
    assert_eq!(get(&d, 74, 64), 2);
    assert_eq!(get(&d, 78, 75), 0b1101);
    assert_eq!(get(&d, 95, 80), 0x0200);
    assert_eq!(get(&d, 103, 96), 1);
    assert_eq!(get(&d, 111, 104), 0x7E);
    assert_eq!(get(&d, 114, 112), 0b010);
    assert_eq!(get(&d, 123, 121), 1);
}

#[test]
fn cq_ats_and_other_messages() {
    // [A CQ Table 4]: ATS Page Request (code 0x04), bits 63:0 = header DW2/DW3.
    let hdr = [dw0(1, 0b10000, 0, 0, 0, 0, 0, 0), 0x0300_0004, 0x1111_2222, 0x3333_4444];
    let d = cq_descriptor_from_tlp(&hdr, 0, 0, 0).unwrap();
    assert_eq!(get(&d, 78, 75), 0b1110);
    assert_eq!((d[0], d[1]), (0x1111_2222, 0x3333_4444));
    assert_eq!(get(&d, 74, 64), 0); // no payload
    // [A CQ Table 5]: LTR (0x10): 15:0 snoop, 31:16 no-snoop. OBFF (0x12): 35:32 code.
    let ltr = [dw0(1, 0b10100, 0, 0, 0, 0, 0, 0), 0x0300_0010, 0, 0x8A01_8B02];
    let d = cq_descriptor_from_tlp(&ltr, 0, 0, 0).unwrap();
    assert_eq!(get(&d, 78, 75), 0b1100);
    assert_eq!((get(&d, 15, 0), get(&d, 31, 16)), (0x8A01, 0x8B02));
    let obff = [dw0(1, 0b10100, 0, 0, 0, 0, 0, 0), 0x0300_0012, 0, 0xF];
    let d = cq_descriptor_from_tlp(&obff, 0, 0, 0).unwrap();
    assert_eq!(get(&d, 35, 32), 0xF);
    // Assert_INTA: no extra fields.
    let inta = [dw0(1, 0b10100, 0, 0, 0, 0, 0, 0), 0x0300_0020, 0, 0];
    let d = cq_descriptor_from_tlp(&inta, 0, 0, 0).unwrap();
    assert_eq!((d[0], d[1]), (0, 0));
    assert_eq!(get(&d, 111, 104), 0x20);
}

#[test]
fn cq_rejects_what_it_cannot_carry() {
    let cpl = [dw0(0, 0b01010, 0, 0, 0, 0, 0, 0), 0, 0];
    assert!(matches!(cq_descriptor_from_tlp(&cpl, 0, 0, 0), Err(Error::UnsupportedTlp(_))));
    let mrd = [dw0(0, 0, 0, 0, 0, 0, 0, 1), 0x0100_00FF, 0x1000];
    assert!(matches!(cq_descriptor_from_tlp(&mrd, 7, 0, 0), Err(Error::BadField(_))));
    assert!(matches!(cq_descriptor_from_tlp(&mrd, 0, 64, 0), Err(Error::BadField(_))));
    assert!(matches!(cq_descriptor_from_tlp(&mrd[..2], 0, 0, 0), Err(Error::BadField(_))));
}

#[test]
fn cc_descriptor_bit_positions_and_literal_header() {
    let c = CcDesc {
        lower_addr: 0x24,
        addr_type: 0,
        byte_count: 64,
        locked: false,
        dword_count: 16,
        status: 0,
        poisoned: false,
        requester_id: 0x0100,
        tag: 0x33,
        target_function: 0,
        completer_bus: 0,
        completer_id_enable: false,
        tc: 0,
        attr: 0,
        force_ecrc: false,
    };
    let d = c.pack();
    // [A CC format]: DW0 6:0 lower address, 28:16 byte count; DW1 42:32 dword count; DW1 63:48 requester; DW2 71:64 tag.
    assert_eq!(d, [0x0040_0024, 0x0100_0010, 0x0000_0033]);
    assert_eq!(CcDesc::unpack(&d), c);
    // Header: CplD, completer 0x0200 (endpoint: bus/dev from the core), byte count 64, lower address 0x24.
    let h = tlp_from_cc_descriptor(&d, 0x0200).unwrap();
    assert_eq!(h, vec![0x4A00_0010, 0x0200_0040, 0x0100_3324]);
}

#[test]
fn cc_full_field_walk() {
    let c = CcDesc {
        lower_addr: 0x7F,
        addr_type: 2,
        byte_count: 4096,
        locked: true,
        dword_count: 1024,
        status: 0b100,
        poisoned: true,
        requester_id: 0xA5C3,
        tag: 0xEE,
        target_function: 0x95,
        completer_bus: 0x42,
        completer_id_enable: true,
        tc: 5,
        attr: 0b110,
        force_ecrc: true,
    };
    let d = c.pack();
    assert_eq!(get(&d, 6, 0), 0x7F);
    assert_eq!(get(&d, 9, 8), 2);
    assert_eq!(get(&d, 28, 16), 4096);
    assert_eq!(get(&d, 29, 29), 1);
    assert_eq!(get(&d, 42, 32), 1024);
    assert_eq!(get(&d, 45, 43), 4);
    assert_eq!(get(&d, 46, 46), 1);
    assert_eq!(get(&d, 63, 48), 0xA5C3);
    assert_eq!(get(&d, 71, 64), 0xEE);
    assert_eq!(get(&d, 79, 72), 0x95);
    assert_eq!(get(&d, 87, 80), 0x42);
    assert_eq!(get(&d, 88, 88), 1);
    assert_eq!(get(&d, 91, 89), 5);
    assert_eq!(get(&d, 94, 92), 0b110);
    assert_eq!(get(&d, 95, 95), 1);
    for lo_rsv in [7usize, 15, 30, 47] {
        assert_eq!(get(&d, lo_rsv, lo_rsv), 0, "reserved/undescribed bit {lo_rsv}");
    }
    assert_eq!(CcDesc::unpack(&d), c);
    // Enable=1: completer ID is {bus, function byte}; locked -> CplDLk, 4096 B -> field 0, 1024 DW -> length 0.
    let h = tlp_from_cc_descriptor(&d, 0xFFFF).unwrap();
    assert_eq!(h[0] >> 24 & 0x1f, 0b01011);
    assert_eq!(h[0] >> 29, 2);
    assert_eq!(h[0] & 0x3ff, 0);
    assert_eq!(h[0] >> 14 & 1, 1); // EP
    assert_eq!(h[0] >> 15 & 1, 1); // TD (force ECRC)
    assert_eq!(h[1] >> 16, 0x4295);
    assert_eq!(h[1] >> 13 & 7, 4);
    assert_eq!(h[1] & 0xfff, 0);
    assert_eq!(h[2], 0xA5C3_EE7F);
}

#[test]
fn cc_unsupported_request_without_data_and_ari() {
    let c = CcDesc { status: 1, byte_count: 4, requester_id: 0x0008, tag: 1, target_function: 0x3, ..CcDesc::default() };
    let h = tlp_from_cc_descriptor(&c.pack(), 0x0508).unwrap();
    assert_eq!(h[0] >> 29, 0); // no data
    assert_eq!(h[0] & 0x3ff, 0);
    assert_eq!(h[1] >> 16, 0x050B); // bus/dev kept, function 3
    assert_eq!(h[1] >> 13 & 7, 1);
    let ari = tlp_from_cc_descriptor_ari(&c.pack(), 0x0508, true).unwrap();
    assert_eq!(ari[1] >> 16, 0x0503);
    let bad = CcDesc { byte_count: 4097, ..CcDesc::default() };
    assert!(tlp_from_cc_descriptor(&bad.pack(), 0).is_err());
}

#[test]
fn rc_descriptor_from_completion_literal() {
    // CplD, TC2, length 16, completer 0x0100, SC, byte count 64, requester 0x0200, tag 0x33, lower address 0x24.
    let hdr = [0x4A00_0000 | 2 << 20 | 16, 0x0100_0040, 0x0200_3324];
    let d = rc_descriptor_from_tlp(&hdr, RcErrorCode::Normal, true).unwrap();
    // [A RC format]: 11:0 lower addr, 15:12 error code, 28:16 byte count, 30 request completed, 42:32 dword count,
    // 63:48 requester, 71:64 tag, 87:72 completer, 91:89 TC.
    assert_eq!(d, [0x4040_0024, 0x0200_0010, 0x0401_0033]);
    let u = RcDesc::unpack(&d);
    assert_eq!((u.completer_id, u.tag, u.tc, u.request_completed, u.error_code), (0x0100, 0x33, 2, true, 0));
}

#[test]
fn rc_error_codes_and_poison_and_ur() {
    for (b, c) in [
        (0, RcErrorCode::Normal),
        (1, RcErrorCode::Poisoned),
        (2, RcErrorCode::UrCaCrs),
        (3, RcErrorCode::NoDataOrByteCount),
        (4, RcErrorCode::AttrMismatch),
        (5, RcErrorCode::AddressError),
        (6, RcErrorCode::InvalidTag),
        (8, RcErrorCode::VfOrFlr),
        (9, RcErrorCode::CompletionTimeout),
    ] {
        assert_eq!(RcErrorCode::from_bits(b), Some(c));
        assert_eq!(c.bits(), b);
    }
    assert_eq!(RcErrorCode::from_bits(7), None);
    assert_eq!(RcErrorCode::from_bits(10), None);
    // UR completion without data, poisoned bit, locked type, attr NS|RO.
    let hdr = [dw0(0, 0b01011, 1, 0b011, 0, 0, 1, 0), 0x0100_2004, 0x0200_0500];
    let d = rc_descriptor_from_tlp(&hdr, RcErrorCode::UrCaCrs, true).unwrap();
    assert_eq!(get(&d, 15, 12), 2);
    assert_eq!(get(&d, 29, 29), 1);
    assert_eq!(get(&d, 42, 32), 0);
    assert_eq!(get(&d, 45, 43), 1);
    assert_eq!(get(&d, 46, 46), 1);
    assert_eq!(get(&d, 94, 92), 0b011);
    // Timeout dummy: only bit 30, function [55:48] and tag [71:64].
    let t = rc_descriptor_completion_timeout(0x07, 0x99);
    assert_eq!(get(&t, 15, 12), 9);
    assert_eq!(get(&t, 30, 30), 1);
    assert_eq!(get(&t, 55, 48), 7);
    assert_eq!(get(&t, 71, 64), 0x99);
    // Not a completion.
    assert!(rc_descriptor_from_tlp(&[dw0(0, 0, 0, 0, 0, 0, 0, 1), 0, 0], RcErrorCode::Normal, false).is_err());
}

#[test]
fn rc_descriptor_full_walk() {
    let r = RcDesc {
        lower_addr: 0xABC,
        error_code: 9,
        byte_count: 4096,
        locked: true,
        request_completed: true,
        dword_count: 1024,
        status: 2,
        poisoned: true,
        requester_id: 0x1234,
        tag: 0x56,
        completer_id: 0x789A,
        tc: 7,
        attr: 3,
    };
    let d = r.pack();
    assert_eq!(get(&d, 11, 0), 0xABC);
    assert_eq!(get(&d, 28, 16), 4096);
    assert_eq!(get(&d, 87, 72), 0x789A);
    assert_eq!(get(&d, 88, 88), 0);
    assert_eq!(get(&d, 94, 92), 3);
    assert_eq!(get(&d, 95, 95), 0);
    assert_eq!(RcDesc::unpack(&d), r);
}

/// A table of request headers (fmt/type/length/address layout per the PCIe header formats) that CQ and RQ carry.
fn request_headers() -> Vec<Vec<u32>> {
    vec![
        vec![dw0(0, 0, 3, 0b010, 0, 0, 0, 4), 0x0100_5A0F, 0x1234_5678],
        vec![dw0(1, 0, 0, 0, 1, 0, 0, 1), 0x0100_5A00, 0x0000_0002, 0x1234_5678],
        vec![dw0(3, 0, 7, 0b101, 2, 1, 1, 0), 0x0100_77C3, 0x0000_0001, 0x2345_6780],
        vec![dw0(2, 0b00010, 0, 0, 0, 0, 0, 1), 0x0100_010F, 0x0000_1000],
        vec![dw0(0, 0b00010, 0, 0, 0, 0, 0, 1), 0x0100_020F, 0x0000_1004],
        vec![dw0(0, 0b00001, 1, 0, 0, 0, 0, 2), 0x0100_03FF, 0x0000_2000],
        vec![dw0(3, 0b01110, 0, 0, 0, 0, 0, 4), 0x0100_04FF, 1, 0x8000],
        vec![dw0(2, 0b01100, 0, 0, 0, 0, 0, 2), 0x0100_05FF, 0x8000],
        vec![dw0(3, 0b01101, 2, 0, 0, 0, 0, 1), 0x0100_06FF, 1, 0x8008],
        vec![dw0(0, 0b00100, 0, 0, 0, 0, 0, 1), 0x0100_070F, 0x0113_0340],
        vec![dw0(2, 0b00100, 0, 0, 0, 0, 0, 1), 0x0100_080F, 0x0113_0AFC],
        vec![dw0(0, 0b00101, 0, 0, 0, 0, 0, 1), 0x0100_090F, 0x0213_0004],
        vec![dw0(2, 0b00101, 0, 0, 0, 0, 0, 1), 0x0100_0A0F, 0x0213_0004],
        vec![dw0(3, 0b10010, 1, 0, 0, 0, 0, 2), 0x0100_0B7E, 0xAAAA_1234, 0xDEAD_BEEF],
        vec![dw0(1, 0b10100, 0, 0, 0, 0, 0, 0), 0x0100_0C7F, 0, 0x1234_5678],
        vec![dw0(1, 0b10010, 0, 0, 0, 0, 0, 0), 0x0100_0D04, 0x1111_2222, 0x3333_4444],
        vec![dw0(1, 0b10100, 0, 0, 0, 0, 0, 0), 0x0100_0E10, 0, 0x8A01_8B02],
        vec![dw0(1, 0b10100, 0, 0, 0, 0, 0, 0), 0x0100_0F12, 0, 0x0000_000F],
        vec![dw0(1, 0b10100, 0, 0, 0, 0, 0, 0), 0x0100_1020, 0, 0],
    ]
}

#[test]
fn rq_roundtrip_every_header_kind() {
    for h in request_headers() {
        let d = rq_descriptor_from_tlp(&h, false, false).unwrap();
        // requester_id in: bus/device of the core (0x0100's high bits), function from the descriptor.
        let rid = (h[1] >> 16) as u16;
        let be = h[1] as u8;
        let back = tlp_from_rq_descriptor(&d, rid & 0xfff8, (h[1] >> 8) as u8, be & 0xf, be >> 4).unwrap();
        // Config requests carry only first_be (last_be 0 on the wire); messages carry the message code in DW1[7:0].
        let mut want = h.clone();
        let rt = descriptor_request_type(&d).unwrap();
        if rt.is_config() || rt.is_message() {
            want[1] &= !0xff;
        }
        if rt.is_config() {
            want[1] |= be as u32 & 0xf;
        } else if rt.is_message() {
            want[1] |= (d[3] >> 8) & 0xff;
        }
        assert_eq!(back, want, "{h:08x?}");
        // Root-port form: Requester ID Enable carries the whole bus/devfn.
        let d = rq_descriptor_from_tlp(&h, false, true).unwrap();
        assert_eq!(get(&d, 120, 120), 1);
        let back = tlp_from_rq_descriptor(&d, 0xFFFF, (h[1] >> 8) as u8, be & 0xf, be >> 4).unwrap();
        assert_eq!(back[1] >> 16, h[1] >> 16);
    }
}

#[test]
fn rq_memory_write_descriptor_literal_and_requester_rules() {
    // Endpoint non-ARI (Table 1 notes): [82:80] function, Requester ID Enable 0.
    let hdr = [dw0(2, 0, 1, 0b010, 0, 0, 0, 3), 0x0103_2A0F, 0x0000_4008];
    let d = rq_descriptor_from_tlp(&hdr, false, false).unwrap();
    let mut e = [0u32; 4];
    set(&mut e, 63, 2, 0x4008 >> 2);
    set(&mut e, 74, 64, 3);
    set(&mut e, 78, 75, 1);
    set(&mut e, 82, 80, 3); // function
    set(&mut e, 103, 96, 0x2A);
    set(&mut e, 123, 121, 1);
    set(&mut e, 126, 124, 0b010);
    assert_eq!(d, e);
    // Root port (Enable 1): bits 95:88 bus, 87:80 dev/function.
    let d = rq_descriptor_from_tlp(&hdr, false, true).unwrap();
    assert_eq!(get(&d, 95, 88), 0x01);
    assert_eq!(get(&d, 87, 80), 0x03);
    assert_eq!(get(&d, 120, 120), 1);
    // ARI endpoint: all 8 bits of [87:80] are the function.
    let hdr_ari = [dw0(2, 0, 0, 0, 0, 0, 0, 1), 0x0155_2A0F, 0x0000_4000];
    let d = rq_descriptor_from_tlp(&hdr_ari, true, false).unwrap();
    assert_eq!(get(&d, 87, 80), 0x55);
    let back = tlp_from_rq_descriptor_ex(
        &d,
        &RqHdrCtx { requester_id: 0x0100, tag: 0x2A, first_be: 0xF, last_be: 0, ari: true },
    )
    .unwrap();
    assert_eq!(back[1] >> 16, 0x0155);
    assert_eq!(rq_descriptor_tag(&d), 0x2A);
}

#[test]
fn rq_poison_ecrc_and_reserved_type() {
    let hdr = [dw0(2, 0, 0, 0, 0, 1, 1, 1), 0x0000_000F, 0x0000_4000];
    let d = rq_descriptor_from_tlp(&hdr, false, false).unwrap();
    assert_eq!(get(&d, 79, 79), 1); // poisoned request
    assert_eq!(get(&d, 127, 127), 1); // force ECRC
    let mut bad = d;
    set(&mut bad, 78, 75, 0b1111);
    assert!(tlp_from_rq_descriptor(&bad, 0, 0, 0, 0).is_err());
    let mut zero = d;
    set(&mut zero, 74, 64, 0);
    assert!(tlp_from_rq_descriptor(&zero, 0, 0, 0, 0).is_err());
}
