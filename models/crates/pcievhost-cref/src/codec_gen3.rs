//! `extern "C"` declarations of the C functions of the `codec_gen3` module (for differential tests).

/// `Block130_t`.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Block130 {
    pub sync: i32,
    pub data: [u8; 16],
}

unsafe extern "C" {
    pub fn Gen3CodecInit(node: i32);
    pub fn Gen3Scramble(byte: u8, lane: i32, node: i32) -> u8;
    pub fn Gen3Descramble(byte: u8, lane: i32, node: i32) -> u8;
    pub fn Gen3Precode(byte: u8, lane: i32, node: i32) -> u8;
    pub fn Gen3Deprecode(byte: u8, lane: i32, node: i32) -> u8;
    pub fn Gen3ScramblerReseed(lane: i32, node: i32, value: u32);
    pub fn Gen3ScramblerSyncReset(node: i32);
    pub fn Gen3EncodeBlock(inp: *const Block130, lane: i32, node: i32, out_payload: *mut u8, out_sync: *mut i32);
    pub fn Gen3DecodeBlock(in_payload: *const u8, sync: i32, lane: i32, node: i32, out: *mut Block130);
    pub fn Gen3EncodeOsBlock(
        inp: *const Block130, cls: i32, lane: i32, node: i32, out_payload: *mut u8, out_sync: *mut i32,
    );
    pub fn Gen3DecodeOsBlock(in_payload: *const u8, cls: i32, lane: i32, node: i32, out: *mut Block130);
    pub fn Gen3PackBlock(sync: i32, payload: *const u8, out: *mut u8);
    pub fn Gen3UnpackBlock(inp: *const u8, out_sync: *mut i32, out_payload: *mut u8);
    pub fn Gen3LaneSeedValue(lane: i32) -> u32;
    pub fn Gen3GetScramblerLfsr(lane: i32, node: i32) -> u32;
}
