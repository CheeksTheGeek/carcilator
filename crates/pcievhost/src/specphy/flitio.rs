// SPDX-License-Identifier: GPL-3.0-or-later
//! Public flit-assembly API of the Gen6 physical layer: bytes in, bytes out (PCIe Base 6.0 4.2.3.3 - 4.2.3.4, Tables 4-10 .. 4-17).
//!
//! * [`build_flit`] / [`parse_flit`]: the 256-byte flit from 236 TL bytes and the 6 DLP bytes (adds the 8-byte CRC over bytes 0..241
//!   and the 6-byte FEC over bytes 0..249; parsing runs the FEC correction first, then the CRC check, p.352).
//! * [`Dlp`]: the DLP bytes (Table 4-17): Flit Usage, Prior-Flit-was-Payload, Type of DLLP Payload, Replay Command, 10-bit Flit
//!   Sequence Number and the 4 DLLP payload bytes.
//! * [`LaneEncoder`] / [`LaneDecoder`]: flit bytes <-> the per-lane wire symbols of 64.0 GT/s: byte striping (byte `k` on lane
//!   `k mod N`), the per-lane scrambler, Gray coding, optional precoding and the PAM4 level mapping. A wire symbol is the byte of
//!   the four 2-bit PAM4 levels, level `k` (the `k`-th 2-bit unit, `S1S0` first) in bits `2k+1:2k`.
//!
//! The functions never panic on corrupt input; a flit that fails FEC/CRC is an `Err`.

use super::flit::{stripe, unstripe, FLIT_BYTES};
use super::pam4::{Pam4Rx, Pam4Tx};
use super::scrambler::Lfsr;
use crate::flit6_codec::{flit6_crc_calc, flit6_ecc_decode, flit6_ecc_encode, FLIT6_CRC_LEN};

/// TLP bytes of a flit.
pub const TL_BYTES: usize = 236;
/// Offset of DLP0.
pub const DLP_OFF: usize = 236;
/// Offset of CRC0.
pub const CRC_OFF: usize = 242;
/// Flit Usage (DLP0 bits 7:6).
pub const USAGE_NOP: u8 = 0;
pub const USAGE_PAYLOAD: u8 = 1;

/// The DLP bytes (Table 4-17, Fig 4-30).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Dlp {
    /// Flit Usage: 00b IDLE / NOP flit, 01b Payload flit.
    pub usage: u8,
    /// The prior flit was a Payload Flit (DLP0 bit 5).
    pub prior_payload: bool,
    /// DLLP Payload type: false = regular DLLP payload in DLP2..5, true = Optimized_Update_FC / Flit_Marker (DLP0 bit 4).
    pub optimized: bool,
    /// Replay Command (DLP0 bits 3:2): 00b explicit sequence number, 01b Ack, 10b Nak (all), 11b Nak (single).
    pub replay: u8,
    /// 10-bit Flit Sequence Number (DLP0 bits 1:0 = seq[9:8], DLP1 = seq[7:0]).
    pub seq: u16,
    /// DLLP Payload (DLP2..DLP5).
    pub payload: [u8; 4],
}

impl Dlp {
    pub fn to_bytes(&self) -> [u8; 6] {
        let b0 = ((self.usage & 3) << 6) | (u8::from(self.prior_payload) << 5) | (u8::from(self.optimized) << 4) | ((self.replay & 3) << 2) | ((self.seq >> 8) as u8 & 3);
        [b0, self.seq as u8, self.payload[0], self.payload[1], self.payload[2], self.payload[3]]
    }

    pub fn from_bytes(b: &[u8; 6]) -> Dlp {
        Dlp {
            usage: b[0] >> 6,
            prior_payload: b[0] & 0x20 != 0,
            optimized: b[0] & 0x10 != 0,
            replay: (b[0] >> 2) & 3,
            seq: (((b[0] & 3) as u16) << 8) | b[1] as u16,
            payload: [b[2], b[3], b[4], b[5]],
        }
    }
}

/// Assemble a flit: `tl` (at most 236 bytes, zero padded: zero bytes are NOP TLPs) and the DLP bytes, then CRC and FEC.
pub fn build_flit(tl: &[u8], dlp: &Dlp) -> [u8; FLIT_BYTES] {
    assert!(tl.len() <= TL_BYTES, "a flit carries at most {TL_BYTES} TL bytes");
    let mut f = [0u8; FLIT_BYTES];
    f[..tl.len()].copy_from_slice(tl);
    f[DLP_OFF..DLP_OFF + 6].copy_from_slice(&dlp.to_bytes());
    let mut crc = [0u8; FLIT6_CRC_LEN];
    flit6_crc_calc(&f, &mut crc);
    f[CRC_OFF..CRC_OFF + 8].copy_from_slice(&crc);
    flit6_ecc_encode(&mut f);
    f
}

/// Why a received flit is not valid.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FlitError {
    /// An ECC group reported an uncorrectable pattern.
    Ecc,
    /// The CRC does not match after the FEC correction.
    Crc,
}

/// A valid received flit.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Parsed {
    pub tl: [u8; TL_BYTES],
    pub dlp: Dlp,
    /// Bytes the FEC changed.
    pub corrected: i32,
}

/// FEC-correct, then CRC-check a flit (p.352).
pub fn parse_flit(wire: &[u8; FLIT_BYTES]) -> Result<Parsed, FlitError> {
    let mut f = *wire;
    let mut corrected = 0;
    let ecc_bad = flit6_ecc_decode(&mut f, Some(&mut corrected)) != 0;
    let mut crc = [0u8; FLIT6_CRC_LEN];
    flit6_crc_calc(&f, &mut crc);
    if crc[..] != f[CRC_OFF..CRC_OFF + 8] {
        return Err(if ecc_bad { FlitError::Ecc } else { FlitError::Crc });
    }
    let mut tl = [0u8; TL_BYTES];
    tl.copy_from_slice(&f[..TL_BYTES]);
    let mut d = [0u8; 6];
    d.copy_from_slice(&f[DLP_OFF..DLP_OFF + 6]);
    Ok(Parsed { tl, dlp: Dlp::from_bytes(&d), corrected })
}

/// Pack four 2-bit PAM4 levels into a wire byte.
pub fn pack_levels(l: [u8; 4]) -> u8 {
    l[0] | (l[1] << 2) | (l[2] << 4) | (l[3] << 6)
}

/// The four levels of a wire byte.
pub fn unpack_levels(b: u8) -> [u8; 4] {
    [b & 3, (b >> 2) & 3, (b >> 4) & 3, b >> 6]
}

/// The transmit side of `width` lanes (scrambler and precoder state per lane).
#[derive(Clone, Debug)]
pub struct LaneEncoder {
    pub width: usize,
    lfsr: Vec<Lfsr>,
    pam: Vec<Pam4Tx>,
    /// Even parity of the scrambled data bits sent on each lane since the last SKP OS (the Port Parity of the Control SKP OS).
    par: Vec<u8>,
}

impl LaneEncoder {
    pub fn new(width: usize, precode: bool) -> Self {
        assert!(width > 0 && FLIT_BYTES.is_multiple_of(width));
        LaneEncoder { width, lfsr: (0..width).map(Lfsr::new).collect(), pam: vec![Pam4Tx::new(precode); width], par: vec![0; width] }
    }

    pub fn set_precode(&mut self, on: bool) {
        for p in &mut self.pam {
            p.precode = on;
        }
    }

    /// Scramble, Gray code, precode and map one flit: the wire bytes of each lane (`256 / width` symbols per lane).
    pub fn flit(&mut self, flit: &[u8; FLIT_BYTES]) -> Vec<Vec<u8>> {
        let lanes = stripe(flit, self.width);
        lanes
            .iter()
            .enumerate()
            .map(|(l, bytes)| {
                bytes
                    .iter()
                    .map(|&b| {
                        let s = self.lfsr[l].scramble(b);
                        self.par[l] ^= (s.count_ones() & 1) as u8;
                        pack_levels(self.pam[l].symbol(s, true))
                    })
                    .collect()
            })
            .collect()
    }

    /// The 40 unscrambled symbols of a Control SKP OS for lane `l` with the LFSR PHY Payload (4.2.8.3, Table 4-55): the lane's current LFSR
    /// and the Port Parity since the last SKP, which restarts here. Send them with `os_symbol(l, b, false)` (a SKP OS does not advance the LFSR).
    pub fn control_skp(&mut self, l: usize) -> [u8; 40] {
        let p = super::flit::SkpPayload::lfsr(self.lfsr[l].state, self.par[l]);
        self.par[l] = 0;
        super::flit::skp_1b(p.to_bytes())
    }

    /// An unscrambled ordered-set symbol on lane `l` (levels = the 2-bit groups; the precoder memory is cleared). `advance`:
    /// the LFSR advances for it (every OS but SKP).
    pub fn os_symbol(&mut self, l: usize, b: u8, advance: bool) -> u8 {
        if advance {
            self.lfsr[l].step();
        }
        pack_levels(self.pam[l].symbol(b, false))
    }

    /// A scrambled ordered-set symbol (TS1 / TS2 symbols 1..6, 9..14 and the parity symbols 7, 15; 4.2.3.1.2): scrambled, Gray coded and
    /// precoded. `half`: a TS0 symbol, NRZ based: only the odd bits carry data, each even bit repeats the odd bit above it, and
    /// precoding is bypassed.
    pub fn scr_symbol(&mut self, l: usize, b: u8, half: bool) -> u8 {
        let ks = self.lfsr[l].step();
        if half {
            let s = b ^ ks;
            let mut f = 0u8;
            for k in 0..4 {
                if s >> (2 * k + 1) & 1 != 0 {
                    f |= 3 << (2 * k);
                }
            }
            let o = pack_levels(Pam4Tx::new(false).symbol(f, true));
            self.pam[l].symbol(0, false);
            o
        } else {
            pack_levels(self.pam[l].symbol(b ^ ks, true))
        }
    }

    /// Re-initialise every lane's LFSR (after an EIEOS).
    pub fn reset_lfsr(&mut self) {
        for l in &mut self.lfsr {
            l.reset();
        }
    }
}

/// The receive side.
#[derive(Clone, Debug)]
pub struct LaneDecoder {
    pub width: usize,
    lfsr: Vec<Lfsr>,
    pam: Vec<Pam4Rx>,
    par: Vec<u8>,
}

impl LaneDecoder {
    pub fn new(width: usize, precode: bool) -> Self {
        assert!(width > 0 && FLIT_BYTES.is_multiple_of(width));
        LaneDecoder { width, lfsr: (0..width).map(Lfsr::new).collect(), pam: vec![Pam4Rx::new(precode); width], par: vec![0; width] }
    }

    pub fn set_precode(&mut self, on: bool) {
        for p in &mut self.pam {
            p.precode = on;
        }
    }

    /// Wire bytes of each lane (`256 / width` per lane) back to the flit bytes.
    pub fn flit(&mut self, lanes: &[Vec<u8>]) -> [u8; FLIT_BYTES] {
        let dec: Vec<Vec<u8>> = lanes
            .iter()
            .enumerate()
            .map(|(l, v)| {
                v.iter()
                    .map(|&w| {
                        let s = self.pam[l].symbol(unpack_levels(w), true);
                        self.par[l] ^= (s.count_ones() & 1) as u8;
                        self.lfsr[l].scramble(s)
                    })
                    .collect()
            })
            .collect();
        unstripe(&dec)
    }

    /// The lane's LFSR register (what a LFSR PHY Payload carries) and the data parity since the last SKP OS; `restart_parity` after a SKP.
    pub fn lfsr_state(&self, l: usize) -> u32 {
        self.lfsr[l].state
    }

    pub fn data_parity(&self, l: usize) -> u8 {
        self.par[l]
    }

    pub fn restart_parity(&mut self) {
        self.par.iter_mut().for_each(|p| *p = 0);
    }

    /// An unscrambled OS symbol (see [`LaneEncoder::os_symbol`]).
    pub fn os_symbol(&mut self, l: usize, w: u8, advance: bool) -> u8 {
        if advance {
            self.lfsr[l].step();
        }
        self.pam[l].symbol(unpack_levels(w), false)
    }

    /// The inverse of [`LaneEncoder::scr_symbol`] (for `half` the even bits of the result are not meaningful).
    pub fn scr_symbol(&mut self, l: usize, w: u8, half: bool) -> u8 {
        let ks = self.lfsr[l].step();
        if half {
            let g = Pam4Rx::new(false).symbol(unpack_levels(w), true);
            self.pam[l].symbol([0; 4], false);
            g ^ ks
        } else {
            self.pam[l].symbol(unpack_levels(w), true) ^ ks
        }
    }

    pub fn reset_lfsr(&mut self) {
        for l in &mut self.lfsr {
            l.reset();
        }
    }

    /// The scrambler of one lane starts over (the EIEOS of a lane that L0p activates).
    pub fn reset_lane_lfsr(&mut self, l: usize) {
        self.lfsr[l].reset();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flit_round_trips_and_the_fec_corrects_one_byte_per_group() {
        let tl: Vec<u8> = (0..200u32).map(|i| (i * 7 + 3) as u8).collect();
        let dlp = Dlp { usage: USAGE_PAYLOAD, prior_payload: true, optimized: false, replay: 0, seq: 0x2A5, payload: [1, 2, 3, 4] };
        let f = build_flit(&tl, &dlp);
        let p = parse_flit(&f).unwrap();
        assert_eq!(&p.tl[..200], &tl[..]);
        assert!(p.tl[200..].iter().all(|&b| b == 0));
        assert_eq!(p.dlp, dlp);
        assert_eq!(dlp.to_bytes()[0] >> 6, 1);
        // one wrong byte in each of the three FEC groups is corrected
        let mut bad = f;
        bad[9] ^= 0x55;
        bad[100] ^= 0x01;
        bad[203] ^= 0xFF;
        let q = parse_flit(&bad).unwrap();
        assert_eq!((q.corrected, q.tl), (3, p.tl));
        // two wrong bytes of one group are detected
        let mut worse = f;
        worse[3] ^= 1;
        worse[6] ^= 1;
        assert!(parse_flit(&worse).is_err());
    }

    #[test]
    fn lane_encoding_round_trips_all_widths_with_and_without_precoding() {
        for width in [1usize, 2, 4, 8, 16] {
            for pre in [false, true] {
                let (mut e, mut d) = (LaneEncoder::new(width, pre), LaneDecoder::new(width, pre));
                for k in 0..5u8 {
                    let f = build_flit(&[k; 50], &Dlp { seq: k as u16 + 1, usage: 1, ..Default::default() });
                    let w = e.flit(&f);
                    assert_eq!(w.len(), width);
                    assert!(w.iter().all(|v| v.len() == 256 / width));
                    assert_eq!(d.flit(&w), f, "width {width} precode {pre}");
                }
            }
        }
    }

    #[test]
    fn dlp_bits_follow_table_4_17() {
        let d = Dlp { usage: 1, prior_payload: true, optimized: true, replay: 2, seq: 0x3FF, payload: [9, 8, 7, 6] };
        let b = d.to_bytes();
        assert_eq!(b, [0b0111_1011, 0xFF, 9, 8, 7, 6]);
        assert_eq!(Dlp::from_bytes(&b), d);
    }
}
