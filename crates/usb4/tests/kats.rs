// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Known answers of the USB4 Specification 2.0 Appendix A (HEC, Control Packet CRC) and of the examples in Chapter 10 and 5. They settle bit and byte order before anything uses the codecs.

use usb4::codec::*;

#[test]
fn hec_examples_of_appendix_a1() {
    // Figure A-1: PDF/SuppID/Rsvd byte, HopID byte, Length byte, HEC byte
    for (h, want) in [(0xd0ff13u32, 0xd4u8), (0xf0df11, 0x37), (0x100108, 0xda), (0x080100, 0x11)] {
        assert_eq!(hec(h), want, "HEC of {h:06x}");
    }
}

#[test]
fn idle_packet_header_is_08_01_00_11() {
    // Figure 5-5
    assert_eq!(with_hec(0x0801_0000), 0x0801_0011);
}

#[test]
fn control_packet_crc_examples_of_table_a1() {
    // Example 1, Read Request: Route String High, Low, Payload DW 0
    assert_eq!(ctrl_crc(&[0, 0, 0x0400_2000]), 0x2fc9_67ac);
    // Example 2, Read Response: Route String High, Low, Payload DW 0, Payload DW 1
    assert_eq!(ctrl_crc(&[0x8000_0000, 0, 0x0428_2000, 0x1578_8086]), 0x5a9b_0181);
}

#[test]
fn dp_clock_sync_example_of_figure_10_68() {
    // DW0 header, DW1..DW2 reserved, DW3 window count, DW4 FLC[31:0], DW5 FLC[63:32], DW6 FLC[71:64], DW7 reserved, DW8 CRC32; bytes as printed (byte 0 first)
    // the figure prints the bytes of a DW from bit 31 down to bit 0
    let p = [0u32, 0, 0, 0x0973_2fc6, 0xcafd_4002, 0x3456_789a, 0x0000_0012, 0, 0];
    assert_eq!(clock_sync_crc(&p), 0x4764_790a);
}

#[test]
fn hec_corrects_every_single_bit_error_and_flags_every_double_bit_error() {
    let h = with_hec(0x3123_4500);
    assert_eq!(fix_hec(h), Fix::Clean(h));
    for b in 0..32 {
        assert_eq!(fix_hec(h ^ (1 << b)), Fix::Corrected(h, b), "bit {b}");
        for c in (b + 1)..32 {
            assert_eq!(fix_hec(h ^ (1 << b) ^ (1 << c)), Fix::Bad, "bits {b} {c}");
        }
    }
}

#[test]
fn ecc_corrects_every_single_bit_error_and_flags_every_double_bit_error() {
    let w = with_ecc(0x8000_6a00);
    assert_eq!(fix_ecc(w), Fix::Clean(w));
    for b in 0..32 {
        assert_eq!(fix_ecc(w ^ (1 << b)), Fix::Corrected(w, b), "bit {b}");
        for c in (b + 1)..32 {
            assert_eq!(fix_ecc(w ^ (1 << b) ^ (1 << c)), Fix::Bad, "bits {b} {c}");
        }
    }
}
