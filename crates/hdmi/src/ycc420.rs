// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! YCbCr 4:2:0 pixel encoding (HDMI 2.1 section 7.1, 7.1.1; the same text is in HDMI 2.0): the mapping of two horizontally successive 4:2:0 pixels onto one 4:4:4 pixel
//! (Figure 7-1, Tables 7-2 .. 7-5), which the deep colour packer of `deepcolor` then transports (the TMDS character rate is half that of 4:4:4 at the same pixel clock).
//!
//! Channel 0 carries CB on even lines and CR on odd lines (one sample per two pixels), channel 1 the first Y of the pair, channel 2 the second Y. A 4:2:0 frame of `w` x `h`
//! pixels is therefore a 4:4:4 raster of `w / 2` x `h` mapped pixels. Not modelled: the nominal sub-sampling position (Figure 7-2 is a figure of the sample sites, not a stream
//! property), the EDID Y420VDB / Y420CMDB (CTA-861-G data blocks, not in the HDMI text).

/// Map the pair of luma samples `y` and the chroma sample `c` (CB when `line` is even, CR when odd) of 4:2:0 pixels 2k / 2k+1 onto a 4:4:4 pixel `[ch0, ch1, ch2]`.
pub fn pack(y: [u16; 2], c: u16) -> [u16; 3] {
    [c, y[0], y[1]]
}

/// The inverse: `(chroma, [Y of the even pixel, Y of the odd pixel])`.
pub fn unpack(px: [u16; 3]) -> (u16, [u16; 2]) {
    (px[0], [px[1], px[2]])
}

/// Is the chroma of this line CB (even lines) or CR (odd lines)?
pub fn is_cb(line: u32) -> bool {
    line.is_multiple_of(2)
}

/// A 4:2:0 test picture: luma for every pixel, one chroma sample per line and pair of pixels (CB on even lines, CR on odd lines), all `bpc` bits.
pub fn luma(x: u32, y: u32, frame: u32, bpc: u32) -> u16 {
    ((x.wrapping_mul(11) ^ y.wrapping_mul(29) ^ frame.wrapping_mul(5)) & ((1 << bpc) - 1)) as u16
}

pub fn chroma(pair: u32, y: u32, frame: u32, bpc: u32) -> u16 {
    ((pair.wrapping_mul(3).wrapping_add(y.wrapping_mul(17)) ^ (frame << 2) ^ if is_cb(y) { 0 } else { 0x55 }) & ((1 << bpc) - 1)) as u16
}

/// The mapped 4:4:4 pixel at pair index `pair` (4:2:0 pixels 2 pair and 2 pair + 1), line `y`: what a 4:2:0 source feeds to the pixel packer.
pub fn mapped_pixel(pair: u32, y: u32, frame: u32, bpc: u32) -> [u16; 3] {
    pack([luma(2 * pair, y, frame, bpc), luma(2 * pair + 1, y, frame, bpc)], chroma(pair, y, frame, bpc))
}

/// The pixel clock in Hz of a 4:2:0 stream with the given TMDS character rate and colour depth in bits per pixel of the MAPPED 4:4:4 pixel (24, 30, 36, 48): two 4:2:0 pixels
/// per mapped pixel, and `depth / 24` characters per mapped pixel.
pub fn pixel_clock_hz(char_rate_hz: u64, depth_bits: u32) -> u64 {
    2 * char_rate_hz * 24 / u64::from(depth_bits)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mapping_is_table_7_2() {
        // Line 0: channel 0 CB00, channel 1 Y00, channel 2 Y01; line 1: CR00 / Y10 / Y11 (Table 7-2, first column)
        assert_eq!(pack([0x11, 0x22], 0x33), [0x33, 0x11, 0x22]);
        assert_eq!(unpack([0x33, 0x11, 0x22]), (0x33, [0x11, 0x22]));
        assert!(is_cb(0) && !is_cb(1) && is_cb(2));
    }

    #[test]
    fn character_rate_is_half_of_4_4_4() {
        // 3840 x 2160 at 60 Hz: pixel clock 594 MHz; 8 bit 4:2:0 needs 297 Mcsc
        assert_eq!(pixel_clock_hz(297_000_000, 24), 594_000_000);
        // 10 bit: 297 * 30/24 = 371.25 Mcsc
        assert_eq!(pixel_clock_hz(371_250_000, 30), 594_000_000);
    }
}
