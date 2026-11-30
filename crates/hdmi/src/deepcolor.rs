// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Pixel packing (6.5): 24 / 30 / 36 / 48 bit colour pixel groups and fragments, the HSYNC / VSYNC group patterns of blanking, the packing phase
//! indication, YCbCr 4:2:2 and pixel repetition.

/// Colour depth in bits per pixel (RGB or YCbCr 4:4:4).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Depth {
    D24,
    D30,
    D36,
    D48,
}

impl Depth {
    /// Bits per component.
    pub fn bpc(self) -> u32 {
        match self {
            Depth::D24 => 8,
            Depth::D30 => 10,
            Depth::D36 => 12,
            Depth::D48 => 16,
        }
    }
    /// Pixels per pixel group (6.5.2).
    pub fn pixels(self) -> usize {
        match self {
            Depth::D24 => 1,
            Depth::D30 => 4,
            Depth::D36 => 2,
            Depth::D48 => 1,
        }
    }
    /// Fragments (TMDS characters) per pixel group.
    pub fn fragments(self) -> usize {
        match self {
            Depth::D24 => 1,
            Depth::D30 => 5,
            Depth::D36 => 3,
            Depth::D48 => 2,
        }
    }
    /// The CD field of the General Control Packet (Table 6-1).
    pub fn cd(self) -> u8 {
        match self {
            Depth::D24 => 4,
            Depth::D30 => 5,
            Depth::D36 => 6,
            Depth::D48 => 7,
        }
    }
    pub fn from_cd(cd: u8) -> Option<Depth> {
        match cd {
            4 => Some(Depth::D24),
            5 => Some(Depth::D30),
            6 => Some(Depth::D36),
            7 => Some(Depth::D48),
            _ => None,
        }
    }
    /// The PP field (Table 6-2) for the packing phase `phase` (0-based fragment index) of the last character of a video period; phase 0 has no code.
    pub fn pp_of_phase(self, phase: usize) -> Option<u8> {
        let l = self.fragments();
        if l == 1 {
            return None;
        }
        match phase % l {
            0 => None,
            p if p == l - 1 => Some(0),
            p => Some(p as u8),
        }
    }
    /// The phase of the last fragment of a group (10P4, 12P2, 16P1); `None` for 24 bit.
    pub fn last_phase(self) -> usize {
        self.fragments() - 1
    }
}

/// Pack the components of one pixel group of one channel into its fragments (one byte per TMDS character): the components are concatenated LSB first and cut
/// into bytes (this reproduces every table of 6.5.2: 10P0 = A0..A7, 10P1 = A8 A9 B0..B5, ...).
pub fn pack_group(depth: Depth, comps: &[u16]) -> Vec<u8> {
    assert_eq!(comps.len(), depth.pixels());
    let bpc = depth.bpc();
    let mut acc: u64 = 0;
    for (i, &c) in comps.iter().enumerate() {
        acc |= (c as u64 & ((1u64 << bpc) - 1)) << (i as u32 * bpc);
    }
    (0..depth.fragments()).map(|f| (acc >> (8 * f)) as u8).collect()
}

/// Inverse of [`pack_group`].
pub fn unpack_group(depth: Depth, frags: &[u8]) -> Vec<u16> {
    assert_eq!(frags.len(), depth.fragments());
    let mut acc: u64 = 0;
    for (f, &b) in frags.iter().enumerate() {
        acc |= (b as u64) << (8 * f);
    }
    let bpc = depth.bpc();
    (0..depth.pixels()).map(|i| ((acc >> (i as u32 * bpc)) & ((1u64 << bpc) - 1)) as u16).collect()
}

/// The (HSYNC, VSYNC) carried by fragment `phase` of a pixel group in blanking, from the per-pixel values `px` of the group (6.5.2: 24 bit S; 30 bit S T U V V;
/// 36 bit S T T; 48 bit S S).
pub fn sync_fragment(depth: Depth, phase: usize, px: &[(bool, bool)]) -> (bool, bool) {
    let idx = match depth {
        Depth::D24 => 0,
        Depth::D30 => phase.min(3),
        Depth::D36 => phase.min(1),
        Depth::D48 => 0,
    };
    px[idx]
}

/// 30-bit remnant (6.5.2): when a video period ends after fragment `last_phase` the blanking continues with the bridge states 10PC2 = T, 10PC3 = U, 10PC4 = V
/// before the normal sequence restarts. Returns the pixel index of the pixel whose sync value the fragment `phase` carries.
pub fn remnant_sync_index(depth: Depth, phase: usize) -> usize {
    match depth {
        Depth::D30 => match phase {
            2 => 1,
            3 => 2,
            _ => 3,
        },
        Depth::D36 => phase.min(1),
        _ => 0,
    }
}

/// YCbCr 4:2:2 (Figure 6-2): 12-bit Y and 12-bit C (Cb on even pixels, Cr on odd) -> the bytes on channels 0, 1, 2.
pub fn ycbcr422_channels(y: u16, c: u16) -> [u8; 3] {
    [((y & 0xF) | ((c & 0xF) << 4)) as u8, (y >> 4) as u8, (c >> 4) as u8]
}

/// Inverse of [`ycbcr422_channels`]: `(y, c)`.
pub fn ycbcr422_split(ch: [u8; 3]) -> (u16, u16) {
    (((ch[1] as u16) << 4) | (ch[0] & 0xF) as u16, ((ch[2] as u16) << 4) | (ch[0] >> 4) as u16)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tables_of_6_5_2() {
        // 30 bit: A B C D 10-bit each; fragment 1 = A8 A9 B0..B5
        let f = pack_group(Depth::D30, &[0x3FF, 0x000, 0x3FF, 0x000]);
        assert_eq!(f.len(), 5);
        assert_eq!(f[0], 0xFF); // A0..A7
        assert_eq!(f[1], 0b0000_0011); // A8 A9, then B0..B5 = 0
        assert_eq!(f[2], 0xF0); // B6..B9 = 0 (bits 0..3), C0..C3 = 1 (bits 4..7)
        let f = pack_group(Depth::D30, &[0, 0x3FF, 0, 0]);
        assert_eq!(f[1], 0b1111_1100, "B0..B5 are bits 2..7 of fragment 1");
        assert_eq!(f[2], 0b0000_1111, "B6..B9 are bits 0..3 of fragment 2");
        // 36 bit
        let f = pack_group(Depth::D36, &[0xABC, 0x123]);
        assert_eq!(f, vec![0xBC, 0x3A, 0x12]);
        // 48 bit
        assert_eq!(pack_group(Depth::D48, &[0xBEEF]), vec![0xEF, 0xBE]);
        assert_eq!(pack_group(Depth::D24, &[0x5A]), vec![0x5A]);
    }

    #[test]
    fn pack_unpack_round_trip() {
        let mut x = 7u32;
        for d in [Depth::D24, Depth::D30, Depth::D36, Depth::D48] {
            for _ in 0..200 {
                let comps: Vec<u16> = (0..d.pixels())
                    .map(|_| {
                        x = x.wrapping_mul(1103515245).wrapping_add(12345);
                        ((x >> 8) as u16) & ((1u32 << d.bpc()) - 1) as u16
                    })
                    .collect();
                assert_eq!(unpack_group(d, &pack_group(d, &comps)), comps);
            }
        }
    }

    #[test]
    fn phase_codes_and_sync_groups() {
        // Table 6-2: phase 4 -> PP 0, 1 -> 1, 2 -> 2, 3 -> 3
        assert_eq!(Depth::D30.pp_of_phase(4), Some(0));
        assert_eq!(Depth::D30.pp_of_phase(1), Some(1));
        assert_eq!(Depth::D30.pp_of_phase(3), Some(3));
        assert_eq!(Depth::D36.pp_of_phase(2), Some(0));
        assert_eq!(Depth::D36.pp_of_phase(1), Some(1));
        assert_eq!(Depth::D48.pp_of_phase(1), Some(0));
        assert_eq!(Depth::D30.pp_of_phase(0), None);
        let s = [(false, false), (true, false), (false, true), (true, true)];
        let seq30: Vec<_> = (0..5).map(|p| sync_fragment(Depth::D30, p, &s)).collect();
        assert_eq!(seq30, vec![s[0], s[1], s[2], s[3], s[3]], "S T U V V");
        let seq36: Vec<_> = (0..3).map(|p| sync_fragment(Depth::D36, p, &s)).collect();
        assert_eq!(seq36, vec![s[0], s[1], s[1]], "S T T");
        assert_eq!((0..2).map(|p| sync_fragment(Depth::D48, p, &s)).collect::<Vec<_>>(), vec![s[0], s[0]]);
    }

    #[test]
    fn ycbcr_422_round_trip() {
        for (y, c) in [(0xABCu16, 0x123u16), (0xFFF, 0), (0, 0xFFF)] {
            assert_eq!(ycbcr422_split(ycbcr422_channels(y, c)), (y, c));
        }
        assert_eq!(ycbcr422_channels(0xABC, 0x123), [0x3C, 0xAB, 0x12], "ch0 = Y[3:0] | C[3:0] << 4, ch1 = Y[11:4], ch2 = C[11:4]");
    }
}
