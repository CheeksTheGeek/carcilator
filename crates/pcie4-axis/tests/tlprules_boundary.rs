// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The TLP rules of `tlprules.rs` as pure functions, each constant pinned from both sides: the byte-count / lower-address tables against independent oracles over
//! their whole input space, and the request / completion rules at their edges. Written after a mutation run (tools/mutate, docs/ref/pcie-tl/mutation-report.md)
//! showed that the end-to-end negatives of the PG213 / P-tile / R-tile checkers left most constants free.

use pcie4_axis::tlprules::{CplTracker, Class, check_request, edge_first, edge_last, first_lower_bits, msg_rule, read_byte_count, tag10};

fn classes(h: &[u32]) -> Vec<Class> {
    check_request(h).into_iter().map(|f| f.class).collect()
}

/// DW0: fmt, type, TC, Attr[2] (ID-based ordering), Attr[1:0], TH, Length.
fn dw0(fmt: u8, ty: u8, tc: u8, attr: u8, th: bool, len: u32) -> u32 {
    u32::from(fmt) << 29 | u32::from(ty) << 24 | u32::from(tc) << 20 | u32::from(attr >> 2 & 1) << 18 | u32::from(th) << 16 | u32::from(attr & 3) << 12 | (len & 0x3ff)
}

fn mem3(fmt: u8, len: u32, first: u8, last: u8, addr: u32) -> Vec<u32> {
    vec![dw0(fmt, 0, 0, 0, false, len), u32::from(last) << 4 | u32::from(first), addr]
}

#[test]
fn byte_count_and_lower_address_tables_match_their_definition_for_every_input() {
    for count in 1..=40usize {
        for first in 0..16u8 {
            for last in 0..16u8 {
                // Table 2-40: the bytes from the first enabled byte of the first DW to the last enabled byte of the last DW
                let lo = if first == 0 { 3 } else { first.trailing_zeros() as usize };
                let hi_trim = if last == 0 { 0 } else { 3 - (7 - last.leading_zeros() as usize) };
                let want = if count == 1 {
                    if first == 0 { 1 } else { (7 - first.leading_zeros() as usize) - first.trailing_zeros() as usize + 1 }
                } else {
                    (count * 4).saturating_sub(lo + hi_trim).max(1)
                };
                assert_eq!(read_byte_count(count, first, last) as usize, want, "count {count} first {first:04b} last {last:04b}");
            }
        }
    }
    for first in 0..32u8 {
        let want = if first & 0xf == 0 { 0 } else { (first & 0xf).trailing_zeros() };
        assert_eq!(first_lower_bits(first), want, "first {first:#x}");
    }
    for be in 0..=255u8 {
        assert_eq!(edge_first(be), matches!(be, 0b1111 | 0b1110 | 0b1100 | 0b1000), "{be:#x}");
        assert_eq!(edge_last(be), matches!(be, 0b1111 | 0b0111 | 0b0011 | 0b0001), "{be:#x}");
    }
}

#[test]
fn message_codes_have_their_routing_and_payload() {
    for code in 0..=255u8 {
        let want = match code {
            0x20..=0x27 | 0x14 | 0x10 | 0x12 => Some((4, 0)),
            0x18 | 0x30 | 0x31 | 0x33 => Some((0, 0)),
            0x19 | 0x00 => Some((3, 0)),
            0x1b => Some((5, 0)),
            0x50 => Some((4, 1)),
            _ => None,
        };
        assert_eq!(msg_rule(code), want, "message code {code:#04x}");
    }
}

#[test]
fn ten_bit_tag_is_t9_t8_and_the_tag_byte() {
    for (t9, t8, tag) in [(false, false, 0u32), (true, false, 0xff), (false, true, 0x5a), (true, true, 0x01)] {
        let h0 = u32::from(t9) << 23 | u32::from(t8) << 19;
        let want = u16::from(t9) << 9 | u16::from(t8) << 8 | tag as u16;
        assert_eq!(tag10(&[h0, tag << 8]), want);
    }
}

#[test]
fn memory_request_byte_enables() {
    use Class::{Addr, Be};
    // one DW: Last DW BE must be 0
    assert_eq!(classes(&mem3(2, 1, 0xf, 0, 0x1000)), vec![]);
    assert_eq!(classes(&mem3(2, 1, 0xf, 0xf, 0x1000)), vec![Be]);
    assert_eq!(classes(&mem3(2, 1, 0xf, 1, 0x1000)), vec![Be]);
    // more than one DW: neither BE may be 0
    assert_eq!(classes(&mem3(2, 2, 0xf, 0xf, 0x1000)), vec![]);
    assert_eq!(classes(&mem3(2, 2, 1, 1, 0x1000)), vec![]);
    assert_eq!(classes(&mem3(2, 2, 0, 0xf, 0x1000)), vec![Be]);
    assert_eq!(classes(&mem3(2, 2, 0xf, 0, 0x1000)), vec![Be]);
    assert_eq!(classes(&mem3(2, 2, 0, 0, 0x1000)), vec![Be, Be]);
    // contiguity: required from three DWs up, and for two DWs that are not quadword aligned
    assert_eq!(classes(&mem3(2, 3, 0b0101, 0xf, 0x1000)), vec![Be]);
    assert_eq!(classes(&mem3(2, 3, 0xf, 0b0010, 0x1000)), vec![Be]);
    assert_eq!(classes(&mem3(2, 3, 0b1000, 0b0001, 0x1000)), vec![]);
    assert_eq!(classes(&mem3(2, 2, 0b0101, 0b0101, 0x1000)), vec![], "a quadword-aligned 2-DW request may be sparse");
    assert_eq!(classes(&mem3(2, 2, 0b0101, 0b0101, 0x1004)), vec![Be]);
    // a Memory Read with TH set repurposes the byte enable bits
    let mut h = mem3(0, 1, 0xf, 0xf, 0x1000);
    h[0] |= 1 << 16;
    assert_eq!(classes(&h), vec![]);
    let mut h = mem3(2, 1, 0xf, 0xf, 0x1000);
    h[0] |= 1 << 16;
    assert_eq!(classes(&h), vec![Be], "a write with TH is judged");
    // the 4 KB boundary: the request may end on it, not cross it
    assert_eq!(classes(&mem3(2, 2, 0xf, 0xf, 0xff8)), vec![]);
    assert_eq!(classes(&mem3(2, 2, 0xf, 0xf, 0xffc)), vec![Addr]);
    assert_eq!(classes(&mem3(2, 1, 0xf, 0, 0xffc)), vec![]);
    assert_eq!(classes(&mem3(2, 0, 0xf, 0xf, 0x1000)), vec![], "Length 0 is 1024 DWORDs: 4 KB from a 4 KB boundary");
    assert_eq!(classes(&mem3(2, 0, 0xf, 0xf, 0x1004)), vec![Addr]);
    // the 64-bit format is for addresses above 4 GB
    let wide = |addr: u64| vec![dw0(3, 0, 0, 0, false, 1), 0xf, (addr >> 32) as u32, addr as u32];
    assert_eq!(classes(&wide(0xffff_fffc)), vec![Addr]);
    assert_eq!(classes(&wide(0x1_0000_0000)), vec![]);
    assert_eq!(classes(&wide(0x8000_0000)), vec![Addr]);
}

#[test]
fn io_and_configuration_requests() {
    use Class::IoCfg;
    for ty in [0b00010u8, 0b00100, 0b00101] {
        let h = |fmt: u8, len: u32, last: u8, tc: u8, attr: u8| vec![dw0(fmt, ty, tc, attr, false, len), u32::from(last) << 4 | 0xf, 0x40];
        assert_eq!(classes(&h(0, 1, 0, 0, 0)), vec![], "type {ty:#07b}");
        assert_eq!(classes(&h(0, 2, 0, 0, 0)), vec![IoCfg]);
        assert_eq!(classes(&h(0, 1, 0xf, 0, 0)), vec![IoCfg]);
        assert_eq!(classes(&h(0, 1, 1, 0, 0)), vec![IoCfg]);
        assert_eq!(classes(&h(0, 1, 0, 1, 0)), vec![IoCfg]);
        assert_eq!(classes(&h(0, 1, 0, 7, 0)), vec![IoCfg]);
        assert_eq!(classes(&h(0, 1, 0, 0, 1)), vec![IoCfg], "NoSnoop");
        assert_eq!(classes(&h(0, 1, 0, 0, 2)), vec![IoCfg], "Relaxed Ordering");
        assert_eq!(classes(&h(0, 1, 0, 0, 4)), vec![], "ID-based ordering is not restricted");
        let mut w = h(1, 1, 0, 0, 0);
        w.push(0);
        assert_eq!(classes(&w), vec![IoCfg], "4-DW header");
    }
}

#[test]
fn atomic_operations() {
    use Class::{Addr, Atomic};
    let at = |ty: u8, len: u32, addr: u32| vec![dw0(2, ty, 0, 0, false, len), 0xf, addr];
    // FetchAdd (0b01100) and Swap (0b01101): 4 or 8 bytes at a natural alignment
    for ty in [0b01100u8, 0b01101] {
        assert_eq!(classes(&at(ty, 1, 0x1004)), vec![]);
        assert_eq!(classes(&at(ty, 2, 0x1008)), vec![]);
        assert_eq!(classes(&at(ty, 2, 0x1004)), vec![Atomic]);
        assert_eq!(classes(&at(ty, 3, 0x1000)), vec![Atomic]);
        assert_eq!(classes(&at(ty, 4, 0x1000)), vec![Atomic]);
    }
    // CompareSwap: two operands of 4, 8 or 16 bytes
    assert_eq!(classes(&at(0b01110, 2, 0x1004)), vec![]);
    assert_eq!(classes(&at(0b01110, 4, 0x1008)), vec![]);
    assert_eq!(classes(&at(0b01110, 4, 0x100c)), vec![Atomic]);
    assert_eq!(classes(&at(0b01110, 8, 0x1010)), vec![]);
    assert_eq!(classes(&at(0b01110, 8, 0x1018)), vec![Atomic]);
    for len in [1, 3, 5, 6, 7, 16] {
        assert_eq!(classes(&at(0b01110, len, 0x1000)), vec![Atomic], "CAS length {len}");
    }
    // an AtomicOp is a request with data: without it nothing is judged
    let nodata = vec![dw0(0, 0b01100, 0, 0, false, 3), 0xf, 0x1002];
    assert_eq!(classes(&nodata), vec![]);
    // 64-bit format below 4 GB
    let wide = |addr: u64| vec![dw0(3, 0b01100, 0, 0, false, 1), 0xf, (addr >> 32) as u32, addr as u32];
    assert_eq!(classes(&wide(0x8000_0000)), vec![Addr]);
    assert_eq!(classes(&wide(0x1_0000_0000)), vec![]);
}

#[test]
fn message_requests() {
    use Class::Msg;
    // INTx (code 0x20, route 100b = local, no payload): 4-DW header, TC 0
    let m = |fmt: u8, route: u8, tc: u8, code: u8, len: u32| {
        let mut h = vec![dw0(fmt, 0b10000 | route, tc, 0, false, len), u32::from(code), 0, 0];
        if fmt & 1 == 0 {
            h.truncate(3);
        }
        h
    };
    assert_eq!(classes(&m(1, 4, 0, 0x20, 0)), vec![]);
    assert_eq!(classes(&m(1, 4, 1, 0x20, 0)), vec![Msg], "TC");
    assert_eq!(classes(&m(1, 3, 0, 0x20, 0)), vec![Msg], "routing");
    assert_eq!(classes(&m(3, 4, 0, 0x20, 1)), vec![Msg], "payload on a message without");
    assert_eq!(classes(&m(0, 4, 0, 0x20, 0)), vec![Msg], "3-DW header");
    // Set_Slot_Power_Limit carries one DWORD
    assert_eq!(classes(&m(3, 4, 0, 0x50, 1)), vec![]);
    assert_eq!(classes(&m(1, 4, 0, 0x50, 0)), vec![Msg]);
    assert_eq!(classes(&m(3, 4, 0, 0x50, 2)), vec![Msg]);
    // an unknown code is not judged beyond the header size
    assert_eq!(classes(&m(1, 0, 3, 0x7e, 0)), vec![]);
    // PME_Turn_Off is routed as a broadcast from the Root Complex (011b)
    assert_eq!(classes(&m(1, 3, 0, 0x19, 0)), vec![]);
    assert_eq!(classes(&m(1, 4, 0, 0x19, 0)), vec![Msg]);
    assert_eq!(classes(&m(1, 5, 0, 0x1b, 0)), vec![]);
    assert_eq!(classes(&m(1, 0, 0, 0x30, 0)), vec![]);
    assert_eq!(classes(&m(1, 4, 0, 0x30, 0)), vec![Msg]);
}

/// A Memory Read request (3-DW header) of `len` DWORDs at `addr` with byte enables, tag `tag`, requester 0x0100; the completion header builder follows.
fn rd(len: u32, first: u8, last: u8, addr: u32, tag: u8) -> Vec<u32> {
    vec![dw0(0, 0, 0, 0, false, len), 0x0100 << 16 | u32::from(tag) << 8 | u32::from(last) << 4 | u32::from(first), addr]
}

fn cpl(data: bool, dc: u32, status: u8, bc: u32, lower: u32, tag: u8, tc: u8) -> Vec<u32> {
    vec![dw0(if data { 2 } else { 0 }, 0b01010, tc, 0, false, dc), u32::from(status) << 13 | (bc & 0xfff), 0x0100 << 16 | u32::from(tag) << 8 | lower]
}

#[test]
fn completion_fields_and_the_request_they_answer() {
    use Class::{CplFields, CplVsReq};
    let mut t = CplTracker::new(64, true);
    // a read of 16 DWORDs at 0x1000 answered by one completion
    t.on_request(&rd(16, 0xf, 0xf, 0x1000, 3));
    assert_eq!(t.pending(), 1);
    let c = |h: Vec<u32>, t: &mut CplTracker| t.on_completion(&h).into_iter().map(|f| f.class).collect::<Vec<_>>();
    assert_eq!(c(cpl(true, 16, 0, 64, 0, 3, 0), &mut t), vec![]);
    assert_eq!(t.pending(), 0);
    // status codes: 0, 1, 2 and 4 exist
    for (st, bad) in [(0u8, false), (1, false), (2, false), (3, true), (4, false), (5, true), (7, true)] {
        let mut t = CplTracker::new(64, true);
        let h = cpl(false, 0, st, 4, 0, 3, 0);
        let got = c(h, &mut t);
        assert_eq!(got.contains(&CplFields), bad, "status {st}");
    }
    // BCM
    let mut t = CplTracker::new(64, true);
    let mut h = cpl(false, 0, 0, 4, 0, 3, 0);
    h[1] |= 1 << 12;
    assert_eq!(c(h, &mut t), vec![CplFields]);
    // a completion without data: Byte Count 4, Lower Address 0
    let mut t = CplTracker::new(64, true);
    assert_eq!(c(cpl(false, 0, 0, 4, 0, 3, 0), &mut t), vec![]);
    assert_eq!(c(cpl(false, 0, 0, 8, 0, 3, 0), &mut t), vec![CplFields]);
    assert_eq!(c(cpl(false, 0, 0, 4, 1, 3, 0), &mut t), vec![CplFields]);
    assert_eq!(c(cpl(false, 0, 0, 4, 0x40, 3, 0), &mut t), vec![CplFields]);
    // TC of the completion equals the request's, Byte Count and Lower Address of the first completion follow Tables 2-40 / 2-41
    let mut t = CplTracker::new(64, true);
    t.on_request(&rd(1, 0b0010, 0, 0x2000, 4));
    assert_eq!(c(cpl(true, 1, 0, 1, 1, 4, 0), &mut t), vec![]);
    t.on_request(&rd(1, 0b0010, 0, 0x2000, 4));
    assert_eq!(c(cpl(true, 1, 0, 1, 0, 4, 0), &mut t), vec![CplVsReq], "Lower Address bit 0");
    t.on_request(&rd(1, 0b0010, 0, 0x2000, 4));
    assert_eq!(c(cpl(true, 1, 0, 2, 1, 4, 0), &mut t), vec![CplVsReq], "Byte Count");
    t.on_request(&rd(1, 0xf, 0, 0x2000, 4));
    assert_eq!(c(cpl(true, 1, 0, 4, 0, 4, 1), &mut t), vec![CplVsReq], "TC");
    // 4096 bytes: Byte Count 0
    t.on_request(&rd(1024, 0xf, 0xf, 0x0, 6));
    assert_eq!(c(cpl(true, 16, 0, 0, 0, 6, 0), &mut t), vec![]);
    // a successful completion of a read without data
    t.on_request(&rd(4, 0xf, 0xf, 0x3000, 7));
    assert_eq!(c(cpl(false, 0, 0, 16, 0, 7, 0), &mut t), vec![CplFields, CplVsReq]);
}

#[test]
fn split_completions_dword_count_and_read_completion_boundary() {
    use Class::Split;
    let c = |t: &mut CplTracker, h: Vec<u32>| t.on_completion(&h).into_iter().map(|f| f.class).collect::<Vec<_>>();
    // Length versus Byte Count and Lower Address of a completion that finishes the request
    let mut t = CplTracker::new(64, false);
    assert_eq!(c(&mut t, cpl(true, 2, 0, 4, 1, 1, 0)), vec![], "bytes 1..=4 are in two DWORDs");
    assert_eq!(c(&mut t, cpl(true, 3, 0, 4, 1, 1, 0)), vec![Split]);
    assert_eq!(c(&mut t, cpl(true, 11, 0, 40, 0, 1, 0)), vec![Split], "40 bytes are 10 DWORDs");
    assert_eq!(c(&mut t, cpl(true, 10, 0, 40, 0, 1, 0)), vec![]);
    // a chain: 64 B then 64 B at RCB 64, then the byte count and the lower address must follow
    let mut t = CplTracker::new(64, false);
    assert_eq!(c(&mut t, cpl(true, 16, 0, 128, 0, 2, 0)), vec![]);
    assert_eq!(c(&mut t, cpl(true, 16, 0, 64, 0x40, 2, 0)), vec![]);
    let mut t = CplTracker::new(64, false);
    assert_eq!(c(&mut t, cpl(true, 16, 0, 128, 0, 2, 0)), vec![]);
    assert_eq!(c(&mut t, cpl(true, 16, 0, 65, 0x40, 2, 0)), vec![Split], "Byte Count");
    let mut t = CplTracker::new(64, false);
    assert_eq!(c(&mut t, cpl(true, 16, 0, 128, 0, 2, 0)), vec![]);
    assert_eq!(c(&mut t, cpl(true, 16, 0, 64, 0x44, 2, 0)), vec![Split], "Lower Address");
    // the first of two completions has to end on an RCB boundary
    let mut t = CplTracker::new(64, false);
    assert_eq!(c(&mut t, cpl(true, 24, 0, 128, 0, 2, 0)), vec![Split]);
    let mut t = CplTracker::new(128, false);
    assert_eq!(c(&mut t, cpl(true, 16, 0, 128, 0, 2, 0)), vec![Split]);
    let mut t = CplTracker::new(128, false);
    assert_eq!(c(&mut t, cpl(true, 32, 0, 192, 0, 2, 0)), vec![]);
    // the boundary is a byte-address boundary, not a count of DWORDs: a first completion that starts at an odd DWORD
    let mut t = CplTracker::new(64, false);
    assert_eq!(c(&mut t, cpl(true, 15, 0, 100, 4, 2, 0)), vec![], "ends at offset 0x40");
    let mut t = CplTracker::new(64, false);
    assert_eq!(c(&mut t, cpl(true, 15, 0, 100, 8, 2, 0)), vec![Split], "ends at offset 0x44");
}

// ---- the completion tracker's view of requests, and the remaining request edges

#[test]
fn tracker_ignores_short_headers_and_follows_every_request_format() {
    use Class::{CplFields, CplVsReq};
    let cc = |t: &mut CplTracker, h: Vec<u32>| t.on_completion(&h).into_iter().map(|f| f.class).collect::<Vec<_>>();
    // headers of fewer than three DWORDs are never indexed
    let mut t = CplTracker::new(64, false);
    t.on_request(&[dw0(0, 0, 0, 0, false, 1), 0xf]);
    assert_eq!(t.pending(), 0);
    assert!(t.on_completion(&[dw0(0, 0b01010, 0, 0, false, 0), 4]).is_empty());
    // a 64-bit Memory Read is followed: its Lower Address is taken from DW3 (bits 6:2) and the first byte enable
    let wr = |addr: u64, first: u8, tag: u8| vec![dw0(1, 0, 0, 0, false, 1), u32::from(tag) << 8 | u32::from(first), (addr >> 32) as u32, addr as u32];
    let mut t = CplTracker::new(64, false);
    t.on_request(&wr(0x1_0000_007c, 0xf, 1));
    assert_eq!(t.pending(), 1);
    assert_eq!(cc(&mut t, cpl(true, 1, 0, 4, 0x7c, 1, 0)), vec![]);
    t.on_request(&wr(0x1_0000_007c, 0xf, 1));
    assert_eq!(cc(&mut t, cpl(true, 1, 0, 4, 0x78, 1, 0)), vec![CplVsReq]);
    t.on_request(&wr(0x1_0000_0044, 0b0100, 2));
    assert_eq!(cc(&mut t, cpl(true, 1, 0, 1, 0x46, 2, 0)), vec![], "one byte (byte 2 of the DWORD at 0x44): Lower Address 0x46");
    // formats 4 and above (prefixes) are not requests; 4-DW requests with data (format 3) are
    let mut t = CplTracker::new(64, false);
    t.on_request(&[dw0(4, 0, 0, 0, false, 1), 0xf, 0x1000]);
    assert_eq!(t.pending(), 0);
    t.on_request(&[dw0(3, 0b01100, 0, 0, false, 1), 0x0f | 3 << 8, 0, 0x1000]);
    assert_eq!(t.pending(), 1);
    // AtomicOp totals: FetchAdd / Swap: 4 x Length; CompareSwap: 2 x Length (two operands)
    let at = |ty: u8, len: u32, tag: u8| vec![dw0(2, ty, 0, 0, false, len), u32::from(tag) << 8 | 0xf, 0x1000];
    let mut t = CplTracker::new(64, false);
    t.on_request(&at(0b01100, 2, 4));
    assert_eq!(cc(&mut t, cpl(true, 2, 0, 8, 0, 4, 0)), vec![]);
    t.on_request(&at(0b01110, 4, 5));
    assert_eq!(cc(&mut t, cpl(true, 2, 0, 8, 0, 5, 0)), vec![]);
    t.on_request(&at(0b01110, 4, 5));
    assert!(cc(&mut t, cpl(true, 2, 0, 16, 0, 5, 0)).contains(&CplVsReq));
    // I/O and Configuration: 4 bytes, Lower Address 0
    for (ty, fmt, dc, data) in [(0b00010u8, 0u8, 1u32, true), (0b00100, 0, 1, true), (0b00101, 0, 1, true), (0b00010, 2, 0, false), (0b00100, 2, 0, false), (0b00101, 2, 0, false)] {
        let mut t = CplTracker::new(64, false);
        t.on_request(&[dw0(fmt, ty, 0, 0, false, 1), 6 << 8 | 0xf, 0x40]);
        assert_eq!(t.pending(), 1, "type {ty:#07b} fmt {fmt}");
        assert_eq!(cc(&mut t, cpl(data, dc, 0, 4, 0, 6, 0)), vec![], "type {ty:#07b} fmt {fmt}");
        t.on_request(&[dw0(fmt, ty, 0, 0, false, 1), 6 << 8 | 0xf, 0x40]);
        assert!(cc(&mut t, cpl(data, dc, 0, 8, 0, 6, 0)).contains(&CplVsReq), "byte count of an I/O / Configuration completion");
    }
    // the completion must have the request's Attr[1:0] (the No Snoop and Relaxed Ordering bits) and TC
    for attr in [1u8, 2] {
        let mut t = CplTracker::new(64, false);
        t.on_request(&[dw0(0, 0, 0, attr, false, 1), 8 << 8 | 0xf, 0x2000]);
        assert_eq!(cc(&mut t, cpl(true, 1, 0, 4, 0, 8, 0)), vec![CplVsReq], "attr {attr}");
        t.on_request(&[dw0(0, 0, 0, attr, false, 1), 8 << 8 | 0xf, 0x2000]);
        let mut h = cpl(true, 1, 0, 4, 0, 8, 0);
        h[0] |= u32::from(attr & 3) << 12;
        assert_eq!(cc(&mut t, h), vec![], "attr {attr}");
    }
    // a Locked completion is judged like a plain one; a write or a 4-DW completion format is not a completion
    let mut t = CplTracker::new(64, false);
    let mut h = cpl(false, 0, 3, 4, 0, 1, 0);
    h[0] = h[0] & !(0x1f << 24) | 0b01011 << 24;
    assert_eq!(cc(&mut t, h), vec![CplFields]);
    let mut h = cpl(false, 0, 3, 4, 0, 1, 0);
    h[0] |= 1 << 29;
    assert_eq!(cc(&mut t, h), vec![], "format 1 is not a completion");
    assert_eq!(cc(&mut t, cpl(false, 0, 3, 4, 0, 1, 0)), vec![CplFields]);
    let mut h = cpl(false, 0, 3, 4, 0, 1, 0);
    h[0] = h[0] & !(0x1f << 24);
    assert_eq!(cc(&mut t, h), vec![], "a write is not a completion");
}

#[test]
fn error_completions_are_checked_against_reads_and_successful_ones_against_everything() {
    use Class::CplVsReq;
    let cc = |t: &mut CplTracker, h: Vec<u32>| t.on_completion(&h).into_iter().map(|f| f.class).collect::<Vec<_>>();
    // a read answered by Unsupported Request: the completion still carries the bytes the request implies (2.3.1.1)
    let mut t = CplTracker::new(64, false);
    t.on_request(&rd(4, 0xf, 0xf, 0x1000, 2));
    assert_eq!(cc(&mut t, cpl(false, 0, 1, 16, 0, 2, 0)), vec![]);
    t.on_request(&rd(4, 0xf, 0xf, 0x1000, 2));
    assert!(cc(&mut t, cpl(false, 0, 1, 12, 0, 2, 0)).contains(&CplVsReq));
    // a configuration read answered by an error: Table 2-45 values only, no comparison with the request
    let mut t = CplTracker::new(64, false);
    t.on_request(&[dw0(0, 0b00100, 0, 0, false, 1), 3 << 8 | 0xf, 0x40]);
    assert!(!cc(&mut t, cpl(false, 0, 1, 4, 0, 3, 0)).contains(&CplVsReq));
    t.on_request(&[dw0(0, 0b00100, 0, 0, false, 1), 3 << 8 | 0xf, 0x40]);
    assert!(cc(&mut t, cpl(true, 1, 0, 8, 0, 3, 0)).contains(&CplVsReq));
    // the first completion of a split read carrying one DWORD: the chain starts (it does not end on an RCB boundary)
    let mut t = CplTracker::new(64, false);
    let got = cc(&mut t, cpl(true, 1, 0, 8, 0, 4, 0));
    assert_eq!(got, vec![Class::Split], "4 of 8 bytes delivered, the first completion must end at the RCB");
}

#[test]
fn byte_enable_rules_at_their_edges() {
    use Class::Be;
    // first_be 0001b is not an edge pattern for a request of three DWORDs: only the last DWORD's enables may be sparse at the other end
    assert_eq!(classes(&mem3(2, 3, 0b0001, 0xf, 0x1000)), vec![Be]);
    assert_eq!(classes(&mem3(2, 3, 0b0101, 0b0001, 0x1000)), vec![Be]);
    assert_eq!(classes(&mem3(2, 3, 0b1100, 0b0001, 0x1000)), vec![]);
    // a 64-bit Memory Read with TH set is a read (format bit 1 clear), like the 32-bit one
    let mut h = vec![dw0(1, 0, 0, 0, false, 1), 0xff, 1, 0x1000];
    h[0] |= 1 << 16;
    assert_eq!(classes(&h), vec![]);
}

#[test]
fn tracker_reads_both_byte_enables_and_the_address_bit_of_a_32_bit_request() {
    let cc = |t: &mut CplTracker, h: Vec<u32>| t.on_completion(&h).into_iter().map(|f| f.class).collect::<Vec<_>>();
    // a 2-DWORD read with the last byte enable 0001b: 8 - 0 - 3 = 5 bytes (Table 2-40); first / last are separate nibbles of DW1
    let mut t = CplTracker::new(64, false);
    t.on_request(&rd(2, 0xf, 0x1, 0x1000, 3));
    assert_eq!(cc(&mut t, cpl(true, 2, 0, 5, 0, 3, 0)), vec![]);
    // the address bit 2 of a 32-bit request is part of the Lower Address
    let mut t = CplTracker::new(64, false);
    t.on_request(&rd(1, 0xf, 0, 0x1044, 4));
    assert_eq!(cc(&mut t, cpl(true, 1, 0, 4, 0x44, 4, 0)), vec![]);
    // a 4-DWORD header of format 0 is a 32-bit request with a trailing DWORD: the address is DW2
    let mut t = CplTracker::new(64, false);
    let mut h = rd(1, 0xf, 0, 0x1044, 5);
    h.push(0x0000_0008);
    t.on_request(&h);
    assert_eq!(cc(&mut t, cpl(true, 1, 0, 4, 0x44, 5, 0)), vec![]);
    // a 3-DWORD slice of format 1 (a 64-bit request with a missing DWORD) is read as a 32-bit one and not indexed past its end
    let mut t = CplTracker::new(64, false);
    t.on_request(&[dw0(1, 0, 0, 0, false, 1), 6 << 8 | 0xf, 0x1044]);
    assert_eq!(t.pending(), 1);
}
