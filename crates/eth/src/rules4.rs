// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Rule enums of 25GBASE-R (re-exported from `rules`). Section numbers are those of IEEE Std 802.3-2022 (with Cor 1-2024).

use periph::rule_enum;

rule_enum! {
    /// A 25GBASE-R RS-FEC rule (IDs `ETH-Q`), Clause 108, on the symbol stream at the PMA service interface (Q1 .. Q4 judge a transmitting RS-FEC, Q5 a receiving one).
    pub enum Rs25Rule {
        Parity => ("ETH-Q1", "108.5.2.5, 91.5.2.7", "every codeword is a codeword of RS(528,514) over GF(2^10) (x^10 + x^3 + 1) with the generator of Table 91-1"),
        Transcode => ("ETH-Q2", "108.5.2.3, 91.5.2.5", "every 257-bit block is the transcoding of four valid 66-bit blocks"),
        CwmContent => ("ETH-Q3", "108.5.2.4", "the codeword marker is a 257-bit block of four alignment markers (bits <65:2> of PCS lane 0 of Table 82-2 and lanes 1..3 of Table 82-3) with BIP3 = 0x33 and BIP7 = 0xCC, followed by a zero bit"),
        CwmPeriod => ("ETH-Q4", "108.5.2.4", "the codeword marker is the first 257 bits of every 1024th RS-FEC codeword and of no other"),
        Correction => ("ETH-Q5", "108.5.3.2", "the decoder corrects every codeword with up to 7 symbol errors: the delivered message equals the message sent; with more errors it is flagged uncorrected"),
    }
}
