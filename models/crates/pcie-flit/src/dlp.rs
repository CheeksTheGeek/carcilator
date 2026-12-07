// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The 6 DLP bytes of every flit and the DLLP payloads they carry in Flit Mode: PCIe 6.0 4.2.3.4.2 (Tables 4-16..4-19, Figures
//! 4-29..4-32, pp.359-362) and 3.5 (Table 3-4, Figures 3-5..3-15, pp.279-285), L0p Link Management DLLP (Table 4-44).
//!
//! DLP0: Flit Usage[7:6], Prior Flit was Payload[5], Type of DLLP Payload[4], Replay Command[3:2], Flit Sequence Number[9:8][1:0];
//! DLP1: Flit Sequence Number[7:0]; DLP2..DLP5: the 32-bit DLLP payload, DLP2 = bits 31:24.

/// Flit bytes before CRC/FEC: 236 TLP bytes + 6 DLP bytes (the CRC covers exactly these 242).
pub const FLIT_BODY_BYTES: usize = 242;
/// Flit Sequence Number modulus used by the "mod 1023" arithmetic (values 1..=1023, 0 = IDLE only).
pub const SEQ_MOD: i32 = 1023;

/// Flit Usage (DLP0 bits 7:6, Table 4-17).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FlitUsage {
    /// 00b: IDLE Flit or NOP Flit.
    IdleOrNop,
    /// 01b: Payload Flit.
    Payload,
    /// 10b / 11b: Reserved (a flit with this value is not valid).
    Reserved(u8),
}

/// Replay Command (DLP0 bits 3:2, Table 4-17).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReplayCmd {
    /// 00b: the Flit Sequence Number is the Explicit sequence number of this flit.
    Explicit,
    /// 01b: Ack of the Flit Sequence Number (last valid flit received).
    Ack,
    /// 10b: Standard Nak: replay all unacknowledged flits.
    NakStandard,
    /// 11b: Selective Nak: replay the single flit Flit Sequence Number + 1.
    NakSelective,
}

impl ReplayCmd {
    fn bits(self) -> u8 {
        match self {
            ReplayCmd::Explicit => 0,
            ReplayCmd::Ack => 1,
            ReplayCmd::NakStandard => 2,
            ReplayCmd::NakSelective => 3,
        }
    }
    fn from_bits(b: u8) -> ReplayCmd {
        match b & 3 {
            0 => ReplayCmd::Explicit,
            1 => ReplayCmd::Ack,
            2 => ReplayCmd::NakStandard,
            _ => ReplayCmd::NakSelective,
        }
    }
    /// Ack or either Nak.
    pub fn is_ack_nak(self) -> bool {
        self != ReplayCmd::Explicit
    }
    /// Standard or Selective Nak.
    pub fn is_nak(self) -> bool {
        matches!(self, ReplayCmd::NakStandard | ReplayCmd::NakSelective)
    }
}

/// The DLP0/DLP1 control fields plus the 4 DLLP bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Dlp {
    /// Flit Usage.
    pub usage: FlitUsage,
    /// Prior Flit was Payload (bit 5).
    pub prior_payload: bool,
    /// Type of DLLP Payload (bit 4): `false` = DLLP in DLP2..5, `true` = Optimized_Update_FC or Flit_Marker.
    pub dllp_special: bool,
    /// Replay Command.
    pub replay: ReplayCmd,
    /// Flit Sequence Number (10 bits).
    pub seq: u16,
    /// DLP2..DLP5, big endian.
    pub dllp: [u8; 4],
}

/// Flit type (Table 4-16).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FlitKind {
    /// DLP0/DLP1 all zero (sequence 0, replay 00b, usage 00b).
    Idle,
    /// Usage 00b, not IDLE.
    Nop,
    /// Usage 01b.
    Payload,
}

impl Dlp {
    /// An IDLE flit's DLP: all zero, NOP2 DLLP.
    pub fn idle() -> Dlp {
        Dlp { usage: FlitUsage::IdleOrNop, prior_payload: false, dllp_special: false, replay: ReplayCmd::Explicit, seq: 0, dllp: [0; 4] }
    }

    /// Encode DLP0..DLP5.
    pub fn to_bytes(&self) -> [u8; 6] {
        let u = match self.usage {
            FlitUsage::IdleOrNop => 0,
            FlitUsage::Payload => 1,
            FlitUsage::Reserved(v) => v & 3,
        };
        [
            u << 6 | (self.prior_payload as u8) << 5 | (self.dllp_special as u8) << 4 | self.replay.bits() << 2 | (self.seq >> 8) as u8 & 3,
            self.seq as u8,
            self.dllp[0],
            self.dllp[1],
            self.dllp[2],
            self.dllp[3],
        ]
    }

    /// Decode DLP0..DLP5.
    pub fn from_bytes(b: &[u8; 6]) -> Dlp {
        Dlp {
            usage: match b[0] >> 6 {
                0 => FlitUsage::IdleOrNop,
                1 => FlitUsage::Payload,
                v => FlitUsage::Reserved(v),
            },
            prior_payload: b[0] >> 5 & 1 != 0,
            dllp_special: b[0] >> 4 & 1 != 0,
            replay: ReplayCmd::from_bits(b[0] >> 2),
            seq: ((b[0] & 3) as u16) << 8 | b[1] as u16,
            dllp: [b[2], b[3], b[4], b[5]],
        }
    }

    /// IDLE / NOP / Payload; `None` for a Reserved Flit Usage.
    pub fn kind(&self) -> Option<FlitKind> {
        match self.usage {
            FlitUsage::Reserved(_) => None,
            FlitUsage::Payload => Some(FlitKind::Payload),
            FlitUsage::IdleOrNop => {
                let b = self.to_bytes();
                if b[0] == 0 && b[1] == 0 { Some(FlitKind::Idle) } else { Some(FlitKind::Nop) }
            }
        }
    }

    /// True for an Explicit Sequence Number Flit (Payload or NOP with Replay Command 00b; IDLE excluded).
    pub fn is_explicit(&self) -> bool {
        self.replay == ReplayCmd::Explicit && self.kind() != Some(FlitKind::Idle)
    }

    /// The DLLP interpreted per DLP0 bit 4.
    pub fn dlp_payload(&self) -> DlpPayload {
        let v = u32::from_be_bytes(self.dllp);
        if !self.dllp_special {
            DlpPayload::Dllp(Dllp::decode(self.dllp))
        } else if v >> 31 == 0 {
            DlpPayload::OptUpdateFc(OptUpdateFc::from_u32(v))
        } else {
            DlpPayload::FlitMarker(FlitMarker::from_u32(v))
        }
    }
}

/// What DLP2..5 carry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DlpPayload {
    /// A regular DLLP.
    Dllp(Dllp),
    /// Optimized_Update_FC (Table 4-18).
    OptUpdateFc(OptUpdateFc),
    /// Flit_Marker (Table 4-19).
    FlitMarker(FlitMarker),
}

/// Optimized_Update_FC (Figure 4-31, Table 4-18): bit 31 = 0, VC[30:28], Shared NPH HdrFC[27:20], Shared PH HdrFC[19:12],
/// Shared PD DataFC[11:0].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OptUpdateFc {
    /// VC.
    pub vc: u8,
    /// Shared Non-Posted HdrFC (8 bits).
    pub nph: u8,
    /// Shared Posted HdrFC (8 bits).
    pub ph: u8,
    /// Shared Posted DataFC (12 bits).
    pub pd: u16,
}

impl OptUpdateFc {
    /// Encode to the 32-bit DLP2..5 value.
    pub fn to_u32(&self) -> u32 {
        (self.vc as u32 & 7) << 28 | (self.nph as u32) << 20 | (self.ph as u32) << 12 | (self.pd as u32 & 0xfff)
    }
    /// Decode (bit 31 is ignored).
    pub fn from_u32(v: u32) -> OptUpdateFc {
        OptUpdateFc { vc: (v >> 28 & 7) as u8, nph: (v >> 20) as u8, ph: (v >> 12) as u8, pd: (v & 0xfff) as u16 }
    }
}

/// Flit_Status (Table 4-19 bits 30:29).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FlitStatus {
    /// 00b: no TLP ending in this flit is nullified or poisoned.
    None,
    /// 01b: the last TLP ending in this flit is Nullified (replaces EDB).
    Nullified,
    /// 10b: the last TLP ending in this flit is Poisoned.
    Poisoned,
    /// 11b: Reserved.
    Reserved,
}

/// Flit_Marker (Figure 4-32, Table 4-19): bit 31 = 1, Flit_Status[30:29], PTM Message contained[28].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FlitMarker {
    /// Flit_Status.
    pub status: FlitStatus,
    /// This flit contains the last symbol of a non-nullified PTM Message.
    pub ptm: bool,
}

impl FlitMarker {
    /// Encode to the 32-bit DLP2..5 value.
    pub fn to_u32(&self) -> u32 {
        let s = match self.status {
            FlitStatus::None => 0,
            FlitStatus::Nullified => 1,
            FlitStatus::Poisoned => 2,
            FlitStatus::Reserved => 3,
        };
        1 << 31 | s << 29 | (self.ptm as u32) << 28
    }
    /// Decode.
    pub fn from_u32(v: u32) -> FlitMarker {
        FlitMarker {
            status: match v >> 29 & 3 {
                0 => FlitStatus::None,
                1 => FlitStatus::Nullified,
                2 => FlitStatus::Poisoned,
                _ => FlitStatus::Reserved,
            },
            ptm: v >> 28 & 1 != 0,
        }
    }
}

/// FC class of an InitFC / UpdateFC DLLP (Type[6:4]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FcClass {
    /// Posted.
    P,
    /// Non-posted.
    Np,
    /// Completion.
    Cpl,
}

impl FcClass {
    /// 0, 1, 2.
    pub fn idx(self) -> usize {
        match self {
            FcClass::P => 0,
            FcClass::Np => 1,
            FcClass::Cpl => 2,
        }
    }
    /// From 0, 1, 2.
    pub fn from_idx(i: usize) -> FcClass {
        [FcClass::P, FcClass::Np, FcClass::Cpl][i]
    }
}

/// Which FC DLLP (Table 3-4): InitFC1 `0100`/`0101`/`0110`, InitFC2 `1100`/`1101`/`1110`, UpdateFC `1000`/`1001`/`1010`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FcKind {
    /// InitFC1.
    Init1,
    /// InitFC2.
    Init2,
    /// UpdateFC.
    Update,
}

/// HdrFC / HdrScale / DataFC / DataScale of an FC DLLP (Figures 3-9..3-11: byte 1 = `HdrScale[7:6] HdrFC[7:2]`, byte 2 =
/// `HdrFC[1:0] DataScale[5:4] DataFC[11:8]`, byte 3 = `DataFC[7:0]`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct FcFields {
    /// HdrScale (2 bits).
    pub hdr_scale: u8,
    /// HdrFC (8 bits).
    pub hdr_fc: u8,
    /// DataScale (2 bits).
    pub data_scale: u8,
    /// DataFC (12 bits).
    pub data_fc: u16,
}

/// Power management DLLP (Figure 3-12).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PmDllp {
    /// 0010 0000.
    EnterL1,
    /// 0010 0001.
    EnterL23,
    /// 0010 0011.
    ActiveStateRequestL1,
    /// 0010 0100.
    RequestAck,
}

/// L0p command (Table 4-44, Byte 2 bits 3:0).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum L0pCmd {
    /// 0100b.
    Request,
    /// 0110b.
    Ack,
    /// 0111b.
    Nak,
}

/// L0p link width encodings (Table 4-44): x1 0001b, x2 0010b, x4 0100b, x8 1000b, x16 0000b.
pub fn l0p_width_code(lanes: u8) -> Option<u8> {
    match lanes {
        1 => Some(1),
        2 => Some(2),
        4 => Some(4),
        8 => Some(8),
        16 => Some(0),
        _ => None,
    }
}

/// Inverse of [`l0p_width_code`]; `None` for a Reserved encoding.
pub fn l0p_width_lanes(code: u8) -> Option<u8> {
    match code {
        1 => Some(1),
        2 => Some(2),
        4 => Some(4),
        8 => Some(8),
        0 => Some(16),
        _ => None,
    }
}

/// A Flit Mode DLLP (4 bytes, no CRC).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dllp {
    /// NOP2 (all zero, Figure 3-8; in Flit Mode the Ack encoding is NOP2).
    Nop2,
    /// NOP (0011 0001, rest arbitrary).
    Nop([u8; 3]),
    /// InitFC1 / InitFC2 / UpdateFC.
    Fc {
        /// Which of the three.
        kind: FcKind,
        /// P / NP / Cpl.
        class: FcClass,
        /// Shared (true) or Dedicated (false) Flow Control (bit 3).
        shared: bool,
        /// VC[2:0].
        vc: u8,
        /// Credit fields.
        f: FcFields,
    },
    /// Data Link Feature (Figure 3-14): byte 1 bit 7 = Feature Ack, then Feature Supported[22:0].
    Feature {
        /// Feature Ack.
        ack: bool,
        /// Feature Supported (23 bits).
        supported: u32,
    },
    /// PM DLLP.
    Pm(PmDllp),
    /// Vendor-Specific DLLP (0011 0000).
    Vendor([u8; 3]),
    /// Link Management DLLP, Link Mgmt Type 00h = L0p (Figure 3-15, Table 4-44).
    L0p {
        /// L0p.Cmd.
        cmd: L0pCmd,
        /// L0p.Priority (byte 2 bit 4; meaningful for a Request).
        priority: bool,
        /// Byte 3 bits 7:4: Response Payload (Ack / Nak: width of the request).
        resp: u8,
        /// Byte 3 bits 3:0: L0p Link Width (Request).
        width: u8,
    },
    /// Link Management DLLP with a Link Mgmt Type other than 00h or a reserved L0p.Cmd: silently ignored (Table 4-44).
    LinkMgmtIgnored,
    /// Any other (Reserved or unsupported) type: discarded without further action (3.6.2.3).
    Unknown(u8),
}

impl Dllp {
    /// Encode to DLP2..5.
    pub fn encode(&self) -> [u8; 4] {
        match *self {
            Dllp::Nop2 => [0; 4],
            Dllp::Nop(x) => [0x31, x[0], x[1], x[2]],
            Dllp::Fc { kind, class, shared, vc, f } => {
                let hi = match kind {
                    FcKind::Init1 => 0x4,
                    FcKind::Init2 => 0xc,
                    FcKind::Update => 0x8,
                } | class.idx() as u8;
                [
                    hi << 4 | (shared as u8) << 3 | (vc & 7),
                    (f.hdr_scale & 3) << 6 | f.hdr_fc >> 2,
                    (f.hdr_fc & 3) << 6 | (f.data_scale & 3) << 4 | (f.data_fc >> 8) as u8 & 0xf,
                    f.data_fc as u8,
                ]
            }
            Dllp::Feature { ack, supported } => [0x02, (ack as u8) << 7 | (supported >> 16) as u8 & 0x7f, (supported >> 8) as u8, supported as u8],
            Dllp::Pm(p) => [
                match p {
                    PmDllp::EnterL1 => 0x20,
                    PmDllp::EnterL23 => 0x21,
                    PmDllp::ActiveStateRequestL1 => 0x23,
                    PmDllp::RequestAck => 0x24,
                },
                0,
                0,
                0,
            ],
            Dllp::Vendor(b) => [0x30, b[0], b[1], b[2]],
            Dllp::L0p { cmd, priority, resp, width } => [
                0x28,
                0,
                (priority as u8) << 4
                    | match cmd {
                        L0pCmd::Request => 0x4,
                        L0pCmd::Ack => 0x6,
                        L0pCmd::Nak => 0x7,
                    },
                (resp & 0xf) << 4 | (width & 0xf),
            ],
            Dllp::LinkMgmtIgnored => [0x28, 0xff, 0, 0],
            Dllp::Unknown(t) => [t, 0, 0, 0],
        }
    }

    /// Decode DLP2..5 as a DLLP.
    pub fn decode(b: [u8; 4]) -> Dllp {
        let t = b[0];
        match t {
            0x00 => Dllp::Nop2,
            0x02 => Dllp::Feature { ack: b[1] >> 7 != 0, supported: ((b[1] & 0x7f) as u32) << 16 | (b[2] as u32) << 8 | b[3] as u32 },
            0x20 => Dllp::Pm(PmDllp::EnterL1),
            0x21 => Dllp::Pm(PmDllp::EnterL23),
            0x23 => Dllp::Pm(PmDllp::ActiveStateRequestL1),
            0x24 => Dllp::Pm(PmDllp::RequestAck),
            0x28 => {
                if b[1] != 0 {
                    return Dllp::LinkMgmtIgnored;
                }
                let cmd = match b[2] & 0xf {
                    0x4 => L0pCmd::Request,
                    0x6 => L0pCmd::Ack,
                    0x7 => L0pCmd::Nak,
                    _ => return Dllp::LinkMgmtIgnored,
                };
                Dllp::L0p { cmd, priority: b[2] >> 4 & 1 != 0, resp: b[3] >> 4, width: b[3] & 0xf }
            }
            0x30 => Dllp::Vendor([b[1], b[2], b[3]]),
            0x31 => Dllp::Nop([b[1], b[2], b[3]]),
            _ => {
                let hi = t >> 4;
                if t & 0x80 != 0 || t & 0x40 != 0 {
                    // 01xx InitFC1, 11xx InitFC2, 10xx UpdateFC; low nibble bit 3 = shared, bits 2:0 = VC
                    let (kind, cls) = match hi {
                        0x4..=0x6 => (FcKind::Init1, hi - 0x4),
                        0xc..=0xe => (FcKind::Init2, hi - 0xc),
                        0x8..=0xa => (FcKind::Update, hi - 0x8),
                        _ => return Dllp::Unknown(t),
                    };
                    return Dllp::Fc {
                        kind,
                        class: FcClass::from_idx(cls as usize),
                        shared: t >> 3 & 1 != 0,
                        vc: t & 7,
                        f: FcFields { hdr_scale: b[1] >> 6, hdr_fc: (b[1] & 0x3f) << 2 | b[2] >> 6, data_scale: b[2] >> 4 & 3, data_fc: ((b[2] & 0xf) as u16) << 8 | b[3] as u16 },
                    };
                }
                Dllp::Unknown(t)
            }
        }
    }
}

/// One flit's bytes before CRC / FEC: 236 TLP bytes and the DLP.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Flit {
    /// TLP bytes.
    pub tl: [u8; 236],
    /// DLP.
    pub dlp: Dlp,
}

impl Flit {
    /// The 242 bytes the CRC covers (TLP bytes then DLP0..5).
    pub fn to_body(&self) -> [u8; FLIT_BODY_BYTES] {
        let mut b = [0u8; FLIT_BODY_BYTES];
        b[..236].copy_from_slice(&self.tl);
        b[236..].copy_from_slice(&self.dlp.to_bytes());
        b
    }
    /// Inverse of [`Flit::to_body`].
    pub fn from_body(b: &[u8; FLIT_BODY_BYTES]) -> Flit {
        let mut tl = [0u8; 236];
        tl.copy_from_slice(&b[..236]);
        let mut d = [0u8; 6];
        d.copy_from_slice(&b[236..]);
        Flit { tl, dlp: Dlp::from_bytes(&d) }
    }
}
