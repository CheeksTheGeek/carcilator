// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The card registers of SD-PM 3.5: OCR (Table 3-8), CID (Table 3-9), CSD (Table 3-10, version 1.0 structure; the version 2.0
//! structure of high-capacity cards is "defined here"), SCR (Table 3-23), SD Status (Table 3-29) and the RCA.

use super::crc::crc7;

/// Voltage window of the manual's card: bits 15 to 23 (2.7 - 3.6 V), `00FF8000h` (Figure 3-8).
pub const OCR_WINDOW: u32 = 0x00ff_8000;
/// OCR bit 31: power-up routine finished (the "busy" bit is LOW while busy).
pub const OCR_READY: u32 = 1 << 31;
/// OCR bit 30: card capacity status, high-capacity card (defined here, layer 2.00; valid when the ready bit is set).
pub const OCR_CCS: u32 = 1 << 30;
/// ACMD41 argument bit 30: the host supports high-capacity cards (HCS, defined here, layer 2.00).
pub const ACMD41_HCS: u32 = 1 << 30;

fn get(v: u128, hi: u32, lo: u32) -> u128 {
    (v >> lo) & ((1u128 << (hi - lo + 1)) - 1)
}

fn put(v: &mut u128, hi: u32, lo: u32, x: u128) {
    let m = ((1u128 << (hi - lo + 1)) - 1) << lo;
    *v = (*v & !m) | ((x << lo) & m);
}

/// Big-endian bytes of a 128-bit register (byte 0 is bits 127:120, as transmitted).
pub fn reg_bytes(v: u128) -> [u8; 16] {
    v.to_be_bytes()
}

/// The CRC7 field (bits 7:1) of a CID or CSD value is computed over bits 127:8 and bit 0 is 1.
pub fn seal(mut v: u128) -> u128 {
    let b = (v >> 8).to_be_bytes();
    // bits 127:8 are the top 15 bytes of the register
    let crc = crc7(&b[1..16]);
    put(&mut v, 7, 1, u128::from(crc));
    v | 1
}

/// Does the CRC7 field of a CID / CSD value match its contents?
pub fn crc_ok(v: u128) -> bool {
    seal(v & !0xff) == v && v & 1 == 1
}

// ----------------------------------------------------------------------------------------------------------------------- CID

/// Card identification register (SD-PM Table 3-9).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cid {
    pub mid: u8,
    pub oid: [u8; 2],
    pub pnm: [u8; 5],
    pub prv: u8,
    pub psn: u32,
    /// Manufacture date, 12 bits: yy (offset from 2000) and month (Table 3-9: Apr 2001 = 0x014).
    pub mdt: u16,
}

impl Default for Cid {
    fn default() -> Cid {
        Cid { mid: 0x03, oid: *b"SD", pnm: *b"SD016", prv: 0x30, psn: 0x1234_5678, mdt: 0x014 }
    }
}

impl Cid {
    pub fn encode(&self) -> u128 {
        let mut v = 0u128;
        put(&mut v, 127, 120, u128::from(self.mid));
        put(&mut v, 119, 104, u128::from(u16::from_be_bytes(self.oid)));
        let pnm = self.pnm.iter().fold(0u128, |a, &b| (a << 8) | u128::from(b));
        put(&mut v, 103, 64, pnm);
        put(&mut v, 63, 56, u128::from(self.prv));
        put(&mut v, 55, 24, u128::from(self.psn));
        put(&mut v, 19, 8, u128::from(self.mdt & 0xfff));
        seal(v)
    }
    pub fn decode(v: u128) -> Cid {
        let pnm = get(v, 103, 64) as u64;
        let mut p = [0u8; 5];
        for (i, b) in p.iter_mut().enumerate() {
            *b = (pnm >> (8 * (4 - i))) as u8;
        }
        Cid {
            mid: get(v, 127, 120) as u8,
            oid: (get(v, 119, 104) as u16).to_be_bytes(),
            pnm: p,
            prv: get(v, 63, 56) as u8,
            psn: get(v, 55, 24) as u32,
            mdt: get(v, 19, 8) as u16,
        }
    }
}

// ----------------------------------------------------------------------------------------------------------------------- CSD

/// Card-specific data. `v2 = false` is the version 1.0 structure of Table 3-10 (capacity from C_SIZE, C_SIZE_MULT and READ_BL_LEN);
/// `v2 = true` is the structure of high-capacity cards (defined here: CSD_STRUCTURE 1, the 22-bit C_SIZE in bits 69:48, capacity
/// `(C_SIZE + 1) * 512 KiB`, READ_BL_LEN and WRITE_BL_LEN fixed at 9).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Csd {
    pub v2: bool,
    pub taac: u8,
    pub nsac: u8,
    pub tran_speed: u8,
    pub ccc: u16,
    pub read_bl_len: u8,
    pub read_bl_partial: bool,
    pub write_blk_misalign: bool,
    pub read_blk_misalign: bool,
    pub dsr_imp: bool,
    pub c_size: u32,
    pub vdd_r_curr_min: u8,
    pub vdd_r_curr_max: u8,
    pub vdd_w_curr_min: u8,
    pub vdd_w_curr_max: u8,
    pub c_size_mult: u8,
    pub erase_blk_en: bool,
    pub sector_size: u8,
    pub wp_grp_size: u8,
    pub wp_grp_enable: bool,
    pub r2w_factor: u8,
    pub write_bl_len: u8,
    pub write_bl_partial: bool,
    pub file_format_grp: bool,
    pub copy: bool,
    pub perm_write_protect: bool,
    pub tmp_write_protect: bool,
    pub file_format: u8,
}

impl Csd {
    /// The SanDisk values of Table 3-10 for a card of `blocks` 512-byte blocks (version 1.0 structure, `blocks` a multiple of 4 with
    /// C_SIZE <= 4095), erase sectors of `sector_blocks` blocks and write-protect groups of `wp_sectors` sectors (`0`: group
    /// protection not enabled).
    pub fn sandisk(blocks: u32, sector_blocks: u32, wp_sectors: u32) -> Csd {
        let (c_size, c_size_mult) = geometry(blocks);
        Csd {
            v2: false,
            taac: 0x26,
            nsac: 0,
            tran_speed: 0x32,
            ccc: 0x1f5,
            read_bl_len: 9,
            read_bl_partial: true,
            write_blk_misalign: false,
            read_blk_misalign: false,
            dsr_imp: false,
            c_size,
            vdd_r_curr_min: 7,
            vdd_r_curr_max: 6,
            vdd_w_curr_min: 7,
            vdd_w_curr_max: 6,
            c_size_mult,
            erase_blk_en: true,
            sector_size: (sector_blocks.clamp(1, 128) - 1) as u8,
            wp_grp_size: (wp_sectors.clamp(1, 128) - 1) as u8,
            wp_grp_enable: wp_sectors > 0,
            r2w_factor: 4,
            write_bl_len: 9,
            write_bl_partial: false,
            file_format_grp: false,
            copy: true,
            perm_write_protect: false,
            tmp_write_protect: false,
            file_format: 0,
        }
    }

    /// A high-capacity structure for `blocks` 512-byte blocks (a multiple of 1024).
    pub fn high_capacity(blocks: u32) -> Csd {
        let mut c = Csd::sandisk(4096, 128, 0);
        c.v2 = true;
        c.taac = 0x0e;
        c.read_bl_partial = false;
        c.c_size = blocks / 1024 - 1;
        c.c_size_mult = 0;
        c.sector_size = 127;
        c.wp_grp_size = 0;
        c.wp_grp_enable = false;
        c.r2w_factor = 2;
        c.copy = false;
        c
    }

    /// Capacity in 512-byte blocks.
    pub fn blocks512(&self) -> u64 {
        if self.v2 {
            (u64::from(self.c_size) + 1) * 1024
        } else {
            let n = (u64::from(self.c_size) + 1) << (self.c_size_mult + 2);
            (n << self.read_bl_len) / 512
        }
    }

    /// Erase sector size in write blocks (`SECTOR_SIZE + 1`).
    pub fn sector_blocks(&self) -> u32 {
        u32::from(self.sector_size) + 1
    }

    /// Write-protect group size in write blocks (`(WP_GRP_SIZE + 1) * (SECTOR_SIZE + 1)`).
    pub fn wp_group_blocks(&self) -> u32 {
        (u32::from(self.wp_grp_size) + 1) * self.sector_blocks()
    }

    pub fn encode(&self) -> u128 {
        let mut v = 0u128;
        put(&mut v, 127, 126, u128::from(self.v2));
        put(&mut v, 119, 112, u128::from(self.taac));
        put(&mut v, 111, 104, u128::from(self.nsac));
        put(&mut v, 103, 96, u128::from(self.tran_speed));
        put(&mut v, 95, 84, u128::from(self.ccc));
        put(&mut v, 83, 80, u128::from(self.read_bl_len));
        put(&mut v, 79, 79, u128::from(self.read_bl_partial));
        put(&mut v, 78, 78, u128::from(self.write_blk_misalign));
        put(&mut v, 77, 77, u128::from(self.read_blk_misalign));
        put(&mut v, 76, 76, u128::from(self.dsr_imp));
        if self.v2 {
            put(&mut v, 69, 48, u128::from(self.c_size));
        } else {
            put(&mut v, 73, 62, u128::from(self.c_size));
            put(&mut v, 61, 59, u128::from(self.vdd_r_curr_min));
            put(&mut v, 58, 56, u128::from(self.vdd_r_curr_max));
            put(&mut v, 55, 53, u128::from(self.vdd_w_curr_min));
            put(&mut v, 52, 50, u128::from(self.vdd_w_curr_max));
            put(&mut v, 49, 47, u128::from(self.c_size_mult));
        }
        put(&mut v, 46, 46, u128::from(self.erase_blk_en));
        put(&mut v, 45, 39, u128::from(self.sector_size));
        put(&mut v, 38, 32, u128::from(self.wp_grp_size));
        put(&mut v, 31, 31, u128::from(self.wp_grp_enable));
        put(&mut v, 28, 26, u128::from(self.r2w_factor));
        put(&mut v, 25, 22, u128::from(self.write_bl_len));
        put(&mut v, 21, 21, u128::from(self.write_bl_partial));
        put(&mut v, 15, 15, u128::from(self.file_format_grp));
        put(&mut v, 14, 14, u128::from(self.copy));
        put(&mut v, 13, 13, u128::from(self.perm_write_protect));
        put(&mut v, 12, 12, u128::from(self.tmp_write_protect));
        put(&mut v, 11, 10, u128::from(self.file_format));
        seal(v)
    }

    pub fn decode(v: u128) -> Csd {
        let v2 = get(v, 127, 126) == 1;
        let b = |hi: u32, lo: u32| get(v, hi, lo);
        Csd {
            v2,
            taac: b(119, 112) as u8,
            nsac: b(111, 104) as u8,
            tran_speed: b(103, 96) as u8,
            ccc: b(95, 84) as u16,
            read_bl_len: b(83, 80) as u8,
            read_bl_partial: b(79, 79) != 0,
            write_blk_misalign: b(78, 78) != 0,
            read_blk_misalign: b(77, 77) != 0,
            dsr_imp: b(76, 76) != 0,
            c_size: if v2 { b(69, 48) as u32 } else { b(73, 62) as u32 },
            vdd_r_curr_min: b(61, 59) as u8,
            vdd_r_curr_max: b(58, 56) as u8,
            vdd_w_curr_min: b(55, 53) as u8,
            vdd_w_curr_max: b(52, 50) as u8,
            c_size_mult: if v2 { 0 } else { b(49, 47) as u8 },
            erase_blk_en: b(46, 46) != 0,
            sector_size: b(45, 39) as u8,
            wp_grp_size: b(38, 32) as u8,
            wp_grp_enable: b(31, 31) != 0,
            r2w_factor: b(28, 26) as u8,
            write_bl_len: b(25, 22) as u8,
            write_bl_partial: b(21, 21) != 0,
            file_format_grp: b(15, 15) != 0,
            copy: b(14, 14) != 0,
            perm_write_protect: b(13, 13) != 0,
            tmp_write_protect: b(12, 12) != 0,
            file_format: b(11, 10) as u8,
        }
    }

    /// TAAC of Table 3-12 in ps.
    pub fn taac_ps(&self) -> u64 {
        const VAL: [u64; 16] = [0, 10, 12, 13, 15, 20, 25, 30, 35, 40, 45, 50, 55, 60, 70, 80];
        let unit = 1000u64 * 10u64.pow(u32::from(self.taac & 7));
        VAL[usize::from((self.taac >> 3) & 15)] * unit / 10
    }

    /// The read access time of SD-PM 4.7.2 in clock cycles of period `clk_ps`: TAAC + NSAC * 100 clocks.
    pub fn read_access_clks(&self, clk_ps: u64) -> u64 {
        self.taac_ps().div_ceil(clk_ps) + u64::from(self.nsac) * 100
    }

    /// TRAN_SPEED of Table 3-13 in kbit/s.
    pub fn tran_speed_kbps(&self) -> u64 {
        const VAL: [u64; 16] = [0, 10, 12, 13, 15, 20, 25, 30, 35, 40, 45, 50, 55, 60, 70, 80];
        let unit = 100u64 * 10u64.pow(u32::from(self.tran_speed & 7));
        VAL[usize::from((self.tran_speed >> 3) & 15)] * unit / 10
    }
}

/// C_SIZE and C_SIZE_MULT for `blocks` 512-byte blocks: the largest multiplier that divides the block count with C_SIZE <= 4095.
fn geometry(blocks: u32) -> (u32, u8) {
    for mult in (0..=7u8).rev() {
        let n = 1u32 << (mult + 2);
        if blocks.is_multiple_of(n) && blocks / n >= 1 && blocks / n - 1 <= 4095 {
            return (blocks / n - 1, mult);
        }
    }
    panic!("sd: {blocks} blocks cannot be coded in a version 1.0 CSD (a multiple of 4 blocks, at most 4096 * 512 blocks)");
}

// ----------------------------------------------------------------------------------------------------------------------- SCR

/// SD configuration register (SD-PM Table 3-23), 64 bits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Scr {
    pub structure: u8,
    pub spec: u8,
    pub data_stat_after_erase: bool,
    pub security: u8,
    pub bus_widths: u8,
}

impl Scr {
    /// The SanDisk values: structure 1.0, specification 1.01, security protocol 2, bus widths 1 and 4 (`5`).
    pub fn sandisk() -> Scr {
        Scr { structure: 0, spec: 0, data_stat_after_erase: false, security: 2, bus_widths: 5 }
    }
    /// A layer 2.00 card (SD_SPEC = 1, defined here).
    pub fn v2() -> Scr {
        Scr { spec: 1, ..Scr::sandisk() }
    }
    pub fn encode(&self) -> [u8; 8] {
        let mut v = 0u64;
        v |= u64::from(self.structure & 15) << 60;
        v |= u64::from(self.spec & 15) << 56;
        v |= u64::from(self.data_stat_after_erase) << 55;
        v |= u64::from(self.security & 7) << 52;
        v |= u64::from(self.bus_widths & 15) << 48;
        v.to_be_bytes()
    }
    pub fn decode(b: &[u8; 8]) -> Scr {
        let v = u64::from_be_bytes(*b);
        Scr {
            structure: ((v >> 60) & 15) as u8,
            spec: ((v >> 56) & 15) as u8,
            data_stat_after_erase: (v >> 55) & 1 != 0,
            security: ((v >> 52) & 7) as u8,
            bus_widths: ((v >> 48) & 15) as u8,
        }
    }
}

// ----------------------------------------------------------------------------------------------------------------------- SD Status

/// SD Status (SD-PM Table 3-29): one 512-bit block, bit 511 transmitted first.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SdStatus {
    /// DAT_BUS_WIDTH: `0` 1 bit, `2` 4 bits.
    pub bus_width: u8,
    pub secured_mode: bool,
    /// SD_CARD_TYPE: 0 regular SD read/write card, 1 SD ROM card.
    pub card_type: u16,
    pub protected_area: u32,
}

impl SdStatus {
    pub fn encode(&self) -> [u8; 64] {
        let mut b = [0u8; 64];
        b[0] = (self.bus_width & 3) << 6 | u8::from(self.secured_mode) << 5;
        b[2..4].copy_from_slice(&self.card_type.to_be_bytes());
        b[4..8].copy_from_slice(&self.protected_area.to_be_bytes());
        b
    }
    pub fn decode(b: &[u8; 64]) -> SdStatus {
        SdStatus {
            bus_width: b[0] >> 6,
            secured_mode: b[0] & 0x20 != 0,
            card_type: u16::from_be_bytes([b[2], b[3]]),
            protected_area: u32::from_be_bytes([b[4], b[5], b[6], b[7]]),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cid_roundtrip_and_crc() {
        let c = Cid::default();
        let v = c.encode();
        assert!(crc_ok(v));
        assert_eq!(Cid::decode(v), c);
        assert_eq!(v & 1, 1);
    }

    #[test]
    fn csd_matches_the_manual_values() {
        // SD016: C_SIZE = 899 (383h), C_SIZE_MULT = 3 (Table 3-10): 900 * 32 blocks of 512 bytes
        let mut c = Csd::sandisk(900 * 32, 32, 128);
        c.c_size = 899;
        c.c_size_mult = 3;
        c.sector_size = 31;
        c.wp_grp_size = 127;
        let v = c.encode();
        assert!(crc_ok(v));
        assert_eq!(Csd::decode(v), c);
        assert_eq!(c.blocks512(), 900 * 32);
        assert_eq!(c.taac_ps(), 1_500_000_000);
        assert_eq!(c.tran_speed_kbps(), 25_000);
        // CCC 1F5h, READ_BL_LEN 9, FILE_FORMAT 0, COPY 1
        assert_eq!(get(v, 95, 84), 0x1f5);
        assert_eq!(get(v, 83, 80), 9);
        assert_eq!(geometry(8192), (15, 7));
    }

    #[test]
    fn csd_high_capacity() {
        let c = Csd::high_capacity(1 << 22);
        let v = c.encode();
        assert!(crc_ok(v));
        let d = Csd::decode(v);
        assert!(d.v2);
        assert_eq!(d.blocks512(), 1 << 22);
    }

    #[test]
    fn scr_and_ssr_roundtrip() {
        let s = Scr::sandisk();
        assert_eq!(Scr::decode(&s.encode()), s);
        assert_eq!(s.encode()[0], 0);
        assert_eq!(s.encode()[1], 0x25);
        let q = SdStatus { bus_width: 2, secured_mode: false, card_type: 0, protected_area: 77 };
        assert_eq!(SdStatus::decode(&q.encode()), q);
    }

    #[test]
    fn status_bit_helpers() {
        use super::super::cmds::status::*;
        assert_eq!(spi_r1(ILLEGAL_COMMAND | COM_CRC_ERROR, true), 0b0000_1101);
        assert_eq!(spi_r1(OUT_OF_RANGE | ADDRESS_ERROR | ERASE_SEQ_ERROR | ERASE_RESET, false), 0b0111_0010);
        assert_eq!(spi_r2_byte2(OUT_OF_RANGE | CARD_IS_LOCKED), 0b1000_0001);
        assert_eq!(r6_bits(COM_CRC_ERROR | ERROR | (4 << 9) | READY_FOR_DATA), 0xa900);
        assert_eq!(state_field(4 << 9), 4);
    }
}
