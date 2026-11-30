// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Per-component memory image (D8: images, snapshots): the allocated rows of the sparse array, little-endian binary.
//!
//! ```text
//! "DDR3IMG1" | u8 dq_bits | u32 nrows | nrows x ( u8 ba | u32 row | u32 cols | cols x u16 value | cols x u16 unknown )
//! ```
//!
//! A cell whose unknown bit is set holds X. `load` writes the values with the backdoor (so the cells hold known data); X
//! cells are loaded as X.

use ddr3::memory::Memory;
use ddr3::{Addr, Bits};
use std::io::{Read, Write};

const MAGIC: &[u8; 8] = b"DDR3IMG1";

/// Write every allocated row of `mem` to `path`.
pub fn dump(mem: &Memory, path: &str, dq_bits: u32) -> std::io::Result<()> {
    let rows = mem.rows();
    let mut f = std::io::BufWriter::new(std::fs::File::create(path)?);
    f.write_all(MAGIC)?;
    f.write_all(&[dq_bits as u8])?;
    f.write_all(&(rows.len() as u32).to_le_bytes())?;
    for (ba, row, val, unk) in rows {
        f.write_all(&[ba as u8])?;
        f.write_all(&row.to_le_bytes())?;
        f.write_all(&(val.len() as u32).to_le_bytes())?;
        for v in val {
            f.write_all(&v.to_le_bytes())?;
        }
        for u in unk {
            f.write_all(&u.to_le_bytes())?;
        }
    }
    f.flush()
}

/// Load an image written by [`dump`] into `mem`.
pub fn load(mem: &mut Memory, path: &str, dq_bits: u32) -> Result<(), String> {
    let mut f = std::io::BufReader::new(std::fs::File::open(path).map_err(|e| e.to_string())?);
    let mut buf = Vec::new();
    f.read_to_end(&mut buf).map_err(|e| e.to_string())?;
    if buf.len() < 13 || &buf[..8] != MAGIC {
        return Err("not a DDR3IMG1 image".into());
    }
    if buf[8] as u32 != dq_bits {
        return Err(format!(
            "image is for x{} components, this one is x{dq_bits}",
            buf[8]
        ));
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
        let ba = h[0] as u32;
        let row = u32::from_le_bytes(h[1..5].try_into().unwrap());
        let cols = u32::from_le_bytes(h[5..9].try_into().unwrap()) as usize;
        let vals = take(&mut p, 2 * cols)?.to_vec();
        let unks = take(&mut p, 2 * cols)?.to_vec();
        for c in 0..cols {
            let v = u16::from_le_bytes([vals[2 * c], vals[2 * c + 1]]) as u32;
            let u = u16::from_le_bytes([unks[2 * c], unks[2 * c + 1]]) as u32;
            mem.write(
                Addr {
                    ba,
                    row,
                    col: c as u32,
                },
                Bits::new(v, u),
                u16::MAX,
            );
        }
    }
    Ok(())
}
