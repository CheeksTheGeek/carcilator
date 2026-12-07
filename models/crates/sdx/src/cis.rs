// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The SDIO Card Information Structure (SDIO 3.00 Section 16): tuple builders for the card model and a bounded, checked validator of the
//! tuple chain that works on bytes the host read (a missing byte makes the walk `Incomplete`, never an index panic; a chain cannot loop
//! because every link moves forward, and at most [`MAX_TUPLES`] tuples are walked).

use crate::mutation::lim;

/// The CIS space of function 0 (SDIO 6.11): the common CIS and the function CIS areas lie inside it.
pub const CIS_LO: u32 = 0x1000;
pub const CIS_HI: u32 = 0x17FFF;
/// A chain longer than this many tuples is rejected (the CIS space cannot hold more tuples of useful size; defined here).
pub const MAX_TUPLES: usize = 64;

pub const TPL_NULL: u8 = 0x00;
pub const TPL_MANFID: u8 = 0x20;
pub const TPL_FUNCID: u8 = 0x21;
pub const TPL_FUNCE: u8 = 0x22;
pub const TPL_END: u8 = 0xFF;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Common,
    Func,
}

#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct Info {
    /// (code, address, link) of every tuple walked.
    pub tuples: Vec<(u8, u32, u8)>,
    pub enable_timeout: Option<u16>,
    pub max_blk: Option<u16>,
    pub fn0_blk: Option<u16>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Res {
    /// A byte the walk needs has not been read yet.
    Incomplete,
    Ok(Info),
    /// Structure error of the chain (SDX-S16).
    Chain(String),
    /// A mandatory tuple is missing or malformed (SDX-S17).
    Tuples(String),
}

/// Walk the chain that starts at `start` and validate it. `read` returns the byte at a function 0 address if it is known.
pub fn walk(read: &dyn Fn(u32) -> Option<u8>, start: u32, kind: Kind, sdio_rev: u8) -> Res {
    if !(CIS_LO..=CIS_HI).contains(&start) {
        return Res::Chain(format!("CIS pointer {start:#x} is outside 001000h - 017FFFh"));
    }
    macro_rules! rd {
        ($a:expr) => {
            match read($a) {
                Some(b) => b,
                None => return Res::Incomplete,
            }
        };
    }
    let mut info = Info::default();
    let mut addr = start;
    let mut ended = false;
    for _ in 0..lim("cis_tuples", MAX_TUPLES as u64) {
        if addr > lim("cis_hi", u64::from(CIS_HI)) as u32 {
            return Res::Chain(format!("tuple at {addr:#x} outside the CIS space"));
        }
        let code = rd!(addr);
        if code == TPL_END {
            info.tuples.push((code, addr, 0));
            ended = true;
            break;
        }
        if code == TPL_NULL {
            info.tuples.push((code, addr, 0));
            addr += 1;
            continue;
        }
        let link = rd!(addr + 1);
        info.tuples.push((code, addr, link));
        if link == 0xFF {
            ended = true;
            break;
        }
        let next = addr + 2 + u32::from(link);
        addr = next;
    }
    if !ended {
        return Res::Chain(format!("no CISTPL_END within {MAX_TUPLES} tuples"));
    }
    // mandatory tuples
    let find = |code: u8| info.tuples.iter().position(|t| t.0 == code);
    let le16 = |a: u32| -> Option<u16> { Some(u16::from(read(a)?) | u16::from(read(a + 1)?) << 8) };
    match kind {
        Kind::Common => {
            if find(TPL_MANFID).is_none() {
                return Res::Tuples("common CIS without CISTPL_MANFID".into());
            }
            let Some(i) = find(TPL_FUNCID) else { return Res::Tuples("common CIS without CISTPL_FUNCID".into()) };
            let (_, a, l) = info.tuples[i];
            if l != 2 || rd!(a + 2) != 0x0C {
                return Res::Tuples("common CISTPL_FUNCID is not link 02h / function code 0Ch".into());
            }
            let Some(j) = find(TPL_FUNCE) else { return Res::Tuples("common CIS without CISTPL_FUNCE".into()) };
            let (_, a, l) = info.tuples[j];
            if rd!(a + 2) != 0 || l < 4 {
                return Res::Tuples("common CISTPL_FUNCE is not type 00h with link >= 4".into());
            }
            let Some(b) = le16(a + 3) else { return Res::Incomplete };
            info.fn0_blk = Some(b);
            if b == 0 {
                return Res::Tuples("TPLFE_FN0_BLK_SIZE is zero".into());
            }
        }
        Kind::Func => {
            let Some(i) = find(TPL_FUNCID) else { return Res::Tuples("function CIS without CISTPL_FUNCID".into()) };
            let (_, a, l) = info.tuples[i];
            if l != 2 || rd!(a + 2) != 0x0C {
                return Res::Tuples("function CISTPL_FUNCID is not link 02h / function code 0Ch".into());
            }
            let Some(&(c, a, l)) = info.tuples.get(i + 1) else { return Res::Tuples("no CISTPL_FUNCE after CISTPL_FUNCID".into()) };
            if c != TPL_FUNCE || rd!(a + 2) != 1 {
                return Res::Tuples("CISTPL_FUNCID is not immediately followed by CISTPL_FUNCE type 01h".into());
            }
            let min = if sdio_rev >= 1 { 0x2A } else { 0x1C };
            if l < min {
                return Res::Tuples(format!("CISTPL_FUNCE type 01h link {l:#x} is shorter than {min:#x}"));
            }
            let Some(m) = le16(a + 0x0E) else { return Res::Incomplete };
            info.max_blk = Some(m);
            if m == 0 {
                return Res::Tuples("TPLFE_MAX_BLK_SIZE is zero".into());
            }
            if sdio_rev >= 1 {
                let Some(t) = le16(a + 0x1E) else { return Res::Incomplete };
                info.enable_timeout = Some(t);
            }
        }
    }
    Res::Ok(info)
}

/// The common CIS of the card model: CISTPL_MANFID, CISTPL_FUNCID, CISTPL_FUNCE (function 0), CISTPL_END.
pub fn common_cis() -> Vec<u8> {
    let mut v = vec![TPL_MANFID, 4, 0x96, 0x02, 0x47, 0x53];
    v.extend_from_slice(&[TPL_FUNCID, 2, 0x0C, 0x00]);
    v.extend_from_slice(&[TPL_FUNCE, 4, 0x00, 0x00, 0x02, 0x32]);
    v.push(TPL_END);
    v
}

/// The CIS of function `f`: CISTPL_FUNCID, CISTPL_FUNCE type 01h (42 bytes), CISTPL_END. `timeout` = TPLFE_ENABLE_TIMEOUT_VAL (10 ms steps).
pub fn func_cis(f: u8, max_blk: u16, timeout: u16) -> Vec<u8> {
    let mut v = vec![TPL_FUNCID, 2, 0x0C, 0x00, TPL_FUNCE, 0x2A, 0x01, 0x00, 0x00];
    v.extend_from_slice(&(0x1000_0000u32 + u32::from(f)).to_le_bytes()); // PSN
    v.extend_from_slice(&[0, 0, 0, 0, 0]); // CSA size, CSA property
    v.extend_from_slice(&max_blk.to_le_bytes());
    v.extend_from_slice(&0x00ff_8000u32.to_le_bytes()); // OCR
    v.extend_from_slice(&[0, 10, 20, 0, 0, 0]); // operating and standby power
    v.extend_from_slice(&[0, 0, 0, 0]); // min / opt bandwidth
    v.extend_from_slice(&timeout.to_le_bytes());
    v.extend_from_slice(&[10, 0, 20, 0, 0, 0, 0, 0, 0, 0, 0, 0]); // standard / high / low power
    v.push(TPL_END);
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rd(base: u32, bytes: Vec<u8>) -> impl Fn(u32) -> Option<u8> {
        move |a| a.checked_sub(base).and_then(|i| bytes.get(i as usize).copied())
    }

    #[test]
    fn builders_validate() {
        assert!(matches!(walk(&rd(0x1000, common_cis()), 0x1000, Kind::Common, 4), Res::Ok(i) if i.fn0_blk == Some(512)));
        let r = walk(&rd(0x1100, func_cis(1, 512, 100)), 0x1100, Kind::Func, 4);
        assert!(matches!(&r, Res::Ok(i) if i.enable_timeout == Some(100) && i.max_blk == Some(512)), "{r:?}");
        assert_eq!(func_cis(1, 512, 1).len(), 4 + 2 + 42 + 1);
    }

    #[test]
    fn incomplete_chain_is_not_an_error() {
        let mut c = common_cis();
        c.truncate(7);
        assert_eq!(walk(&rd(0x1000, c), 0x1000, Kind::Common, 4), Res::Incomplete);
    }

    #[test]
    fn chain_limits_are_exact() {
        // 63 NULL tuples + END = 64 tuples: ends; 64 NULL tuples + END = 65: rejected
        for (nulls, ok) in [(63usize, true), (64, false)] {
            let mut z = vec![TPL_NULL; nulls];
            z.push(TPL_END);
            let r = walk(&rd(0x1000, z), 0x1000, Kind::Common, 4);
            assert_eq!(!matches!(r, Res::Chain(_)), ok, "{nulls} NULL tuples: {r:?}");
        }
        // a chain whose END is the very last byte of the CIS space is inside, a link that points one byte beyond leaves it
        for (link, ok) in [(0xFDu8, true), (0xFE, false)] {
            let base = 0x17F00u32;
            let mut v = vec![0x80, link];
            v.resize(2 + link as usize, 0);
            v.push(TPL_END);
            let r = walk(&rd(base, v), base, Kind::Common, 4);
            assert_eq!(!matches!(&r, Res::Chain(m) if m.contains("outside")), ok, "link {link:#x}: {r:?}");
        }
    }

    #[test]
    fn broken_chains() {
        // a link that leaves the CIS space
        let mut c = common_cis();
        c[1] = 0xFE;
        let base = CIS_HI - 20;
        assert!(matches!(walk(&rd(base, c), base, Kind::Common, 4), Res::Chain(_)));
        // no terminator: a chain of NULL tuples
        let z = vec![TPL_NULL; 100];
        assert!(matches!(walk(&rd(0x1000, z), 0x1000, Kind::Common, 4), Res::Chain(_)));
        // pointer outside
        assert!(matches!(walk(&rd(0, vec![0xFF]), 0x10, Kind::Common, 4), Res::Chain(_)));
        // missing FUNCID in a function CIS
        let mut f = func_cis(1, 512, 1);
        f[0] = 0x80;
        assert!(matches!(walk(&rd(0x1100, f), 0x1100, Kind::Func, 4), Res::Tuples(_)));
    }
}
