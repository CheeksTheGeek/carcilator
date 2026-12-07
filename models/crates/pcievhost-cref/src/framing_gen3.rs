//! `extern "C"` declarations of the C functions of the `framing_gen3` module (for differential tests).

/// `Gen3Token_t`.
#[repr(C)]
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub struct Gen3Token {
    pub kind: i32,
    pub byte_offset: i32,
    pub length_bytes: i32,
}

unsafe extern "C" {
    pub fn Gen3BuildStpToken(tlp_len_dw: u32, out: *mut u8);
    pub fn Gen3ParseStpToken(inp: *const u8, tlp_len_dw: *mut u32) -> i32;
    pub fn Gen3BuildSdpToken(out: *mut u8);
    pub fn Gen3ParseSdpToken(inp: *const u8) -> i32;
    pub fn Gen3BuildEdsToken(out: *mut u8);
    pub fn Gen3ParseEdsToken(inp: *const u8) -> i32;
    pub fn Gen3ValidateEdsBeforeOs(stream: *const u8, nbytes: i32, followed_by_os: i32) -> i32;
    pub fn Gen3Tokenize(stream: *const u8, nbytes: i32, out: *mut Gen3Token, max_out: i32) -> i32;
    pub fn Gen3BuildSkpOs(lfsr_value: u32, parity: i32, out: *mut u8, out_len: *mut i32) -> i32;
    pub fn Gen3ParseSkpOs(inp: *const u8, len: i32, lfsr_value: *mut u32, parity: *mut i32) -> i32;
    pub fn Gen3BuildSds(out: *mut u8, len: *mut i32) -> i32;
    pub fn Gen3BuildEios(out: *mut u8, len: *mut i32) -> i32;
    pub fn Gen3BuildFts(out: *mut u8, len: *mut i32) -> i32;
    pub fn Gen3BuildEieos(out: *mut u8, len: *mut i32) -> i32;
    pub fn Gen3ClassifyOs(inp: *const u8, len: i32) -> i32;
}
