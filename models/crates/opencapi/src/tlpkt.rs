// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! TL packets: field codecs for the host to device set (rd_mem, write_mem, pr_rd_mem, pr_wr_mem, config_read, config_write and the device responses mem_rd_response,
//! mem_rd_fail, mem_wr_response, mem_wr_fail, mem_cntl_done) and both credit returns; the other operations are carried opaque (opcode only). Layouts are the figures of the
//! packet specifications (TL 3.0 / 3.1 / 4.0 section 2): packet bit 28 * k + j is bit j of slot k, opcode in bits 7:0.

use crate::tlspec::*;

/// A packet of up to four slots (112 bits). Operations of six slots are not carried by this codec.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pkt {
    pub op: &'static Op,
    pub bits: u128,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Fields {
    pub tag: u16,
    pub pa: u64,
    /// data length: 1 = 64 bytes, 2 = 128, 3 = 256 (0 reserved)
    pub dl: u8,
    /// data part (offset in 64-byte units) of a response
    pub dp: u8,
    /// partial length: 2^pl bytes (0 .. 5)
    pub pl: u8,
    /// configuration command type (1 = fails)
    pub t: bool,
    /// memory attribute data (rd_mem, TL 3.1 and later)
    pub mad: u8,
    /// ordering (write_mem, TL 4.0)
    pub os: bool,
    pub resp_code: u8,
}

fn put(b: &mut u128, lo: u32, n: u32, v: u64) {
    let m = (1u128 << n) - 1;
    *b = (*b & !(m << lo)) | ((v as u128 & m) << lo);
}

fn get(b: u128, lo: u32, n: u32) -> u64 {
    (b >> lo & ((1u128 << n) - 1)) as u64
}

impl Pkt {
    pub fn new(op: &'static Op) -> Pkt {
        Pkt { op, bits: op.opcode as u128 }
    }

    pub fn opcode(&self) -> u8 {
        self.bits as u8
    }

    /// Bytes of the packet as slots: 28 bits each, `slots` of them.
    pub fn slot(&self, k: u32) -> u32 {
        (self.bits >> (28 * k) & 0x0FFF_FFFF) as u32
    }

    /// Does the codec know the layout of this operation?
    pub fn has_codec(op: &Op) -> bool {
        matches!(
            op.name,
            "nop" | "rd_mem" | "write_mem" | "pr_rd_mem" | "pr_wr_mem" | "config_read" | "config_write" | "mem_rd_response" | "mem_rd_fail" | "mem_wr_response" | "mem_wr_fail" | "mem_cntl_done" | "return_tlx_credits" | "return_tl_credits"
        )
    }

    pub fn encode(rev: Rev, op: &'static Op, f: &Fields) -> Pkt {
        let mut b: u128 = op.opcode as u128;
        match op.name {
            "rd_mem" | "write_mem" => {
                if op.name == "rd_mem" && rev >= Rev::Tl31 {
                    put(&mut b, 8, 4, f.mad as u64 & 0xF);
                    put(&mut b, 33, 23, f.pa >> 5 & 0x7F_FFFF);
                    put(&mut b, 28, 4, (f.mad >> 4) as u64);
                } else {
                    put(&mut b, 34, 22, f.pa >> 6 & 0x3F_FFFF);
                }
                put(&mut b, 56, 28, f.pa >> 28 & 0x0FFF_FFFF);
                put(&mut b, 84, 8, f.pa >> 56);
                put(&mut b, 92, 16, f.tag as u64);
                put(&mut b, 110, 2, f.dl as u64);
                if op.name == "write_mem" && rev >= Rev::Tl40 {
                    put(&mut b, 108, 1, f.os as u64);
                }
            }
            "pr_rd_mem" | "pr_wr_mem" | "config_read" | "config_write" => {
                put(&mut b, 28, 28, f.pa & 0x0FFF_FFFF);
                put(&mut b, 56, 28, f.pa >> 28 & 0x0FFF_FFFF);
                put(&mut b, 84, 8, f.pa >> 56);
                put(&mut b, 92, 16, f.tag as u64);
                if op.name.starts_with("config") {
                    put(&mut b, 108, 1, f.t as u64);
                }
                put(&mut b, 109, 3, f.pl as u64);
            }
            "mem_rd_response" | "mem_rd_fail" | "mem_wr_response" | "mem_wr_fail" => {
                put(&mut b, 8, 16, f.tag as u64);
                put(&mut b, 24, 2, f.dp as u64);
                put(&mut b, 26, 2, f.dl as u64);
                if op.name.ends_with("fail") {
                    put(&mut b, 52, 4, f.resp_code as u64);
                }
            }
            "mem_cntl_done" => {
                put(&mut b, 8, 16, f.tag as u64);
                put(&mut b, 24, 4, f.resp_code as u64);
            }
            _ => {}
        }
        Pkt { op, bits: b }
    }

    pub fn decode(&self, rev: Rev) -> Fields {
        let b = self.bits;
        let mut f = Fields::default();
        match self.op.name {
            "rd_mem" | "write_mem" => {
                f.tag = get(b, 92, 16) as u16;
                f.dl = get(b, 110, 2) as u8;
                f.pa = get(b, 56, 28) << 28 | get(b, 84, 8) << 56;
                if self.op.name == "rd_mem" && rev >= Rev::Tl31 {
                    f.pa |= get(b, 33, 23) << 5;
                    f.mad = (get(b, 8, 4) | get(b, 28, 4) << 4) as u8;
                } else {
                    f.pa |= get(b, 34, 22) << 6;
                }
                if self.op.name == "write_mem" && rev >= Rev::Tl40 {
                    f.os = get(b, 108, 1) == 1;
                }
            }
            "pr_rd_mem" | "pr_wr_mem" | "config_read" | "config_write" => {
                f.tag = get(b, 92, 16) as u16;
                f.pa = get(b, 28, 28) | get(b, 56, 28) << 28 | get(b, 84, 8) << 56;
                f.pl = get(b, 109, 3) as u8;
                if self.op.name.starts_with("config") {
                    f.t = get(b, 108, 1) == 1;
                }
            }
            "mem_rd_response" | "mem_rd_fail" | "mem_wr_response" | "mem_wr_fail" => {
                f.tag = get(b, 8, 16) as u16;
                f.dp = get(b, 24, 2) as u8;
                f.dl = get(b, 26, 2) as u8;
                if self.op.name.ends_with("fail") {
                    f.resp_code = get(b, 52, 4) as u8;
                }
            }
            "mem_cntl_done" => {
                f.tag = get(b, 8, 16) as u16;
                f.resp_code = get(b, 24, 4) as u8;
            }
            _ => {}
        }
        f
    }

    pub fn credits(c: &Credits, tlx: bool) -> Pkt {
        let op = by_name(Rev::Tl40, if tlx { "return_tlx_credits" } else { "return_tl_credits" }).unwrap();
        Pkt { op, bits: c.encode(tlx) }
    }

    /// Data flits that follow the control flit for this packet (TL 5.1.3: one DCP credit per 64-byte data carrier).
    pub fn data_flits(&self, rev: Rev) -> u8 {
        if self.op.dcp < 0 {
            return 0;
        }
        let f = self.decode(rev);
        match self.op.name {
            "write_mem" | "mem_rd_response" => match f.dl {
                1 => 1,
                2 => 2,
                3 => 4,
                _ => 0,
            },
            _ => 1,
        }
    }

    /// Bytes a read / write command covers (None for packets without an address range).
    pub fn bytes(&self, rev: Rev) -> Option<u32> {
        let f = self.decode(rev);
        match self.op.name {
            "rd_mem" | "write_mem" => Some(64 << (f.dl.max(1) - 1)),
            "pr_rd_mem" | "pr_wr_mem" | "config_read" | "config_write" => Some(1 << f.pl.min(5)),
            _ => None,
        }
    }
}

/// Write `n` bits of `v` at bit `lo` of the 56-byte TL content of a control flit (bit 0 = LSB of byte 0).
pub fn bitput(c: &mut [u8; 56], lo: usize, n: usize, v: u128) {
    for i in 0..n {
        let (byte, bit) = ((lo + i) / 8, (lo + i) % 8);
        if v >> i & 1 == 1 {
            c[byte] |= 1 << bit;
        } else {
            c[byte] &= !(1 << bit);
        }
    }
}

pub fn bitget(c: &[u8; 56], lo: usize, n: usize) -> u128 {
    (0..n).fold(0u128, |a, i| a | ((c[(lo + i) / 8] >> ((lo + i) % 8) & 1) as u128) << i)
}

/// Place a packet at a slot of the TL content. Operations of six slots keep their low four slots (the codec does not model their other fields).
pub fn place(content: &mut [u8; 56], slot: u8, p: &Pkt) {
    bitput(content, slot as usize * 28, p.op.slots.min(4) as usize * 28, p.bits);
}

/// The packet of operation `op` at a slot.
pub fn extract(content: &[u8; 56], slot: u8, op: &'static Op) -> Pkt {
    Pkt { op, bits: bitget(content, slot as usize * 28, op.slots.min(4) as usize * 28) }
}

pub fn opcode_at(content: &[u8; 56], slot: u8) -> u8 {
    bitget(content, slot as usize * 28, 8) as u8
}

pub fn slot_is_zero(content: &[u8; 56], slot: u8) -> bool {
    bitget(content, slot as usize * 28, 28) == 0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rd_mem_round_trip_and_layout() {
        let pa = 0x0123_4567_89AB_CD40u64;
        let f = Fields { tag: 0xBEEF, pa, dl: 2, ..Default::default() };
        let op = by_name(Rev::Tl30, "rd_mem").unwrap();
        let p = Pkt::encode(Rev::Tl30, op, &f);
        assert_eq!(p.opcode(), 0x20);
        assert_eq!(get(p.bits, 92, 16), 0xBEEF);
        assert_eq!(p.decode(Rev::Tl30), f);
        // 3.1 and later: PA(27:5) and the memory attribute data
        let g = Fields { tag: 7, pa: 0x40_0020, dl: 1, mad: 0xA5, ..Default::default() };
        let q = Pkt::encode(Rev::Tl31, op, &g);
        assert_eq!(q.decode(Rev::Tl31), g);
        assert_eq!(get(q.bits, 8, 4), 5);
        assert_eq!(get(q.bits, 28, 4), 0xA);
        // the same address with 64-byte granularity is lost in TL 3.0 (bit 5 is reserved there)
        assert_eq!(Pkt::encode(Rev::Tl30, op, &g).decode(Rev::Tl30).pa, 0x40_0000);
    }

    #[test]
    fn partial_and_config_layout() {
        let op = by_name(Rev::Tl30, "config_write").unwrap();
        let f = Fields { tag: 0x1234, pa: 0xFEDC_BA98_7654_3210, pl: 5, t: true, ..Default::default() };
        let p = Pkt::encode(Rev::Tl30, op, &f);
        assert_eq!(p.opcode(), 0xE1);
        assert_eq!(p.decode(Rev::Tl30), f);
        assert_eq!(p.bytes(Rev::Tl30), Some(32));
        assert_eq!(p.data_flits(Rev::Tl30), 1);
        assert_eq!(Pkt::encode(Rev::Tl30, by_name(Rev::Tl30, "pr_rd_mem").unwrap(), &f).data_flits(Rev::Tl30), 0);
    }

    #[test]
    fn response_layout_and_lengths() {
        let op = by_name(Rev::Tl30, "mem_rd_fail").unwrap();
        let f = Fields { tag: 0xAAAA, dl: 3, dp: 0, resp_code: 0xF, ..Default::default() };
        let p = Pkt::encode(Rev::Tl30, op, &f);
        assert_eq!(p.decode(Rev::Tl30), f);
        assert_eq!(get(p.bits, 26, 2), 3);
        assert_eq!(get(p.bits, 52, 4), 0xF);
        let r = Pkt::encode(Rev::Tl30, find(Rev::Tl30, DEV, 0x01).unwrap(), &Fields { dl: 3, ..Default::default() });
        assert_eq!(r.data_flits(Rev::Tl30), 4);
        let w = Pkt::encode(Rev::Tl40, by_name(Rev::Tl40, "write_mem").unwrap(), &Fields { dl: 2, os: true, ..Default::default() });
        assert_eq!(w.data_flits(Rev::Tl40), 2);
        assert!(w.decode(Rev::Tl40).os);
        assert!(!w.decode(Rev::Tl30).os);
    }
}
