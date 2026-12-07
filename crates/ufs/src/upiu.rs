// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! UFS Protocol Information Units (JESD220 clause 10.5 - 10.7): every UPIU type as a lossless byte-level codec. The layout is the general
//! UPIU format of Table 10.3: a 12 byte basic header, 20 bytes of transaction specific fields, EHS (`Total EHS Length` x 32 bytes) and a
//! data segment padded to a multiple of 4 bytes. Reserved bits are kept as they are so that a checker can see them.

pub const HDR: usize = 32;

/// Transaction codes (Table 10.1). Bit 5 is the direction: 0 = initiator to target, 1 = target to initiator.
pub mod tc {
    pub const NOP_OUT: u8 = 0x00;
    pub const COMMAND: u8 = 0x01;
    pub const DATA_OUT: u8 = 0x02;
    pub const TM_REQ: u8 = 0x04;
    pub const QUERY_REQ: u8 = 0x16;
    pub const NOP_IN: u8 = 0x20;
    pub const RESPONSE: u8 = 0x21;
    pub const DATA_IN: u8 = 0x22;
    pub const TM_RESP: u8 = 0x24;
    pub const RTT: u8 = 0x31;
    pub const QUERY_RESP: u8 = 0x36;
    pub const REJECT: u8 = 0x3f;
    pub const ALL: [u8; 12] = [NOP_OUT, COMMAND, DATA_OUT, TM_REQ, QUERY_REQ, NOP_IN, RESPONSE, DATA_IN, TM_RESP, RTT, QUERY_RESP, REJECT];
}

/// Query Function values (Table 10.34) and opcodes (Table 10.36).
pub mod qf {
    pub const READ: u8 = 0x01;
    pub const WRITE: u8 = 0x81;
}
pub mod qop {
    pub const NOP: u8 = 0x00;
    pub const READ_DESC: u8 = 0x01;
    pub const WRITE_DESC: u8 = 0x02;
    pub const READ_ATTR: u8 = 0x03;
    pub const WRITE_ATTR: u8 = 0x04;
    pub const READ_FLAG: u8 = 0x05;
    pub const SET_FLAG: u8 = 0x06;
    pub const CLEAR_FLAG: u8 = 0x07;
    pub const TOGGLE_FLAG: u8 = 0x08;
}

/// Query Response codes (Table 10.47).
pub mod qr {
    pub const SUCCESS: u8 = 0x00;
    pub const NOT_READABLE: u8 = 0xf6;
    pub const NOT_WRITEABLE: u8 = 0xf7;
    pub const ALREADY_WRITTEN: u8 = 0xf8;
    pub const INVALID_LENGTH: u8 = 0xf9;
    pub const INVALID_VALUE: u8 = 0xfa;
    pub const INVALID_SELECTOR: u8 = 0xfb;
    pub const INVALID_INDEX: u8 = 0xfc;
    pub const INVALID_IDN: u8 = 0xfd;
    pub const INVALID_OPCODE: u8 = 0xfe;
    pub const GENERAL_FAILURE: u8 = 0xff;
    pub fn defined(v: u8) -> bool {
        v == SUCCESS || v >= NOT_READABLE
    }
}

/// Task Management Function values (Table 10.28) and service responses (Table 10.32).
pub mod tmf {
    pub const ABORT_TASK: u8 = 0x01;
    pub const ABORT_TASK_SET: u8 = 0x02;
    pub const CLEAR_TASK_SET: u8 = 0x04;
    pub const LU_RESET: u8 = 0x08;
    pub const QUERY_TASK: u8 = 0x80;
    pub const QUERY_TASK_SET: u8 = 0x81;
    pub const ALL: [u8; 6] = [ABORT_TASK, ABORT_TASK_SET, CLEAR_TASK_SET, LU_RESET, QUERY_TASK, QUERY_TASK_SET];
    pub const SR_COMPLETE: u8 = 0x00;
    pub const SR_NOT_SUPPORTED: u8 = 0x04;
    pub const SR_FAILED: u8 = 0x05;
    pub const SR_SUCCEEDED: u8 = 0x08;
    pub const SR_INCORRECT_LUN: u8 = 0x09;
}

/// UTP Response values (Table 10.8) and SCSI status values (Table 10.17).
pub const RESP_SUCCESS: u8 = 0x00;
pub const RESP_FAILURE: u8 = 0x01;
pub const ST_GOOD: u8 = 0x00;
pub const ST_CHECK: u8 = 0x02;
pub const ST_BUSY: u8 = 0x08;
pub const ST_RESERVATION_CONFLICT: u8 = 0x18;
pub const ST_TASK_SET_FULL: u8 = 0x28;

#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct Upiu {
    /// Byte 0: HD (bit 7), DD (bit 6), Transaction Code (bits 5:0).
    pub b0: u8,
    pub flags: u8,
    pub lun: u8,
    pub tag: u8,
    pub b4: u8,
    pub b5: u8,
    pub b6: u8,
    pub b7: u8,
    pub ehs_len: u8,
    pub dev_info: u8,
    pub dsl: u16,
    pub tsf: [u8; 20],
    pub ehs: Vec<u8>,
    pub data: Vec<u8>,
}

pub fn pad4(n: usize) -> usize {
    (n + 3) & !3
}

impl Upiu {
    pub fn code(&self) -> u8 {
        self.b0 & 0x3f
    }
    pub fn hd(&self) -> bool {
        self.b0 & 0x80 != 0
    }
    pub fn dd(&self) -> bool {
        self.b0 & 0x40 != 0
    }
    /// Sent by the target (bit 5 of the transaction code).
    pub fn from_target(&self) -> bool {
        self.b0 & 0x20 != 0
    }
    pub fn is_defined(&self) -> bool {
        tc::ALL.contains(&self.code())
    }
    pub fn new(code: u8, lun: u8, tag: u8) -> Upiu {
        Upiu { b0: code, lun, tag, ..Upiu::default() }
    }

    /// IID = byte 4 bits 7:4; EXT_IID = byte 7 bits 7:4 (host to device) or byte 5 bits 7:4 (device to host) (10.6.2 k).
    pub fn iid(&self) -> u8 {
        self.b4 >> 4
    }
    pub fn ext_iid(&self) -> u8 {
        if self.from_target() { self.b5 >> 4 } else { self.b7 >> 4 }
    }
    pub fn set_iid(&mut self, iid: u8, ext: u8) {
        self.b4 = (self.b4 & 0x0f) | (iid << 4);
        if self.from_target() {
            self.b5 = (self.b5 & 0x0f) | (ext << 4);
        } else {
            self.b7 = (self.b7 & 0x0f) | (ext << 4);
        }
    }
    pub fn cmd_set_type(&self) -> u8 {
        self.b4 & 0x0f
    }

    // ---- COMMAND (Table 10.13)
    pub fn command(tag: u8, lun: u8, read: bool, write: bool, edtl: u32, cdb: &[u8]) -> Upiu {
        let mut u = Upiu::new(tc::COMMAND, lun, tag);
        u.flags = (u8::from(read) << 6) | (u8::from(write) << 5);
        u.tsf[0..4].copy_from_slice(&edtl.to_be_bytes());
        u.tsf[4..4 + cdb.len().min(16)].copy_from_slice(&cdb[..cdb.len().min(16)]);
        u
    }
    pub fn flag_r(&self) -> bool {
        self.flags & 0x40 != 0
    }
    pub fn flag_w(&self) -> bool {
        self.flags & 0x20 != 0
    }
    pub fn attr(&self) -> u8 {
        self.flags & 3
    }
    pub fn edtl(&self) -> u32 {
        u32::from_be_bytes([self.tsf[0], self.tsf[1], self.tsf[2], self.tsf[3]])
    }
    pub fn cdb(&self) -> [u8; 16] {
        let mut c = [0; 16];
        c.copy_from_slice(&self.tsf[4..20]);
        c
    }

    // ---- RESPONSE (Table 10.15)
    pub fn response(cmd: &Upiu, status: u8, o: bool, u: bool, residual: u32, sense: Option<&[u8; 18]>) -> Upiu {
        let mut r = Upiu::new(tc::RESPONSE, cmd.lun, cmd.tag);
        r.b4 = cmd.b4;
        r.b5 = cmd.b7 & 0xf0;
        r.b4 = (cmd.b4 & 0xf0) | (cmd.b4 & 0x0f);
        r.b6 = RESP_SUCCESS;
        r.b7 = status;
        r.flags = (u8::from(o) << 6) | (u8::from(u) << 5);
        r.tsf[0..4].copy_from_slice(&residual.to_be_bytes());
        if let Some(s) = sense {
            r.dsl = 20;
            r.data = [&[0u8, 18][..], &s[..]].concat();
        }
        r
    }
    pub fn residual(&self) -> u32 {
        u32::from_be_bytes([self.tsf[0], self.tsf[1], self.tsf[2], self.tsf[3]])
    }
    pub fn flag_o(&self) -> bool {
        self.flags & 0x40 != 0
    }
    pub fn flag_u(&self) -> bool {
        self.flags & 0x20 != 0
    }
    pub fn flag_d(&self) -> bool {
        self.flags & 0x10 != 0
    }
    pub fn resp_code(&self) -> u8 {
        self.b6
    }
    pub fn status(&self) -> u8 {
        self.b7
    }
    /// Sense data of a RESPONSE UPIU: the Sense Data Length field and the bytes it announces.
    pub fn sense(&self) -> Option<(u16, &[u8])> {
        if self.data.len() < 2 {
            return None;
        }
        let l = u16::from_be_bytes([self.data[0], self.data[1]]);
        Some((l, &self.data[2..self.data.len().min(2 + l as usize)]))
    }

    // ---- DATA OUT / DATA IN / RTT (Tables 10.21, 10.23, 10.25)
    pub fn data_out(cmd_tag: u8, lun: u8, offset: u32, data: &[u8]) -> Upiu {
        let mut u = Upiu::new(tc::DATA_OUT, lun, cmd_tag);
        u.dsl = data.len() as u16;
        u.data = data.to_vec();
        u.tsf[0..4].copy_from_slice(&offset.to_be_bytes());
        u.tsf[4..8].copy_from_slice(&(data.len() as u32).to_be_bytes());
        u
    }
    pub fn data_in(cmd: &Upiu, offset: u32, data: &[u8]) -> Upiu {
        let mut u = Upiu::new(tc::DATA_IN, cmd.lun, cmd.tag);
        u.b4 = cmd.b4 & 0xf0;
        u.b5 = cmd.b7 & 0xf0;
        u.dsl = data.len() as u16;
        u.data = data.to_vec();
        u.tsf[0..4].copy_from_slice(&offset.to_be_bytes());
        u.tsf[4..8].copy_from_slice(&(data.len() as u32).to_be_bytes());
        u
    }
    pub fn rtt(cmd: &Upiu, offset: u32, count: u32) -> Upiu {
        let mut u = Upiu::new(tc::RTT, cmd.lun, cmd.tag);
        u.b4 = cmd.b4 & 0xf0;
        u.b5 = cmd.b7 & 0xf0;
        u.tsf[0..4].copy_from_slice(&offset.to_be_bytes());
        u.tsf[4..8].copy_from_slice(&count.to_be_bytes());
        u
    }
    pub fn buf_offset(&self) -> u32 {
        u32::from_be_bytes([self.tsf[0], self.tsf[1], self.tsf[2], self.tsf[3]])
    }
    pub fn xfer_count(&self) -> u32 {
        u32::from_be_bytes([self.tsf[4], self.tsf[5], self.tsf[6], self.tsf[7]])
    }
    pub fn flag_t(&self) -> bool {
        self.flags & 0x08 != 0
    }

    // ---- NOP (10.7.11, 10.7.12)
    pub fn nop_out(tag: u8) -> Upiu {
        Upiu::new(tc::NOP_OUT, 0, tag)
    }
    pub fn nop_in(req: &Upiu) -> Upiu {
        let mut u = Upiu::new(tc::NOP_IN, 0, req.tag);
        u.b6 = RESP_SUCCESS;
        u
    }

    // ---- TASK MANAGEMENT (Tables 10.27, 10.30)
    pub fn tm_req(tag: u8, lun: u8, func: u8, p1: u32, p2: u32, p3: u32) -> Upiu {
        let mut u = Upiu::new(tc::TM_REQ, lun, tag);
        u.b5 = func;
        u.tsf[0..4].copy_from_slice(&p1.to_be_bytes());
        u.tsf[4..8].copy_from_slice(&p2.to_be_bytes());
        u.tsf[8..12].copy_from_slice(&p3.to_be_bytes());
        u
    }
    pub fn tm_resp(req: &Upiu, service: u8) -> Upiu {
        let mut u = Upiu::new(tc::TM_RESP, req.lun, req.tag);
        u.b4 = req.b4 & 0xf0;
        u.b5 = req.b7 & 0xf0;
        u.b6 = RESP_SUCCESS;
        u.tsf[3] = service;
        u
    }
    /// Task Management Function: byte 5 (Table 10.3, 10.6.2 m; Table 10.27).
    pub fn tm_func(&self) -> u8 {
        self.b5
    }
    pub fn tm_p(&self, i: usize) -> u32 {
        u32::from_be_bytes([self.tsf[4 * i], self.tsf[4 * i + 1], self.tsf[4 * i + 2], self.tsf[4 * i + 3]])
    }
    pub fn tm_service(&self) -> u8 {
        self.tsf[3]
    }

    // ---- QUERY (Tables 10.33, 10.35, 10.48 and the per opcode tables)
    /// Query Request: byte 5 Query Function (Tables 10.3, 10.33), TSF byte 0 opcode, OSF[0..2] = IDN, INDEX, SELECTOR; `p16` = OSF[3..5] (LENGTH at bytes 18..19 for
    /// descriptors); `val` = bytes 16..23 for attributes (VALUE 64 bits at 16..23).
    pub fn query_req(tag: u8, func: u8, op: u8, idn: u8, index: u8, sel: u8) -> Upiu {
        let mut u = Upiu::new(tc::QUERY_REQ, 0, tag);
        u.b5 = func;
        u.tsf[0] = op;
        u.tsf[1] = idn;
        u.tsf[2] = index;
        u.tsf[3] = sel;
        u
    }
    pub fn query_resp(req: &Upiu, code: u8) -> Upiu {
        let mut u = Upiu::new(tc::QUERY_RESP, 0, req.tag);
        u.b5 = req.b5;
        u.b6 = code;
        u.tsf[0..4].copy_from_slice(&req.tsf[0..4]);
        u
    }
    /// Query Function: byte 5 of a QUERY REQUEST and of the QUERY RESPONSE that echoes it (Tables 10.33, 10.46).
    pub fn q_func(&self) -> u8 {
        self.b5
    }
    /// Query Response code: byte 6 of the QUERY RESPONSE (Table 10.46).
    pub fn q_resp(&self) -> u8 {
        self.b6
    }
    pub fn q_op(&self) -> u8 {
        self.tsf[0]
    }
    pub fn q_idn(&self) -> u8 {
        self.tsf[1]
    }
    pub fn q_index(&self) -> u8 {
        self.tsf[2]
    }
    pub fn q_sel(&self) -> u8 {
        self.tsf[3]
    }
    pub fn q_length(&self) -> u16 {
        u16::from_be_bytes([self.tsf[6], self.tsf[7]])
    }
    pub fn set_q_length(&mut self, l: u16) {
        self.tsf[6..8].copy_from_slice(&l.to_be_bytes());
    }
    pub fn q_value(&self) -> u64 {
        u64::from_be_bytes([self.tsf[4], self.tsf[5], self.tsf[6], self.tsf[7], self.tsf[8], self.tsf[9], self.tsf[10], self.tsf[11]])
    }
    pub fn set_q_value(&mut self, v: u64) {
        self.tsf[4..12].copy_from_slice(&v.to_be_bytes());
    }

    // ---- REJECT (Table 10.58)
    pub fn reject(bad: &Upiu, status: u8) -> Upiu {
        let mut u = Upiu::new(tc::REJECT, bad.lun, bad.tag);
        u.b4 = bad.b4 & 0xf0;
        u.b5 = if bad.from_target() { bad.b5 & 0xf0 } else { bad.b7 & 0xf0 };
        u.b6 = RESP_FAILURE;
        u.tsf[0] = status;
        u
    }

    pub fn to_bytes(&self) -> Vec<u8> {
        let mut v = vec![0u8; HDR];
        v[0] = self.b0;
        v[1] = self.flags;
        v[2] = self.lun;
        v[3] = self.tag;
        v[4] = self.b4;
        v[5] = self.b5;
        v[6] = self.b6;
        v[7] = self.b7;
        v[8] = self.ehs_len;
        v[9] = self.dev_info;
        v[10..12].copy_from_slice(&self.dsl.to_be_bytes());
        v[12..32].copy_from_slice(&self.tsf);
        v.extend_from_slice(&self.ehs);
        v.extend_from_slice(&self.data);
        while v.len() % 4 != 0 {
            v.push(0);
        }
        v
    }

    /// Parse the 32 byte header; everything after it is split by the announced lengths when they fit, otherwise `ehs` / `data` hold what is
    /// there and [`Upiu::len_ok`] is false.
    pub fn parse(b: &[u8]) -> Option<Upiu> {
        if b.len() < HDR {
            return None;
        }
        let mut u = Upiu {
            b0: b[0],
            flags: b[1],
            lun: b[2],
            tag: b[3],
            b4: b[4],
            b5: b[5],
            b6: b[6],
            b7: b[7],
            ehs_len: b[8],
            dev_info: b[9],
            dsl: u16::from_be_bytes([b[10], b[11]]),
            ..Upiu::default()
        };
        u.tsf.copy_from_slice(&b[12..32]);
        let ehs = (u.ehs_len as usize * 32).min(b.len() - HDR);
        u.ehs = b[HDR..HDR + ehs].to_vec();
        let rest = &b[HDR + ehs..];
        u.data = rest[..rest.len().min(u.dsl as usize)].to_vec();
        Some(u)
    }

    /// The UPIU size is a multiple of 4 and equals 32 + 32 x Total EHS Length + the data segment padded to 4 bytes (10.6.1, 10.6.2 o, p).
    pub fn len_ok(&self, total: usize) -> bool {
        total % 4 == 0 && total == HDR + self.ehs_len as usize * 32 + pad4(self.dsl as usize)
    }
}

/// Wire bytes to 32-bit words (little-endian words as the link carries them) and back.
pub fn to_words(b: &[u8]) -> Vec<u32> {
    b.chunks(4).map(|c| u32::from_le_bytes([c[0], c[1], c[2], c[3]])).collect()
}
pub fn from_words(w: &[u32]) -> Vec<u8> {
    w.iter().flat_map(|x| x.to_le_bytes()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codes_have_the_direction_bit() {
        for c in tc::ALL {
            let up = c & 0x20 != 0;
            assert_eq!(Upiu::new(c, 0, 0).from_target(), up);
        }
        assert_eq!(tc::QUERY_REQ, 0b01_0110);
        assert_eq!(tc::RTT, 0b11_0001);
        assert_eq!(tc::REJECT, 0b11_1111);
    }

    #[test]
    fn round_trip_with_padding() {
        let mut u = Upiu::query_req(7, qf::WRITE, qop::WRITE_DESC, 1, 2, 3);
        u.data = vec![1, 2, 3, 4, 5];
        u.dsl = 5;
        let b = u.to_bytes();
        assert_eq!(b.len(), 40);
        assert!(u.len_ok(b.len()));
        let p = Upiu::parse(&b).unwrap();
        assert_eq!(&p.data[..5], &[1, 2, 3, 4, 5]);
        assert_eq!(p.q_op(), qop::WRITE_DESC);
    }

    #[test]
    fn command_fields() {
        let u = Upiu::command(3, 1, true, false, 4096, &[0x28, 0, 0, 0, 0, 0, 0, 0, 1, 0]);
        assert!(u.flag_r() && !u.flag_w());
        assert_eq!(u.edtl(), 4096);
        assert_eq!(u.cdb()[0], 0x28);
        assert_eq!(u.to_bytes().len(), 32);
    }
}
