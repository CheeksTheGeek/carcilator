// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Per-component memory image: the bytes the device has written (or the backdoor has loaded), little-endian binary.
//!
//! ```text
//! "LP2IMG01" | u8 dq_bits | u32 nruns | nruns x ( u64 byte address | u32 len | len x u8 value | len x u8 unknown mask )
//! ```
//!
//! A byte whose unknown mask bit is set holds X in that bit. `load` writes through the backdoor. The byte address is the
//! device's own linear address (SDRAM: ((bank x rows + row) x cols + col) x bus bytes + lane; NVM: the array byte address).

use lpddr2::memory::Memory;
use std::io::Write;

const MAGIC: &[u8; 8] = b"LP2IMG01";

/// Write every allocated byte of `mem` to `path` (consecutive addresses merged into runs).
pub fn dump(mem: &Memory, path: &str, dq_bits: u32) -> std::io::Result<()> {
    let all = mem.dump();
    let mut runs: Vec<(u64, Vec<u8>, Vec<u8>)> = Vec::new();
    for (a, v, u) in all {
        match runs.last_mut() {
            Some((base, vs, us)) if *base + vs.len() as u64 == a => {
                vs.push(v);
                us.push(u);
            }
            _ => runs.push((a, vec![v], vec![u])),
        }
    }
    let mut f = std::io::BufWriter::new(std::fs::File::create(path)?);
    f.write_all(MAGIC)?;
    f.write_all(&[dq_bits as u8])?;
    f.write_all(&(runs.len() as u32).to_le_bytes())?;
    for (a, vs, us) in &runs {
        f.write_all(&a.to_le_bytes())?;
        f.write_all(&(vs.len() as u32).to_le_bytes())?;
        f.write_all(vs)?;
        f.write_all(us)?;
    }
    f.flush()
}

/// Load an image written by [`dump`] into `mem`.
pub fn load(mem: &mut Memory, path: &str, dq_bits: u32) -> Result<(), String> {
    let buf = std::fs::read(path).map_err(|e| e.to_string())?;
    if buf.len() < 13 || &buf[..8] != MAGIC {
        return Err("not an LP2IMG01 image".into());
    }
    if buf[8] as u32 != dq_bits {
        return Err(format!("image is for x{} components, this one is x{dq_bits}", buf[8]));
    }
    let n = u32::from_le_bytes(buf[9..13].try_into().unwrap()) as usize;
    let mut p = 13;
    let mut take = |k: usize| -> Result<&[u8], String> {
        let s = buf.get(p..p + k).ok_or("truncated image")?;
        p += k;
        Ok(s)
    };
    for _ in 0..n {
        let h = take(12)?;
        let addr = u64::from_le_bytes(h[0..8].try_into().unwrap());
        let len = u32::from_le_bytes(h[8..12].try_into().unwrap()) as usize;
        let vs = take(len)?.to_vec();
        let us = take(len)?.to_vec();
        for i in 0..len {
            mem.write(addr + i as u64, vs[i], us[i]);
        }
    }
    Ok(())
}
