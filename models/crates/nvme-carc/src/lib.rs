// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The nvme models as Carcilator foreign modules.
//!
//! * [`NvmeUser`] (`carc_foreign = "nvme_carc::NvmeUser"`, `carc_clock = "clk"`): the behavioural NVMe controller of `nvme::model`
//!   behind two simple buses (`tools/nvme/gen_tb.py` wires them to the xdma AXI Bridge shell through `rtl/nvme_ref/axi_adapt.sv`):
//!   a register bus (`rb_*`, BAR 0) and a 16-byte DMA bus (`dm_*`, the controller's bus-master reads and writes of host memory), plus
//!   the interrupt request `irq` / `irq_ack` (MSI vector 0: the bridge has one user interrupt, so the model runs in MSI mode with
//!   one vector). Parameters: `DSTRD`, `MQES`, `MAX_IOQ`, `MDTS`, `CQR` (defined here: the model's CAP / Identify values).
//!   Plusarg `+NVME_MFAULT=<name>` injects a controller defect (`nvme::model::ModelFault`).
//! * [`Shell`] (`carc_foreign = "nvme_carc::Shell"`): the xdma shell with the NVMe driver registered as host program `nvme_drv`.
//!   Plusargs: `+NVME_FAULT=<name>` (a `DrvFault`), `+NVME_SEED=n`, `+NVME_IRQ` (wait for the MSI instead of polling),
//!   `+NVME_SCEN=min` (the Admin queue and one I/O queue pair only: the SV reference controller subset).
//!
//! Output lines (per instance name `<i>`): `NVME VIOLATION [<i>] <rule id> <Name> t=<ps> ps: <message>`, `NVME RULES [<i>] <sorted ids>`
//! and `NVME E2E PASS [<i>] <counters>` or `NVME E2E FAIL [<i>]: <reason>`.

use carcilator_rt::foreign::{Foreign, Init, Io};
use nvme::mem::{Dma, yield_now};
use nvme::model::{Ctrl, IntrMode, ModelFault, NvmeCfg};
use nvme::regs::CMB_OFST;
use std::cell::RefCell;
use std::collections::VecDeque;
use std::future::Future;
use std::pin::Pin;
use std::rc::Rc;
use std::task::{Context, Poll, Waker};
use xdma_carc::XdmaCore;

pub mod programs;

struct DmaShared {
    req: Option<DmaReq>,
    resp: Option<[u8; 16]>,
}

#[derive(Clone, Copy)]
struct DmaReq {
    we: bool,
    addr: u64,
    data: [u8; 16],
    be: u16,
}

struct CarcDma(Rc<RefCell<DmaShared>>);

impl CarcDma {
    async fn beat(&self, req: DmaReq) -> [u8; 16] {
        {
            let mut s = self.0.borrow_mut();
            s.req = Some(req);
            s.resp = None;
        }
        loop {
            yield_now().await;
            if let Some(r) = self.0.borrow_mut().resp.take() {
                return r;
            }
        }
    }
}

impl Dma for CarcDma {
    async fn read(&mut self, addr: u64, buf: &mut [u8]) {
        let mut off = 0usize;
        while off < buf.len() {
            let a = addr + off as u64;
            let base = a & !15;
            let lo = (a - base) as usize;
            let n = (16 - lo).min(buf.len() - off);
            let d = self.beat(DmaReq { we: false, addr: base, data: [0; 16], be: 0xffff }).await;
            buf[off..off + n].copy_from_slice(&d[lo..lo + n]);
            off += n;
        }
    }
    async fn write(&mut self, addr: u64, data: &[u8]) {
        let mut off = 0usize;
        while off < data.len() {
            let a = addr + off as u64;
            let base = a & !15;
            let lo = (a - base) as usize;
            let n = (16 - lo).min(data.len() - off);
            let mut d = [0u8; 16];
            d[lo..lo + n].copy_from_slice(&data[off..off + n]);
            let be = (((1u32 << n) - 1) << lo) as u16;
            self.beat(DmaReq { we: true, addr: base, data: d, be }).await;
            off += n;
        }
    }
}

struct UserPorts {
    rstn: usize,
    rb_req: usize,
    rb_we: usize,
    rb_addr: usize,
    rb_wdata: usize,
    rb_be: usize,
    rb_ack: usize,
    rb_rdata: usize,
    dm_req: usize,
    dm_we: usize,
    dm_addr: usize,
    dm_wdata: usize,
    dm_be: usize,
    dm_ack: usize,
    dm_rdata: usize,
    irq: usize,
    irq_ack: usize,
}

/// The behavioural NVMe controller as a clocked foreign module.
pub struct NvmeUser {
    p: UserPorts,
    ctrl: Rc<RefCell<Ctrl>>,
    dma: Rc<RefCell<DmaShared>>,
    fut: Pin<Box<dyn Future<Output = ()>>>,
    ack_last: bool,
    dm_active: bool,
    dm_gap: u32,
    irq_active: bool,
    irq_gap: u32,
    /// MSI-X mode (parameter `MSIX`): the controller keeps its own table and sends each message as a posted write on the DMA bus.
    msix: bool,
    msgs: VecDeque<(u64, u32)>,
    dm_is_msg: bool,
    msg_cur: Option<DmaReq>,
    /// Size of the CMB window in BAR 0 (0: none) and the 16-byte capture of a CMB read (see `eval`).
    cmb_bytes: u64,
    cap: Option<(u64, [u32; 4])>, // (offset of the last dword served, the 16-byte word),
}

// SAFETY: a simulation instance is created and evaluated by one thread at a time (the generated model owns it; evaluation is
// sequential); the `Rc`s are shared only between this struct and the engine future it owns, never with another thread.
unsafe impl Send for NvmeUser {}

fn limbs(b: &carcilator_rt::native::bitvec::BitVec) -> [u64; 2] {
    let v = b.val_plane();
    let u = b.unk_plane();
    [v.first().copied().unwrap_or(0) & !u.first().copied().unwrap_or(0), v.get(1).copied().unwrap_or(0) & !u.get(1).copied().unwrap_or(0)]
}

impl Foreign for NvmeUser {
    const CLOCKED: bool = true;

    fn new(init: &Init<'_>) -> Self {
        let i = |n: &str| init.input_index(n).unwrap_or_else(|| panic!("nvme-carc: instance {} has no input port `{n}`", init.instance));
        let o = |n: &str| init.output_index(n).unwrap_or_else(|| panic!("nvme-carc: instance {} has no output port `{n}`", init.instance));
        let p = UserPorts {
            rstn: i("rstn"),
            rb_req: i("rb_req"),
            rb_we: i("rb_we"),
            rb_addr: i("rb_addr"),
            rb_wdata: i("rb_wdata"),
            rb_be: i("rb_be"),
            rb_ack: o("rb_ack"),
            rb_rdata: o("rb_rdata"),
            dm_req: o("dm_req"),
            dm_we: o("dm_we"),
            dm_addr: o("dm_addr"),
            dm_wdata: o("dm_wdata"),
            dm_be: o("dm_be"),
            dm_ack: i("dm_ack"),
            dm_rdata: i("dm_rdata"),
            irq: o("irq"),
            irq_ack: i("irq_ack"),
        };
        let d = NvmeCfg::default();
        let msix = init.param_int("MSIX").unwrap_or(0) != 0;
        let cfg = NvmeCfg {
            dstrd: init.param_int("DSTRD").unwrap_or(d.dstrd as i64) as u8,
            mqes: init.param_int("MQES").unwrap_or(d.mqes as i64) as u16,
            max_ioq: init.param_int("MAX_IOQ").unwrap_or(d.max_ioq as i64) as u16,
            mdts: init.param_int("MDTS").unwrap_or(d.mdts as i64) as u8,
            cqr: init.param_int("CQR").unwrap_or(1) != 0,
            intr: if msix { IntrMode::Msix } else { IntrMode::Msi },
            nvec: if msix { init.param_int("NVEC").unwrap_or(4) as u16 } else { 1 },
            msix_table: msix,
            cmb_kib: init.param_int("CMB_KIB").unwrap_or(0) as u32,
            cmb_flags: init.param_int("CMB_FLAGS").unwrap_or(31) as u32,
            pmr_kib: init.param_int("PMR_KIB").unwrap_or(0) as u32,
            pmr_to: init.param_int("PMR_TO").unwrap_or(d.pmr_to as i64) as u8,
            pmr_tu: init.param_int("PMR_TU").unwrap_or(d.pmr_tu as i64) as u8,
            pmr_ready_clks: init.param_int("PMR_READY_CLKS").unwrap_or(d.pmr_ready_clks as i64) as u64,
            pmr_ebs_base: init.param_int("PMR_EBS_BASE").unwrap_or(d.pmr_ebs_base as i64) as u32,
            pmr_ebs_unit: init.param_int("PMR_EBS_UNIT").unwrap_or(d.pmr_ebs_unit as i64) as u8,
            ..d
        };
        let cmb_bytes = u64::from(cfg.cmb_kib) * 1024;
        let mut ctrl = Ctrl::new(cfg);
        if let Some(name) = init.plusarg("NVME_MFAULT=") {
            ctrl.fault = ModelFault::parse(name).unwrap_or_else(|| panic!("nvme-carc: unknown +NVME_MFAULT={name}"));
        }
        let ctrl = Rc::new(RefCell::new(ctrl));
        let dma = Rc::new(RefCell::new(DmaShared { req: None, resp: None }));
        let (c2, d2) = (ctrl.clone(), dma.clone());
        let fut = Box::pin(async move {
            let mut dm = CarcDma(d2);
            Ctrl::run(&c2, &mut dm).await;
        });
        NvmeUser { p, ctrl, dma, fut, ack_last: false, dm_active: false, dm_gap: 0, irq_active: false, irq_gap: 0, msix, msgs: VecDeque::new(), dm_is_msg: false, msg_cur: None, cmb_bytes, cap: None }
    }

    fn reset(&mut self, io: &mut Io<'_>) {
        self.drive_idle(io);
    }

    fn eval(&mut self, io: &mut Io<'_>) {
        let p = &self.p;
        if io.input_u64(p.rstn) == 0 || io.input_has_x(p.rstn) {
            self.drive_idle(io);
            return;
        }
        self.ctrl.borrow_mut().clock();
        // ---- register bus
        let mut ack = false;
        let mut rdata = 0u32;
        if self.ack_last {
            self.ack_last = false;
        } else if io.input_u64(p.rb_req) != 0 {
            let off = io.input_u64(p.rb_addr) & !3;
            let be = io.input_u64(p.rb_be) as u32 & 0xf;
            let mut c = self.ctrl.borrow_mut();
            if io.input_u64(p.rb_we) != 0 {
                let mut v = io.input_u64(p.rb_wdata) as u32;
                if be != 0xf {
                    let old = c.mmio_read(off);
                    let mask = (0..4).fold(0u32, |m, b| if be >> b & 1 != 0 { m | 0xff << (8 * b) } else { m });
                    v = (old & !mask) | (v & mask);
                }
                c.mmio_write(off, v);
            } else {
                // A host read of a 16-byte CMB word (a completion queue entry) arrives as four consecutive dword reads (the bridge
                // adapter splits one PCIe read). An engine write between them would hand the host half of the old entry and half of
                // the new one. The word is captured at its first dword and the following dwords of the same request come from the
                // capture (defined here; the SV reference does the same).
                let in_cmb = self.cmb_bytes != 0 && (CMB_OFST..CMB_OFST + self.cmb_bytes).contains(&off);
                rdata = match self.cap {
                    Some((last, w)) if in_cmb && off & 12 != 0 && off == last + 4 => w[((off >> 2) & 3) as usize],
                    _ => c.mmio_read(off),
                };
                self.cap = match self.cap {
                    _ if !in_cmb => None,
                    Some((last, w)) if off & 12 != 0 && off == last + 4 => Some((off, w)),
                    _ if off & 12 == 0 && off + 16 <= CMB_OFST + self.cmb_bytes => {
                        Some((off, [rdata, c.mmio_read(off + 4), c.mmio_read(off + 8), c.mmio_read(off + 12)]))
                    }
                    _ => None,
                };
            }
            ack = true;
            self.ack_last = true;
        }
        // ---- DMA bus: a response ends the request in flight
        if self.dm_active && io.input_u64(p.dm_ack) != 0 {
            if self.dm_is_msg {
                self.dm_is_msg = false;
                self.msg_cur = None;
            } else {
                let d = limbs(io.input(p.dm_rdata));
                let mut b = [0u8; 16];
                b[0..8].copy_from_slice(&d[0].to_le_bytes());
                b[8..16].copy_from_slice(&d[1].to_le_bytes());
                let mut s = self.dma.borrow_mut();
                s.resp = Some(b);
                s.req = None;
            }
            self.dm_active = false;
            self.dm_gap = 1;
        }
        // ---- the controller
        let w = Waker::noop();
        let mut cx = Context::from_waker(w);
        if let Poll::Ready(()) = self.fut.as_mut().poll(&mut cx) {
            panic!("nvme-carc: the controller engine returned");
        }
        // ---- MSI-X: the messages the controller owes (its table, Transport 1.4 3.5), each a 4-byte posted write
        if self.msix {
            let mut c = self.ctrl.borrow_mut();
            while let Some(v) = c.irq.pop_front() {
                if let Some(m) = c.msix_message(v) {
                    self.msgs.push_back(m);
                }
            }
        }
        // ---- drive the DMA bus
        let req = self.dma.borrow().req;
        if self.dm_gap > 0 {
            self.dm_gap -= 1;
            self.set_dm(io, None);
        } else if let Some(m) = self.msg_cur {
            self.set_dm(io, Some(m));
        } else if let Some(r) = req {
            self.dm_active = true;
            self.set_dm(io, Some(r));
        } else if let Some((a, d)) = self.msgs.pop_front() {
            let lo = (a & 15) as usize;
            let mut data = [0u8; 16];
            data[lo..lo + 4].copy_from_slice(&d.to_le_bytes());
            let m = DmaReq { we: true, addr: a & !15, data, be: 0xf << lo };
            self.msg_cur = Some(m);
            self.dm_active = true;
            self.dm_is_msg = true;
            self.set_dm(io, Some(m));
        } else {
            self.set_dm(io, None);
        }
        // ---- interrupts (MSI vector 0)
        let p = &self.p;
        if self.msix {
            io.set_output(p.irq, 0);
            io.set_output(p.rb_ack, u64::from(ack));
            io.set_output(p.rb_rdata, u64::from(rdata));
            return;
        }
        if self.irq_active && io.input_u64(p.irq_ack) != 0 {
            self.irq_active = false;
            self.irq_gap = 3;
            self.ctrl.borrow_mut().irq.pop_front();
        }
        if self.irq_gap > 0 {
            self.irq_gap -= 1;
        } else if !self.irq_active && {
            let mut c = self.ctrl.borrow_mut();
            c.irq_prune();
            !c.irq.is_empty()
        } {
            self.irq_active = true;
        }
        io.set_output(p.irq, u64::from(self.irq_active));
        io.set_output(p.rb_ack, u64::from(ack));
        io.set_output(p.rb_rdata, u64::from(rdata));
    }
}

impl NvmeUser {
    fn set_dm(&self, io: &mut Io<'_>, r: Option<DmaReq>) {
        let p = &self.p;
        match r {
            None => {
                io.set_output(p.dm_req, 0);
                io.set_output(p.dm_we, 0);
                io.set_output(p.dm_addr, 0);
                io.set_output_planes(p.dm_wdata, &[0, 0], &[0, 0]);
                io.set_output(p.dm_be, 0);
            }
            Some(r) => {
                io.set_output(p.dm_req, 1);
                io.set_output(p.dm_we, u64::from(r.we));
                io.set_output(p.dm_addr, r.addr);
                let lo = u64::from_le_bytes(r.data[0..8].try_into().unwrap());
                let hi = u64::from_le_bytes(r.data[8..16].try_into().unwrap());
                io.set_output_planes(p.dm_wdata, &[lo, hi], &[0, 0]);
                io.set_output(p.dm_be, u64::from(r.be));
            }
        }
    }

    fn drive_idle(&self, io: &mut Io<'_>) {
        self.set_dm(io, None);
        let p = &self.p;
        io.set_output(p.rb_ack, 0);
        io.set_output(p.rb_rdata, 0);
        io.set_output(p.irq, 0);
    }
}

/// The xdma shell with the NVMe host program registered.
pub struct Shell(XdmaCore);

impl Foreign for Shell {
    const CLOCKED: bool = true;

    fn new(init: &Init<'_>) -> Self {
        programs::configure(init);
        programs::register_all();
        Shell(XdmaCore::new(init))
    }

    fn reset(&mut self, io: &mut Io<'_>) {
        self.0.reset(io)
    }

    fn eval(&mut self, io: &mut Io<'_>) {
        self.0.eval(io)
    }
}
