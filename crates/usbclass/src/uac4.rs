// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Audio 4.0 extended descriptors (`Audio4_with_Errata_and_ECN_through_November_30_2026.txt`, Tables 4-14, 4-15, 4-42, 4-43, A-10, A-11):
//! 16-bit `wLength` / `wDescriptorType` / `wDescriptorSubtype` descriptors that an Audio 4.0 function returns apart from the
//! configuration descriptor. The walker is bounded (at most 4096 descriptors) and reads through [`crate::bytes::B`].

use crate::bytes::B;
use crate::rules::{Rule, Vs};

/// Judge a concatenation of extended descriptors: `wDescriptorType` EXT_INTERFACE (0001h), a defined subtype, unique `wDescriptorID`,
/// Clock Source 22 bytes with `dOptControls` zero, Input Terminal 22 + 2n, Clock Selector 18 + 2p.
pub fn validate_ext(blob: &[u8], vs: &mut Vs) {
    let b = B(blob);
    let mut i = 0;
    let mut ids: Vec<u16> = Vec::new();
    for _ in 0..4096 {
        if i >= blob.len() {
            return;
        }
        let l = usize::from(b.u16(i));
        if l < 10 || i + l > blob.len() {
            vs.viol(Rule::UacExt, format!("extended descriptor at {i} has wLength {l} in {} bytes", blob.len()));
            return;
        }
        let d = b.sub(i, l);
        if d.u16(2) != 1 {
            vs.viol(Rule::UacExt, format!("extended descriptor at {i}: wDescriptorType {:#x}", d.u16(2)));
        }
        let sub = d.u16(4);
        if !(1..=0x12).contains(&sub) && sub != 0xFF && sub != 0x101 && sub != 0x102 && sub != 0x201 {
            vs.viol(Rule::UacExt, format!("extended descriptor at {i}: wDescriptorSubtype {sub:#x}"));
        }
        let id = d.u16(6);
        if ids.contains(&id) {
            vs.viol(Rule::UacExt, format!("wDescriptorID {id} is not unique"));
        }
        ids.push(id);
        match sub {
            0x000B if l != 22 || d.u32(16) != 0 => vs.viol(Rule::UacExt, format!("Clock Source descriptor of {l} bytes, dOptControls {:#x}", d.u32(16))),
            0x0002 if l < 22 || l != 22 + 2 * usize::from(d.u16(20)) => vs.viol(Rule::UacExt, format!("Input Terminal of {l} bytes for {} cluster IDs", d.u16(20))),
            0x000C if l != 18 + 2 * usize::from(d.u16(16)) => vs.viol(Rule::UacExt, format!("Clock Selector of {l} bytes for {} input pins", d.u16(16))),
            _ => {}
        }
        i += l;
    }
    vs.viol(Rule::UacExt, "more than 4096 extended descriptors".into());
}

fn put16(v: &mut Vec<u8>, x: u16) {
    v.extend_from_slice(&x.to_le_bytes());
}

/// A Clock Source, an Input Terminal with one cluster and a Clock Selector with two inputs, in extended form.
pub fn ext_model() -> Vec<u8> {
    let mut v = Vec::new();
    // Clock Source: wLength 22, type 1, subtype 0Bh, ID 1, string 0, clock ID 4, attributes 1, domain 0, dOptControls 0, reference 0
    for x in [22u16, 1, 0x000B, 1, 0, 4, 1, 0, 0, 0, 0] {
        put16(&mut v, x);
    }
    // Input Terminal with one cluster descriptor ID: wLength 24
    for x in [24u16, 1, 0x0002, 2, 0, 1, 4, 0, 0, 2, 1, 7] {
        put16(&mut v, x);
    }
    // Clock Selector with two inputs: wLength 22
    for x in [22u16, 1, 0x000C, 3, 0, 5, 0, 0, 2, 4, 4] {
        put16(&mut v, x);
    }
    v
}
