// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! More than 256 functions (no RTL, no simulator): a multi-function core with 8 PFs and 2048 VFs, the host enables every VF and touches each one
//! through its configuration space. The VFs beyond function offset 255 are on further bus numbers (PCIe Base 6.0 9.2.1.2, Table 9-1): their
//! configuration requests are Type 1 requests with the 16-bit Routing ID `bus << 8 + offset`, answered by a completer ID of the same value; a VF that
//! is not enabled (or beyond NumVFs) is answered Unsupported Request; ARI Capable Hierarchy is set in PF0 before the VFs are enabled.

use pcie4_axis::Width;
use pcie4_carc::cfg::{BarCfg, CoreCfg, MultiCfg};
use pcie4_carc::core::{Core, Inputs, Path, StreamIn};
use pcie4_carc::host::Host;
use pcie4_carc::programs::{register, ExtraFn};
use std::future::Future;
use std::pin::Pin;

fn cfg() -> CoreCfg {
    let mut c = CoreCfg { width: Width::W64, link_width: 1, client_tag: true, msix_enabled: true, msix_table_size: 4, ..Default::default() };
    c.bars[0].size = 0x10000;
    c.msix_table_off = 0xe000;
    c.msix_pba_off = 0xf800;
    c.intx_pin = 1;
    let mut vf_bars = [BarCfg::default(); 6];
    vf_bars[0] = BarCfg { size: 0x10000, is64: true, ..Default::default() };
    c.multi = Some(MultiCfg {
        pfs: 8,
        vfs: [1000, 500, 300, 100],
        vfs_hi: [60, 40, 28, 20],
        vf_device_id: 0xa03f,
        vf_bars,
        vf_msix_table_size: 16,
        vf_msix_table_off: 0xe000,
        vf_msix_pba_off: 0xf800,
    });
    c
}

fn path_under_test() -> Path {
    match std::env::var("PCIE4_TEST_PATH").as_deref() {
        Ok("fast") => Path::Fast(pcie4_carc::fast::FastCfg::default()),
        _ => Path::Composed,
    }
}

fn prog(h: &mut Host) -> Pin<Box<dyn Future<Output = Result<(), String>> + '_>> {
    Box::pin(async move {
        h.enumerate().await?;
        let counts = h.vf_counts();
        // every PF enables all its VFs; the per-VF bring-up only for the first and the last (the ones at 255 / 256 and 2055 are read below)
        let mut all = Vec::new();
        for pf in 0..h.pf_count() {
            let n = counts[usize::from(pf)];
            if pf != 0 {
                h.enumerate_fn(u16::from(pf)).await?;
            }
            let list = h.sriov_enable_with(pf, n, &|k| k == 0).await?;
            h.check(list.len() == usize::from(n), &format!("PF{pf}: {} VFs enabled", list.len()));
            all.extend(list);
        }
        h.check(all.len() == 2048, &format!("{} VFs", all.len()));
        let last = all.last().ok_or("no VFs")?.func;
        h.check(last == 2055, &format!("the last VF is function offset {last}"));
        // PF0's ARI Capable Hierarchy was set before the VFs above function 255 were enabled
        let mut sr = None;
        let mut off = 0x100u32;
        for _ in 0..16 {
            let w = h.cfg_read(off).await?;
            if w & 0xffff == 0x0010 {
                sr = Some(off);
                break;
            }
            off = (w >> 20) & 0xffc;
        }
        let sr = sr.ok_or("PF0 has no SR-IOV capability")?;
        let ctl = h.cfg_read(sr + 8).await?;
        h.check(ctl & 0x10 != 0, &format!("PF0 SR-IOV control {ctl:#x}: ARI Capable Hierarchy set"));
        // every VF answers its own routing ID: Vendor ID and Device ID read FFFFh (9.3.4.1.1 / 9.3.4.1.2)
        let mut beyond = 0;
        for v in &all {
            h.cfg_fn = v.func;
            let id = h.cfg_read(0).await?;
            h.cfg_fn = 0;
            h.check(id == 0xffff_ffff, &format!("function offset {}: ID {id:#010x}", v.func));
            beyond += usize::from(v.func > 255);
        }
        h.check(beyond == 1800, &format!("{beyond} VFs beyond function 255 answered"));
        // function 2056 does not exist: Unsupported Request
        h.cfg_fn = 2056;
        let r = h.cfg_read(0).await;
        h.cfg_fn = 0;
        h.check(r.is_err(), "function offset 2056 (no such function) is answered Unsupported Request");
        h.print(&format!("PCIE4: vf_routing: {} VFs touched, {beyond} on further bus numbers", all.len()));
        Ok(())
    })
}

#[test]
fn vfs_on_further_bus_numbers_answer_their_routing_id() {
    register("vf_routing", prog as ExtraFn);
    let mut core = Core::new_path(cfg(), "vf_routing", path_under_test()).unwrap();
    core.enable_check().unwrap();
    let mut out = core.tick(&Inputs::default());
    let idle = StreamIn { tvalid: false, tdata: vec![0; 1], tkeep: 0, tlast: false, tuser: vec![0; 3] };
    let mut lines = Vec::new();
    let mut verdict = None;
    for cyc in 0..60_000_000u64 {
        let inp = Inputs { sys_reset_n: cyc > 2, cq_tready: true, rc_tready: true, cq_np_req: 3, cc: idle.clone(), rq: idle.clone(), ..Default::default() };
        out = core.tick(&inp);
        lines.extend(out.log.iter().cloned());
        if let Some(f) = &out.fatal {
            panic!("fatal: {f}\n{}", lines.join("\n"));
        }
        if let Some(p) = out.done {
            verdict = Some(p);
            break;
        }
    }
    let _ = out;
    let text = lines.join("\n");
    assert_eq!(verdict, Some(true), "{text}");
    assert!(text.contains("vf_routing: 2048 VFs touched"), "{text}");
}
