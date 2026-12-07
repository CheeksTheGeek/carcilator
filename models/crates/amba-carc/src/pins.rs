// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Port plumbing shared by the foreign modules: resolve ports by name, read and drive AXI signals, X/Z flags.
//!
//! The SV shell (`tools/amba/gen_shell.py`) declares exactly the ports of the configured interface (AXI3 has `wid` and 4-bit
//! `awlen`; AXI4-Lite has no `awlen`/`awsize`/...; `awatop`/`*idunq` only with the AXI5 features). A port the interface does not have is
//! `None` here and reads as its default value (H A9.3: `AxLEN`=0, `AxSIZE`=full width, `AxBURST`=INCR, ...).

use amba::{BResp, Cfg, Proto, RBeat, Req, SubSig, WBeat, MgrSig, XChan, Xf, INCR};
use carcilator_rt::foreign::{Init, Io};

/// Which side of the interface a foreign module is.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Role {
    Manager,
    Subordinate,
    Monitor,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Src {
    M,
    S,
}

fn pick(init: &Init<'_>, role: Role, name: &str, src: Src) -> Option<usize> {
    let own = matches!((role, src), (Role::Manager, Src::M) | (Role::Subordinate, Src::S));
    if own { init.output_index(name) } else { init.input_index(name) }
}

macro_rules! pins {
    ($($f:ident = $name:literal $src:ident),* $(,)?) => {
        /// Port indices of the AXI signals (`None` = the interface does not have it).
        #[derive(Clone, Debug, Default)]
        pub struct Pins { $(pub $f: Option<usize>),* }
        impl Pins {
            pub fn resolve(init: &Init<'_>, role: Role) -> Pins {
                Pins { $($f: pick(init, role, $name, Src::$src)),* }
            }
        }
    };
}

pins! {
    awvalid = "awvalid" M, awready = "awready" S, awid = "awid" M, awaddr = "awaddr" M, awlen = "awlen" M, awsize = "awsize" M,
    awburst = "awburst" M, awlock = "awlock" M, awcache = "awcache" M, awprot = "awprot" M, awqos = "awqos" M, awregion = "awregion" M,
    awatop = "awatop" M, awidunq = "awidunq" M,
    wvalid = "wvalid" M, wready = "wready" S, wid = "wid" M, wdata = "wdata" M, wstrb = "wstrb" M, wlast = "wlast" M,
    bvalid = "bvalid" S, bready = "bready" M, bid = "bid" S, bresp = "bresp" S, bidunq = "bidunq" S,
    arvalid = "arvalid" M, arready = "arready" S, arid = "arid" M, araddr = "araddr" M, arlen = "arlen" M, arsize = "arsize" M,
    arburst = "arburst" M, arlock = "arlock" M, arcache = "arcache" M, arprot = "arprot" M, arqos = "arqos" M, arregion = "arregion" M,
    aridunq = "aridunq" M,
    rvalid = "rvalid" S, rready = "rready" M, rid = "rid" S, rdata = "rdata" S, rresp = "rresp" S, rlast = "rlast" S, ridunq = "ridunq" S,
}

/// An input as `u64` (X bits read as 0).
pub fn rd(io: &Io<'_>, p: Option<usize>) -> u64 {
    p.map_or(0, |i| io.input_u64(i))
}

pub fn rd_x(io: &Io<'_>, p: Option<usize>) -> bool {
    p.is_some_and(|i| io.input_has_x(i))
}

/// An input as `n` little-endian bytes (X bits read as 0) and whether any of those bytes has an unknown bit.
pub fn rd_bytes(io: &Io<'_>, p: Option<usize>, n: usize) -> (Vec<u8>, bool) {
    let mut out = vec![0u8; n];
    let Some(i) = p else { return (out, false) };
    let b = io.input(i);
    let (v, u) = (b.val_plane(), b.unk_plane());
    let mut x = false;
    for (k, o) in out.iter_mut().enumerate() {
        let (w, sh) = (k / 8, 8 * (k % 8));
        let val = v.get(w).copied().unwrap_or(0) >> sh;
        let unk = u.get(w).copied().unwrap_or(0) >> sh;
        *o = (val & !unk) as u8;
        x |= unk & 0xff != 0;
    }
    (out, x)
}

/// An input as `n` little-endian bytes: (value bytes with unknown bits as 0, per-bit unknown masks).
pub fn rd_bytes_x(io: &Io<'_>, p: Option<usize>, n: usize) -> (Vec<u8>, Vec<u8>) {
    let (mut out, mut xm) = (vec![0u8; n], vec![0u8; n]);
    let Some(i) = p else { return (out, xm) };
    let b = io.input(i);
    let (v, u) = (b.val_plane(), b.unk_plane());
    for k in 0..n {
        let (w, sh) = (k / 8, 8 * (k % 8));
        let unk = (u.get(w).copied().unwrap_or(0) >> sh) as u8;
        xm[k] = unk;
        out[k] = ((v.get(w).copied().unwrap_or(0) >> sh) as u8) & !unk;
    }
    (out, xm)
}

/// Drive bytes whose bits set in `xmask` are unknown (X).
pub fn wr_bytes_x(io: &mut Io<'_>, p: Option<usize>, bytes: &[u8], xmask: &[u8]) {
    if let Some(i) = p {
        let words = bytes.len().div_ceil(8);
        let (mut v, mut u) = (vec![0u64; words], vec![0u64; words]);
        for (k, &b) in bytes.iter().enumerate() {
            let x = xmask.get(k).copied().unwrap_or(0);
            v[k / 8] |= u64::from(b & !x) << (8 * (k % 8));
            u[k / 8] |= u64::from(x) << (8 * (k % 8));
        }
        io.set_output_planes(i, &v, &u);
    }
}

pub fn wr(io: &mut Io<'_>, p: Option<usize>, v: u64) {
    if let Some(i) = p {
        io.set_output(i, v);
    }
}

pub fn wr_bytes(io: &mut Io<'_>, p: Option<usize>, bytes: &[u8]) {
    if let Some(i) = p {
        let words = bytes.len().div_ceil(8);
        let mut v = vec![0u64; words];
        for (k, &b) in bytes.iter().enumerate() {
            v[k / 8] |= u64::from(b) << (8 * (k % 8));
        }
        io.set_output_planes(i, &v, &vec![0u64; words]);
    }
}

pub fn wr_u128(io: &mut Io<'_>, p: Option<usize>, v: u128) {
    if let Some(i) = p {
        io.set_output_planes(i, &[v as u64, (v >> 64) as u64], &[0, 0]);
    }
}

pub fn rd_u128(io: &Io<'_>, p: Option<usize>) -> u128 {
    let Some(i) = p else { return 0 };
    let b = io.input(i);
    let (v, u) = (b.val_plane(), b.unk_plane());
    let lo = v.first().copied().unwrap_or(0) & !u.first().copied().unwrap_or(0);
    let hi = v.get(1).copied().unwrap_or(0) & !u.get(1).copied().unwrap_or(0);
    u128::from(lo) | u128::from(hi) << 64
}

/// Everything about one AXI interface a foreign module needs.
pub struct Axi {
    pub pins: Pins,
    pub cfg: Cfg,
    pub role: Role,
}

impl Axi {
    pub fn new(init: &Init<'_>, role: Role, cfg: Cfg) -> Self {
        Axi { pins: Pins::resolve(init, role), cfg, role }
    }

    fn req(&self, io: &Io<'_>, aw: bool) -> Req {
        let p = &self.pins;
        let (id, addr, len, size, burst, lock, cache, prot, qos, region) = if aw {
            (p.awid, p.awaddr, p.awlen, p.awsize, p.awburst, p.awlock, p.awcache, p.awprot, p.awqos, p.awregion)
        } else {
            (p.arid, p.araddr, p.arlen, p.arsize, p.arburst, p.arlock, p.arcache, p.arprot, p.arqos, p.arregion)
        };
        let mut r = Req { id: rd(io, id) as u32, addr: rd(io, addr), len: rd(io, len) as u8, size: if size.is_some() { rd(io, size) as u8 } else { self.cfg.full_size() }, burst: if burst.is_some() { rd(io, burst) as u8 } else { INCR }, lock: rd(io, lock) as u8, cache: rd(io, cache) as u8, prot: rd(io, prot) as u8, qos: rd(io, qos) as u8, region: rd(io, region) as u8, ..Default::default() };
        if aw {
            r.atop = rd(io, p.awatop) as u8;
            r.idunq = rd(io, p.awidunq) & 1 != 0;
        } else {
            r.idunq = rd(io, p.aridunq) & 1 != 0;
        }
        r
    }

    /// The Manager-driven signals (inputs of a Subordinate or Monitor).
    pub fn read_mgr(&self, io: &Io<'_>) -> MgrSig {
        let p = &self.pins;
        let n = self.cfg.data_bytes;
        let (data, _) = rd_bytes(io, p.wdata, n);
        MgrSig {
            awvalid: rd(io, p.awvalid) & 1 != 0,
            aw: self.req(io, true),
            wvalid: rd(io, p.wvalid) & 1 != 0,
            w: WBeat { id: rd(io, p.wid) as u32, data, strb: if p.wstrb.is_some() { rd_u128(io, p.wstrb) } else { self.cfg.strb_mask() }, last: if p.wlast.is_some() { rd(io, p.wlast) & 1 != 0 } else { true }, user: 0 },
            bready: rd(io, p.bready) & 1 != 0,
            arvalid: rd(io, p.arvalid) & 1 != 0,
            ar: self.req(io, false),
            rready: rd(io, p.rready) & 1 != 0,
        }
    }

    /// The Subordinate-driven signals (inputs of a Manager or Monitor).
    pub fn read_sub(&self, io: &Io<'_>) -> SubSig {
        let p = &self.pins;
        let n = self.cfg.data_bytes;
        let (data, _) = rd_bytes(io, p.rdata, n);
        SubSig {
            awready: rd(io, p.awready) & 1 != 0,
            wready: rd(io, p.wready) & 1 != 0,
            bvalid: rd(io, p.bvalid) & 1 != 0,
            b: BResp { id: rd(io, p.bid) as u32, resp: rd(io, p.bresp) as u8, user: 0, idunq: rd(io, p.bidunq) & 1 != 0 },
            arready: rd(io, p.arready) & 1 != 0,
            rvalid: rd(io, p.rvalid) & 1 != 0,
            r: RBeat { id: rd(io, p.rid) as u32, data, resp: rd(io, p.rresp) as u8, last: if p.rlast.is_some() { rd(io, p.rlast) & 1 != 0 } else { true }, user: 0, idunq: rd(io, p.ridunq) & 1 != 0 },
        }
    }

    fn drive_req(&self, io: &mut Io<'_>, r: &Req, aw: bool) {
        let p = &self.pins;
        if aw {
            wr(io, p.awid, u64::from(r.id));
            wr(io, p.awaddr, r.addr);
            wr(io, p.awlen, u64::from(r.len));
            wr(io, p.awsize, u64::from(r.size));
            wr(io, p.awburst, u64::from(r.burst));
            wr(io, p.awlock, u64::from(r.lock));
            wr(io, p.awcache, u64::from(r.cache));
            wr(io, p.awprot, u64::from(r.prot));
            wr(io, p.awqos, u64::from(r.qos));
            wr(io, p.awregion, u64::from(r.region));
            wr(io, p.awatop, u64::from(r.atop));
            wr(io, p.awidunq, u64::from(r.idunq));
        } else {
            wr(io, p.arid, u64::from(r.id));
            wr(io, p.araddr, r.addr);
            wr(io, p.arlen, u64::from(r.len));
            wr(io, p.arsize, u64::from(r.size));
            wr(io, p.arburst, u64::from(r.burst));
            wr(io, p.arlock, u64::from(r.lock));
            wr(io, p.arcache, u64::from(r.cache));
            wr(io, p.arprot, u64::from(r.prot));
            wr(io, p.arqos, u64::from(r.qos));
            wr(io, p.arregion, u64::from(r.region));
            wr(io, p.aridunq, u64::from(r.idunq));
        }
    }

    /// Drive the Manager's outputs.
    pub fn drive_mgr(&self, io: &mut Io<'_>, m: &MgrSig) {
        let p = &self.pins;
        wr(io, p.awvalid, u64::from(m.awvalid));
        self.drive_req(io, &m.aw, true);
        wr(io, p.wvalid, u64::from(m.wvalid));
        wr(io, p.wid, u64::from(m.w.id));
        wr_bytes(io, p.wdata, &m.w.data);
        wr_u128(io, p.wstrb, m.w.strb);
        wr(io, p.wlast, u64::from(m.w.last));
        wr(io, p.bready, u64::from(m.bready));
        wr(io, p.arvalid, u64::from(m.arvalid));
        self.drive_req(io, &m.ar, false);
        wr(io, p.rready, u64::from(m.rready));
    }

    /// Drive the Subordinate's outputs.
    pub fn drive_sub(&self, io: &mut Io<'_>, s: &SubSig) {
        let p = &self.pins;
        wr(io, p.awready, u64::from(s.awready));
        wr(io, p.wready, u64::from(s.wready));
        wr(io, p.bvalid, u64::from(s.bvalid));
        wr(io, p.bid, u64::from(s.b.id));
        wr(io, p.bresp, u64::from(s.b.resp));
        wr(io, p.bidunq, u64::from(s.b.idunq));
        wr(io, p.arready, u64::from(s.arready));
        wr(io, p.rvalid, u64::from(s.rvalid));
        wr(io, p.rid, u64::from(s.r.id));
        wr_bytes(io, p.rdata, &s.r.data);
        wr(io, p.rresp, u64::from(s.r.resp));
        wr(io, p.rlast, u64::from(s.r.last));
        wr(io, p.ridunq, u64::from(s.r.idunq));
    }

    /// X/Z flags of the input signals (what a Monitor reports; a Manager/Subordinate does not call this).
    pub fn xflags(&self, io: &Io<'_>, m: &MgrSig) -> Xf {
        let p = &self.pins;
        let any = |ps: &[Option<usize>]| ps.iter().any(|&q| rd_x(io, q));
        let n = self.cfg.data_bytes;
        let rdata_x = rd_bytes(io, p.rdata, n).1;
        // only the active write lanes count (the other lanes are free); read data: any lane of the beat
        let wd = p.wdata.map(|i| io.input(i));
        let w_active_x = (0..n).any(|l| m.w.strb >> l & 1 != 0 && wd.is_some_and(|b| b.unk_plane().get(l / 8).copied().unwrap_or(0) >> (8 * (l % 8)) & 0xff != 0));
        Xf {
            aw: XChan { valid: rd_x(io, p.awvalid), ready: rd_x(io, p.awready), ctl: any(&[p.awid, p.awaddr, p.awlen, p.awsize, p.awburst, p.awlock, p.awcache, p.awprot, p.awatop]), data: false },
            w: XChan { valid: rd_x(io, p.wvalid), ready: rd_x(io, p.wready), ctl: any(&[p.wid, p.wstrb, p.wlast]), data: w_active_x },
            b: XChan { valid: rd_x(io, p.bvalid), ready: rd_x(io, p.bready), ctl: any(&[p.bid, p.bresp]), data: false },
            ar: XChan { valid: rd_x(io, p.arvalid), ready: rd_x(io, p.arready), ctl: any(&[p.arid, p.araddr, p.arlen, p.arsize, p.arburst, p.arlock, p.arcache, p.arprot]), data: false },
            r: XChan { valid: rd_x(io, p.rvalid), ready: rd_x(io, p.rready), ctl: any(&[p.rid, p.rresp, p.rlast]), data: rdata_x },
        }
    }
}

/// Integer parameter with a default.
pub fn param(init: &Init<'_>, name: &str, default: i64) -> i64 {
    init.param_int(name).unwrap_or(default)
}

/// The interface configuration from the module parameters (`PROTO` 0 AXI3, 1 AXI4, 2 AXI5, 3 AXI4-Lite, 4 AXI5-Lite).
pub fn axi_cfg(init: &Init<'_>) -> Cfg {
    let proto = match param(init, "PROTO", 1) {
        0 => Proto::Axi3,
        1 => Proto::Axi4,
        2 => Proto::Axi5,
        3 => Proto::Axi4Lite,
        4 => Proto::Axi5Lite,
        v => panic!("amba: {}: PROTO {v} is not 0..=4", init.instance),
    };
    let mut c = Cfg::new(proto, param(init, "DATA_BYTES", 8) as usize);
    c.id_bits = param(init, "ID_BITS", i64::from(c.id_bits)) as u32;
    c.addr_bits = param(init, "ADDR_BITS", 32) as u32;
    c.atomics = param(init, "ATOMICS", i64::from(c.atomics)) != 0;
    c.unique_id = param(init, "UNIQUE_ID", 0) != 0;
    c.read_interleave = param(init, "READ_INTERLEAVE", 1) != 0;
    c.write_interleave_depth = param(init, "WID_DEPTH", 1) as u32;
    c
}
