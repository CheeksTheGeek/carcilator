// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The eARC RX Capabilities Data Structure (HDMI 2.1 section 9.5.3.6, Tables 9-41 to 9-44): builder, parser and the validity check of [`EarcRule::CdsStructure`],
//! [`EarcRule::CdsBlocks`] and [`EarcRule::CdsLayout`].

use crate::earc_rules::EarcRule;
use crate::mutation::lim;

/// Capabilities Data Structure version (Table 9-41, byte 0).
pub const VERSION: u8 = 0x01;
pub const MAX_LEN: usize = 256;

/// One Capabilities Block (Table 9-42): BLOCK_ID and its payload.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Block {
    pub id: u8,
    pub payload: Vec<u8>,
}

impl Block {
    /// The Audio Stream Layout block (Table 9-44).
    pub fn audio_stream_layout(supports_ai: bool, one_bit: u8, multi_ch: u8) -> Block {
        Block { id: 3, payload: vec![u8::from(supports_ai) << 7 | (one_bit & 7) << 3 | (multi_ch & 7)] }
    }
}

/// Serialise: version, blocks, End Marker when the structure does not end at offset 255.
pub fn build(blocks: &[Block]) -> Vec<u8> {
    let mut v = vec![VERSION];
    for b in blocks {
        v.push(b.id & 0x1F);
        v.push(b.payload.len() as u8);
        v.extend_from_slice(&b.payload);
    }
    if v.len() < MAX_LEN {
        v.push(0);
    }
    v
}

/// Parse the blocks (stops at the End Marker); `None` for a truncated block.
pub fn parse(d: &[u8]) -> Option<Vec<Block>> {
    let mut v = Vec::new();
    let mut i = 1;
    while i < d.len() {
        let id = d[i] & 0x1F;
        if d[i] == 0 {
            break;
        }
        let len = *d.get(i + 1)? as usize;
        let payload = d.get(i + 2..i + 2 + len)?.to_vec();
        v.push(Block { id, payload });
        i += 2 + len;
    }
    Some(v)
}

/// The rules a Capabilities Data Structure breaks.
pub fn check(d: &[u8]) -> Vec<EarcRule> {
    let mut r = Vec::new();
    if d.first().copied() != Some(VERSION) || d.len() > lim("V21.cds_len.max", MAX_LEN as i64) as usize {
        r.push(EarcRule::CdsStructure);
    }
    let (mut i, mut seen, mut blocks_bad, mut layout_bad, mut end_ok) = (1usize, [false; 32], false, false, d.len() >= MAX_LEN);
    while i < d.len() {
        if d[i] == 0 {
            end_ok = true;
            break;
        }
        let hdr = d[i];
        let (id, res) = (hdr & 0x1F, hdr >> 5);
        let len = d.get(i + 1).copied().unwrap_or(0) as usize;
        if res != 0 || !(1..=3).contains(&id) || seen[id as usize] || (len as i64) < lim("V21.cds_payload.min", 1) || i + 2 + len > d.len() {
            blocks_bad = true;
        }
        seen[id as usize] = true;
        if id == 3 {
            let p = d.get(i + 2).copied().unwrap_or(0);
            if len != 1 || p & 0x40 != 0 || (p >> 3) & 7 > lim("V21.cds_one_bit.max", 1) as u8 || p & 7 > lim("V21.cds_multi.max", 2) as u8 {
                layout_bad = true;
            }
        }
        i += 2 + len;
    }
    if !end_ok && d.len() < MAX_LEN {
        r.push(EarcRule::CdsStructure);
    }
    if blocks_bad {
        r.push(EarcRule::CdsBlocks);
    }
    if layout_bad {
        r.push(EarcRule::CdsLayout);
    }
    r.sort();
    r.dedup();
    r
}

/// Has the structure ended: an End Marker at a block boundary, or the full 256 bytes?
pub fn complete(d: &[u8]) -> bool {
    if d.len() >= MAX_LEN {
        return true;
    }
    let mut i = 1;
    while i < d.len() {
        if d[i] == 0 {
            return true;
        }
        let Some(len) = d.get(i + 1) else {
            return false;
        };
        i += 2 + *len as usize;
    }
    false
}
