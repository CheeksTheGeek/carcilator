// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! AES-256-GCM (NIST SP 800-38D) for CXL IDE, implemented here from the algorithm description (FIPS 197, SP 800-38D): no dependency, no code from any library. Licence note:
//! nothing is copied; the crates `aes` / `aes-gcm` (MIT / Apache-2.0) were not added because the lane builds offline. Known-answer tests: the GCM test cases 13, 14 and 15
//! of the GCM specification (McGrew / Viega) in `tests/ide.rs`. The implementation is table-free where cheap and NOT constant-time: it is a model, not a product.

/// The AES S-box computed from its definition (multiplicative inverse in GF(2^8) followed by the affine transformation).
fn sbox() -> [u8; 256] {
    let mut s = [0u8; 256];
    let (mut p, mut q) = (1u8, 1u8);
    loop {
        // p * 3
        p = p ^ (p << 1) ^ if p & 0x80 != 0 { 0x1B } else { 0 };
        // q / 3
        q ^= q << 1;
        q ^= q << 2;
        q ^= q << 4;
        if q & 0x80 != 0 {
            q ^= 0x09;
        }
        let x = q ^ q.rotate_left(1) ^ q.rotate_left(2) ^ q.rotate_left(3) ^ q.rotate_left(4);
        s[p as usize] = x ^ 0x63;
        if p == 1 {
            break;
        }
    }
    s[0] = 0x63;
    s
}

fn xtime(x: u8) -> u8 {
    (x << 1) ^ if x & 0x80 != 0 { 0x1B } else { 0 }
}

/// An AES-256 key schedule (14 rounds).
#[derive(Clone)]
pub struct Aes256 {
    rk: [[u8; 16]; 15],
    sb: [u8; 256],
}

impl std::fmt::Debug for Aes256 {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Aes256(..)")
    }
}

impl Aes256 {
    pub fn new(key: &[u8; 32]) -> Aes256 {
        let sb = sbox();
        let mut w = [[0u8; 4]; 60];
        for i in 0..8 {
            w[i].copy_from_slice(&key[4 * i..4 * i + 4]);
        }
        let mut rcon = 1u8;
        for i in 8..60 {
            let mut t = w[i - 1];
            if i % 8 == 0 {
                t = [sb[t[1] as usize] ^ rcon, sb[t[2] as usize], sb[t[3] as usize], sb[t[0] as usize]];
                rcon = xtime(rcon);
            } else if i % 8 == 4 {
                t = [sb[t[0] as usize], sb[t[1] as usize], sb[t[2] as usize], sb[t[3] as usize]];
            }
            for j in 0..4 {
                w[i][j] = w[i - 8][j] ^ t[j];
            }
        }
        let mut rk = [[0u8; 16]; 15];
        for r in 0..15 {
            for c in 0..4 {
                rk[r][4 * c..4 * c + 4].copy_from_slice(&w[4 * r + c]);
            }
        }
        Aes256 { rk, sb }
    }

    pub fn encrypt_block(&self, b: &[u8; 16]) -> [u8; 16] {
        let mut s = *b;
        for i in 0..16 {
            s[i] ^= self.rk[0][i];
        }
        for r in 1..15 {
            // SubBytes + ShiftRows
            let mut t = [0u8; 16];
            for c in 0..4 {
                for row in 0..4 {
                    t[4 * c + row] = self.sb[s[4 * ((c + row) % 4) + row] as usize];
                }
            }
            if r < 14 {
                // MixColumns
                for c in 0..4 {
                    let a = [t[4 * c], t[4 * c + 1], t[4 * c + 2], t[4 * c + 3]];
                    let x = a[0] ^ a[1] ^ a[2] ^ a[3];
                    for row in 0..4 {
                        s[4 * c + row] = a[row] ^ x ^ xtime(a[row] ^ a[(row + 1) % 4]);
                    }
                }
            } else {
                s = t;
            }
            for i in 0..16 {
                s[i] ^= self.rk[r][i];
            }
        }
        s
    }
}

/// Multiplication in GF(2^128) with the GCM bit order (SP 800-38D 6.3).
fn gmul(x: u128, y: u128) -> u128 {
    let mut z = 0u128;
    let mut v = y;
    for i in 0..128 {
        if (x >> (127 - i)) & 1 == 1 {
            z ^= v;
        }
        v = if v & 1 == 1 { (v >> 1) ^ (0xE1u128 << 120) } else { v >> 1 };
    }
    z
}

/// An AES-256-GCM invocation with a 96-bit IV, built up incrementally: the plaintext / ciphertext is processed in pieces (`crypt`), the additional authenticated data is given
/// in pieces too (`aad`), and `tag` finishes the invocation. The AAD must be complete before the first `crypt` call.
#[derive(Clone, Debug)]
pub struct Gcm {
    aes: Aes256,
    h: u128,
    ghash: u128,
    j0: [u8; 16],
    ctr: u32,
    aad_len: u64,
    c_len: u64,
    buf: Vec<u8>,
    ks: Vec<u8>,
    in_aad: bool,
}

impl Gcm {
    pub fn new(key: &[u8; 32], iv: &[u8; 12]) -> Gcm {
        Gcm::new_iv(key, iv)
    }

    /// Any IV length (SP 800-38D 7.1 step 2: a 96-bit IV gives `IV || 0^31 || 1`, any other length is hashed). CXL IDE uses 96 bits; the other lengths exist for the NIST CAVP vectors.
    pub fn new_iv(key: &[u8; 32], iv: &[u8]) -> Gcm {
        assert!(!iv.is_empty(), "empty IV");
        let aes = Aes256::new(key);
        let h = u128::from_be_bytes(aes.encrypt_block(&[0u8; 16]));
        let mut j0 = [0u8; 16];
        if iv.len() == 12 {
            j0[..12].copy_from_slice(iv);
            j0[15] = 1;
        } else {
            let mut g = 0u128;
            for c in iv.chunks(16) {
                let mut b = [0u8; 16];
                b[..c.len()].copy_from_slice(c);
                g = gmul(g ^ u128::from_be_bytes(b), h);
            }
            g = gmul(g ^ (iv.len() as u128 * 8), h);
            j0 = g.to_be_bytes();
        }
        // the counter of the first data block is inc32(J0)
        let ctr = u32::from_be_bytes([j0[12], j0[13], j0[14], j0[15]]);
        Gcm { aes, h, ghash: 0, j0, ctr, aad_len: 0, c_len: 0, buf: vec![], ks: vec![], in_aad: true }
    }

    fn absorb(&mut self, blocks: &[u8]) {
        for c in blocks.chunks(16) {
            let mut b = [0u8; 16];
            b[..c.len()].copy_from_slice(c);
            self.ghash = gmul(self.ghash ^ u128::from_be_bytes(b), self.h);
        }
    }

    /// Additional authenticated data (before any data).
    pub fn aad(&mut self, a: &[u8]) {
        assert!(self.in_aad, "AAD after data");
        self.aad_len += a.len() as u64;
        self.buf.extend_from_slice(a);
        let full = self.buf.len() / 16 * 16;
        let blocks: Vec<u8> = self.buf.drain(..full).collect();
        self.absorb(&blocks);
    }

    fn end_aad(&mut self) {
        if self.in_aad {
            self.in_aad = false;
            if !self.buf.is_empty() {
                let b = std::mem::take(&mut self.buf);
                self.absorb(&b);
            }
        }
    }

    /// Encrypt (`enc`) or decrypt `data` in place and absorb the ciphertext.
    pub fn crypt(&mut self, data: &mut [u8], enc: bool) {
        self.end_aad();
        for d in data.iter_mut() {
            if self.ks.is_empty() {
                self.ctr = self.ctr.wrapping_add(1);
                let mut cb = self.j0;
                cb[12..].copy_from_slice(&self.ctr.to_be_bytes());
                self.ks = self.aes.encrypt_block(&cb).to_vec();
                self.ks.reverse(); // pop from the end
            }
            let k = self.ks.pop().expect("keystream");
            if !enc {
                self.buf.push(*d);
            }
            *d ^= k;
            if enc {
                self.buf.push(*d);
            }
        }
        self.c_len += data.len() as u64;
        let full = self.buf.len() / 16 * 16;
        let blocks: Vec<u8> = self.buf.drain(..full).collect();
        self.absorb(&blocks);
    }

    /// The 128-bit authentication tag (CXL IDE transmits the first 96 bits).
    pub fn tag(mut self) -> [u8; 16] {
        self.end_aad();
        if !self.buf.is_empty() {
            let b = std::mem::take(&mut self.buf);
            self.absorb(&b);
        }
        let lens = ((self.aad_len * 8) as u128) << 64 | (self.c_len * 8) as u128;
        self.ghash = gmul(self.ghash ^ lens, self.h);
        let e = self.aes.encrypt_block(&self.j0);
        (self.ghash ^ u128::from_be_bytes(e)).to_be_bytes()
    }
}
