// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The rule catalogue of the Versal Soft DDR4 shell. History: PG353's Revision History (2021-11-03, 2023-10-18, 2024-11-13, 2025-06-25) has no entry that
//! names these clauses, so every rule is dated by the earliest revision on disk, 2021-11-03, unchanged since. "defined here" marks a limit the guide does not give.

pub struct Info {
    pub id: &'static str,
    pub clause: &'static str,
    pub limit: &'static str,
    pub text: &'static str,
}

macro_rules! rules {
    ($($v:ident, $id:literal, $clause:literal, $limit:literal, $text:literal;)*) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
        pub enum Rule { $($v),* }
        impl Rule {
            pub const ALL: &'static [Rule] = &[$(Rule::$v),*];
            pub fn info(self) -> Info { match self { $(Rule::$v => Info { id: $id, clause: $clause, limit: $limit, text: $text }),* } }
        }
    };
}

rules! {
    Burst, "V4-AXI-1", "Table 32 (s_axi_awburst, s_axi_arburst)", "awburst / arburst 0 (FIXED) and 3 (reserved)", "only INCR and WRAP are supported: any other burst type is executed as INCR (the beats walk up the addresses; the MIG's FIXED does not exist here)";
    Resp, "V4-AXI-2", "Chapter 5, ECC (\"SLVERR response is seen on the read response bus\")", "rresp = 2 (SLVERR) on an uncorrectable error, ECC_ON_OFF = 1", "a read beat whose word has an uncorrectable error is answered SLVERR and its data is not modified; every other read beat (clean, correctable, or any beat while ECC_ON_OFF = 0) is OKAY (defined here: the guide names only the SLVERR case)";
    Data, "V4-DATA-1", "Table 32 (AXI4 slave)", "none", "read data is what the last write left in the word (a write with strobes changes only the strobed bytes)";
    Decode, "V4-DEC-1", "Chapter 5, ECC Enable/Disable", "ECC_ON_OFF", "ECC_ON_OFF = 1 asserts correct_en: a correctable error is corrected in the returned data; = 0 the data is returned as read from the DRAM, errors uncorrected and unrecorded";
    Inj1, "V4-INJ-1", "Chapter 5, Fault Injection; Table 33 (C_ECC_TEST)", "first data beat", "an injected error lands in the first beat of the next write only (ecc_single / ecc_multiple bit 0, CE_FFA[24] / UE_FFA[24])";
    Inj2, "V4-INJ-2", "Chapter 5, Fault Injection", "after the encoding", "the XOR is placed after the ECC encoding: the check bits are those of the uncorrupted data, so the flipped bits are seen as errors on read";
    Inj3, "V4-INJ-3", "Tables 56-61 (FI_D*, FI_ECC)", "one write", "an injection corrupts the next write only; later writes are clean";
    CapAddr, "V4-CAP-1", "Fault Collection (CE_FFA converts ecc_err_addr to a byte address)", "byte address of the 64-byte word", "CE_FFA / UE_FFA[55:0] hold the byte address of the failing word (defined here: the word's byte address; Table 41's text says decoded DRAM address, the Fault Collection text says byte address)";
    CapMask, "V4-CAP-2", "Tables 41, 49 (CE_FFA[63:56], UE_FFA[63:56])", "8 bits", "CE_FFA[63:56] holds ecc_single and UE_FFA[63:56] ecc_multiple of the logged access: bit 24 is the first beat";
    CapData, "V4-CAP-4", "Tables 42-47, 51-53 (CE_FFD, CE_FFE, UE_FFD, UE_FFE)", "first erroring beat", "CE_FFD holds the (corrected) data and CE_FFE the check byte of the first beat with a correctable error, UE_FFD the data as read and UE_FFE the check byte of the first beat with an uncorrectable error (Table 42 says corrected; Fault Collection says undecoded: the table is followed)";
    CapRmw, "V4-CAP-3", "Chapter 4, Read-Modify-Write Flow", "RMW read phase", "an error found by the read phase of a wr_bytes read-modify-write is signalled (status, counter, capture) although no data is returned";
    Lite1, "V4-LITE-1", "Table 34 (s_axi_ctrl_bresp, s_axi_ctrl_rresp); Table 35", "resp = 0", "every control access, including reserved registers (which read 0xDEADDEAD), is answered OKAY (defined here: the guide gives no error response)";
    Lite2, "V4-LITE-2", "AXI4-Lite (IHI0022 A3.2.1 handshake)", "none", "bvalid / rvalid only after the request's handshakes (AW and W / AR), one response per request, held until bready / rready (defined here: the guide gives no timing)";
    Lite3, "V4-LITE-3", "Tables 35-39 (register read/write)", "none", "a write takes effect with its own W data once AW and W have both handshaken, in either order, and reads back";
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn ids_are_unique() {
        let mut v: Vec<_> = Rule::ALL.iter().map(|r| r.info().id).collect();
        v.sort();
        v.dedup();
        assert_eq!(v.len(), Rule::ALL.len());
    }
}
