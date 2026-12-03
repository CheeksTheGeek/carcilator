// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! More rule enums (re-exported from `rules`): the Reed-Solomon FEC sublayers, 25GBASE-R, 200GBASE-R / 400GBASE-R / 800GBASE-R, auto-negotiation, link training, EEE,
//! MAC merge and the peer delay mechanism. Section numbers are those of IEEE Std 802.3-2022 (with Cor 1-2024) unless a standard is named.

use periph::rule_enum;

rule_enum! {
    /// An RS-FEC rule (IDs `ETH-S`), Clause 91 (100GBASE-R), on the symbol stream of the 4 FEC lanes at the PMA service interface (S1 .. S7 judge a transmitting RS-FEC, S8 a receiving one).
    pub enum RsRule {
        Parity => ("ETH-S1", "91.5.2.7 Equations 91-1 to 91-3, Table 91-1", "every codeword is a codeword of RS(528,514) or RS(544,514) over GF(2^10) (x^10 + x^3 + 1): the parity symbols are the remainder of the message polynomial divided by g(x)"),
        Distribution => ("ETH-S2", "91.5.2.8 Figure 91-6", "the 10-bit symbols of a codeword are distributed to FEC lanes 0..3 round robin, lowest lane first"),
        Transcode => ("ETH-S3", "91.5.2.5, 91.5.3.5", "every 257-bit block is the transcoding of four valid 66-bit blocks: a group of four with an invalid sync header, or with a control block whose block type cannot be restored, is not sent"),
        AmMap => ("ETH-S4", "91.5.2.6 Figure 91-4, Table 82-2", "the mapped alignment markers carry, per PCS lane, M0..M2 of Table 82-2 (lanes 0..3 those of lane 0, lanes 16..19 those of lane 16), M4..M6 their inversion and BIP7 = ~BIP3, in the symbol positions of Figure 91-4"),
        AmPeriod => ("ETH-S5", "91.5.2.6", "the mapped alignment markers are the first 1285 message bits of every 4096th codeword and of no other"),
        AmPad => ("ETH-S6", "91.5.2.6", "the 5 pad bits after the mapped alignment markers are 00101 and 11010 in an alternating pattern"),
        Bip3 => ("ETH-S7", "91.5.2.4, 82.2.8", "the BIP3 carried for each PCS lane is the bit interleaved parity of the lane's blocks from and including the previous marker (the data after RS decoding and transcoding)"),
        Correction => ("ETH-S8", "91.5.3.3", "the decoder corrects every codeword with up to t = 7 (RS(528,514)) or t = 15 (RS(544,514)) symbol errors: the delivered message equals the message sent; with more errors it is flagged uncorrected"),
    }
}
