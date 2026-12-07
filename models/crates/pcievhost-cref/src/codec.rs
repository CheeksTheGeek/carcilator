//! `extern "C"` declarations of the C functions of the `codec` module (for differential tests).
unsafe extern "C" {
    pub fn Encode(
        data: i32, no_scramble: i32, no_8b10b: i32, lane: i32, linkwidth: i32, node: i32, use128b130b: i32,
        in_packet: i32, precode: i32,
    ) -> u32;
    pub fn Decode(
        data: i32, no_scramble: i32, no_8b10b: i32, lane: i32, linkwidth: i32, node: i32, use128b130b: i32,
        in_packet: i32, precode: i32,
    ) -> u32;
    pub fn PciCrc(data: u32, crc_in: u32, bits: u32, poly: u32, crcsize: u32) -> u32;
    pub fn InitCodec(node: i32);
    pub fn InitCodecGen3Banks(node: i32);
    pub fn Gen3ResetTxBanks(node: i32);
    pub fn Gen3ResetRxBanks(node: i32);
    pub static Bitrev8: [u32; 256];
}
