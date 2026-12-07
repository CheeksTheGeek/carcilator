// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The Die-to-Die Adapter (UCIe 4.0 chapter 3): the Standard 256B End Header flit (Format 3, Figures 3-14, 3-15, Tables 3-4, 3-5), the flit CRC (3.7), retry (3.8), parameter
//! exchange (3.2.1.2: {AdvCap.Adapter} / {FinCap.Adapter}), the Adapter link state machine (RDI Active, FDI bring-up) and a protocol layer stub that supplies payload.
//!
//! Scope (README section 8): Streaming with Format 1 (Raw), Format 2 (68B Flit, byte stream with PDS tokens) or Format 3 with Retry, one stack, Ack / Nak carried by NOP flits,
//! payload flits carry an Explicit Sequence Number. The format is the Table 3-10 resolution of the two {AdvCap.Adapter} (`resolve`).

use crate::flit256::{self, Class, Layout};
use crate::fmt2::{self, Ev2, F2_FLIT, F2_PAYLOAD, Hdr2, PdsBody, Stream2Rx};
use crate::ifc;
use crate::mpg::{self, Mpg, MpgCfg, MpgFlt, Mpm};
use crate::regs::{self, RegFile};
use crate::rlt;
use crate::phy::{Phy, RDI_ACTIVE, RDI_DISABLED, RDI_L1, RDI_LINKRESET, RDI_PMNAK, RDI_RESET};
use crate::sb;
use std::collections::VecDeque;

/// Bytes of a Standard 256B flit (UCIe 4.0 3.3.3).
pub const FLIT: usize = 256;
/// Payload bytes of Format 3 the Protocol Layer supplies: 3 chunks of 64B and 44B of chunk 3 (bytes 0..235).
pub const PAYLOAD: usize = 236;
/// Flit header bytes of Format 3 (End Header): FH B0 at 236, FH B1 at 237; DLP B2..B5 at 238..241; 10 reserved bytes; CRC0 at 252, 253, CRC1 at 254, 255.
/// Flit Header byte 0 of Format 3 (UCIe 4.0 3.3.3, Figure 3-14, page 93: +44 of the last 64B row).
pub const OFF_FH: usize = 236;
/// DLP bytes 2..5 of Format 3 (UCIe 4.0 Figure 3-14).
pub const OFF_DLP: usize = 238;
/// First of the 10 reserved bytes of Format 3 (UCIe 4.0 Figure 3-14).
pub const OFF_RSVD: usize = 242;
/// CRC0 byte 0 of Format 3 (UCIe 4.0 Figure 3-14).
pub const OFF_CRC: usize = 252;

/// Protocol identifiers (Flit Header byte 0 bits 7:6) in PCIe Flit Mode / Streaming (Table 3-4).
pub const PID_NOP: u8 = 0;
pub const PID_PCIE: u8 = 1;
pub const PID_STREAM: u8 = 1;
/// Flit type (byte 1 bits 7:6).
pub const FT_PAYLOAD: u8 = 0;
pub const FT_TEST: u8 = 1;
pub const FT_MGMT: u8 = 2;
/// Ack / Nak information (byte 1 bits 5:4).
pub const AN_EXPLICIT: u8 = 0;
pub const AN_ACK: u8 = 1;
pub const AN_NAK: u8 = 2;

/// The CRC of 3.7: polynomial x^16 + x^15 + x^2 + 1, initial value 0, message bit 0 of byte 0 first, message zero-extended to 128 bytes (`crc_gen.vs` is the golden reference;
/// `tools/ucie/crc_kat.py` fits this algorithm to it).
pub fn crc16(msg: &[u8]) -> u16 {
    let mut crc: u16 = 0;
    for i in 0..128 {
        let b = msg.get(i).copied().unwrap_or(0);
        for k in 0..8 {
            let bit = u16::from((b >> k) & 1);
            let fb = ((crc >> 15) & 1) ^ bit;
            crc <<= 1;
            if fb != 0 {
                crc ^= 0x8005;
            }
        }
    }
    crc
}

/// A decoded Format 3 flit header.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Hdr {
    pub pid: u8,
    pub stack: bool,
    pub dlp_kind: bool,
    pub ftype: u8,
    pub an: u8,
    pub seq: u8,
}

impl Hdr {
    pub fn parse(f: &[u8; FLIT]) -> Hdr {
        let (b0, b1) = (f[OFF_FH], f[OFF_FH + 1]);
        Hdr { pid: b0 >> 6, stack: b0 & 0x20 != 0, dlp_kind: b0 & 0x10 != 0, ftype: b1 >> 6, an: (b1 >> 4) & 3, seq: (b0 & 0xf) << 4 | (b1 & 0xf) }
    }

    pub fn is_nop(&self) -> bool {
        self.pid == PID_NOP && self.ftype == FT_PAYLOAD
    }
}

/// Assemble a flit: `payload` (up to 236 bytes, the rest zero), the header and the CRC bytes.
pub fn build(payload: &[u8], h: Hdr) -> [u8; FLIT] {
    let mut f = [0u8; FLIT];
    let n = payload.len().min(PAYLOAD);
    f[..n].copy_from_slice(&payload[..n]);
    f[OFF_FH] = h.pid << 6 | u8::from(h.stack) << 5 | u8::from(h.dlp_kind) << 4 | (h.seq >> 4);
    f[OFF_FH + 1] = h.ftype << 6 | h.an << 4 | (h.seq & 0xf);
    seal(&mut f);
    f
}

/// Set CRC0 (bytes 0..127) and CRC1 (bytes 128..241).
pub fn seal(f: &mut [u8; FLIT]) {
    let (c0, c1) = (crc16(&f[0..128]), crc16(&f[128..242]));
    f[OFF_CRC] = c0 as u8;
    f[OFF_CRC + 1] = (c0 >> 8) as u8;
    f[OFF_CRC + 2] = c1 as u8;
    f[OFF_CRC + 3] = (c1 >> 8) as u8;
}

pub fn crc_ok(f: &[u8; FLIT]) -> bool {
    let (c0, c1) = (crc16(&f[0..128]), crc16(&f[128..242]));
    f[OFF_CRC] == c0 as u8 && f[OFF_CRC + 1] == (c0 >> 8) as u8 && f[OFF_CRC + 2] == c1 as u8 && f[OFF_CRC + 3] == (c1 >> 8) as u8
}

/// The payload byte pattern of the protocol layer stub: byte `j` of the payload of the flit with sequence number `s`.
pub fn stub_byte(s: u8, j: usize) -> u8 {
    s.wrapping_add(j as u8)
}

pub fn stub_payload(s: u8) -> Vec<u8> {
    (0..PAYLOAD).map(|j| stub_byte(s, j)).collect()
}

/// Next sequence number: 1..255, 0 is reserved (Table 3-5).
pub fn next_seq(s: u8) -> u8 {
    if s == 255 { 1 } else { s + 1 }
}

pub fn prev_seq(s: u8) -> u8 {
    if s <= 1 { 255 } else { s - 1 }
}

/// Distance from `a` to `b` going forward through 1..255.
pub fn seq_dist(a: u8, b: u8) -> u32 {
    let (a, b) = (u32::from(a) - 1, u32::from(b) - 1);
    (b + 255 - a) % 255
}

// ---- parameter exchange (3.2.1.2) -------------------------------------------------------------------------------------------------

/// {AdvCap.Adapter} data bits (Table 7-10).
pub const ADV_RAW: u64 = 1 << 0;
pub const ADV_68B: u64 = 1 << 1;
pub const ADV_CXL256: u64 = 1 << 2;
pub const ADV_PCIE: u64 = 1 << 3;
pub const ADV_STREAM: u64 = 1 << 4;
pub const ADV_RETRY: u64 = 1 << 5;
pub const ADV_STACK0: u64 = 1 << 7;
/// {AdvCap.Adapter} bits 9 / 10 "CXL_LatOpt_Fmt5" / "CXL_LatOpt_Fmt6", 21 "DP" (Downstream Port), 22 "UP" (Upstream Port) (Table 7-10).
pub const ADV_LAT5: u64 = 1 << 9;
pub const ADV_LAT6: u64 = 1 << 10;
pub const ADV_DP: u64 = 1 << 21;
pub const ADV_UP: u64 = 1 << 22;
/// {AdvCap.CXL} / {FinCap.CXL} data bits (Table 7-10): [0] PCIe capable / enable, [1] CXL.io, [2] CXL.mem, [3] CXL.cache, [4] CXL 68B Flit and VH capable.
pub const CXL_PCIE: u64 = 1 << 0;
/// {AdvCap.CXL} bit [1] CXL.io capable / enable (Table 7-10).
pub const CXL_IO: u64 = 1 << 1;
/// {AdvCap.CXL} bit [2] CXL.mem capable / enable (Table 7-10).
pub const CXL_MEM: u64 = 1 << 2;
/// {AdvCap.CXL} bit [3] CXL.cache capable / enable (Table 7-10).
pub const CXL_CACHE: u64 = 1 << 3;
/// {AdvCap.CXL} bit [4] CXL 68B Flit and VH capable (Table 7-10).
pub const CXL_68B_VH: u64 = 1 << 4;
/// {AdvCap.Adapter} bit 6 "Multi_Protocol_Enable" and bit 8 "Stack1_Enable" (Table 7-10): two stacks multiplexed over one Adapter (UCIe 4.0 3.1).
pub const ADV_MULTI: u64 = 1 << 6;
pub const ADV_STACK1: u64 = 1 << 8;
/// {FinCap.Adapter} data bits: the protocol bits and Retry as in AdvCap, the flit format at [23:27], Management Transport at [31].
pub const FIN_68B: u64 = 1 << 23;
pub const FIN_STD_END: u64 = 1 << 24;
pub const FIN_STD_START: u64 = 1 << 25;
pub const FIN_LATOPT_NO: u64 = 1 << 26;
pub const FIN_LATOPT_OPT: u64 = 1 << 27;
pub const FIN_MGMT: u64 = 1 << 31;

/// What both modules resolve from the two {AdvCap.Adapter}: the protocol (Streaming preferred over PCIe Flit Mode, 3.2.1.2: they are never advertised together), Retry when both
/// advertise it and Raw Format is not negotiated, Stack 0, and the flit format of Table 3-10 (Streaming: Raw Format first, then Standard 256B End Header, then 68B) or Table 3-9
/// (PCIe Flit Mode: Format 3). The result has the {FinCap.Adapter} bit layout; for Streaming no {FinCap.Adapter} is exchanged and each side computes this from the two AdvCaps.
pub fn resolve(a: u64, b: u64) -> u64 {
    let c = a & b;
    let proto = if c & ADV_STREAM != 0 { ADV_STREAM } else if c & ADV_PCIE != 0 { ADV_PCIE } else { 0 };
    // 3.2.1.2: both stacks are enabled when both partners advertise Multi_Protocol_Enable (3.1: mutually exclusive with Raw Format); otherwise Stack 0 is selected
    let stacks = if c & ADV_MULTI != 0 && c & ADV_STACK0 != 0 && c & ADV_STACK1 != 0 && c & ADV_RAW == 0 { ADV_MULTI | ADV_STACK0 | ADV_STACK1 } else { c & ADV_STACK0 };
    if c & ADV_RAW != 0 {
        return proto | ADV_RAW | stacks | (c & FIN_MGMT);
    }
    // CXL (Tables 3-8, 3-9): "CXL 256B Flit Mode" and "68B Flit Mode" are set when both advertised, Retry, the stacks and the LatOpt bits likewise (the format follows `fmt_of`)
    if c & (ADV_STREAM | ADV_PCIE) == 0 && c & (ADV_CXL256 | ADV_68B) != 0 {
        let lat = if c & ADV_CXL256 != 0 { c & (ADV_LAT5 | ADV_LAT6) } else { 0 };
        return (c & (ADV_68B | ADV_CXL256)) | (c & ADV_RETRY) | stacks | lat | (c & FIN_MGMT);
    }
    // Table 3-10 (Streaming): Format 6 has the highest priority, then Format 4 over Format 3, then Format 2, Format 5 the lowest; Table 3-9 (PCIe): Format 3 (or 2 for 68B)
    let fmt = if proto != ADV_PCIE && c & FIN_LATOPT_OPT != 0 {
        FIN_LATOPT_OPT
    } else if proto != ADV_PCIE && c & FIN_STD_START != 0 {
        FIN_STD_START
    } else if c & FIN_STD_END != 0 || (proto == ADV_PCIE && c & FIN_68B == 0) {
        FIN_STD_END
    } else if c & FIN_68B != 0 {
        FIN_68B
    } else if proto != ADV_PCIE && c & FIN_LATOPT_NO != 0 {
        FIN_LATOPT_NO
    } else {
        0
    };
    proto | (c & ADV_RETRY) | stacks | fmt | (c & FIN_MGMT)
}

/// The kind value of a retry buffer entry that is a Management flit (the protocol identifier values 1 .. 3 are the CXL kinds).
const KIND_MGMT: u8 = 8;
/// Kind code of a Test flit in the retry window (defined here: an internal tag next to `KIND_MGMT`; the flit type on the wire is 01b, UCIe 4.0 Table 3-5).
const KIND_TEST: u8 = 9;

/// Flit Tx Injection Control (UCIe 4.0 9.5.4.4.2, Table 9-78, offset 28h from D2DOFF).
pub const CI_FLIT_TX: u32 = 0x28;
/// Adapter Test Status (UCIe 4.0 9.5.4.4.3, Table 9-79, offset 30h from D2DOFF).
pub const CI_TEST_STATUS: u32 = 0x30;
/// Retry Injection Control (UCIe 4.0 9.5.4.4.6, Table 9-82, offset 40h from D2DOFF).
pub const CI_RETRY: u32 = 0x40;
/// Adapter Compliance Control (UCIe 4.0 9.5.4.4.1, Table 9-77, offset 20h from D2DOFF).
pub const CI_ACM: u32 = 0x20;
/// Link State Injection Control Stack 0 (UCIe 4.0 9.5.4.4.4, Table 9-80, offset 34h from D2DOFF).
pub const CI_LSI0: u32 = 0x34;
/// Link State Injection Control Stack 1 (UCIe 4.0 9.5.4.4.5, Table 9-81, offset 38h from D2DOFF).
pub const CI_LSI1: u32 = 0x38;

/// The Adapter Link State Management sideband message of a state request / response encoding (the FDI `lp_state_req` encodings of Table 10-1 equal the message subcodes of
/// Table 7-9: 0001b Active, 0100b L1, 1000b L2, 1001b LinkReset, 1100b Disabled; responses add 0010b PMNAK). NOP (0000b), Retrain (1011b: no Adapter message exists) and the reserved
/// encodings name no message: nothing is injected (defined here).
pub fn lm_name(stack: usize, req: bool, enc: u8) -> Option<&'static str> {
    const REQ: [[&str; 5]; 2] = [
        ["LinkMgmt.Adapter0.Req.Active", "LinkMgmt.Adapter0.Req.L1", "LinkMgmt.Adapter0.Req.L2", "LinkMgmt.Adapter0.Req.LinkReset", "LinkMgmt.Adapter0.Req.Disable"],
        ["LinkMgmt.Adapter1.Req.Active", "LinkMgmt.Adapter1.Req.L1", "LinkMgmt.Adapter1.Req.L2", "LinkMgmt.Adapter1.Req.LinkReset", "LinkMgmt.Adapter1.Req.Disable"],
    ];
    const RSP: [[&str; 6]; 2] = [
        ["LinkMgmt.Adapter0.Rsp.Active", "LinkMgmt.Adapter0.Rsp.PMNAK", "LinkMgmt.Adapter0.Rsp.L1", "LinkMgmt.Adapter0.Rsp.L2", "LinkMgmt.Adapter0.Rsp.LinkReset", "LinkMgmt.Adapter0.Rsp.Disable"],
        ["LinkMgmt.Adapter1.Rsp.Active", "LinkMgmt.Adapter1.Rsp.PMNAK", "LinkMgmt.Adapter1.Rsp.L1", "LinkMgmt.Adapter1.Rsp.L2", "LinkMgmt.Adapter1.Rsp.LinkReset", "LinkMgmt.Adapter1.Rsp.Disable"],
    ];
    if req {
        let k = match enc {
            0x1 => 0,
            0x4 => 1,
            0x8 => 2,
            0x9 => 3,
            0xC => 4,
            _ => return None,
        };
        Some(REQ[stack][k])
    } else {
        match enc {
            0x1 => Some(RSP[stack][0]),
            0x2 => Some(RSP[stack][1]),
            0x4 => Some(RSP[stack][2]),
            0x8 => Some(RSP[stack][3]),
            0x9 => Some(RSP[stack][4]),
            0xC => Some(RSP[stack][5]),
            _ => None,
        }
    }
}

/// Link State Injection of one stack (9.5.4.4.4 / 9.5.4.4.5): enable edge, the response the injected request waits for (name, deadline tick), counters.
#[derive(Clone, Debug, Default)]
pub struct Lsi {
    en: bool,
    await_rsp: Option<(&'static str, u64)>,
    pub inj_req: u64,
    pub inj_rsp: u64,
    /// Responses that arrived while injection was enabled and were not the expected one ("unexpected responses are discarded").
    pub discarded: u64,
    /// The expected response did not come within 8 ms.
    pub timeouts: u64,
}

/// The compliance script of the Rust die when it is the golden die against the reference module (`+UCIE_COMP=n`): once the traffic of the run is through it programs the Adapter
/// Compliance Control of both dies over the sideband (the module's through register writes), retrains the Link, programs the injection registers of the scenario and reads the module's
/// Adapter Test Status back. Scenario 1: Flit Tx Injection of Test flits both ways; 2: Link State Injection, each die injects a request and the other answers (stack 0); 3: Flit Tx and
/// Retry Injection by the module (corrupted Test flits, Nak, replay); 4: PHY only Link Training mode (01b) with Flit Tx Injection enabled, which must inject nothing.
#[derive(Clone, Debug, Default)]
pub struct CompScript {
    kind: u8,
    stage: u8,
    t0: u64,
    mark: usize,
    pub ok: u64,
    pub bad: u64,
    /// What the checks read (for the failure message).
    pub note: String,
}

/// Defects of the compliance engines (negative tests and fault runs): a Link State request with another encoding than the register names, a response to a request that is not the
/// registered one, a response nobody asked for, a payload flit in Adapter Compliance Mode, a parameter exchange message in Adapter Compliance Mode.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CompFlt {
    WrongRequest,
    WrongResponse,
    UnsolicitedResponse,
    PayloadInCompliance,
    CapInCompliance,
    /// Flit Tx Injection runs in PHY only Link Training mode (01b).
    InjectInPhyOnly,
    /// A write of 1 to Force Link Reset is ignored: the Link does not go through TRAINERROR (UC-CP6).
    IgnoreFlr,
}

/// State of the register-driven injection of the Test/Compliance Register Block: Flit Tx Injection Control (9.5.4.4.2), Retry Injection Control (9.5.4.4.6) and the bits of the Adapter
/// Test Status (9.5.4.4.3) they drive. Defined here: the 32-bit LFSR is x^32 + x^22 + x^2 + x + 1 (Galois), "Flit Byte Offset" counts payload bytes, a Tx Retry Error Threshold of 0
/// means no threshold.
#[derive(Clone, Debug, Default)]
pub struct CompInj {
    fti_en: bool,
    fti_sent: u64,
    fti_done: bool,
    last_inj: bool,
    cur_inj: bool,
    alt_test: bool,
    lfsr: u32,
    ri_en: bool,
    ri_since: u64,
    ri_next: u64,
    ri_errs: u64,
    ri_seq: Option<u8>,
    retry_events: u64,
    retrain_req: bool,
    /// Adapter NOP flits and Test flits injected, Test flits received without CRC error, errors injected, the retry threshold was exceeded.
    pub inj_nop: u64,
    pub inj_test: u64,
    pub test_rx: u64,
    pub err_inj: u64,
    pub thr_hit: u64,
}


/// The payload pattern base of the Protocol Layer stub of stack `stack` for sequence number `seq` (defined here: stack 1 uses the bitwise complement pattern 0x5a so that a flit
/// routed to the wrong stack is recognised from its payload).
pub fn stub_base(stack: u8, seq: u8) -> u8 {
    if stack == 1 { seq ^ 0x5a } else { seq }
}

/// The payload pattern of the CXL kinds (defined here): CXL.io flits use the stack's pattern, CXL.cachemem flits xor 0x21, ARB/MUX flits xor 0x42, so that a flit of the wrong
/// protocol identifier is recognised from its payload.
pub fn kind_mask(pid: u8) -> u8 {
    match pid {
        2 => 0x21,
        3 => 0x42,
        _ => 0,
    }
}

/// Defects of the stack multiplexer for the negative tests and fault runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StackFlt {
    /// Once, from the 60th flit on, a payload flit of the same stack as the flit before it is sent (UC-ST1).
    NoNop,
    /// The first payload flit carries the Stack Identifier 1 but the payload of Stack 0 (UC-ST4).
    Misroute,
    /// A {LinkMgmt.Adapter1.Req.Active} message is sent although Stack 1 was not negotiated (UC-ST3).
    Stack1Msg,
}

/// What a CXL Adapter advertises: the modes, the LatOpt formats, the protocols of {AdvCap.CXL} and its role (UCIe 4.0 3.2.1.2, Figure 3-4: the Downstream Port sends
/// {FinCap.Adapter} / {FinCap.CXL}, the Upstream Port waits for its {AdvCap.Adapter}).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CxlCfg {
    pub mode256: bool,
    pub mode68: bool,
    pub lat5: bool,
    pub lat6: bool,
    pub io: bool,
    pub cache: bool,
    pub mem: bool,
    pub dp: bool,
}

/// Defects of the CXL parameter exchange and flits for the negative tests and fault runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CxlFlt {
    /// The Upstream Port sends its {AdvCap.Adapter} before the Downstream Port's (UC-CX1).
    UpEarly,
    /// {FinCap.CXL} keeps the PCIe bit set (UC-CX2).
    FinBad,
    /// A byte of the DLP bytes of a CXL.io flit is wrong, from the 60th flit on (UC-CX3).
    DlpBad,
    /// Flit Header byte 0 bit 4 (reserved for CXL.cachemem) is set in a CXL.cachemem flit (UC-CX3).
    Bit4,
    /// A CXL.io flit goes out with protocol identifier 10b (CXL.cachemem) (UC-CX4).
    Kind,
}

/// FDI bring-up state of Stack 1 (the Stack Mux keeps independent Link state machines per stack, 3.1).
#[derive(Clone, Copy, Debug, Default)]
struct S1 {
    peer_req: bool,
    peer_req_tk: u64,
    rsp_sent: bool,
    rsp_rx: bool,
    req_sent: bool,
}

/// The flit format number (Table 3-6) of a resolved capability word: 1 Raw, 2 68B, 3 Standard 256B End Header, 4 Standard 256B Start Header, 5 Latency-Optimized without Optional
/// Bytes, 6 Latency-Optimized with Optional Bytes, 0 none.
pub fn fmt_of(fin: u64) -> u8 {
    if fin & ADV_RAW != 0 {
        1
    } else if fin & ADV_CXL256 != 0 {
        // Table 3-9: Format 6 with CXL_LatOpt_Fmt6, Format 5 with CXL_LatOpt_Fmt5, else Format 4
        if fin & ADV_LAT6 != 0 {
            6
        } else if fin & ADV_LAT5 != 0 {
            5
        } else {
            4
        }
    } else if fin & ADV_68B != 0 {
        2
    } else if fin & FIN_LATOPT_OPT != 0 {
        6
    } else if fin & FIN_STD_START != 0 {
        4
    } else if fin & FIN_STD_END != 0 {
        3
    } else if fin & FIN_68B != 0 {
        2
    } else if fin & FIN_LATOPT_NO != 0 {
        5
    } else {
        0
    }
}

/// The advertisement bit of the flit format `fmt` (the {AdvCap.Adapter} / {FinCap.Adapter} data bit of Table 7-10).
pub fn fmt_bit(fmt: u8) -> u64 {
    match fmt {
        1 => ADV_RAW,
        2 => FIN_68B,
        4 => FIN_STD_START,
        5 => FIN_LATOPT_NO,
        6 => FIN_LATOPT_OPT,
        _ => FIN_STD_END,
    }
}

/// The protocol identifier the Protocol Layer stub puts in the flit header for a resolved FinCap.
pub fn pid_of(fin: u64) -> u8 {
    if fin & ADV_STREAM != 0 { PID_STREAM } else { PID_PCIE }
}

/// Link state of the Adapter (the Adapter LSM towards the Protocol Layer, 10.2, 3.5).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lsm {
    Reset,
    /// Parameter exchange (Part 2).
    Param,
    /// FDI bring-up (Part 3): `{LinkMgmt.Adapter0.Req.Active}` sent, waiting.
    Bringup,
    Active,
}

/// Retry transmitter.
#[derive(Debug)]
struct RetryTx {
    next: u8,
    /// (sequence number, payload, stack identifier) of the unacknowledged payload flits; the Tx Retry buffer is shared by the stacks (3.8).
    window: VecDeque<(u8, Vec<u8>, u8, u8)>,
    replay: Option<usize>,
}

/// A register access the Adapter originates.
#[derive(Clone, Copy, Debug)]
pub struct RegOp {
    pub write: bool,
    pub cfg: bool,
    pub addr: u32,
    pub data: u32,
}

/// Replay timeout of the retry transmitter in ticks (defined here: UCIe 4.0 3.8 requires a replay timer but gives no value).
pub const REPLAY_TIMEOUT_TICKS: u64 = 2500;
/// An Ack is sent after this many flits were received in order (defined here: UCIe 4.0 3.8 leaves the Ack frequency open).
pub const ACK_EVERY: u32 = 4;
/// An Ack is sent after this many idle ticks when flits are unacknowledged (defined here, same reason).
pub const ACK_IDLE_TICKS: u64 = 20;
/// Flits the retry buffer holds (defined here: UCIe 4.0 3.8 does not size it; 64 flits keep the sequence number window below half of 255).
pub const RETRY_WINDOW: usize = 64;

/// Explicit Sequence Number Flits with a non-zero Flit Sequence Number a Port has transmitted before it leaves the Sequence Number Handshake Phase (PCIe Base 6.0 4.2.3.4.2.1.2).
pub const SHP_EXPLICIT_EXIT: u32 = 9;
/// Ack Flits with a non-zero Flit Sequence Number a Port has transmitted, after it received an Explicit Sequence Number Flit, before it leaves the phase (PCIe Base 6.0 4.2.3.4.2.1.2).
pub const SHP_ACK_EXIT: u32 = 3;
/// Flits transmitted in the Sequence Number Handshake Phase without leaving it: the phase times out and the Adapter requests Retrain (UCIe 4.0 3.8, 10.2.8).
pub const SHP_TIMEOUT_FLITS: u32 = 128;
/// Flits of the phase the Protocol Layer stub needs before it supplies the first payload (defined here, so that the phase also sends NOP Explicit Sequence Number Flits).
pub const SHP_STUB_DELAY: u32 = 4;

/// Parity bytes per unit of N (UCIe 4.0 3.9).
const PARITY_BYTES: usize = rlt::PARITY_PER_N;
/// Ticks the Adapter stays quiet (nothing to send, nothing unacknowledged) before it asks for PM (defined here: UCIe 4.0 10.1.7 requires an empty retry buffer and no pending flits).
pub const PM_QUIET_TICKS: u64 = 300;
/// Ticks the Adapter stays in L1 / L2 before it asks for Active again (defined here).
pub const PM_HOLD_TICKS: u64 = 12_000;
/// `with_link_down` scenario (defined here: a harness code above the RDI state encodings): a sideband packet with a wrong Control Parity (a line error) is sent after the batch.
pub const LD_SB_CP: u8 = 0x15;
/// `with_link_down` scenario (defined here, as `LD_SB_CP`): a sideband packet with a wrong Data Parity.
pub const LD_SB_DP: u8 = 0x16;
/// `with_link_down` scenario (defined here): after the batch a NOP flit with a wrong CRC goes to the partner (a line error of a Link without Retry: UC-AD18); the partner must take the Link to TRAINERROR.
pub const LD_NR_CRC: u8 = 0x17;
/// Ticks the stub Protocol Layer holds the FDI in LinkReset / Disabled before it asks for Active again (defined here).
pub const LD_HOLD_TICKS: u64 = 3_000;



/// Counters of the adapter.
#[derive(Clone, Debug, Default)]
pub struct Counters {
    pub flits_tx: u64,
    pub payload_tx: u64,
    pub payload_rx_ok: u64,
    pub payload_bad: u64,
    pub crc_err: u64,
    pub naks_tx: u64,
    pub naks_rx: u64,
    pub acks_tx: u64,
    pub replays: u64,
    pub discards: u64,
    /// Parameter exchanges that found no common protocol / flit format (Invalid Parameter Exchange, 9.5.3.2 bit 5; UC-AD19) and the Links they took to LinkError.
    pub inv_pe: u64,
    pub inv_pe_down: u64,
    /// Runtime Link Testing (3.9): {ParityFeature.Req} sent, Ack / Nak sent (as the responder) and received (as the requester), parity inserts sent, inserts checked, parity bytes that were wrong.
    pub rlt_req: u64,
    pub rlt_ack_tx: u64,
    pub rlt_nak_tx: u64,
    pub rlt_ack_rx: u64,
    pub rlt_nak_rx: u64,
    pub rlt_ins: u64,
    pub rlt_chk: u64,
    pub rlt_err: u64,
    pub rlt_timeouts: u64,
    /// NOP flits inserted by the stack multiplexer, payload flits sent / received per stack.
    pub nop_ins: u64,
    pub stack_tx: [u64; 2],
    pub stack_rx: [u64; 2],
    /// CXL: payload flits sent per (stack, kind) and received per kind (kind 0 CXL.io, 1 CXL.cachemem, 2 ARB/MUX), flits with wrong DLP bytes.
    pub kind_tx: [[u64; 3]; 2],
    pub kind_rx: [u64; 3],
    pub dlp_bad: u64,
}

/// Defects of the Format 1 / Format 2 transmitter for the negative tests and fault runs; each carries the ordinal of the flit / PDS token / word it hits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum F2Flt {
    /// The CRC of the n-th 68B flit is wrong (UC-AD8).
    Crc(u64),
    /// The n-th 68B payload flit has Flit Header byte 1 bits 7:6 = 10b, valid CRC (UC-AD9).
    Hdr(u64),
    /// The n-th PDS token has byte 0 bit 4 clear (UC-AD10).
    PdsHdr(u64),
    /// The n-th PDS token carries a wrong sequence number field (UC-AD11).
    PdsSeq(u64),
    /// The n-th PDS token ends one 64B chunk early (UC-AD12).
    PdsShort(u64),
    /// The n-th PDS token has a nonzero padding byte (UC-AD13).
    PdsZero(u64),
    /// Replays start without the PDS (UC-AD14).
    NoPdsReplay,
    /// At the n-th idle point the stream is not terminated with a PDS for the given number of ticks (UC-AD15).
    NoPds(u64, u64),
    /// Raw Format: byte 17 of the n-th 64B word is wrong (UC-AD16).
    RawByte(u64),
    /// The n-th 68B payload flit has the bits `.1` of Flit Header byte 0 and `.2` of byte 1 inverted, valid CRC (the header fields of Tables 3-2 / 3-3 one at a time).
    HdrXor(u64, u8, u8),
    /// The n-th PDS token has the bits `.1` of header byte 0 and `.2` of byte 1 inverted (the reserved bits of a PDS Flit Header without Retry, Table 3-2).
    PdsXor(u64, u8, u8),
}

/// Defects of the Sequence Number Handshake Phase for the negative tests and fault runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShpFlt {
    /// Two Explicit Sequence Number Flits in a row at the 5th flit of the phase (UC-SH1).
    Double,
    /// The phase is skipped: payload flits go out back to back (UC-SH1).
    NoPhase,
    /// A NOP Explicit Sequence Number Flit carries NEXT_TX_FLIT_SEQ_NUM instead of NEXT_TX_FLIT_SEQ_NUM - 1 (UC-SH2).
    NopSeq,
    /// The Ack Flits carry sequence number 0 ("no Ack or Nak"), so that the phase never completes, and the phase is not left after 128 flits (UC-SH3).
    ZeroAck,
    /// The Adapter sends no flit in the phase (a silent partner for the timeout test of the other Adapter; no rule is violated).
    Mute,
    /// Like `Mute` in the first Sequence Number Handshake Phase only; the phases after a Retrain run normally (the partner times out, requests Retrain and the link recovers).
    MuteOnce,
}

/// State of the Sequence Number Handshake Phase of one Adapter (UCIe 4.0 3.8, PCIe Base 6.0 4.2.3.4.2.1.2).
#[derive(Clone, Copy, Debug, Default)]
pub struct Shp {
    /// The phase is running (cleared when it is left or when it timed out).
    pub on: bool,
    /// The last flit sent was an Explicit Sequence Number Flit (CONSECUTIVE_TX_EXPLICIT_SEQ_NUM_FLITS >= 1).
    last_e: bool,
    /// Explicit Sequence Number Flits (non-zero number) and Ack Flits (non-zero number, after an Explicit flit was received) sent, flits sent in the phase.
    pub expl: u32,
    pub acks: u32,
    pub sent: u32,
    /// An Explicit Sequence Number Flit with a non-zero number was received in this phase.
    pub rx_expl: bool,
    pub timed_out: bool,
}

/// Byte offsets (defined here: UCIe 4.0 9.5.1.11 .. 9.5.1.16 give no offsets, "design dependent") of the Sideband Mailbox registers in the UCIe Link DVSEC.
pub const MBX_INDEX_LOW: u32 = 0x40;
/// Sideband Mailbox Index High (9.5.1.12), offset defined here.
pub const MBX_INDEX_HIGH: u32 = 0x44;
/// Sideband Mailbox Data Low (9.5.1.13), offset defined here.
pub const MBX_DATA_LOW: u32 = 0x48;
/// Sideband Mailbox Data High (9.5.1.14), offset defined here.
pub const MBX_DATA_HIGH: u32 = 0x4c;
/// Sideband Mailbox Control (9.5.1.15), offset defined here.
pub const MBX_CONTROL: u32 = 0x50;
/// Sideband Mailbox Status (9.5.1.16), offset defined here.
pub const MBX_STATUS: u32 = 0x54;

/// Defects of the Sideband Mailbox for the negative tests and fault runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MbxFlt {
    /// The access goes out with another address than the Index registers hold (UC-MX1).
    WrongAddr,
    /// The Write/Read trigger bit does not clear when the access completes (UC-RG2: the next read of the Control register differs from the register file).
    NeverClears,
}

/// Defects of the register file served over the sideband (negative tests and fault runs).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RegFlt {
    /// A write changes read-only bits (UC-RG2).
    RoWritable,
    /// A write of 1 sets a write-1-to-clear bit (UC-RG3).
    W1cSets,
    /// Writes to read / write bits are dropped (UC-RG1).
    RwNotStored,
    /// A dword that no register covers reads nonzero (UC-RG4).
    RsvdNonzero,
}

/// The register accesses the harnesses issue to the partner: Link DVSEC write / read back, D2D/PHY Register Block write / read back of a read / write + write-1-to-clear register,
/// the Register Block Header, a write-1-to-clear register, an undefined dword inside the block (reads 0) and an address outside it (Unsupported Request).
pub fn reg_test_ops() -> Vec<RegOp> {
    let op = |write: bool, cfg: bool, addr: u32, data: u32| RegOp { write, cfg, addr, data };
    vec![
        op(true, true, 0x10, 0xffff_ffff),
        op(false, true, 0x10, 0),
        op(true, false, 0x30, 0xffff_ffff),
        op(false, false, 0x30, 0),
        op(false, false, 0x00, 0),
        op(true, false, 0x10, 0xffff_ffff),
        op(false, false, 0x10, 0),
        op(false, false, 0x800, 0),
        op(false, false, 0x3000, 0),
        // the Register Locator 1 Low (Link DVSEC), the Test/Compliance Register Block header (locator 1) and a read / write field of its Adapter Compliance Control (the Compliance Mode field only: a
        // write of the Force Link Reset bit would reset the Link, and 11b is reserved: the mode stays normal)
        op(false, true, 0x24, 0),
        op(false, false, 0x10_0000, 0),
        op(true, false, 0x10_0020, 0x0000_0003),
        op(false, false, 0x10_0020, 0),
        // the hardware-driven registers (UCIe Link Status, Header Log 2): their value is the checker's to judge (UC-RG5)
        op(false, true, 0x14, 0),
        op(false, false, 0x2c, 0),
    ]
}

/// The register block and the byte offset a sideband register access addresses: configuration accesses the UCIe Link DVSEC (block 0, address bits 19:12 must be 0), memory accesses
/// the D2D/PHY Register Block with locator 0 (block 1) and the Test/Compliance Register Block with locator 1 (block 2), the locator being address bits 23:20; `None`: no such block.
pub fn reg_target(cfg: bool, addr: u32) -> Option<(u8, u32)> {
    let rl = addr >> 20;
    if cfg {
        (rl == 0 && (addr >> 12) & 0xff == 0).then_some((0, addr & 0xfff))
    } else {
        match rl {
            0 => Some((1, addr & 0xf_ffff)),
            1 => Some((2, addr & 0xf_ffff)),
            _ => None,
        }
    }
}

/// What the register accesses `ops`, issued one after the other, must return from a conforming register file: (completion status, read data); status 1 is Unsupported Request.
pub fn reg_expect(ops: &[RegOp]) -> Vec<(u8, Option<u32>)> {
    let mut f = RegFile::new();
    ops.iter()
        .map(|op| {
            let (blk, off) = reg_target(op.cfg, op.addr).unwrap_or((9, 0));
            let ok = blk != 9 && off % 4 == 0 && regs::in_block(blk, off);
            if !ok {
                (1, None)
            } else if op.write {
                f.write(blk, off, op.data, 0xf);
                (0, None)
            } else if matches!((blk, off), (0, 0x14) | (1, 0x2c) | (1, 0x1134)) {
                (0, None)
            } else {
                (0, Some(f.read(blk, off)))
            }
        })
        .collect()
}

/// What the transmit side picked.
enum Pick {
    Flit(Vec<u8>, Hdr),
    /// A replay starts in a running 68B stream: the stream must first be terminated with a PDS (3.3.2.1).
    NeedPds,
}

/// Defects of the Runtime Link Testing rules (UC-RL1 .. UC-RL3).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RltFlt {
    /// A parity byte is wrong and nobody says it is a test (UC-RL1).
    BadByte,
    /// The Adapter that sent {ParityFeature.Req} asks the RDI to leave Retrain / L1 without waiting for the response (UC-RL2; shows when the partner answers late or never, see `Mute`).
    EarlyExit,
    /// A receiver that finds a parity error logs nothing (UC-RL3).
    NoLog,
    /// A responder that never answers {ParityFeature.Req} (the requester's 8 ms handshake timeout runs out).
    Mute,
    /// A requester that was told Nak does not show it in bit 9 of the Error and Link Testing Control register (UC-RL3).
    NoNakBit,
}

/// The Adapter of one die with its protocol layer stub: sends `total` payload flits and checks what it receives.
pub struct Adapter {
    pub adv: u64,
    pub fin: u64,
    /// The resolved flit format (1 Raw, 2 68B, 3 Standard 256B End Header) once the parameters are exchanged.
    pub fmt: u8,
    pub lsm: Lsm,
    pub total: u64,
    pub cnt: Counters,
    peer_adv: Option<u64>,
    peer_fin: Option<u64>,
    adv_sent: bool,
    fin_sent: bool,
    req_sent: bool,
    rsp_rx: bool,
    peer_req: bool,
    rsp_sent: bool,
    tx: RetryTx,
    rx_cur: Vec<u8>,
    rx_exp: u8,
    rx_last_good: u8,
    nak_pending: Option<u8>,
    nak_sched: bool,
    rx_since_ack: u32,
    ack_pending: bool,
    idle_ticks: u64,
    replay_timer: u64,
    pub mismatch: bool,
    /// Defects of the Adapter for the negative tests: corrupt the CRC of the n-th flit sent, skip a sequence number.
    pub flt_crc_at: Option<u64>,
    /// From the n-th flit on CRC1 of a Format 5 / 6 flit covers bytes 128..241 only instead of 128..253 (UC-AD1).
    pub flt_crc_short: Option<u64>,
    pub flt_skip_seq_at: Option<u64>,
    /// Reserved byte set in the n-th flit sent / wrong sequence number in the n-th payload flit / an Ack for flits never sent / a replay that skips its first flit / payload in a
    /// NOP flit / wrong FinCap / protocol identifier 2 / Stack Identifier 1 / an extra Management flit, each with a valid CRC.
    pub flt_rsvd_at: Option<u64>,
    pub flt_seq_at: Option<u64>,
    pub flt_badack: bool,
    pub flt_replay_skip: bool,
    pub flt_nop_payload: bool,
    pub flt_fin: Option<u64>,
    pub flt_pid_at: Option<u64>,
    pub flt_stack_at: Option<u64>,
    pub flt_mgmt_at: Option<u64>,
    mgmt_done: bool,
    /// Register file served to the partner's register access requests.
    /// The register file the Adapter serves to the partner's sideband accesses: the UCIe Link DVSEC (configuration accesses, block 0) and the D2D/PHY Register Block (memory
    /// accesses, block 1) of chapter 9 (`regs`); everything else is an Unsupported Request.
    pub regs: RegFile,
    pub ci: CompInj,
    /// Adapter Compliance Mode in force (9.5.4.4.1: the register value at the last entry of RDI state status to Retrain; 0 normal, 1 PHY only, 2 Adapter Compliance), the Link State
    /// Injection engines of the two stacks, the previous Force Link Reset bit, the format kept across a Force Link Reset in a compliance mode, the compliance defect.
    pub acm: u8,
    pub lsi: [Lsi; 2],
    acm_flr: bool,
    /// Adapter LSM LinkReset / Disabled negotiation of stack 0 (UCIe 4.0 3.5, 10.3.3.5, 10.3.3.6, 10.3.3.8): the state this die asks for after its batch (RDI_LINKRESET /
    /// RDI_DISABLED, 0 = none), the phase (0 idle, 1 request sent, 2 FDI in the state and RDI requested, 3 RDI in the state, held, then Active is asked again), the state, the
    /// tick of the phase, the partner's request and response, the batch that follows the Link coming back, and whether the plan ran.
    ld_plan: u8,
    ld_phase: u8,
    ld_kind: u8,
    ld_t0: u64,
    ld_quiet: u64,
    ld_peer: Option<u8>,
    ld_rsp_rx: bool,
    pub ld_done: bool,
    /// Set when this die sent a packet with a wrong parity as a line error (the scenario `with_link_down(LD_SB_CP / LD_SB_DP)`); the harness tells its checker (`declare_line_error`).
    pub line_err_pending: bool,
    /// Set when this die queued a flit with a wrong CRC as a line error (`with_link_down(LD_NR_CRC)`); the harness tells its checker (`declare_flit_error_at_tx`).
    pub flit_err_pending: bool,
    /// A defect: the response to a LinkReset / Disabled request names the other state and the Adapter goes no further (UC-SB13; the requester must not take it as its response).
    pub flt_ld_wrong: bool,
    acm_fin: Option<u64>,
    pub flt_comp: Option<CompFlt>,
    flt_comp_done: bool,
    pub comp: Option<CompScript>,
    /// The harness sets the injection registers of this die itself (no sideband write the checker could see).
    pub ci_script: bool,
    pub flt_reg: Option<RegFlt>,
    reg_ov: std::collections::BTreeMap<(u8, u32), u32>,
    reg_q: VecDeque<RegOp>,
    reg_out: Vec<(u8, RegOp)>,
    next_tag: u8,
    /// Sideband Mailbox (9.5.1.11 .. 9.5.1.16): trigger pending, the tag of the access in flight, sequence of the tags, defect; the harness script that exercises the partner's mailbox
    /// (`with_mbx_script`) with its stage, polling count, expectations and the number of transactions that returned what the partner's registers hold.
    mbx_go: bool,
    mbx_tag: Option<u8>,
    mbx_seq: u8,
    pub flt_mbx: Option<MbxFlt>,
    mbx_script: bool,
    mbx_t: usize,
    mbx_stage: u8,
    mbx_polls: u32,
    pub mbx_ok: u64,
    pub mbx_bad: u64,
    /// Results of the register accesses this die originated: (op, completion status, data).
    pub reg_results: Vec<(RegOp, u8, Option<u32>)>,
    /// Defect: reuse tag 3 for every request / drop the completions / answer reads without data / send an unrequested completion.
    pub flt_tag_reuse: bool,
    pub flt_no_cpl: bool,
    pub flt_cpl_nodata: bool,
    pub flt_orphan_cpl: bool,
    tk: u64,
    peer_req_tk: u64,
    pushed: bool,
    /// Bytes on their way to the Physical Layer (all formats), the 68B stream state: bytes since the last 256B boundary, stream running (not paused by a PDS).
    txq: VecDeque<u8>,
    s_off: usize,
    s_live: bool,
    replay_first: bool,
    rx2: Stream2Rx,
    raw_tx: u64,
    raw_rxn: u64,
    raw_buf: Vec<u8>,
    nopds_until: u64,
    pub flt2: Option<F2Flt>,
    /// Power management plan: the RDI PM states (RDI_L1 / RDI_L2) the Adapter enters and leaves one after the other, each after the traffic of the batch so far is through;
    /// after each round `total` grows by `batch` flits (10.1.7: the retry buffer is empty and no flit is pending before PM is requested).
    pub pm_plan: Vec<u8>,
    pub pm_stage: usize,
    pm_phase: u8,
    pm_req: Option<u8>,
    pm_t0: u64,
    batch: u64,
    quiet: u64,
    /// The FDI state status the Adapter LSM shows (ifc encodings): Active, L1 / L2 during PM, Retrain after an L1 exit, Reset after an L2 exit.
    fdi_ov: Option<u8>,
    pub pm_rounds: u64,
    /// Adapter LSM power management negotiation (UCIe 4.0 3.5, 3.6): the partner's {LinkMgmt.Adapter0.Req.L1 / L2} (RDI encoding) not yet answered, the answer to this die's request
    /// (`Some(true)` {Rsp.L1 / L2}, `Some(false)` {Rsp.PMNAK}), this Adapter LSM is in PM, and the PM exit handshake ({Req.Active} / {Rsp.Active}) of an L1 exit: the partner's request, this
    /// die's response sent, the partner's response received.
    pm_ad_peer: Option<u8>,
    pm_ad_rsp: Option<bool>,
    pm_ad_in: bool,
    pm_exit_peer: bool,
    pm_exit_rsp_sent: bool,
    pm_exit_rsp_rx: bool,
    /// FDI stall handshake (10.3.2) of the PM entry: `pl_stallreq` of the Adapter, `lp_stallack` of the Protocol Layer stub (one clock after the request), the registered request.
    pub fdi_stall_req: bool,
    pub fdi_stall_ack: bool,
    fdi_stall_q: bool,
    fdi_ack_seen: bool,
    /// RDI stall handshake: the registered `pl_stallreq` of the Physical Layer.
    rdi_stall_q: bool,
    /// Defects for the negative tests: the PM entry skips the Adapter LSM handshake (UC-PM6); the FDI goes to L1 / L2 without the stall handshake (UC-FD5); the Adapter never
    /// acknowledges `pl_stallreq` of the Physical Layer (the Link never leaves Active: the handshake must not be skipped by the Physical Layer, see `phy.flt_no_stall`).
    pub flt_pm_no_ad: bool,
    /// Hardware-driven register state (UCIe 4.0 9.5.1.6, 9.5.3.2, 9.5.3.5): the last RDI status was LinkError / Retrain, the CRC errors counted so far.
    hw_le: bool,
    hw_rt: bool,
    hw_crc: u64,
    /// The register reads of the hardware-driven registers of the partner that follow a Link coming back from a LinkError (`+UCIE_LD=5 / 6`): see `reinit`.
    pub extra_reads: bool,
    /// A defect: the hardware-driven Link Status bits do not follow the Link (UC-RG5).
    pub flt_hw_regs: bool,
    /// Defects of the no-Retry rules: a reserved header bit set in one flit (UC-AD17), a CRC error that is not a UIE (UC-AD18), a parameter exchange without a common format that never times out (UC-AD19).
    /// (XOR mask of header byte 0, of header byte 1) applied to one no-Retry flit: reserved bits that must stay zero.
    pub flt_nr_hdr: Option<(u8, u8)>,
    /// Runtime Link Testing (3.9): the Transmitter / Receiver of the current Active period, what the Retrain / L1 negotiation armed for the next one, the negotiation state.
    pub rlt_tx: Option<rlt::Tx>,
    pub rlt_rx: Option<rlt::Rx>,
    rlt_arm: (bool, bool),
    rlt_neg: bool,
    rlt_req_t: Option<u64>,
    rlt_peer_req: bool,
    rlt_peer_t: Option<u64>,
    rlt_rsp: Option<bool>,
    rlt_hold: bool,
    rlt_seen: (u64, u64),
    /// `+UCIE_RLT=n`: after the batch this die requests a Retrain (the Link Control retrain trigger) and `n` more flits run over the Link that comes back.
    pub rlt_plan: Option<(u64, bool)>,
    rlt_ph: u8,
    rlt_t0: u64,
    /// After the batch over the Link that came back from the Retrain this die reads the partner's Runtime Link Testing registers (the Parity Log, Correctable Error Status, the Control register).
    pub rlt_reads: bool,
    /// The harness programs the enables as soon as the register test of the run is through (it wrote all ones to them), and the Retrain is replaced by the L1 round of the PM plan (`rlt_l1`).
    pub rlt_early: bool,
    pub rlt_l1: bool,
    /// Software (the harness) writes the Error and Link Testing Control registers of both dies before it triggers the Retrain: this die's value (`with_rlt`) and the partner's (`with_rlt_peer`, a
    /// register write over the sideband). The register test of every run writes all ones to the register first, so the enables have to be programmed again after it.
    rlt_ctl_own: Option<u32>,
    rlt_ctl_peer: Option<u32>,
    /// This die wrote its own control register: the harness tells its checker (`Checker::set_rlt_control`).
    pub rlt_local_write: Option<u32>,
    /// Test feature: this die corrupts one parity byte on purpose (a Link bit error for the partner's Runtime Link Testing checker): the harness tells its checker (`declare_parity_error_at_tx`).
    pub rlt_inject_bad: bool,
    pub rlt_err_pending: bool,
    pub flt_rlt: Option<RltFlt>,
    flt_rlt_done: bool,
    pub flt_nr_crc: bool,
    pub flt_nofmt: bool,
    pub flt_fdi_no_stall: bool,
    /// Bursty Protocol Layer stub (ticks on / ticks off, 0: always has data); 700 for Format 2 so that PDS tokens occur mid-run.
    pub stub_gap: u64,
    /// 68B flits and PDS tokens sent / received, bad PDS tokens received, Raw words received wrongly.
    pub f2_tx: u64,
    pub pds_tx: u64,
    pub pds_rx: u64,
    pub pds_err: u64,
    pub raw_bad: u64,
    pds_seen: u64,
    /// Sequence Number Handshake Phase: state, defect, phases completed / timed out, Retrain request towards the Physical Layer, previous RDI status.
    pub shp: Shp,
    /// The byte layout of the resolved 256B format (Formats 3 .. 6), once the parameters are exchanged.
    pub lay: Option<Layout>,
    /// Stack multiplexing (Multi_Protocol_Enable negotiated): the stack of the flit sent last when it was a payload flit, round robin pointer, Stack 1 FDI bring-up, defect.
    pub mux: bool,
    /// CXL: configuration, own and peer {AdvCap.CXL}, resolved {FinCap.CXL}, enabled flit kinds, round robin per stack, parameter exchange progress, defect.
    pub cxl: Option<CxlCfg>,
    cxl_adv: u64,
    peer_cxl_adv: Option<u64>,
    peer_cxl_fin: Option<u64>,
    cxl_adv_sent: bool,
    cxl_fin_sent: bool,
    pub cxl_fin: u64,
    kinds: [bool; 3],
    kr: [usize; 2],
    pub flt_cxl: Option<CxlFlt>,
    /// Management Transport (UCIe 8.1 / 8.2): the gateway of the mainband path (created when Management Transport was negotiated in the Adapter capabilities) and of the sideband
    /// path (created by `with_sb_mgmt`, the negotiation is declared by the harness), configurations, defects and counters.
    pub mpg: Option<Mpg>,
    pub mpg_sb: Option<Mpg>,
    mg_cfg: Option<MpgCfg>,
    sb_cfg: Option<MpgCfg>,
    pub flt_mpg: Option<MpgFlt>,
    pub flt_mpg_sb: Option<MpgFlt>,
    sb_started: bool,
    mg_last: bool,
    pub mg_flits_tx: u64,
    pub mg_flits_rx: u64,
    pub mg_rx_bad: u64,
    last_stack: Option<u8>,
    rr: u8,
    s1: S1,
    pub flt_stack: Option<StackFlt>,
    flt_stack_done: bool,
    pub flt_shp: Option<ShpFlt>,
    flt_shp_done: bool,
    shp_phase_no: u32,
    pub shp_exits: u64,
    pub shp_timeouts: u64,
    shp_retrain: bool,
    /// Retry was not negotiated for a flit format (2 .. 6): Tables 3-2 / 3-4 (no Ack / Nak and sequence number fields), an implicit sequence number, a CRC error is an Uncorrectable Internal Error.
    pub nr: bool,
    /// A CRC error of a flit without Retry was seen: the Adapter takes the RDI to LinkError (3.3.2: "strongly recommended to treat a CRC error as an Uncorrectable Internal Error").
    nr_uie: bool,
    /// This Adapter took the Link down for a CRC error without Retry: another batch runs over the retrained Link (like the module's `soft_l2_reset`).
    uie_taken: bool,
    /// The tick at which this Adapter began its parameter exchange (the timeout of 8 ms of 3.2.1.2 counts from the RDI going Active), while it has found no valid format.
    pe_t0: Option<u64>,
    prev_rdi: u8,
}

impl Adapter {
    pub fn new(total: u64) -> Adapter {
        Adapter::with_format(total, 3)
    }

    /// An Adapter that advertises the flit format `fmt` (1 Raw, 2 68B, 3 Standard 256B End Header) for Streaming (Table 3-10). Raw is advertised together with Retry: Raw wins and
    /// Retry is then not enabled (3.2.1.2).
    pub fn with_format(total: u64, fmt: u8) -> Adapter {
        let f = fmt_bit(fmt);
        Adapter {
            adv: ADV_STREAM | ADV_RETRY | ADV_STACK0 | f,
            fin: 0,
            fmt: 0,
            lsm: Lsm::Reset,
            total,
            cnt: Counters::default(),
            peer_adv: None,
            peer_fin: None,
            adv_sent: false,
            fin_sent: false,
            req_sent: false,
            rsp_rx: false,
            peer_req: false,
            rsp_sent: false,
            tx: RetryTx { next: 1, window: VecDeque::new(), replay: None },
            rx_cur: Vec::new(),
            rx_exp: 1,
            rx_last_good: 0,
            nak_pending: None,
            nak_sched: false,
            rx_since_ack: 0,
            ack_pending: false,
            idle_ticks: 0,
            replay_timer: 0,
            mismatch: false,
            flt_crc_at: None,
            flt_crc_short: None,
            flt_skip_seq_at: None,
            flt_rsvd_at: None,
            flt_seq_at: None,
            flt_badack: false,
            flt_replay_skip: false,
            flt_nop_payload: false,
            flt_fin: None,
            flt_pid_at: None,
            flt_stack_at: None,
            flt_mgmt_at: None,
            mgmt_done: false,
            regs: RegFile::new(),
            ci: CompInj { lfsr: 0xace1_2345, ..CompInj::default() },
            ci_script: false,
            flt_reg: None,
            reg_ov: std::collections::BTreeMap::new(),
            reg_q: VecDeque::new(),
            reg_out: Vec::new(),
            next_tag: 1,
            mbx_go: false,
            mbx_tag: None,
            mbx_seq: 0,
            flt_mbx: None,
            mbx_script: false,
            mbx_t: 0,
            mbx_stage: 0,
            mbx_polls: 0,
            mbx_ok: 0,
            mbx_bad: 0,
            reg_results: Vec::new(),
            flt_tag_reuse: false,
            flt_no_cpl: false,
            flt_cpl_nodata: false,
            flt_orphan_cpl: false,
            tk: 0,
            peer_req_tk: 0,
            pushed: false,
            txq: VecDeque::new(),
            s_off: 0,
            s_live: false,
            replay_first: false,
            rx2: Stream2Rx::new(true),
            raw_tx: 0,
            raw_rxn: 0,
            raw_buf: Vec::new(),
            nopds_until: 0,
            flt2: None,
            pm_plan: Vec::new(),
            pm_stage: 0,
            pm_phase: 0,
            pm_req: None,
            pm_t0: 0,
            batch: total,
            quiet: 0,
            fdi_ov: None,
            pm_rounds: 0,
            pm_ad_peer: None,
            pm_ad_rsp: None,
            pm_ad_in: false,
            pm_exit_peer: false,
            pm_exit_rsp_sent: false,
            pm_exit_rsp_rx: false,
            fdi_stall_req: false,
            fdi_stall_ack: false,
            fdi_stall_q: false,
            fdi_ack_seen: false,
            rdi_stall_q: false,
            flt_pm_no_ad: false,
            hw_le: false,
            hw_rt: false,
            hw_crc: 0,
            extra_reads: false,
            flt_hw_regs: false,
            flt_nr_hdr: None,
            rlt_tx: None,
            rlt_rx: None,
            rlt_arm: (false, false),
            rlt_neg: false,
            rlt_req_t: None,
            rlt_peer_req: false,
            rlt_peer_t: None,
            rlt_rsp: None,
            rlt_hold: false,
            rlt_seen: (0, 0),
            rlt_plan: None,
            rlt_ph: 0,
            rlt_t0: 0,
            rlt_reads: false,
            rlt_early: false,
            rlt_l1: false,
            rlt_ctl_own: None,
            rlt_ctl_peer: None,
            rlt_local_write: None,
            rlt_inject_bad: false,
            rlt_err_pending: false,
            flt_rlt: None,
            flt_rlt_done: false,
            flt_nr_crc: false,
            flt_nofmt: false,
            flt_fdi_no_stall: false,
            stub_gap: if fmt == 2 { 700 } else { 0 },
            f2_tx: 0,
            pds_tx: 0,
            pds_rx: 0,
            pds_err: 0,
            raw_bad: 0,
            pds_seen: 0,
            shp: Shp::default(),
            lay: None,
            mux: false,
            cxl: None,
            cxl_adv: 0,
            peer_cxl_adv: None,
            peer_cxl_fin: None,
            cxl_adv_sent: false,
            cxl_fin_sent: false,
            cxl_fin: 0,
            kinds: [true, false, false],
            kr: [0, 0],
            flt_cxl: None,
            mpg: None,
            mpg_sb: None,
            mg_cfg: None,
            sb_cfg: None,
            flt_mpg: None,
            flt_mpg_sb: None,
            sb_started: false,
            mg_last: false,
            mg_flits_tx: 0,
            mg_flits_rx: 0,
            mg_rx_bad: 0,
            last_stack: None,
            rr: 0,
            s1: S1::default(),
            flt_stack: None,
            flt_stack_done: false,
            flt_shp: None,
            flt_shp_done: false,
            shp_phase_no: 0,
            shp_exits: 0,
            shp_timeouts: 0,
            shp_retrain: false,
            nr: false,
            nr_uie: false,
            uie_taken: false,
            pe_t0: None,
            prev_rdi: RDI_RESET,
            acm: 0,
            lsi: [Lsi::default(), Lsi::default()],
            acm_flr: false,
            ld_plan: 0,
            ld_phase: 0,
            ld_kind: 0,
            ld_t0: 0,
            ld_quiet: 0,
            ld_peer: None,
            ld_rsp_rx: false,
            ld_done: false,
            line_err_pending: false,
            flit_err_pending: false,
            flt_ld_wrong: false,
            acm_fin: None,
            flt_comp: None,
            flt_comp_done: false,
            comp: None,
        }
    }

    /// This Adapter also advertises Multi_Protocol_Enable and Stack1_Enable: two identical Streaming stacks multiplexed over the Adapter (3.1).
    pub fn with_mux(mut self) -> Adapter {
        self.adv |= ADV_MULTI | ADV_STACK1;
        self
    }

    /// A CXL Adapter (data path only): advertises CXL 256B and / or 68B Flit Mode with Retry and the {AdvCap.CXL} protocols of `cfg`; its Protocol Layer stub sends CXL.io flits
    /// (protocol identifier 01b), CXL.cachemem flits (10b) and, when both exist, ARB/MUX flits (11b).
    pub fn with_cxl(total: u64, cfg: CxlCfg) -> Adapter {
        let mut a = Adapter::with_format(total, 4);
        a.adv = ADV_RETRY | ADV_STACK0 | if cfg.mode256 { ADV_CXL256 } else { 0 } | if cfg.mode68 { ADV_68B } else { 0 } | if cfg.lat5 { ADV_LAT5 } else { 0 } | if cfg.lat6 { ADV_LAT6 } else { 0 } | if cfg.dp { ADV_DP } else { ADV_UP };
        a.cxl_adv = (if cfg.io { CXL_IO } else { 0 }) | (if cfg.cache { CXL_CACHE } else { 0 }) | (if cfg.mem { CXL_MEM } else { 0 }) | CXL_68B_VH;
        a.cxl = Some(cfg);
        a
    }

    /// The UCIe Link Control register (9.5.1.5) was written before the Link trained (the harness stands for software): a flit format is advertised only if its enable bit is set
    /// (68B Flit Format 13, Standard 256B End Header 14, Standard 256B Start Header 15, Latency-Optimized 256B without / with Optional Bytes 16 / 17 = {AdvCap.Adapter} bits 23 .. 27).
    pub fn with_link_control(mut self, lc: u32) -> Adapter {
        self.regs.write(0, 0x10, lc, 0xf);
        let enabled = u64::from(lc >> 13 & 0x1f) << 23;
        self.adv = (self.adv & !(0x1f << 23)) | (self.adv & enabled);
        self
    }

    /// The Error and Link Testing Control register (9.5.3.9) as software wrote it before the Link trained: Runtime Link Testing Tx Enable (bit 4), Rx Enable (bit 5), Number of 64 Byte
    /// Inserts (bits 8:6). The feature takes effect after the Link goes through Retrain or L1 (`with_rlt_plan`).
    pub fn with_rlt(mut self, ctl: u32) -> Adapter {
        self.regs.write(1, 0x30, ctl | 0x4, 0xf);
        self.rlt_ctl_own = Some(ctl | 0x4);
        self
    }

    /// The partner's Error and Link Testing Control register, which this die writes over the sideband when it programs the enables before the Retrain.
    pub fn with_rlt_peer(mut self, ctl: u32) -> Adapter {
        self.rlt_ctl_peer = Some(ctl | 0x4);
        self
    }

    /// After the batch this die takes the Link through a Retrain and `more` flits run over the Link that comes back (the Runtime Link Testing negotiation happens in that Retrain).
    pub fn with_rlt_plan(mut self, more: u64) -> Adapter {
        self.rlt_plan = Some((more, true));
        self
    }

    /// The partner takes the Link through the Retrain of `with_rlt_plan`: `more` flits run over the Link that comes back.
    pub fn with_rlt_follow(mut self, more: u64) -> Adapter {
        self.rlt_plan = Some((more, false));
        self
    }

    /// This Adapter advertises the Management Transport protocol (bit 31 of the capabilities); with a 256B flit format both ends then run the mainband management path with `cfg`.
    pub fn with_mgmt(mut self, cfg: MpgCfg) -> Adapter {
        self.adv |= FIN_MGMT;
        self.mg_cfg = Some(cfg);
        self
    }

    /// The sideband management path is up (declared negotiated by the harness: the SBFE negotiation of MBINIT.PARAM is not modelled) with the gateway configuration `cfg`.
    pub fn with_sb_mgmt(mut self, cfg: MpgCfg) -> Adapter {
        self.sb_cfg = Some(cfg);
        self.mpg_sb = Some(Mpg::new(cfg));
        self
    }

    /// The layout of the flits with protocol identifier `pid` (CXL.io flits have the DLP bytes, everything else the Streaming / CXL.cachemem positions).
    fn lay_for(&self, pid: u8) -> Option<Layout> {
        flit256::layout(self.fmt, if self.cxl.is_some() && pid == 1 { Class::Io } else { Class::Cache })
    }

    fn kinds_on(&self) -> [bool; 3] {
        if self.cxl.is_some() { self.kinds } else { [true, false, false] }
    }

    fn nkinds(&self) -> u64 {
        self.kinds_on().iter().filter(|k| **k).count() as u64
    }

    /// Stack `st` still has a payload flit to send.
    fn stack_want(&self, st: u8) -> bool {
        let k = self.kinds_on();
        (0..3).any(|i| k[i] && self.cnt.kind_tx[usize::from(st)][i] < self.total)
    }

    /// Stacks enabled (1, or 2 once Multi_Protocol_Enable was negotiated).
    pub fn nst(&self) -> u64 {
        if self.mux { 2 } else { 1 }
    }

    /// Payload flits a batch sends over all enabled stacks.
    fn tot(&self) -> u64 {
        self.total * self.nst() * self.nkinds()
    }

    /// The sideband management path: Management Port Messages from the Physical Layer to the gateway, the gateway's messages to the sideband (one at a time, when the sideband
    /// transmitter is idle). It starts when the RDI is Active.
    fn sb_mgmt_step(&mut self, phy: &mut Phy) {
        if self.mpg_sb.is_some() && !self.sb_started && phy.rdi_sts == RDI_ACTIVE && phy.cfg.sbfe_neg && !phy.sb_mgmt_up() {
            // the negotiation ended without Management Port Messages in both directions: the sideband gateway never starts
            self.mpg_sb = None;
        }
        let Some(m) = self.mpg_sb.as_mut() else { return };
        // the Heartbeat mechanism runs on the sideband path (8.2.5.1.3)
        m.hb = true;
        m.ms = phy.cfg.ms;
        if phy.take_mpm_cp_error() {
            m.parity_error(self.tk);
        }
        phy.sb_mgmt_cleared = !m.mgmt_up(self.tk);
        if !self.sb_started && phy.rdi_sts == RDI_ACTIVE {
            self.sb_started = true;
            m.flt = self.flt_mpg_sb;
            m.start();
        }
        while let Some((h, pl)) = phy.mpm_in.pop_front() {
            match mpg::sb_decode(h, &pl) {
                Ok(msg) => m.on_mpm(&msg, self.tk),
                Err(_) => self.mg_rx_bad += 1,
            }
        }
        m.step(self.tk);
        if phy.sb_idle()
            && let Some(msg) = m.take()
        {
            let (mut h, pl) = mpg::sb_encode(&msg);
            if self.flt_mpg_sb == Some(MpgFlt::Reserved) && matches!(msg, Mpm::Mtp { .. }) {
                h |= 1 << 5;
            }
            let d = if pl.is_empty() { None } else { Some(pl.iter().fold(0, |a, w| a ^ w)) };
            phy.push_sideband_mpm(sb::seal(h, d), &pl);
        }
    }

    /// The Finalized Configuration of the Adapter: protocol and format, layout, stacks, Retry.
    fn set_fin(&mut self, fin: u64) {
        self.fin = fin;
        self.fmt = fmt_of(fin);
        self.lay = flit256::layout(self.fmt, Class::Stream);
        self.mux = fin & ADV_MULTI != 0;
        self.rx2.retry = fin & ADV_RETRY != 0;
        self.nr = self.fmt >= 2 && fin & ADV_RETRY == 0;
        // Management Transport on the mainband works over the 256B formats only (8.2.5.2.3: with Format 1 or 2 the management protocol is disabled)
        self.mpg = match self.mg_cfg {
            Some(cfg) if fin & FIN_MGMT != 0 && matches!(self.fmt, 3..=6) => {
                let mut m = Mpg::new(cfg);
                m.flt = self.flt_mpg;
                Some(m)
            }
            _ => None,
        };
    }

    /// The {FinCap.CXL} is known: the flit kinds the CXL stub sends (CXL.io when CXL.io is enabled, CXL.cachemem when CXL.cache or CXL.mem is, ARB/MUX when both).
    fn set_cxl_fin(&mut self, f: u64) {
        self.cxl_fin = f;
        self.cxl_fin_sent = true;
        let (io, cm) = (f & CXL_IO != 0, f & (CXL_CACHE | CXL_MEM) != 0);
        self.kinds = [io, cm, io && cm];
    }

    /// FDI bring-up: the Protocol Layer stub requests Active at once ({LinkMgmt.Adapter0.Req.Active}, and Adapter1 for the second stack).
    fn begin_bringup(&mut self, phy: &mut Phy) {
        Self::send_msg(phy, "LinkMgmt.Adapter0.Req.Active", 0, None);
        self.req_sent = true;
        if self.mux || self.flt_stack == Some(StackFlt::Stack1Msg) {
            Self::send_msg(phy, "LinkMgmt.Adapter1.Req.Active", 0, None);
            self.s1.req_sent = true;
        }
        self.lsm = Lsm::Bringup;
    }

    /// Retry is enabled and the format has flits with sequence numbers (not Raw Format): the Sequence Number Handshake Phase applies.
    fn shp_applies(&self) -> bool {
        self.fin & ADV_RETRY != 0 && self.fmt != 1
    }

    /// Start the phase: at every FDI Active entry (3.8: "must be performed as part of every FDI Active Entry Handshake").
    fn shp_start(&mut self) {
        self.shp_phase_no += 1;
        // an Explicit flit the partner sent before this Adapter's FDI Active entry counts (the receive path is up from the Rx_active response on)
        self.shp = Shp { on: self.shp_applies() && self.flt_shp != Some(ShpFlt::NoPhase), rx_expl: self.shp.rx_expl, ..Shp::default() };
    }

    pub fn is_active(&self) -> bool {
        self.lsm == Lsm::Active
    }

    pub fn done(&self) -> bool {
        self.batch_done() && self.pm_stage >= self.pm_plan.len() && self.pm_phase == 0
    }

    /// The traffic of the current batch is through (sent, acknowledged, received).
    pub fn batch_done(&self) -> bool {
        self.is_active()
            && self.cnt.payload_tx >= self.tot()
            && self.tx.window.is_empty()
            && self.txq.is_empty()
            && self.cnt.payload_rx_ok >= self.tot()
            && (!self.mbx_script || self.mbx_t >= 5)
            && self.mpg.as_ref().is_none_or(|m| m.idle())
            && self.mpg_sb.as_ref().is_none_or(|m| m.idle())
    }

    fn send_msg(phy: &mut Phy, name: &str, info: u16, data: Option<u64>) {
        let m = crate::msg::by_name(name);
        let d = if m.data { Some(data.unwrap_or(0)) } else { None };
        let h = sb::msg_hdr(sb::SRC_ADAPTER, sb::DST_REMOTE | 1, m.code, m.sub, info, d);
        phy.push_sideband(h, d);
    }

    /// The register bits the hardware drives: UCIe Link Status (9.5.1.6: Raw Format Enabled, Link Width enabled, Link Speed enabled, Link Status, Link Training/Retraining, Flit Format
    /// Status), Header Log 2 (9.5.3.8: Parameter Exchange Successful, Flit Format), and the event bits of the error status registers (9.5.3.2 Internal Error "if LinkError state was
    /// detected on the RDI", Invalid Parameter Exchange; 9.5.3.5 CRC Error Detected when Retry was negotiated, Adapter LSM transition to Retrain).
    fn hw_regs(&mut self, phy: &Phy) {
        use crate::seq_table::{S_ACTIVE, S_L1, S_L2, S_RESET, S_TRAINERROR};
        let up = matches!(phy.rdi_sts, RDI_ACTIVE | crate::phy::RDI_RETRAIN | RDI_PMNAK | RDI_L1 | crate::phy::RDI_L2) && self.lsm == Lsm::Active && !self.flt_hw_regs;
        let training = !matches!(phy.st, S_RESET | S_ACTIVE | S_L1 | S_L2 | S_TRAINERROR);
        let width = match phy.mbtx.map.functional.len() {
            8 => 1u32,
            16 => 2,
            32 => 3,
            64 => 4,
            _ => 0,
        };
        let fmt = u32::from(self.fmt);
        let speed = u32::from(phy.neg_rate);
        let ls_mask = 1 | 0xf << 7 | 0xf << 11 | 1 << 15 | 1 << 16 | 0xf << 22;
        let ls_val = if up { u32::from(fmt == 1) | width << 7 | speed << 11 | 1 << 15 | u32::from(training) << 16 | fmt << 22 } else { u32::from(training) << 16 };
        self.regs.hw_ro(0, 0x14, ls_mask, ls_val);
        if phy.adv_geometry() {
            // 9.5.3.39 Clock, Track, Valid and Sideband Repair: the result of the Advanced Package repair flow (bits 19:16 / 23:20: the sideband repair Results of 4.5.3.2, `sbrepair.rs`)
            self.regs.hw_ro(1, 0x1134, 0x00ff_0fff, phy.adv.reg() | phy.sb_fields());
        }
        let param = matches!(self.lsm, Lsm::Bringup | Lsm::Active) && !self.flt_hw_regs;
        self.regs.hw_ro(1, 0x2c, 1 << 13 | 0xf << 14, if param { 1 << 13 | fmt << 14 } else { 0 });
        // events: a LinkError of the RDI is an Internal Error; sticky across the Link going down (see `reinit`)
        let le = phy.rdi_sts == crate::phy::RDI_LINKERROR;
        if le && !self.hw_le {
            self.regs.hw_write(1, 0x10, 1 << 2, 1 << 2);
        }
        self.hw_le = le;
        if self.mismatch {
            self.regs.hw_write(1, 0x10, 1 << 5, 1 << 5);
        }
        if self.fin & ADV_RETRY != 0 && self.cnt.crc_err > self.hw_crc {
            self.regs.hw_write(1, 0x1c, 1, 1);
        }
        self.hw_crc = self.cnt.crc_err;
        let rt = phy.rdi_sts == crate::phy::RDI_RETRAIN && self.lsm == Lsm::Active;
        if rt && !self.hw_rt {
            self.regs.hw_write(1, 0x1c, 2, 2);
        }
        self.hw_rt = rt;
    }

    /// Runtime Link Testing (3.9): the {ParityFeature.*} negotiation while the RDI is in Retrain or L1, the Transmitter / Receiver of the Active period that follows, the Retrain the
    /// plan of `+UCIE_RLT` asks for. "The Adapter that initiates the {ParityFeature.Req} must not request Retrain exit (L1 exit) to local RDI until a response ... has been received";
    /// "If an Adapter is only responding ... the Adapter must not delay the L1 exit or Retrain exit transitions on the RDI."
    /// An Adapter handshake took longer than 8 ms (9.5.3.2 bit 0 Adapter Timeout; Header Log 2 [3:0] "captures the reason for the first Adapter Timeout": 0001b the Parameter Exchange flow
    /// timed out; 3.9 gives the same encoding to the {ParityFeature.Req} handshake: "A timeout for this explicit Ack/Nak handshake must be reported in the Header Log 2 register as Adapter
    /// Timeout encoding 0001b").
    fn log_adapter_timeout(&mut self, enc: u32) {
        self.regs.hw_write(1, 0x10, 1, 1);
        if self.regs.read(1, 0x2c) & 0xf == 0 {
            self.regs.hw_ro(1, 0x2c, 0xf, enc);
        }
    }

    pub fn rlt_phase(&self) -> u8 {
        if self.rlt_plan.is_some() { self.rlt_ph } else { 4 }
    }

    fn rlt_step(&mut self, phy: &mut Phy) {
        let ctl = self.regs.read(1, 0x30);
        let (tx_en, rx_en, n) = (ctl >> 4 & 1 != 0, ctl >> 5 & 1 != 0, rlt::n_of(ctl));
        let sts = phy.rdi_sts;
        let cb = phy.chunk_bytes();
        let neg = matches!(sts, crate::phy::RDI_RETRAIN | RDI_L1) && self.lsm == Lsm::Active;
        if neg && !self.rlt_neg {
            // the Adapter LSMs are in Retrain / L1: a new negotiation (the counts of an earlier Active period are gone)
            self.rlt_neg = true;
            self.rlt_arm = (false, false);
            self.rlt_rsp = None;
            if tx_en && n.is_some() {
                Self::send_msg(phy, "ParityFeature.Req", 0, None);
                self.cnt.rlt_req += 1;
                self.rlt_req_t = Some(self.tk);
                self.rlt_hold = self.flt_rlt != Some(RltFlt::EarlyExit);
            }
        }
        if neg {
            if self.rlt_peer_req && self.flt_rlt == Some(RltFlt::Mute) {
                self.rlt_peer_req = false;
            }
            if self.rlt_peer_req {
                self.rlt_peer_req = false;
                // the Receiver is ready before the response is sent; a Nak when it is not enabled or the inserts do not fit the RDI width ("the Adapter as a receiver of parity bytes is
                // permitted to issue a {ParityFeature.Nak} if software sets up a number of parity byte insertions that does not amount to 256B or a multiple of the RDI width")
                if rx_en && n.is_some_and(|n| (PARITY_BYTES * n as usize).is_multiple_of(cb)) {
                    self.rlt_arm.1 = true;
                    Self::send_msg(phy, "ParityFeature.Ack", 0, None);
                    self.cnt.rlt_ack_tx += 1;
                } else {
                    Self::send_msg(phy, "ParityFeature.Nak", 0, None);
                    self.cnt.rlt_nak_tx += 1;
                }
            }
            if let Some(ok) = self.rlt_rsp.take()
                && self.rlt_req_t.is_some()
            {
                self.rlt_req_t = None;
                self.rlt_hold = false;
                if ok {
                    self.rlt_arm.0 = true;
                    self.cnt.rlt_ack_rx += 1;
                } else {
                    // "The requesting Adapter must log the Nak in a status register": Parity Feature Nak received (9.5.3.9 bit 9)
                    if self.flt_rlt != Some(RltFlt::NoNakBit) {
                        self.regs.hw_write(1, 0x30, 1 << 9, 1 << 9);
                    }
                    self.cnt.rlt_nak_rx += 1;
                }
            }
            if let Some(t0) = self.rlt_req_t
                && self.tk - t0 >= 8 * phy.cfg.ms
            {
                // no response within the 8 ms of the explicit handshake: a UIE
                self.rlt_req_t = None;
                // (the exit stays held: the Link is on its way to TRAINERROR, no request to leave Retrain / L1 goes out meanwhile)
                self.cnt.rlt_timeouts += 1;
                self.log_adapter_timeout(1);
                phy.force_link_error();
            }
        } else {
            self.rlt_neg = false;
            self.rlt_hold = false;
            self.rlt_req_t = None;
            // a request that arrives while this Adapter is not in Retrain / L1 (for good): not ready, a Nak after a short wait for the RDI of this die to catch up with the partner's
            if self.rlt_peer_req {
                let t0 = *self.rlt_peer_t.get_or_insert(self.tk);
                if self.tk - t0 > 2_000 {
                    self.rlt_peer_req = false;
                    self.rlt_peer_t = None;
                    Self::send_msg(phy, "ParityFeature.Nak", 0, None);
                    self.cnt.rlt_nak_tx += 1;
                }
            }
        }
        if neg {
            self.rlt_peer_t = None;
        }
        if self.rlt_hold {
            phy.rdi_req = if sts == RDI_L1 { RDI_L1 } else { crate::phy::RDI_RETRAIN };
        }
        // the counts begin at 0 at every RDI Active entry and are gone when the RDI leaves Active; the Link is renegotiated before the next entry
        if sts == RDI_ACTIVE && self.prev_rdi != RDI_ACTIVE {
            self.rlt_tx = self.rlt_arm.0.then(|| n.map(rlt::Tx::new)).flatten();
            self.rlt_rx = self.rlt_arm.1.then(|| n.map(rlt::Rx::new)).flatten();
            self.rlt_arm = (false, false);
            self.rlt_seen = (0, 0);
        } else if sts != RDI_ACTIVE {
            self.rlt_tx = None;
            self.rlt_rx = None;
        }
        // the plan: once the batch is through and the Link is quiet the die asks for the Retrain, and `n` more flits run over the Link that comes back
        if let Some((more, lead)) = self.rlt_plan {
            match self.rlt_ph {
                0 if !lead && sts == crate::phy::RDI_RETRAIN => self.rlt_ph = 3,
                0 if lead
                    && sts == RDI_ACTIVE
                    && if self.rlt_early {
                        self.reg_done() && self.reg_results.len() >= reg_test_ops().len() && self.cnt.flits_tx > 40
                    } else {
                        self.done() && self.reg_done() && self.txq.is_empty() && self.tk > 2_000
                    } =>
                {
                    // software programs the enables of both dies (the register test wrote all ones to them), then triggers the Retrain
                    if let Some(c) = self.rlt_ctl_own {
                        self.regs.write(1, 0x30, c, 0xf);
                        self.rlt_local_write = Some(c);
                    }
                    if let Some(c) = self.rlt_ctl_peer {
                        self.reg_q.push_back(RegOp { write: true, cfg: false, addr: 0x30, data: c });
                        self.extra_reads = true;
                    }
                    self.rlt_ph = if self.rlt_l1 { 2 } else { 1 };
                    self.rlt_t0 = self.tk;
                }
                1 if self.tk - self.rlt_t0 > 2_000 && self.reg_done() && self.done() && self.txq.is_empty() && sts == RDI_ACTIVE => {
                    self.request_retrain();
                    self.rlt_ph = 2;
                }
                2 if sts == crate::phy::RDI_RETRAIN => self.rlt_ph = 3,
                3 if sts == RDI_ACTIVE && self.lsm == Lsm::Active => {
                    self.total += more;
                    self.rlt_ph = 4;
                }
                4 if self.rlt_reads && self.done() && self.reg_done() => {
                    for addr in [0x34u32, 0x38, 0x1c, 0x30] {
                        self.reg_q.push_back(RegOp { write: false, cfg: false, addr, data: 0 });
                    }
                    self.extra_reads = true;
                    self.rlt_ph = 5;
                }
                _ => {}
            }
        }
    }

    /// The stall handshakes of 10.3.2 (rule 8: the path between `pl_stallreq` and `lp_stallack` has a flip-flop, so every acknowledgement is one clock behind its request).
    /// RDI: this Adapter acknowledges `pl_stallreq` of the Physical Layer once it is at a clean data boundary (68B: the PDS token and its padding went out, rule 4; 256B: a flit
    /// boundary); it holds the acknowledgement until the request falls. FDI: the Protocol Layer stub acknowledges the Adapter's `pl_stallreq` one clock later.
    fn stall_acks(&mut self, phy: &mut Phy) {
        let req_q = std::mem::replace(&mut self.rdi_stall_q, phy.stall_req);
        let clean = self.txq.is_empty() && !(self.fmt == 2 && self.s_live) && !self.rlt_tx.as_ref().is_some_and(|t| t.due());
        phy.stall_ack = req_q && (phy.stall_ack || clean);
        let f_q = std::mem::replace(&mut self.fdi_stall_q, self.fdi_stall_req);
        self.fdi_stall_ack = f_q;
    }

    /// Process adapter messages and the Adapter LSM. Called every tick.
    pub fn msgs(&mut self, phy: &mut Phy) {
        self.tk += 1;
        self.stall_acks(phy);
        if std::mem::take(&mut self.nr_uie) {
            self.uie_taken = true;
            phy.force_link_error();
        }
        self.comp_poll();
        self.acm_poll(phy);
        if std::mem::take(&mut self.ci.retrain_req) {
            phy.want_retrain = Some(crate::phy::RT_TXSELFCAL);
        }
        if phy.rdi_sts == crate::phy::RDI_RETRAIN {
            self.ci.retry_events = 0;
            if self.prev_rdi != crate::phy::RDI_RETRAIN && self.fmt >= 3 && !self.nr {
                // 3.3.2.1: partially received flits are discarded after the state change; the partial flit this side was sending is dropped too and comes again from the retry buffer
                self.rx_cur.clear();
                self.txq.clear();
                if !self.tx.window.is_empty() {
                    self.tx.replay = Some(0);
                    self.replay_first = true;
                }
            }
        }
        // the Adapter asks the Physical Layer for Active once it reports the Link trained (RDI bring-up: NOP, then Active)
        phy.rdi_req = match self.ld_phase {
            2 => self.ld_kind,
            3 if self.tk - self.ld_t0 >= LD_HOLD_TICKS => RDI_ACTIVE,
            3 => self.ld_kind,
            _ if !phy.inband_pres => 0,
            _ => self.pm_req.unwrap_or(RDI_ACTIVE),
        };
        // the RDI is in LinkError (TRAINERROR): the Adapter LSM follows (10.3.3.7: RDI before the Adapter LSM), the FDI status goes through LinkError to Reset
        if phy.rdi_sts == crate::phy::RDI_LINKERROR && self.lsm != Lsm::Reset && self.acm == 0 {
            self.fdi_ov = Some(ifc::LINKERROR);
        }
        if self.lsm != Lsm::Reset && phy.rdi_sts == RDI_RESET && self.tk > 1 && phy.st == crate::seq_table::S_RESET {
            self.reinit();
        }
        self.pm(phy);
        self.ld_step(phy);
        self.sb_mgmt_step(phy);
        self.hw_regs(phy);
        if self.lsm == Lsm::Active
            && let Some(m) = self.mpg.as_mut()
        {
            m.step(self.tk);
        }
        // every return of the RDI to Active from Retrain is an FDI Active entry: the Sequence Number Handshake Phase runs again (the sequence numbers and the retry buffer go on)
        if self.lsm == Lsm::Active && phy.rdi_sts == RDI_ACTIVE && self.prev_rdi == crate::phy::RDI_RETRAIN && self.acm == 0 {
            self.shp_start();
        }
        if phy.rdi_sts != RDI_ACTIVE {
            self.shp.rx_expl = false;
        }
        self.rlt_step(phy);
        self.prev_rdi = phy.rdi_sts;
        if std::mem::take(&mut self.shp_retrain) {
            phy.want_retrain = Some(crate::phy::RT_TXSELFCAL);
        }
        while let Some(r) = phy.adapter_in.pop_front() {
            if self.acm_rx(phy, r.m.name) {
                continue;
            }
            match r.m.name {
                "AdvCap.Adapter" => self.peer_adv = Some(r.data),
                "FinCap.Adapter" => self.peer_fin = Some(r.data),
                "LinkMgmt.Adapter0.Req.Active" => {
                    self.peer_req = true;
                    self.peer_req_tk = self.tk;
                    if self.lsm == Lsm::Active && self.pm_phase >= 2 {
                        self.pm_exit_peer = true;
                    }
                }
                "LinkMgmt.Adapter0.Rsp.Active" => {
                    self.rsp_rx = true;
                    if self.lsm == Lsm::Active && self.pm_phase == 7 {
                        self.pm_exit_rsp_rx = true;
                    }
                }
                "LinkMgmt.Adapter0.Req.L1" => self.pm_ad_peer = Some(RDI_L1),
                "LinkMgmt.Adapter0.Req.L2" => self.pm_ad_peer = Some(crate::phy::RDI_L2),
                "LinkMgmt.Adapter0.Rsp.L1" | "LinkMgmt.Adapter0.Rsp.L2" => self.pm_ad_rsp = Some(true),
                "LinkMgmt.Adapter0.Rsp.PMNAK" => self.pm_ad_rsp = Some(false),
                "LinkMgmt.Adapter0.Req.LinkReset" => self.ld_peer = Some(RDI_LINKRESET),
                "LinkMgmt.Adapter0.Req.Disable" => self.ld_peer = Some(RDI_DISABLED),
                // only the response of the state this die asked for completes its request
                "LinkMgmt.Adapter0.Rsp.LinkReset" if self.ld_phase == 1 && self.ld_kind == RDI_LINKRESET => self.ld_rsp_rx = true,
                "LinkMgmt.Adapter0.Rsp.Disable" if self.ld_phase == 1 && self.ld_kind == RDI_DISABLED => self.ld_rsp_rx = true,
                "AdvCap.CXL" => self.peer_cxl_adv = Some(r.data),
                "FinCap.CXL" => self.peer_cxl_fin = Some(r.data),
                "LinkMgmt.Adapter1.Req.Active" => {
                    self.s1.peer_req = true;
                    self.s1.peer_req_tk = self.tk;
                }
                "LinkMgmt.Adapter1.Rsp.Active" => self.s1.rsp_rx = true,
                "ParityFeature.Req" => self.rlt_peer_req = true,
                "ParityFeature.Ack" => self.rlt_rsp = Some(true),
                "ParityFeature.Nak" => self.rlt_rsp = Some(false),
                _ => {}
            }
        }
        while let Some((h, d)) = phy.adapter_pkts.pop_front() {
            if sb::is_reg_req(sb::opcode(h)) {
                self.reg_serve(phy, h, d);
            } else {
                self.reg_cpl(h, d);
            }
        }
        if self.lsm == Lsm::Active {
            self.reg_issue(phy);
            if self.mbx_go && self.mbx_tag.is_none() {
                self.mbx_issue(phy);
            }
            self.mbx_script_step();
            self.comp_step(phy);
            if self.flt_orphan_cpl {
                self.flt_orphan_cpl = false;
                phy.push_sideband(sb::cpl_hdr(sb::OP_CPL, 17, 0xf, sb::ST_SC, None), None);
            }
        }
        match self.lsm {
            Lsm::Reset => {
                if phy.rdi_sts == RDI_ACTIVE {
                    if self.acm != 0
                        && let Some(f) = self.acm_fin
                    {
                        // compliance mode: the format of the parameter exchange before the Link Reset is kept, FDI stays in Reset
                        self.set_fin(f);
                        self.lsm = Lsm::Active;
                    } else {
                        self.lsm = Lsm::Param;
                    }
                }
            }
            Lsm::Param if self.cxl.is_some() => {
                // Figure 3-4: the DP sends {AdvCap.Adapter}, the UP waits for it and answers with its own, the DP sends {FinCap.Adapter}; then {AdvCap.CXL} (DP, UP) and {FinCap.CXL} (DP)
                let dp = self.cxl.is_some_and(|c| c.dp);
                let early = self.flt_cxl == Some(CxlFlt::UpEarly);
                if !self.adv_sent && (dp || self.peer_adv.is_some() || early) {
                    Self::send_msg(phy, "AdvCap.Adapter", 0, Some(self.adv));
                    self.adv_sent = true;
                }
                if !self.fin_sent {
                    if dp {
                        if let Some(pa) = self.peer_adv {
                            let fin = resolve(self.adv, pa);
                            self.set_fin(fin);
                            Self::send_msg(phy, "FinCap.Adapter", 0, Some(fin));
                            self.fin_sent = true;
                        }
                    } else if let Some(pf) = self.peer_fin {
                        self.set_fin(pf);
                        self.fin_sent = true;
                    }
                }
                if self.fin_sent && !self.cxl_fin_sent {
                    if (dp || self.peer_cxl_adv.is_some()) && !self.cxl_adv_sent {
                        Self::send_msg(phy, "AdvCap.CXL", 0, Some(self.cxl_adv));
                        self.cxl_adv_sent = true;
                    }
                    if dp {
                        if let (true, Some(pc)) = (self.cxl_adv_sent, self.peer_cxl_adv) {
                            let mut f = (self.cxl_adv & pc) & (CXL_IO | CXL_MEM | CXL_CACHE | CXL_68B_VH);
                            if self.flt_cxl == Some(CxlFlt::FinBad) {
                                f |= CXL_PCIE;
                            }
                            Self::send_msg(phy, "FinCap.CXL", 0, Some(f));
                            self.set_cxl_fin(f);
                        }
                    } else if let Some(f) = self.peer_cxl_fin {
                        self.set_cxl_fin(f);
                    }
                }
                if self.cxl_fin_sent {
                    self.begin_bringup(phy);
                }
            }
            Lsm::Param => {
                if !self.adv_sent {
                    Self::send_msg(phy, "AdvCap.Adapter", 0, Some(self.adv));
                    self.adv_sent = true;
                }
                let t0 = *self.pe_t0.get_or_insert(self.tk);
                if let Some(pa) = self.peer_adv
                    && !self.fin_sent
                    && fmt_of(resolve(self.adv, pa)) == 0
                {
                    // 3.2.1.2 / 9.5.3.2: no valid protocol or Flit Format: "Invalid Parameter Exchange" is set, the parameter exchange does not complete and its 8 ms timeout (RDI Active)
                    // is a UIE: the RDI goes to LinkError
                    if self.cnt.inv_pe_down == self.cnt.inv_pe {
                        self.cnt.inv_pe += 1;
                        self.regs.hw_write(1, 0x10, 1 << 5, 1 << 5);
                    }
                    if self.tk - t0 >= 8 * phy.cfg.ms && self.cnt.inv_pe_down < self.cnt.inv_pe && !self.flt_nofmt {
                        self.cnt.inv_pe_down += 1;
                        self.log_adapter_timeout(1);
                        phy.force_link_error();
                    }
                } else if let Some(pa) = self.peer_adv
                    && !self.fin_sent
                {
                    let fin = resolve(self.adv, pa);
                    self.set_fin(fin);
                    // Streaming: no {FinCap.Adapter} is exchanged, each side resolves from the two AdvCaps (3.2.1.2, Table 3-10)
                    if self.fin & ADV_STREAM == 0 || self.flt_fin.is_some() {
                        Self::send_msg(phy, "FinCap.Adapter", 0, Some(self.flt_fin.unwrap_or(self.fin)));
                    }
                    self.fin_sent = true;
                }
                let streaming = self.fin & ADV_STREAM != 0;
                if self.fin_sent && (streaming || self.peer_fin.is_some()) {
                    if !streaming && self.peer_fin != Some(self.fin) {
                        self.mismatch = true;
                    }
                    self.begin_bringup(phy);
                }
            }
            Lsm::Bringup => {
                if self.peer_req && !self.rsp_sent && self.tk > self.peer_req_tk {
                    Self::send_msg(phy, "LinkMgmt.Adapter0.Rsp.Active", 0, None);
                    self.rsp_sent = true;
                }
                if self.mux && self.s1.peer_req && !self.s1.rsp_sent && self.tk > self.s1.peer_req_tk {
                    Self::send_msg(phy, "LinkMgmt.Adapter1.Rsp.Active", 0, None);
                    self.s1.rsp_sent = true;
                }
                let s1_up = !self.mux || (self.s1.rsp_sent && self.s1.rsp_rx && self.s1.req_sent);
                if self.rsp_sent && self.rsp_rx && self.req_sent && s1_up {
                    self.lsm = Lsm::Active;
                    self.shp_start();
                    if let Some(m) = self.mpg.as_mut() {
                        // 8.2.3.2.2: the Management Port Gateway starts its initialization when FDI goes from Reset to Active
                        m.start();
                    }
                }
            }
            Lsm::Active => {}
        }
    }

    /// The Adapter after an L2 exit: the Link went through RESET, so parameter exchange, FDI bring-up and retry state start again (sequence numbers from 1); counters, the plan and
    /// the traffic target are kept.
    fn reinit(&mut self) {
        let keep = (self.adv, self.total, std::mem::take(&mut self.cnt), std::mem::take(&mut self.pm_plan), self.pm_stage, self.pm_phase, self.pm_req, self.pm_t0, self.batch, self.pm_rounds);
        let (tk, fdi_ov) = (self.tk, self.fdi_ov);
        let (flt2, stub_gap, fmt_adv, flt_shp, shp_x, flt_stack) = (self.flt2, self.stub_gap, self.adv, self.flt_shp, (self.shp_exits, self.shp_timeouts), self.flt_stack);
        let (cxl, cxl_adv, flt_cxl) = (self.cxl, self.cxl_adv, self.flt_cxl);
        let (mg_cfg, sb_cfg, flt_mpg, flt_mpg_sb, mpg_sb, sb_started, mgx) = (self.mg_cfg, self.sb_cfg, self.flt_mpg, self.flt_mpg_sb, self.mpg_sb.take(), self.sb_started, (self.mg_flits_tx, self.mg_flits_rx, self.mg_rx_bad));
        let reg_results = std::mem::take(&mut self.reg_results);
        let sticky = (self.regs.read(1, 0x10), self.regs.read(1, 0x1c));
        let timeout_enc = self.regs.read(1, 0x2c) & 0xf;
        let (ld_plan, ld_was_down, ld_done) = (self.ld_plan, self.ld_phase >= 2 || self.uie_taken, self.ld_done);
        // "Any RDI transition to LINKERROR when this field is either 01b or 10b does not reset any registers" (9.5.4.4.1): the registers are kept when the Compliance Mode FIELD (the
        // value last written) is 01b or 10b, and a Force Link Reset with the field 00b "reinitializes to normal mode"; the Adapter does not repeat the parameter exchange when the
        // mode it entered at its last Retrain is a compliance mode and the field still names one
        let field = self.regs.read(2, CI_ACM) & 3;
        let keep_regs = field == 1 || field == 2;
        let script = self.comp.take();
        let comp = if keep_regs { Some((self.acm, std::mem::take(&mut self.regs), self.acm_fin.unwrap_or(self.fin), std::mem::take(&mut self.lsi), self.flt_comp, self.flt_comp_done, self.acm_flr)) } else { None };
        *self = Adapter::with_format(keep.1, fmt_of(fmt_adv));
        self.adv = keep.0;
        self.cnt = keep.2;
        self.pm_plan = keep.3;
        self.pm_stage = keep.4;
        self.pm_phase = keep.5;
        self.pm_req = keep.6;
        self.pm_t0 = keep.7;
        self.batch = keep.8;
        self.pm_rounds = keep.9;
        self.flt2 = flt2;
        self.flt_shp = flt_shp;
        self.flt_stack = flt_stack;
        (self.cxl, self.cxl_adv, self.flt_cxl) = (cxl, cxl_adv, flt_cxl);
        (self.mg_cfg, self.sb_cfg, self.flt_mpg, self.flt_mpg_sb, self.mpg_sb, self.sb_started) = (mg_cfg, sb_cfg, flt_mpg, flt_mpg_sb, mpg_sb, sb_started);
        (self.mg_flits_tx, self.mg_flits_rx, self.mg_rx_bad) = mgx;
        (self.shp_exits, self.shp_timeouts) = shp_x;
        self.stub_gap = stub_gap;
        self.reg_results = reg_results;
        // the error status bits are sticky (RW1CS): a Link coming back from a LinkError still shows what happened
        self.regs.hw_write(1, 0x10, u32::MAX, sticky.0);
        self.regs.hw_write(1, 0x1c, u32::MAX, sticky.1);
        self.regs.hw_ro(1, 0x2c, 0xf, timeout_enc);
        self.tk = tk;
        self.fdi_ov = fdi_ov;
        self.fdi_ov = None;
        self.comp = script;
        self.ld_plan = ld_plan;
        self.ld_done = ld_done || ld_was_down;
        if ld_was_down {
            // the Link came back from LinkReset / Disabled: another batch runs over it
            self.total += self.batch;
            if ld_plan >= LD_SB_CP {
                // after a UIE the partner's Uncorrectable Error Status (Internal Error) and Link Status are read again: the checker judges them (UC-RG5)
                self.reg_q.push_back(RegOp { write: false, cfg: false, addr: 0x10, data: 0 });
                self.reg_q.push_back(RegOp { write: false, cfg: true, addr: 0x14, data: 0 });
                self.extra_reads = true;
            }
        }
        if let Some((acm, regs, fin, lsi, flt, done, flr)) = comp {
            (self.acm, self.regs, self.acm_fin, self.lsi, self.flt_comp, self.flt_comp_done, self.acm_flr) = (acm, regs, (acm != 0).then_some(fin), lsi, flt, done, flr);
            if acm != 0 {
                self.fdi_ov = Some(ifc::RESET);
            }
        }
    }

    /// Power management (UCIe 4.0 10.1.7): when the batch is through and the Link has been quiet, request the next PM state; hold; ask for Active; the next batch starts when the Link
    /// is Active again.
    fn pm(&mut self, phy: &mut Phy) {
        // the partner's Adapter LSM request for a state this die does not want now is answered with PMNAK ("Other Protocols are permitted to disable PM flows by always sending a
        // PMNAK", 3.6; here: when the plan has no such state next or the Adapter is already past the negotiation)
        if let Some(k) = self.pm_ad_peer
            && (self.pm_plan.get(self.pm_stage).copied() != Some(k) || !matches!(self.pm_phase, 0 | 5 | 6))
        {
            Self::send_msg(phy, "LinkMgmt.Adapter0.Rsp.PMNAK", 0, None);
            self.pm_ad_peer = None;
        }
        if self.pm_stage >= self.pm_plan.len() && self.pm_phase == 0 {
            return;
        }
        let kind = self.pm_plan.get(self.pm_stage).copied().unwrap_or(0);
        let fdi_pm = if kind == RDI_L1 { ifc::L1 } else { ifc::L2 };
        let (req_name, rsp_name) = if kind == RDI_L1 { ("LinkMgmt.Adapter0.Req.L1", "LinkMgmt.Adapter0.Rsp.L1") } else { ("LinkMgmt.Adapter0.Req.L2", "LinkMgmt.Adapter0.Rsp.L2") };
        match self.pm_phase {
            0 => {
                let idle = self.reg_done() && self.txq.is_empty() && !self.s_live && self.tx.window.is_empty() && !self.ack_pending && self.nak_pending.is_none() && self.tx.replay.is_none() && self.rx_since_ack == 0;
                self.quiet = if self.batch_done() && idle && phy.rdi_sts == RDI_ACTIVE { self.quiet + 1 } else { 0 };
                if self.quiet >= PM_QUIET_TICKS {
                    if self.flt_pm_no_ad {
                        // the defect: the RDI request without the Adapter LSM handshake
                        self.pm_req = Some(kind);
                        self.fdi_ov = Some(fdi_pm);
                        self.pm_phase = 1;
                    } else if self.flt_fdi_no_stall {
                        // the defect: the FDI status follows without the stall handshake
                        self.fdi_stall_ack = false;
                        self.pm_phase = 6;
                        Self::send_msg(phy, req_name, 0, None);
                        self.pm_ad_rsp = None;
                    } else {
                        // the Protocol Layer requests PM: the Adapter stalls it at a flit boundary (FDI pl_stallreq / lp_stallack, 10.3.2), then negotiates with the partner's Adapter
                        self.fdi_stall_req = true;
                        self.pm_phase = 5;
                    }
                }
            }
            5 => {
                // lp_stallack is up for a clock before pl_stallreq falls (the handshake is four-phase)
                let seen = std::mem::replace(&mut self.fdi_ack_seen, self.fdi_stall_ack);
                if self.fdi_stall_ack && seen {
                    self.fdi_stall_req = false;
                    if self.pm_ad_peer == Some(kind) {
                        Self::send_msg(phy, rsp_name, 0, None);
                        self.pm_ad_peer = None;
                        self.pm_ad_in = true;
                    } else {
                        Self::send_msg(phy, req_name, 0, None);
                        self.pm_ad_rsp = None;
                    }
                    self.pm_phase = 6;
                }
            }
            6 => {
                if self.pm_ad_peer == Some(kind) {
                    // crossed requests: both are answered
                    Self::send_msg(phy, rsp_name, 0, None);
                    self.pm_ad_peer = None;
                    self.pm_ad_in = true;
                }
                match self.pm_ad_rsp.take() {
                    Some(true) => self.pm_ad_in = true,
                    Some(false) => {
                        // {Rsp.PMNAK}: the Adapter stays Active and asks again later
                        self.pm_phase = 4;
                        self.pm_t0 = self.tk;
                    }
                    None => {}
                }
                if self.pm_ad_in {
                    self.pm_ad_in = false;
                    self.pm_req = Some(kind);
                    self.fdi_ov = Some(fdi_pm);
                    self.pm_phase = 1;
                }
            }
            1 => {
                if phy.rdi_sts == kind {
                    self.pm_phase = 2;
                    self.pm_t0 = self.tk;
                } else if phy.rdi_sts == RDI_PMNAK {
                    // Active.PMNAK: the Adapter requests Active and may ask again later
                    self.pm_req = None;
                    self.fdi_ov = None;
                    self.pm_phase = 4;
                    self.pm_t0 = self.tk;
                }
            }
            2 => {
                if self.tk - self.pm_t0 >= PM_HOLD_TICKS {
                    self.pm_req = None;
                    self.fdi_ov = Some(if kind == RDI_L1 { ifc::RETRAIN } else { ifc::RESET });
                    self.pm_phase = 3;
                }
            }
            3 => {
                if phy.rdi_sts == RDI_ACTIVE && phy.is_active() && (kind == RDI_L1 || self.lsm == Lsm::Active) {
                    if kind == RDI_L1 {
                        // 3.6 (PM exit step 3): "the Adapter LSM PM exit is triggered from both sides (coordinated via sideband messages between Adapters)": {Req.Active} / {Rsp.Active}
                        // once the RDI is Active again; after an L2 exit the whole parameter exchange and FDI bring-up ran again at RESET
                        Self::send_msg(phy, "LinkMgmt.Adapter0.Req.Active", 0, None);
                        self.pm_exit_rsp_rx = false;
                        self.pm_exit_rsp_sent = false;
                        self.pm_phase = 7;
                        // 3.3.2.1: partial 68B flits are discarded at the Retrain of an L1 exit, once, as the Link comes up
                        self.rx2.clear();
                    } else {
                        self.pm_finish();
                    }
                }
            }
            7 => {
                if self.pm_exit_peer && !self.pm_exit_rsp_sent {
                    Self::send_msg(phy, "LinkMgmt.Adapter0.Rsp.Active", 0, None);
                    self.pm_exit_rsp_sent = true;
                    self.pm_exit_peer = false;
                }
                if self.pm_exit_rsp_sent && self.pm_exit_rsp_rx {
                    self.pm_finish();
                }
            }
            _ => {
                if phy.rdi_sts == RDI_ACTIVE && self.tk - self.pm_t0 > 2 * PM_QUIET_TICKS {
                    self.pm_phase = 0;
                }
            }
        }
    }

    /// The PM round is through: the FDI is Active again, the next batch starts.
    fn pm_finish(&mut self) {
        self.fdi_ov = None;
        self.pm_stage += 1;
        self.pm_rounds += 1;
        self.total += self.batch;
        self.pm_phase = 0;
        self.quiet = 0;
    }

    /// Ask the Link to go through LinkReset (`kind` = `RDI_LINKRESET`) or Disabled (`RDI_DISABLED`) once the batch is through: the Protocol Layer stub of this die requests the state
    /// on the FDI, the Adapter LSMs negotiate it with {LinkMgmt.Adapter0.Req / Rsp.*}, the RDI follows, the Link goes down; after a hold the stub asks for Active again and a second
    /// batch runs over the retrained Link.
    pub fn with_link_down(mut self, kind: u8) -> Adapter {
        self.ld_plan = kind;
        self
    }

    /// The Adapter LSM LinkReset / Disabled negotiation (see `ld_plan`), once per tick.
    fn ld_step(&mut self, phy: &mut Phy) {
        let fdi = |k: u8| if k == RDI_LINKRESET { ifc::LINKRESET } else { ifc::DISABLED };
        let name = |k: u8, rsp: bool| match (k == RDI_LINKRESET, rsp) {
            (true, false) => "LinkMgmt.Adapter0.Req.LinkReset",
            (true, true) => "LinkMgmt.Adapter0.Rsp.LinkReset",
            (false, false) => "LinkMgmt.Adapter0.Req.Disable",
            (false, true) => "LinkMgmt.Adapter0.Rsp.Disable",
        };
        match self.ld_phase {
            0 => {
                if let Some(k) = self.ld_peer
                    && self.lsm == Lsm::Active
                    && phy.rdi_sts == RDI_ACTIVE
                {
                    // the partner's request: answer it and take the FDI to the state ("must be once the corresponding response has been sent / received", 10.3.3.6)
                    if self.flt_ld_wrong {
                        Self::send_msg(phy, name(if k == RDI_LINKRESET { RDI_DISABLED } else { RDI_LINKRESET }, true), 0, None);
                        self.ld_peer = None;
                        self.flt_ld_wrong = false;
                        return;
                    }
                    Self::send_msg(phy, name(k, true), 0, None);
                    self.ld_peer = None;
                    self.ld_kind = k;
                    self.fdi_ov = Some(fdi(k));
                    self.ld_phase = 2;
                    self.ld_t0 = self.tk;
                    return;
                }
                if self.ld_plan == 0 || self.ld_done || self.acm != 0 {
                    return;
                }
                let idle = self.reg_done() && self.txq.is_empty() && !self.s_live && self.tx.window.is_empty() && !self.ack_pending && self.nak_pending.is_none() && self.tx.replay.is_none() && self.rx_since_ack == 0;
                self.ld_quiet = if self.batch_done() && idle && phy.rdi_sts == RDI_ACTIVE && self.pm_phase == 0 && self.pm_stage >= self.pm_plan.len() { self.ld_quiet + 1 } else { 0 };
                if self.ld_quiet >= PM_QUIET_TICKS && self.ld_plan == LD_NR_CRC && self.nr {
                    // the Link takes a bit error in a flit (a NOP flit with a wrong CRC): the partner has no Retry and must map it to a UIE and take the Link to TRAINERROR (UC-AD18)
                    if self.fmt == 2 {
                        let mut f = fmt2::build2(&[], Hdr2 { pid: 0, stack: false, pds: false, an: 0, seq: 0 });
                        f[66] ^= 1;
                        self.txq.extend(f);
                        self.s_off = (self.s_off + F2_FLIT) % 256;
                        self.s_live = true;
                    } else {
                        let lay = self.lay.unwrap_or_else(|| flit256::layout(3, Class::Stream).expect("Format 3"));
                        let mut f = lay.put_payload(&[]);
                        lay.set_header(&mut f, 0, 0);
                        lay.seal(&mut f);
                        f[lay.c0_at] ^= 1;
                        self.txq.extend(f);
                    }
                    self.flit_err_pending = true;
                    self.ld_phase = 5;
                    self.ld_t0 = self.tk;
                } else if self.ld_quiet >= PM_QUIET_TICKS && self.ld_plan >= LD_SB_CP && self.ld_plan != LD_NR_CRC {
                    // the Link takes a bit error in a sideband packet: the partner's Receiver must map the parity error to a UIE and take the Link to TRAINERROR (UC-SB16)
                    let h = sb::reg_req_hdr(sb::OP_CFG_WR32, sb::SRC_ADAPTER, 30, 0xf, 0, Some(0x1234));
                    let (h, d) = if self.ld_plan == LD_SB_CP { (h ^ (1 << 62), Some(0x1234)) } else { (h ^ (1 << 63), Some(0x1234)) };
                    phy.push_sideband(h, d);
                    self.line_err_pending = true;
                    self.ld_phase = 5;
                    self.ld_t0 = self.tk;
                } else if self.ld_quiet >= PM_QUIET_TICKS {
                    self.ld_kind = self.ld_plan;
                    Self::send_msg(phy, name(self.ld_kind, false), 0, None);
                    self.ld_rsp_rx = false;
                    self.ld_phase = 1;
                    self.ld_t0 = self.tk;
                }
            }
            1 => {
                if self.ld_rsp_rx {
                    self.ld_rsp_rx = false;
                    self.fdi_ov = Some(fdi(self.ld_kind));
                    self.ld_phase = 2;
                    self.ld_t0 = self.tk;
                } else if self.tk - self.ld_t0 >= 8 * phy.cfg.ms {
                    // no response within 8 ms: LinkError
                    self.ld_phase = 0;
                    self.ld_done = true;
                    phy.force_link_error();
                }
            }
            2 if phy.rdi_sts == self.ld_kind => {
                self.ld_phase = 3;
                self.ld_t0 = self.tk;
            }
            _ => {}
        }
    }

    /// Queue a register access of the partner's register file (it is issued once the Adapter is Active).
    pub fn reg_access(&mut self, op: RegOp) {
        self.reg_q.push_back(op);
    }

    /// The value a read returns: the register file, with the defects of `flt_reg`.
    fn reg_value(&self, blk: u8, off: u32) -> u32 {
        if self.flt_reg == Some(RegFlt::RsvdNonzero) && regs::dword(blk, off).is_none() {
            return 0xdead_beef;
        }
        self.reg_ov.get(&(blk, off)).copied().unwrap_or_else(|| self.regs.read(blk, off))
    }

    fn reg_serve(&mut self, phy: &mut Phy, h: u64, d: Option<u64>) {
        let op = sb::opcode(h);
        let (tag, be, addr) = (sb::tag(h), sb::be(h), sb::addr(h));
        let write = matches!(op, sb::OP_MEM_WR32 | sb::OP_CFG_WR32);
        let read = matches!(op, sb::OP_MEM_RD32 | sb::OP_CFG_RD32);
        let cfg = matches!(op, sb::OP_CFG_RD32 | sb::OP_CFG_WR32);
        let (blk, off) = reg_target(cfg, addr).unwrap_or((9, 0));
        let ok = (read || write) && blk != 9 && off % 4 == 0 && regs::in_block(blk, off);
        if self.flt_no_cpl {
            return;
        }
        let mut data = None;
        let ch = if !ok {
            // Unsupported Request: a completion with 64-bit data that carries the request header
            data = Some(h);
            sb::cpl_hdr(sb::OP_CPL64, tag, be, sb::ST_UR, Some(h))
        } else if read {
            let v = self.reg_value(blk, off);
            if self.flt_cpl_nodata {
                sb::cpl_hdr(sb::OP_CPL, tag, be, sb::ST_SC, None)
            } else {
                data = Some(u64::from(v));
                sb::cpl_hdr(sb::OP_CPL32, tag, be, sb::ST_SC, Some(u64::from(v)))
            }
        } else {
            let v = d.unwrap_or(0) as u32;
            let mask = (0..4).filter(|b| be >> b & 1 != 0).fold(0u32, |m, b| m | 0xff << (8 * b));
            let dw = regs::dword(blk, off).unwrap_or_default();
            let ctl_before = self.regs.read(0, MBX_CONTROL) & 1;
            if self.flt_reg != Some(RegFlt::RwNotStored) {
                self.regs.write(blk, off, v, be);
            }
            // the Sideband Mailbox: a write of 1 to the Write/Read trigger (from 0) makes the mailbox generate the access of its Index and Data registers on the sideband (9.5.1.15)
            if blk == 0 && off == MBX_CONTROL && ctl_before == 0 && self.regs.read(0, MBX_CONTROL) & 1 != 0 {
                self.mbx_go = true;
            }
            match self.flt_reg {
                Some(RegFlt::RoWritable) if dw.def != 0 => {
                    // the read-only and reserved bits take the written value, the rest is as after a correct write
                    let after = self.regs.read(blk, off);
                    let ro = mask & !(dw.rw | dw.w1c);
                    self.reg_ov.insert((blk, off), (after & !ro) | (v & ro));
                }
                Some(RegFlt::W1cSets) if dw.w1c != 0 => {
                    let after = self.regs.read(blk, off);
                    self.reg_ov.insert((blk, off), after | (v & mask & dw.w1c));
                }
                _ => {}
            }
            sb::cpl_hdr(sb::OP_CPL, tag, be, sb::ST_SC, None)
        };
        phy.push_sideband(ch, data);
    }

    fn reg_cpl(&mut self, h: u64, d: Option<u64>) {
        let tag = sb::tag(h);
        if self.mbx_tag == Some(tag) {
            self.mbx_complete(sb::status(h), d);
            return;
        }
        if let Some(i) = self.reg_out.iter().position(|(t, _)| *t == tag) {
            let (_, op) = self.reg_out.remove(i);
            self.reg_results.push((op, sb::status(h), d.map(|x| x as u32)));
        }
    }

    fn reg_issue(&mut self, phy: &mut Phy) {
        if self.reg_out.len() >= 4 {
            return;
        }
        let Some(op) = self.reg_q.pop_front() else { return };
        let tag = if self.flt_tag_reuse { 3 } else { self.next_tag };
        // the harness' tags are 1 .. 23 (defined here: the Sideband Mailbox uses 24 .. 31, so that the checker tells its accesses from the harness')
        self.next_tag = if self.next_tag >= 23 { 1 } else { self.next_tag + 1 };
        let code = match (op.cfg, op.write) {
            (true, true) => sb::OP_CFG_WR32,
            (true, false) => sb::OP_CFG_RD32,
            (false, true) => sb::OP_MEM_WR32,
            (false, false) => sb::OP_MEM_RD32,
        };
        let data = op.write.then_some(u64::from(op.data));
        let h = sb::reg_req_hdr(code, sb::SRC_ADAPTER, tag, 0xf, op.addr, data);
        phy.push_sideband(h, data);
        self.reg_out.push((tag, op));
    }

    /// The Sideband Mailbox sends its access: opcode and Byte Enables from Index Low, Addr[18:0] from Index Low and Addr[23:19] from Index High, the write data from the Data registers.
    fn mbx_issue(&mut self, phy: &mut Phy) {
        let (il, ih) = (self.regs.read(0, MBX_INDEX_LOW), self.regs.read(0, MBX_INDEX_HIGH));
        let (dl, dh) = (self.regs.read(0, MBX_DATA_LOW), self.regs.read(0, MBX_DATA_HIGH));
        let op = (il & 0x1f) as u8;
        let be = ((il >> 5) & 0xff) as u8;
        let mut addr = (il >> 13) | (ih & 0x1f) << 19;
        if self.flt_mbx == Some(MbxFlt::WrongAddr) {
            addr ^= 4;
        }
        let known = matches!(op, sb::OP_MEM_RD32 | sb::OP_MEM_WR32 | sb::OP_CFG_RD32 | sb::OP_CFG_WR32 | sb::OP_MEM_RD64 | sb::OP_MEM_WR64 | sb::OP_CFG_RD64 | sb::OP_CFG_WR64);
        if !known {
            // a reserved opcode is not sent: the access completes with Unsupported Request (defined here)
            self.mbx_tag = Some(24);
            self.mbx_complete(sb::ST_UR, None);
            return;
        }
        let tag = 24 + self.mbx_seq % 8;
        self.mbx_seq = self.mbx_seq.wrapping_add(1);
        let wide = sb::is_64(op);
        let data = matches!(op, sb::OP_MEM_WR32 | sb::OP_CFG_WR32 | sb::OP_MEM_WR64 | sb::OP_CFG_WR64).then(|| if wide { u64::from(dl) | u64::from(dh) << 32 } else { u64::from(dl) });
        phy.push_sideband(sb::reg_req_hdr(op, sb::SRC_ADAPTER, tag, be, addr, data), data);
        self.mbx_tag = Some(tag);
    }

    /// The completion of the mailbox access: read data into the Data registers, the Write/Read status (00b CA, 01b UR, 11b success) and the trigger bit cleared.
    fn mbx_complete(&mut self, status: u8, d: Option<u64>) {
        let code = match status {
            sb::ST_SC => 3,
            sb::ST_UR => 1,
            _ => 0,
        };
        if let Some(v) = d.filter(|_| status == sb::ST_SC) {
            self.regs.hw_write(0, MBX_DATA_LOW, u32::MAX, v as u32);
            self.regs.hw_write(0, MBX_DATA_HIGH, u32::MAX, (v >> 32) as u32);
        }
        self.regs.hw_write(0, MBX_STATUS, 3, code);
        if self.flt_mbx != Some(MbxFlt::NeverClears) {
            self.regs.hw_write(0, MBX_CONTROL, 1, 0);
        }
        self.mbx_go = false;
        self.mbx_tag = None;
    }

    /// The harness exercises the partner's Sideband Mailbox: five transactions (a read of the partner's D2D/PHY Register Block header, a write and a read back of a register of that block,
    /// a read outside the block, a 64-bit read) each as Index Low / High and Data writes, the trigger, polling of the Control register until the trigger bit clears, a read of the Data Low and
    /// Status registers and a write-1-to-clear of the Status.
    pub fn with_mbx_script(mut self) -> Adapter {
        self.mbx_script = true;
        self
    }

    /// Whether the harness script of the Sideband Mailbox is on.
    pub fn mbx_script_on(&self) -> bool {
        self.mbx_script
    }

    /// (opcode, memory address, write data, expected status, expected Data Low) of the mailbox transaction `k` of the harness script; the partner's registers are the model of `RegFile`.
    fn mbx_txn(&mut self, k: usize) -> Option<(u8, u32, u32, u32, Option<u32>)> {
        let mut f = RegFile::new();
        f.write(1, 0x10, 0xffff_ffff, 0xf);
        match k {
            0 => Some((sb::OP_MEM_RD32, 0x0, 0, 3, Some(f.read(1, 0x0)))),
            1 => Some((sb::OP_MEM_WR32, 0x10, 0xffff_ffff, 3, None)),
            2 => Some((sb::OP_MEM_RD32, 0x10, 0, 3, Some(f.read(1, 0x10)))),
            3 => Some((sb::OP_MEM_RD32, 0x3000, 0, 1, None)),
            4 => Some((sb::OP_MEM_RD64, 0x0, 0, 1, None)),
            _ => None,
        }
    }

    fn mbx_script_step(&mut self) {
        if !self.mbx_script || !self.reg_done() || self.mbx_t >= 5 {
            return;
        }
        let Some((op, addr, wdata, st_exp, d_exp)) = self.mbx_txn(self.mbx_t) else { return };
        let w = |off: u32, data: u32| RegOp { write: true, cfg: true, addr: off, data };
        let r = |off: u32| RegOp { write: false, cfg: true, addr: off, data: 0 };
        let last = self.reg_results.last().copied();
        match self.mbx_stage {
            0 => {
                self.reg_q.push_back(w(MBX_INDEX_LOW, u32::from(op) | 0xf << 5 | addr << 13));
                self.reg_q.push_back(w(MBX_INDEX_HIGH, 0));
                self.reg_q.push_back(w(MBX_DATA_LOW, wdata));
                self.reg_q.push_back(w(MBX_CONTROL, 1));
                self.reg_q.push_back(r(MBX_CONTROL));
                self.mbx_stage = 1;
                self.mbx_polls = 0;
            }
            1 => {
                // polling: the trigger bit is cleared when the access is complete
                if let Some((_, _, Some(v))) = last
                    && v & 1 != 0
                    && self.mbx_polls < 400
                {
                    self.mbx_polls += 1;
                    self.reg_q.push_back(r(MBX_CONTROL));
                } else {
                    self.reg_q.push_back(r(MBX_DATA_LOW));
                    self.reg_q.push_back(r(MBX_STATUS));
                    self.mbx_stage = 2;
                }
            }
            _ => {
                let n = self.reg_results.len();
                let (dl, stv) = (self.reg_results[n - 2].2.unwrap_or(0xdead), self.reg_results[n - 1].2.unwrap_or(0xdead));
                let ok = stv & 3 == st_exp && d_exp.is_none_or(|e| e == dl);
                if ok {
                    self.mbx_ok += 1;
                } else {
                    self.mbx_bad += 1;
                }
                self.reg_q.push_back(w(MBX_STATUS, 3));
                self.mbx_stage = 0;
                self.mbx_t += 1;
            }
        }
    }

    /// Register accesses issued and completed.
    pub fn reg_done(&self) -> bool {
        self.reg_q.is_empty() && self.reg_out.is_empty()
    }

    fn ctl_flit(&self, an: u8, s: u8) -> (Vec<u8>, Hdr) {
        let (an, s) = if self.nr { (AN_EXPLICIT, 0) } else { (an, s) };
        (Vec::new(), Hdr { pid: PID_NOP, stack: false, dlp_kind: false, ftype: FT_PAYLOAD, an, seq: s })
    }

    /// Payload bytes of a flit of the resolved format (236 for Format 3, 64 for Format 2).
    fn plen(&self, pid: u8) -> usize {
        match (self.fmt, self.lay_for(pid)) {
            (2, _) => F2_PAYLOAD,
            (_, Some(l)) => l.payload_len(),
            _ => PAYLOAD,
        }
    }

    fn pay_hdr(&self, s: u8, pid: u8) -> Hdr {
        if pid == KIND_TEST {
            // a Test flit: flit type 01b in bits [7:6] of byte 1 (Table 3-5, 11.2)
            return Hdr { pid: 1, stack: false, dlp_kind: false, ftype: FT_TEST, an: AN_EXPLICIT, seq: s };
        }
        if pid == KIND_MGMT {
            // a Management flit: protocol identifier 01b, flit type 10b (Table 3-5)
            return Hdr { pid: 1, stack: false, dlp_kind: false, ftype: FT_MGMT, an: AN_EXPLICIT, seq: s };
        }
        Hdr { pid, stack: false, dlp_kind: false, ftype: FT_PAYLOAD, an: AN_EXPLICIT, seq: s }
    }

    /// A Management flit when the gateway has messages: the QWORD slots of the Management layout filled with MPMs and NOPs, the Credit Return DWORD with the credits of the next
    /// Credit message (not in the flit of the Capabilities message). Management flits alternate with other flits and go through the Tx Retry buffer like payload flits.
    fn mgmt_pick(&mut self) -> Option<Pick> {
        let lay = flit256::layout(self.fmt, Class::Mgmt)?;
        let m = self.mpg.as_mut()?;
        if self.mg_last || !m.has_out() || self.tx.window.len() >= RETRY_WINDOW {
            return None;
        }
        let cap = lay.payload_len() / 8;
        let mut qws: Vec<u64> = Vec::new();
        let (mut crd, mut has_cap) = (0u32, false);
        let rsv = self.flt_mpg == Some(MpgFlt::Reserved) && self.mg_flits_tx >= 4;
        let mut rsv_done = false;
        while let Some(front) = m.peek() {
            match front {
                Mpm::Credit { rxq, a, b } => {
                    if crd != 0 || has_cap {
                        break;
                    }
                    crd = mpg::crd_encode(*rxq, *a, *b);
                    m.take();
                }
                other => {
                    let mut w = mpg::mb_encode(other);
                    if qws.len() + w.len() > cap {
                        break;
                    }
                    if rsv && !rsv_done && matches!(other, Mpm::Mtp { .. }) {
                        // the defect: a reserved bit of the MPM header is set
                        w[0] |= 1 << 5;
                        rsv_done = true;
                    }
                    has_cap |= matches!(other, Mpm::Cap { .. });
                    qws.extend(w);
                    m.take();
                }
            }
        }
        if rsv_done {
            self.flt_mpg = None;
        }
        if qws.is_empty() && crd == 0 {
            return None;
        }
        let mut p: Vec<u8> = qws.iter().flat_map(|q| q.to_le_bytes()).collect();
        p.resize(lay.payload_len(), 0);
        p.extend_from_slice(&crd.to_le_bytes());
        let s = self.tx.next;
        self.tx.next = next_seq(s);
        if !self.nr {
            self.tx.window.push_back((s, p.clone(), 0, KIND_MGMT));
        }
        self.mg_flits_tx += 1;
        Some(Pick::Flit(p, self.pay_hdr(s, KIND_MGMT)))
    }

    /// The next flit of a running replay (or the PDS a replay in a 68B stream needs first); `None` when no replay is running or it has ended.
    fn replay_flit(&mut self) -> Option<Pick> {
        let mut i = self.tx.replay?;
        if self.replay_first {
            self.replay_first = false;
            // 3.3.2.1: "A PDS must be inserted when Retry is triggered ... before the Transmitter begins replaying the Flits"
            if self.fmt == 2 && self.s_live && self.flt2 != Some(F2Flt::NoPdsReplay) {
                return Some(Pick::NeedPds);
            }
        }
        if self.flt_replay_skip && i == 0 {
            i = 1;
            self.flt_replay_skip = false;
        }
        if let Some((s, p, st, pid)) = self.tx.window.get(i).cloned() {
            if self.mux_blocks(st) {
                // 3.1: "When Flits are transmitted from the Retry Buffer, it is required to insert NOP Flits as needed to avoid sending consecutive Flits from the same Protocol stack"
                return Some(self.mux_nop());
            }
            self.tx.replay = Some(i + 1);
            self.cnt.replays += 1;
            let mut h = self.pay_hdr(s, pid);
            h.stack = st == 1;
            return Some(Pick::Flit(p, h));
        }
        self.tx.replay = None;
        None
    }

    /// The stack multiplexer must not send a flit of `stack` right after a flit of `stack` (3.1).
    fn mux_blocks(&self, stack: u8) -> bool {
        self.mux && self.last_stack == Some(stack) && !(self.flt_stack == Some(StackFlt::NoNop) && !self.flt_stack_done && self.cnt.flits_tx >= 60)
    }

    /// A NOP flit the stack multiplexer inserts (it bypasses the Tx Retry buffer): an Ack flit with the last good sequence number (0: no Ack).
    fn mux_nop(&mut self) -> Pick {
        self.cnt.nop_ins += 1;
        let (p, h) = self.ctl_flit(AN_ACK, self.rx_last_good);
        Pick::Flit(p, h)
    }

    /// A new payload flit from a Protocol Layer stub, when the retry window and the stub allow one. With two stacks the arbitration is round robin per flit (3.1: "round robin
    /// arbitration between the Protocol Layers"); a stack that would follow itself is replaced by the other one, or by a NOP flit when the other has nothing to send.
    fn new_payload(&mut self) -> Option<Pick> {
        if self.cnt.payload_tx >= self.tot() || self.tx.window.len() >= RETRY_WINDOW || !self.stub_ready() {
            return None;
        }
        let want = |a: &Adapter, st: u8| a.stack_want(st);
        // the defect NoNop picks the stack of the flit sent last once
        let order = match (self.mux, self.last_stack) {
            (true, Some(l)) if self.flt_stack == Some(StackFlt::NoNop) && !self.flt_stack_done && self.cnt.flits_tx >= 60 => [l, 1 - l],
            (true, _) => [self.rr, 1 - self.rr],
            _ => [0, 0],
        };
        let stack = order.into_iter().find(|&st| want(self, st) && !self.mux_blocks(st));
        let Some(stack) = stack else {
            // nothing but a stack that just sent: insert a NOP flit so that the Link does not carry consecutive flits of one stack
            return if order.into_iter().any(|st| want(self, st)) { Some(self.mux_nop()) } else { None };
        };
        let mut s = self.tx.next;
        if self.flt_skip_seq_at == Some(self.cnt.payload_tx) {
            s = next_seq(s);
            self.tx.next = s;
        }
        self.tx.next = next_seq(s);
        if self.mux && self.last_stack == Some(stack) {
            self.flt_stack_done = true;
        }
        // the kind of flit: round robin over the enabled kinds that still have flits (a CXL stack: CXL.io, CXL.cachemem, ARB/MUX)
        let on = self.kinds_on();
        let st = usize::from(stack);
        let kind = (0..3).map(|i| (self.kr[st] + i) % 3).find(|&k| on[k] && self.cnt.kind_tx[st][k] < self.total).unwrap_or(0);
        self.kr[st] = (kind + 1) % 3;
        self.cnt.kind_tx[st][kind] += 1;
        let pid = if self.cxl.is_some() { kind as u8 + 1 } else { pid_of(self.fin) };
        let base = stub_base(stack, s) ^ kind_mask(pid);
        let p: Vec<u8> = (0..self.plen(pid)).map(|j| stub_byte(base, j)).collect();
        if !self.nr {
            self.tx.window.push_back((s, p.clone(), stack, pid));
        }
        self.cnt.payload_tx += 1;
        self.cnt.stack_tx[usize::from(stack)] += 1;
        self.rr = 1 - stack;
        let mut h = self.pay_hdr(s, pid);
        h.stack = stack == 1;
        if self.flt_stack == Some(StackFlt::Misroute) && !self.flt_stack_done {
            // the first payload flit: Stack Identifier 1, payload of Stack 0
            self.flt_stack_done = true;
            h.stack = true;
        }
        Some(Pick::Flit(p, h))
    }

    fn ci_regs(&self) -> (u64, u64) {
        let r = |off: u32| u64::from(self.regs.read(2, off)) | u64::from(self.regs.read(2, off + 4)) << 32;
        (r(CI_FLIT_TX), r(CI_RETRY))
    }

    /// Edges of the injection enables (status fields cleared on 0b -> 1b, "stopped early" on 1b -> 0b) and the retry threshold (9.5.4.4.3, 9.5.4.4.6).
    fn comp_poll(&mut self) {
        let (fti, ri) = self.ci_regs();
        let en = fti & 1 != 0;
        if en && !self.ci.fti_en {
            self.ci.fti_sent = 0;
            self.ci.fti_done = false;
            self.regs.hw_ro(2, CI_TEST_STATUS, 0x6, 0);
        } else if !en && self.ci.fti_en {
            let st = self.regs.read(2, CI_TEST_STATUS) >> 1 & 3;
            if st == 1 {
                self.regs.hw_ro(2, CI_TEST_STATUS, 0x6, 3 << 1);
            }
        }
        self.ci.fti_en = en;
        let ren = ri & 1 != 0;
        if ren && !self.ci.ri_en {
            self.ci.ri_since = 0;
            self.ci.ri_next = 0;
            self.ci.ri_errs = 0;
            self.regs.hw_ro(2, CI_TEST_STATUS, 0xe00, 0);
        }
        self.ci.ri_en = ren;
        let thr = ri >> 32 & 0xf;
        if ren && thr != 0 && self.ci.retry_events > thr && self.regs.read(2, CI_TEST_STATUS) & 0x800 == 0 {
            // 9.5.4.4.6: more independent retry events than the threshold are logged and trigger Retrain on the RDI
            self.regs.hw_ro(2, CI_TEST_STATUS, 0x800, 0x800);
            self.ci.retrain_req = true;
            self.ci.thr_hit += 1;
        }
    }

    /// Adapter Compliance Control (9.5.4.4.1) and Link State Injection (9.5.4.4.4, 9.5.4.4.5), once per tick. "Any write to this register takes effect after the next entry of RDI
    /// state status to Retrain": the mode is the register value at that entry (11b is reserved and means normal here). In a compliance mode the Adapter keeps FDI in Reset (the status
    /// goes Active -> LinkReset -> Reset), sends no parameter exchange, no Sequence Number Handshake Phase and no new protocol flits, "only performs actions based on the triggers
    /// and setup according to the registers" of 9.5.4.4.2 .. 9.5.4.4.6 (mode 10b; mode 01b, PHY only Link Training, has no such actions: no injection either). The retry window of flits
    /// already sent is still replayed (a Nak is answered). Force Link Reset (bit 2, on its 0 -> 1 edge) takes the Link through TRAINERROR (RDI LinkError); in a compliance mode the
    /// registers and the negotiated format stay and the Adapter does not repeat the parameter exchange.
    fn acm_poll(&mut self, phy: &mut Phy) {
        // the status shows LinkReset for one tick, then Reset
        if self.acm != 0 && self.fdi_ov == Some(ifc::LINKRESET) {
            self.fdi_ov = Some(ifc::RESET);
        }
        let reg = self.regs.read(2, CI_ACM);
        if phy.rdi_sts == crate::phy::RDI_RETRAIN && self.prev_rdi != crate::phy::RDI_RETRAIN {
            let m = (reg & 3) as u8;
            let m = if m == 3 { 0 } else { m };
            if m != self.acm {
                self.acm = m;
                self.regs.hw_ro(2, CI_TEST_STATUS, 1, u32::from(m != 0));
                if m != 0 {
                    self.shp.on = false;
                    self.fdi_ov = Some(ifc::LINKRESET);
                }
            }
        }
        let flr = reg >> 2 & 1 != 0;
        if flr && !self.acm_flr && self.flt_comp != Some(CompFlt::IgnoreFlr) {
            self.acm_fin = Some(self.fin);
            phy.force_link_error();
        }
        self.acm_flr = flr;
        let now = self.tk;
        for st in 0..2 {
            let r = self.regs.read(2, if st == 0 { CI_LSI0 } else { CI_LSI1 });
            let en = r & 1 != 0 && self.acm == 2 && (st == 0 || self.mux);
            if en && !self.lsi[st].en {
                // 0b -> 1b: the status bits of the stack are cleared; a request is injected at once, a response waits for the request
                self.regs.hw_ro(2, CI_TEST_STATUS, 3 << (5 + 2 * st), 0);
                if r >> 1 & 1 == 0 {
                    let mut enc = (r >> 2 & 0xf) as u8;
                    if self.flt_comp == Some(CompFlt::WrongRequest) && !self.flt_comp_done {
                        self.flt_comp_done = true;
                        enc = if enc == 1 { 4 } else { 1 };
                    }
                    if let Some(name) = lm_name(st, true, enc) {
                        Self::send_msg(phy, name, 0, None);
                        self.lsi[st].inj_req += 1;
                        self.regs.hw_ro(2, CI_TEST_STATUS, 1 << (5 + 2 * st), 1 << (5 + 2 * st));
                        let rsp = lm_name(st, false, enc).unwrap_or(name);
                        self.lsi[st].await_rsp = Some((rsp, now + 8 * phy.cfg.ms));
                    }
                }
            }
            if !en {
                self.lsi[st].await_rsp = None;
            }
            self.lsi[st].en = en;
            if let Some((_, dl)) = self.lsi[st].await_rsp
                && now >= dl
            {
                self.lsi[st].await_rsp = None;
                self.lsi[st].timeouts += 1;
            }
        }
        if self.flt_comp == Some(CompFlt::UnsolicitedResponse) && !self.flt_comp_done && self.acm == 2 && self.lsi[0].en {
            self.flt_comp_done = true;
            Self::send_msg(phy, "LinkMgmt.Adapter0.Rsp.Active", 0, None);
        }
        if self.flt_comp == Some(CompFlt::CapInCompliance) && !self.flt_comp_done && self.acm != 0 && phy.rdi_sts == RDI_ACTIVE {
            self.flt_comp_done = true;
            Self::send_msg(phy, "AdvCap.Adapter", 0, Some(self.adv));
        }
    }

    /// A received Adapter message in a compliance mode: parameter exchange and link management messages do not reach the Adapter LSM. With Link State Injection of the stack enabled
    /// a request that matches the "Link Request" field of a response injection is answered with the "Link Response" field (status bit set), an expected response of an injected request
    /// ends the wait, unexpected responses are discarded ("could lead to timeouts if the expected response is not received within the 8-ms timeout window", 9.5.4.4.4).
    fn acm_rx(&mut self, phy: &mut Phy, name: &'static str) -> bool {
        if self.acm == 0 {
            return false;
        }
        let st = if name.starts_with("LinkMgmt.Adapter1.") {
            1
        } else if name.starts_with("LinkMgmt.Adapter0.") {
            0
        } else {
            return name.starts_with("AdvCap") || name.starts_with("FinCap");
        };
        if !self.lsi[st].en {
            return true;
        }
        let r = self.regs.read(2, if st == 0 { CI_LSI0 } else { CI_LSI1 });
        let is_req = name.contains(".Req.");
        let sub = crate::msg::by_name(name).sub;
        if is_req {
            if r >> 1 & 1 != 0 && sub == (r >> 2 & 0xf) as u8 {
                let mut enc = (r >> 6 & 0xf) as u8;
                if self.flt_comp == Some(CompFlt::WrongResponse) && !self.flt_comp_done {
                    self.flt_comp_done = true;
                    enc = if enc == 1 { 0xC } else { 1 };
                }
                if let Some(rsp) = lm_name(st, false, enc) {
                    Self::send_msg(phy, rsp, 0, None);
                    self.lsi[st].inj_rsp += 1;
                    self.regs.hw_ro(2, CI_TEST_STATUS, 1 << (6 + 2 * st), 1 << (6 + 2 * st));
                }
            }
        } else if let Some((exp, _)) = self.lsi[st].await_rsp {
            if exp == name {
                self.lsi[st].await_rsp = None;
            } else {
                self.lsi[st].discarded += 1;
            }
        } else {
            self.lsi[st].discarded += 1;
        }
        true
    }

    /// Run the compliance script `kind` (1 .. 4, `CompScript`) once the traffic of the run is through.
    pub fn with_comp_script(mut self, kind: u8) -> Adapter {
        self.comp = Some(CompScript { kind, ..CompScript::default() });
        self
    }

    pub fn comp_script_on(&self) -> bool {
        self.comp.is_some()
    }

    /// No compliance script, or it has run to its end.
    pub fn comp_done(&self) -> bool {
        self.comp.as_ref().is_none_or(|c| c.stage >= 99)
    }

    fn wr_peer(&mut self, off: u32, v: u32) {
        self.reg_q.push_back(RegOp { write: true, cfg: false, addr: 0x10_0000 | off, data: v });
    }

    fn rd_peer(&mut self, off: u32) {
        self.reg_q.push_back(RegOp { write: false, cfg: false, addr: 0x10_0000 | off, data: 0 });
    }

    fn own_w64(&mut self, off: u32, v: u64) {
        self.regs.write(2, off, v as u32, 0xf);
        self.regs.write(2, off + 4, (v >> 32) as u32, 0xf);
    }

    fn peer_w64(&mut self, off: u32, v: u64) {
        self.wr_peer(off, v as u32);
        self.wr_peer(off + 4, (v >> 32) as u32);
    }

    /// One tick of the compliance script (see `CompScript`).
    fn comp_step(&mut self, phy: &Phy) {
        let Some(mut sc) = self.comp.take() else { return };
        let mode: u32 = if sc.kind == 4 { 1 } else { 2 };
        let n = |sc: &mut CompScript, ok: bool| {
            if ok {
                sc.ok += 1;
            } else {
                sc.bad += 1;
            }
        };
        match sc.stage {
            0 => {
                if self.tk > 3000 && self.done() && self.reg_done() {
                    sc.stage = if sc.kind == 5 { 50 } else { 1 };
                }
            }
            1 => {
                self.regs.write(2, CI_ACM, mode, 0xf);
                self.wr_peer(CI_ACM, mode);
                sc.stage = 2;
            }
            2 => {
                if self.reg_done() {
                    self.request_retrain();
                    sc.stage = 3;
                    sc.t0 = self.tk;
                }
            }
            3 => {
                if u32::from(self.acm) == mode && phy.rdi_sts == RDI_ACTIVE && phy.is_active() && self.tk - sc.t0 > 4000 {
                    sc.stage = 4;
                    sc.t0 = self.tk;
                }
            }
            4 => {
                // set up the module first (its registers are written over the sideband and take effect when the write arrives), start the injection when the writes are through
                match sc.kind {
                    2 => self.peer_w64(CI_LSI0, 1 | 1 << 1 | 4 << 2 | 4 << 6),
                    3 => self.peer_w64(CI_RETRY, 1 | 1 << 1 | 40 << 4 | 4 << 12 | 3 << 20 | 3 << 28),
                    _ => {}
                }
                sc.stage = if sc.kind >= 6 { 50 } else { 40 };
            }
            // Force Link Reset (9.5.4.4.1, bit 2) of the module's Adapter Compliance Control. Scenario 5: normal mode, the module reinitialises (its registers reset) and the Link runs a
            // second batch; 6: Adapter Compliance Mode 10b, the registers, the mode and the format are kept and nothing is exchanged again; 7: the Compliance Mode field is written 00b
            // together with the bit on both dies, "reinitializes to normal mode" and a second batch flows.
            50 => {
                match sc.kind {
                    6 => self.wr_peer(CI_ACM, 2 | 4),
                    7 => {
                        self.wr_peer(CI_ACM, 4);
                        self.regs.write(2, CI_ACM, 0, 0xf);
                    }
                    _ => self.wr_peer(CI_ACM, 4),
                }
                sc.stage = 51;
            }
            51 => {
                if self.reg_done() {
                    sc.stage = 52;
                    sc.t0 = self.tk;
                }
            }
            52 => {
                if matches!(phy.st, crate::seq_table::S_TRAINERROR | crate::seq_table::S_RESET) {
                    if sc.kind != 6 {
                        self.total += self.batch;
                    }
                    sc.stage = 53;
                    sc.t0 = self.tk;
                }
            }
            53 => {
                if phy.rdi_sts == RDI_ACTIVE && phy.is_active() {
                    sc.stage = 54;
                    sc.t0 = self.tk;
                }
            }
            54 => {
                if self.tk - sc.t0 > 4000 && self.reg_done() {
                    sc.mark = self.reg_results.len();
                    self.rd_peer(CI_ACM);
                    self.rd_peer(CI_TEST_STATUS);
                    sc.stage = 55;
                }
            }
            55 => {
                if self.reg_done() && self.reg_results.len() >= sc.mark + 2 {
                    let (s0, acm_reg) = (self.reg_results[sc.mark].1, self.reg_results[sc.mark].2.unwrap_or(u32::MAX));
                    let (s1, ts) = (self.reg_results[sc.mark + 1].1, self.reg_results[sc.mark + 1].2.unwrap_or(u32::MAX));
                    let own = self.regs.read(2, CI_ACM);
                    sc.note.push_str(&format!("[k{} module acm_reg={acm_reg:08x} ts={ts:08x} own acm_reg={own:08x} acm={} lsm={:?}]", sc.kind, self.acm, self.lsm));
                    n(&mut sc, s0 == 0 && s1 == 0);
                    match sc.kind {
                        6 => {
                            n(&mut sc, acm_reg == 6 && ts & 1 == 1);
                            n(&mut sc, own & 3 == 2 && self.acm == 2);
                        }
                        _ => {
                            n(&mut sc, acm_reg == 0 && ts & 1 == 0);
                            n(&mut sc, own == 0 && self.acm == 0);
                        }
                    }
                    sc.stage = 99;
                }
            }
            40 if self.reg_done() => {
                match sc.kind {
                    1 => {
                        let v = 1 | 1 << 1 | 1 << 4 | 10 << 6 | 0xA5A5_5A5Au64 << 32;
                        self.own_w64(CI_FLIT_TX, v);
                        self.peer_w64(CI_FLIT_TX, v | 2 << 14 | 5 << 18);
                    }
                    2 => {
                        // the Rust die requests {Req.L1}, the module answers with {Rsp.L1}
                        self.regs.write(2, CI_LSI0, 1 | 4 << 2, 0xf);
                    }
                    3 => {
                        // the module sends 20 Test flits and corrupts every 4th one three times; the Rust die sends 10 Test flits
                        self.peer_w64(CI_FLIT_TX, 1 | 1 << 1 | 1 << 4 | 20 << 6 | 0x1234_5678u64 << 32);
                        self.own_w64(CI_FLIT_TX, 1 | 1 << 1 | 1 << 4 | 10 << 6);
                    }
                    _ => {
                        self.peer_w64(CI_FLIT_TX, 1 | 1 << 1 | 1 << 4 | 10 << 6);
                    }
                }
                sc.stage = 5;
                sc.t0 = self.tk;
            }
            5 | 15 => {
                if self.tk - sc.t0 > 60_000 {
                    sc.mark = self.reg_results.len();
                    self.rd_peer(CI_TEST_STATUS);
                    sc.stage += 1;
                }
            }
            6 => {
                if self.reg_done() && self.reg_results.len() > sc.mark {
                    let (st, ts) = (self.reg_results[sc.mark].1, self.reg_results[sc.mark].2.unwrap_or(0));
                    let own = self.regs.read(2, CI_TEST_STATUS);
                    n(&mut sc, st == 0);
                    sc.note.push_str(&format!("[k{} stage {} module ts={ts:08x} own={own:08x} inj_test={} test_rx={} lsi={:?} timeouts={} discarded={} crc_err={} ci={:?}]", sc.kind, sc.stage, self.ci.inj_test, self.ci.test_rx, (self.lsi[0].inj_req, self.lsi[0].inj_rsp), self.lsi[0].timeouts, self.lsi[0].discarded, self.cnt.crc_err, self.ci));
                    match sc.kind {
                        1 => {
                            n(&mut sc, ts & 1 == 1 && (ts >> 1 & 3) == 2 && (ts >> 3 & 3) == 1);
                            n(&mut sc, own & 1 == 1 && (own >> 1 & 3) == 2 && (own >> 3 & 3) == 1);
                            n(&mut sc, self.ci.inj_test == 10 && self.ci.test_rx == 10);
                        }
                        2 => {
                            n(&mut sc, ts >> 6 & 1 == 1 && own >> 5 & 1 == 1);
                            n(&mut sc, self.lsi[0].inj_req == 1 && self.lsi[0].timeouts == 0 && self.lsi[0].discarded == 0);
                        }
                        3 => {
                            n(&mut sc, (ts >> 9 & 3) == 2 && (ts >> 1 & 3) == 2);
                            n(&mut sc, own & 1 == 1 && (own >> 1 & 3) == 2 && self.ci.test_rx == 20 && self.cnt.crc_err >= 3);
                        }
                        _ => {
                            n(&mut sc, ts & 1 == 1 && (ts >> 1 & 3) == 0);
                        }
                    }
                    if sc.kind == 2 {
                        // the other direction: the Rust die answers the module's request {Req.Active} with {Rsp.Active}; the module's enable is written 0 -> 1 again
                        self.regs.write(2, CI_LSI0, 0, 0xf);
                        self.wr_peer(CI_LSI0, 0);
                        sc.stage = 7;
                    } else {
                        sc.stage = 99;
                    }
                }
            }
            7 => {
                if self.reg_done() {
                    self.regs.write(2, CI_LSI0, 1 | 1 << 1 | 1 << 2 | 1 << 6, 0xf);
                    self.wr_peer(CI_LSI0, 1 | 1 << 2);
                    sc.stage = 15;
                    sc.t0 = self.tk;
                }
            }
            16 if self.reg_done() && self.reg_results.len() > sc.mark => {
                let ts = self.reg_results[sc.mark].2.unwrap_or(0);
                let own = self.regs.read(2, CI_TEST_STATUS);
                sc.note.push_str(&format!("[stage 16 module ts={ts:08x} own={own:08x} inj_rsp={}]", self.lsi[0].inj_rsp));
                n(&mut sc, ts >> 5 & 1 == 1 && own >> 6 & 1 == 1);
                n(&mut sc, self.lsi[0].inj_rsp == 1);
                sc.stage = 99;
            }
            _ => {}
        }
        self.comp = Some(sc);
    }

    /// Test hook / compliance software: ask the Physical Layer for an RDI Retrain (the Link Control retrain trigger of 9.5.1, which is not parsed by `regs`).
    pub fn request_retrain(&mut self) {
        self.ci.retrain_req = true;
    }

    fn ci_lfsr(&mut self) -> u32 {
        let l = self.ci.lfsr;
        self.ci.lfsr = (l >> 1) ^ if l & 1 != 0 { 0x8040_0003 } else { 0 };
        self.ci.lfsr
    }

    /// The payload of a Test flit (9.5.4.4.2 "Payload Type").
    fn test_payload(&mut self, n: usize, fti: u64) -> Vec<u8> {
        let (ptype, off, rep, fixed) = ((fti >> 14 & 0xf) as u8, (fti >> 18 & 0xff) as usize, (fti >> 26 & 0x3f) as usize, (fti >> 32) as u32);
        let mut p = vec![0u8; n];
        fn put(p: &mut [u8], at: usize, w: u32) {
            for k in 0..4 {
                if at + k < p.len() {
                    p[at + k] = (w >> (8 * k)) as u8;
                }
            }
        }
        match ptype {
            0 | 1 => {
                let w = if ptype == 0 { fixed } else { self.ci.lfsr };
                for c in 0..n.div_ceil(4) {
                    put(&mut p, c * 4, w);
                }
                if ptype == 1 {
                    self.ci_lfsr();
                }
            }
            2 | 3 => {
                let w = if ptype == 2 { fixed } else { self.ci_lfsr() };
                put(&mut p, off, w);
            }
            4 | 5 => {
                let mut at = off;
                while at < n {
                    let w = if ptype == 4 { fixed } else { self.ci_lfsr() };
                    put(&mut p, at, w);
                    at += if rep <= 1 { n } else { rep };
                }
            }
            _ => {}
        }
        p
    }

    /// Flit Tx Injection (9.5.4.4.2): Adapter NOP flits (bypass the Tx Retry buffer) or Test flits (through it), continuous, a number contiguously, or a number interleaved with protocol
    /// flits.
    fn inject_pick(&mut self) -> Option<Pick> {
        let (fti, _) = self.ci_regs();
        if fti & 1 == 0 || !self.ci.fti_en || self.ci.fti_done || self.fmt < 3 || self.lay.is_none() {
            return None;
        }
        let (ftype, mode, num) = ((fti >> 1 & 7) as u8, (fti >> 4 & 3) as u8, fti >> 6 & 0xff);
        if ftype > 2 || mode == 3 {
            return None;
        }
        if mode != 0 && self.ci.fti_sent >= num {
            self.ci.fti_done = true;
            self.regs.hw_ro(2, CI_TEST_STATUS, 0x6, 2 << 1);
            return None;
        }
        if mode == 2 && self.ci.last_inj && self.cnt.payload_tx < self.tot() && self.tx.window.len() < RETRY_WINDOW && self.stub_ready() {
            return None;
        }
        let test = ftype == 1 || (ftype == 2 && self.ci.alt_test);
        if test && self.tx.window.len() >= RETRY_WINDOW {
            return None;
        }
        self.ci.alt_test = !self.ci.alt_test;
        self.ci.fti_sent += 1;
        self.ci.cur_inj = true;
        self.regs.hw_ro(2, CI_TEST_STATUS, 0x6, 1 << 1);
        if mode != 0 && self.ci.fti_sent >= num {
            self.ci.fti_done = true;
            self.regs.hw_ro(2, CI_TEST_STATUS, 0x6, 2 << 1);
        }
        if test {
            let s = self.tx.next;
            self.tx.next = next_seq(s);
            let n = self.plen(1);
            let p = self.test_payload(n, fti);
            self.tx.window.push_back((s, p.clone(), 0, KIND_TEST));
            self.ci.inj_test += 1;
            Some(Pick::Flit(p, self.pay_hdr(s, KIND_TEST)))
        } else {
            self.ci.inj_nop += 1;
            self.cnt.acks_tx += 1;
            let s = prev_seq(self.rx_exp);
            let (p, h) = self.ctl_flit(AN_ACK, s);
            Some(Pick::Flit(p, h))
        }
    }

    /// Retry Injection (9.5.4.4.6): bit errors in byte `Byte Offset` of transmitted flits (after the CRC was computed, so the partner sees a CRC error and Naks), every N flits, a number of
    /// times, on the flit types the register names.
    fn retry_inject(&mut self, f: &mut [u8; FLIT], h: &Hdr) {
        let (_, ri) = self.ci_regs();
        if ri & 1 == 0 || !self.ci.ri_en {
            return;
        }
        let (etype, boff, gap, count, ftype) = ((ri >> 1 & 7) as u32, (ri >> 4 & 0xff) as usize, ri >> 12 & 0xff, ri >> 20 & 0xff, (ri >> 28 & 7) as u8);
        if etype == 0 || etype > 3 || (count != 0 && self.ci.ri_errs >= count) {
            return;
        }
        let kind_ok = match ftype {
            0 => true,
            1 => h.is_nop(),
            2 | 4 => !h.is_nop(),
            3 => !h.is_nop() && h.ftype == FT_TEST,
            _ => false,
        };
        if !kind_ok {
            return;
        }
        // 100b: the errors go on the same sequence number again and again (the gap is ignored); otherwise every `gap` flits (0: a pseudo-random 1 .. 31 from the LFSR)
        let hit = if ftype == 4 {
            self.ci.ri_seq.is_none_or(|s| s == h.seq)
        } else {
            self.ci.ri_since += 1;
            if self.ci.ri_next == 0 {
                self.ci.ri_next = if gap != 0 { gap } else { u64::from(self.ci_lfsr() % 31) + 1 };
            }
            self.ci.ri_since >= self.ci.ri_next
        };
        if !hit {
            return;
        }
        if ftype == 4 {
            self.ci.ri_seq = Some(h.seq);
        }
        self.ci.ri_since = 0;
        self.ci.ri_next = 0;
        self.ci.ri_errs += 1;
        self.ci.err_inj += 1;
        f[boff.min(FLIT - 1)] ^= (1u8 << etype) - 1;
        let done = count != 0 && self.ci.ri_errs >= count;
        self.regs.hw_ro(2, CI_TEST_STATUS, 0x600, if done { 2 << 9 } else { 1 << 9 });
    }

    /// Choose the next flit to send, if any; remembers the stack of a payload flit (a NOP flit ends the adjacency).
    fn pick(&mut self) -> Option<Pick> {
        let r = self.pick_inner();
        if let Some(Pick::Flit(_, h)) = &r {
            self.last_stack = if h.is_nop() { None } else { Some(u8::from(h.stack)) };
            self.mg_last = h.ftype == FT_MGMT;
            self.ci.last_inj = std::mem::take(&mut self.ci.cur_inj);
        }
        r
    }

    fn pick_inner(&mut self) -> Option<Pick> {
        if self.shp.on {
            return self.pick_shp();
        }
        if let Some(n) = self.nak_pending.take() {
            self.cnt.naks_tx += 1;
            let (p, h) = self.ctl_flit(AN_NAK, prev_seq(n));
            return Some(Pick::Flit(p, h));
        }
        if let Some(p) = self.replay_flit() {
            return Some(p);
        }
        if self.ack_pending {
            self.ack_pending = false;
            self.rx_since_ack = 0;
            self.cnt.acks_tx += 1;
            let mut s = self.rx_last_good;
            if self.flt_badack {
                for _ in 0..100 {
                    s = next_seq(s);
                }
            }
            let (p, h) = self.ctl_flit(AN_ACK, s);
            return Some(Pick::Flit(p, h));
        }
        if (self.acm != 1 || self.flt_comp == Some(CompFlt::InjectInPhyOnly))
            && let Some(p) = self.inject_pick()
        {
            return Some(p);
        }
        if self.acm != 0 {
            // Adapter Compliance Mode: no protocol flits from the Protocol Layer stub (the defect sends one)
            if self.flt_comp == Some(CompFlt::PayloadInCompliance) && !self.flt_comp_done {
                self.flt_comp_done = true;
                return self.new_payload();
            }
            return None;
        }
        if let Some(p) = self.mgmt_pick() {
            return Some(p);
        }
        self.new_payload()
    }

    /// The next flit of the Sequence Number Handshake Phase (UCIe 4.0 3.8: Explicit Sequence Number Flits and Ack / Nak Flits alternate, "CONSECUTIVE_TX_EXPLICIT_SEQ_NUM_FLIT < 1";
    /// PCIe Base 6.0 4.2.3.4.2.1.2: the phase is left after 9 Explicit Sequence Number Flits and 3 Ack Flits, a replay starts only in an Explicit slot, a NOP Flit that is an Explicit
    /// Sequence Number Flit carries NEXT_TX_FLIT_SEQ_NUM - 1, which is 255 before the first payload flit; 3.8: "If there are no Payload flits to send, the Adapter must generate NOP flits").
    fn pick_shp(&mut self) -> Option<Pick> {
        if self.shp.timed_out || self.flt_shp == Some(ShpFlt::Mute) || (self.flt_shp == Some(ShpFlt::MuteOnce) && self.shp_phase_no <= 1) {
            return None;
        }
        let zero_ack = self.flt_shp == Some(ShpFlt::ZeroAck);
        if !zero_ack && self.shp.sent >= SHP_TIMEOUT_FLITS {
            // 128 flits without leaving the phase: exit to Link Retrain
            self.shp.timed_out = true;
            self.shp_timeouts += 1;
            self.shp_retrain = true;
            return None;
        }
        let double = self.flt_shp == Some(ShpFlt::Double) && !self.flt_shp_done && self.shp.sent == 5;
        let flit = if self.shp.last_e && !double {
            self.shp.last_e = false;
            if let Some(n) = self.nak_pending.take() {
                self.cnt.naks_tx += 1;
                let (p, h) = self.ctl_flit(AN_NAK, prev_seq(n));
                Pick::Flit(p, h)
            } else {
                self.ack_pending = false;
                self.rx_since_ack = 0;
                self.cnt.acks_tx += 1;
                // TX_ACKNAK_FLIT_SEQ_NUM = NEXT_EXPECTED_RX_FLIT_SEQ_NUM - 1, initially 255
                let s = if zero_ack { 0 } else { prev_seq(self.rx_exp) };
                if s != 0 && self.shp.rx_expl {
                    self.shp.acks += 1;
                }
                let (p, h) = self.ctl_flit(AN_ACK, s);
                Pick::Flit(p, h)
            }
        } else {
            if double {
                self.flt_shp_done = true;
            }
            let p = match self.replay_flit() {
                Some(Pick::NeedPds) => return Some(Pick::NeedPds),
                Some(p) => p,
                None => match self.new_payload() {
                    Some(p) => p,
                    None => {
                        let s = if self.flt_shp == Some(ShpFlt::NopSeq) { self.tx.next } else { prev_seq(self.tx.next) };
                        Pick::Flit(Vec::new(), Hdr { pid: PID_NOP, stack: false, dlp_kind: false, ftype: FT_PAYLOAD, an: AN_EXPLICIT, seq: s })
                    }
                },
            };
            self.shp.last_e = true;
            self.shp.expl += 1;
            p
        };
        self.shp.sent += 1;
        if self.shp.expl >= SHP_EXPLICIT_EXIT && self.shp.acks >= SHP_ACK_EXIT && !zero_ack {
            self.shp.on = false;
            self.shp_exits += 1;
        }
        Some(flit)
    }

    /// The Protocol Layer stub's valid window: with `stub_gap` set it has data for `stub_gap` ticks, then none for `stub_gap` ticks (bursty traffic: the 68B stream pauses with PDS tokens).
    fn stub_ready(&self) -> bool {
        (!self.shp.on || self.shp.sent >= SHP_STUB_DELAY) && (self.stub_gap == 0 || (self.tk / self.stub_gap) % 2 == 0)
    }

    /// Start a replay of the retry buffer (a Nak or the replay timeout).
    fn start_replay(&mut self) {
        self.ci.retry_events += 1;
        self.tx.replay = Some(0);
        self.replay_first = true;
    }

    /// Free the retry buffer up to and including sequence number `upto`.
    fn release(&mut self, upto: u8) {
        let mut n = 0;
        while let Some((s, _, _, _)) = self.tx.window.front() {
            if seq_dist(*s, upto) >= 128 {
                break;
            }
            let hit = *s == upto;
            self.tx.window.pop_front();
            n += 1;
            if hit {
                break;
            }
        }
        // a replay in progress keeps pointing at the same flit
        if let Some(r) = self.tx.replay.as_mut() {
            *r = r.saturating_sub(n);
        }
    }

    fn crc_bad(&mut self) {
        self.cnt.crc_err += 1;
        self.cnt.discards += 1;
        if self.nr {
            // no Retry: the flit is lost for good, an Uncorrectable Internal Error (3.3.2, 3.3.3: "strongly recommended to treat a CRC error as an Uncorrectable Internal Error")
            self.nr_uie = !self.flt_nr_crc;
            return;
        }
        if !self.nak_sched {
            self.nak_pending = Some(self.rx_exp);
            self.nak_sched = true;
        }
    }

    fn on_flit(&mut self, f: &[u8; FLIT]) {
        let lay = self.lay.unwrap_or_else(|| flit256::layout(3, Class::Stream).expect("Format 3"));
        if !lay.crc_ok(f) {
            self.crc_bad();
            return;
        }
        let (b0, b1) = lay.header(f);
        let mut h = Hdr { pid: b0 >> 6, stack: b0 & 0x20 != 0, dlp_kind: b0 & 0x10 != 0, ftype: b1 >> 6, an: (b1 >> 4) & 3, seq: (b0 & 0xf) << 4 | (b1 & 0xf) };
        if self.nr {
            // Table 3-4: no Ack / Nak and sequence number fields; the sequence number of the stub is implicit (the count of the protocol flits so far)
            (h.an, h.seq) = (AN_EXPLICIT, self.rx_exp);
        }
        // the class of the flit follows from its protocol identifier (CXL.io flits have DLP bytes)
        if h.ftype == FT_MGMT {
            self.on_mgmt_flit(&lay, f, h);
            return;
        }
        if h.ftype == FT_TEST {
            // a Test flit (CRC passed): sequence number and retry like a payload flit; Flit Rx Status 01b "at least one Test Flit without CRC error"
            if self.rx_hdr(h, &|_, _, _| true) {
                self.ci.test_rx += 1;
                self.regs.hw_write(2, CI_TEST_STATUS, 0x18, 0x08);
            }
            return;
        }
        let lay = self.lay_for(h.pid).unwrap_or(lay);
        let pay = lay.payload(f);
        if !h.is_nop() && h.an == AN_EXPLICIT && !lay.dlp_ok(f, h.seq) {
            self.cnt.dlp_bad += 1;
        }
        self.rx_hdr(h, &|s, st, pid| pay.iter().enumerate().all(|(j, b)| *b == stub_byte(stub_base(st, s) ^ kind_mask(pid), j)));
    }

    /// A Management flit: it is accepted like a payload flit (sequence number, retry); its messages and credits reach the gateway when it is accepted.
    fn on_mgmt_flit(&mut self, base: &Layout, f: &[u8; FLIT], h: Hdr) {
        let lay = flit256::layout(base.fmt, Class::Mgmt).unwrap_or(*base);
        let mut msgs: Vec<Mpm> = Vec::new();
        let mut ok = self.mpg.is_some();
        if let Some(_m) = self.mpg.as_ref() {
            let qws: Vec<u64> = lay.payload(f).chunks_exact(8).map(|c| u64::from_le_bytes([c[0], c[1], c[2], c[3], c[4], c[5], c[6], c[7]])).collect();
            let mut k = 0;
            while k < qws.len() {
                match mpg::mb_decode(&qws[k..]) {
                    Ok(None) => k += 1,
                    Ok(Some((m, n))) => {
                        msgs.push(m);
                        k += n;
                    }
                    Err(_) => {
                        ok = false;
                        break;
                    }
                }
            }
            let (rxq, a, b, rsvd_ok) = mpg::crd_decode(lay.crd(f).unwrap_or(0));
            ok &= rsvd_ok;
            if a.is_some() || b.is_some() {
                msgs.insert(0, Mpm::Credit { rxq, a, b });
            }
        }
        let accepted = self.rx_hdr(h, &|_, _, _| ok);
        if accepted && ok {
            self.mg_flits_rx += 1;
            let now = self.tk;
            if let Some(m) = self.mpg.as_mut() {
                for msg in &msgs {
                    m.on_mpm(msg, now);
                }
            }
        } else if accepted {
            self.mg_rx_bad += 1;
        }
    }

    fn on_flit2(&mut self, f: &[u8; F2_FLIT]) {
        if !fmt2::crc_ok2(f) {
            self.crc_bad();
            return;
        }
        let h2 = fmt2::parse2(f);
        let mut h = Hdr { pid: h2.pid, stack: h2.stack, dlp_kind: false, ftype: FT_PAYLOAD, an: h2.an, seq: h2.seq };
        if self.nr {
            (h.an, h.seq) = (AN_EXPLICIT, self.rx_exp);
        }
        self.rx_hdr(h, &|s, st, pid| (0..F2_PAYLOAD).all(|j| f[2 + j] == stub_byte(stub_base(st, s) ^ kind_mask(pid), j)));
    }

    /// A good flit (CRC passed): Ack / Nak handling and the sequence number check; `payload_ok(s)` compares the payload with the stub's bytes of sequence number `s`.
    fn rx_hdr(&mut self, h: Hdr, payload_ok: &dyn Fn(u8, u8, u8) -> bool) -> bool {
        if h.is_nop() {
            match h.an {
                AN_ACK if h.seq != 0 => {
                    self.release(h.seq);
                    self.replay_timer = 0;
                }
                AN_NAK if h.seq != 0 => {
                    self.cnt.naks_rx += 1;
                    // S = N - 1: everything up to S is acknowledged, replay from N
                    self.release(h.seq);
                    if !self.tx.window.is_empty() {
                        self.start_replay();
                    }
                    self.replay_timer = 0;
                }
                _ => {
                    // a NOP Flit that is an Explicit Sequence Number Flit
                    self.shp.rx_expl |= h.seq != 0;
                }
            }
            return false;
        }
        if h.an != AN_EXPLICIT {
            return false;
        }
        self.shp.rx_expl |= h.seq != 0;
        if h.seq == self.rx_exp {
            if h.ftype == FT_MGMT || h.ftype == FT_TEST {
                // Management flits are not payload flits of a Protocol Layer: counted by the gateway; Test flits carry the injected pattern
                if !payload_ok(h.seq, 0, h.pid) {
                    self.cnt.payload_bad += 1;
                }
            } else if payload_ok(h.seq, u8::from(h.stack), h.pid) {
                self.cnt.payload_rx_ok += 1;
                self.cnt.stack_rx[usize::from(h.stack)] += 1;
                if (1..=3).contains(&h.pid) {
                    self.cnt.kind_rx[usize::from(h.pid) - 1] += 1;
                }
            } else {
                self.cnt.payload_bad += 1;
            }
            self.rx_last_good = h.seq;
            self.rx_exp = next_seq(h.seq);
            self.nak_sched = false;
            if !self.nr {
                self.rx_since_ack += 1;
            }
            if self.rx_since_ack >= ACK_EVERY && !self.nr {
                self.ack_pending = true;
            }
        } else {
            // not the expected one: discard; a duplicate (replay overlap) is acknowledged, a gap is Naked
            self.cnt.discards += 1;
            if seq_dist(h.seq, self.rx_exp) < 128 {
                self.ack_pending = true;
            } else if !self.nak_sched {
                self.nak_pending = Some(self.rx_exp);
                self.nak_sched = true;
            }
            return false;
        }
        true
    }

    /// Bytes of the Physical Layer in ACTIVE: Format 1 (64B words of the Protocol Layer stub), Format 2 (byte stream: 68B flits and PDS tokens), Format 3 (256B flits).
    fn rx_bytes(&mut self, c: &[u8]) {
        match self.fmt {
            1 => {
                self.raw_buf.extend_from_slice(c);
                while self.raw_buf.len() >= 64 {
                    let k = self.raw_rxn;
                    let ok = (0..64).all(|j| self.raw_buf[j] == raw_byte(k, j));
                    self.raw_buf.drain(..64);
                    self.raw_rxn += 1;
                    if ok {
                        self.cnt.payload_rx_ok += 1;
                    } else {
                        self.raw_bad += 1;
                        self.cnt.payload_bad += 1;
                    }
                }
            }
            2 => {
                self.rx2.push(c);
                loop {
                    self.rx2.expected = fmt2::pds_seq_field(self.rx_exp);
                    match self.rx2.next_event() {
                        Some(Ev2::Flit(f)) => self.on_flit2(&f),
                        Some(Ev2::Pds { body, .. }) => {
                            self.pds_rx += 1;
                            if body != PdsBody::Zero {
                                // "it is permitted to map a PDS error to Link Retrain" (3.3.2.1): counted, the stream resumes at the end of the token
                                self.pds_err += 1;
                            }
                        }
                        None => break,
                    }
                }
            }
            _ => {
                self.rx_cur.extend_from_slice(c);
                while self.rx_cur.len() >= FLIT {
                    let mut f = [0u8; FLIT];
                    f.copy_from_slice(&self.rx_cur[..FLIT]);
                    self.rx_cur.drain(..FLIT);
                    self.on_flit(&f);
                }
            }
        }
    }

    /// One tick of the adapter data path: feed chunks to the Physical Layer and gather the received chunks.
    /// The RDI signals of this die in this tick (the interface checker's view).
    pub fn rdi_sample(&self, phy: &Phy) -> ifc::Sample {
        ifc::Sample { req: phy.rdi_req, sts: phy.rdi_sts, irdy: self.pushed, trdy: phy.tx_ready(), rx_req: false, rx_sts: false, stallreq: phy.stall_req, stallack: phy.stall_ack }
    }

    /// The FDI signals: the Protocol Layer stub asks for Active when the parameters are exchanged; the Rx_active handshake follows the partner's request.
    pub fn fdi_sample(&self) -> ifc::Sample {
        let up = matches!(self.lsm, Lsm::Bringup | Lsm::Active) && self.acm == 0;
        ifc::Sample { req: if up { ifc::ACTIVE } else { ifc::RESET }, sts: self.fdi_ov.unwrap_or(if self.lsm == Lsm::Active { ifc::ACTIVE } else { ifc::RESET }), irdy: false, trdy: false, rx_req: self.peer_req, rx_sts: self.rsp_sent, stallreq: self.fdi_stall_req, stallack: self.fdi_stall_ack }
    }

    /// Append a 68B flit to the stream.
    fn put2(&mut self, p: &[u8], h: Hdr) {
        // Table 3-2 (no Retry): byte 0 bits 3:0 and byte 1 bits 6:0 are reserved, no Ack / Nak and sequence number fields
        let (an, seq) = if self.nr { (0, 0) } else { (h.an, h.seq) };
        let mut f = fmt2::build2(p, Hdr2 { pid: h.pid, stack: h.stack, pds: false, an, seq });
        if self.nr && self.flt_nr_hdr.is_some() && !h.is_nop() && self.cnt.flits_tx >= 40 {
            // the defect of UC-AD17: reserved bits of the header are set (the CRC is right)
            let m = self.flt_nr_hdr.take().unwrap_or((0, 0));
            f[0] ^= m.0;
            f[1] ^= m.1;
            let c = crc16(&f[..66]);
            (f[66], f[67]) = (c as u8, (c >> 8) as u8);
        }
        self.cnt.flits_tx += 1;
        self.f2_tx += 1;
        let n = self.cnt.flits_tx;
        match self.flt2 {
            Some(F2Flt::Crc(k)) if n >= k && h.an == AN_EXPLICIT => {
                f[66] ^= 1;
                self.flt2 = None;
            }
            Some(F2Flt::HdrXor(k, a, b)) if n >= k && !h.is_nop() => {
                f[0] ^= a;
                f[1] ^= b;
                let c = crc16(&f[..66]);
                f[66] = c as u8;
                f[67] = (c >> 8) as u8;
                self.flt2 = None;
            }
            Some(F2Flt::Hdr(k)) if n >= k && !h.is_nop() => {
                f[1] = (f[1] & 0x3f) | 0x80;
                let c = crc16(&f[..66]);
                f[66] = c as u8;
                f[67] = (c >> 8) as u8;
                self.flt2 = None;
            }
            _ => {}
        }
        self.txq.extend(f);
        self.idle_ticks = 0;
        self.s_off = (self.s_off + F2_FLIT) % 256;
        self.s_live = true;
    }

    /// Terminate the 68B stream with a PDS token (3.3.2.1): header, zeros to the next 64B multiple, two more 64B chunks of zeros, zeros up to a 256B multiple.
    fn put_pds(&mut self) {
        self.pds_tx += 1;
        let k = self.pds_tx;
        let mut t = fmt2::pds_token(self.s_off, fmt2::pds_seq_field(self.tx.next));
        if self.nr {
            // Table 3-2: only byte 0 bit 4 and byte 1 bit 7 are defined (a Receiver without Retry recognises a PDS Flit Header by conditions (1) and (2)), the rest is reserved
            (t[0], t[1]) = (0x10, 0x80);
        }
        let pad_end = (self.s_off + 2).div_ceil(64) * 64 - self.s_off;
        match self.flt2 {
            Some(F2Flt::PdsHdr(n)) if k >= n => {
                t[0] &= !0x10;
                self.flt2 = None;
            }
            Some(F2Flt::PdsXor(n, a, b)) if k >= n => {
                t[0] ^= a;
                t[1] ^= b;
                self.flt2 = None;
            }
            Some(F2Flt::PdsSeq(n)) if k >= n => {
                t[1] ^= 0x5;
                self.flt2 = None;
            }
            Some(F2Flt::PdsShort(n)) if k >= n => {
                t.truncate(pad_end + 64);
                self.flt2 = None;
            }
            Some(F2Flt::PdsZero(n)) if k >= n => {
                t[pad_end + 5] = 0x5a;
                self.flt2 = None;
            }
            _ => {}
        }
        self.txq.extend(t);
        self.s_off = 0;
        self.s_live = false;
    }

    /// Format 2: keep at least one chunk of the byte stream queued; terminate the stream with a PDS when nothing is left to send.
    fn gen_f2(&mut self, cb: usize) {
        let mut guard = 0;
        while self.txq.len() < cb && guard < 8 {
            guard += 1;
            match self.pick() {
                Some(Pick::Flit(p, h)) => self.put2(&p, h),
                Some(Pick::NeedPds) => self.put_pds(),
                None => {
                    self.idle_ticks += 1;
                    if self.s_live {
                        self.pds_seen += 1;
                        if let Some(F2Flt::NoPds(n, ticks)) = self.flt2
                            && self.pds_seen >= n
                        {
                            // the stream stays unterminated for `ticks` ticks (a gap in the middle of a data stream)
                            self.nopds_until = self.tk + ticks;
                            self.flt2 = None;
                        }
                        if self.tk >= self.nopds_until {
                            self.put_pds();
                        }
                    }
                    self.idle_work();
                    break;
                }
            }
        }
    }

    /// Format 1: the Protocol Layer stub's 64B words pass through unchanged (3.3.1); no Retry.
    fn gen_raw(&mut self) {
        if self.cnt.payload_tx < self.total {
            let k = self.raw_tx;
            let mut w: Vec<u8> = (0..64).map(|j| raw_byte(k, j)).collect();
            if self.flt2 == Some(F2Flt::RawByte(k)) || matches!(self.flt2, Some(F2Flt::RawByte(n)) if k >= n) {
                w[17] ^= 0x40;
                self.flt2 = None;
            }
            self.txq.extend(w);
            self.raw_tx += 1;
            self.cnt.payload_tx += 1;
            self.cnt.flits_tx += 1;
        }
    }

    /// Acknowledge after a pause so the partner's window drains; the replay timeout.
    fn idle_work(&mut self) {
        if self.rx_since_ack > 0 && !self.nr && self.idle_ticks > ACK_IDLE_TICKS {
            self.ack_pending = true;
        }
        if !self.tx.window.is_empty() {
            self.replay_timer += 1;
            if self.replay_timer > REPLAY_TIMEOUT_TICKS && self.tx.replay.is_none() {
                self.start_replay();
                self.replay_timer = 0;
            }
        }
    }

    /// Formats 3 .. 6 (256B flits): one flit when the previous one has gone out.
    fn gen_f3(&mut self) {
        let lay0 = self.lay.unwrap_or_else(|| flit256::layout(3, Class::Stream).expect("Format 3"));
        let mut lay = lay0;
        if let Some(Pick::Flit(p, h)) = self.pick() {
            lay = self.lay_for(h.pid).unwrap_or(lay0);
            let mut f;
            if h.ftype == FT_MGMT {
                let ml = flit256::layout(self.fmt, Class::Mgmt).unwrap_or(lay);
                lay = ml;
                let n = ml.payload_len();
                f = ml.put_payload(&p[..n]);
                ml.put_crd(&mut f, u32::from_le_bytes([p[n], p[n + 1], p[n + 2], p[n + 3]]));
            } else {
                f = lay.put_payload(&p);
                if !h.is_nop() {
                    lay.put_dlp(&mut f, h.seq);
                }
            }
            if self.nr {
                // Table 3-4: no Ack / Nak and sequence number fields
                // the defect of UC-AD17: a bit of the reserved sequence number field is set in one flit
                let bad = if !h.is_nop() && self.cnt.flits_tx >= 40 { self.flt_nr_hdr.take().unwrap_or((0, 0)) } else { (0, 0) };
                lay.set_header(&mut f, h.pid << 6 | u8::from(h.stack) << 5 | u8::from(h.dlp_kind) << 4 | bad.0, h.ftype << 6 | bad.1);
            } else {
                lay.set_header(&mut f, h.pid << 6 | u8::from(h.stack) << 5 | u8::from(h.dlp_kind) << 4 | (h.seq >> 4), h.ftype << 6 | h.an << 4 | (h.seq & 0xf));
            }
            lay.seal(&mut f);
            if self.cnt.flits_tx + 1 >= 60 && !h.is_nop() {
                match self.flt_cxl {
                    Some(CxlFlt::DlpBad) if h.pid == 1 => {
                        f[lay.dlp[0].0] ^= 1;
                        lay.seal(&mut f);
                        self.flt_cxl = None;
                    }
                    Some(CxlFlt::Kind) if h.pid == 1 => {
                        f[lay.fh] = (f[lay.fh] & 0x3f) | (2 << 6);
                        lay.seal(&mut f);
                        self.flt_cxl = None;
                    }
                    Some(CxlFlt::Bit4) if h.pid >= 2 => {
                        f[lay.fh] |= 0x10;
                        lay.seal(&mut f);
                        self.flt_cxl = None;
                    }
                    _ => {}
                }
            }
            self.cnt.flits_tx += 1;
            let n = self.cnt.flits_tx;
            let mut reseal = false;
            let (fh, rsvd0) = (lay.fh, lay.rsvd.first().map(|r| r.0 + 3));
            if self.flt_rsvd_at == Some(n)
                && let Some(r) = rsvd0
            {
                f[r] = 1;
                reseal = true;
            }
            if self.flt_seq_at.is_some_and(|k| n >= k) && !h.is_nop() {
                self.flt_seq_at = None;
                // the flit goes out with a sequence number 7 ahead (header only: the retry buffer keeps the right one, the partner Naks the gap and the flit is replayed)
                let s = (0..7).fold(h.seq, |s, _| next_seq(s));
                f[fh] = (f[fh] & 0xf0) | (s >> 4);
                f[fh + 1] = (f[fh + 1] & 0xf0) | (s & 0xf);
                reseal = true;
            }
            if self.flt_nop_payload && h.is_nop() && n > 40 {
                f[lay.pos(8)] = 0x55;
                reseal = true;
                self.flt_nop_payload = false;
            }
            if self.flt_pid_at.is_some_and(|k| n >= k) && !h.is_nop() {
                self.flt_pid_at = None;
                f[fh] = (f[fh] & 0x3f) | (2 << 6);
                reseal = true;
            }
            if self.flt_stack_at.is_some_and(|k| n >= k) && !h.is_nop() {
                self.flt_stack_at = None;
                f[fh] |= 0x20;
                reseal = true;
            }
            if reseal {
                lay.seal(&mut f);
            }
            if self.flt_crc_short.is_some_and(|k| n >= k) && lay.crc1.1 > 114 {
                let c1 = crc16(&f[128..242]);
                f[lay.c1_at] = c1 as u8;
                f[lay.c1_at + 1] = (c1 >> 8) as u8;
            }
            if self.flt_crc_at == Some(n) {
                f[lay.c0_at] ^= 1;
            }
            self.retry_inject(&mut f, &h);
            self.txq.extend(f);
            self.idle_ticks = 0;
        } else if self.flt_mgmt_at.is_some_and(|m| self.cnt.flits_tx >= m) && !self.mgmt_done {
            // an extra flit of type Management (Ack information so that the partner ignores it)
            self.mgmt_done = true;
            self.cnt.flits_tx += 1;
            let mut f = lay.put_payload(&[]);
            lay.set_header(&mut f, 1 << 6, FT_MGMT << 6 | AN_ACK << 4);
            lay.seal(&mut f);
            self.txq.extend(f);
        } else {
            self.idle_ticks += 1;
            self.idle_work();
        }
    }

    pub fn data(&mut self, phy: &mut Phy) {
        self.pushed = false;
        if !phy.is_active() {
            return;
        }
        // The receive path is up once this Adapter sent its {LinkMgmt.Adapter0.Rsp.Active} (the Rx_active handshake, 10.2.7: the partner may transmit as soon as it has seen the
        // response, which can be before this Adapter saw the partner's response); transmitting starts when both responses are through.
        let rx_up = self.lsm == Lsm::Active || (self.lsm == Lsm::Bringup && self.rsp_sent && (!self.mux || self.s1.rsp_sent));
        if !rx_up {
            return;
        }
        let cb = phy.chunk_bytes();
        // receive
        while let Some(c) = phy.rx_chunk() {
            if let Some(rx) = self.rlt_rx.as_mut()
                && !rx.chunk(&c, cb)
            {
                // a chunk of parity bytes (3.9): checked here, the data path never sees it
                let (ins, errs, log) = (rx.inserts, rx.errors, rx.log);
                if (ins, errs) != self.rlt_seen {
                    self.cnt.rlt_chk += ins - self.rlt_seen.0;
                    self.cnt.rlt_err += errs - self.rlt_seen.1;
                    if errs > self.rlt_seen.1 && self.flt_rlt != Some(RltFlt::NoLog) {
                        // Runtime Link Testing Parity Log (9.5.3.10), Correctable Error Status bit 4 ('Runtime Link Testing Parity' Error)
                        let (lo, hi) = (self.regs.read(1, 0x34) | log as u32, self.regs.read(1, 0x38) | (log >> 32) as u32);
                        self.regs.hw_write(1, 0x34, u32::MAX, lo);
                        self.regs.hw_write(1, 0x38, u32::MAX, hi);
                        self.regs.hw_write(1, 0x1c, 1 << 4, 1 << 4);
                    }
                    self.rlt_seen = (ins, errs);
                }
                continue;
            }
            self.rx_bytes(&c);
        }
        if self.lsm != Lsm::Active {
            return;
        }
        // transmit: while the Physical Layer asks for a stall no new flit starts, a 68B stream is closed with its PDS token, and nothing is presented once `lp_stallack` is up (10.3.2
        // rules 4 and 6)
        if phy.stall_ack {
            return;
        }
        // Runtime Link Testing: the parity bytes follow the data that fills the interval at once, without a gap (3.9, 3.3.2.1)
        if self.rlt_tx.as_ref().is_some_and(|t| t.due()) {
            if phy.tx_ready() {
                let tx = self.rlt_tx.as_mut().expect("due");
                let before = tx.inserts;
                let mut p = tx.parity(cb).unwrap_or_default();
                self.cnt.rlt_ins += tx.inserts - before;
                if (self.flt_rlt == Some(RltFlt::BadByte) && !self.flt_rlt_done) || (self.rlt_inject_bad && !self.flt_rlt_done) {
                    // the first chunk of the first insert goes out with a wrong parity byte
                    self.flt_rlt_done = true;
                    p[0] ^= 1;
                    if self.rlt_inject_bad {
                        self.rlt_err_pending = true;
                    }
                }
                phy.tx_chunk(p);
                self.pushed = true;
            }
            return;
        }
        if phy.stall_req && self.fmt == 2 && self.s_live && self.txq.len() < cb {
            self.put_pds();
        }
        let need = if self.fmt == 2 { self.txq.len() < cb } else { self.txq.is_empty() };
        if need && phy.tx_ready() && !phy.stall_req {
            match self.fmt {
                1 => self.gen_raw(),
                2 => self.gen_f2(cb),
                _ => self.gen_f3(),
            }
        }
        if self.txq.len() >= cb && phy.tx_ready() {
            let chunk: Vec<u8> = self.txq.drain(..cb).collect();
            if let Some(tx) = self.rlt_tx.as_mut() {
                tx.data(&chunk);
            }
            phy.tx_chunk(chunk);
            self.pushed = true;
        }
    }
}

/// Byte `j` of the 64B word `k` of the Format 1 (Raw) Protocol Layer stub.
pub fn raw_byte(k: u64, j: usize) -> u8 {
    (k as u8).wrapping_add(j as u8)
}
