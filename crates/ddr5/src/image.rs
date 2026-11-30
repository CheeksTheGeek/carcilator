// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Memory image of one component (the DDR4/DDR3 convention): the materialised rows of the sparse array, little-endian binary.
//!
//! ```text
//! "DDR5IMG1" | u8 dq_bits | u32 nrows | nrows x ( u8 bank | u32 row | u32 cols | cols x u16 value | cols x u16 unknown )
//! ```
//!
//! `bank` is the flat bank index (bank group x banks per group + bank). An unknown bit set means the cell holds X. The on-die ECC
//! check bits are not part of the image: loading writes the data through the backdoor and the device derives the check bits from
//! it (a cell that was corrupted by an injected error is dumped as stored, i.e. corrupted).

use crate::memory::Memory;

pub const MAGIC: &[u8; 8] = b"DDR5IMG1";

/// Serialise every materialised row of `mem`.
pub fn encode(mem: &Memory, dq_bits: u32) -> Vec<u8> {
    let rows = mem.rows();
    let mut f = Vec::new();
    f.extend_from_slice(MAGIC);
    f.push(dq_bits as u8);
    f.extend_from_slice(&(rows.len() as u32).to_le_bytes());
    for (bank, row, val, unk) in rows {
        f.push(bank as u8);
        f.extend_from_slice(&row.to_le_bytes());
        f.extend_from_slice(&(val.len() as u32).to_le_bytes());
        for v in val {
            f.extend_from_slice(&v.to_le_bytes());
        }
        for u in unk {
            f.extend_from_slice(&u.to_le_bytes());
        }
    }
    f
}

/// Load an image written by [`encode`] into `mem` (backdoor: the cells hold the data, X cells stay X).
pub fn decode_into(mem: &mut Memory, buf: &[u8], dq_bits: u32) -> Result<(), String> {
    if buf.len() < 13 || &buf[..8] != MAGIC {
        return Err("not a DDR5IMG1 image".into());
    }
    if buf[8] as u32 != dq_bits {
        return Err(format!("image is for x{} components, this one is x{dq_bits}", buf[8]));
    }
    let n = u32::from_le_bytes(buf[9..13].try_into().unwrap()) as usize;
    let mut p = 13;
    let take = |p: &mut usize, k: usize| -> Result<&[u8], String> {
        let s = buf.get(*p..*p + k).ok_or("truncated image")?;
        *p += k;
        Ok(s)
    };
    for _ in 0..n {
        let h = take(&mut p, 9)?;
        let bank = h[0] as u32;
        let row = u32::from_le_bytes(h[1..5].try_into().unwrap());
        let cols = u32::from_le_bytes(h[5..9].try_into().unwrap()) as usize;
        if cols != mem.cols() {
            return Err(format!("image row has {cols} columns, this device has {}", mem.cols()));
        }
        let vals = take(&mut p, 2 * cols)?.to_vec();
        let unks = take(&mut p, 2 * cols)?.to_vec();
        for c in 0..cols {
            let v = u16::from_le_bytes([vals[2 * c], vals[2 * c + 1]]);
            let u = u16::from_le_bytes([unks[2 * c], unks[2 * c + 1]]);
            mem.backdoor(bank, row, c as u32, v, u);
        }
    }
    if p != buf.len() {
        return Err("trailing bytes after the last row".into());
    }
    Ok(())
}

pub fn dump(mem: &Memory, path: &str, dq_bits: u32) -> std::io::Result<()> {
    std::fs::write(path, encode(mem, dq_bits))
}

pub fn load(mem: &mut Memory, path: &str, dq_bits: u32) -> Result<(), String> {
    let buf = std::fs::read(path).map_err(|e| e.to_string())?;
    decode_into(mem, &buf, dq_bits)
}
