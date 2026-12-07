// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Per-component memory image (GD8): the allocated rows of the sparse array, little-endian binary.
//!
//! ```text
//! "GDDR4IM1" | u32 nrows | nrows x ( u8 bank | u32 row | u32 cols | cols x u32 value | cols x u32 unknown )
//! ```
//!
//! A cell whose unknown bit is set holds X. `load` writes the values with the backdoor; X cells are loaded as X.

use gddr4::memory::Memory;
use gddr4::{Addr, Bits};
use std::io::{Read, Write};

const MAGIC: &[u8; 8] = b"GDDR4IM1";

/// Write every allocated row of `mem` to `path`.
pub fn dump(mem: &Memory, path: &str) -> std::io::Result<()> {
    let rows = mem.rows();
    let mut f = std::io::BufWriter::new(std::fs::File::create(path)?);
    f.write_all(MAGIC)?;
    f.write_all(&(rows.len() as u32).to_le_bytes())?;
    for (bank, row, val, unk) in rows {
        f.write_all(&[bank as u8])?;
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
pub fn load(mem: &mut Memory, path: &str) -> Result<(), String> {
    let mut f = std::io::BufReader::new(std::fs::File::open(path).map_err(|e| e.to_string())?);
    let mut buf = Vec::new();
    f.read_to_end(&mut buf).map_err(|e| e.to_string())?;
    if buf.len() < 12 || &buf[..8] != MAGIC {
        return Err("not a GDDR4IM1 image".into());
    }
    let n = u32::from_le_bytes(buf[8..12].try_into().unwrap()) as usize;
    let mut p = 12;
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
        let vals = take(&mut p, 4 * cols)?.to_vec();
        let unks = take(&mut p, 4 * cols)?.to_vec();
        for c in 0..cols {
            let v = u32::from_le_bytes(vals[4 * c..4 * c + 4].try_into().unwrap());
            let u = u32::from_le_bytes(unks[4 * c..4 * c + 4].try_into().unwrap());
            mem.write(Addr { bank, row, col: c as u32 }, Bits::new(v, u), u32::MAX);
        }
    }
    Ok(())
}
