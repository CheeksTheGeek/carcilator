//! `extern "C"` declarations of the C functions of the `flit_stream` module (for differential tests).
use std::os::raw::c_int;

pub const FLIT_TX_QDEPTH: usize = 64;
pub const FLIT_TX_BUFBYTES: usize = (1043 + 8) * 4 * 4;
pub const FLIT_RX_BUFBYTES: usize = (1043 + 8) * 4 + 236 + 8;

/// C `FlitTxStream_t`.
#[repr(C)]
#[derive(Clone)]
pub struct FlitTxStream_t {
    pub buf: [u8; FLIT_TX_BUFBYTES],
    pub wr: c_int,
    pub rd: c_int,
    pub qlen: [c_int; FLIT_TX_QDEPTH],
    pub qhead: c_int,
    pub qcount: c_int,
    pub cur_rem: c_int,
    pub nop_run: c_int,
}

/// C `FlitRxStream_t`.
#[repr(C)]
#[derive(Clone)]
pub struct FlitRxStream_t {
    pub buf: [u8; FLIT_RX_BUFBYTES],
    pub len: c_int,
    pub nop_dw: c_int,
    pub half_tlps: [c_int; 2],
    pub dl_proto_err: c_int,
}

unsafe extern "C" {
    pub fn Flit6TlpLenDw(p: *const u8, avail: c_int, len_dw: *mut c_int) -> c_int;
    pub fn Flit6TypeHdrDw(ty: u8) -> c_int;
    pub fn Flit6TypeHasPayload(ty: u8) -> c_int;
    pub fn Flit6OhcDw(ohc: u8) -> c_int;
    pub fn Flit6TrailerDw(ts: u8) -> c_int;
    pub fn FlitStreamTxInit(tx: *mut FlitTxStream_t);
    pub fn FlitStreamTxPush(tx: *mut FlitTxStream_t, tlp: *const u8, len: c_int) -> c_int;
    pub fn FlitStreamTxBuildTl(tx: *mut FlitTxStream_t, tl: *mut u8, tlp_starts: *mut c_int) -> c_int;
    pub fn FlitStreamTxBuildFlit(tx: *mut FlitTxStream_t, flit: *mut u8) -> c_int;
    pub fn FlitStreamRxInit(rx: *mut FlitRxStream_t);
    pub fn FlitStreamRxPushTl(rx: *mut FlitRxStream_t, tl: *const u8) -> c_int;
    pub fn FlitStreamRxPushFlit(
        rx: *mut FlitRxStream_t,
        flit: *mut u8,
        fec_corrected: *mut c_int,
        crc_ok: *mut c_int,
    ) -> c_int;
    pub fn FlitStreamRxPop(rx: *mut FlitRxStream_t, tlp_out: *mut u8, len_out: *mut c_int) -> c_int;
}
