// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The xdma (DMA/Bridge Subsystem for PCI Express, PG195)-shaped shell as a Carcilator foreign module
//! (`docs/design/xdma-shell.md`): `(* carc_foreign = "xdma_carc::XdmaCore", carc_clock = "axi_aclk" *)`. Behind the ports:
//! `pcie4_carc::core::Core` (the endpoint engine in pass-through mode linked to a root-complex engine running the host
//! program) and [`dev::Xdma`], our DMA engine on its CQ/CC/RQ/RC interfaces.

pub mod bridge;
pub mod bridge_programs;
pub mod cfg;
pub mod dev;
pub mod engine;
pub mod io;
pub mod misc_programs;
pub mod mm;
pub mod oss_xdma_uart;
pub mod dsc_programs;
pub mod programs;
pub mod req;

use carcilator_rt::foreign::{Foreign, Init, Io};
use dev::Xdma;
use io::*;

/// Port indices of one AXI4 master as named by the IP (`m_axi_` / `m_axib_`).
struct MmPorts {
    // inputs
    awready: usize,
    wready: usize,
    bid: Option<usize>,
    bresp: usize,
    bvalid: usize,
    arready: usize,
    rid: Option<usize>,
    rdata: usize,
    rresp: usize,
    rlast: usize,
    rvalid: usize,
    // outputs
    awid: Option<usize>,
    awaddr: usize,
    awlen: usize,
    awsize: usize,
    awburst: usize,
    awprot: usize,
    awvalid: usize,
    awlock: Option<usize>,
    awcache: Option<usize>,
    wdata: usize,
    wstrb: usize,
    wlast: usize,
    wvalid: usize,
    bready: usize,
    arid: Option<usize>,
    araddr: usize,
    arlen: usize,
    arsize: usize,
    arburst: usize,
    arprot: usize,
    arvalid: usize,
    arlock: Option<usize>,
    arcache: Option<usize>,
    rready: usize,
}

struct LiteMPorts {
    awready: usize,
    wready: usize,
    bvalid: usize,
    bresp: usize,
    arready: usize,
    rdata: usize,
    rresp: usize,
    rvalid: usize,
    awaddr: usize,
    awprot: usize,
    awvalid: usize,
    wdata: usize,
    wstrb: usize,
    wvalid: usize,
    bready: usize,
    araddr: usize,
    arprot: usize,
    arvalid: usize,
    rready: usize,
}

struct LiteSPorts {
    awaddr: usize,
    awvalid: usize,
    wdata: usize,
    wstrb: usize,
    wvalid: usize,
    bready: usize,
    araddr: usize,
    arvalid: usize,
    rready: usize,
    awready: usize,
    wready: usize,
    bvalid: usize,
    bresp: usize,
    arready: usize,
    rdata: usize,
    rresp: usize,
    rvalid: usize,
}

struct StPorts {
    // h2c: outputs tdata/tlast/tvalid/tkeep, input tready
    h_tdata: usize,
    h_tlast: usize,
    h_tvalid: usize,
    h_tkeep: Option<usize>,
    h_tready: usize,
    // c2h: inputs tdata/tlast/tvalid/tkeep, output tready
    c_tdata: usize,
    c_tlast: usize,
    c_tvalid: usize,
    c_tkeep: Option<usize>,
    c_tready: usize,
    h_sts: Option<usize>,
    c_sts: Option<usize>,
}

/// The bridge's AXI4 slave port (`s_axib_*`, AXI Bridge mode).
struct AxiSPorts {
    // inputs
    awid: usize,
    awaddr: usize,
    awlen: usize,
    awsize: usize,
    awburst: usize,
    awvalid: usize,
    wdata: usize,
    wstrb: usize,
    wlast: usize,
    wvalid: usize,
    bready: usize,
    arid: usize,
    araddr: usize,
    arlen: usize,
    arsize: usize,
    arburst: usize,
    arvalid: usize,
    rready: usize,
    // outputs
    awready: usize,
    wready: usize,
    bid: usize,
    bresp: usize,
    bvalid: usize,
    arready: usize,
    rid: usize,
    rdata: usize,
    rresp: usize,
    rlast: usize,
    rvalid: usize,
}

/// The configuration management port group (`cfg_mgmt_*`).
struct MgmtPorts {
    addr: usize,
    be: usize,
    read: usize,
    write: usize,
    wdata: usize,
    rdata: usize,
    done: usize,
}

/// One descriptor-bypass port group (`h2c_dsc_byp_*_<n>` / `c2h_dsc_byp_*_<n>`, PG195 tables 35 / 36).
struct DscPorts {
    ready: usize,
    load: usize,
    src: usize,
    dst: usize,
    len: usize,
    ctl: usize,
}

/// The Gen3 core's interrupt interface (PG194 Tables 7, 8) and resets.
struct Gen3Ports {
    req: usize,
    grant: usize,
    vec: usize,
    msix_int: Option<usize>,
    msix_addr: Option<usize>,
    msix_data: Option<usize>,
    msix_sent: Option<usize>,
    msix_fail: Option<usize>,
    msix_mask: Option<usize>,
}

pub struct XdmaCore {
    dev: Xdma,
    sys_rst_n: usize,
    usr_irq_req: Option<usize>,
    usr_irq_ack: Option<usize>,
    lnk_up: Option<usize>,
    aresetn: usize,
    msi_enable: Option<usize>,
    msix_enable: Option<usize>,
    msi_vector_width: Option<usize>,
    mm: Option<MmPorts>,
    byp: Option<MmPorts>,
    lite_m: Option<LiteMPorts>,
    lite_s: Option<LiteSPorts>,
    h2c: Vec<Option<StPorts>>,
    c2h: Vec<Option<StPorts>>,
    h2c_dsc: Vec<Option<DscPorts>>,
    c2h_dsc: Vec<Option<DscPorts>>,
    axi_s: Option<AxiSPorts>,
    interrupt_out: Option<usize>,
    ltssm: Option<usize>,
    /// AXI Bridge for PCIe Gen3 (PG194): the slave prefix (`s_axi` / `s_axib`) and the Gen3-only interrupt ports.
    s_prefix: String,
    gen3: Option<Gen3Ports>,
    /// The PG194 port monitor (axipcie3::chk) of a Gen3 instance, and what the core drove at the previous edge.
    a3mon: Option<axipcie3::chk::Monitor>,
    a3_seen: usize,
    a3_edges: u64,
    last: UserOut,
    ctl_aresetn: Option<usize>,
    mgmt: Option<MgmtPorts>,
    beat: usize,
    instance: String,
    lnk: bool,
    stopped: bool,
}

// SAFETY: the same argument as `pcie4_carc::Pcie4Core`: everything reachable through `Rc`/`RefCell` (the two engines, their
// programs and mailboxes) is created by and owned by this one value, and a simulation stays on one thread.
unsafe impl Send for XdmaCore {}

fn find(init: &Init<'_>, out: bool, name: &str) -> Option<usize> {
    if out { init.output_index(name) } else { init.input_index(name) }
}

fn need(init: &Init<'_>, out: bool, name: &str) -> usize {
    find(init, out, name).unwrap_or_else(|| panic!("xdma: instance {} has no {} port `{name}`", init.instance, if out { "output" } else { "input" }))
}

fn mm_ports(init: &Init<'_>, p: &str) -> MmPorts {
    let i = |n: &str| need(init, false, &format!("{p}_{n}"));
    let o = |n: &str| need(init, true, &format!("{p}_{n}"));
    let oi = |n: &str| find(init, false, &format!("{p}_{n}"));
    let oo = |n: &str| find(init, true, &format!("{p}_{n}"));
    MmPorts {
        awready: i("awready"),
        wready: i("wready"),
        bid: oi("bid"),
        bresp: i("bresp"),
        bvalid: i("bvalid"),
        arready: i("arready"),
        rid: oi("rid"),
        rdata: i("rdata"),
        rresp: i("rresp"),
        rlast: i("rlast"),
        rvalid: i("rvalid"),
        awid: oo("awid"),
        awaddr: o("awaddr"),
        awlen: o("awlen"),
        awsize: o("awsize"),
        awburst: o("awburst"),
        awprot: o("awprot"),
        awvalid: o("awvalid"),
        awlock: oo("awlock"),
        awcache: oo("awcache"),
        wdata: o("wdata"),
        wstrb: o("wstrb"),
        wlast: o("wlast"),
        wvalid: o("wvalid"),
        bready: o("bready"),
        arid: oo("arid"),
        araddr: o("araddr"),
        arlen: o("arlen"),
        arsize: o("arsize"),
        arburst: o("arburst"),
        arprot: o("arprot"),
        arvalid: o("arvalid"),
        arlock: oo("arlock"),
        arcache: oo("arcache"),
        rready: o("rready"),
    }
}

fn bytes_of(io: &Io<'_>, i: usize, n: usize) -> Vec<u8> {
    let b = io.input(i);
    let v = b.val_plane();
    let u = b.unk_plane();
    (0..n)
        .map(|k| {
            let w = v.get(k / 8).copied().unwrap_or(0) & !u.get(k / 8).copied().unwrap_or(0);
            (w >> (8 * (k % 8))) as u8
        })
        .collect()
}

fn set_bytes(io: &mut Io<'_>, i: usize, data: &[u8], width_bytes: usize) {
    let mut words = vec![0u64; width_bytes.div_ceil(8).max(1)];
    for (k, b) in data.iter().take(width_bytes).enumerate() {
        words[k / 8] |= u64::from(*b) << (8 * (k % 8));
    }
    io.set_output_planes(i, &words, &[]);
}

fn mask_bits(keep: u64, bytes: usize) -> u64 {
    if bytes >= 64 { keep } else { keep & ((1u64 << bytes) - 1) }
}

impl XdmaCore {
    fn read_mm(io: &Io<'_>, p: &MmPorts, beat: usize) -> MmIn {
        MmIn {
            aw_ready: io.input_u64(p.awready) & 1 != 0,
            w_ready: io.input_u64(p.wready) & 1 != 0,
            b_valid: io.input_u64(p.bvalid) & 1 != 0,
            b_resp: io.input_u64(p.bresp) as u8 & 3,
            b_id: p.bid.map_or(0, |i| io.input_u64(i) as u8 & 0xf),
            ar_ready: io.input_u64(p.arready) & 1 != 0,
            r_valid: io.input_u64(p.rvalid) & 1 != 0,
            r_data: bytes_of(io, p.rdata, beat),
            r_resp: io.input_u64(p.rresp) as u8 & 3,
            r_last: io.input_u64(p.rlast) & 1 != 0,
            r_id: p.rid.map_or(0, |i| io.input_u64(i) as u8 & 0xf),
        }
    }

    fn drive_mm(io: &mut Io<'_>, p: &MmPorts, o: &MmOut, beat: usize) {
        match &o.aw {
            Some(a) => {
                io.set_output(p.awvalid, 1);
                if let Some(i) = p.awid { io.set_output(i, u64::from(a.id)); }
                io.set_output(p.awaddr, a.addr);
                io.set_output(p.awlen, u64::from(a.len));
                io.set_output(p.awsize, u64::from(a.size));
                io.set_output(p.awburst, u64::from(a.burst));
            }
            None => {
                io.set_output(p.awvalid, 0);
                if let Some(i) = p.awid { io.set_output(i, 0); }
                io.set_output(p.awaddr, 0);
                io.set_output(p.awlen, 0);
                io.set_output(p.awsize, 0);
                io.set_output(p.awburst, 0);
            }
        }
        io.set_output(p.awprot, 0);
        if let Some(i) = p.awlock { io.set_output(i, 0); }
        if let Some(i) = p.awcache { io.set_output(i, 0); }
        match &o.w {
            Some(w) => {
                set_bytes(io, p.wdata, &w.data, beat);
                io.set_output(p.wstrb, mask_bits(w.strb, beat));
                io.set_output(p.wlast, u64::from(w.last));
                io.set_output(p.wvalid, 1);
            }
            None => {
                set_bytes(io, p.wdata, &[], beat);
                io.set_output(p.wstrb, 0);
                io.set_output(p.wlast, 0);
                io.set_output(p.wvalid, 0);
            }
        }
        io.set_output(p.bready, u64::from(o.b_ready));
        match &o.ar {
            Some(a) => {
                io.set_output(p.arvalid, 1);
                if let Some(i) = p.arid { io.set_output(i, u64::from(a.id)); }
                io.set_output(p.araddr, a.addr);
                io.set_output(p.arlen, u64::from(a.len));
                io.set_output(p.arsize, u64::from(a.size));
                io.set_output(p.arburst, u64::from(a.burst));
            }
            None => {
                io.set_output(p.arvalid, 0);
                if let Some(i) = p.arid { io.set_output(i, 0); }
                io.set_output(p.araddr, 0);
                io.set_output(p.arlen, 0);
                io.set_output(p.arsize, 0);
                io.set_output(p.arburst, 0);
            }
        }
        io.set_output(p.arprot, 0);
        if let Some(i) = p.arlock { io.set_output(i, 0); }
        if let Some(i) = p.arcache { io.set_output(i, 0); }
        io.set_output(p.rready, u64::from(o.r_ready));
    }

    /// TL7 analogue: an X/Z on a valid / ready / strobe the DMA samples is a protocol error with the port named.
    fn x_check(&self, io: &Io<'_>, init_names: &[(usize, String)]) -> Option<String> {
        if !self.lnk {
            return None;
        }
        init_names.iter().find(|(i, _)| io.input_has_x(*i)).map(|(_, n)| n.clone())
    }
}

struct Wiring {
    ctl: Vec<(usize, String)>,
}

impl Foreign for XdmaCore {
    const CLOCKED: bool = true;

    fn new(init: &Init<'_>) -> Self {
        programs::register_all();
        // +A3_FAULT=<n>: inject fault n of crates/axipcie3/src/fault.rs (tools/axipcie3/run_all.sh fault runs); the generated shell reads the same plusarg for the clock fault
        if let Some(n) = init.plusarg("A3_FAULT=").and_then(|s| s.trim().parse::<usize>().ok()) {
            axipcie3::fault::set(axipcie3::fault::Fault::from_index(n));
        }
        let cfg = cfg::XdmaCfg::from_params(&|n| init.param_int(n)).unwrap_or_else(|e| panic!("xdma: {}: unsupported IP configuration: {e}", init.instance));
        let core = pcie4_carc::build_core(init, cfg.core.clone());
        let beat = cfg.beat_bytes();
        let gen3 = find(init, false, "s_axi_ctl_awvalid").is_some();
        let (mm, byp) = if gen3 {
            (None, find(init, false, "m_axi_awready").map(|_| mm_ports(init, "m_axi")))
        } else {
            (find(init, false, "m_axi_awready").map(|_| mm_ports(init, "m_axi")), find(init, false, "m_axib_awready").map(|_| mm_ports(init, "m_axib")))
        };
        let lp = if gen3 { "s_axi_ctl" } else { "s_axil" };
        let sp = if gen3 { "s_axi" } else { "s_axib" };
        let lite_m = find(init, false, "m_axil_awready").map(|_| {
            let i = |n: &str| need(init, false, &format!("m_axil_{n}"));
            let o = |n: &str| need(init, true, &format!("m_axil_{n}"));
            LiteMPorts {
                awready: i("awready"),
                wready: i("wready"),
                bvalid: i("bvalid"),
                bresp: i("bresp"),
                arready: i("arready"),
                rdata: i("rdata"),
                rresp: i("rresp"),
                rvalid: i("rvalid"),
                awaddr: o("awaddr"),
                awprot: o("awprot"),
                awvalid: o("awvalid"),
                wdata: o("wdata"),
                wstrb: o("wstrb"),
                wvalid: o("wvalid"),
                bready: o("bready"),
                araddr: o("araddr"),
                arprot: o("arprot"),
                arvalid: o("arvalid"),
                rready: o("rready"),
            }
        });
        let lite_s = find(init, false, &format!("{lp}_awvalid")).map(|_| {
            let i = |n: &str| need(init, false, &format!("{lp}_{n}"));
            let o = |n: &str| need(init, true, &format!("{lp}_{n}"));
            LiteSPorts {
                awaddr: i("awaddr"),
                awvalid: i("awvalid"),
                wdata: i("wdata"),
                wstrb: i("wstrb"),
                wvalid: i("wvalid"),
                bready: i("bready"),
                araddr: i("araddr"),
                arvalid: i("arvalid"),
                rready: i("rready"),
                awready: o("awready"),
                wready: o("wready"),
                bvalid: o("bvalid"),
                bresp: o("bresp"),
                arready: o("arready"),
                rdata: o("rdata"),
                rresp: o("rresp"),
                rvalid: o("rvalid"),
            }
        });
        let st = |idx: usize| -> StPorts {
            StPorts {
                h_tdata: need(init, true, &format!("m_axis_h2c_tdata_{idx}")),
                h_tlast: need(init, true, &format!("m_axis_h2c_tlast_{idx}")),
                h_tvalid: need(init, true, &format!("m_axis_h2c_tvalid_{idx}")),
                h_tkeep: find(init, true, &format!("m_axis_h2c_tkeep_{idx}")),
                h_tready: need(init, false, &format!("m_axis_h2c_tready_{idx}")),
                c_tdata: need(init, false, &format!("s_axis_c2h_tdata_{idx}")),
                c_tlast: need(init, false, &format!("s_axis_c2h_tlast_{idx}")),
                c_tvalid: need(init, false, &format!("s_axis_c2h_tvalid_{idx}")),
                c_tkeep: find(init, false, &format!("s_axis_c2h_tkeep_{idx}")),
                c_tready: need(init, true, &format!("s_axis_c2h_tready_{idx}")),
                h_sts: find(init, true, &format!("h2c_sts_{idx}")),
                c_sts: find(init, true, &format!("c2h_sts_{idx}")),
            }
        };
        let (h2c, c2h) = if cfg.st {
            ((0..cfg.h2c).map(|i| Some(st(i))).collect(), (0..cfg.c2h).map(|i| Some(st(i))).collect())
        } else {
            (Vec::new(), Vec::new())
        };
        let axi_s = find(init, false, &format!("{sp}_awvalid")).map(|_| {
            let i = |n: &str| need(init, false, &format!("{sp}_{n}"));
            let o = |n: &str| need(init, true, &format!("{sp}_{n}"));
            AxiSPorts {
                awid: i("awid"),
                awaddr: i("awaddr"),
                awlen: i("awlen"),
                awsize: i("awsize"),
                awburst: i("awburst"),
                awvalid: i("awvalid"),
                wdata: i("wdata"),
                wstrb: i("wstrb"),
                wlast: i("wlast"),
                wvalid: i("wvalid"),
                bready: i("bready"),
                arid: i("arid"),
                araddr: i("araddr"),
                arlen: i("arlen"),
                arsize: i("arsize"),
                arburst: i("arburst"),
                arvalid: i("arvalid"),
                rready: i("rready"),
                awready: o("awready"),
                wready: o("wready"),
                bid: o("bid"),
                bresp: o("bresp"),
                bvalid: o("bvalid"),
                arready: o("arready"),
                rid: o("rid"),
                rdata: o("rdata"),
                rresp: o("rresp"),
                rlast: o("rlast"),
                rvalid: o("rvalid"),
            }
        });
        if cfg.bridge.is_some() != axi_s.is_some() {
            panic!("xdma: {}: the AXI Bridge configuration and the {sp}_* ports disagree", init.instance);
        }
        if !cfg.st && mm.is_none() && cfg.bridge.is_none() {
            panic!("xdma: {}: memory-mapped configuration without m_axi_* ports", init.instance);
        }
        let dsc = |dir: &str, mask: u8, n: usize| -> Vec<Option<DscPorts>> {
            (0..n)
                .map(|i| {
                    (mask >> i & 1 != 0).then(|| DscPorts {
                        ready: need(init, true, &format!("{dir}_dsc_byp_ready_{i}")),
                        load: need(init, false, &format!("{dir}_dsc_byp_load_{i}")),
                        src: need(init, false, &format!("{dir}_dsc_byp_src_addr_{i}")),
                        dst: need(init, false, &format!("{dir}_dsc_byp_dst_addr_{i}")),
                        len: need(init, false, &format!("{dir}_dsc_byp_len_{i}")),
                        ctl: need(init, false, &format!("{dir}_dsc_byp_ctl_{i}")),
                    })
                })
                .collect()
        };
        let h2c_dsc = dsc("h2c", cfg.dsc_byp_h2c, cfg.h2c);
        let c2h_dsc = dsc("c2h", cfg.dsc_byp_c2h, cfg.c2h);
        let (cfg_bridge, cfg_khz) = (cfg.bridge.clone(), u64::from(init.param_int("USER_CLK_KHZ").unwrap_or(250_000) as u32).max(1));
        let dev = Xdma::new(cfg, core).unwrap_or_else(|e| panic!("xdma: {}: {e}", init.instance));
        XdmaCore {
            dev,
            sys_rst_n: need(init, false, "sys_rst_n"),
            usr_irq_req: find(init, false, "usr_irq_req"),
            usr_irq_ack: find(init, true, "usr_irq_ack"),
            lnk_up: find(init, true, "user_lnk_up"),
            aresetn: need(init, true, "axi_aresetn"),
            msi_enable: find(init, true, "msi_enable"),
            msix_enable: find(init, true, "msix_enable").or_else(|| find(init, true, "cfg_interrupt_msix_enable")),
            msi_vector_width: find(init, true, "msi_vector_width"),
            mm,
            byp,
            lite_m,
            lite_s,
            h2c,
            c2h,
            h2c_dsc,
            c2h_dsc,
            axi_s,
            interrupt_out: find(init, true, "interrupt_out"),
            ltssm: find(init, true, "cfg_ltssm_state"),
            s_prefix: sp.to_string(),
            a3mon: gen3.then(|| {
                let b = cfg_bridge.as_ref().expect("bridge cfg");
                axipcie3::chk::Monitor::new(axipcie3::chk::MonCfg {
                    data_bytes: beat,
                    period_ps: 1_000_000_000 / cfg_khz,
                    apertures: b.axibars.iter().map(|a| (a.base, a.high)).collect(),
                })
            }),
            a3_seen: 0,
            a3_edges: 0,
            last: UserOut::default(),
            gen3: gen3.then(|| Gen3Ports {
                req: need(init, false, "intx_msi_request"),
                grant: need(init, true, "intx_msi_grant"),
                vec: need(init, false, "msi_vector_num"),
                msix_int: find(init, false, "cfg_interrupt_msix_int"),
                msix_addr: find(init, false, "cfg_interrupt_msix_address"),
                msix_data: find(init, false, "cfg_interrupt_msix_data"),
                msix_sent: find(init, true, "cfg_interrupt_msix_sent"),
                msix_fail: find(init, true, "cfg_interrupt_msix_fail"),
                msix_mask: find(init, true, "cfg_interrupt_msix_mask"),
            }),
            ctl_aresetn: find(init, true, "axi_ctl_aresetn"),
            mgmt: find(init, false, "cfg_mgmt_read").map(|_| MgmtPorts {
                addr: need(init, false, "cfg_mgmt_addr"),
                be: need(init, false, "cfg_mgmt_byte_enable"),
                read: need(init, false, "cfg_mgmt_read"),
                write: need(init, false, "cfg_mgmt_write"),
                wdata: need(init, false, "cfg_mgmt_write_data"),
                rdata: need(init, true, "cfg_mgmt_read_data"),
                done: need(init, true, "cfg_mgmt_read_write_done"),
            }),
            beat,
            instance: init.instance.to_string(),
            lnk: false,
            stopped: false,
        }
    }

    fn reset(&mut self, io: &mut Io<'_>) {
        let mut o = UserOut { aresetn: false, ..Default::default() };
        o.h2c = vec![None; self.dev.cfg.h2c];
        o.c2h_ready = vec![false; self.dev.cfg.c2h];
        o.h2c_sts = vec![0; self.dev.cfg.h2c];
        o.c2h_sts = vec![0; self.dev.cfg.c2h];
        self.drive(io, &o);
    }

    fn eval(&mut self, io: &mut Io<'_>) {
        if self.stopped {
            return;
        }
        let beat = self.beat;
        let mut ctl: Vec<(usize, String)> = Vec::new();
        let mut add = |i: usize, n: &str| ctl.push((i, n.to_string()));
        add(self.sys_rst_n, "sys_rst_n");
        if let Some(p) = &self.mm {
            for (i, n) in [(p.awready, "awready"), (p.wready, "wready"), (p.bvalid, "bvalid"), (p.arready, "arready"), (p.rvalid, "rvalid")] {
                add(i, &format!("m_axi_{n}"));
            }
        }
        if let Some(p) = &self.lite_m {
            for (i, n) in [(p.awready, "awready"), (p.wready, "wready"), (p.bvalid, "bvalid"), (p.arready, "arready"), (p.rvalid, "rvalid")] {
                add(i, &format!("m_axil_{n}"));
            }
        }
        if let Some(i) = self.usr_irq_req {
            add(i, "usr_irq_req");
        }
        for (k, p) in self.h2c.iter().enumerate() {
            if let Some(p) = p {
                add(p.h_tready, &format!("m_axis_h2c_tready_{k}"));
            }
        }
        for (k, p) in self.c2h.iter().enumerate() {
            if let Some(p) = p {
                add(p.c_tvalid, &format!("s_axis_c2h_tvalid_{k}"));
            }
        }
        for (dir, v) in [("h2c", &self.h2c_dsc), ("c2h", &self.c2h_dsc)] {
            for (k, p) in v.iter().enumerate() {
                if let Some(p) = p {
                    add(p.load, &format!("{dir}_dsc_byp_load_{k}"));
                }
            }
        }
        if let Some(p) = &self.mgmt {
            add(p.read, "cfg_mgmt_read");
            add(p.write, "cfg_mgmt_write");
        }
        if let Some(p) = &self.axi_s {
            for (i, n) in [(p.awvalid, "awvalid"), (p.wvalid, "wvalid"), (p.arvalid, "arvalid"), (p.bready, "bready"), (p.rready, "rready")] {
                add(i, &format!("{}_{n}", self.s_prefix));
            }
        }
        if let Some(g) = &self.gen3 {
            add(g.req, "intx_msi_request");
            if let Some(i) = g.msix_int {
                add(i, "cfg_interrupt_msix_int");
            }
        }
        if let Some(p) = &self.byp {
            for (i, n) in [(p.awready, "awready"), (p.wready, "wready"), (p.bvalid, "bvalid"), (p.arready, "arready"), (p.rvalid, "rvalid")] {
                add(i, &format!("m_axi_{n}"));
            }
        }
        let w = Wiring { ctl };
        if let Some(n) = self.x_check(io, &w.ctl) {
            self.stopped = true;
            let msg = format!("xdma: {}: X/Z on {n} at axi_aclk cycle {} (time {}): a protocol error", self.instance, self.dev.cycle + 1, io.time());
            io.fatal(&msg);
            return;
        }
        let mut u = UserIn { sys_reset_n: io.input_u64(self.sys_rst_n) & 1 != 0, ..Default::default() };
        if let Some(p) = &self.mm {
            u.mm = Self::read_mm(io, p, beat);
        }
        if let Some(p) = &self.byp {
            u.bypass = Self::read_mm(io, p, beat);
        }
        if let Some(p) = &self.lite_m {
            u.lite_m = LiteMIn {
                aw_ready: io.input_u64(p.awready) & 1 != 0,
                w_ready: io.input_u64(p.wready) & 1 != 0,
                b_valid: io.input_u64(p.bvalid) & 1 != 0,
                b_resp: io.input_u64(p.bresp) as u8 & 3,
                ar_ready: io.input_u64(p.arready) & 1 != 0,
                r_valid: io.input_u64(p.rvalid) & 1 != 0,
                r_data: io.input_u64(p.rdata) as u32,
                r_resp: io.input_u64(p.rresp) as u8 & 3,
            };
        }
        if let Some(p) = &self.lite_s {
            u.lite_s = LiteSIn {
                aw_valid: io.input_u64(p.awvalid) & 1 != 0,
                aw_addr: io.input_u64(p.awaddr) as u32,
                w_valid: io.input_u64(p.wvalid) & 1 != 0,
                w_data: io.input_u64(p.wdata) as u32,
                w_strb: io.input_u64(p.wstrb) as u8 & 0xf,
                b_ready: io.input_u64(p.bready) & 1 != 0,
                ar_valid: io.input_u64(p.arvalid) & 1 != 0,
                ar_addr: io.input_u64(p.araddr) as u32,
                r_ready: io.input_u64(p.rready) & 1 != 0,
            };
        }
        if let Some(i) = self.usr_irq_req {
            u.usr_irq_req = io.input_u64(i) as u32;
        }
        u.h2c_ready = self.h2c.iter().map(|p| p.as_ref().is_some_and(|p| io.input_u64(p.h_tready) & 1 != 0)).collect();
        u.c2h = self
            .c2h
            .iter()
            .map(|p| {
                let p = p.as_ref()?;
                if io.input_u64(p.c_tvalid) & 1 == 0 {
                    return None;
                }
                let keep = p.c_tkeep.map_or(u64::MAX, |k| io.input_u64(k));
                Some(StBeat { data: bytes_of(io, p.c_tdata, beat), keep: mask_bits(keep, beat), last: io.input_u64(p.c_tlast) & 1 != 0 })
            })
            .collect();
        let rd_dsc = |v: &Vec<Option<DscPorts>>| -> Vec<Option<BypDesc>> {
            v.iter()
                .map(|p| {
                    let p = p.as_ref()?;
                    if io.input_u64(p.load) & 1 == 0 {
                        return None;
                    }
                    Some(BypDesc { src: io.input_u64(p.src), dst: io.input_u64(p.dst), len: io.input_u64(p.len) as u32, ctl: io.input_u64(p.ctl) as u16 })
                })
                .collect()
        };
        if let Some(p) = &self.axi_s {
            u.axi_s = AxiSIn {
                aw_valid: io.input_u64(p.awvalid) & 1 != 0,
                aw_id: io.input_u64(p.awid) as u8 & 0xf,
                aw_addr: io.input_u64(p.awaddr),
                aw_len: io.input_u64(p.awlen) as u8,
                aw_size: io.input_u64(p.awsize) as u8 & 7,
                aw_burst: io.input_u64(p.awburst) as u8 & 3,
                w_valid: io.input_u64(p.wvalid) & 1 != 0,
                w_data: bytes_of(io, p.wdata, beat),
                w_strb: mask_bits(io.input_u64(p.wstrb), beat),
                w_last: io.input_u64(p.wlast) & 1 != 0,
                b_ready: io.input_u64(p.bready) & 1 != 0,
                ar_valid: io.input_u64(p.arvalid) & 1 != 0,
                ar_id: io.input_u64(p.arid) as u8 & 0xf,
                ar_addr: io.input_u64(p.araddr),
                ar_len: io.input_u64(p.arlen) as u8,
                ar_size: io.input_u64(p.arsize) as u8 & 7,
                ar_burst: io.input_u64(p.arburst) as u8 & 3,
                r_ready: io.input_u64(p.rready) & 1 != 0,
            };
        }
        if let Some(p) = &self.mgmt {
            u.mgmt = MgmtIn {
                addr: io.input_u64(p.addr) as u32 & 0x7_ffff,
                read: io.input_u64(p.read) & 1 != 0,
                write: io.input_u64(p.write) & 1 != 0,
                wdata: io.input_u64(p.wdata) as u32,
                be: io.input_u64(p.be) as u8 & 0xf,
            };
        }
        if let Some(g) = &self.gen3 {
            u.intx_msi_req = io.input_u64(g.req) & 1 != 0;
            u.msi_vector = io.input_u64(g.vec) as u8 & 0x1f;
            u.msix_int = g.msix_int.is_some_and(|i| io.input_u64(i) & 1 != 0);
            u.msix_addr = g.msix_addr.map_or(0, |i| io.input_u64(i));
            u.msix_data = g.msix_data.map_or(0, |i| io.input_u64(i) as u32);
        }
        u.h2c_byp = rd_dsc(&self.h2c_dsc);
        u.c2h_byp = rd_dsc(&self.c2h_dsc);
        if self.a3mon.is_some() {
            let snap = self.a3_snap(io.time(), &u);
            if let Some(m) = self.a3mon.as_mut() {
                m.step(&snap);
                self.a3_edges += 1;
                while self.a3_seen < m.violations.len() {
                    let v = &m.violations[self.a3_seen];
                    io.print(&format!("A3: VIOLATION {} t={} ps: {}\n", v.rule.info().id, v.t_ps, v.msg));
                    self.a3_seen += 1;
                }
            }
        }
        let out = self.dev.tick(&u);
        self.last = out.clone();
        self.drive(io, &out);
        for l in &out.log {
            io.print(&format!("{l}\n"));
        }
        if let Some(f) = &out.fatal {
            self.stopped = true;
            io.fatal(&format!("{f} (instance {})", self.instance));
        } else if let Some(pass) = out.done {
            self.stopped = true;
            if let Some(m) = &self.a3mon {
                io.print(&format!("A3: {} ({} axi_aclk edges monitored, {} violations)\n", if m.violations.is_empty() { "PASS" } else { "FAIL" }, self.a3_edges, m.violations.len()));
            }
            if pass {
                io.finish();
            } else {
                io.fatal(&format!("xdma: {}: the host program failed", self.instance));
            }
        }
    }
}

impl XdmaCore {
    /// One PG194 monitor snapshot: what the user drove into this edge (`u`) and what the core drove at the previous one.
    fn a3_snap(&self, t_ps: u64, u: &UserIn) -> axipcie3::chk::Snap {
        use axipcie3::chk::{Ctl, MPort, SPort, Snap};
        let l = &self.last;
        let m = &l.bypass;
        let mp = MPort {
            aw_valid: m.aw.is_some(),
            aw_ready: u.bypass.aw_ready,
            aw_addr: m.aw.as_ref().map_or(0, |a| a.addr),
            aw_len: m.aw.as_ref().map_or(0, |a| a.len),
            aw_size: m.aw.as_ref().map_or(0, |a| a.size),
            aw_burst: m.aw.as_ref().map_or(0, |a| a.burst),
            w_valid: m.w.is_some(),
            w_ready: u.bypass.w_ready,
            w_strb: m.w.as_ref().map_or(0, |w| w.strb),
            w_last: m.w.as_ref().is_some_and(|w| w.last),
            ar_valid: m.ar.is_some(),
            ar_ready: u.bypass.ar_ready,
            ar_addr: m.ar.as_ref().map_or(0, |a| a.addr),
            ar_len: m.ar.as_ref().map_or(0, |a| a.len),
            ar_size: m.ar.as_ref().map_or(0, |a| a.size),
            ar_burst: m.ar.as_ref().map_or(0, |a| a.burst),
        };
        let (si, so) = (&u.axi_s, &l.axi_s);
        let sp = SPort {
            aw_valid: si.aw_valid,
            aw_ready: so.aw_ready,
            aw_addr: si.aw_addr,
            aw_len: si.aw_len,
            aw_burst: si.aw_burst,
            w_valid: si.w_valid,
            w_ready: so.w_ready,
            w_last: si.w_last,
            b_valid: so.b_valid,
            b_ready: si.b_ready,
            b_resp: so.b_resp,
            ar_valid: si.ar_valid,
            ar_ready: so.ar_ready,
            ar_addr: si.ar_addr,
            ar_len: si.ar_len,
            ar_burst: si.ar_burst,
            r_valid: so.r_valid,
            r_ready: si.r_ready,
            r_resp: so.r_resp,
            r_last: so.r_last,
        };
        let (ci, co) = (&u.lite_s, &l.lite_s);
        let ctl = Ctl {
            aw_valid: ci.aw_valid,
            aw_ready: co.aw_ready,
            aw_addr: ci.aw_addr,
            w_valid: ci.w_valid,
            w_ready: co.w_ready,
            w_data: ci.w_data,
            ar_valid: ci.ar_valid,
            ar_ready: co.ar_ready,
            ar_addr: ci.ar_addr,
            r_valid: co.r_valid,
            r_ready: ci.r_ready,
            r_data: co.r_data,
        };
        Snap {
            t_ps,
            sys_rst_n: u.sys_reset_n,
            axi_aresetn: l.aresetn,
            axi_ctl_aresetn: l.ctl_aresetn,
            m: mp,
            s: sp,
            ctl,
            interrupt_out: l.interrupt_out,
            intx_msi_request: u.intx_msi_req,
            intx_msi_grant: l.intx_msi_grant,
            msi_enable: l.msi_enable,
            msi_vector_num: u.msi_vector,
            msi_vector_width: l.msi_vector_width,
            msix_enable: l.msix_enable,
            msix_int: u.msix_int,
            msix_sent: l.msix_sent,
            msix_fail: l.msix_fail,
        }
    }

    fn drive(&mut self, io: &mut Io<'_>, o: &UserOut) {
        let beat = self.beat;
        self.lnk = o.lnk_up;
        if let Some(p) = self.lnk_up {
            io.set_output(p, u64::from(o.lnk_up));
        }
        io.set_output(self.aresetn, u64::from(o.aresetn));
        if let Some(p) = &self.mgmt {
            io.set_output(p.rdata, u64::from(o.mgmt_rdata));
            io.set_output(p.done, u64::from(o.mgmt_done));
        }
        if let Some(p) = self.ctl_aresetn {
            io.set_output(p, u64::from(if self.gen3.is_some() { o.ctl_aresetn } else { o.aresetn }));
        }
        if let Some(g) = &self.gen3 {
            io.set_output(g.grant, u64::from(o.intx_msi_grant));
            for (p, v) in [(g.msix_sent, o.msix_sent), (g.msix_fail, o.msix_fail), (g.msix_mask, o.msix_mask)] {
                if let Some(p) = p {
                    io.set_output(p, u64::from(v));
                }
            }
        }
        if let Some(p) = self.ltssm {
            // L0 is 6'h10 in the UltraScale+ block's LTSSM encoding ([I])
            io.set_output(p, if o.lnk_up { 0x10 } else { 0 });
        }
        if let Some(p) = self.interrupt_out {
            io.set_output(p, u64::from(o.interrupt_out));
        }
        if let Some(p) = &self.axi_s {
            let s = &o.axi_s;
            io.set_output(p.awready, u64::from(s.aw_ready));
            io.set_output(p.wready, u64::from(s.w_ready));
            io.set_output(p.bid, u64::from(s.b_id));
            io.set_output(p.bresp, u64::from(s.b_resp));
            io.set_output(p.bvalid, u64::from(s.b_valid));
            io.set_output(p.arready, u64::from(s.ar_ready));
            io.set_output(p.rid, u64::from(s.r_id));
            set_bytes(io, p.rdata, &s.r_data, beat);
            io.set_output(p.rresp, u64::from(s.r_resp));
            io.set_output(p.rlast, u64::from(s.r_last));
            io.set_output(p.rvalid, u64::from(s.r_valid));
        }
        if let Some(p) = self.usr_irq_ack {
            io.set_output(p, u64::from(o.usr_irq_ack));
        }
        if let Some(p) = self.msi_enable {
            io.set_output(p, u64::from(o.msi_enable));
        }
        if let Some(p) = self.msix_enable {
            io.set_output(p, u64::from(o.msix_enable));
        }
        if let Some(p) = self.msi_vector_width {
            io.set_output(p, u64::from(o.msi_vector_width));
        }
        if let Some(p) = &self.mm {
            Self::drive_mm(io, p, &o.mm, beat);
        }
        if let Some(p) = &self.byp {
            Self::drive_mm(io, p, &o.bypass, beat);
        }
        if let Some(p) = &self.lite_m {
            let l = &o.lite_m;
            io.set_output(p.awvalid, u64::from(l.aw.is_some()));
            io.set_output(p.awaddr, u64::from(l.aw.unwrap_or(0)));
            io.set_output(p.awprot, 0);
            io.set_output(p.wvalid, u64::from(l.w.is_some()));
            io.set_output(p.wdata, u64::from(l.w.map_or(0, |w| w.0)));
            io.set_output(p.wstrb, u64::from(l.w.map_or(0, |w| w.1)));
            io.set_output(p.bready, u64::from(l.b_ready));
            io.set_output(p.arvalid, u64::from(l.ar.is_some()));
            io.set_output(p.araddr, u64::from(l.ar.unwrap_or(0)));
            io.set_output(p.arprot, 0);
            io.set_output(p.rready, u64::from(l.r_ready));
        }
        if let Some(p) = &self.lite_s {
            let s = &o.lite_s;
            io.set_output(p.awready, u64::from(s.aw_ready));
            io.set_output(p.wready, u64::from(s.w_ready));
            io.set_output(p.bvalid, u64::from(s.b_valid));
            io.set_output(p.bresp, u64::from(s.b_resp));
            io.set_output(p.arready, u64::from(s.ar_ready));
            io.set_output(p.rvalid, u64::from(s.r_valid));
            io.set_output(p.rdata, u64::from(s.r_data));
            io.set_output(p.rresp, u64::from(s.r_resp));
        }
        for (k, p) in self.h2c.iter().enumerate() {
            let Some(p) = p else { continue };
            match o.h2c.get(k).and_then(|b| b.as_ref()) {
                Some(b) => {
                    set_bytes(io, p.h_tdata, &b.data, beat);
                    io.set_output(p.h_tlast, u64::from(b.last));
                    io.set_output(p.h_tvalid, 1);
                    if let Some(kp) = p.h_tkeep {
                        io.set_output(kp, mask_bits(b.keep, beat));
                    }
                }
                None => {
                    set_bytes(io, p.h_tdata, &[], beat);
                    io.set_output(p.h_tlast, 0);
                    io.set_output(p.h_tvalid, 0);
                    if let Some(kp) = p.h_tkeep {
                        io.set_output(kp, 0);
                    }
                }
            }
            if let Some(s) = p.h_sts {
                io.set_output(s, u64::from(o.h2c_sts.get(k).copied().unwrap_or(0)));
            }
        }
        for (dir, v, rdy) in [("h2c", &self.h2c_dsc, &o.h2c_byp_ready), ("c2h", &self.c2h_dsc, &o.c2h_byp_ready)] {
            let _ = dir;
            for (k, p) in v.iter().enumerate() {
                if let Some(p) = p {
                    io.set_output(p.ready, u64::from(rdy.get(k).copied().unwrap_or(false)));
                }
            }
        }
        for (k, p) in self.c2h.iter().enumerate() {
            let Some(p) = p else { continue };
            io.set_output(p.c_tready, u64::from(o.c2h_ready.get(k).copied().unwrap_or(false)));
            if let Some(s) = p.c_sts {
                io.set_output(s, u64::from(o.c2h_sts.get(k).copied().unwrap_or(0)));
            }
        }
    }
}
