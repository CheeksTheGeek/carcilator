// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Rule enum of the 200GBASE-R / 400GBASE-R PCS and, per flow, the 800GBASE-R PCS (re-exported from `rules`). Section numbers are those of IEEE Std 802.3-2022 (Clause 119) and
//! IEEE Std 802.3df-2024 (Clause 172).

use periph::rule_enum;

rule_enum! {
    /// A 200GBASE-R / 400GBASE-R PCS rule (IDs `ETH-N`), Clause 119, on the PCS lanes at the PMA service interface; Clause 172 applies the same rules to each of the two flows of the
    /// 800GBASE-R PCS with the marker tables of Tables 172-2 and 172-3.
    pub enum Pcs119Rule {
        AmGroup => ("ETH-N1", "119.2.4.4 Figure 119-4, Tables 119-1 and 119-2, 172.2.4.6 Tables 172-2 and 172-3", "the alignment marker group is the markers of all PCS lanes ({CM0, CM1, CM2, UP0, CM3, CM4, CM5, UP1, UM0, UM1, UM2, UP2, UM3, UM4, UM5}, octets LSB first), 10-bit interleaved in pairs with the A / B order swapped every symbol of a lane pair"),
        AmPeriod => ("ETH-N2", "119.2.4.4 Figures 119-5 to 119-8, 172.2.4.6", "the alignment marker group opens every 81920 (200GBASE-R) or 163840 (400GBASE-R, each flow of 800GBASE-R) 257-bit blocks, which is every 2048 or 4096 pairs of codewords, and no other pair"),
        AmPad => ("ETH-N3", "119.2.4.4, 119.2.4.6, 172.2.4.6", "the pad after the markers (65 or 133 bits) is a PRBS9 sequence (x^9 + x^5 + 1) and the status field tx_am_sf<2:0> (am_mapped<1027:1025>) is {degrade, 0, 0} for an RS-FEC client or {TXRD, TXLD, 0} for a PHY XS client: bit 0 is always zero, bit 1 for an RS-FEC client"),
        Parity => ("ETH-N4", "119.2.4.6 Equations 119-1 to 119-3, Table 119-3", "both codewords of a pair are codewords of RS(544,514) over GF(2^10) (x^10 + x^3 + 1)"),
        AmAlign => ("ETH-N6", "172.2.4.6 Figure 172-3", "800GBASE-R: the alignment marker groups of the two flows are inserted at the same point relative to the stream of 66-bit blocks before block distribution: both flows open the same codeword pair with a group"),
        Collection => ("ETH-N7", "172.2.4.3, 172.2.5.8", "800GBASE-R: the 66-bit blocks are distributed alternately to the two flows, the first to flow 0; collected the same way (the first block after the marker group of flow 0 followed by the first of flow 1) the descrambled, reverse transcoded blocks of the flows are one valid 64B/66B block stream"),
        Distribution => ("ETH-N5", "119.2.4.5, 119.2.4.7, 119.2.4.8", "the two codewords are interleaved on a 10-bit basis (the A / B order swapped every 4 or 8 symbols of a codeword) and the symbols go to the PCS lanes one at a time from the lowest to the highest lane"),
    }
}
