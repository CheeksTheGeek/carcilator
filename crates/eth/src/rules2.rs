// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The rule enums of the 25 Gb/s and faster sublayers, auto-negotiation, link training, EEE, MAC merge and peer delay (re-exported from `rules`). Section numbers are those of
//! IEEE Std 802.3-2022 (with Cor 1-2024) unless a standard is named; "defined here" marks a limit or reading that is this library's choice (docs/ref/eth/README.md).

use periph::rule_enum;

rule_enum! {
    /// A BASE-R FEC rule (IDs `ETH-F`), Clause 74, on the scrambled FEC block stream at the PMA service interface (F1 .. F3 judge a transmitting FEC, F4 .. F6 a receiving one).
    pub enum FecRule {
        Parity => ("ETH-F1", "74.7.4.4 Equations 74-1 to 74-3, Table 74-1", "the 32 parity bits of an FEC block are p(x) = x^32 m(x) mod g(x), g(x) = x^32 + x^23 + x^21 + x^11 + x^2 + 1, over the 2080 transcoded bits, sent last"),
        Scrambled => ("ETH-F2", "74.7.4.4.1 (Figure 74-8, Table 74A-4)", "the 2112 bits of an FEC block are scrambled with the PN-2112 sequence (polynomial 1 + x^39 + x^58, initial state S57 = 1, S(i-1) = Si xor 1)"),
        Transcode => ("ETH-F3", "74.7.3, 74.7.4.2", "the transcode bit of a 65-bit word is the second sync header bit XOR payload bit 8 (the first sync bit is dropped)"),
        ErrorIndication => ("ETH-F4", "74.7.4.5 b), 74.7.4.5.1", "with FEC_Enable_Error_to_PCS an uncorrectable FEC block sets both sync bits to 11 in blocks 1, 9, 17, 25 and 32 (10GBASE-R, 25GBASE-R) or in all 32 blocks (40GBASE-R, 100GBASE-R); a correctable or good block is never marked"),
        Correction => ("ETH-F5", "74.7.1, 74.7.4.5.1", "the decoder corrects every burst of up to 11 bits in an FEC block: the blocks it delivers equal the blocks sent"),
        Lock => ("ETH-F6", "74.7.4.7, 74.10.3 Figure 74-11 (n = 4, m = 8)", "fec_block_lock follows the FEC lock state diagram: set after 4 consecutive blocks with good parity, cleared after 8 consecutive blocks with bad parity, a bad block while not locked slips the candidate start by one bit"),
    }
}

rule_enum! {
    /// A multi-lane PCS rule (IDs `ETH-L`), Clause 82 (40GBASE-R, 100GBASE-R), on the PCS lanes at the PMA / FEC service interface (L1 .. L5 judge a transmitting PCS, L6 .. L8 a receiving one).
    pub enum MlRule {
        AmFixed => ("ETH-L1", "82.2.7 Figure 82-9, Tables 82-2 and 82-3", "an alignment marker is 10 M0 M1 M2 BIP3 M4 M5 M6 BIP7 with M0..M2 the entry of the lane marker table, M4..M6 their bit-wise inversion and BIP7 the inversion of BIP3"),
        AmPeriod => ("ETH-L2", "82.2.7", "alignment markers are inserted after every 16383 66-bit blocks on each PCS lane"),
        LaneUnique => ("ETH-L3", "82.2.19.3 (deskew), 82.2.14", "the lane markers of the physical lanes are all different and cover every PCS lane number (0..3 or 0..19)"),
        Bip3 => ("ETH-L4", "82.2.8 Table 82-4", "BIP3 of a marker is the even parity, per bit of Table 82-4, over the blocks of the lane from and including the previous marker, excluding the marker itself"),
        Skew => ("ETH-L5", "Table 80-8 (at PCS receive)", "the skew between PCS lanes at the PCS receive input is at most 1856 UI (40GBASE-R) or 928 UI (100GBASE-R)"),
        AmLockState => ("ETH-L6", "82.2.19.3 Figure 82-13", "am_lock of a lane follows the alignment marker lock diagram: two equal valid markers 16384 blocks apart lock, four in a row that differ from the locked marker unlock"),
        Deskew => ("ETH-L7", "82.2.19.3 Figure 82-14", "align_status is true exactly when every lane has am_lock, the lanes carry different markers and the skew is within the limit"),
        LaneBlockLock => ("ETH-L8", "82.2.19.3 Figure 82-12", "rx_block_lock of a lane follows the lane block lock diagram: 64 valid sync headers in a row lock, 65 invalid headers within a window of 1024 unlock, an invalid header while not locked slips"),
    }
}
