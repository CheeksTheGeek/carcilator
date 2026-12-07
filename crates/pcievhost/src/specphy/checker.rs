// SPDX-License-Identifier: GPL-3.0-or-later
//! Lane-level checker of the spec-mode physical layer. It watches the pins of ONE direction (rows of 16 lanes, [`super::pins`] for
//! 8/16/32 GT/s, PAM4 level bytes for 64 GT/s), decodes them with its own receiver (own block assembly, own scrambler instances, own
//! token / flit state: it shares no state with [`super::link::SpecLink`], only the primitive tables and codecs that the known-answer
//! tests pin to the specification), and reports every rule it sees broken with a stable id.
//!
//! The rules, their citations and a negative test each are listed in `docs/ref/pcie-phy/rules.md`; [`RULES`] is the table.
#![allow(clippy::collapsible_if, clippy::type_complexity, clippy::field_reassign_with_default, clippy::manual_memcpy, clippy::needless_range_loop)]

use super::flit::{infer_os, os_interval_flits, sds_1b, Os1b};
use super::flitio::{parse_flit, Dlp, FlitError, LaneDecoder, USAGE_NOP, USAGE_PAYLOAD};
use super::os::{self, Rate};
use super::pins;
use super::scrambler::Lfsr;
use super::tsx::{TsKind, TsMsg};
use super::tokens::{self, Token, TokenError};

/// One rule of the checker.
#[derive(Clone, Copy, Debug)]
pub struct Rule {
    pub id: &'static str,
    /// Section / table / page of PCI Express Base Specification 6.0 (6.0-1.0-PUB).
    pub cite: &'static str,
    pub text: &'static str,
}

macro_rules! rules {
    ($(($id:literal, $cite:literal, $text:literal)),* $(,)?) => {
        pub const RULES: &[Rule] = &[$(Rule { id: $id, cite: $cite, text: $text }),*];
    };
}

rules![
    ("PHY-SYNC-01", "4.2.2.1 p.319", "A block starts with sync header 10b (Data) or 01b (Ordered Set); 00b / 11b are undefined"),
    ("PHY-SYNC-02", "4.2.2.1 p.320", "All lanes carry the same sync header in the same block time"),
    ("PHY-BLK-01", "4.2.2.1 p.320-321", "A data stream starts with an EIEOS block (alignment)"),
    ("PHY-BLK-02", "4.2.2.3 p.439", "SDS follows an EIEOS, a TS or (16.0 GT/s and above) a Control SKP block, never a Data Block"),
    ("PHY-BLK-03", "4.2.2.1 p.321", "No Data Block before the SDS"),
    ("PHY-EDS-01", "4.2.2.3.2 p.327", "An Ordered Set block after a Data Block needs an EDS token in the last DW of that Data Block"),
    ("PHY-EDS-02", "4.2.2.3.2 p.329", "No Data Block directly after an EDS"),
    ("PHY-EDS-03", "Table 4-4 p.322", "The EDS token is in the last DW of a Data Block"),
    ("PHY-TOK-01", "4.2.2.3.1 p.324", "STP Frame CRC and Frame Parity match the TLP Length"),
    ("PHY-TOK-02", "Table 4-4 p.322", "Token symbols are IDL, SDP, STP, EDB or EDS"),
    ("PHY-TOK-03", "Table 4-4 p.322", "EDB only directly after a TLP"),
    ("PHY-TOK-04", "4.2.2.3.2 p.329", "TLP Length is 5 DW or more and at most 1151 DW"),
    ("PHY-OS-01", "Tables 4-35..4-37 p.432", "An EIEOS block has the pattern of the data rate"),
    ("PHY-OS-02", "4.2.2.2 p.325", "An Ordered Set block is a TS1, TS2, SKP, EIOS, EIEOS, FTS or SDS"),
    ("PHY-OS-03", "Table 4-32 p.431", "An EIOS block is 16 x 66h"),
    ("PHY-SDS-01", "Tables 4-41, 4-42 p.439", "An SDS block is E1h then fifteen 55h (87h at 32 GT/s)"),
    ("PHY-SKP-01", "Tables 4-52, 4-53 pp.533-534", "A SKP OS is 8..24 symbols: 1..5 groups of four SKP symbols, then the END group"),
    ("PHY-SKP-02", "4.2.8.2 p.533", "A Standard SKP OS carries the LFSR of the lane's scrambler"),
    ("PHY-SKP-03", "4.2.8.2 pp.531-532", "A Standard SKP OS after a Data Block carries the Data Parity (8 GT/s)"),
    ("PHY-SKP-04", "4.2.8.4 pp.540-541", "SKP Ordered Sets are scheduled at most every 375 blocks"),
    ("PHY-SKP-05", "Table 4-53 p.534", "A Control SKP OS carries a valid Margin CRC and Margin Parity"),
    ("PHY-SKP-06", "4.2.8.1 p.531", "At 8b/10b a transmitted SKP OS is a COM followed by three SKP Symbols"),
    ("PHY-SKP-07", "4.2.8.4 p.540", "At 8b/10b (Link not in SRIS) a SKP OS is scheduled every 1180 to 1538 Symbol Times and sent unless a packet or Ordered Set is in progress: none is more than 1538 Symbol Times (plus the 3 of the word alignment) after the previous one"),
    ("PHY-SKP-08", "4.2.8.4 p.540, 4.2.8 p.531", "At 8b/10b (Link not in SRIS) SKP OS are not scheduled more often than every 1180 Symbol Times (accumulated ones may follow each other after a packet of maximum payload)"),
    ("PHY-TS-01", "Table 4-25 p.415", "TS1 symbols 6, 7, 8, 9[6:0] have even parity with symbol 9 bit 7"),
    ("PHY-TS-02", "Tables 4-25, 4-26 pp.412-420", "TS1/TS2 identifier symbols and DC Balance Symbols are well formed"),
    ("PHY-TS-03", "Table 4-25 p.416", "A TS1 with Equalization Control 01b has Reject Coefficient Values clear (it is only set in the phases that answer a request)"),
    ("PHY-TS-04", "Table 4-25 p.415, 4.2.2.5 p.337", "Transmitter Precoding On (TS1 symbol 7 bit 6) is clear below 32.0 GT/s"),
    ("PHY-TS-05", "Table 4-25 p.415", "Retimer Equalization Extend (TS1 symbol 7 bit 7) is clear at 8.0 GT/s"),
    ("PHY-EQ-01", "4.2.7.4.2 pp.490-502", "Equalization Control steps 00b, 01b, 10b, 11b, 00b: a TS1 stream never skips a phase or goes back"),
    ("PHY-SDS-02", "4.2.7.4.5 p.512", "At 16.0 GT/s and above (non-flit) the SDS directly follows a Control SKP OS"),
    ("PHY-EI-01", "4.2.5.3 p.433, 4.2.7.4.3 p.502", "A Data Stream or training sequence ends with an EIOS before the lane goes to electrical idle"),
    ("PHY6-OS-01", "Table 4-38 p.432", "An EIEOS at 64 GT/s is 8 x 00h then 8 x FFh"),
    ("PHY6-OS-02", "Table 4-43 p.439-440", "The SDS at 64 GT/s is B1h C6h C6h C6h repeated, sent twice back to back"),
    ("PHY6-SKP-01", "4.2.3.4.5 p.391", "A Control SKP OS follows the SDS sequence"),
    ("PHY6-SKP-02", "4.2.3.4.5 Table 4-21 p.392", "OS insertion interval of Table 4-21 is not exceeded"),
    ("PHY6-SKP-03", "Table 4-54 p.536", "A 1b/1b Control SKP OS: 24 B F0 0F pattern, SKP_END, 8 B payload"),
    ("PHY6-FLT-01", "4.2.3.4.3 pp.384-385", "The flit 8-byte CRC is valid after FEC correction"),
    ("PHY6-FLT-02", "4.2.3.4.4 pp.385-387", "No FEC group reports an uncorrectable pattern"),
    ("PHY6-DLP-01", "Table 4-16 p.360", "An IDLE flit has all-zero DLP0/DLP1 (usage 00b, sequence number 0, replay command 00b)"),
    ("PHY6-DLP-02", "Table 4-16 p.360", "A Payload flit with Replay Command 00b has a non-zero Flit Sequence Number"),
    ("PHY6-DLP-03", "Table 4-17 p.360", "Flit Usage 10b / 11b is reserved"),
    ("PHY6-DLP-04", "Table 4-16 p.360", "No IDLE flit after the first valid non-IDLE flit"),
    ("PHY6-SKP-04", "Table 4-55 p.539, Fig 4-57 p.537", "The PHY Payload of a Control SKP OS repeats its header bits (type, port, retimer parities) in all four 16-bit groups and carries the 24-bit payload twice"),
    ("PHY6-SKP-05", "Table 4-55 p.539, Fig 4-58 p.538", "A LFSR PHY Payload carries the lane's LFSR[22:0] and its even parity"),
    ("PHY6-SKP-06", "Table 4-55 p.539", "The Port Parity bit is the even parity of the data bits sent on the lane since the previous SKP OS (the retimer parity bits copy it when no retimer is present)"),
    ("PHY6-TS-01", "4.2.5.1 p.426", "A 1b/1b TS0 / TS1 / TS2 repeats symbols 0..6 in symbols 8..14"),
    ("PHY6-TS-02", "Tables 4-28, 4-29 pp.425-426", "TS symbol 7 (15) is the byte-level even parity of symbols 0..6 (8..14) unless it is a DC Balance Symbol"),
    ("PHY6-TS-03", "4.2.3.1.2 p.343", "The scrambled symbols of a TS0 use only the NRZ levels 0 and 3 (units 00b and 10b)"),
    ("PHY6-EQ-01", "Table 4-51 p.489", "At 64.0 GT/s Equalization Control 01b is carried by TS0, not TS1 (phases 0 and 1 use TS0)"),
    ("PHY6-EQ-02", "4.2.7.4.2 pp.490-502", "Equalization Control steps 00b, 01b, 10b, 11b, 00b across the TS0 / TS1 of one lane at 64.0 GT/s"),
    ("PHY6-EI-01", "4.2.5.3 p.433", "The 1b/1b stream ends with an EIOS before electrical idle"),
    ("PHY-WID-01", "6.0 4.2.5.11 p.441; Base 5.0 4.2.4.11 p.310", "A Link is x1, x2, x4, x8 or x16 wide; x12 (and x32) exist only in Base 5.0 and earlier, so a x12 wire is flagged unless the checker was told it checks a pre-6.0 Link (`allow_x12`; the 64 GT/s checker takes widths 1, 2, 4, 8, 16 only)"),
    ("PHY-LBK-01", "4.2.7.10.1 p.524, Table 4-25 p.414", "A TS1 sent in Loopback.Entry has the Loopback bit (symbol 5 bit 2) asserted"),
    ("PHY-LBK-02", "4.2.7.10.1 pp.522-523", "A Loopback Lead that is about to change the data rate sends 16 consecutive TS1 (Loopback bit asserted) before the EIOS that starts the electrical idle"),
    ("PHY-LBK-03", "4.2.7.10.2 p.527, 4.2.7.10.3 p.528", "A Loopback Lead sends no EIOS as data in Loopback.Active; at Loopback.Exit it sends eight consecutive EIOS (a Port that supports more than 2.5 GT/s)"),
    ("PHY-LBK-05", "4.2.7.10.1 pp.522-524", "A Loopback Lead directed to the Lane under test procedure sends the 16 consecutive TS1 before the EIOSQ of its rate change to 32.0 / 64.0 GT/s with Enhanced Link Behavior Control 01b"),
    ("PHY-LBK-06", "4.2.7.10.1 p.524", "The TS1 sent in a Loopback.Entry entered from Recovery.Equalization have the Equalization Control field 00b"),
    ("PHY-LBK-04", "4.2.7.10.1 pp.522-523, 4.2.7.10.3 p.528", "After the EIOS of a Loopback Lead's rate change the Lane stays in electrical idle for 1 ms, after the eight EIOS of Loopback.Exit for 2 ms"),
    ("PHY-LBK-07", "4.2.7.10.2 p.527, 4.2.7.10.1 p.525", "A Loopback Follower that entered Loopback.Active from Recovery.Equalization with transmit_modified_compliance_pattern_in_loopback = 0b keeps the Lanes that are not under test in Electrical Idle (`trainnode.rs`, checked on the Follower's pins)"),
    ("PHY-LBK-08", "4.2.7.10.2 p.527, 4.2.7.10.1 p.525", "With transmit_modified_compliance_pattern_in_loopback = 1b (the Lead's TS1 carried Transmit Modified Compliance Pattern in Loopback) those Lanes transmit the Modified Compliance Pattern (the pattern itself is checked by `PHY-CMP-*`) and are not idle (`trainnode.rs`)"),
    ("PHY-CMP-01", "4.2.11 pp.545-546", "Blocks 1..3 of the 128b/130b Compliance Pattern (64 ones and 64 zeros; the two lane / preset tables by Lane number modulo 8) and their sync header 01b"),
    ("PHY-CMP-02", "4.2.11 p.545", "Symbol 7 of blocks 2 and 3 of the Compliance Pattern is {P, ~P} with the same preset 0..10 in both blocks"),
    ("PHY-CMP-03", "4.2.11 p.546, 4.2.12 p.547", "The block sequence of the 128b/130b Compliance Pattern (36 blocks, 37 at 32.0 GT/s: three blocks, an EIEOSQ, 32 Data Blocks) and Modified Compliance Pattern (EIEOSQ, 256 Data Blocks, 255 x SKP OS + 256 Data Blocks)"),
    ("PHY-CMP-04", "4.2.11 p.546", "The Data Blocks of a compliance pattern carry the scrambler output of idle (00h) Symbols, the LFSR initialised by the EIEOS"),
    ("PHY-CMP-05", "4.2.12 p.547, Table 4-52 p.533", "A SKP OS of the Modified Compliance Pattern is SKP symbols, SKP_END, then AAh, Error_Status, ~Error_Status"),
    ("PHY-CMP-06", "4.2.13 p.548", "The Jitter Measurement Pattern on a Lane is Ordered Set blocks of 16 Symbols 55h"),
    ("PHY-CMP-07", "4.2.9 pp.542-543, 4.2.10 pp.543-544", "The 8b/10b Compliance and Modified Compliance Pattern: K28.5 D21.5 K28.5 D10.2 (ERR ERR K28.5 K28.5), every eighth Lane delayed in its slot"),
    ("PHY-CMP-08", "4.2.10 p.543", "The two error status Symbols of a Modified Compliance Sequence are identical"),
    ("PHY6-CMP-01", "4.2.14 pp.548-549, 4.2.15 p.549", "The 1b/1b Compliance Pattern (137 blocks: level 3, level 0, two toggle blocks, the two per-lane blocks, EIEOS, 64 idle blocks, level 2, level 1, 64 idle blocks) and Modified Compliance Pattern (EIEOS, 256 idle blocks, 255 x SKP OS + 256 idle blocks)"),
    ("PHY6-CMP-02", "4.2.16 p.549, 4.2.17 p.550", "The Jitter Measurement Pattern (52 UI) and the High / Low Swing Toggle Pattern on the Lanes they are on"),
    ("PHY-RT-01", "Table 4-26 pp.419-420", "Retimer Present / Two Retimers Present (TS2 symbol 5 bits 4, 5) are reserved at 8.0 GT/s and above and clear"),
    ("PHY-RT-02", "4.2.5.1 p.410, 4.3.7.2 p.588", "Retimer Equalization Extend (TS1 symbol 7 bit 7) is clear in the TS1 of a Downstream or Upstream Port at 16.0 GT/s and above: only a Retimer sets it"),
    ("PHY-RT-03", "4.3.6.7 p.578, Table 4-26 p.419", "A Retimer's TS2 at 2.5 GT/s has Retimer Present set, and Two Retimers Present only together with it"),
    ("PHY-RT-04", "Table 4-26 p.419, 4.3.6.7 p.578", "The TS2 of a Downstream or Upstream Port at 2.5 GT/s has Retimer Present and Two Retimers Present clear: only a Retimer sets them"),
    ("PHY6-L0P-01", "4.2.6.7 p.447, 4.2.3.4.5 p.391", "L0p down-size: the lanes being turned off, a contiguous set at the top of the Link, send an EIOS in place of the SKP OS that the other lanes send in the same block time"),
    ("PHY6-L0P-02", "4.2.6.7 pp.445-447", "L0p widths are x1, x2, x4, x8, x16 and at least one lane stays active in each direction"),
    ("PHY6-L0P-03", "4.2.6.7 pp.445-446", "A lane turned off is in electrical idle (not driven with silent symbols) until it is activated again"),
    ("PHY6-L0P-04", "4.2.6.7 p.446, Table 8-7", "A lane that goes to electrical idle for L0p stays idle for at least TTX-IDLE-MIN (20 ns)"),
    ("PHY6-L0P-05", "4.2.6.7 p.447", "A lane being activated sends an EIEOS, then TS1, then TS2 (never TS1 after TS2), then the SDS, with its SKP OS in step with the active lanes"),
    ("PHY6-L0P-06", "4.2.6.7 p.447, 4.2.3.4.5 p.391", "The SDS of the lanes being activated is immediately followed by the SKP OS across the wider Link; the wider Link is x2, x4, x8 or x16"),
    ("PHY6-L0P-10", "4.2.3.2 pp.349-350, 4.2.6.7 p.447", "1b/1b L0p down-size: the lanes that send an EIOS where the others send the 40-symbol Control SKP OS are a contiguous set at the top of the Link, the others all send the SKP OS"),
    ("PHY6-L0P-11", "4.2.5.3 p.433, Table 4-33", "The EIOS a lane being turned off sends at 64.0 GT/s is the 16-symbol 1b/1b EIOS (symbols 0Fh F0h repeated)"),
    ("PHY6-L0P-12", "4.2.6.7 p.447, Table 4-43", "1b/1b: the SDS of a lane being activated is the pair of Table 4-43 (two back-to-back 16-symbol sets) and is followed by nothing but the Control SKP OS"),
    ("PHY6-TS-04", "Table 4-28 p.425", "A 1b/1b TS1 / TS2 Data Rate Identifier (symbol 5) has bit 0 clear and a defined Supported Link Speeds encoding"),
    ("PHY6-TS-05", "Table 4-28 p.425", "A 1b/1b TS1 / TS2 Training Control (symbol 6) is one of the defined codes 0000b, 0001b, 0010b, 0100b, 0101b, 0110b, 1000b, 1100b with bits 7:4 clear"),
    ("PHY6-TS-06", "Table 4-28 pp.423-424, 4.2.7.4.4 p.503", "Symbol 1 of a 1b/1b TS2 is PAD (F7h) or Equalization Byte 0 with the reserved bits 2:0 clear"),
];

/// Is `id` a rule of [`RULES`]?
pub fn is_rule(id: &str) -> bool {
    RULES.iter().any(|r| r.id == id)
}

/// A rule seen broken.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Violation {
    pub id: &'static str,
    /// The clock (row index) at which the checker noticed it.
    pub clock: u64,
    pub detail: String,
}

type Row = [u16; 16];

// =================================================================================================================
// 8.0 / 16.0 / 32.0 GT/s
// =================================================================================================================

#[derive(Clone, Debug)]
enum Tok {
    Start(Vec<u8>),
    Tlp(usize),
    Dllp(usize),
    AfterTlp(Vec<u8>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Prev {
    None,
    Eieos,
    Ts,
    Sds,
    Skp,
    OtherOs,
    Data { eds: bool },
}

/// What a checker decoded (so that a silent checker can be told from a checker that saw nothing).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct OsStats {
    /// TS1 (128b/130b) or TS1 / TS0 (1b/1b) by Equalization Control value.
    pub ts1_ec: [u64; 4],
    pub ts0_ec: [u64; 4],
    pub ts2: u64,
    /// EQ TS2 (symbol 7 bit 7 / 1b/1b EQ byte).
    pub eq_ts2: u64,
    pub eieos: u64,
    pub sds: u64,
    pub skp_std: u64,
    pub skp_ctl: u64,
    pub eios: u64,
    /// TS1 with Transmitter Precoding On, TS1 with Reject Coefficient Values set, TS2 with speed_change.
    pub precode_on: u64,
    pub reject: u64,
    pub ts2_sc: u64,
}

impl OsStats {
    pub fn add(&mut self, o: &OsStats) {
        for i in 0..4 {
            self.ts1_ec[i] += o.ts1_ec[i];
            self.ts0_ec[i] += o.ts0_ec[i];
        }
        self.ts2 += o.ts2;
        self.eq_ts2 += o.eq_ts2;
        self.eieos += o.eieos;
        self.sds += o.sds;
        self.skp_std += o.skp_std;
        self.skp_ctl += o.skp_ctl;
        self.eios += o.eios;
        self.precode_on += o.precode_on;
        self.reject += o.reject;
        self.ts2_sc += o.ts2_sc;
    }

    fn ts(&mut self, t: &TsMsg) {
        match t.kind {
            TsKind::Ts1 => {
                self.ts1_ec[(t.ec & 3) as usize] += 1;
                self.precode_on += u64::from(t.precode_on);
                self.reject += u64::from(t.reject);
            }
            TsKind::Ts0 => self.ts0_ec[(t.ec & 3) as usize] += 1,
            TsKind::Ts2 => {
                self.ts2 += 1;
                self.eq_ts2 += u64::from(t.eq_ts);
                self.ts2_sc += u64::from(t.rate_id & 0x80 != 0);
            }
        }
    }
}

/// The Loopback rules of a Lead's transmit pins, shared by the 8b/10b, 128b/130b and 1b/1b checkers (4.2.7.10). In Loopback a Lead is exempt from
/// the SDS / EDS / framing-token rules (4.2.2.6 p.340): the checkers drop those in loopback mode and call this instead.
#[derive(Clone, Debug)]
pub struct LbState {
    pub lead: bool,
    data_seen: bool,
    ts_run: u32,
    eios_run: u32,
    chain: bool,
    /// The electrical idle that follows: minimum picoseconds (None: no rule), and what has elapsed.
    ei_min_ps: Option<u64>,
    ei_ps: u64,
    in_ei: bool,
    /// The Lane under test procedure is part of this Loopback (4.2.7.10.1 pp.522-526): the TS1 before a rate change carry Enhanced Link Behavior Control 01b
    /// (consecutive ones counted in `elbc_run`), and the TS1 of a Loopback.Entry entered from Recovery.Equalization have Equalization Control 00b.
    lut: bool,
    from_eq: bool,
    elbc_run: u32,
}

impl LbState {
    pub fn new(lead: bool) -> LbState {
        LbState { lead, data_seen: false, ts_run: 0, eios_run: 0, chain: false, ei_min_ps: None, ei_ps: 0, in_ei: false, lut: false, from_eq: false, elbc_run: 0 }
    }

    /// A block / set that is neither EIOS: ends a chain of EIOS.
    fn end_chain(&mut self, out: &mut Vec<&'static str>) {
        if self.chain && self.lead && self.data_seen && self.eios_run < 8 {
            out.push("PHY-LBK-03");
        }
        if self.chain {
            self.ei_min_ps = None;
        }
        self.chain = false;
        self.eios_run = 0;
    }

    fn no_ei_yet(&mut self, out: &mut Vec<&'static str>) {
        if self.in_ei {
            self.in_ei = false;
            if let Some(m) = self.ei_min_ps.take() {
                if self.ei_ps < m {
                    out.push("PHY-LBK-04");
                }
            }
            self.ei_ps = 0;
        }
    }

    /// The Lane under test procedure applies (`lut`) / Loopback.Entry was entered from Recovery.Equalization (`from_eq`).
    pub fn set_lut(&mut self, lut: bool, from_eq: bool) {
        self.lut = lut;
        self.from_eq = from_eq;
    }

    /// A TS1 / TS2 with its Training Control byte (symbol 5) and Equalization Control: [`LbState::ts`] and the Lane under test rules `PHY-LBK-05`, `PHY-LBK-06`.
    pub fn ts_t(&mut self, ts1: bool, ctl: u8, ec: u8) -> Vec<&'static str> {
        let mut o = self.ts(ts1, ctl & 0x04 != 0);
        if ts1 && ctl & 0x04 != 0 && ctl & 0xC0 == 0x40 {
            self.elbc_run += 1;
        } else if ts1 {
            self.elbc_run = 0;
        }
        if self.from_eq && ts1 && ec != 0 {
            o.push("PHY-LBK-06");
        }
        o
    }

    /// A TS1 / TS2 (`loopback`: its Loopback bit).
    pub fn ts(&mut self, ts1: bool, loopback: bool) -> Vec<&'static str> {
        let mut o = vec![];
        self.no_ei_yet(&mut o);
        self.end_chain(&mut o);
        if ts1 {
            if !loopback && !self.data_seen {
                o.push("PHY-LBK-01");
            }
            self.ts_run += 1;
        } else {
            self.ts_run = 0;
        }
        o
    }

    /// Any other Ordered Set (SDS, SKP and EIEOS do not break a run of TS1: EIEOS and SKP are sent between them).
    pub fn other_os(&mut self, breaks_run: bool) -> Vec<&'static str> {
        let mut o = vec![];
        self.no_ei_yet(&mut o);
        self.end_chain(&mut o);
        if breaks_run {
            self.ts_run = 0;
        }
        o
    }

    pub fn data(&mut self) -> Vec<&'static str> {
        let mut o = vec![];
        self.no_ei_yet(&mut o);
        self.end_chain(&mut o);
        self.data_seen = true;
        self.ts_run = 0;
        o
    }

    pub fn eios(&mut self) -> Vec<&'static str> {
        let mut o = vec![];
        self.no_ei_yet(&mut o);
        if self.lead && !self.data_seen && !self.chain && self.ts_run < 16 {
            o.push("PHY-LBK-02");
        }
        if self.lead && self.lut && !self.data_seen && !self.chain && self.ts_run >= 16 && self.elbc_run < 16 {
            o.push("PHY-LBK-05");
        }
        self.chain = true;
        self.eios_run += 1;
        // the idle that follows: 2 ms after Loopback.Exit (data was sent), 1 ms after a rate change
        self.ei_min_ps = if self.lead { Some(if self.data_seen { 2_000_000_000 } else { 1_000_000_000 }) } else { None };
        self.ei_ps = 0;
        o
    }

    /// One row of electrical idle of `sym_ps` picoseconds; the stream ended.
    pub fn idle(&mut self, sym_ps: u64) -> Vec<&'static str> {
        let mut o = vec![];
        if !self.in_ei {
            self.in_ei = true;
            self.end_chain_keep_ei(&mut o);
        }
        self.ei_ps += sym_ps;
        o
    }

    fn end_chain_keep_ei(&mut self, out: &mut Vec<&'static str>) {
        let m = self.ei_min_ps;
        self.end_chain(out);
        self.ei_min_ps = m;
    }
}

fn comp128_per(rate_ix: u8) -> u32 {
    super::compl::comp128_period(rate_ix)
}

/// A lane above the active width (L0p): its block assembly and the activation sequence seen so far.
#[derive(Clone, Debug, Default)]
struct Act {
    cur: Option<(u8, Vec<u8>)>,
    /// 0 nothing yet, 1 EIEOS seen, 2 TS1 seen, 3 TS2 seen, 4 SDS seen, 5 SKP after the SDS.
    st: u8,
    /// A block started this row (a SKP OS ends at the next header).
    sds_lane: bool,
    /// The scrambler state the lane's joining SKP OS carried.
    lfsr: Option<u32>,
}

/// One row of a 1b/1b lane (8 UI at 64 GT/s, 125 ps) and the minimum electrical idle time of an L0p lane (TTX-IDLE-MIN, 20 ns, Table 8-7).
const ROW_PS: u64 = 125;
const TTX_IDLE_MIN_PS: u64 = 20_000;

/// A lane above the active width at 1b/1b (L0p): its symbols since the lane started and the activation sequence seen so far.
#[derive(Clone, Debug, Default)]
struct Act64 {
    buf: Vec<u8>,
    /// 0 nothing yet, 1 EIEOS seen, 2 TS1 seen, 3 TS2 seen, 4 SDS seen, 5 SKP after the SDS.
    st: u8,
    /// SDS units seen (the 1b/1b SDS is sent twice).
    sds: u8,
    /// The lane left electrical idle (its minimum idle time was checked).
    begun: bool,
}

/// The 128b/130b checker.
pub struct Checker128 {
    w: usize,
    rate: Rate,
    precode: bool,
    clk: u64,
    cur: Vec<Option<(u8, Vec<u8>)>>,
    done: Vec<Option<(u8, Vec<u8>)>>,
    lfsr: Vec<Lfsr>,
    parity: Vec<u8>,
    active: bool,
    prev: Prev,
    tok: Tok,
    blocks_since_skp: u32,
    sds_seen: bool,
    last_ec: Option<u8>,
    flit: bool,
    flbuf: Vec<Vec<u8>>,
    saw_non_idle: bool,
    x12_ok: bool,
    rev: crate::specrev::RevFilter,
    width_checked: bool,
    lb: Option<LbState>,
    cmp: Option<CmpState>,
    last_eios: bool,
    retimer_port: bool,
    /// L0p: the physical width, the lanes above `w` (turned off or being activated), the joint SKP OS awaited, idle time per lane.
    phys: usize,
    act: Vec<Act>,
    /// The blocks of the lanes being activated by an L0p up-size, as they were seen: (lane, row of the block's first symbol, kind: E EIEOS, 1 TS1, 2 TS2,
    /// S SDS, K SKP OS, D Data Block, ? other). The input of the two-direction handshake rules of `l0plink.rs`.
    pub act_log: Vec<(usize, u64, char)>,
    off: Vec<bool>,
    ei_ps: Vec<u64>,
    lfsr_unknown: Vec<bool>,
    pub flits: u64,
    pub violations: Vec<Violation>,
    pub blocks: u64,
    pub stats: OsStats,
}

/// Polling.Compliance state of a checker: the pattern, which lanes send a special pattern, the block index and the preset each lane announced.
#[derive(Clone, Debug)]
struct CmpState {
    modified: bool,
    special: Option<(super::compl::Pat, Option<u8>)>,
    i: u32,
    preset: Vec<Option<u8>>,
}

impl Checker128 {
    /// `w` lanes, data rate `rate`; `precode`: the transmitter precodes (32 GT/s, negotiated through the EQ TS).
    pub fn new(w: usize, rate: Rate, precode: bool) -> Self {
        Checker128 {
            w,
            rate,
            precode,
            clk: 0,
            cur: vec![None; w],
            done: vec![None; w],
            lfsr: (0..w).map(Lfsr::new).collect(),
            parity: vec![0; w],
            active: false,
            prev: Prev::None,
            tok: Tok::Start(vec![]),
            blocks_since_skp: 0,
            sds_seen: false,
            last_ec: None,
            flit: false,
            flbuf: vec![vec![]; w],
            saw_non_idle: false,
            x12_ok: false,
            rev: crate::specrev::RevFilter::default(),
            width_checked: false,
            lb: None,
            cmp: None,
            last_eios: false,
            retimer_port: false,
            phys: w,
            act: vec![Act::default(); w],
            act_log: Vec::new(),
            off: vec![false; w],
            ei_ps: vec![0; w],
            lfsr_unknown: vec![false; w],
            flits: 0,
            violations: vec![],
            blocks: 0,
            stats: OsStats::default(),
        }
    }

    /// These are the transmit pins of a Retimer Pseudo Port: it may set Retimer Equalization Extend (4.3.7.2).
    pub fn with_retimer_port(mut self) -> Self {
        self.retimer_port = true;
        self
    }

    /// Check a Polling.Compliance pattern from the first block on (4.2.11 .. 4.2.13): `modified` the Modified Compliance Pattern, `special` the
    /// Jitter Measurement Pattern lanes (Jitter on lane `n` and `n + 8`, `None`: all lanes).
    pub fn with_compliance(mut self, modified: bool, special: Option<(super::compl::Pat, Option<u8>)>) -> Self {
        let w = self.w;
        self.cmp = Some(CmpState { modified, special, i: 0, preset: vec![None; w] });
        self
    }

    /// Check the transmit pins of a Loopback Lead (`lead`) or the Entry of a Follower: the SDS / EDS / token rules are dropped (4.2.2.6 p.340) and the
    /// PHY-LBK rules apply.
    pub fn with_loopback(mut self, lead: bool) -> Self {
        self.lb = Some(LbState::new(lead));
        self
    }

    /// Tell the Loopback rules about the Lane under test procedure (see [`LbState::set_lut`]).
    pub fn lb_flags(&mut self, lut: bool, from_eq: bool) {
        if let Some(lb) = self.lb.as_mut() {
            lb.set_lut(lut, from_eq);
        }
    }

    /// The Port became a Loopback Lead / Follower in the middle of a stream (entered from Recovery with the Link up: no electrical idle, no rate change).
    pub fn set_loopback(&mut self, lead: bool) {
        self.lb = Some(LbState::new(lead));
    }

    fn lbv(&mut self, ids: Vec<&'static str>) {
        for id in ids {
            self.v(id, "Loopback".into());
        }
    }

    /// A Loopback Follower retransmits what it receives and is not checked: forget the open stream without a violation.
    pub fn restart(&mut self) {
        self.reset_stream();
    }

    /// L0p: the width the Data Stream is on (lanes above it are off or being activated).
    pub fn active_width(&self) -> usize {
        self.w
    }

    /// Change the width the Data Stream is checked on (lanes above are the L0p lanes; growing takes lanes back whose scrambler is learned from their SKP OS).
    pub fn set_active_width(&mut self, aw: usize) {
        let old = self.w;
        if aw == old {
            return;
        }
        if aw < old {
            for l in aw..old {
                self.off[l] = true;
                self.ei_ps[l] = 0;
            }
            self.cur.truncate(aw);
            self.done.truncate(aw);
            self.lfsr.truncate(aw);
            self.parity.truncate(aw);
        } else {
            for l in old..aw {
                self.off[l] = false;
                self.cur.push(self.act[l].cur.take());
                self.done.push(None);
                let mut lf = Lfsr::new(l);
                self.lfsr_unknown[l] = true;
                if let Some(v) = self.act[l].lfsr.take() {
                    lf.state = v;
                    self.lfsr_unknown[l] = false;
                }
                self.lfsr.push(lf);
                self.parity.push(0);
                self.act[l] = Act::default();
            }
        }
        self.w = aw;
        self.flbuf = vec![vec![]; aw];
    }

    /// One clock of the pins with the electrical idle mask of the lanes (L0p: lanes above the active width are idle or being activated).
    pub fn clock_masked(&mut self, row: &Row, mask: u16) {
        let sym_ps = match self.rate {
            Rate::G3 => 1000,
            Rate::G4 => 500,
            _ => 250,
        };
        for l in self.w..self.phys {
            let idle = (mask >> l) & 1 != 0;
            if idle {
                self.ei_ps[l] += sym_ps;
                continue;
            }
            if self.off[l] && self.ei_ps[l] > 0 && self.act[l].cur.is_none() && row[l] != 0 {
                // the lane starts again after its idle
                if self.ei_ps[l] < 20_000 {
                    self.v("PHY6-L0P-04", format!("lane {l}: {} ps of electrical idle", self.ei_ps[l]));
                }
            }
            if self.off[l] && row[l] == 0 && self.act[l].cur.is_none() {
                // a lane turned off that is not idle but sends nothing
                self.v("PHY6-L0P-03", format!("lane {l}: not in electrical idle"));
            }
            if row[l] != 0 || self.act[l].cur.is_some() {
                self.ei_ps[l] = self.ei_ps[l].max(1);
                self.act_row(l, row[l]);
            }
        }
        self.clock(row);
        self.check_join();
    }

    /// One row of a lane above the active width.
    fn act_row(&mut self, l: usize, pin: u16) {
        let skp = self.rate.skp_symbol();
        let (hdr, b) = pins::unpack(pin);
        if hdr != 0 {
            if let Some(c) = self.act[l].cur.take() {
                self.act_block(l, c);
            }
            self.act[l].cur = Some((hdr, vec![b]));
        } else if let Some(c) = self.act[l].cur.as_mut() {
            c.1.push(b);
        }
        if let Some(c) = &self.act[l].cur {
            let is_skp = c.0 == 1 && c.1.first() == Some(&skp);
            if !is_skp && c.1.len() == 16 {
                let c = self.act[l].cur.take().unwrap();
                self.act_block(l, c);
            }
        }
    }

    /// A block of a lane being activated (4.2.6.7 p.447): EIEOS, TS1, TS2, SDS, then the SKP OS.
    fn act_block(&mut self, l: usize, c: (u8, Vec<u8>)) {
        let first = c.1[0];
        let kind = if c.0 != 1 {
            'D'
        } else if first == 0x00 {
            'E'
        } else if first == os::TS1_ID {
            '1'
        } else if first == os::TS2_ID {
            '2'
        } else if first == 0xE1 {
            'S'
        } else if first == self.rate.skp_symbol() {
            'K'
        } else {
            '?'
        };
        let st = self.act[l].st;
        // the block ended `len` rows ago (a SKP OS is of any length, the others 16 symbols)
        self.act_log.push((l, self.clk.saturating_sub(c.1.len() as u64), kind));
        let bad = match (st, kind) {
            (0, 'E') => false,
            (0, _) => true,
            (1 | 2, 'E') | (1, '1') | (2, '1') | (2, '2') | (3, '2') | (3, 'E') | (3, 'S') => false,
            (_, 'K') if st != 4 => false,
            (4, 'K') => false,
            (4, _) => false,
            _ => true,
        };
        if bad {
            self.v("PHY6-L0P-05", format!("lane {l}: block '{kind}' after state {st}"));
        }
        if st == 4 && kind != 'K' {
            self.v("PHY6-L0P-06", format!("lane {l}: block '{kind}' after the SDS, a SKP OS is due"));
        }
        if kind == 'K' && st == 4 && c.1.len() >= 8 {
            // the joining SKP OS carries the lane's scrambler (Table 4-52): the SKP_END group is the last four symbols
            let g = c.1.len() - 4;
            if c.1[g] == os::SKP_END {
                self.act[l].lfsr = Some(((c.1[g + 1] as u32 & 0x7F) << 16) | ((c.1[g + 2] as u32) << 8) | c.1[g + 3] as u32);
            }
        }
        let a = &mut self.act[l];
        a.st = match (st, kind) {
            (_, 'E') if st == 0 => 1,
            (1, '1') | (2, '1') => 2,
            (2, '2') | (3, '2') => 3,
            (3, 'S') => 4,
            (4, 'K') => 5,
            (s, _) => s,
        };
        if kind == 'S' {
            a.sds_lane = true;
        }
    }

    /// The SKP OS across the wider Link ends the activation: every lane being activated has sent its SDS and a SKP OS.
    fn check_join(&mut self) {
        let wide: Vec<usize> = (self.w..self.phys).filter(|&l| self.act[l].st == 5).collect();
        if wide.is_empty() {
            return;
        }
        let to = wide.iter().max().copied().unwrap() + 1;
        let all = (self.w..to).all(|l| self.act[l].st == 5);
        if !all {
            return;
        }
        if !matches!(to, 2 | 4 | 8 | 16) {
            self.v("PHY6-L0P-06", format!("the wider Link is x{to}"));
        }
        self.set_active_width(to);
    }

    /// The Link is a pre-6.0 one: x12 is a legal width (Base 5.0 4.2.4.11 p.310; Base 6.0 4.2.5.11 p.441 lists x1, x2, x4, x8, x16 only).
    pub fn allow_x12(mut self) -> Self {
        self.x12_ok = true;
        self
    }

    /// Flit Mode negotiated: the Data Stream starts with the SDS and a Control SKP OS follows it (4.2.7.4.5).
    pub fn with_flit(mut self, flit: bool) -> Self {
        self.flit = flit;
        self
    }

    fn v(&mut self, id: &'static str, detail: String) {
        debug_assert!(is_rule(id), "{id}");
        self.violations.push(Violation { id, clock: self.clk, detail });
    }

    /// Check against Base Specification revision `f.rev` (default 6.0: every rule, the behaviour before the setting existed). A rule that
    /// did not exist at the revision is not reported ([`Self::ids`], [`Self::reported`]); the raw `violations` stay complete.
    pub fn with_spec_rev(mut self, f: crate::specrev::RevFilter) -> Self {
        self.rev = f;
        self
    }

    /// The violations that exist at the checker's revision.
    pub fn reported(&self) -> Vec<&Violation> {
        self.violations.iter().filter(|x| self.rev.keeps(x.id)).collect()
    }

    /// The set of rule ids seen (sorted, unique) at the checker's revision.
    pub fn ids(&self) -> Vec<&'static str> {
        self.ids_at(self.rev)
    }

    /// The same at another revision (the rule table of the checker's own filter).
    pub fn ids_at(&self, f: crate::specrev::RevFilter) -> Vec<&'static str> {
        let mut v: Vec<_> = self.violations.iter().map(|x| x.id).filter(|id| f.keeps(id)).collect();
        v.sort_unstable();
        v.dedup();
        v
    }

    /// The lane went to electrical idle: a stream that is still open did not end with an EIOS (PHY-EI-01); the next block must start a
    /// new stream.
    pub fn idle(&mut self) {
        if let Some(c) = self.cmp.as_mut() {
            c.i = 0;
            c.preset = vec![None; self.w];
            self.reset_stream();
            return;
        }
        if self.lb.is_some() {
            // symbol time at the rate (UI of 125 / 62.5 / 31.25 ps)
            let sym_ps = match self.rate {
                Rate::G3 => 1000,
                Rate::G4 => 500,
                _ => 250,
            };
            let ids = self.lb.as_mut().map(|l| l.idle(sym_ps)).unwrap_or_default();
            self.lbv(ids);
            // electrical idle after an EIOS (or a Follower's echo that was dropped): not an unterminated stream
            self.reset_stream();
            return;
        }
        if self.active {
            self.v("PHY-EI-01", "electrical idle without an EIOS".into());
        }
        self.reset_stream();
    }

    /// The Equalization Control chain starts again (a Retimer's Pseudo Port switched between Forwarding and Execution mode: 4.3.5 lets the stream change over between two
    /// Ordered Sets, so the chain of the previous mode is not the chain of the next one).
    pub fn eq_restart(&mut self) {
        self.last_ec = None;
    }

    fn reset_stream(&mut self) {
        self.last_ec = None;
        self.flbuf = vec![vec![]; self.w];
        self.saw_non_idle = false;
        self.active = false;
        self.cur = vec![None; self.w];
        self.done = vec![None; self.w];
        self.prev = Prev::None;
        self.sds_seen = false;
        self.tok = Tok::Start(vec![]);
        self.blocks_since_skp = 0;
    }

    /// One clock of wire pins.
    pub fn clock(&mut self, row: &Row) {
        self.clk += 1;
        if !self.width_checked {
            self.width_checked = true;
            if !matches!(self.w, 1 | 2 | 4 | 8 | 16) && !(self.w == 12 && (self.x12_ok || (self.rev.rev != crate::specrev::SpecRev::V6_0 && self.rev.rev.x12_x32_widths()))) {
                self.v("PHY-WID-01", format!("a x{} Link", self.w));
            }
        }
        let skp = self.rate.skp_symbol();
        for l in 0..self.w {
            let (hdr, b) = pins::unpack(row[l]);
            if hdr != 0 {
                if let Some(c) = self.cur[l].take() {
                    if c.0 == 1 && c.1.first() == Some(&skp) {
                        self.done[l] = Some(c);
                    } else {
                        self.v("PHY-SYNC-01", format!("lane {l}: a block started inside a block of {} symbols", c.1.len()));
                    }
                }
                if hdr == 3 {
                    self.v("PHY-SYNC-01", format!("lane {l}: sync header 11b"));
                }
                self.cur[l] = Some((hdr, vec![b]));
            } else if let Some(c) = self.cur[l].as_mut() {
                c.1.push(b);
            } else if self.active && row[l] != 0 {
                self.v("PHY-SYNC-01", format!("lane {l}: no sync header where a block starts"));
                continue;
            } else {
                continue;
            }
            if let Some(c) = &self.cur[l] {
                let is_skp = c.0 == 1 && c.1.first() == Some(&skp);
                if (c.1.len() == 16 && !is_skp) || (is_skp && c.1.len() >= 24) {
                    self.done[l] = self.cur[l].take();
                }
            }
        }
        if (0..self.w).all(|l| self.done[l].is_some()) {
            let b: Vec<(u8, Vec<u8>)> = (0..self.w).map(|l| self.done[l].take().unwrap()).collect();
            self.block(b);
        }
    }

    /// One block of a compliance-type pattern, lane by lane (the lanes may differ: Jitter Measurement Pattern lanes send Ordered Set blocks while the
    /// others send Data Blocks), against [`super::compl`] (4.2.11 .. 4.2.13).
    fn cmp_block(&mut self, b: Vec<(u8, Vec<u8>)>) {
        use super::compl::{self, Blk128, Pat};
        let c = self.cmp.clone().unwrap();
        let rate_ix: u8 = match self.rate {
            Rate::G3 => 2,
            Rate::G4 => 3,
            _ => 4,
        };
        let skp = self.rate.skp_symbol();
        let i = c.i;
        self.active = true;
        // the eight EIOS that end Polling.Compliance (4.2.7.2.2 p.462) are not part of the pattern
        if b.iter().all(|(sy, r)| *sy == 1 && r.len() == 16 && r.iter().all(|&x| x == 0x66)) {
            self.stats.eios += 1;
            return;
        }
        for l in 0..self.w {
            let (sync, raw) = (b[l].0, b[l].1.clone());
            let jit = c.special.is_some_and(|(p, ln)| p == Pat::Jitter && ln.is_none_or(|x| usize::from(x) == l % 8));
            let p = c.preset[l].unwrap_or(0);
            let exp = if jit {
                Blk128::Os(compl::JITTER128)
            } else if c.modified {
                compl::mod128_block(i, rate_ix)
            } else {
                compl::comp128_block(l, i, rate_ix, p)
            };
            match exp {
                Blk128::Os(e) => {
                    if sync != 1 {
                        self.v("PHY-CMP-03", format!("lane {l} block {i}: sync header {sync:02b}, an Ordered Set block is due"));
                    } else if raw.len() != 16 {
                        self.v("PHY-CMP-01", format!("lane {l} block {i}: {} symbols", raw.len()));
                    } else if jit {
                        if raw[..] != e[..] {
                            self.v("PHY-CMP-06", format!("lane {l} block {i}: {raw:02x?}"));
                        }
                    } else {
                        // symbol 7 of blocks 2 and 3 is {P, ~P}
                        if i % comp128_per(rate_ix) == 1 || i % comp128_per(rate_ix) == 2 {
                            let (hi, lo) = (raw[7] >> 4, raw[7] & 0xF);
                            let prev = self.cmp.as_ref().and_then(|c| c.preset[l]);
                            if lo != !hi & 0xF || hi > 10 || (i % comp128_per(rate_ix) == 2 && prev != Some(hi)) {
                                self.v("PHY-CMP-02", format!("lane {l} block {i}: symbol 7 = {:#04x}", raw[7]));
                            }
                            if i % comp128_per(rate_ix) == 1 {
                                if let Some(cc) = self.cmp.as_mut() {
                                    cc.preset[l] = Some(hi);
                                }
                            }
                        }
                        let want = match compl::comp128_block(l, i, rate_ix, self.cmp.as_ref().and_then(|c| c.preset[l]).unwrap_or(p)) {
                            Blk128::Os(w) => w,
                            _ => e,
                        };
                        let mut diff = false;
                        for t in 0..16 {
                            if t != 7 && raw[t] != want[t] {
                                diff = true;
                            }
                        }
                        if diff {
                            self.v("PHY-CMP-01", format!("lane {l} block {i}: {raw:02x?}"));
                        }
                    }
                    for _ in 0..16 {
                        self.lfsr[l].step();
                    }
                }
                Blk128::Eieos => {
                    if sync != 1 || raw[..] != os::eieos(self.rate)[..] {
                        self.v("PHY-CMP-03", format!("lane {l} block {i}: an EIEOS is due, got sync {sync:02b} {raw:02x?}"));
                    }
                    self.lfsr[l].reset();
                }
                Blk128::Idle => {
                    if sync != 2 {
                        self.v("PHY-CMP-03", format!("lane {l} block {i}: a Data Block is due, got sync {sync:02b}"));
                    } else {
                        let x = self.deprecode(&raw);
                        let mut bad = false;
                        for t in 0..x.len().min(16) {
                            bad |= self.lfsr[l].scramble(x[t]) != 0;
                        }
                        if bad {
                            self.v("PHY-CMP-04", format!("lane {l} block {i}"));
                        }
                    }
                }
                Blk128::Skp => {
                    if sync != 1 {
                        self.v("PHY-CMP-03", format!("lane {l} block {i}: a SKP OS is due, got sync {sync:02b}"));
                    } else if raw.len() != 16 || raw[..12].iter().any(|&x| x != skp) || raw[12] != os::SKP_END || raw[13] != 0xAA || raw[15] != !raw[14] {
                        self.v("PHY-CMP-05", format!("lane {l} block {i}: {raw:02x?}"));
                    }
                }
            }
        }
        if let Some(cc) = self.cmp.as_mut() {
            cc.i += 1;
        }
    }

    fn block(&mut self, mut b: Vec<(u8, Vec<u8>)>) {
        self.blocks += 1;
        if self.cmp.is_some() {
            self.cmp_block(b);
            return;
        }
        // L0p down-size (4.2.6.7 p.447): some lanes send an EIOS where the others send the SKP OS
        if self.flit && self.lb.is_none() && b.len() > 1 {
            let skp = self.rate.skp_symbol();
            let is_eios = |x: &(u8, Vec<u8>)| x.0 == 1 && x.1.len() == 16 && x.1.iter().all(|&y| y == 0x66);
            let n_eios = b.iter().filter(|x| is_eios(x)).count();
            if n_eios > 0 && n_eios < b.len() {
                let from = b.iter().position(is_eios).unwrap();
                let contiguous = b[from..].iter().all(is_eios);
                let others_skp = b[..from].iter().all(|x| x.0 == 1 && x.1.first() == Some(&skp));
                if !contiguous || !others_skp {
                    self.v("PHY6-L0P-01", format!("EIOS on {n_eios} of {} lanes (from lane {from}), the rest is not a SKP OS", b.len()));
                }
                if !matches!(from, 1 | 2 | 4 | 8 | 16) {
                    self.v("PHY6-L0P-02", format!("a x{from} Link after the down-size"));
                }
                if !contiguous || !others_skp {
                    // not a down-size that can be followed: drop the block
                    return;
                }
                b.truncate(from);
                self.set_active_width(from);
                self.stats.eios += 1;
            }
        }
        let sync = b[0].0;
        if b.iter().any(|x| x.0 != sync) {
            self.v("PHY-SYNC-02", "lanes disagree on the sync header".into());
        }
        if sync == 2 {
            self.data_block(&b);
        } else if sync == 1 {
            self.os_block(&b);
        }
    }

    fn deprecode(&self, raw: &[u8]) -> Vec<u8> {
        if !self.precode {
            return raw.to_vec();
        }
        let mut prev = 1u8;
        raw.iter()
            .map(|&r| {
                let mut o = 0u8;
                for i in 0..8 {
                    let y = (r >> i) & 1;
                    o |= (y ^ prev) << i;
                    prev = y;
                }
                o
            })
            .collect()
    }

    fn data_block(&mut self, b: &[(u8, Vec<u8>)]) {
        self.last_eios = false;
        if self.lb.is_some() {
            // Loopback: Data Blocks carry whatever the Lead wants looped back (no SDS, no EDS, no tokens: 4.2.2.6)
            let ids = self.lb.as_mut().map(|l| l.data()).unwrap_or_default();
            self.lbv(ids);
            for l in 0..self.w {
                let x = self.deprecode(&b[l].1);
                for t in 0..16 {
                    self.parity[l] ^= (x[t].count_ones() & 1) as u8;
                    self.lfsr[l].step();
                }
            }
            self.prev = Prev::Data { eds: false };
            self.blocks_since_skp += 1;
            if self.blocks_since_skp > 375 {
                self.v("PHY-SKP-04", format!("{} blocks without a SKP OS", self.blocks_since_skp));
                self.blocks_since_skp = 0;
            }
            return;
        }
        if !self.sds_seen {
            self.v("PHY-BLK-03", "Data Block before the SDS".into());
        }
        if matches!(self.prev, Prev::Data { eds: true }) {
            self.v("PHY-EDS-02", "Data Block after an EDS".into());
        }
        let n = 16 * self.w;
        let mut flat = vec![0u8; n];
        for l in 0..self.w {
            let x = self.deprecode(&b[l].1);
            for t in 0..16 {
                self.parity[l] ^= (x[t].count_ones() & 1) as u8;
                flat[t * self.w + l] = self.lfsr[l].scramble(x[t]);
            }
        }
        if self.flit {
            // Flit Mode: the Data Blocks carry the flit bytes striped over the lanes, no tokens
            for l in 0..self.w {
                for t in 0..16 {
                    self.flbuf[l].push(flat[t * self.w + l]);
                }
            }
            if self.flbuf.iter().all(|v| v.len() == 256 / self.w) {
                let lanes = std::mem::replace(&mut self.flbuf, vec![vec![]; self.w]);
                self.flit_check(&super::flit::unstripe(&lanes));
            }
            self.prev = Prev::Data { eds: false };
            self.blocks_since_skp += 1;
            if self.blocks_since_skp > 375 {
                self.v("PHY-SKP-04", format!("{} blocks without a SKP OS", self.blocks_since_skp));
                self.blocks_since_skp = 0;
            }
            return;
        }
        let eds = self.tokens(&flat);
        self.prev = Prev::Data { eds };
        self.blocks_since_skp += 1;
        if self.blocks_since_skp > 375 {
            self.v("PHY-SKP-04", format!("{} blocks without a SKP OS", self.blocks_since_skp));
            self.blocks_since_skp = 0;
        }
    }

    /// Parse the block's tokens; returns whether the block ended with an EDS.
    fn tokens(&mut self, flat: &[u8]) -> bool {
        let n = flat.len();
        let mut eds_last = false;
        for (pos, &s) in flat.iter().enumerate() {
            let st = std::mem::replace(&mut self.tok, Tok::Start(vec![]));
            let after = matches!(st, Tok::AfterTlp(_));
            match st {
                Tok::Tlp(left) => {
                    self.tok = if left == 1 { Tok::AfterTlp(vec![]) } else { Tok::Tlp(left - 1) };
                }
                Tok::Dllp(left) => {
                    self.tok = if left == 1 { Tok::Start(vec![]) } else { Tok::Dllp(left - 1) };
                }
                Tok::Start(mut v) | Tok::AfterTlp(mut v) => {
                    v.push(s);
                    match tokens::parse(&v) {
                        Err(TokenError::Short) => self.tok = if after { Tok::AfterTlp(v) } else { Tok::Start(v) },
                        Ok(Token::Idl) => {}
                        Ok(Token::Sdp) => self.tok = Tok::Dllp(6),
                        Ok(Token::Stp { len_dw, .. }) => {
                            if !(5..=1151).contains(&len_dw) {
                                self.v("PHY-TOK-04", format!("TLP Length {len_dw} DW"));
                            }
                            self.tok = Tok::Tlp((len_dw as usize * 4).saturating_sub(4).max(1));
                        }
                        Ok(Token::Edb) => {
                            if !after {
                                self.v("PHY-TOK-03", "EDB not after a TLP".into());
                            }
                        }
                        Ok(Token::Eds) => {
                            if pos + 1 != n {
                                self.v("PHY-EDS-03", format!("EDS ends at symbol {} of {n}", pos + 1));
                            }
                            eds_last = pos + 1 == n;
                        }
                        Err(TokenError::BadSymbol) => self.v("PHY-TOK-02", format!("symbol {s:#04x}")),
                        Err(TokenError::FrameCheck) => self.v("PHY-TOK-01", format!("token {v:02x?}")),
                        Err(e) => self.v("PHY-TOK-02", format!("{e:?}")),
                    }
                }
            }
        }
        eds_last
    }

    fn os_block(&mut self, b: &[(u8, Vec<u8>)]) {
        let w = self.w;
        let rate = self.rate;
        let first = b[0].1[0];
        let prev = self.prev;
        // consecutive EIOS (Loopback.Exit, Polling.Compliance send eight) are one stream end, not new streams
        let eios_chain = self.last_eios;
        self.last_eios = first == 0x66;
        if !self.active && first != 0x00 && !(eios_chain && first == 0x66) {
            self.v("PHY-BLK-01", format!("a stream starts with symbol {first:#04x}, not EIEOS"));
        }
        self.active = true;
        let kind = if first == 0x00 && b[0].1.len() == 16 {
            'E'
        } else if first == 0x66 {
            'I'
        } else if first == 0x55 {
            'F'
        } else if first == 0xE1 && b[0].1.len() == 16 {
            'S'
        } else if first == rate.skp_symbol() {
            'K'
        } else if first == os::TS1_ID || first == os::TS2_ID {
            'T'
        } else {
            '?'
        };
        let needs_eds = !self.flit && self.lb.is_none() && !matches!(prev, Prev::None | Prev::Eieos | Prev::Ts | Prev::Sds | Prev::Skp | Prev::OtherOs);
        if needs_eds && !matches!(prev, Prev::Data { eds: true }) {
            self.v("PHY-EDS-01", "Ordered Set block after a Data Block without an EDS".into());
        }
        if matches!(prev, Prev::Sds) && kind == 'K' {
            // the Control SKP after the SDS starts the data stream: no EDS needed
        }
        if self.lb.is_some() {
            let ids = match kind {
                'I' => self.lb.as_mut().map(|l| l.eios()).unwrap_or_default(),
                'T' => vec![],
                'E' | 'K' => self.lb.as_mut().map(|l| l.other_os(false)).unwrap_or_default(),
                _ => self.lb.as_mut().map(|l| l.other_os(true)).unwrap_or_default(),
            };
            self.lbv(ids);
        }
        match kind {
            'E' => {
                self.stats.eieos += 1;
                self.active = true;
                if b.iter().any(|x| x.1[..] != os::eieos(rate)[..]) {
                    self.v("PHY-OS-01", "EIEOS pattern".into());
                }
                for l in &mut self.lfsr {
                    l.reset();
                }
                self.parity = vec![0; w];
                self.prev = Prev::Eieos;
                self.sds_seen = false;
                self.tok = Tok::Start(vec![]);
            }
            'I' => {
                self.stats.eios += 1;
                if b.iter().any(|x| x.1.iter().any(|&s| s != 0x66)) {
                    self.v("PHY-OS-03", "EIOS body".into());
                }
                self.advance16();
                self.reset_stream();
            }
            'F' => {
                self.advance16();
                self.prev = Prev::OtherOs;
            }
            'S' => {
                self.stats.sds += 1;
                self.flbuf = vec![vec![]; self.w];
                // 16.0 GT/s and above (non-flit): the Control SKP OS comes first and the SDS follows it (4.2.7.4.5)
                if self.lb.is_none() && !matches!(prev, Prev::Eieos | Prev::Ts) && !(matches!(prev, Prev::Skp) && rate >= Rate::G4) {
                    self.v("PHY-BLK-02", "SDS not after EIEOS / TS".into());
                }
                if self.lb.is_none() && rate >= Rate::G4 && !self.flit && !matches!(prev, Prev::Skp) {
                    self.v("PHY-SDS-02", "SDS not directly after a Control SKP OS".into());
                }
                if b.iter().any(|x| x.1[..] != os::sds(rate)[..]) {
                    self.v("PHY-SDS-01", "SDS body".into());
                }
                self.advance16();
                self.parity = vec![0; w];
                self.sds_seen = true;
                self.prev = Prev::Sds;
                self.blocks_since_skp = 0;
            }
            'K' => self.skp(b, prev),
            'T' => self.ts(b),
            _ => {
                self.v("PHY-OS-02", format!("symbol 0 = {first:#04x}"));
                self.advance16();
                self.prev = Prev::OtherOs;
            }
        }
    }

    /// One flit of the Flit Mode data stream: CRC / FEC (PHY6-FLT-*) and the DLP rules (PHY6-DLP-*, Table 4-16).
    fn flit_check(&mut self, f: &[u8; 256]) {
        self.flits += 1;
        match parse_flit(f) {
            Err(FlitError::Ecc) => self.v("PHY6-FLT-02", "uncorrectable ECC group".into()),
            Err(FlitError::Crc) => self.v("PHY6-FLT-01", "CRC".into()),
            Ok(p) => {
                let d = p.dlp;
                match d.usage {
                    USAGE_PAYLOAD => {
                        self.saw_non_idle = true;
                        if d.replay == 0 && d.seq == 0 {
                            self.v("PHY6-DLP-02", "payload flit with sequence number 0".into());
                        }
                    }
                    USAGE_NOP => {
                        let idle = d.seq == 0 && d.replay == 0;
                        if idle && (d.prior_payload || d.optimized) {
                            self.v("PHY6-DLP-01", "IDLE flit with DLP bits set".into());
                        } else if idle && self.saw_non_idle {
                            self.v("PHY6-DLP-04", "IDLE flit after a non-IDLE flit".into());
                        } else if !idle {
                            self.saw_non_idle = true;
                        }
                    }
                    _ => self.v("PHY6-DLP-03", format!("usage {}", d.usage)),
                }
            }
        }
    }

    /// Field rules of Table 4-25 on one lane's TS (and the Equalization Control sequence on lane 0).
    fn ts_fields(&mut self, l: usize, t: &TsMsg) {
        if t.kind == TsKind::Ts2 && t.ctl & 0x30 != 0 {
            self.v("PHY-RT-01", format!("lane {l}: TS2 Training Control {:#04x}", t.ctl));
        }
        if t.kind != TsKind::Ts1 {
            return;
        }
        if t.retimer_ext && self.rate >= Rate::G4 && !self.retimer_port {
            self.v("PHY-RT-02", format!("lane {l}"));
        }
        if t.ec == 1 && t.reject {
            self.v("PHY-TS-03", format!("lane {l}"));
        }
        if t.precode_on && self.rate < Rate::G5 {
            self.v("PHY-TS-04", format!("lane {l}"));
        }
        if t.retimer_ext && self.rate == Rate::G3 {
            self.v("PHY-TS-05", format!("lane {l}"));
        }
        if l == 0 {
            if let Some(p) = self.last_ec {
                if t.ec != p && t.ec != (p + 1) & 3 {
                    self.v("PHY-EQ-01", format!("EC {p} -> {}", t.ec));
                }
            }
            self.last_ec = Some(t.ec);
        }
    }

    fn advance16(&mut self) {
        for l in &mut self.lfsr {
            for _ in 0..16 {
                l.step();
            }
        }
    }

    fn skp(&mut self, b: &[(u8, Vec<u8>)], prev: Prev) {
        let rate = self.rate;
        self.blocks_since_skp = 0;
        for (l, (_, s)) in b.iter().enumerate() {
            let len = s.len();
            let g = s.iter().take_while(|&&x| x == rate.skp_symbol()).count();
            let end = s.get(g).copied();
            let ok = matches!(len, 8 | 12 | 16 | 20 | 24) && g % 4 == 0 && (4..=20).contains(&g) && g + 4 == len && matches!(end, Some(os::SKP_END) | Some(os::SKP_END_CTL));
            if !ok {
                self.v("PHY-SKP-01", format!("lane {l}: {len} symbols, {g} SKP symbols, end {end:02x?}"));
                continue;
            }
            if l == 0 {
                if end == Some(os::SKP_END) {
                    self.stats.skp_std += 1;
                } else {
                    self.stats.skp_ctl += 1;
                }
            }
            if end == Some(os::SKP_END) {
                let hi = s[g + 1];
                let carried = ((hi as u32 & 0x7F) << 16) | ((s[g + 2] as u32) << 8) | s[g + 3] as u32;
                if self.lfsr_unknown[l] {
                    // a lane that joined by L0p: its scrambler is whatever its SKP OS says
                    self.lfsr[l].state = ((s[g + 1] as u32 & 0x7F) << 16) | ((s[g + 2] as u32) << 8) | s[g + 3] as u32;
                    self.lfsr_unknown[l] = false;
                }
                let st = self.lfsr[l].state;
                // bits 6:0 of the first byte are LFSR[22:16]; bit 7 is the Data Parity after a Data Block, else ~LFSR[22]
                let bit7_bad = !matches!(prev, Prev::Data { .. }) && (hi >> 7) != u8::from((st >> 22) & 1 == 0);
                if carried != st || bit7_bad {
                    self.v("PHY-SKP-02", format!("lane {l}: carries {carried:06x}, scrambler {st:06x}"));
                }
                if self.rate == Rate::G3 && !self.flit && matches!(prev, Prev::Data { .. }) && (hi >> 7) != self.parity[l] {
                    self.v("PHY-SKP-03", format!("lane {l}: parity bit {} computed {}", hi >> 7, self.parity[l]));
                }
                if self.rate == Rate::G3 {
                    self.parity[l] = 0;
                }
            } else {
                // Control SKP: symbol g+2 = {Margin Parity, margin[6:0]}, g+3 = margin[14:7]
                let d = ((s[g + 3] as u16) << 7) | (s[g + 2] as u16 & 0x7F);
                let crc = os::margin_crc(d);
                let mpar = ((crc.count_ones() + d.count_ones()) & 1) as u8;
                if s[g + 1] & 0x1F != crc || (s[g + 2] >> 7) != mpar {
                    self.v("PHY-SKP-05", format!("lane {l}: margin crc/parity"));
                }
                self.parity[l] = 0;
            }
        }
        self.prev = Prev::Skp;
    }

    fn ts(&mut self, b: &[(u8, Vec<u8>)]) {
        for (l, (_, raw)) in b.iter().enumerate() {
            let ts2 = raw[0] == os::TS2_ID;
            let mut s = [0u8; 16];
            s[0] = raw[0];
            let body = if ts2 { os::TS2_BODY } else { os::TS1_BODY };
            let mut prevb = 1u8;
            for i in 1..16 {
                let ks = self.lfsr[l].peek_step(i);
                let dcs: [u8; 2] = if i == 14 { [0xDF, 0x20] } else { [0xF7, 0x08] };
                if i >= 14 && dcs.contains(&raw[i]) && (raw[i] ^ ks != body) {
                    s[i] = raw[i];
                    continue;
                }
                let mut x = raw[i];
                if self.precode {
                    let mut o = 0u8;
                    for k in 0..8 {
                        let y = (x >> k) & 1;
                        o |= (y ^ prevb) << k;
                        prevb = y;
                    }
                    x = o;
                }
                s[i] = x ^ ks;
            }
            for _ in 0..16 {
                self.lfsr[l].step();
            }
            match os::parse_ts(&s) {
                Ok(_) => {
                    if let Ok(t) = TsMsg::from_syms_128(&s) {
                        if l == 0 {
                            self.stats.ts(&t);
                            if let Some(lb) = self.lb.as_mut() {
                                let ids = lb.ts_t(t.kind == TsKind::Ts1, t.ctl, t.ec);
                                self.lbv(ids);
                            }
                        }
                        self.ts_fields(l, &t);
                    }
                }
                Err(os::TsError::Parity) => self.v("PHY-TS-01", format!("lane {l}")),
                Err(_) => self.v("PHY-TS-02", format!("lane {l}")),
            }
        }
        self.prev = Prev::Ts;
    }
}

impl Lfsr {
    /// The keystream byte `i` steps ahead of the current state without advancing (checker helper).
    pub(crate) fn peek_step(&self, i: usize) -> u8 {
        let mut c = *self;
        for _ in 0..i {
            c.step();
        }
        c.step()
    }
}

// =================================================================================================================
// 64.0 GT/s
// =================================================================================================================

/// The 1b/1b flit-mode checker (pins are PAM4 level bytes).
pub struct Checker64 {
    w: usize,
    precode: bool,
    sris: bool,
    clk: u64,
    q: Vec<std::collections::VecDeque<u8>>,
    dec: LaneDecoder,
    state: S6,
    flits_since_os: u32,
    saw_non_idle: bool,
    last_ec: Option<u8>,
    active: bool,
    lb: Option<LbState>,
    last_eios: bool,
    /// Polling.Compliance: (modified, special lanes, block index, UI index of the jitter pattern).
    cmp: Option<(bool, Option<(super::compl::Pat, Option<u8>)>, u32, u64)>,
    /// L0p at 1b/1b: the physical width (`w` is the active width), the lanes above it, their idle time in ps and the log of their units for `l0plink`.
    phys: usize,
    off: Vec<bool>,
    ei_ps: Vec<u64>,
    act: Vec<Act64>,
    pub act_log: Vec<(usize, u64, char)>,
    rev: crate::specrev::RevFilter,
    pub violations: Vec<Violation>,
    pub flits: u64,
    pub stats: OsStats,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum S6 {
    Hunt,
    Sds,
    /// Training sets, EIEOS, SKP and SDS before the Data Stream.
    Train,
    AfterSds,
    Flits,
}

impl Checker64 {
    pub fn new(w: usize, precode: bool, sris: bool) -> Self {
        Checker64 {
            w,
            precode,
            sris,
            clk: 0,
            q: vec![Default::default(); w],
            dec: LaneDecoder::new(w, precode),
            state: S6::Hunt,
            flits_since_os: 0,
            saw_non_idle: false,
            last_ec: None,
            active: false,
            lb: None,
            last_eios: false,
            cmp: None,
            phys: w,
            off: vec![false; w],
            ei_ps: vec![0; w],
            act: vec![Act64::default(); w],
            act_log: vec![],
            rev: crate::specrev::RevFilter::default(),
            violations: vec![],
            flits: 0,
            stats: OsStats::default(),
        }
    }

    /// L0p: the width the Data Stream is checked on (the lanes above it are off or being activated).
    pub fn active_width(&self) -> usize {
        self.w
    }

    /// Change the active width. Lanes taken back keep the scrambler and precoder state their activation units built.
    pub fn set_active_width(&mut self, aw: usize) {
        let old = self.w;
        if aw < old {
            for l in aw..old {
                self.off[l] = true;
                self.act[l] = Act64::default();
                // the rows of the SKP OS time after the 16 symbols of the EIOS were idle
                self.ei_ps[l] = (self.q[l].len().saturating_sub(16) as u64) * ROW_PS;
                self.q[l].clear();
            }
        } else {
            for l in old..aw {
                self.off[l] = false;
                self.act[l] = Act64::default();
                self.q[l].clear();
            }
        }
        self.w = aw;
    }

    /// One clock of the pins with the electrical idle mask of the lanes (L0p: lanes above the active width are idle or being activated).
    pub fn clock_masked(&mut self, row: &Row, mask: u16) {
        for l in self.w..self.phys {
            if (mask >> l) & 1 != 0 {
                self.ei_ps[l] += ROW_PS;
                continue;
            }
            if self.off[l] && !self.act[l].begun {
                self.act[l].begun = true;
                if self.ei_ps[l] < TTX_IDLE_MIN_PS {
                    self.v("PHY6-L0P-04", format!("lane {l}: {} ps of electrical idle", self.ei_ps[l]));
                }
            }
            self.ei_ps[l] = self.ei_ps[l].max(1);
            self.act[l].buf.push(row[l] as u8);
            self.act_units(l);
        }
        self.clock(row);
        self.check_join();
    }

    /// The units of a lane above the active width: 16 symbols (EIEOS, TS1, TS2, one SDS) or the 40 of a Control SKP OS.
    fn act_units(&mut self, l: usize) {
        loop {
            let n = self.act[l].buf.len();
            if n < 8 {
                return;
            }
            let first8: [u8; 8] = self.act[l].buf[..8].try_into().unwrap();
            let k = infer_os(&first8);
            let need = if k == Os1b::Skp { 40 } else { 16 };
            if n < need {
                return;
            }
            let u: Vec<u8> = self.act[l].buf.drain(..need).collect();
            self.act_unit(l, &u, k);
        }
    }

    /// A unit of a lane being activated (4.2.6.7 p.447): EIEOS, TS1, TS2, SDS (twice), then the SKP OS.
    fn act_unit(&mut self, l: usize, u: &[u8], k: Os1b) {
        let first = u[0];
        let mut kind = match k {
            Os1b::Eieos => 'E',
            Os1b::Skp => 'K',
            Os1b::Eios => '?',
            Os1b::Other if first == 0xB1 => 'S',
            Os1b::Other if first == 0x1B => '1',
            Os1b::Other if first == 0x39 => '2',
            _ => '?',
        };
        if kind == 'E' && u != super::flit::eieos_1b() {
            if u.iter().all(|&x| x == 0) {
                self.v("PHY6-L0P-03", format!("lane {l}: driven with silent symbols, not in electrical idle"));
                kind = '?';
            } else {
                self.v("PHY6-OS-01", format!("lane {l}: EIEOS {u:02x?}"));
            }
        }
        // the lane's scrambler and precoder follow what the lane carried
        match kind {
            'E' => {
                for &b in u {
                    self.dec.os_symbol(l, b, true);
                }
                self.dec.reset_lane_lfsr(l);
            }
            'S' => {
                for &b in u {
                    self.dec.os_symbol(l, b, true);
                }
            }
            '1' | '2' => {
                for (i, &b) in u.iter().enumerate() {
                    if i % 8 == 0 {
                        self.dec.os_symbol(l, b, true);
                    } else {
                        self.dec.scr_symbol(l, b, false);
                    }
                }
            }
            _ => {}
        }
        let st = self.act[l].st;
        self.act_log.push((l, self.clk.saturating_sub(u.len() as u64), kind));
        if kind == 'S' {
            if u != super::flit::sds_1b() {
                self.v("PHY6-L0P-12", format!("lane {l}: SDS {:02x?}", &u[..8]));
            }
            self.act[l].sds += 1;
        }
        let sds = self.act[l].sds;
        let bad = match (st, kind) {
            (0, 'E') => false,
            (0, _) => true,
            (1 | 2, 'E') | (1, '1') | (2, '1') | (2, '2') | (3, '2') | (3, 'E') | (3, 'S') => false,
            (4, 'S') => sds != 2,
            (4, 'K') => false,
            (5, _) => false,
            _ => true,
        };
        if bad {
            self.v("PHY6-L0P-05", format!("lane {l}: unit '{kind}' after state {st}"));
        }
        if st == 4 && !matches!(kind, 'K' | 'S') {
            self.v("PHY6-L0P-06", format!("lane {l}: unit '{kind}' after the SDS, a SKP OS is due"));
        }
        if kind == 'K' && st == 4 && sds != 2 {
            self.v("PHY6-L0P-12", format!("lane {l}: SKP OS after {sds} SDS unit(s), the pair is due"));
        }
        if kind == 'K' && u[..32] != super::flit::skp_1b([0; 8])[..32] {
            self.v("PHY6-SKP-03", format!("lane {l}: joining SKP OS {:02x?}", &u[..8]));
        }
        if kind == 'K' {
            // the joining SKP OS carries the lane's scrambler (Table 4-55) like every Control SKP OS
            match super::flit::SkpPayload::from_bytes(u[32..40].try_into().unwrap()) {
                Err(e) => self.v("PHY6-SKP-04", format!("lane {l}: {e}")),
                Ok(p) if p.lfsr_type => {
                    let sl = self.dec.lfsr_state(l) & 0x7F_FFFF;
                    if p.payload != (sl | ((sl.count_ones() & 1) << 23)) {
                        self.v("PHY6-SKP-05", format!("lane {l}: carries {:06x}, scrambler {sl:06x}", p.payload));
                    }
                }
                Ok(_) => {}
            }
        }
        let a = &mut self.act[l];
        a.st = match (st, kind) {
            (0, 'E') => 1,
            (1, '1') | (2, '1') => 2,
            (2, '2') | (3, '2') => 3,
            (3, 'S') => 4,
            (4, 'K') => 5,
            (s, _) => s,
        };
    }

    /// The SKP OS across the wider Link ends the activation: every lane being activated has sent its SDS and a SKP OS.
    fn check_join(&mut self) {
        let wide: Vec<usize> = (self.w..self.phys).filter(|&l| self.act[l].st == 5).collect();
        let Some(&top) = wide.last() else { return };
        let to = top + 1;
        if !(self.w..to).all(|l| self.act[l].st == 5) {
            return;
        }
        if !matches!(to, 2 | 4 | 8 | 16) {
            self.v("PHY6-L0P-06", format!("the wider Link is x{to}"));
        }
        self.set_active_width(to);
        // the SKP OS across the wider Link ends a Control SKP interval
        self.flits_since_os = 0;
        self.dec.restart_parity();
    }

    /// Check a Polling.Compliance pattern from the first block on (4.2.14 .. 4.2.17), see [`Checker128::with_compliance`].
    pub fn with_compliance(mut self, modified: bool, special: Option<(super::compl::Pat, Option<u8>)>) -> Self {
        self.cmp = Some((modified, special, 0, 0));
        self
    }

    /// One 16-symbol block (a SKP OS is 40) of a compliance-type pattern on every lane, against [`super::compl`].
    fn cmp_step(&mut self) -> bool {
        use super::compl::{self, Blk1b, Pat};
        let Some((modified, special, i, ui)) = self.cmp else { return false };
        let skp_due = modified && matches!(compl::mod1b_block(i), Blk1b::Skp);
        let need = if skp_due { 40 } else { 16 };
        if (0..self.w).any(|l| self.q[l].len() < need) {
            return false;
        }
        // the eight EIOS that end Polling.Compliance (4.2.7.2.2 p.462) are not part of the pattern
        if (0..self.w).all(|l| self.q[l].iter().take(16).copied().eq(super::flit::eios_1b())) {
            for l in 0..self.w {
                self.q[l].drain(..16);
            }
            self.stats.eios += 1;
            return true;
        }
        for l in 0..self.w {
            let raw: Vec<u8> = self.q[l].drain(..need).collect();
            let sp = special.and_then(|(p, ln)| ln.is_none_or(|x| usize::from(x) == l % 8).then_some(p));
            let exp = if modified { compl::mod1b_block(i) } else { compl::comp1b_block(l, i) };
            match (sp, exp) {
                (Some(Pat::Jitter), _) => {
                    let want: Vec<u8> = (0..16u64).map(|s| (0..4u64).fold(0u8, |a, k| a | compl::jitter1b_level((ui + s * 4 + k) % 52) << (2 * k))).collect();
                    if raw != want {
                        self.v("PHY6-CMP-02", format!("lane {l} block {i}: Jitter Measurement Pattern {raw:02x?}"));
                    }
                }
                (Some(Pat::ToggleHigh), _) | (Some(Pat::ToggleLow), _) => {
                    let b = compl::toggle1b_byte(sp == Some(Pat::ToggleHigh));
                    if raw.iter().any(|&x| x != b) {
                        self.v("PHY6-CMP-02", format!("lane {l} block {i}: Toggle Pattern {raw:02x?}"));
                    }
                }
                (_, Blk1b::Raw(e)) => {
                    if raw[..] != e[..] {
                        self.v("PHY6-CMP-01", format!("lane {l} block {i}: {raw:02x?}"));
                    }
                }
                (_, Blk1b::Eieos) => {
                    if raw[..] != super::flit::eieos_1b()[..] {
                        self.v("PHY6-CMP-01", format!("lane {l} block {i}: an EIEOS is due, got {raw:02x?}"));
                    }
                    if l == 0 {
                        self.dec.reset_lfsr();
                    }
                }
                (_, Blk1b::Idle) => {
                    let mut bad = false;
                    for &b in &raw {
                        bad |= self.dec.scr_symbol(l, b, false) != 0;
                    }
                    if bad {
                        self.v("PHY6-CMP-01", format!("lane {l} block {i}: not a scrambled idle block"));
                    }
                }
                (_, Blk1b::Skp) => {
                    if raw[..32] != super::flit::skp_1b([0; 8])[..32] {
                        self.v("PHY6-CMP-01", format!("lane {l} block {i}: SKP OS {:02x?}", &raw[..8]));
                    }
                }
            }
        }
        if let Some(c) = self.cmp.as_mut() {
            c.2 += 1;
            c.3 += 64;
        }
        true
    }

    /// Check the transmit pins of a Loopback Lead / the Entry of a Follower (the PHY-LBK rules; see [`Checker128::with_loopback`]).
    pub fn with_loopback(mut self, lead: bool) -> Self {
        self.lb = Some(LbState::new(lead));
        self
    }

    /// Tell the Loopback rules about the Lane under test procedure (see [`LbState::set_lut`]).
    pub fn lb_flags(&mut self, lut: bool, from_eq: bool) {
        if let Some(lb) = self.lb.as_mut() {
            lb.set_lut(lut, from_eq);
        }
    }

    /// The Port became a Loopback Lead / Follower in the middle of a stream (entered from Recovery with the Link up: no electrical idle, no rate change).
    pub fn set_loopback(&mut self, lead: bool) {
        self.lb = Some(LbState::new(lead));
    }

    fn lbv(&mut self, ids: Vec<&'static str>) {
        for id in ids {
            self.v(id, "Loopback".into());
        }
    }

    fn v(&mut self, id: &'static str, detail: String) {
        debug_assert!(is_rule(id), "{id}");
        self.violations.push(Violation { id, clock: self.clk, detail });
    }

    /// Check against Base Specification revision `f.rev` (default 6.0: every rule, the behaviour before the setting existed). A rule that
    /// did not exist at the revision is not reported ([`Self::ids`], [`Self::reported`]); the raw `violations` stay complete.
    pub fn with_spec_rev(mut self, f: crate::specrev::RevFilter) -> Self {
        self.rev = f;
        self
    }

    /// The violations that exist at the checker's revision.
    pub fn reported(&self) -> Vec<&Violation> {
        self.violations.iter().filter(|x| self.rev.keeps(x.id)).collect()
    }

    /// The set of rule ids seen (sorted, unique) at the checker's revision.
    pub fn ids(&self) -> Vec<&'static str> {
        self.ids_at(self.rev)
    }

    /// The same at another revision (the rule table of the checker's own filter).
    pub fn ids_at(&self, f: crate::specrev::RevFilter) -> Vec<&'static str> {
        let mut v: Vec<_> = self.violations.iter().map(|x| x.id).filter(|id| f.keeps(id)).collect();
        v.sort_unstable();
        v.dedup();
        v
    }

    /// A Loopback Follower retransmits what it receives and is not checked: forget the open stream without a violation.
    pub fn restart(&mut self) {
        self.reset();
    }

    /// The lane went to electrical idle: an open stream did not end with an EIOS (PHY6-EI-01).
    pub fn idle(&mut self) {
        if let Some(c) = self.cmp.as_mut() {
            c.2 = 0;
            c.3 = 0;
            for q in &mut self.q {
                q.clear();
            }
            self.dec = LaneDecoder::new(self.phys, self.precode);
            return;
        }
        if let Some(lb) = self.lb.as_mut() {
            let ids = lb.idle(125);
            self.lbv(ids);
            self.reset();
            return;
        }
        if self.active {
            self.v("PHY6-EI-01", "electrical idle without an EIOS".into());
        }
        self.reset();
    }

    /// See [`Checker128::eq_restart`].
    pub fn eq_restart(&mut self) {
        self.last_ec = None;
    }

    fn reset(&mut self) {
        self.active = false;
        self.last_ec = None;
        for q in &mut self.q {
            q.clear();
        }
        self.state = S6::Hunt;
        self.saw_non_idle = false;
        self.flits_since_os = 0;
        self.w = self.phys;
        self.off = vec![false; self.phys];
        self.act = vec![Act64::default(); self.phys];
        self.dec = LaneDecoder::new(self.phys, self.precode);
    }

    pub fn clock(&mut self, row: &Row) {
        self.clk += 1;
        for l in 0..self.w {
            self.q[l].push_back(row[l] as u8);
        }
        if self.cmp.is_some() {
            while self.cmp_step() {}
            return;
        }
        loop {
            if !self.step() {
                break;
            }
        }
    }

    fn head(&self, n: usize) -> Option<Vec<u8>> {
        (self.q[0].len() >= n).then(|| self.q[0].iter().take(n).copied().collect())
    }

    fn eat(&mut self, n: usize, advance: bool) {
        for l in 0..self.w {
            for _ in 0..n {
                let b = self.q[l].pop_front().unwrap();
                self.dec.os_symbol(l, b, advance);
            }
        }
    }

    fn step(&mut self) -> bool {
        match self.state {
            S6::Hunt => {
                let Some(h) = self.head(16) else { return false };
                if self.last_eios && h == super::flit::eios_1b() {
                    // the next of the consecutive EIOS (Loopback.Exit, Polling.Compliance send eight)
                    self.eat(16, true);
                    self.stats.eios += 1;
                    let ids = self.lb.as_mut().map(|l| l.eios()).unwrap_or_default();
                    self.lbv(ids);
                    return true;
                }
                self.last_eios = false;
                if h == super::flit::eieos_1b() {
                    if let Some(lb) = self.lb.as_mut() {
                        let ids = lb.other_os(false);
                        self.lbv(ids);
                    }
                    self.eat(16, true);
                    self.dec.reset_lfsr();
                    self.active = true;
                    self.stats.eieos += 1;
                    self.state = S6::Sds;
                } else {
                    for q in &mut self.q {
                        q.pop_front();
                    }
                }
                true
            }
            S6::Sds | S6::Train => {
                let Some(h16) = self.head(16) else { return false };
                if h16 == super::flit::eieos_1b() {
                    // a burst of EIEOS (4.2.5.3), or the periodic one inside the training sets
                    if let Some(lb) = self.lb.as_mut() {
                        let ids = lb.other_os(false);
                        self.lbv(ids);
                    }
                    self.eat(16, true);
                    self.dec.reset_lfsr();
                    self.stats.eieos += 1;
                    return true;
                }
                if matches!(h16[0], 0x1B | 0x39 | 0x33) {
                    self.state = S6::Train;
                    let Some(w) = self.head_lanes(16) else { return false };
                    self.train_set(&w);
                    return true;
                }
                if self.state == S6::Train {
                    let first8: [u8; 8] = h16[..8].try_into().unwrap();
                    match infer_os(&first8) {
                        Os1b::Skp => {
                            let Some(h) = self.head(40) else { return false };
                            self.control_skp(&h);
                            self.eat(40, false);
                            return true;
                        }
                        Os1b::Eios => {
                            self.eat(16, true);
                            self.stats.eios += 1;
                            if let Some(lb) = self.lb.as_mut() {
                                let ids = lb.eios();
                                self.lbv(ids);
                            }
                            self.reset();
                            self.last_eios = true;
                            return true;
                        }
                        _ => {}
                    }
                }
                let Some(h) = self.head(32) else { return false };
                if h[..16] == sds_1b() && h[16..] == sds_1b() {
                    self.eat(32, true);
                    self.stats.sds += 1;
                    self.state = S6::AfterSds;
                } else if h[0] == 0xB1 {
                    self.v("PHY6-OS-02", format!("SDS {:02x?}", &h[..8]));
                    self.eat(32, true);
                    self.state = S6::AfterSds;
                } else {
                    self.state = S6::Hunt;
                }
                true
            }
            S6::AfterSds => {
                let Some(h8) = self.head(8) else { return false };
                let first8: [u8; 8] = h8.try_into().unwrap();
                if infer_os(&first8) != Os1b::Skp {
                    self.v("PHY6-SKP-01", "no Control SKP after the SDS".into());
                } else {
                    let Some(h) = self.head(40) else { return false };
                    self.control_skp(&h);
                    self.eat(40, false);
                }
                self.state = S6::Flits;
                true
            }
            S6::Flits => {
                let Some(h) = self.head(8) else { return false };
                let first8: [u8; 8] = h.try_into().unwrap();
                match infer_os(&first8) {
                    Os1b::Skp => {
                        let Some(h) = self.head(40) else { return false };
                        // L0p down-size (4.2.6.7 p.447): the lanes being turned off send a 16-symbol EIOS where the others send the 40-symbol SKP OS
                        if self.w > 1 && self.lb.is_none() {
                            let kinds: Vec<Os1b> = (0..self.w)
                                .map(|l| {
                                    let h8: [u8; 8] = self.q[l].iter().take(8).copied().collect::<Vec<_>>().try_into().unwrap();
                                    infer_os(&h8)
                                })
                                .collect();
                            if let Some(from) = kinds.iter().position(|k| *k == Os1b::Eios) {
                                let contiguous = kinds[from..].iter().all(|k| *k == Os1b::Eios);
                                let others_skp = kinds[..from].iter().all(|k| *k == Os1b::Skp);
                                if !contiguous || !others_skp {
                                    self.v("PHY6-L0P-10", format!("EIOS from lane {from} of {} lanes: {kinds:?}", self.w));
                                    self.reset();
                                    return true;
                                }
                                if !matches!(from, 1 | 2 | 4 | 8 | 16) {
                                    self.v("PHY6-L0P-02", format!("a x{from} Link after the down-size"));
                                }
                                for l in from..self.w {
                                    let e: Vec<u8> = self.q[l].iter().take(16).copied().collect();
                                    if e != super::flit::eios_1b() {
                                        self.v("PHY6-L0P-11", format!("lane {l}: EIOS {:02x?}", &e[..8]));
                                    }
                                }
                                self.control_skp_lanes(&h, from);
                                for l in 0..from {
                                    for _ in 0..40 {
                                        let b = self.q[l].pop_front().unwrap();
                                        self.dec.os_symbol(l, b, false);
                                    }
                                }
                                for l in from..self.w {
                                    for _ in 0..16 {
                                        let b = self.q[l].pop_front().unwrap();
                                        self.dec.os_symbol(l, b, true);
                                    }
                                }
                                self.dec.restart_parity();
                                self.stats.eios += 1;
                                self.set_active_width(from);
                                self.flits_since_os = 0;
                                return true;
                            }
                        }
                        self.control_skp(&h);
                        self.eat(40, false);
                        self.flits_since_os = 0;
                        true
                    }
                    Os1b::Eios => {
                        if self.head(16).is_none() {
                            return false;
                        }
                        self.eat(16, true);
                        self.stats.eios += 1;
                        if let Some(lb) = self.lb.as_mut() {
                            let ids = lb.eios();
                            self.lbv(ids);
                        }
                        self.reset();
                        self.last_eios = true;
                        true
                    }
                    Os1b::Eieos => {
                        let Some(h16) = self.head(16) else { return false };
                        if h16 != super::flit::eieos_1b() {
                            self.v("PHY6-OS-01", format!("EIEOS {h16:02x?}"));
                        }
                        self.eat(16, true);
                        self.dec.reset_lfsr();
                        self.flits_since_os = 0;
                        // training sets follow an EIEOS that ends a Data Stream
                        self.state = S6::Train;
                        true
                    }
                    Os1b::Other => {
                        let n = 256 / self.w;
                        if self.q[0].len() < n {
                            return false;
                        }
                        let lanes: Vec<Vec<u8>> = (0..self.w).map(|l| self.q[l].drain(..n).collect()).collect();
                        let f = self.dec.flit(&lanes);
                        self.flit(&f);
                        true
                    }
                }
            }
        }
    }

    /// The first `n` symbols of every lane (None until they are all there).
    fn head_lanes(&self, n: usize) -> Option<Vec<Vec<u8>>> {
        (0..self.w).all(|l| self.q[l].len() >= n).then(|| (0..self.w).map(|l| self.q[l].iter().take(n).copied().collect()).collect())
    }

    /// One TS0 / TS1 / TS2 (16 symbols per lane): descramble, then the field and sequence rules of 4.2.3.1.2 and 4.2.5.1.
    fn train_set(&mut self, w: &[Vec<u8>]) {
        let ts0 = w[0][0] == 0x33;
        for l in 0..self.w {
            let mut d = [0u8; 16];
            for i in 0..16 {
                let b = self.q[l].pop_front().unwrap();
                d[i] = if i % 8 == 0 { self.dec.os_symbol(l, b, true) } else { self.dec.scr_symbol(l, b, ts0) };
                if ts0 && i % 8 != 0 && !(i % 8 == 7 && (b == 0x00 || b == 0xFF)) && b & 0x55 != 0 {
                    self.v("PHY6-TS-03", format!("lane {l} symbol {i}: pin byte {b:#04x}"));
                }
            }
            let dc = [w[l][7] == 0x00 || w[l][7] == 0xFF, w[l][15] == 0x00 || w[l][15] == 0xFF];
            let cmp = |a: u8, b: u8| if ts0 { super::tsx::nib_of(a) == super::tsx::nib_of(b) } else { a == b };
            if (0..7).any(|i| !cmp(d[i], d[8 + i])) {
                self.v("PHY6-TS-01", format!("lane {l}: the second half differs from the first"));
            }
            for h in 0..2 {
                if dc[h] {
                    continue;
                }
                let p = d[8 * h..8 * h + 7].iter().fold(0u8, |a, b| a ^ b);
                if !cmp(p, d[8 * h + 7]) {
                    self.v("PHY6-TS-02", format!("lane {l} half {h}: parity {:#04x} carried {:#04x}", p, d[8 * h + 7]));
                }
            }
            if !ts0 {
                let (sp, rid) = ((d[5] >> 1) & 0x1F, d[5]);
                if rid & 1 != 0 || !matches!(sp, 0b00001 | 0b00011 | 0b00111 | 0b01111 | 0b11111 | 0b10111) {
                    self.v("PHY6-TS-04", format!("lane {l}: Data Rate Identifier {rid:#04x}"));
                }
                if d[6] & 0xF0 != 0 || !matches!(d[6], 0 | 1 | 2 | 4 | 5 | 6 | 8 | 12) {
                    self.v("PHY6-TS-05", format!("lane {l}: Training Control {:#04x}", d[6]));
                }
                if d[0] == 0x39 && d[1] != super::tsx::LINK_PAD_1B && d[1] & 7 != 0 {
                    self.v("PHY6-TS-06", format!("lane {l}: TS2 symbol 1 {:#04x}", d[1]));
                }
            }
            if l != 0 {
                continue;
            }
            let half = if !dc[0] { &d[..8] } else { &d[8..] };
            let Some(t) = TsMsg::from_half_1b(half.try_into().unwrap()) else { continue };
            self.stats.ts(&t);
            if let Some(lb) = self.lb.as_mut() {
                let ids = lb.ts_t(t.kind == TsKind::Ts1, t.ctl, t.ec);
                self.lbv(ids);
            }
            if t.kind != TsKind::Ts2 {
                if t.kind == TsKind::Ts1 && t.ec == 1 {
                    self.v("PHY6-EQ-01", "TS1 with Equalization Control 01b".into());
                }
                if let Some(p) = self.last_ec {
                    if t.ec != p && t.ec != (p + 1) & 3 {
                        self.v("PHY6-EQ-02", format!("EC {p} -> {}", t.ec));
                    }
                }
                self.last_ec = Some(t.ec);
            }
        }
    }

    /// A Control SKP OS (`h`: lane 0's 40 bytes; the payload of every lane is read from the queues): pattern of Table 4-54, then the PHY
    /// Payload of Table 4-55 per lane against this lane's scrambler and data parity.
    fn control_skp(&mut self, h: &[u8]) {
        self.control_skp_lanes(h, self.w);
    }

    /// [`Checker64::control_skp`] on the first `nl` lanes (the others of an L0p down-size send an EIOS).
    fn control_skp_lanes(&mut self, h: &[u8], nl: usize) {
        let want = super::flit::skp_1b([0; 8]);
        if h[..32] != want[..32] {
            self.v("PHY6-SKP-03", format!("{:02x?}", &h[..32]));
        }
        self.stats.skp_ctl += 1;
        for l in 0..nl {
            let pb: Vec<u8> = self.q[l].iter().skip(32).take(8).copied().collect();
            if pb.len() < 8 {
                continue;
            }
            let pins: [u8; 8] = pb.try_into().unwrap();
            // the payload bytes are unscrambled symbols: the pin byte is the symbol
            match super::flit::SkpPayload::from_bytes(&pins) {
                Err(e) => self.v("PHY6-SKP-04", format!("lane {l}: {e}")),
                Ok(p) => {
                    if p.lfsr_type {
                        let st = self.dec.lfsr_state(l) & 0x7F_FFFF;
                        let want = st | ((st.count_ones() & 1) << 23);
                        if p.payload != want {
                            self.v("PHY6-SKP-05", format!("lane {l}: carries {:06x}, scrambler {st:06x}", p.payload));
                        }
                    }
                    let par = self.dec.data_parity(l);
                    if p.port_parity != par || p.r1_parity != par || p.r2_parity != par {
                        self.v("PHY6-SKP-06", format!("lane {l}: parity bits {}/{}/{} computed {par}", p.port_parity, p.r1_parity, p.r2_parity));
                    }
                }
            }
        }
        self.dec.restart_parity();
    }

    fn flit(&mut self, f: &[u8; 256]) {
        self.flits += 1;
        self.flits_since_os += 1;
        if let Some(lb) = self.lb.as_mut() {
            let ids = lb.data();
            self.lbv(ids);
        }
        let width = self.w;
        if let Some(lim) = os_interval_flits(width, true, self.sris)
            && self.flits_since_os > lim {
                self.v("PHY6-SKP-02", format!("{} flits without an OS (limit {lim})", self.flits_since_os));
                self.flits_since_os = 0;
            }
        match parse_flit(f) {
            Err(FlitError::Ecc) => self.v("PHY6-FLT-02", "uncorrectable ECC group".into()),
            Err(FlitError::Crc) => self.v("PHY6-FLT-01", "CRC".into()),
            Ok(p) => self.dlp(&p.dlp),
        }
    }

    fn dlp(&mut self, d: &Dlp) {
        match d.usage {
            USAGE_PAYLOAD => {
                self.saw_non_idle = true;
                if d.replay == 0 && d.seq == 0 {
                    self.v("PHY6-DLP-02", "payload flit with sequence number 0".into());
                }
            }
            USAGE_NOP => {
                let idle = d.seq == 0 && d.replay == 0;
                if idle && (d.prior_payload || d.optimized) {
                    self.v("PHY6-DLP-01", "IDLE flit with DLP bits set".into());
                } else if idle && self.saw_non_idle {
                    self.v("PHY6-DLP-04", "IDLE flit after a non-IDLE flit".into());
                } else if !idle {
                    self.saw_non_idle = true;
                }
            }
            _ => self.v("PHY6-DLP-03", format!("usage {}", d.usage)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::block::{LaneCfg, LaneTx, SYNC_DATA, SYNC_OS};
    use super::super::flit::{eieos_1b, eios_1b, sds_1b};
    use super::super::flitio::{build_flit, Dlp, LaneEncoder};
    use super::super::link::{Row, SpecLink};
    use super::super::link6::Flit6Link;
    use super::super::PhyMode;
    use super::*;
    use crate::flit6_codec::flit6_ecc_encode;

    /// Builds a 128b/130b wire out of the spec primitives, block by block (so a test controls every defect).
    struct B {
        w: usize,
        rate: Rate,
        lanes: Vec<LaneTx>,
        rows: Vec<Row>,
    }

    impl B {
        fn new(w: usize, rate: Rate) -> Self {
            B { w, rate, lanes: (0..w).map(|l| LaneTx::new(l, LaneCfg { rate, flit: false, precode: false })).collect(), rows: vec![] }
        }

        fn put(&mut self, sync: u8, blocks: Vec<Vec<u8>>) {
            let n = blocks[0].len();
            for t in 0..n {
                let mut r = [0u16; 16];
                for l in 0..self.w {
                    r[l] = pins::pack(if t == 0 { sync } else { 0 }, blocks[l][t]);
                }
                self.rows.push(r);
            }
        }

        fn os(&mut self, s: &[u8]) {
            let b = (0..self.w).map(|l| self.lanes[l].os_block(s)).collect();
            self.put(SYNC_OS, b);
        }

        fn data(&mut self, flat: &[u8]) {
            assert_eq!(flat.len(), 16 * self.w);
            let b = (0..self.w)
                .map(|l| {
                    let mut p = [0u8; 16];
                    for (t, x) in p.iter_mut().enumerate() {
                        *x = flat[t * self.w + l];
                    }
                    self.lanes[l].data_block(&p).to_vec()
                })
                .collect();
            self.put(SYNC_DATA, b);
        }

        fn idl(&mut self) {
            self.data(&vec![0; 16 * self.w]);
        }

        fn eds(&mut self) {
            let mut f = vec![0u8; 16 * self.w];
            let n = f.len();
            f[n - 4..].copy_from_slice(&tokens::EDS);
            self.data(&f);
        }

        fn start(&mut self) {
            self.os(&os::eieos(self.rate));
            if self.rate >= Rate::G4 {
                self.ctl_skp();
            }
            self.os(&os::sds(self.rate));
        }

        fn ctl_skp(&mut self) {
            let b = (0..self.w).map(|l| self.lanes[l].skp_ctl(3, 0)).collect();
            self.put(SYNC_OS, b);
        }

        /// A correct Standard SKP after a Data Block (the stream is in the state the checker expects).
        fn skp(&mut self) {
            let b = (0..self.w).map(|l| self.lanes[l].skp_std(3, true)).collect();
            self.put(SYNC_OS, b);
        }

        fn run(&self, precode: bool) -> Checker128 {
            let mut c = Checker128::new(self.w, self.rate, precode);
            for r in &self.rows {
                c.clock(r);
            }
            c
        }
    }

    /// `id` and nothing else at the default revision, and at every Base revision exactly `id` where the rule exists there and nothing where it
    /// does not (a rule that did not exist is off).
    fn only(c: &Checker128, id: &'static str) {
        assert_eq!(c.ids(), vec![id], "{:?}", c.violations);
        for rev in crate::specrev::SpecRev::ALL {
            let want = if rev == crate::specrev::SpecRev::V6_0 || crate::specrev::test_applies(id, rev.index()) { vec![id] } else { vec![] };
            assert_eq!(c.ids_at(rev_filter(rev)), want, "{id} at spec_rev {}", rev.label());
        }
    }

    fn rev_filter(rev: crate::specrev::SpecRev) -> crate::specrev::RevFilter {
        crate::specrev::RevFilter { rev, applies: crate::specrev::test_applies }
    }

    #[test]
    fn rule_table_ids_are_unique_cited_and_documented() {
        let md = include_str!("../../../../docs/ref/pcie-phy/rules.md");
        let mut seen = std::collections::HashSet::new();
        for r in RULES {
            assert!(seen.insert(r.id), "duplicate {}", r.id);
            assert!(!r.cite.is_empty() && !r.text.is_empty());
            assert!(md.contains(r.id), "{} missing from rules.md", r.id);
        }
        assert!(RULES.len() >= 30);
    }

    #[test]
    fn a_clean_stream_has_no_violations_at_every_rate() {
        for rate in [Rate::G3, Rate::G4, Rate::G5] {
            let mut b = B::new(4, rate);
            b.start();
            b.idl();
            b.idl();
            b.eds();
            b.skp();
            b.idl();
            b.eds();
            let (e, ts) = (os::eieos(rate), os::Ts::new(false, 0x0e));
            let _ = (e, ts);
            let c = b.run(false);
            assert!(c.violations.is_empty(), "{rate:?}: {:?}", c.violations);
            assert!(c.blocks >= 7);
        }
    }

    #[test]
    fn the_spec_shim_output_is_clean_for_the_checker() {
        for (g, pre) in [(3u8, false), (4, false), (5, false), (5, true)] {
            for w in [1usize, 4, 16] {
                let rate = Rate::from_gen(g as u32).unwrap();
                let (mut a, mut c) = (SpecLink::new(w), Checker128::new(w, rate, pre));
                a.skp_interval = 6;
                let m = PhyMode { block: true, rate_gen: g, flit: false, tx_precode: pre, rx_precode: pre };
                let mut pk = vec![crate::specphy::stream::legacy::STP, 0, 7];
                pk.extend((0..24).map(|i| i as u16));
                pk.push(crate::specphy::stream::legacy::END);
                for t in 0..4000usize {
                    a.set_mode(m);
                    let mut row = [0u16; 16];
                    if t % 7 == 0 && t / 7 < pk.len() {
                        row[0] = pk[t / 7];
                    }
                    let (wire, _) = a.tx_clock(&row, false);
                    c.clock(&wire);
                }
                assert!(c.violations.is_empty(), "gen {g} precode {pre} w {w}: {:?}", c.violations);
                assert!(c.blocks > 50 && a.stats.tx_skp > 3);
            }
        }
    }

    // ---- Polling.Compliance patterns (4.2.9 .. 4.2.17)

    /// A 128b/130b compliance wire of `n` blocks from [`compl`], with the block `at` of lane `lane` replaced by `f(block bytes)` (and its sync header).
    fn cmp128_wire(rate: Rate, ix: u8, modified: bool, n: u32, defect: &dyn Fn(usize, u32, &mut u8, &mut Vec<u8>)) -> Checker128 {
        use super::super::compl::{self, Blk128};
        let w = 2;
        let mut b = B::new(w, rate);
        let preset = 4u8;
        for i in 0..n {
            let mut blocks: Vec<(u8, Vec<u8>)> = vec![];
            for l in 0..w {
                let (mut sync, mut bytes) = match if modified { compl::mod128_block(i, ix) } else { compl::comp128_block(l, i, ix, preset) } {
                    Blk128::Os(p) => (SYNC_OS, b.lanes[l].os_block(&p)),
                    Blk128::Eieos => (SYNC_OS, b.lanes[l].os_block(&os::eieos(rate))),
                    Blk128::Idle => (SYNC_DATA, b.lanes[l].data_block(&[0; 16]).to_vec()),
                    Blk128::Skp => {
                        let mut v = os::skp_std(rate, 3, b.lanes[l].lfsr.state, 0, false);
                        let m = v.len();
                        v[m - 3..].copy_from_slice(&[0xAA, 0x80, !0x80]);
                        (SYNC_OS, b.lanes[l].os_block(&v))
                    }
                };
                defect(l, i, &mut sync, &mut bytes);
                blocks.push((sync, bytes));
            }
            // blocks are put lane by lane with their own sync headers
            let len = blocks.iter().map(|x| x.1.len()).max().unwrap();
            for t in 0..len {
                let mut r = [0u16; 16];
                for l in 0..w {
                    r[l] = pins::pack(if t == 0 { blocks[l].0 } else { 0 }, blocks[l].1.get(t).copied().unwrap_or(0));
                }
                b.rows.push(r);
            }
        }
        let mut c = Checker128::new(w, rate, false).with_compliance(modified, None);
        for r in &b.rows {
            c.clock(r);
        }
        c
    }

    #[test]
    fn neg_phy_cmp_01_to_05_at_128b() {
        let none = |_: usize, _: u32, _: &mut u8, _: &mut Vec<u8>| {};
        for (rate, ix) in [(Rate::G3, 2u8), (Rate::G5, 4)] {
            let per = super::super::compl::comp128_period(ix);
            let c = cmp128_wire(rate, ix, false, per * 2 + 3, &none);
            assert!(c.violations.is_empty(), "{rate:?}: {:?}", c.violations);
            // CMP-01: one byte of block 2 on lane 1
            let c = cmp128_wire(rate, ix, false, per + 3, &|l, i, _, b| {
                if l == 1 && i == per + 1 {
                    b[3] ^= 0x10;
                }
            });
            only(&c, "PHY-CMP-01");
            // CMP-02: symbol 7 is not {P, ~P}
            let c = cmp128_wire(rate, ix, false, 4, &|l, i, _, b| {
                if l == 0 && i == 1 {
                    b[7] ^= 0x01;
                }
            });
            only(&c, "PHY-CMP-02");
            // CMP-03: a Data Block (sync 10b) where block 1 is due
            let c = cmp128_wire(rate, ix, false, per + 1, &|l, i, sync, _| {
                if l == 0 && i == per {
                    *sync = SYNC_DATA;
                }
            });
            assert!(c.ids().contains(&"PHY-CMP-03"), "{:?}", c.violations);
            // CMP-04: a Data Block that does not descramble to idle symbols
            let c = cmp128_wire(rate, ix, false, 8, &|l, i, _, b| {
                if l == 1 && i == 6 {
                    b[5] ^= 0x01;
                }
            });
            only(&c, "PHY-CMP-04");
        }
        // Modified Compliance Pattern: the SKP OS carries AAh, Error_Status, ~Error_Status
        let c = cmp128_wire(Rate::G3, 2, true, 260, &none);
        assert!(c.violations.is_empty(), "{:?}", c.violations);
        let c = cmp128_wire(Rate::G3, 2, true, 260, &|l, i, _, b| {
            if l == 0 && i == 257 {
                b[15] ^= 0x01;
            }
        });
        only(&c, "PHY-CMP-05");
    }

    #[test]
    fn neg_phy_cmp_06_jitter_pattern_lane() {
        use super::super::compl::Pat;
        let w = 2;
        let mut b = B::new(w, Rate::G4);
        for i in 0..4u32 {
            let bytes: Vec<Vec<u8>> = (0..w).map(|l| b.lanes[l].os_block(&if i == 2 && l == 0 { [0x55, 0x55, 0x55, 0x54, 0x55, 0x55, 0x55, 0x55, 0x55, 0x55, 0x55, 0x55, 0x55, 0x55, 0x55, 0x55] } else { [0x55; 16] })).collect();
            b.put(SYNC_OS, bytes);
        }
        let mut c = Checker128::new(w, Rate::G4, false).with_compliance(false, Some((Pat::Jitter, None)));
        for r in &b.rows {
            c.clock(r);
        }
        only(&c, "PHY-CMP-06");
    }

    /// 8b/10b: the symbols of lane `l` from [`compl::sym8`] through the encoder, with `f` free to change one symbol.
    fn cmp8_run(modified: bool, n: u64, f: &dyn Fn(usize, u64, &mut (u8, bool))) -> super::super::checker8::Checker8 {
        use super::super::compl;
        use super::super::enc8::Encoder;
        let w = 3;
        let mut enc: Vec<Encoder> = (0..w).map(Encoder::new).collect();
        let mut c = super::super::checker8::Checker8::new(w, 0).with_compliance(modified);
        for i in 0..n {
            let mut r = [0u16; 16];
            for l in 0..w {
                let mut sy = compl::sym8(l, i, modified, 0x90);
                f(l, i, &mut sy);
                r[l] = enc[l].encode(sy.0, sy.1);
            }
            c.clock(&r);
        }
        c
    }

    #[test]
    fn neg_phy_cmp_07_and_08_at_8b10b() {
        for modified in [false, true] {
            let c = cmp8_run(modified, 400, &|_, _, _| {});
            assert!(c.violations.is_empty(), "{modified}: {:?}", c.violations);
            // CMP-07: a symbol of the sequence is wrong (the D10.2 of lane 1)
            let c = cmp8_run(modified, 100, &|l, i, s| {
                if l == 1 && i == 3 {
                    *s = (0x4B, false);
                }
            });
            assert_eq!(c.ids(), vec!["PHY-CMP-07"], "{modified}: {:?}", c.violations);
        }
        // CMP-08: the two error status symbols differ
        let c = cmp8_run(true, 100, &|l, i, s| {
            if l == 1 && i == 5 {
                *s = (0x91, false);
            }
        });
        assert_eq!(c.ids(), vec!["PHY-CMP-08"], "{:?}", c.violations);
    }

    #[test]
    fn neg_phy6_cmp_01_and_02_at_64_gts() {
        use super::super::compl::{self, Blk1b, Pat};
        let w = 2;
        let run = |special: Option<(Pat, Option<u8>)>, n: u32, f: &dyn Fn(usize, u32, &mut Vec<u8>)| {
            let mut enc = LaneEncoder::new(w, false);
            let mut rows: Vec<Row> = vec![];
            for i in 0..n {
                let mut per: Vec<Vec<u8>> = vec![];
                for l in 0..w {
                    let sp = special.and_then(|(p, ln)| ln.is_none_or(|x| usize::from(x) == l % 8).then_some(p));
                    let mut v: Vec<u8> = match (sp, compl::comp1b_block(l, i)) {
                        (Some(Pat::ToggleHigh), _) => vec![compl::toggle1b_byte(true); 16],
                        (_, Blk1b::Raw(b)) => b.to_vec(),
                        (_, Blk1b::Eieos) => {
                            let v = eieos_1b().to_vec();
                            let o: Vec<u8> = v.iter().map(|&x| enc.os_symbol(l, x, true)).collect();
                            enc.reset_lfsr();
                            o
                        }
                        (_, _) => (0..16).map(|_| enc.scr_symbol(l, 0, false)).collect(),
                    };
                    f(l, i, &mut v);
                    per.push(v);
                }
                for t in 0..16 {
                    let mut r = [0u16; 16];
                    for l in 0..w {
                        r[l] = per[l][t] as u16;
                    }
                    rows.push(r);
                }
            }
            let mut c = Checker64::new(w, false, false).with_compliance(false, special);
            for r in &rows {
                c.clock(r);
            }
            c
        };
        let c = run(None, compl::COMP1B_PERIOD + 4, &|_, _, _| {});
        assert!(c.violations.is_empty(), "{:?}", c.violations);
        // a flipped byte in the per-lane block 5 of lane 1
        let c = run(None, 10, &|l, i, v| {
            if l == 1 && i == 4 {
                v[4] ^= 0x04;
            }
        });
        only64(&c, "PHY6-CMP-01");
        // a Toggle Pattern block with a wrong symbol
        let c = run(Some((Pat::ToggleHigh, Some(0))), 3, &|l, i, v| {
            if l == 0 && i == 1 {
                v[9] = 0xCD;
            }
        });
        assert!(c.ids().contains(&"PHY6-CMP-02"), "{:?}", c.violations);
    }

    // ---- L0p (4.2.6.7), 128b/130b Flit Mode: a wire of `w` lanes whose blocks and electrical idle masks are built lane by lane

    struct LW {
        w: usize,
        lanes: Vec<LaneTx>,
        rows: Vec<(Row, u16)>,
        rate: Rate,
    }

    impl LW {
        fn new(w: usize) -> LW {
            let rate = Rate::G3;
            LW { w, lanes: (0..w).map(|l| LaneTx::new(l, LaneCfg { rate, flit: true, precode: false })).collect(), rows: vec![], rate }
        }

        /// One block time: `blocks[l]` (a lane that sends nothing: None) with its sync header, `idle` the mask of lanes in electrical idle.
        fn time(&mut self, blocks: Vec<Option<(u8, Vec<u8>)>>, idle: u16) {
            let n = blocks.iter().flatten().map(|b| b.1.len()).max().unwrap_or(16);
            for t in 0..n {
                let mut r = [0u16; 16];
                for l in 0..self.w {
                    if let Some((sy, by)) = &blocks[l] {
                        r[l] = pins::pack(if t == 0 { *sy } else { 0 }, by.get(t).copied().unwrap_or(0));
                    }
                }
                self.rows.push((r, idle));
            }
        }

        fn flit(&mut self, aw: usize, seq: u16, idle: u16, act: &mut dyn FnMut(&mut LW, usize, usize) -> Option<(u8, Vec<u8>)>) {
            let f = build_flit(&[7; 40], &Dlp { usage: 1, seq, ..Default::default() });
            let lanes = super::super::flit::stripe(&f, aw);
            let nb = lanes[0].len() / 16;
            for blk in 0..nb {
                let mut v: Vec<Option<(u8, Vec<u8>)>> = vec![];
                for l in 0..self.w {
                    if l < aw {
                        let p: [u8; 16] = lanes[l][16 * blk..16 * blk + 16].try_into().unwrap();
                        v.push(Some((SYNC_DATA, self.lanes[l].data_block(&p).to_vec())));
                    } else {
                        v.push(act(self, l, blk));
                    }
                }
                self.time(v, idle);
            }
        }

        fn os(&mut self, l: usize, s: &[u8]) -> Option<(u8, Vec<u8>)> {
            Some((SYNC_OS, self.lanes[l].os_block(s)))
        }

        fn start(&mut self) {
            let r = self.rate;
            let v: Vec<_> = (0..self.w).map(|l| self.os(l, &os::eieos(r))).collect();
            self.time(v, 0);
            let v: Vec<_> = (0..self.w).map(|l| self.os(l, &os::sds(r))).collect();
            self.time(v, 0);
            let v: Vec<_> = (0..self.w).map(|l| Some((SYNC_OS, self.lanes[l].skp_ctl(3, 0)))).collect();
            self.time(v, 0);
        }

        /// A SKP OS block time over the lanes below `skp_to`; the lanes from `eios_from` to `aw` send an EIOS instead.
        fn skp(&mut self, aw: usize, eios_from: usize, extra: &dyn Fn(&mut LW, usize) -> Option<(u8, Vec<u8>)>, idle: u16) {
            let v: Vec<_> = (0..self.w)
                .map(|l| {
                    if l < eios_from {
                        Some((SYNC_OS, self.lanes[l].skp_std(3, true)))
                    } else if l < aw {
                        self.os(l, &os::EIOS)
                    } else {
                        extra(self, l)
                    }
                })
                .collect();
            self.time(v, idle);
        }

        fn run(&self) -> Checker128 {
            let mut c = Checker128::new(self.w, self.rate, false).with_flit(true);
            for (r, m) in &self.rows {
                c.clock_masked(r, *m);
            }
            c
        }
    }

    fn no_act(_: &mut LW, _: usize, _: usize) -> Option<(u8, Vec<u8>)> {
        None
    }

    /// Down-size x4 -> x2 (the wire of a clean run; `eios_from`: the first lane that sends the EIOS) and what follows on the lanes that went off.
    fn l0p_down(eios_from: usize, idle_ns: u32, idle_mask_during: u16, after: &dyn Fn(&mut LW)) -> Checker128 {
        let mut w = LW::new(4);
        w.start();
        for i in 0..4 {
            w.flit(4, 1 + 2 * i, 0, &mut no_act);
        }
        w.skp(4, eios_from, &|_, _| None, 0);
        // the lanes that went off: electrical idle for `idle_ns` (one row = 1 ns at 8.0 GT/s)
        let off_mask: u16 = 0b1100;
        for i in 0..4 {
            w.flit(eios_from.min(2), 9 + 2 * i, off_mask, &mut no_act);
        }
        let _ = (idle_ns, idle_mask_during);
        after(&mut w);
        w.run()
    }

    #[test]
    fn neg_phy6_l0p_01_to_04_down_size() {
        // clean
        let c = l0p_down(2, 0, 0, &|_| {});
        assert!(c.violations.is_empty(), "{:?}", c.violations);
        assert_eq!(c.active_width(), 2);
        // L0P-01: lane 2 sends the EIOS, lane 3 a SKP OS (not a contiguous set from the top)
        let mut w = LW::new(4);
        w.start();
        w.flit(4, 1, 0, &mut no_act);
        let v: Vec<_> = (0..4)
            .map(|l| if l == 2 { w.os(l, &os::EIOS) } else { Some((SYNC_OS, w.lanes[l].skp_std(3, true))) })
            .collect();
        w.time(v, 0);
        let e: Vec<_> = (0..4).map(|l| w.os(l, &os::eieos(Rate::G3))).collect();
        w.time(e, 0);
        assert_eq!(w.run().ids(), vec!["PHY6-L0P-01"]);
        // L0P-01: the EIOS lanes' neighbours send Data Blocks, not the SKP OS
        let mut w = LW::new(4);
        w.start();
        w.flit(4, 1, 0, &mut no_act);
        let f = build_flit(&[7; 40], &Dlp { usage: 1, seq: 3, ..Default::default() });
        let ln = super::super::flit::stripe(&f, 4);
        let v: Vec<_> = (0..4)
            .map(|l| if l >= 2 { w.os(l, &os::EIOS) } else { Some((SYNC_DATA, w.lanes[l].data_block(&ln[l][..16].try_into().unwrap()).to_vec())) })
            .collect();
        w.time(v, 0);
        w.flit(4, 5, 0, &mut no_act);
        assert!(w.run().ids().contains(&"PHY6-L0P-01"));
        // L0P-02: a x3 Link (only lane 3 sends the EIOS)
        let mut w = LW::new(4);
        w.start();
        w.flit(4, 1, 0, &mut no_act);
        w.skp(4, 3, &|_, _| None, 0);
        let e: Vec<_> = (0..4).map(|l| if l < 3 { w.os(l, &os::eieos(Rate::G3)) } else { None }).collect();
        w.time(e, 0b1000);
        assert_eq!(w.run().ids(), vec!["PHY6-L0P-02"]);
        // L0P-03: the lanes that went off are not marked idle (they sit silent) for a while
        let mut w = LW::new(4);
        w.start();
        w.flit(4, 1, 0, &mut no_act);
        w.skp(4, 2, &|_, _| None, 0);
        for i in 0..2 {
            w.flit(2, 3 + 2 * i, 0, &mut no_act);
        }
        assert!(w.run().ids().contains(&"PHY6-L0P-03"), "{:?}", w.run().violations);
        // L0P-04: lane 2 starts again after 10 ns of electrical idle (an EIEOS): the lane carries nothing for 10 rows
        let mut w = LW::new(4);
        w.start();
        w.flit(4, 1, 0, &mut no_act);
        w.skp(4, 2, &|_, _| None, 0);
        // lanes 0 and 1 go on (an EIEOS block time closes their SKP OS: 16 ns of idle on lanes 2 and 3), then lane 2 starts with an EIEOS
        let e: Vec<_> = (0..4).map(|l| if l < 2 { w.os(l, &os::eieos(Rate::G3)) } else { None }).collect();
        w.time(e, 0b1100);
        let e: Vec<_> = (0..4).map(|l| if l == 2 { w.os(l, &os::eieos(Rate::G3)) } else { None }).collect();
        w.time(e, 0b1000);
        let c = w.run();
        assert_eq!(c.ids(), vec!["PHY6-L0P-04"], "{:?}", c.violations);
        // the same restart after the 20 ns of the minimum is clean
        let mut w = LW::new(4);
        w.start();
        w.flit(4, 1, 0, &mut no_act);
        w.skp(4, 2, &|_, _| None, 0);
        let e: Vec<_> = (0..4).map(|l| if l < 2 { w.os(l, &os::eieos(Rate::G3)) } else { None }).collect();
        w.time(e, 0b1100);
        for _ in 0..5 {
            w.rows.push(([0u16; 16], 0b1100));
        }
        let e: Vec<_> = (0..4).map(|l| if l == 2 { w.os(l, &os::eieos(Rate::G3)) } else { None }).collect();
        w.time(e, 0b1000);
        assert!(w.run().violations.is_empty(), "{:?}", w.run().violations);
    }

    /// Up-size x2 -> x4 (4.2.6.7 p.447): the lanes being activated send an EIEOS, TS1, TS2, the SDS just before the SKP OS that joins them.
    fn l0p_up(seq: &[char], skp_follows: bool, width_after: usize) -> Checker128 {
        let mut w = LW::new(4);
        w.start();
        w.flit(4, 1, 0, &mut no_act);
        w.skp(4, 2, &|_, _| None, 0);
        for i in 0..2 {
            w.flit(2, 3 + 2 * i, 0b1100, &mut no_act);
        }
        // one block time per element of `seq` on lanes 2 and 3 while lanes 0 and 1 carry flits (two blocks per flit at x2 would be 8: use one flit per 8)
        let rate = Rate::G3;
        let mut i = 0usize;
        while i < seq.len() {
            let chunk: Vec<char> = seq[i..(i + 8).min(seq.len())].to_vec();
            w.flit(2, 20 + 2 * (i / 8) as u16, 0b0000, &mut |w: &mut LW, l, blk| {
                let c = chunk.get(blk).copied();
                match c {
                    Some('E') => w.os(l, &os::eieos(rate)),
                    Some('1') => {
                        let mut t = ts1(0);
                        t.rate_id = 0x0E;
                        w.os(l, &t.syms_128())
                    }
                    Some('2') => {
                        let mut t = TsMsg::new(TsKind::Ts2);
                        t.link = 0;
                        t.lane = l as u8;
                        t.rate_id = 0x0E;
                        w.os(l, &t.syms_128())
                    }
                    Some('S') => w.os(l, &os::sds(rate)),
                    _ => None,
                }
            });
            i += 8;
        }
        if skp_follows {
            let v: Vec<_> = (0..4).map(|l| Some((SYNC_OS, w.lanes[l].skp_std(3, true)))).collect();
            w.time(v, 0);
        } else {
            // a TS2 where the SKP OS is due
            w.flit(2, 41, 0, &mut |w: &mut LW, l, _| {
                let mut t = TsMsg::new(TsKind::Ts2);
                t.link = 0;
                t.lane = l as u8;
                t.rate_id = 0x0E;
                w.os(l, &t.syms_128())
            });
        }
        if width_after == 4 {
            for i in 0..2 {
                w.flit(4, 43 + 2 * i, 0, &mut no_act);
            }
        }
        w.run()
    }

    #[test]
    fn neg_phy6_l0p_05_and_06_up_size() {
        // each element is one block time on lanes 2 and 3 (two per flit of x2: 8 elements per flit, one per two block times)
        let seq = |a: usize, b: usize, tail: &str| -> Vec<char> { format!("E{}{}{}", "1".repeat(a), "2".repeat(b), tail).chars().collect() };
        let clean = seq(9, 13, "S");
        assert_eq!(clean.len() % 8, 0);
        let c = l0p_up(&clean, true, 4);
        assert!(c.violations.is_empty(), "{:?}", c.violations);
        assert_eq!(c.active_width(), 4);
        // L0P-05: the lane starts with a TS1 and no EIEOS; TS1 after TS2; the SDS before any TS2
        let no_eieos: Vec<char> = format!("{}{}S", "1".repeat(10), "2".repeat(13)).chars().collect();
        let c = l0p_up(&no_eieos, true, 4);
        assert!(c.ids().contains(&"PHY6-L0P-05"), "{:?}", c.violations);
        let ts1_after_ts2 = seq(9, 12, "12S");
        let c = l0p_up(&ts1_after_ts2, true, 4);
        assert!(c.ids().contains(&"PHY6-L0P-05"), "{:?}", c.violations);
        let sds_early: Vec<char> = format!("E{}S{}", "1".repeat(9), "S".repeat(5)).chars().collect();
        let c = l0p_up(&sds_early, true, 4);
        assert!(c.ids().contains(&"PHY6-L0P-05"), "{:?}", c.violations);
        // L0P-06: no SKP OS after the SDS
        let c = l0p_up(&clean, false, 2);
        assert!(c.ids().contains(&"PHY6-L0P-06"), "{:?}", c.violations);
    }

    fn lb128_run(b: &B, lead: bool, ei_rows: u32, then: Option<&B>) -> Checker128 {
        let mut c = Checker128::new(b.w, b.rate, false).with_loopback(lead);
        for r in &b.rows {
            c.clock(r);
        }
        for _ in 0..ei_rows {
            c.idle();
        }
        if let Some(t) = then {
            for r in &t.rows {
                c.clock(r);
            }
        }
        c
    }

    fn lb_ts(loopback: bool) -> Vec<u8> {
        let mut t = ts1(0);
        t.ctl = if loopback { 0x04 } else { 0 };
        t.rate_id = 0x0E;
        t.syms_128().to_vec()
    }

    /// The Lead of Loopback (4.2.7.10) at 8.0 GT/s: clean runs, then one defect per rule.
    #[test]
    fn neg_phy_lbk_01_to_04() {
        let rate = Rate::G3;
        let ei_1ms = 1_000_000;
        let restart = || {
            let mut b = B::new(4, rate);
            b.os(&os::eieos(rate));
            b
        };
        let entry = |n: usize, lb: bool| {
            let mut b = restart();
            for _ in 0..n {
                b.os(&lb_ts(lb));
            }
            b.os(&os::EIOS);
            b
        };
        let exit_after_data = |eios: usize| {
            let mut b = restart();
            for _ in 0..3 {
                b.idl();
            }
            for _ in 0..eios {
                b.os(&os::EIOS);
            }
            b
        };
        // clean: the rate-change EIOSQ after 16 TS1 and 1 ms of idle, and Loopback.Exit (eight EIOS and 2 ms)
        let c = lb128_run(&entry(16, true), true, ei_1ms, Some(&restart()));
        assert!(c.violations.is_empty(), "{:?}", c.violations);
        let c = lb128_run(&exit_after_data(8), true, 2 * ei_1ms, Some(&restart()));
        assert!(c.violations.is_empty(), "{:?}", c.violations);
        // the same stream checked as a Follower's: no 16 TS1 rule, no idle rule
        let c = lb128_run(&entry(2, true), false, 10, Some(&restart()));
        assert!(c.violations.is_empty(), "{:?}", c.violations);
        only(&lb128_run(&entry(16, false), true, ei_1ms, Some(&restart())), "PHY-LBK-01");
        only(&lb128_run(&entry(15, true), true, ei_1ms, Some(&restart())), "PHY-LBK-02");
        only(&lb128_run(&exit_after_data(1), true, 2 * ei_1ms, Some(&restart())), "PHY-LBK-03");
        // an EIOS in the middle of the Active data stream
        let mut b = restart();
        b.idl();
        b.os(&os::EIOS);
        b.idl();
        only(&lb128_run(&b, true, 0, None), "PHY-LBK-03");
        only(&lb128_run(&entry(16, true), true, ei_1ms - 1000, Some(&restart())), "PHY-LBK-04");
        only(&lb128_run(&exit_after_data(8), true, ei_1ms, Some(&restart())), "PHY-LBK-04");
    }

    #[test]
    fn neg_phy_wid_01_x12_is_not_a_6_0_width() {
        let row = [0u16; 16];
        let mut c = Checker128::new(12, Rate::G3, false);
        c.clock(&row);
        only(&c, "PHY-WID-01");
        let mut c = Checker128::new(12, Rate::G3, false).allow_x12();
        c.clock(&row);
        assert!(c.violations.is_empty());
        let mut c = Checker128::new(3, Rate::G3, false).allow_x12();
        c.clock(&row);
        only(&c, "PHY-WID-01");
    }

    /// PHY-WID-01 is a limit that changed: x12 is a Link width (and x32, which a 16-lane pin row cannot carry) in Base 1.0 to 5.0 and not in 6.0. The checker takes the width list of its
    /// revision (a rebuilt checker, not a filter: the rule exists at every revision, its width list differs).
    #[test]
    fn neg_phy_wid_01_x12_and_x32_by_spec_rev() {
        for rev in crate::specrev::SpecRev::ALL {
            let mut c = Checker128::new(12, Rate::G3, false).with_spec_rev(crate::specrev::RevFilter { rev, applies: |_, _| true });
            c.clock(&[pins::pack(0, 0); 16]);
            let want = if rev < crate::specrev::SpecRev::V6_0 { vec![] } else { vec!["PHY-WID-01"] };
            assert_eq!(c.ids(), want, "x12 at spec_rev {}", rev.label());
            // a width that no revision has
            let mut c = Checker128::new(3, Rate::G3, false).with_spec_rev(crate::specrev::RevFilter { rev, applies: |_, _| true });
            c.clock(&[pins::pack(0, 0); 16]);
            assert_eq!(c.ids(), vec!["PHY-WID-01"], "x3 at spec_rev {}", rev.label());
        }
    }

    #[test]
    fn neg_phy_sync_01_header_11b() {
        let mut b = B::new(4, Rate::G3);
        b.start();
        b.idl();
        for l in 0..4 {
            let r = b.rows.len() - 16;
            b.rows[r][l] = pins::pack(3, b.rows[r][l] as u8);
        }
        only(&b.run(false), "PHY-SYNC-01");
    }

    #[test]
    fn neg_phy_sync_02_lanes_disagree() {
        let mut b = B::new(4, Rate::G3);
        b.start();
        b.idl();
        let r = b.rows.len() - 16;
        b.rows[r][1] = pins::pack(1, b.rows[r][1] as u8);
        only(&b.run(false), "PHY-SYNC-02");
    }

    #[test]
    fn neg_phy_blk_01_stream_not_started_by_eieos() {
        let mut b = B::new(4, Rate::G3);
        b.os(&os::Ts::new(false, 0x0e).symbols((None, None)));
        b.os(&os::sds(Rate::G3));
        b.idl();
        only(&b.run(false), "PHY-BLK-01");
    }

    #[test]
    fn neg_phy_blk_02_sds_not_after_eieos() {
        let mut b = B::new(4, Rate::G3);
        b.os(&os::eieos(Rate::G3));
        b.os(&os::FTS);
        b.os(&os::sds(Rate::G3));
        b.idl();
        only(&b.run(false), "PHY-BLK-02");
    }

    #[test]
    fn neg_phy_blk_03_data_before_sds() {
        let mut b = B::new(4, Rate::G3);
        b.os(&os::eieos(Rate::G3));
        b.idl();
        only(&b.run(false), "PHY-BLK-03");
    }

    #[test]
    fn neg_phy_eds_01_os_after_data_without_eds() {
        let mut b = B::new(4, Rate::G3);
        b.start();
        b.idl();
        b.skp();
        b.idl();
        only(&b.run(false), "PHY-EDS-01");
    }

    #[test]
    fn neg_phy_eds_02_data_after_eds() {
        let mut b = B::new(4, Rate::G3);
        b.start();
        b.eds();
        b.idl();
        only(&b.run(false), "PHY-EDS-02");
    }

    #[test]
    fn neg_phy_eds_03_not_in_the_last_dw() {
        let mut b = B::new(4, Rate::G3);
        b.start();
        let mut f = vec![0u8; 64];
        f[8..12].copy_from_slice(&tokens::EDS);
        b.data(&f);
        b.idl();
        only(&b.run(false), "PHY-EDS-03");
    }

    #[test]
    fn neg_phy_tok_01_frame_crc() {
        let mut b = B::new(4, Rate::G3);
        b.start();
        let mut f = vec![0u8; 64];
        let mut t = tokens::stp(6, 5);
        t[2] ^= 0x10;
        f[..4].copy_from_slice(&t);
        b.data(&f);
        only(&b.run(false), "PHY-TOK-01");
    }

    #[test]
    fn neg_phy_tok_02_undefined_token() {
        let mut b = B::new(4, Rate::G3);
        b.start();
        let mut f = vec![0u8; 64];
        f[0] = 0x55;
        b.data(&f);
        only(&b.run(false), "PHY-TOK-02");
    }

    #[test]
    fn neg_phy_tok_03_edb_without_tlp() {
        let mut b = B::new(4, Rate::G3);
        b.start();
        let mut f = vec![0u8; 64];
        f[..4].copy_from_slice(&tokens::EDB);
        b.data(&f);
        only(&b.run(false), "PHY-TOK-03");
    }

    #[test]
    fn neg_phy_tok_04_tlp_length() {
        let mut b = B::new(4, Rate::G3);
        b.start();
        let mut f = vec![0u8; 64];
        f[..4].copy_from_slice(&tokens::stp(3, 1));
        b.data(&f);
        only(&b.run(false), "PHY-TOK-04");
    }

    #[test]
    fn neg_phy_os_01_eieos_pattern() {
        let mut b = B::new(4, Rate::G3);
        b.os(&os::eieos(Rate::G4)); // the 16 GT/s pattern at 8 GT/s
        for l in &mut b.lanes {
            l.lfsr.reset(); // an EIEOS re-initialises the LFSR whatever its pattern
        }
        b.os(&os::sds(Rate::G3));
        b.idl();
        only(&b.run(false), "PHY-OS-01");
    }

    #[test]
    fn neg_phy_os_02_unknown_os() {
        let mut b = B::new(4, Rate::G3);
        b.start();
        b.eds();
        b.os(&[0x77; 16]);
        b.idl();
        only(&b.run(false), "PHY-OS-02");
    }

    #[test]
    fn neg_phy_os_03_eios_body() {
        let mut b = B::new(4, Rate::G3);
        b.start();
        b.eds();
        let mut e = os::EIOS;
        e[9] = 0x65;
        b.os(&e);
        only(&b.run(false), "PHY-OS-03");
    }

    #[test]
    fn neg_phy_sds_01_body() {
        let mut b = B::new(4, Rate::G3);
        b.os(&os::eieos(Rate::G3));
        let mut s = os::sds(Rate::G3);
        s[15] = 0x54;
        b.os(&s);
        b.idl();
        only(&b.run(false), "PHY-SDS-01");
    }

    #[test]
    fn neg_phy_skp_01_structure() {
        let mut b = B::new(4, Rate::G3);
        b.start();
        b.eds();
        b.os(&[0xAA, 0xAA, 0xAA, 0xE1, 0, 0, 0]);
        b.idl();
        only(&b.run(false), "PHY-SKP-01");
    }

    /// Replace byte `idx` of a SKP block (after the EDS block) on every lane.
    fn skp_defect(rate: Rate, idx: usize, xor: u8) -> Checker128 {
        let mut b = B::new(4, rate);
        b.start();
        b.idl();
        b.eds();
        let sk: Vec<Vec<u8>> = (0..4).map(|l| b.lanes[l].skp_std(3, true)).collect();
        let mut sk = sk;
        for s in &mut sk {
            s[idx] ^= xor;
        }
        b.put(SYNC_OS, sk);
        b.idl();
        b.run(false)
    }

    #[test]
    fn neg_phy_skp_02_lfsr_value() {
        // symbol 15 = LFSR[7:0] (3 groups of SKP symbols: 12 SKP, END, 3 bytes)
        only(&skp_defect(Rate::G4, 15, 0x01), "PHY-SKP-02");
    }

    #[test]
    fn neg_phy_skp_03_data_parity() {
        let mut b = B::new(4, Rate::G3);
        b.start();
        b.idl();
        b.eds();
        let mut sk: Vec<Vec<u8>> = (0..4).map(|l| b.lanes[l].skp_std(3, true)).collect();
        for s in &mut sk {
            s[13] ^= 0x80;
        }
        b.put(SYNC_OS, sk);
        b.idl();
        only(&b.run(false), "PHY-SKP-03");
    }

    #[test]
    fn neg_phy_skp_04_interval() {
        let mut b = B::new(1, Rate::G3);
        b.start();
        for _ in 0..380 {
            b.idl();
        }
        only(&b.run(false), "PHY-SKP-04");
    }

    #[test]
    fn neg_phy_skp_05_control_skp_crc() {
        let mut b = B::new(4, Rate::G4);
        b.start();
        b.eds();
        let mut sk: Vec<Vec<u8>> = (0..4).map(|l| b.lanes[l].skp_ctl(3, 0x1234)).collect();
        for s in &mut sk {
            s[13] ^= 0x01;
        }
        b.put(SYNC_OS, sk);
        b.idl();
        only(&b.run(false), "PHY-SKP-05");
    }

    #[test]
    fn neg_phy_ts_01_and_02() {
        for (idx, id) in [(9usize, "PHY-TS-01"), (11, "PHY-TS-02")] {
            let mut b = B::new(4, Rate::G3);
            b.os(&os::eieos(Rate::G3));
            let mut s = os::Ts::new(false, 0x0e).symbols((None, None));
            if idx == 9 {
                s[9] ^= 0x80;
            } else {
                s[11] = 0x44;
            }
            b.os(&s);
            b.os(&os::sds(Rate::G3));
            b.idl();
            only(&b.run(false), id);
        }
    }

    // ----------------------------------------------------------------------------------------------------------
    // training rules (TS fields, Equalization Control sequence, SDS order, electrical idle)
    // ----------------------------------------------------------------------------------------------------------

    fn ts1(ec: u8) -> TsMsg {
        let mut t = TsMsg::new(TsKind::Ts1);
        t.link = 0;
        t.lane = 0;
        t.rate_id = 0x1E;
        t.ec = ec;
        t
    }

    fn train_wire(rate: Rate, ts: &[TsMsg]) -> Checker128 {
        let mut b = B::new(4, rate);
        b.os(&os::eieos(rate));
        for t in ts {
            b.os(&t.syms_128());
        }
        b.run(false)
    }

    #[test]
    fn a_clean_training_stream_decodes_every_phase() {
        let mut p = ts1(2);
        p.use_preset = true;
        p.preset = 7;
        let mut r = ts1(3);
        r.reject = true;
        let c = train_wire(Rate::G3, &[ts1(0), ts1(1), p, r, ts1(0)]);
        assert!(c.violations.is_empty(), "{:?}", c.violations);
        assert_eq!(c.stats.ts1_ec, [2, 1, 1, 1]);
        assert_eq!(c.stats.reject, 1);
    }

    #[test]
    fn neg_phy_ts_03_reject_in_phase_1() {
        let mut t = ts1(1);
        t.reject = true;
        only(&train_wire(Rate::G3, &[t]), "PHY-TS-03");
    }

    #[test]
    fn neg_phy_ts_04_precoding_on_below_32_gts() {
        let mut t = ts1(0);
        t.precode_on = true;
        only(&train_wire(Rate::G4, &[t]), "PHY-TS-04");
        // at 32.0 GT/s the bit is defined
        assert!(train_wire(Rate::G5, &[t]).violations.is_empty());
    }

    #[test]
    fn neg_phy_rt_01_to_04() {
        use super::super::checker8::Checker8;
        use super::super::enc8::Encoder;
        let ts2 = |ctl: u8| {
            let mut t = TsMsg::new(TsKind::Ts2);
            t.link = 0;
            t.lane = 0;
            t.rate_id = 0x1E;
            t.n_fts = 64;
            t.ctl = ctl;
            t
        };
        // RT-01: Retimer Present in a 128b/130b TS2
        only(&train_wire(Rate::G3, &[ts2(0x10)]), "PHY-RT-01");
        only(&train_wire(Rate::G4, &[ts2(0x20)]), "PHY-RT-01");
        assert!(train_wire(Rate::G4, &[ts2(0)]).violations.is_empty());
        // RT-02: Retimer Equalization Extend from a Port at 16.0 GT/s; a Retimer's pins may carry it
        let mut t = ts1(0);
        t.retimer_ext = true;
        only(&train_wire(Rate::G4, &[t]), "PHY-RT-02");
        let mut b = B::new(4, Rate::G4);
        b.os(&os::eieos(Rate::G4));
        b.os(&t.syms_128());
        let mut c = Checker128::new(4, Rate::G4, false).with_retimer_port();
        for r in &b.rows {
            c.clock(r);
        }
        assert!(c.violations.is_empty(), "{:?}", c.violations);
        // RT-03 / RT-04 at 8b/10b: a TS2 through the encoder
        let run8 = |t: &TsMsg, retimer: bool| {
            let mut enc: Vec<Encoder> = (0..2).map(Encoder::new).collect();
            let mut c = Checker8::new(2, 0);
            if retimer {
                c = c.with_retimer_port();
            }
            for sy in t.syms_8b10b() {
                let mut r = [0u16; 16];
                for l in 0..2 {
                    r[l] = enc[l].encode(sy as u8, sy & 0x100 != 0);
                }
                c.clock(&r);
            }
            c
        };
        assert!(run8(&ts2(0x10), true).violations.is_empty());
        assert!(run8(&ts2(0x30), true).violations.is_empty());
        assert!(run8(&ts2(0), false).violations.is_empty());
        assert_eq!(run8(&ts2(0), true).ids(), vec!["PHY-RT-03"]);
        assert_eq!(run8(&ts2(0x20), true).ids(), vec!["PHY-RT-03"]);
        assert_eq!(run8(&ts2(0x10), false).ids(), vec!["PHY-RT-04"]);
    }

    #[test]
    fn neg_phy_skp_06_to_08() {
        use super::super::checker8::Checker8;
        use super::super::enc8::{k, Encoder};
        // one lane of 8b/10b symbols through the encoder into a Checker8 with the SKP rules on
        let run = |syms: &[(u8, bool)]| {
            let mut enc = Encoder::new(0);
            let mut c = Checker8::new(1, 1).with_l0_skp();
            for &(b, kk) in syms {
                let mut r = [0u16; 16];
                r[0] = enc.encode(b, kk);
                c.clock(&r);
            }
            c
        };
        let skp = [(k::COM, true), (k::SKP, true), (k::SKP, true), (k::SKP, true)];
        let d = |n: usize| vec![(0u8, false); n];
        // the stream: 16 data symbols (the Data Stream starts), then n SKP OS, one per `period` Symbol Times (start to start)
        let stream = |n: usize, period: usize, skp: &[(u8, bool)]| {
            let mut s = d(16);
            for _ in 0..n {
                s.extend_from_slice(skp);
                s.extend(d(period - 4));
            }
            s
        };
        // positive: the interval is in 1180 .. 1538 (1316 as the SV MAC sends them)
        assert!(run(&stream(8, 1316, &skp)).violations.is_empty());
        assert!(run(&stream(8, 1180, &skp)).violations.is_empty());
        assert!(run(&stream(8, 1538, &skp)).violations.is_empty());
        // 06: a COM with two SKP Symbols and a data symbol
        let bad = [(k::COM, true), (k::SKP, true), (k::SKP, true), (0u8, false)];
        assert_eq!(run(&stream(4, 1316, &bad)).ids(), vec!["PHY-SKP-06"]);
        // 07: no SKP OS (or one 1700 Symbol Times late)
        assert_eq!(run(&d(2000)).ids(), vec!["PHY-SKP-07"]);
        assert_eq!(run(&stream(4, 1700, &skp)).ids(), vec!["PHY-SKP-07"]);
        // a packet in flight over the limit delays it (accumulated, inserted at the boundary), a packet that ends and is not followed by it does not
        let mut s = d(16);
        s.extend(d(1400));
        s.push((k::STP, true));
        s.extend(d(600));
        s.push((k::END, true));
        s.extend_from_slice(&skp);
        s.extend(d(200));
        assert!(run(&s).violations.is_empty(), "{:?}", run(&s).violations);
        let mut s = d(16);
        s.extend(d(1400));
        s.push((k::STP, true));
        s.extend(d(600));
        s.push((k::END, true));
        s.extend(d(8));
        assert_eq!(run(&s).ids(), vec!["PHY-SKP-07"]);
        // 08: one every 100 Symbol Times
        assert_eq!(run(&stream(12, 100, &skp)).ids(), vec!["PHY-SKP-08"]);
        // electrical idle disarms: 2000 data symbols, idle, 16 data symbols are fine
        let mut enc = Encoder::new(0);
        let mut c = Checker8::new(1, 1).with_l0_skp();
        for _ in 0..1000 {
            let mut r = [0u16; 16];
            r[0] = enc.encode(0, false);
            c.clock(&r);
        }
        c.idle();
        for _ in 0..1000 {
            let mut r = [0u16; 16];
            r[0] = enc.encode(0, false);
            c.clock(&r);
        }
        assert!(c.violations.is_empty());
    }

    #[test]
    fn neg_phy_ts_05_retimer_extend_at_8_gts() {
        let mut t = ts1(2);
        t.retimer_ext = true;
        only(&train_wire(Rate::G3, &[t]), "PHY-TS-05");
        // at 16.0 GT/s the bit exists, but only a Retimer's pins carry it (PHY-RT-02)
        only(&train_wire(Rate::G4, &[t]), "PHY-RT-02");
    }

    #[test]
    fn neg_phy_eq_01_phase_skipped() {
        only(&train_wire(Rate::G3, &[ts1(0), ts1(1), ts1(3)]), "PHY-EQ-01");
        only(&train_wire(Rate::G3, &[ts1(2), ts1(1)]), "PHY-EQ-01");
    }

    #[test]
    fn neg_phy_sds_02_no_control_skp_before_the_sds_at_16_gts() {
        let mut b = B::new(4, Rate::G4);
        b.os(&os::eieos(Rate::G4));
        b.os(&os::sds(Rate::G4));
        b.idl();
        only(&b.run(false), "PHY-SDS-02");
        // flit mode has the other order (SDS, then the Control SKP OS)
        let mut b = B::new(4, Rate::G4);
        b.os(&os::eieos(Rate::G4));
        b.os(&os::sds(Rate::G4));
        b.ctl_skp();
        b.idl();
        let mut c = Checker128::new(4, Rate::G4, false).with_flit(true);
        for r in &b.rows {
            c.clock(r);
        }
        assert!(c.violations.is_empty(), "{:?}", c.violations);
    }

    #[test]
    fn neg_phy_ei_01_idle_without_eios() {
        let mut b = B::new(4, Rate::G3);
        b.start();
        b.idl();
        b.eds();
        let mut c = b.run(false);
        assert!(c.violations.is_empty());
        c.idle();
        only(&c, "PHY-EI-01");
        // with the EIOS first the same idle is fine
        let mut b = B::new(4, Rate::G3);
        b.start();
        b.idl();
        b.eds();
        b.os(&os::EIOS);
        let mut c = b.run(false);
        c.idle();
        assert!(c.violations.is_empty(), "{:?}", c.violations);
    }

    // ----------------------------------------------------------------------------------------------------------
    // 64 GT/s
    // ----------------------------------------------------------------------------------------------------------

    /// A 1b/1b wire of `w` lanes from flits and ordered sets.
    struct B6 {
        w: usize,
        enc: LaneEncoder,
        rows: Vec<Row>,
    }

    impl B6 {
        fn new(w: usize) -> Self {
            B6 { w, enc: LaneEncoder::new(w, false), rows: vec![] }
        }

        fn os(&mut self, s: &[u8], advance: bool) {
            for &x in s {
                let mut r = [0u16; 16];
                for (l, p) in r.iter_mut().enumerate().take(self.w) {
                    *p = self.enc.os_symbol(l, x, advance) as u16;
                }
                self.rows.push(r);
            }
        }

        fn flit(&mut self, f: &[u8; 256]) {
            let lanes = self.enc.flit(f);
            for t in 0..256 / self.w {
                let mut r = [0u16; 16];
                for l in 0..self.w {
                    r[l] = lanes[l][t] as u16;
                }
                self.rows.push(r);
            }
        }

        /// A Control SKP OS with the real PHY Payload of every lane (its LFSR, the Port Parity since the last SKP); `f` may put a defect into
        /// the 40 bytes of lane `l` before they go out.
        fn ctl_skp_with(&mut self, f: &dyn Fn(usize, &mut [u8; 40])) {
            let mut per: Vec<[u8; 40]> = (0..self.w).map(|l| self.enc.control_skp(l)).collect();
            for (l, s) in per.iter_mut().enumerate() {
                f(l, s);
            }
            for i in 0..40 {
                let mut r = [0u16; 16];
                for (l, p) in r.iter_mut().enumerate().take(self.w) {
                    *p = self.enc.os_symbol(l, per[l][i], false) as u16;
                }
                self.rows.push(r);
            }
        }

        fn ctl_skp(&mut self) {
            self.ctl_skp_with(&|_, _| {});
        }

        fn start(&mut self) {
            self.os(&eieos_1b(), true);
            self.enc.reset_lfsr();
            self.os(&sds_1b(), true);
            self.os(&sds_1b(), true);
            self.ctl_skp();
        }

        fn run(&self) -> Checker64 {
            let mut c = Checker64::new(self.w, false, false);
            let mut zeros = vec![[0u16; 16]; 20];
            zeros.extend(self.rows.iter().copied());
            for r in &zeros {
                c.clock(r);
            }
            c
        }
    }

    fn only64(c: &Checker64, id: &'static str) {
        assert_eq!(c.ids(), vec![id], "{:?}", c.violations);
        for rev in crate::specrev::SpecRev::ALL {
            let want = if rev == crate::specrev::SpecRev::V6_0 || crate::specrev::test_applies(id, rev.index()) { vec![id] } else { vec![] };
            assert_eq!(c.ids_at(rev_filter(rev)), want, "{id} at spec_rev {}", rev.label());
        }
    }

    fn payload(seq: u16) -> [u8; 256] {
        build_flit(&[7; 40], &Dlp { usage: 1, seq, ..Default::default() })
    }

    #[test]
    fn a_clean_flit_stream_has_no_violations_and_the_shim_output_is_clean() {
        let mut b = B6::new(8);
        b.start();
        b.flit(&build_flit(&[], &Dlp::default()));
        b.flit(&payload(1));
        b.flit(&payload(2));
        b.os(&eios_1b(), true);
        let c = b.run();
        assert!(c.violations.is_empty(), "{:?}", c.violations);
        assert_eq!(c.flits, 3);
        for w in [2usize, 16] {
            let (mut a, mut c) = (Flit6Link::new(w), Checker64::new(w, true, false));
            a.skp_interval = 3;
            a.set_mode(PhyMode { block: true, rate_gen: 6, flit: true, tx_precode: true, rx_precode: true });
            let mut pk = vec![crate::specphy::stream::legacy::STP, 0, 7];
            pk.extend((0..24).map(|i| i as u16));
            pk.push(crate::specphy::stream::legacy::END);
            for t in 0..6000usize {
                let mut row = [0u16; 16];
                if t % 5 == 0 && t / 5 < pk.len() {
                    row[0] = pk[t / 5];
                }
                let (wire, _) = a.tx_clock(&row, false);
                c.clock(&wire);
            }
            assert!(c.violations.is_empty(), "w {w}: {:?}", c.violations);
            assert!(c.flits > 20);
        }
    }

    #[test]
    fn neg_phy6_os_01_eieos_tail() {
        let mut b = B6::new(8);
        b.os(&eieos_1b(), true);
        b.enc.reset_lfsr();
        b.os(&sds_1b(), true);
        b.os(&sds_1b(), true);
        b.ctl_skp();
        b.flit(&payload(1));
        let mut bad = eieos_1b();
        bad[15] = 0xFE;
        b.os(&bad, true);
        b.enc.reset_lfsr();
        b.flit(&payload(2));
        only64(&b.run(), "PHY6-OS-01");
    }

    #[test]
    fn neg_phy6_os_02_sds_pair() {
        let mut b = B6::new(8);
        b.os(&eieos_1b(), true);
        b.enc.reset_lfsr();
        b.os(&sds_1b(), true);
        let mut bad = sds_1b();
        bad[5] = 0x00;
        b.os(&bad, true);
        b.ctl_skp();
        b.flit(&payload(1));
        only64(&b.run(), "PHY6-OS-02");
    }

    #[test]
    fn neg_phy6_skp_01_no_control_skp_after_sds() {
        let mut b = B6::new(8);
        b.os(&eieos_1b(), true);
        b.enc.reset_lfsr();
        b.os(&sds_1b(), true);
        b.os(&sds_1b(), true);
        b.flit(&payload(1));
        only64(&b.run(), "PHY6-SKP-01");
    }

    #[test]
    fn neg_phy6_skp_02_interval() {
        let mut b = B6::new(16);
        b.start();
        for k in 0..760u32 {
            b.flit(&payload(1 + (k % 1000) as u16));
        }
        only64(&b.run(), "PHY6-SKP-02");
    }

    #[test]
    fn neg_phy6_skp_03_control_skp_pattern() {
        let mut b = B6::new(8);
        b.os(&eieos_1b(), true);
        b.enc.reset_lfsr();
        b.os(&sds_1b(), true);
        b.os(&sds_1b(), true);
        b.ctl_skp_with(&|_, s| s[10] = 0x00);
        b.flit(&payload(1));
        only64(&b.run(), "PHY6-SKP-03");
    }

    #[test]
    fn neg_phy6_skp_04_payload_not_replicated() {
        let mut b = B6::new(4);
        b.start();
        b.flit(&payload(1));
        // header bits of the third 16-bit group differ from the first
        b.ctl_skp_with(&|l, s| {
            if l == 1 {
                s[32 + 5] ^= 0x10;
            }
        });
        b.flit(&payload(2));
        only64(&b.run(), "PHY6-SKP-04");
    }

    #[test]
    fn neg_phy6_skp_05_lfsr_payload_is_not_the_lfsr() {
        let mut b = B6::new(4);
        b.start();
        b.flit(&payload(1));
        // flip bit 2 of the LFSR in both copies and keep the even parity bit consistent (payload bit 23 flips with it)
        b.ctl_skp_with(&|l, s| {
            if l == 2 {
                let mut p: [u8; 8] = s[32..].try_into().unwrap();
                let mut d = super::super::flit::SkpPayload::from_bytes(&p).unwrap();
                d.payload ^= 0x80_0004;
                p = d.to_bytes();
                s[32..].copy_from_slice(&p);
            }
        });
        b.flit(&payload(2));
        only64(&b.run(), "PHY6-SKP-05");
    }

    #[test]
    fn neg_phy6_skp_06_port_parity() {
        let mut b = B6::new(4);
        b.start();
        b.flit(&payload(1));
        b.flit(&payload(2));
        b.ctl_skp_with(&|l, s| {
            if l == 0 {
                let mut d = super::super::flit::SkpPayload::from_bytes(&s[32..].try_into().unwrap()).unwrap();
                d.port_parity ^= 1;
                d.r1_parity ^= 1;
                d.r2_parity ^= 1;
                s[32..].copy_from_slice(&d.to_bytes());
            }
        });
        b.flit(&payload(3));
        only64(&b.run(), "PHY6-SKP-06");
    }

    #[test]
    fn a_control_skp_payload_round_trips_and_follows_table_4_55() {
        use super::super::flit::SkpPayload;
        let p = SkpPayload::lfsr(0x5A_5A5A, 1);
        let b = p.to_bytes();
        assert_eq!(SkpPayload::from_bytes(&b), Ok(p));
        // bit 0 = Phy Payload Type, replicated at bit 20, 40, 60; the payload sits at bits 19:4 and 31:24
        let v = u64::from_le_bytes(b);
        assert_eq!((v & 1, (v >> 20) & 1, (v >> 40) & 1, (v >> 60) & 1), (1, 1, 1, 1));
        assert_eq!((v >> 4) & 0xFFFF, u64::from(p.payload & 0xFFFF));
        assert_eq!((v >> 24) & 0xFF, u64::from(p.payload >> 16));
    }

    #[test]
    fn neg_phy6_flt_01_crc() {
        let mut b = B6::new(8);
        b.start();
        let mut f = payload(1);
        f[243] ^= 0x40;
        flit6_ecc_encode(&mut f);
        b.flit(&f);
        only64(&b.run(), "PHY6-FLT-01");
    }

    #[test]
    fn neg_phy6_flt_02_uncorrectable() {
        let mut b = B6::new(8);
        b.start();
        let mut f = payload(1);
        // two wrong bytes in ECC group 0 whose syndrome points outside the group: detected, not corrected
        f[0] ^= 0xFF;
        f[3] ^= 0x01;
        b.flit(&f);
        only64(&b.run(), "PHY6-FLT-02");
    }

    #[test]
    fn neg_phy6_dlp_01_to_04() {
        let cases: [(&str, Vec<Dlp>); 4] = [
            ("PHY6-DLP-01", vec![Dlp { usage: 0, prior_payload: true, ..Default::default() }]),
            ("PHY6-DLP-02", vec![Dlp { usage: 1, seq: 0, ..Default::default() }]),
            ("PHY6-DLP-03", vec![Dlp { usage: 2, seq: 1, ..Default::default() }]),
            ("PHY6-DLP-04", vec![Dlp { usage: 1, seq: 1, ..Default::default() }, Dlp::default()]),
        ];
        for (id, flits) in cases {
            let mut b = B6::new(8);
            b.start();
            for d in flits {
                b.flit(&build_flit(&[1; 10], &d));
            }
            only64(&b.run(), id);
        }
    }

    // ---- 64 GT/s training sets

    impl B6 {
        /// A TS from its logical bytes (`TsMsg::bytes_1b`, possibly with a defect put in): symbols 0 and 8 plain, the others scrambled
        /// (half scrambled for a TS0).
        fn ts_bytes(&mut self, b: &[u8; 16]) {
            let ts0 = b[0] == 0x33;
            for i in 0..16 {
                let mut r = [0u16; 16];
                for (l, p) in r.iter_mut().enumerate().take(self.w) {
                    *p = if i % 8 == 0 { self.enc.os_symbol(l, b[i], true) } else { self.enc.scr_symbol(l, b[i], ts0) } as u16;
                }
                self.rows.push(r);
            }
        }

        fn ts(&mut self, t: &TsMsg) {
            self.ts_bytes(&t.bytes_1b());
        }

        fn eieos(&mut self) {
            self.os(&eieos_1b(), true);
            self.enc.reset_lfsr();
        }
    }

    fn ts64(kind: TsKind, ec: u8) -> TsMsg {
        let mut t = TsMsg::new(kind);
        t.ec = ec;
        t.preset = 4;
        t.rate_id = 0x2E; // 2.5 GT/s .. 64.0 GT/s supported (1 0111b)
        t
    }

    fn run64(b: &B6) -> Checker64 {
        b.run()
    }

    #[test]
    fn a_clean_64_gts_training_stream_is_decoded() {
        let mut b = B6::new(4);
        b.eieos();
        for (k, ec) in [(TsKind::Ts0, 0), (TsKind::Ts0, 1), (TsKind::Ts0, 2), (TsKind::Ts1, 2), (TsKind::Ts0, 3), (TsKind::Ts1, 3), (TsKind::Ts1, 0)] {
            b.ts(&ts64(k, ec));
        }
        b.ts(&ts64(TsKind::Ts2, 0));
        b.os(&eios_1b(), true);
        let c = run64(&b);
        assert!(c.violations.is_empty(), "{:?}", c.violations);
        assert_eq!((c.stats.ts0_ec, c.stats.ts1_ec, c.stats.ts2, c.stats.eios), ([1, 1, 1, 1], [1, 0, 1, 1], 1, 1));
    }

    #[test]
    fn neg_phy6_ts_01_second_half_differs() {
        let mut b = B6::new(4);
        b.eieos();
        let mut x = ts64(TsKind::Ts1, 0).bytes_1b();
        x[10] ^= 0x04;
        x[15] = x[8..15].iter().fold(0, |a, v| a ^ v);
        b.ts_bytes(&x);
        only64(&run64(&b), "PHY6-TS-01");
    }

    #[test]
    fn neg_phy6_ts_02_parity() {
        let mut b = B6::new(4);
        b.eieos();
        let mut x = ts64(TsKind::Ts1, 0).bytes_1b();
        x[7] ^= 0x10;
        b.ts_bytes(&x);
        only64(&run64(&b), "PHY6-TS-02");
    }

    #[test]
    fn neg_phy6_ts_03_ts0_symbol_off_the_nrz_levels() {
        let mut b = B6::new(4);
        b.eieos();
        // symbol 3 of a TS0 sent like a TS1 symbol (full Gray coding): the odd bits are right, the units 01b / 11b appear
        let x = ts64(TsKind::Ts0, 0).bytes_1b();
        for i in 0..16 {
            let mut r = [0u16; 16];
            for (l, p) in r.iter_mut().enumerate().take(4) {
                *p = if i % 8 == 0 { b.enc.os_symbol(l, x[i], true) } else { b.enc.scr_symbol(l, x[i], i != 3) } as u16;
            }
            b.rows.push(r);
        }
        only64(&run64(&b), "PHY6-TS-03");
    }

    /// A TS1 / TS2 whose logical bytes carry one defect, re-parity-ed so that only the field rule fires.
    fn field_defect(kind: TsKind, sym: usize, xor: u8) -> Checker64 {
        let mut b = B6::new(4);
        b.eieos();
        let mut x = ts64(kind, 0).bytes_1b();
        for h in [0, 8] {
            x[h + sym] ^= xor;
            x[h + 7] = x[h..h + 7].iter().fold(0, |a, v| a ^ v);
        }
        b.ts_bytes(&x);
        run64(&b)
    }

    #[test]
    fn neg_phy6_ts_04_to_06_field_encodings() {
        only64(&field_defect(TsKind::Ts1, 5, 0x01), "PHY6-TS-04");
        only64(&field_defect(TsKind::Ts1, 5, 0x0A), "PHY6-TS-04");
        only64(&field_defect(TsKind::Ts1, 6, 0x10), "PHY6-TS-05");
        only64(&field_defect(TsKind::Ts2, 6, 0x03), "PHY6-TS-05");
        only64(&field_defect(TsKind::Ts2, 1, 0x02), "PHY6-TS-06");
        // the defect-free TS2 with PAD and with an EQ request is clean
        for (pad, req) in [(true, false), (false, true), (false, false)] {
            let mut b = B6::new(4);
            b.eieos();
            let mut t = ts64(TsKind::Ts2, 0);
            t.link = if pad { crate::specphy::os::PAD } else { 0 };
            t.req_eq = req;
            b.ts(&t);
            let c = run64(&b);
            assert!(c.violations.is_empty(), "{pad} {req}: {:?}", c.violations);
        }
    }

    // ---- Loopback (4.2.7.10): the Lead's transmit pins

    fn lb1(loopback: bool) -> TsMsg {
        let mut t = ts64(TsKind::Ts1, 0);
        t.ctl = if loopback { 0x04 } else { 0 };
        t
    }

    fn lb64_run(b: &B6, lead: bool, ei_rows: u32) -> Checker64 {
        let mut c = Checker64::new(b.w, false, false).with_loopback(lead);
        for r in vec![[0u16; 16]; 20].iter().chain(b.rows.iter()) {
            c.clock(r);
        }
        for _ in 0..ei_rows {
            c.idle();
        }
        c
    }

    /// The Lane under test procedure (4.2.7.10.1 pp.522-526) on the Loopback rules: the Lead's 16 TS1 before the EIOSQ of its rate change carry Enhanced Link
    /// Behavior Control 01b (`PHY-LBK-05`), the TS1 of a Loopback.Entry entered from Recovery.Equalization have Equalization Control 00b (`PHY-LBK-06`).
    #[test]
    fn neg_phy_lbk_05_and_06_lane_under_test() {
        let run = |ctl: u8, n: usize| {
            let mut lb = LbState::new(true);
            lb.set_lut(true, false);
            let mut ids = vec![];
            for _ in 0..n {
                ids.extend(lb.ts_t(true, ctl, 0));
            }
            ids.extend(lb.eios());
            ids
        };
        // clean: 16 TS1 with the Loopback bit and ELBC 01b, then the EIOS
        assert!(run(0x44, 16).is_empty());
        // LBK-05: the TS1 do not carry ELBC 01b / only 15 of the 16 do
        assert_eq!(run(0x04, 16), vec!["PHY-LBK-05"]);
        assert_eq!(run(0xC4, 16), vec!["PHY-LBK-05"]);
        let mut lb = LbState::new(true);
        lb.set_lut(true, false);
        let mut ids = lb.ts_t(true, 0x04, 0);
        for _ in 0..16 {
            ids.extend(lb.ts_t(true, 0x44, 0));
        }
        ids.extend(lb.eios());
        assert!(ids.is_empty(), "16 TS1 with ELBC 01b after a TS1 without: {ids:?}");
        let mut lb = LbState::new(true);
        lb.set_lut(true, false);
        let mut ids = vec![];
        for _ in 0..15 {
            ids.extend(lb.ts_t(true, 0x44, 0));
        }
        ids.extend(lb.ts_t(true, 0x04, 0));
        ids.extend(lb.eios());
        assert_eq!(ids, vec!["PHY-LBK-05"]);
        // a Lead that was not directed to the procedure sends no ELBC and is not flagged
        let mut lb = LbState::new(true);
        let mut ids = vec![];
        for _ in 0..16 {
            ids.extend(lb.ts_t(true, 0x04, 0));
        }
        ids.extend(lb.eios());
        assert!(ids.is_empty());
        // LBK-06: Equalization Control 01b in the TS1 of a Loopback.Entry entered from Recovery.Equalization
        let mut lb = LbState::new(true);
        lb.set_lut(true, true);
        assert!(lb.ts_t(true, 0x04, 0).is_empty());
        assert_eq!(lb.ts_t(true, 0x04, 1), vec!["PHY-LBK-06"]);
        // before the Entry it is the Equalization's own business
        let mut lb = LbState::new(true);
        lb.set_lut(true, false);
        assert!(lb.ts_t(true, 0x04, 1).is_empty());
    }

    #[test]
    fn neg_phy_lbk_01_to_04_at_64_gts() {
        let ei_1ms = 8_000_000; // 125 ps per symbol time
        // clean: EIEOS, 16 TS1 with the Loopback bit, EIOS, 1 ms of idle, then the stream restarts
        let mut b = B6::new(4);
        b.eieos();
        for _ in 0..16 {
            b.ts(&lb1(true));
        }
        b.os(&eios_1b(), true);
        let mut c = lb64_run(&b, true, ei_1ms);
        let mut b2 = B6::new(4);
        b2.eieos();
        for r in &b2.rows {
            c.clock(r);
        }
        assert!(c.violations.is_empty(), "{:?}", c.violations);
        // LBK-01: a TS1 without the Loopback bit
        let mut b = B6::new(4);
        b.eieos();
        b.ts(&lb1(false));
        only64(&lb64_run(&b, true, 0), "PHY-LBK-01");
        // LBK-02: only 15 TS1 before the EIOS
        let mut b = B6::new(4);
        b.eieos();
        for _ in 0..15 {
            b.ts(&lb1(true));
        }
        b.os(&eios_1b(), true);
        only64(&lb64_run(&b, true, 0), "PHY-LBK-02");
        // LBK-03: Active data, then one EIOS (Loopback.Exit needs eight)
        let mut b = B6::new(4);
        b.start();
        b.flit(&build_flit(&[], &Dlp::default()));
        b.os(&eios_1b(), true);
        let mut c = lb64_run(&b, true, 16_000_000);
        let mut b2 = B6::new(4);
        b2.eieos();
        for r in &b2.rows {
            c.clock(r);
        }
        only64(&c, "PHY-LBK-03");
        // LBK-04: 0.5 ms of idle after the rate-change EIOS
        let mut b = B6::new(4);
        b.eieos();
        for _ in 0..16 {
            b.ts(&lb1(true));
        }
        b.os(&eios_1b(), true);
        let mut c = lb64_run(&b, true, ei_1ms / 2);
        let mut b2 = B6::new(4);
        b2.eieos();
        for r in &b2.rows {
            c.clock(r);
        }
        only64(&c, "PHY-LBK-04");
    }

    #[test]
    fn neg_phy6_eq_01_ts1_with_ec_01() {
        let mut b = B6::new(4);
        b.eieos();
        b.ts(&ts64(TsKind::Ts1, 1));
        only64(&run64(&b), "PHY6-EQ-01");
    }

    #[test]
    fn neg_phy6_eq_02_phase_skipped() {
        let mut b = B6::new(4);
        b.eieos();
        b.ts(&ts64(TsKind::Ts0, 0));
        b.ts(&ts64(TsKind::Ts0, 2));
        only64(&run64(&b), "PHY6-EQ-02");
    }

    #[test]
    fn neg_phy6_ei_01_idle_without_eios() {
        let mut b = B6::new(4);
        b.eieos();
        b.ts(&ts64(TsKind::Ts1, 0));
        let mut c = run64(&b);
        assert!(c.violations.is_empty(), "{:?}", c.violations);
        c.idle();
        only64(&c, "PHY6-EI-01");
    }
}
