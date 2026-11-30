// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Boolean array data formats of the Jam language (spec "Data Management"): BIN, HEX, run-length compression (RLC) and the Advanced
//! Compression Algorithm (ACA); plus the file CRC (spec appendix B). Bit `i` of a result is array element `i`.

use crate::JamError;

/// BIN: one character per element, the first character is element 0 (spec appendix A: "ordered LSB first (on the left)").
pub fn bin(s: &str) -> Result<Vec<bool>, JamError> {
    s.chars().map(|c| match c {
        '0' => Ok(false),
        '1' => Ok(true),
        _ => Err(JamError::Syntax),
    }).collect()
}

/// HEX: four bits per character, the string is a number whose last digit holds elements 0 to 3 (defined here: the spec fixes neither
/// the digit order nor the bit order of HEX data). The length is four times the number of digits.
pub fn hex(s: &str) -> Result<Vec<bool>, JamError> {
    let mut v = Vec::with_capacity(s.len() * 4);
    for c in s.chars().rev() {
        let d = c.to_digit(16).ok_or(JamError::Syntax)?;
        for k in 0..4 {
            v.push((d >> k) & 1 == 1);
        }
    }
    Ok(v)
}

/// The 64 characters of the compressed formats (spec Figure 5): 0-9, A-Z, a-z, `_`, `@` are the values 0 to 63.
fn sext(c: char) -> Result<u32, JamError> {
    Ok(match c {
        '0'..='9' => c as u32 - '0' as u32,
        'A'..='Z' => c as u32 - 'A' as u32 + 10,
        'a'..='z' => c as u32 - 'a' as u32 + 36,
        '_' => 62,
        '@' => 63,
        _ => return Err(JamError::Syntax),
    })
}

/// Run-length compression (spec "Run-Length Data Compression"): blocks of an ID character (`010 type value count(3)`: type 0 constant,
/// 1 random; the value bit of a constant block), `count` characters giving the number of data bits (first character most significant,
/// six bits each), then for a random block the data characters (six bits each, least significant bit = lowest index).
pub fn rlc(s: &str) -> Result<Vec<bool>, JamError> {
    let c: Vec<char> = s.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < c.len() {
        let id = c[i] as u32;
        if id & 0xe0 != 0x40 {
            return Err(JamError::Syntax);
        }
        let random = id & 0x10 != 0;
        let value = id & 0x08 != 0;
        let nc = (id & 7) as usize;
        if nc == 0 || i + 1 + nc > c.len() {
            return Err(JamError::Syntax);
        }
        let mut n: u64 = 0;
        for &ch in &c[i + 1..=i + nc] {
            n = n << 6 | u64::from(sext(ch)?);
        }
        i += 1 + nc;
        if random {
            let nch = n.div_ceil(6) as usize;
            if i + nch > c.len() {
                return Err(JamError::Syntax);
            }
            for k in 0..n as usize {
                let v = sext(c[i + k / 6])?;
                out.push((v >> (k % 6)) & 1 == 1);
            }
            i += nch;
        } else {
            out.resize(out.len() + n as usize, value);
        }
    }
    Ok(out)
}

/// Pack ACA text characters into the compressed byte stream: six bits per character, least significant bit first (as RLC data).
pub fn aca_bytes(s: &str) -> Result<Vec<u8>, JamError> {
    let mut bytes = Vec::new();
    let (mut acc, mut nb) = (0u32, 0u32);
    for ch in s.chars() {
        acc |= sext(ch)? << nb;
        nb += 6;
        while nb >= 8 {
            bytes.push((acc & 0xff) as u8);
            acc >>= 8;
            nb -= 8;
        }
    }
    if nb > 0 {
        bytes.push(acc as u8);
    }
    Ok(bytes)
}

/// Inflate ACA bytes (spec "Advanced Compression Algorithm"): a 4-byte little-endian length of the uncompressed data, then sections in
/// a bit stream read least significant bit first: `0` + 3 literal bytes, or `1` + offset (N bits, N the bit length of the number of
/// bytes produced so far, at most 13) + a length byte (4..255) copied from `offset` bytes back. Reproduces the spec's Table 3 example.
pub fn aca_inflate(z: &[u8]) -> Result<Vec<u8>, JamError> {
    if z.len() < 4 {
        return Err(JamError::Syntax);
    }
    let total = u32::from_le_bytes([z[0], z[1], z[2], z[3]]) as usize;
    let mut pos = 32usize;
    let nbits = z.len() * 8;
    let get = |n: usize, pos: &mut usize| -> Result<u32, JamError> {
        if *pos + n > nbits {
            return Err(JamError::Syntax);
        }
        let mut v = 0u32;
        for k in 0..n {
            let p = *pos + k;
            v |= u32::from((z[p / 8] >> (p % 8)) & 1) << k;
        }
        *pos += n;
        Ok(v)
    };
    let mut out: Vec<u8> = Vec::with_capacity(total);
    while out.len() < total {
        if get(1, &mut pos)? == 0 {
            for _ in 0..3 {
                out.push(get(8, &mut pos)? as u8);
            }
        } else {
            let n = (usize::BITS - out.len().leading_zeros()).clamp(1, 13) as usize;
            let off = get(n, &mut pos)? as usize;
            let len = get(8, &mut pos)? as usize;
            if off == 0 || off > out.len() {
                return Err(JamError::Syntax);
            }
            for _ in 0..len {
                out.push(out[out.len() - off]);
            }
        }
    }
    out.truncate(total);
    Ok(out)
}

/// ACA text to array elements: inflate, then every byte is eight elements, least significant bit first.
pub fn aca(s: &str) -> Result<Vec<bool>, JamError> {
    let raw = aca_inflate(&aca_bytes(s)?)?;
    Ok(raw.iter().flat_map(|b| (0..8).map(move |k| (b >> k) & 1 == 1)).collect())
}

/// The CCITT CRC of appendix B (carriage returns excluded), compared with the value of the `CRC` statement.
pub fn crc16(bytes: &[u8]) -> u16 {
    let mut reg: u16 = 0xffff;
    for &b in bytes.iter().filter(|&&b| b != 13) {
        let mut x = b;
        for _ in 0..8 {
            let fb = (x ^ reg as u8) & 1;
            reg >>= 1;
            if fb == 1 {
                reg ^= 0x8408;
            }
            x >>= 1;
        }
    }
    !reg
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rlc_example_of_the_spec_is_256_bits() {
        // BOOLEAN vector[256] = RLC J2gR1My@x_Vl@NpvTs@h2;  (a constant-one block of 170, then a random block of 86)
        let v = rlc("J2gR1My@x_Vl@NpvTs@h2").unwrap();
        assert_eq!(v.len(), 256);
        assert!(v[..170].iter().all(|&b| b));
    }

    #[test]
    fn aca_table_3_inflates_to_the_sample_text() {
        let z = [0x18, 0, 0, 0, 0xC2, 0xC4, 0xC6, 0x90, 0x95, 0x99, 0xB5, 0x81, 0x33, 0xB4, 0x34, 0x6A, 0x6B, 0x6C, 0x9F, 0x01];
        assert_eq!(aca_inflate(&z).unwrap(), b"abcdefabcdefghijkldefabc");
    }

    #[test]
    fn crc_check_value() {
        // the CCITT CRC (init 0xFFFF, reflected 0x8408, complemented) of "123456789" is 0x906E
        assert_eq!(crc16(b"123456789"), 0x906E);
        assert_eq!(crc16(b"12345\r6789"), 0x906E);
    }

    #[test]
    fn crc_of_the_empty_file_is_the_complement_of_all_ones() {
        assert_eq!(crc16(b""), 0);
    }
}
