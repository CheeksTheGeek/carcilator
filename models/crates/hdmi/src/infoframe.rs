// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The InfoFrames HDMI 1.4 pins down (8.2): AVI (Tables 8-1..8-6), Audio (Tables 8-7..8-9), Vendor Specific (Tables 8-10..8-12, H-1, H-2). Bit
//! layouts that HDMI takes from CEA-861-D are used exactly as the HDMI tables print them.

use crate::packet::{Kind, Packet, ty};

/// Auxiliary Video information InfoFrame, version 2, length 13 (8.2.1).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Avi {
    /// RGB / YCbCr indicator (Y1 Y0).
    pub y: u8,
    pub a0: bool,
    /// Bar info valid (B1 B0).
    pub b: u8,
    /// Scan information (S1 S0).
    pub s: u8,
    pub c: u8,
    pub m: u8,
    pub r: u8,
    pub itc: bool,
    pub ec: u8,
    pub q: u8,
    pub sc: u8,
    pub vic: u8,
    pub yq: u8,
    pub cn: u8,
    pub pr: u8,
    pub top: u16,
    pub bottom: u16,
    pub left: u16,
    pub right: u16,
}

impl Avi {
    pub const VERSION: u8 = 2;
    pub const LENGTH: usize = 13;

    pub fn data(&self) -> [u8; 13] {
        [
            (self.y & 3) << 5 | u8::from(self.a0) << 4 | (self.b & 3) << 2 | (self.s & 3),
            (self.c & 3) << 6 | (self.m & 3) << 4 | (self.r & 0xF),
            u8::from(self.itc) << 7 | (self.ec & 7) << 4 | (self.q & 3) << 2 | (self.sc & 3),
            self.vic & 0x7F,
            (self.yq & 3) << 6 | (self.cn & 3) << 4 | (self.pr & 0xF),
            self.top as u8,
            (self.top >> 8) as u8,
            self.bottom as u8,
            (self.bottom >> 8) as u8,
            self.left as u8,
            (self.left >> 8) as u8,
            self.right as u8,
            (self.right >> 8) as u8,
        ]
    }

    pub fn to_packet(&self) -> Packet {
        Packet::infoframe(ty::IF_AVI, Self::VERSION, &self.data())
    }

    /// Parse the data bytes of an AVI InfoFrame packet (no validation: see the checker).
    pub fn from_packet(p: &Packet) -> Option<Avi> {
        if p.kind() != Kind::InfoFrame(2) {
            return None;
        }
        let b = p.body();
        let d = &b[1..14];
        Some(Avi {
            y: d[0] >> 5 & 3,
            a0: d[0] & 0x10 != 0,
            b: d[0] >> 2 & 3,
            s: d[0] & 3,
            c: d[1] >> 6,
            m: d[1] >> 4 & 3,
            r: d[1] & 0xF,
            itc: d[2] & 0x80 != 0,
            ec: d[2] >> 4 & 7,
            q: d[2] >> 2 & 3,
            sc: d[2] & 3,
            vic: d[3] & 0x7F,
            yq: d[4] >> 6,
            cn: d[4] >> 4 & 3,
            pr: d[4] & 0xF,
            top: d[5] as u16 | (d[6] as u16) << 8,
            bottom: d[7] as u16 | (d[8] as u16) << 8,
            left: d[9] as u16 | (d[10] as u16) << 8,
            right: d[11] as u16 | (d[12] as u16) << 8,
        })
    }
}

/// Audio InfoFrame, version 1, length 10 (8.2.2).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AudioIf {
    pub ct: u8,
    pub cc: u8,
    pub ss: u8,
    pub sf: u8,
    pub ca: u8,
    pub dm_inh: bool,
    pub lsv: u8,
    pub lfepbl: u8,
}

impl AudioIf {
    pub const VERSION: u8 = 1;
    pub const LENGTH: usize = 10;

    pub fn data(&self) -> [u8; 10] {
        [(self.ct & 0xF) << 4 | (self.cc & 7), (self.sf & 7) << 2 | (self.ss & 3), 0, self.ca, u8::from(self.dm_inh) << 7 | (self.lsv & 0xF) << 3 | (self.lfepbl & 3), 0, 0, 0, 0, 0]
    }

    pub fn to_packet(&self) -> Packet {
        Packet::infoframe(ty::IF_AUDIO, Self::VERSION, &self.data())
    }

    pub fn from_packet(p: &Packet) -> Option<AudioIf> {
        if p.kind() != Kind::InfoFrame(4) {
            return None;
        }
        let b = p.body();
        let d = &b[1..11];
        Some(AudioIf { ct: d[0] >> 4, cc: d[0] & 7, ss: d[1] & 3, sf: d[1] >> 2 & 7, ca: d[3], dm_inh: d[4] & 0x80 != 0, lsv: d[4] >> 3 & 0xF, lfepbl: d[4] & 3 })
    }
}

/// HDMI Vendor Specific InfoFrame (8.2.3, H.1): extended resolution (HDMI_VIC) or 3D structure.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Vsi {
    /// HDMI_Video_Format: 0 none, 1 extended resolution, 2 3D.
    pub format: u8,
    pub hdmi_vic: u8,
    pub structure_3d: u8,
    pub ext_data: u8,
}

impl Vsi {
    pub const IEEE: [u8; 3] = [0x03, 0x0C, 0x00];

    pub fn data(&self) -> Vec<u8> {
        let mut d = Self::IEEE.to_vec();
        d.push((self.format & 7) << 5);
        match self.format {
            1 => d.push(self.hdmi_vic),
            2 => {
                d.push((self.structure_3d & 0xF) << 4);
                if self.structure_3d >= 8 {
                    d.push((self.ext_data & 0xF) << 4);
                }
            }
            _ => {}
        }
        d
    }

    pub fn to_packet(&self) -> Packet {
        Packet::infoframe(ty::IF_VENDOR, 1, &self.data())
    }

    pub fn from_packet(p: &Packet) -> Option<Vsi> {
        if p.kind() != Kind::InfoFrame(1) {
            return None;
        }
        let b = p.body();
        let format = b[4] >> 5;
        Some(Vsi { format, hdmi_vic: if format == 1 { b[5] } else { 0 }, structure_3d: if format == 2 { b[5] >> 4 } else { 0 }, ext_data: if format == 2 { b[6] >> 4 } else { 0 } })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn avi_round_trip_and_bit_positions() {
        let a = Avi { y: 2, a0: true, b: 1, s: 2, c: 2, m: 2, r: 8, itc: true, ec: 3, q: 1, sc: 2, vic: 16, yq: 1, cn: 3, pr: 1, top: 0x1234, bottom: 0x2345, left: 0x3456, right: 0x4567 };
        let p = a.to_packet();
        assert_eq!(p.hb, [0x82, 2, 13]);
        assert!(p.infoframe_checksum_ok());
        assert_eq!(Avi::from_packet(&p), Some(a));
        let d = a.data();
        assert_eq!(d[0], 0b0101_0110, "Y1 Y0 A0 B1 B0 S1 S0 with bit 7 reserved");
        assert_eq!(d[4], 0b0111_0001, "YQ1 YQ0 CN1 CN0 PR3..PR0");
        assert_eq!(&d[5..7], &[0x34, 0x12]);
    }

    #[test]
    fn audio_and_vsi_round_trip() {
        let a = AudioIf { ct: 0, cc: 1, ss: 0, sf: 0, ca: 0, dm_inh: false, lsv: 0, lfepbl: 1 };
        let p = a.to_packet();
        assert_eq!(p.hb, [0x84, 1, 10]);
        assert!(p.infoframe_checksum_ok());
        assert_eq!(AudioIf::from_packet(&p), Some(a));
        for v in [Vsi { format: 0, ..Default::default() }, Vsi { format: 1, hdmi_vic: 3, ..Default::default() }, Vsi { format: 2, structure_3d: 0, ..Default::default() }, Vsi { format: 2, structure_3d: 8, ext_data: 5, ..Default::default() }] {
            let p = v.to_packet();
            assert!(p.infoframe_checksum_ok());
            assert_eq!(&p.body()[1..4], &[0x03, 0x0C, 0x00]);
            assert_eq!(Vsi::from_packet(&p), Some(v));
        }
        assert_eq!(Vsi { format: 1, hdmi_vic: 1, ..Default::default() }.to_packet().hb, [0x81, 1, 5]);
    }
}
