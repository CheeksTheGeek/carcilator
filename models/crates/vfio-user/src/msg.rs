// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! vfio-user wire encoding (QEMU `docs/interop/vfio-user.rst`): the 16-byte header (section "Message Format") and the
//! fixed payload structs of each command. All multi-byte fields are in host byte order (the spec: all data uses the
//! host system's endianness).

/// Header size in bytes (section "Message Format").
pub const HEADER_LEN: usize = 16;

pub const CMD_VERSION: u16 = 1;
pub const CMD_DMA_MAP: u16 = 2;
pub const CMD_DMA_UNMAP: u16 = 3;
pub const CMD_DEVICE_GET_INFO: u16 = 4;
pub const CMD_DEVICE_GET_REGION_INFO: u16 = 5;
pub const CMD_DEVICE_GET_REGION_IO_FDS: u16 = 6;
pub const CMD_DEVICE_GET_IRQ_INFO: u16 = 7;
pub const CMD_DEVICE_SET_IRQS: u16 = 8;
pub const CMD_REGION_READ: u16 = 9;
pub const CMD_REGION_WRITE: u16 = 10;
pub const CMD_DMA_READ: u16 = 11;
pub const CMD_DMA_WRITE: u16 = 12;
pub const CMD_DEVICE_RESET: u16 = 13;
pub const CMD_REGION_WRITE_MULTI: u16 = 15;
pub const CMD_DEVICE_FEATURE: u16 = 16;
pub const CMD_MIG_DATA_READ: u16 = 17;
pub const CMD_MIG_DATA_WRITE: u16 = 18;

/// Flags: type field (bits 0-3) value for a reply.
pub const FLAG_REPLY: u32 = 0x1;
/// Flags bit 4: no reply wanted.
pub const FLAG_NO_REPLY: u32 = 1 << 4;
/// Flags bit 5: reply reports an error (the error field is then meaningful).
pub const FLAG_ERROR: u32 = 1 << 5;

pub const DMA_FLAG_READ: u32 = 1;
pub const DMA_FLAG_WRITE: u32 = 2;
pub const DMA_FLAG_MMAP: u32 = 4;
pub const DMA_FLAG_FILE_IO: u32 = 8;

pub const REGION_FLAG_READ: u32 = 1;
pub const REGION_FLAG_WRITE: u32 = 2;
pub const REGION_FLAG_MMAP: u32 = 4;

pub const DEVICE_FLAG_RESET: u32 = 1;
pub const DEVICE_FLAG_PCI: u32 = 2;

pub const IRQ_INFO_EVENTFD: u32 = 1;
pub const IRQ_INFO_MASKABLE: u32 = 2;

pub const IRQ_SET_DATA_NONE: u32 = 1;
pub const IRQ_SET_DATA_BOOL: u32 = 2;
pub const IRQ_SET_DATA_EVENTFD: u32 = 4;
pub const IRQ_SET_ACTION_MASK: u32 = 8;
pub const IRQ_SET_ACTION_UNMASK: u32 = 16;
pub const IRQ_SET_ACTION_TRIGGER: u32 = 32;

/// Human-readable command name for logs.
pub fn command_name(c: u16) -> &'static str {
    match c {
        CMD_VERSION => "VERSION",
        CMD_DMA_MAP => "DMA_MAP",
        CMD_DMA_UNMAP => "DMA_UNMAP",
        CMD_DEVICE_GET_INFO => "DEVICE_GET_INFO",
        CMD_DEVICE_GET_REGION_INFO => "DEVICE_GET_REGION_INFO",
        CMD_DEVICE_GET_REGION_IO_FDS => "DEVICE_GET_REGION_IO_FDS",
        CMD_DEVICE_GET_IRQ_INFO => "DEVICE_GET_IRQ_INFO",
        CMD_DEVICE_SET_IRQS => "DEVICE_SET_IRQS",
        CMD_REGION_READ => "REGION_READ",
        CMD_REGION_WRITE => "REGION_WRITE",
        CMD_DMA_READ => "DMA_READ",
        CMD_DMA_WRITE => "DMA_WRITE",
        CMD_DEVICE_RESET => "DEVICE_RESET",
        CMD_REGION_WRITE_MULTI => "REGION_WRITE_MULTI",
        CMD_DEVICE_FEATURE => "DEVICE_FEATURE",
        CMD_MIG_DATA_READ => "MIG_DATA_READ",
        CMD_MIG_DATA_WRITE => "MIG_DATA_WRITE",
        _ => "UNKNOWN",
    }
}

/// The 16-byte message header: message id (u16), command (u16), message size incl. header (u32), flags (u32),
/// error (u32) (section "Message Format").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Header {
    pub id: u16,
    pub command: u16,
    pub size: u32,
    pub flags: u32,
    pub error: u32,
}

impl Header {
    pub fn encode(&self) -> [u8; HEADER_LEN] {
        let mut b = [0u8; HEADER_LEN];
        b[0..2].copy_from_slice(&self.id.to_ne_bytes());
        b[2..4].copy_from_slice(&self.command.to_ne_bytes());
        b[4..8].copy_from_slice(&self.size.to_ne_bytes());
        b[8..12].copy_from_slice(&self.flags.to_ne_bytes());
        b[12..16].copy_from_slice(&self.error.to_ne_bytes());
        b
    }
    pub fn decode(b: &[u8]) -> Option<Header> {
        if b.len() < HEADER_LEN {
            return None;
        }
        Some(Header {
            id: u16::from_ne_bytes([b[0], b[1]]),
            command: u16::from_ne_bytes([b[2], b[3]]),
            size: rd32(b, 4),
            flags: rd32(b, 8),
            error: rd32(b, 12),
        })
    }
    pub fn is_reply(&self) -> bool {
        self.flags & 0xf == FLAG_REPLY
    }
    pub fn is_error(&self) -> bool {
        self.flags & FLAG_ERROR != 0
    }
    pub fn no_reply(&self) -> bool {
        self.flags & FLAG_NO_REPLY != 0
    }
    /// A command header for a message with `payload` bytes after the header.
    pub fn command_hdr(id: u16, command: u16, payload: usize) -> Header {
        Header {
            id,
            command,
            size: (HEADER_LEN + payload) as u32,
            flags: 0,
            error: 0,
        }
    }
    /// The success-reply header to this request with `payload` bytes after the header.
    pub fn reply_to(&self, payload: usize) -> Header {
        Header {
            id: self.id,
            command: self.command,
            size: (HEADER_LEN + payload) as u32,
            flags: FLAG_REPLY,
            error: 0,
        }
    }
    /// The error-reply header to this request: header only, error flag and errno set.
    pub fn error_to(&self, errno: u32) -> Header {
        Header {
            id: self.id,
            command: self.command,
            size: HEADER_LEN as u32,
            flags: FLAG_REPLY | FLAG_ERROR,
            error: errno,
        }
    }
}

pub fn rd32(b: &[u8], off: usize) -> u32 {
    u32::from_ne_bytes(b[off..off + 4].try_into().unwrap())
}
pub fn rd64(b: &[u8], off: usize) -> u64 {
    u64::from_ne_bytes(b[off..off + 8].try_into().unwrap())
}
pub fn put32(v: &mut Vec<u8>, x: u32) {
    v.extend_from_slice(&x.to_ne_bytes());
}
pub fn put64(v: &mut Vec<u8>, x: u64) {
    v.extend_from_slice(&x.to_ne_bytes());
}

/// DMA_MAP request body, 32 bytes: argsz, flags, offset, address, size (section "VFIO_USER_DMA_MAP").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DmaMap {
    pub argsz: u32,
    pub flags: u32,
    pub offset: u64,
    pub address: u64,
    pub size: u64,
}
impl DmaMap {
    pub const LEN: usize = 32;
    pub fn decode(b: &[u8]) -> Option<Self> {
        (b.len() >= Self::LEN).then(|| DmaMap {
            argsz: rd32(b, 0),
            flags: rd32(b, 4),
            offset: rd64(b, 8),
            address: rd64(b, 16),
            size: rd64(b, 24),
        })
    }
    pub fn encode(&self) -> Vec<u8> {
        let mut v = Vec::with_capacity(Self::LEN);
        put32(&mut v, self.argsz);
        put32(&mut v, self.flags);
        put64(&mut v, self.offset);
        put64(&mut v, self.address);
        put64(&mut v, self.size);
        v
    }
}

/// DMA_UNMAP body, 24 bytes: argsz, flags, address, size (section "VFIO_USER_DMA_UNMAP").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DmaUnmap {
    pub argsz: u32,
    pub flags: u32,
    pub address: u64,
    pub size: u64,
}
impl DmaUnmap {
    pub const LEN: usize = 24;
    pub fn decode(b: &[u8]) -> Option<Self> {
        (b.len() >= Self::LEN).then(|| DmaUnmap {
            argsz: rd32(b, 0),
            flags: rd32(b, 4),
            address: rd64(b, 8),
            size: rd64(b, 16),
        })
    }
    pub fn encode(&self) -> Vec<u8> {
        let mut v = Vec::with_capacity(Self::LEN);
        put32(&mut v, self.argsz);
        put32(&mut v, self.flags);
        put64(&mut v, self.address);
        put64(&mut v, self.size);
        v
    }
}

/// REGION_READ/WRITE (and reply) fixed part, 16 bytes: offset, region, count (section "VFIO_USER_REGION_READ").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RegionAccess {
    pub offset: u64,
    pub region: u32,
    pub count: u32,
}
impl RegionAccess {
    pub const LEN: usize = 16;
    pub fn decode(b: &[u8]) -> Option<Self> {
        (b.len() >= Self::LEN).then(|| RegionAccess {
            offset: rd64(b, 0),
            region: rd32(b, 8),
            count: rd32(b, 12),
        })
    }
    pub fn encode(&self) -> Vec<u8> {
        let mut v = Vec::with_capacity(Self::LEN);
        put64(&mut v, self.offset);
        put32(&mut v, self.region);
        put32(&mut v, self.count);
        v
    }
}

/// DEVICE_SET_IRQS fixed part, 20 bytes: argsz, flags, index, start, count (section "VFIO_USER_DEVICE_SET_IRQS").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SetIrqs {
    pub argsz: u32,
    pub flags: u32,
    pub index: u32,
    pub start: u32,
    pub count: u32,
}
impl SetIrqs {
    pub const LEN: usize = 20;
    pub fn decode(b: &[u8]) -> Option<Self> {
        (b.len() >= Self::LEN).then(|| SetIrqs {
            argsz: rd32(b, 0),
            flags: rd32(b, 4),
            index: rd32(b, 8),
            start: rd32(b, 12),
            count: rd32(b, 16),
        })
    }
    pub fn encode(&self) -> Vec<u8> {
        let mut v = Vec::with_capacity(Self::LEN);
        for x in [self.argsz, self.flags, self.index, self.start, self.count] {
            put32(&mut v, x);
        }
        v
    }
}

/// Extracts a non-negative integer value for `"key"` from JSON text (enough for the VERSION capabilities object,
/// whose values we need are plain numbers). Returns the first occurrence.
pub fn json_number(json: &str, key: &str) -> Option<u64> {
    let pat = format!("\"{key}\"");
    let i = json.find(&pat)? + pat.len();
    let rest = json[i..].trim_start().strip_prefix(':')?.trim_start();
    let end = rest
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(rest.len());
    rest[..end].parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn header_roundtrip() {
        let h = Header {
            id: 0xbeef,
            command: CMD_REGION_READ,
            size: 32,
            flags: FLAG_REPLY | FLAG_ERROR,
            error: 22,
        };
        let b = h.encode();
        assert_eq!(b.len(), 16);
        assert_eq!(Header::decode(&b), Some(h));
        assert!(h.is_reply() && h.is_error() && !h.no_reply());
        assert_eq!(&b[0..2], &0xbeefu16.to_ne_bytes());
        assert_eq!(&b[4..8], &32u32.to_ne_bytes());
        assert!(Header::decode(&b[..15]).is_none());
    }

    #[test]
    fn reply_builders() {
        let req = Header::command_hdr(7, CMD_DEVICE_RESET, 0);
        assert_eq!(req.size, 16);
        let r = req.reply_to(8);
        assert_eq!(
            (r.id, r.command, r.size, r.flags, r.error),
            (7, 13, 24, 1, 0)
        );
        let e = req.error_to(38);
        assert_eq!((e.size, e.flags, e.error), (16, 0x21, 38));
    }

    #[test]
    fn payload_roundtrips() {
        let m = DmaMap {
            argsz: 32,
            flags: 7,
            offset: 0x1000,
            address: 0xfee0_0000,
            size: 0x2000,
        };
        assert_eq!(DmaMap::decode(&m.encode()), Some(m));
        assert_eq!(m.encode().len(), 32);
        let u = DmaUnmap {
            argsz: 24,
            flags: 0,
            address: 5,
            size: 6,
        };
        assert_eq!(DmaUnmap::decode(&u.encode()), Some(u));
        let a = RegionAccess {
            offset: 0x40,
            region: 7,
            count: 4,
        };
        assert_eq!(RegionAccess::decode(&a.encode()), Some(a));
        let s = SetIrqs {
            argsz: 20,
            flags: IRQ_SET_DATA_EVENTFD | IRQ_SET_ACTION_TRIGGER,
            index: 1,
            start: 0,
            count: 2,
        };
        assert_eq!(SetIrqs::decode(&s.encode()), Some(s));
        assert!(DmaMap::decode(&[0; 31]).is_none());
    }

    #[test]
    fn json_numbers() {
        let j =
            r#"{"capabilities":{"max_msg_fds": 32,"max_data_xfer_size":1048576,"pgsizes":4096}}"#;
        assert_eq!(json_number(j, "max_msg_fds"), Some(32));
        assert_eq!(json_number(j, "max_data_xfer_size"), Some(1048576));
        assert_eq!(json_number(j, "missing"), None);
    }
}
