// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Secondary data packets beyond the ECC codec (DP2 2.2.5, Table 2-98): the SDP type values, the header layouts of Audio_TimeStamp (2.2.5.1), Audio_Stream (2.2.5.2),
//! Audio_CopyManagement (2.2.5.4), ISRC (2.2.5.5), VSC (2.2.5.6), PPS (2.2.5.8), VSC_EXT_VESA / CTA (2.2.5.9, 2.2.5.10) and the CTA INFOFRAME SDP v1.2 (2.2.5.12), the
//! Audio_TimeStamp Maud / Naud arithmetic (`Maud / Naud = 512 Fs / f_LS_Clk`, Table 2-100 are known answers), the rules DP-Q1 .. DP-Q3 for headers and the audio timestamp, and
//! the per-frame SDP schedule (`check_frame`, DP-Q4 .. DP-Q6: PPS once per frame before the BS of the line before the active region; the Audio_TimeStamp and audio INFOFRAME SDPs
//! once per frame with an audio stream). The payload contents of the audio samples, the camera SDPs and the PSR / Adaptive-Sync SDPs are not modelled.

use crate::rules::Rule;
use crate::sdp::Sdp;

/// SDP type values (HB1, Table 2-98).
pub mod ty {
    pub const AUDIO_TIMESTAMP: u8 = 0x01;
    pub const AUDIO_STREAM: u8 = 0x02;
    pub const EXTENSION: u8 = 0x04;
    pub const AUDIO_COPY_MGMT: u8 = 0x05;
    pub const ISRC: u8 = 0x06;
    pub const VSC: u8 = 0x07;
    pub const PPS: u8 = 0x10;
    pub const VSC_EXT_VESA: u8 = 0x20;
    pub const VSC_EXT_CTA: u8 = 0x21;
    pub const ADAPTIVE_SYNC: u8 = 0x22;
    /// 80h + the CTA-861 InfoFrame type.
    pub const INFOFRAME: u8 = 0x80;
    pub const INFOFRAME_AUDIO: u8 = 0x84;
}

/// Audio_TimeStamp SDP (Figure 2-22, Table 2-99): HB2 = 17h (24 data bytes), HB3 = version 12h in bits 7:2; the payload carries Maud then Naud, each 24 bits followed by 00h.
pub fn audio_timestamp(id: u8, maud: u32, naud: u32) -> Sdp {
    let mut p = vec![0u8; 24];
    p[..3].copy_from_slice(&[(maud >> 16) as u8, (maud >> 8) as u8, maud as u8]);
    p[4..7].copy_from_slice(&[(naud >> 16) as u8, (naud >> 8) as u8, naud as u8]);
    Sdp::new([id, ty::AUDIO_TIMESTAMP, 0x17, 0x12 << 2], &p)
}

/// `(Maud, Naud)` for an audio stream of sample rate `fs_hz` on a link of symbol clock `ls_hz`: `Maud / Naud = 512 Fs / f_LS_Clk` as a fraction in lowest terms (Table 2-100).
pub fn audio_ts_values(fs_hz: u64, ls_hz: u64) -> (u32, u32) {
    // Table 2-100 prints Naud = f_LS / base with base 16 kHz for the 32 kHz family, 28.8 kHz for the 44.1 kHz family and 48 kHz for the 48 kHz family (Fs = family x 2^k, in the
    // table's order of preference), Maud = 512 Fs / base; not the lowest-terms fraction (96 kHz at 540 MHz is 1024 / 11250, not 512 / 5625)
    let fam = |b: u64| (0..14).any(|k| (b << k) == fs_hz);
    let base = if fam(32_000) {
        16_000
    } else if fam(44_100) {
        28_800
    } else if fam(48_000) {
        48_000
    } else {
        0
    };
    if base != 0 && ls_hz.is_multiple_of(base) && (512 * fs_hz).is_multiple_of(base) {
        return ((512 * fs_hz / base) as u32, (ls_hz / base) as u32);
    }
    let (n, d) = (512 * fs_hz, ls_hz);
    let g = gcd(n, d);
    ((n / g) as u32, (d / g) as u32)
}

fn gcd(a: u64, b: u64) -> u64 {
    if b == 0 { a } else { gcd(b, a % b) }
}

/// The Maud / Naud of an Audio_TimeStamp SDP.
pub fn parse_audio_timestamp(s: &Sdp) -> Option<(u32, u32)> {
    if s.header[1] != ty::AUDIO_TIMESTAMP || s.payload.len() < 7 {
        return None;
    }
    let p = &s.payload;
    Some((u32::from(p[0]) << 16 | u32::from(p[1]) << 8 | u32::from(p[2]), u32::from(p[4]) << 16 | u32::from(p[5]) << 8 | u32::from(p[6])))
}

/// Audio_Stream SDP header (Table 2-106): HB2 = 3DChannelCount (4:0) | OneBit_DST_Double_Rate << 5, HB3 = ChannelCount (2:0) | Coding Type << 4; `data` the audio payload.
pub fn audio_stream(id: u8, coding: u8, channel_count: u8, three_d: u8, double_rate: bool, data: &[u8]) -> Sdp {
    Sdp::new([id, ty::AUDIO_STREAM, (three_d & 0x1f) | u8::from(double_rate) << 5, (channel_count & 7) | (coding & 0xf) << 4], data)
}

/// Audio_CopyManagement SDP (Table 2-114): HB2 = 0Fh (16 data bytes), HB3 = Copy Management Type << 2.
pub fn audio_copy_mgmt(id: u8, cm_type: u8, data: &[u8; 16]) -> Sdp {
    Sdp::new([id, ty::AUDIO_COPY_MGMT, 0x0f, cm_type << 2], data)
}

/// ISRC SDP (Table 2-115): HB2 = 0Fh, HB3 = ISRC Type << 2 | ISRC SDP# << 3 | ISRC Valid << 4 | ISRC Status << 5.
pub fn isrc(id: u8, two_sdps: bool, second: bool, valid: bool, status: u8, data: &[u8; 16]) -> Sdp {
    Sdp::new([id, ty::ISRC, 0x0f, u8::from(two_sdps) << 2 | u8::from(second) << 3 | u8::from(valid) << 4 | (status & 7) << 5], data)
}

/// VSC SDP (Table 2-116): HB0 = 00h, HB2 = revision, HB3 = number of valid data bytes. The valid byte counts of the revisions are those of the table.
pub fn vsc(revision: u8, valid_bytes: u8, data: &[u8]) -> Sdp {
    Sdp::new([0, ty::VSC, revision & 0x1f, valid_bytes & 0x1f], data)
}

/// PPS SDP (Table 2-119): HB0 = 00h, HB1 = 10h, HB2 = 7Fh (128 data bytes), HB3 = 00h; the PPS bytes are those of the DSC standard (not defined by DP).
pub fn pps(pps: &[u8; 128]) -> Sdp {
    Sdp::new([0, ty::PPS, 0x7f, 0], pps)
}

/// VSC_EXT_VESA (`vesa`) or VSC_EXT_CTA SDP (Table 2-120): HB2 bit 6 VARIABLE_PACKET_SEQUENCE_NUMBER, bit 7 MIDDLE_OF_CHAINING, HB3 = Packet Sequence (0..31).
pub fn vsc_ext(vesa: bool, variable_seq: bool, middle: bool, seq: u8, data: &[u8; 32]) -> Sdp {
    Sdp::new([0, if vesa { ty::VSC_EXT_VESA } else { ty::VSC_EXT_CTA }, u8::from(variable_seq) << 6 | u8::from(middle) << 7, seq & 0x1f], data)
}

/// CTA InfoFrame SDP v1.2 (Table 2-125): HB1 = 80h + type, HB2 = 1Bh (28 data bytes), HB3 = version 12h << 2.
pub fn infoframe_v12(id: u8, ty_code: u8, data: &[u8; 28]) -> Sdp {
    Sdp::new([id, ty::INFOFRAME + ty_code, 0x1b, 0x12 << 2], data)
}

/// The secondary data packet of the E2E source (`rtl/dp_ref/dp_src.sv`, parameter `SDP`): an Audio INFOFRAME SDP v1.2 (HB = 00h 84h 1Bh 48h) whose CTA payload is a valid Audio
/// InfoFrame body (CT 1, CC 1, SF 3, SS 1: `audio::AudioIf`) zero padded to 28 data bytes and 32 payload bytes.
pub fn e2e_sdp() -> Sdp {
    let d = crate::audio::AudioIf { ct: 1, cc: 1, ss: 1, sf: 3, ..Default::default() }.data();
    crate::audio::infoframe_sdp(0, crate::audio::iftype::AUDIO, &d)
}

/// The AVI InfoFrame SDP v1.3 of the E2E source (`SDP = 3`): Y 01b, A0, VIC 16.
pub fn e2e_avi() -> Sdp {
    crate::audio::infoframe_sdp(0, crate::audio::iftype::AVI, &crate::audio::Avi { y: 1, a0: true, vic: 16, ..Default::default() }.data())
}

/// The Audio_TimeStamp SDP of the E2E source for 48 kHz audio on a link of symbol clock `ls_hz` (Maud / Naud of Table 2-100): the 24 payload bytes zero padded to 32 so that the
/// SDP fills whole four-lane groups of rows (defined here).
pub fn e2e_audio_ts(ls_hz: u64) -> Sdp {
    let (maud, naud) = audio_ts_values(48_000, ls_hz);
    let mut p = vec![0u8; 32];
    p[..3].copy_from_slice(&[(maud >> 16) as u8, (maud >> 8) as u8, maud as u8]);
    p[4..7].copy_from_slice(&[(naud >> 16) as u8, (naud >> 8) as u8, naud as u8]);
    Sdp::new([0, ty::AUDIO_TIMESTAMP, 0x17, 0x12 << 2], &p)
}

/// The header of an SDP against Tables 2-97 .. 2-125 (DP-Q1): defined type, the fixed header fields of the type and zero reserved bits.
pub fn check_header(h: [u8; 4]) -> Vec<(Rule, String)> {
    let mut bad = vec![];
    match h[1] {
        ty::AUDIO_TIMESTAMP => {
            if h[2] != 0x17 || h[3] != 0x12 << 2 {
                bad.push(format!("Audio_TimeStamp HB2/HB3 {:02x} {:02x} (17h, 48h)", h[2], h[3]));
            }
        }
        ty::AUDIO_STREAM => {
            if h[2] & 0xc0 != 0 || h[3] & 0x08 != 0 || !matches!(h[3] >> 4, 0..=4) {
                bad.push(format!("Audio_Stream HB2/HB3 {:02x} {:02x}", h[2], h[3]));
            }
        }
        ty::AUDIO_COPY_MGMT => {
            if h[2] != 0x0f || h[3] & 3 != 0 || !matches!(h[3] >> 2, 0..=2) {
                bad.push(format!("Audio_CopyManagement HB2/HB3 {:02x} {:02x}", h[2], h[3]));
            }
        }
        ty::ISRC => {
            if h[2] != 0x0f || h[3] & 3 != 0 || (h[3] & 4 == 0 && h[3] & 8 != 0) {
                bad.push(format!("ISRC HB2/HB3 {:02x} {:02x}", h[2], h[3]));
            }
        }
        ty::VSC => {
            let ok = h[0] == 0
                && h[2] & 0xe0 == 0
                && h[3] & 0xe0 == 0
                && matches!((h[2], h[3]), (1, 0x01) | (2, 0x08) | (3, 0x0c) | (3, 0x0e) | (5, 0x13) | (6, 0x10) | (7, 0x13));
            if !ok {
                bad.push(format!("VSC HB0 {:02x} revision {:02x} valid bytes {:02x}", h[0], h[2], h[3]));
            }
        }
        ty::PPS => {
            if h[0] != 0 || h[2] != 0x7f || h[3] != 0 {
                bad.push(format!("PPS HB0/HB2/HB3 {:02x} {:02x} {:02x} (00h, 7Fh, 00h)", h[0], h[2], h[3]));
            }
        }
        ty::VSC_EXT_VESA | ty::VSC_EXT_CTA => {
            if h[2] & 0x3f != 0 || h[3] & 0xe0 != 0 {
                bad.push(format!("VSC_EXT HB2/HB3 {:02x} {:02x}", h[2], h[3]));
            }
        }
        t if t == ty::INFOFRAME + 4 => {
            // the Audio INFOFRAME SDP v1.2 (Table 2-125)
            if h[2] != 0x1b || h[3] != 0x12 << 2 {
                bad.push(format!("Audio INFOFRAME SDP HB2/HB3 {:02x} {:02x} (1Bh, 48h)", h[2], h[3]));
            }
        }
        t if t >= ty::INFOFRAME => {
            // every other CTA InfoFrame as INFOFRAME SDP v1.3 (Table 2-127): HB0 00h, 30 data bytes, version 13h
            if h[0] != 0 || h[2] != 0x1d || h[3] != 0x13 << 2 {
                bad.push(format!("INFOFRAME SDP v1.3 HB0/HB2/HB3 {:02x} {:02x} {:02x} (00h, 1Dh, 4Ch)", h[0], h[2], h[3]));
            }
        }
        0x04 | 0x08..=0x0f | 0x22 => {}
        t => bad.push(format!("undefined SDP type {t:02x}")),
    }
    bad.into_iter().map(|m| (Rule::SdpHeader, m)).collect()
}

/// DP-Q2: the Maud / Naud of an Audio_TimeStamp SDP equal `512 Fs / f_LS_Clk` within 0.5 % (2.2.5.1).
fn check_audio_ts_raw(s: &Sdp, fs_hz: u64, ls_hz: u64) -> Vec<(Rule, String)> {
    let Some((m, n)) = parse_audio_timestamp(s) else {
        return vec![];
    };
    if n == 0 {
        return vec![(Rule::AudioTimestampRatio, "Naud = 0".into())];
    }
    // |m / n - 512 fs / ls| <= 0.005 * 512 fs / ls  <=>  |m ls - 512 fs n| * 200 <= 512 fs n
    let (lhs, rhs) = (i128::from(m) * i128::from(ls_hz), 512 * i128::from(fs_hz) * i128::from(n));
    let limit = i128::from(crate::mutation::lim("Q_ts_per200", 200));
    if (lhs - rhs).abs() * limit > rhs {
        vec![(Rule::AudioTimestampRatio, format!("Maud/Naud {m}/{n} differs from 512 x {fs_hz} / {ls_hz} by more than 0.5 %"))]
    } else {
        vec![]
    }
}

/// What a frame carried: SDPs with the scan line they were sent in (line 0 = first active line; lines before it are the vertical blanking before the frame's active region,
/// `active_start` the first active line, so the "scan line prior to the active region" is `active_start - 1`), whether DSC is enabled and whether an audio stream is transported.
fn check_frame_raw(active_start: u32, sdps: &[(u32, Sdp)], dsc: bool, audio: bool) -> Vec<(Rule, String)> {
    let mut v = vec![];
    let n_pps = sdps.iter().filter(|(_, s)| s.header[1] == ty::PPS).count();
    if dsc {
        if n_pps != 1 {
            v.push((Rule::SdpSchedule, format!("{n_pps} PPS SDPs in a frame with DSC enabled (one per frame, 2.2.5.8)")));
        }
        for (line, s) in sdps {
            // the BS sequence of the scan line prior to the active region follows the SDP: the PPS is sent in an earlier line (or that line's blanking before the BS, which the
            // line number of an SDP of the last blanking line does not distinguish: such an SDP counts as before)
            if s.header[1] == ty::PPS && *line >= active_start {
                v.push((Rule::SdpSchedule, format!("PPS SDP in line {line}, after the BS sequence of the line before the active region ({active_start})")));
            }
        }
    }
    if audio {
        let ts: Vec<_> = sdps.iter().filter(|(_, s)| s.header[1] == ty::AUDIO_TIMESTAMP).collect();
        let info: Vec<_> = sdps.iter().filter(|(_, s)| s.header[1] == ty::INFOFRAME_AUDIO).collect();
        if ts.is_empty() || info.is_empty() {
            v.push((Rule::SdpSchedule, "an audio stream without an Audio_TimeStamp SDP and an Audio INFOFRAME SDP in the frame (2.2.5.2)".into()));
        } else if ts[0].1.header[0] != info[0].1.header[0] {
            v.push((Rule::SdpSchedule, "the Audio_TimeStamp and Audio INFOFRAME SDPs carry different Secondary-data Packet IDs (2.2.5.1)".into()));
        }
        if ts.iter().chain(info.iter()).any(|(l, _)| *l >= active_start) {
            v.push((Rule::SdpSchedule, "the Audio_TimeStamp / INFOFRAME SDP is not in the vertical blanking period".into()));
        }
    }
    v
}

fn keep(v: Vec<(Rule, String)>) -> Vec<(Rule, String)> {
    v.into_iter().filter(|(r, _)| !crate::mutation::off(r.id())).collect()
}

/// DP-Q2 (Maud / Naud against 512 Fs / f_LS).
pub fn check_audio_ts(s: &Sdp, fs_hz: u64, ls_hz: u64) -> Vec<(Rule, String)> {
    keep(check_audio_ts_raw(s, fs_hz, ls_hz))
}

/// DP-Q3: the per-frame SDP schedule.
pub fn check_frame(active_start: u32, sdps: &[(u32, Sdp)], dsc: bool, audio: bool) -> Vec<(Rule, String)> {
    keep(check_frame_raw(active_start, sdps, dsc, audio))
}
