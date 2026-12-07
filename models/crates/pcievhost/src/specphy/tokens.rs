// SPDX-License-Identifier: GPL-3.0-or-later
//! Non-flit framing tokens of the 128b/130b data stream (PCIe Base 6.0 4.2.2.3.1, Table 4-4 p.322, Fig 4-13 p.323, equations p.324).

/// IDL: logical idle, 1 symbol.
pub const IDL: u8 = 0x00;
/// SDP token symbols (2 symbols, then the 6-byte DLLP).
pub const SDP: [u8; 2] = [0xF0, 0xAC];
/// EDB token (4 symbols, only right after a TLP).
pub const EDB: [u8; 4] = [0xC0; 4];
/// EDS token (the STP shape with TLP Length = 1).
pub const EDS: [u8; 4] = [0x1F, 0x80, 0x90, 0x00];
/// Largest TLP Length of a non-PMUX packet is 1151 (1152..1535 reserved, > 1535 PMUX).
pub const MAX_TLP_DW: u16 = 1151;

/// Frame CRC C[3:0] of the 11-bit TLP Length (p.324).
pub fn frame_crc(l: u16) -> u8 {
    let b = |i: u32| ((l >> i) & 1) as u8;
    let c0 = b(10) ^ b(7) ^ b(6) ^ b(4) ^ b(2) ^ b(1) ^ b(0);
    let c1 = b(10) ^ b(9) ^ b(7) ^ b(5) ^ b(4) ^ b(3) ^ b(2);
    let c2 = b(9) ^ b(8) ^ b(6) ^ b(4) ^ b(3) ^ b(2) ^ b(1);
    let c3 = b(8) ^ b(7) ^ b(5) ^ b(3) ^ b(2) ^ b(1) ^ b(0);
    c0 | (c1 << 1) | (c2 << 2) | (c3 << 3)
}

/// Frame Parity P: even parity of L[10:0] and C[3:0].
pub fn frame_parity(l: u16) -> u8 {
    let c = frame_crc(l);
    (((l & 0x7FF).count_ones() + (c as u32).count_ones()) & 1) as u8
}

/// The 4-symbol STP token for a TLP of `len_dw` DW (>= 2) with the 12-bit sequence number `seq`.
pub fn stp(len_dw: u16, seq: u16) -> [u8; 4] {
    debug_assert!((2..=0x7FF).contains(&len_dw));
    let l = len_dw & 0x7FF;
    [
        (((l & 0xF) as u8) << 4) | 0xF,
        (frame_parity(l) << 7) | ((l >> 4) as u8 & 0x7F),
        (frame_crc(l) << 4) | ((seq >> 8) as u8 & 0xF),
        seq as u8,
    ]
}

/// A decoded framing token at the start of a token position.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Token {
    Idl,
    Sdp,
    Edb,
    Eds,
    Stp { len_dw: u16, seq: u16 },
}

/// Why a token position is not a legal token.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TokenError {
    /// Symbol 0 matches none of IDL, SDP, EDB, STP bits [3:0] = 1111b.
    BadSymbol,
    /// Fewer symbols than the token needs.
    Short,
    /// Frame CRC or frame parity does not match the TLP Length.
    FrameCheck,
    /// Length 1 that does not match the EDS exactly.
    BadEds,
    /// SDP / EDB tail does not match.
    BadTail,
}

/// Decode the token that starts at `s[0]` (the number of symbols it occupies is [`Token::len`]).
pub fn parse(s: &[u8]) -> Result<Token, TokenError> {
    let Some(&b0) = s.first() else { return Err(TokenError::Short) };
    if b0 == IDL {
        return Ok(Token::Idl);
    }
    if b0 == SDP[0] {
        return match s.get(1) {
            None => Err(TokenError::Short),
            Some(&SDP_1) => Ok(Token::Sdp),
            _ => Err(TokenError::BadTail),
        };
    }
    if b0 == EDB[0] {
        if s.len() < 4 {
            return Err(TokenError::Short);
        }
        return if s[..4] == EDB { Ok(Token::Edb) } else { Err(TokenError::BadTail) };
    }
    if b0 & 0xF == 0xF {
        if s.len() < 4 {
            return Err(TokenError::Short);
        }
        let l = ((s[0] >> 4) as u16) | (((s[1] & 0x7F) as u16) << 4);
        if frame_crc(l) != s[2] >> 4 || frame_parity(l) != s[1] >> 7 {
            return Err(TokenError::FrameCheck);
        }
        if l == 1 {
            return if s[..4] == EDS { Ok(Token::Eds) } else { Err(TokenError::BadEds) };
        }
        return Ok(Token::Stp { len_dw: l, seq: (((s[2] & 0xF) as u16) << 8) | s[3] as u16 });
    }
    Err(TokenError::BadSymbol)
}

const SDP_1: u8 = SDP[1];

impl Token {
    /// Symbols of the token itself (an STP's TLP and an SDP's DLLP follow it).
    pub fn len(&self) -> usize {
        match self {
            Token::Idl => 1,
            Token::Sdp => 2,
            _ => 4,
        }
    }

    /// A token is never empty (clippy).
    pub fn is_empty(&self) -> bool {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn eds_is_the_length_one_stp_shape() {
        // Fig 4-13: EDS = 0001b 1111b | 1b 0000000b | 1001b 0000b | 00h
        assert_eq!(frame_crc(1), 0b1001);
        assert_eq!(frame_parity(1), 1);
        assert_eq!([0x1Fu8, 0x80, 0x90, 0x00], EDS);
        assert_eq!(parse(&EDS), Ok(Token::Eds));
        assert_eq!(parse(&[0x1F, 0x80, 0x90, 0x01]), Err(TokenError::BadEds));
    }

    #[test]
    fn frame_crc_equals_the_polynomial_form_for_all_lengths() {
        // (L0 X^14 + L1 X^13 + ... + L9 X^5 + L10 X^4) mod (X^4 + X + 1) (p.324 note); X^4 = X + 1.
        for l in 0u16..2048 {
            let mut v: u32 = 0;
            for i in 0..11 {
                if (l >> i) & 1 != 0 {
                    v ^= 1 << (14 - i);
                }
            }
            for bit in (4..=14).rev() {
                if v & (1 << bit) != 0 {
                    v ^= 0b10011 << (bit - 4);
                }
            }
            assert_eq!(frame_crc(l) as u32, v, "len {l}");
            // the reduced parity formula of p.324
            let b = |i: u32| ((l >> i) & 1) as u8;
            assert_eq!(frame_parity(l), b(10) ^ b(9) ^ b(8) ^ b(6) ^ b(5) ^ b(2) ^ b(0), "parity {l}");
        }
    }

    #[test]
    fn stp_round_trips_and_a_flipped_bit_is_caught() {
        for len in [2u16, 7, 23, 34, 1151, 2047] {
            for seq in [0u16, 1, 0xABC, 0xFFF] {
                let t = stp(len, seq);
                assert_eq!(t[0] & 0xF, 0xF);
                assert_eq!(parse(&t), Ok(Token::Stp { len_dw: len, seq }));
                for byte in 0..2 {
                    for bit in 0..8 {
                        if byte == 0 && bit < 4 {
                            continue; // the 1111b signature: not an STP any more
                        }
                        let mut bad = t;
                        bad[byte] ^= 1 << bit;
                        assert_eq!(parse(&bad), Err(TokenError::FrameCheck), "len {len} byte {byte} bit {bit}");
                    }
                }
            }
        }
    }

    #[test]
    fn the_other_tokens() {
        assert_eq!(parse(&[0x00]), Ok(Token::Idl));
        assert_eq!(parse(&[0xF0, 0xAC, 1, 2, 3, 4, 5, 6]), Ok(Token::Sdp));
        assert_eq!(parse(&[0xF0, 0xAD]), Err(TokenError::BadTail));
        assert_eq!(parse(&EDB), Ok(Token::Edb));
        assert_eq!(parse(&[0xC0, 0xC0, 0xC0, 0xC1]), Err(TokenError::BadTail));
        assert_eq!(parse(&[0x5A]), Err(TokenError::BadSymbol));
        assert_eq!(parse(&[0x1F]), Err(TokenError::Short));
    }
}
