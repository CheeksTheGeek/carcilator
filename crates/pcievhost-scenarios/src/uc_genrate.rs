// SPDX-License-Identifier: GPL-3.0-or-later
//! The rate-parameterised closed-loop program behind the Gen7 and Gen8 scenarios (`usercodeGen7`, `usercodeGen8`,
//! `usercodeGen8Pam4`, `usercodeGen8Degrade`, `usercodeGen8DynRate`, `usercodeGen8Mixed`). NEW: no C counterpart, no oracle
//! run (docs/design/pcie-gen8.md). The traffic is exactly that of `usercodeGen6` (same TLPs, same order), so the transaction
//! level of every rate can be compared with the others; only the PHY rate differs.

use crate::common::{configure_type0_pcie_cfg, register_reset_irq, tlp_payload_idx, Scoreboard, RST_DEASSERT_INT};
use crate::model::PcieModel;
use pcievhost::bus::addr;
use pcievhost::consts::*;
use pcievhost::exec::Port;
use pcievhost::gen8::{CONFIG_DATA_RATE_GEN8, TS_DATA_RATE_GEN8};
use pcievhost::ltssm_rate::{gen_to_ts_rate, PcieGen};
use pcievhost::types::{PktData, DLLP_SEQ_ID};
use pcievhost::vprint;
use std::cell::RefCell;
use std::rc::Rc;

/// `SEND` / `DIGEST` (pcie.h).
const SEND: bool = false;
const DIGEST: bool = true;

/// What a run observed, for tests (the scenarios print the same facts).
#[derive(Default, Debug, Clone, PartialEq, Eq)]
pub struct Recorder {
    /// Per node: every non-DLLP packet delivered to the node's receive callback, as `(status, bytes)`.
    pub rx: [Vec<(i32, Vec<u8>)>; 2],
    /// The endpoint's memory and configuration state after the traffic (its receive callback never sees the requests it
    /// serves itself): the written RAM windows and config dword 0x30, sampled every idle period.
    pub ep_state: Vec<u8>,
    /// Per node: the `usrconf.data_rate` TS identifier (6 rate bits) after each link stage.
    pub settled: [Vec<i32>; 2],
    /// Per node: the negotiated link width after link-up.
    pub width: [i32; 2],
    /// The host scoreboard `(errors, checked, unexpected, completions)` at the end.
    pub scoreboard: Option<(i32, i32, i32, i32)>,
}

/// Shared recorder handle.
pub type Rec = Rc<RefCell<Recorder>>;

/// One scenario's parameters.
#[derive(Clone)]
pub struct Opts {
    /// Text of the `---> <label> ...` lines.
    pub label: &'static str,
    /// Scoreboard summary label (the scenario name).
    pub summary: &'static str,
    /// The host's maximum rate.
    pub host_gen: PcieGen,
    /// The endpoint's maximum rate.
    pub ep_gen: PcieGen,
    /// The rate the link is expected to settle at (checked by the host; a mismatch fails the scoreboard).
    pub expect: PcieGen,
    /// Enable the SI sublayer (PAM4 on the wire) on both nodes.
    pub si: bool,
    /// Lane-failure mask (0 = none): the link must train degraded.
    pub fail_lanes: i32,
    /// Dynamic: train at Gen1, then `change_link_rate` to Gen5, then to `host_gen`.
    pub dynamic: bool,
    /// Optional test recorder.
    pub rec: Option<Rec>,
}

/// `CONFIG_DATA_RATE_GENn` of a generation.
fn config_of(g: PcieGen) -> i32 {
    match g {
        PcieGen::Gen1 => CONFIG_DATA_RATE_GEN1 as i32,
        PcieGen::Gen2 => CONFIG_DATA_RATE_GEN2 as i32,
        PcieGen::Gen3 => CONFIG_DATA_RATE_GEN3 as i32,
        PcieGen::Gen4 => CONFIG_DATA_RATE_GEN4 as i32,
        PcieGen::Gen5 => CONFIG_DATA_RATE_GEN5 as i32,
        PcieGen::Gen6 => CONFIG_DATA_RATE_GEN6 as i32,
        PcieGen::Gen7 => CONFIG_DATA_RATE_GEN7 as i32,
        PcieGen::Gen8 => CONFIG_DATA_RATE_GEN8,
    }
}

fn ts_of(g: PcieGen) -> i32 {
    match g {
        PcieGen::Gen8 => TS_DATA_RATE_GEN8,
        other => gen_to_ts_rate(other),
    }
}

/// C `tag++`.
fn post(t: &mut i32) -> i32 {
    let v = *t;
    *t += 1;
    v
}

fn settled(pcie: &PcieModel, o: &Opts, node: u32) {
    if let Some(r) = &o.rec {
        r.borrow_mut().settled[node as usize].push(pcie.e.usrconf.data_rate & TS_DATA_RATE_MASK as i32);
    }
}

fn record_rx(o: &Opts, node: u32, pkt: &pcievhost::types::Pkt, status: i32) {
    if let Some(r) = &o.rec {
        if pkt.seq != DLLP_SEQ_ID {
            let bytes = pkt.data.iter().map(|d| (*d & 0xff) as u8).collect();
            r.borrow_mut().rx[node as usize].push((status, bytes));
        }
    }
}

/// The traffic of `usercodeGen6`, then (dynamic) of `usercodeDynRate`.
async fn traffic(pcie: &mut PcieModel, o: &Opts, sb: &Rc<RefCell<Scoreboard>>, tag: &mut i32, rid: u32) {
    let mut buff: Vec<PktData> = vec![0; 4096];
    let gen_ecrc = DIGEST;
    buff[..4].copy_from_slice(&[0x78, 0x56, 0x34, 0x12]);
    pcie.cfg_write(CFG_BAR_HDR_OFFSET as u64, &buff, 4, post(tag), rid, SEND, gen_ecrc).await;
    buff[..4].copy_from_slice(&[0x00, 0x00, 0x00, 0xa0]);
    pcie.cfg_write(CFG_BAR_HDR_OFFSET as u64 + 4, &buff, 4, post(tag), rid, SEND, gen_ecrc).await;

    // Headline round-trip: memory write then memory read to the same address
    let addr_ = 0x1234_5679u64;
    buff[..3].copy_from_slice(&[0x76, 0xa5, 0x70]);
    pcie.mem_write(addr_, &buff, 3, 0, rid, SEND, gen_ecrc).await;
    vprint!("---> {} sent mem write {{76 a5 70}} to 0x{:08x}\n", o.label, addr_);

    sb.borrow_mut().expect_read(*tag, addr_, &buff, 1);

    pcie.mem_read(addr_, 1, post(tag), rid, SEND, gen_ecrc, false).await;
    vprint!("---> {} sent mem read of 0x{:08x} (expect completion {{76}})\n", o.label, addr_);

    // A larger block write/read round-trip into the BAR1 region
    for idx in 0..64 {
        buff[idx] = (0x40 + idx) as PktData;
    }
    pcie.mem_write(0xa000_0001, &buff, 64, 0, rid, SEND, gen_ecrc).await;
    pcie.mem_read(0xa000_0001, 16, post(tag), rid, SEND, gen_ecrc, false).await;

    // Config write/read round-trip
    buff[..4].copy_from_slice(&[0x00, 0xf0, 0xaa, 0x55]);
    pcie.cfg_write(0x30, &buff, 4, post(tag), rid, SEND, gen_ecrc).await;
    pcie.cfg_read(0x30, 4, post(tag), rid, SEND, gen_ecrc).await;
}

/// The dynamic variant's round trip (as `usercodeDynRate`): write then read-back of 4 bytes, registered with the scoreboard.
async fn round_trip(pcie: &mut PcieModel, o: &Opts, sb: &Rc<RefCell<Scoreboard>>, stage: &str, b: [PktData; 4], tag: &mut i32, rid: u32) {
    let addr_ = 0x1234_5679u64;
    pcie.mem_write(addr_, &b, 4, 0, rid, SEND, DIGEST).await;
    vprint!("---> {} sent mem write at {} to 0x{:08x}\n", o.label, stage, addr_);
    sb.borrow_mut().expect_read(*tag, addr_, &b, 4);
    pcie.mem_read(addr_, 4, post(tag), rid, SEND, DIGEST, false).await;
    vprint!("---> {} sent mem read at {} of 0x{:08x}\n", o.label, stage, addr_);
    pcie.send_idle(400).await;
}

/// `VUserMain0`.
pub async fn host(port: Port, node: u32, o: Opts) {
    let rid = node + 1;
    let mut tag = 0i32;
    let sb = Rc::new(RefCell::new(Scoreboard::default()));

    let mut pcie = PcieModel::new(port.clone());
    let sb_cb = sb.clone();
    let o_cb = o.clone();
    pcie.initialise_pcie(Some(Box::new(move |pkt, status| {
        record_rx(&o_cb, node, &pkt, status);
        if pkt.seq != DLLP_SEQ_ID {
            sb_cb.borrow_mut().completion(&pkt, status);
            if pkt.byte_count != 0 {
                let p = tlp_payload_idx(&pkt.data);
                vprint!("---> {} completion payload ({} bytes):\n---> ", o_cb.label, pkt.byte_count as i32);
                let n = pkt.byte_count as i32;
                let mut idx = 0;
                while idx < n {
                    vprint!("{:02x} ", pkt.at(p + idx as usize) & 0xff);
                    if idx % 16 == 15 {
                        vprint!("\n---> ");
                    }
                    idx += 1;
                }
                if idx % 16 != 0 {
                    vprint!("\n");
                }
            }
        }
    })));
    let mut sbuf = String::new();
    pcie.get_pcie_version_str(&mut sbuf, 128);
    vprint!("  {}\n", sbuf);

    port.vwrite(addr::LINK_STATE, 0, false).await;
    pcie.configure_pcie(CONFIG_ENABLE_SKIPS as i32, 20000);
    if o.si {
        pcie.enable_si_mode();
    }
    if o.fail_lanes != 0 {
        pcie.gen6_fail_lanes(o.fail_lanes);
    }
    let first = if o.dynamic { PcieGen::Gen1 } else { o.host_gen };
    pcie.configure_pcie(config_of(first), 0);
    let interrupt = register_reset_irq(&port);
    pcie.pcie_seed(node);

    loop {
        pcie.send_os(IDL as i32).await;
        if interrupt.get() != 0 {
            break;
        }
    }
    interrupt.set(interrupt.get() & !RST_DEASSERT_INT);

    pcie.init_link(16, ts_of(first)).await;
    pcie.init_fc().await;
    settled(&pcie, &o, node);

    if o.dynamic {
        buff_cfg(&mut pcie, &sb, &mut tag, rid).await;
        vprint!("---> {} link up at GEN1 (8b/10b): starting transactions\n", o.label);
        round_trip(&mut pcie, &o, &sb, "GEN1", [0x11, 0x22, 0x33, 0x44], &mut tag, rid).await;
        vprint!("---> {} changeLinkRate -> GEN5\n", o.label);
        pcie.change_link_rate(ts_of(PcieGen::Gen5)).await;
        settled(&pcie, &o, node);
        round_trip(&mut pcie, &o, &sb, "GEN5", [0x5a, 0x6b, 0x7c, 0x8d], &mut tag, rid).await;
        vprint!("---> {} changeLinkRate -> GEN8\n", o.label);
        pcie.change_link_rate(ts_of(o.host_gen)).await;
        settled(&pcie, &o, node);
        round_trip(&mut pcie, &o, &sb, "GEN8", [0xaa, 0xbb, 0xcc, 0xdd], &mut tag, rid).await;
    } else {
        vprint!("---> {} link up: starting transactions (128b/130b + precoding)\n", o.label);
        traffic(&mut pcie, &o, &sb, &mut tag, rid).await;
    }

    // The settled rate and width (Mixed: the lower of the two ends' maxima).
    let rate = pcie.e.usrconf.data_rate & TS_DATA_RATE_MASK as i32;
    vprint!("---> {} settled data rate 0x{:02x} (expect 0x{:02x}), width x{}\n", o.label, rate, ts_of(o.expect), pcie.e.get_gen6_nego_width());
    if rate != ts_of(o.expect) {
        sb.borrow_mut().note_error(&format!("settled data rate 0x{:02x}, expected 0x{:02x}", rate, ts_of(o.expect)));
    }
    if let Some(r) = &o.rec {
        r.borrow_mut().width[node as usize] = pcie.e.get_gen6_nego_width();
    }

    pcie.send_idle(200).await;
    sb.borrow_mut().summary(o.summary);
    if let Some(r) = &o.rec {
        r.borrow_mut().scoreboard = Some(sb.borrow().stats());
    }
    port.stop(addr::PVH_FINISH);
}

/// The dynamic variant's initial config writes (`usercodeDynRate`).
async fn buff_cfg(pcie: &mut PcieModel, _sb: &Rc<RefCell<Scoreboard>>, tag: &mut i32, rid: u32) {
    let mut buff: Vec<PktData> = vec![0; 16];
    buff[..4].copy_from_slice(&[0x78, 0x56, 0x34, 0x12]);
    pcie.cfg_write(CFG_BAR_HDR_OFFSET as u64, &buff, 4, post(tag), rid, SEND, DIGEST).await;
    buff[..4].copy_from_slice(&[0x00, 0x00, 0x00, 0xa0]);
    pcie.cfg_write(CFG_BAR_HDR_OFFSET as u64 + 4, &buff, 4, post(tag), rid, SEND, DIGEST).await;
}

/// `VUserMain1`.
pub async fn endpoint(port: Port, node: u32, o: Opts) {
    let mut pcie = PcieModel::new(port.clone());
    let o_cb = o.clone();
    pcie.initialise_pcie(Some(Box::new(move |pkt, status| record_rx(&o_cb, node, &pkt, status))));
    port.vwrite(addr::LINK_STATE, 0, false).await;
    let interrupt = register_reset_irq(&port);
    pcie.pcie_seed(node);
    configure_type0_pcie_cfg(&mut pcie.e);
    if o.si {
        pcie.e.configure_pcie(CONFIG_ENABLE_SI as i32, 1);
    }
    if o.fail_lanes != 0 {
        pcie.configure_pcie(CONFIG_GEN6_LANE_FAIL as i32, o.fail_lanes);
    }
    let first = if o.dynamic { PcieGen::Gen1 } else { o.ep_gen };
    pcie.configure_pcie(config_of(first), 0);
    loop {
        pcie.send_os(IDL as i32).await;
        if interrupt.get() != 0 {
            break;
        }
    }
    interrupt.set(interrupt.get() & !RST_DEASSERT_INT);
    pcie.init_link(16, ts_of(first)).await;
    pcie.init_fc().await;
    settled(&pcie, &o, node);
    if o.dynamic {
        pcie.send_idle(3000).await;
        pcie.change_link_rate(ts_of(PcieGen::Gen5)).await;
        settled(&pcie, &o, node);
        pcie.send_idle(3000).await;
        pcie.change_link_rate(ts_of(o.ep_gen)).await;
        settled(&pcie, &o, node);
    } else if let Some(r) = &o.rec {
        r.borrow_mut().width[node as usize] = pcie.e.get_gen6_nego_width();
    }
    loop {
        pcie.send_idle(100).await;
        if let Some(r) = &o.rec {
            let mut st: Vec<u8> = Vec::new();
            for (a, n) in [(0x1234_5678u64, 8usize), (0xa000_0000u64, 68usize)] {
                let mut b: Vec<PktData> = vec![0; n];
                pcie.e.read_ram_byte_block(a, &mut b, n as i32);
                st.extend(b.iter().map(|d| (*d & 0xff) as u8));
            }
            st.extend(pcie.e.read_config_space(0x30).to_le_bytes());
            r.borrow_mut().ep_state = st;
        }
    }
}

/// The options of a named scenario (`None` for a name that is not one of this module's).
pub fn opts_for(name: &str) -> Option<Opts> {
    let base = |label, summary, host_gen, ep_gen, expect| Opts {
        label,
        summary,
        host_gen,
        ep_gen,
        expect,
        si: false,
        fail_lanes: 0,
        dynamic: false,
        rec: None,
    };
    Some(match name {
        "usercodeGen7" => base("GEN7", "usercodeGen7", PcieGen::Gen7, PcieGen::Gen7, PcieGen::Gen7),
        "usercodeGen8" => base("GEN8", "usercodeGen8", PcieGen::Gen8, PcieGen::Gen8, PcieGen::Gen8),
        "usercodeGen8Pam4" => Opts { si: true, ..base("GEN8", "usercodeGen8Pam4", PcieGen::Gen8, PcieGen::Gen8, PcieGen::Gen8) },
        "usercodeGen8Degrade" => {
            Opts { fail_lanes: 0xFF00, ..base("GEN8", "usercodeGen8Degrade", PcieGen::Gen8, PcieGen::Gen8, PcieGen::Gen8) }
        }
        "usercodeGen8DynRate" => {
            Opts { dynamic: true, ..base("GEN8DYN", "usercodeGen8DynRate", PcieGen::Gen8, PcieGen::Gen8, PcieGen::Gen8) }
        }
        "usercodeGen8Mixed" => base("GEN8MIXED", "usercodeGen8Mixed", PcieGen::Gen8, PcieGen::Gen7, PcieGen::Gen7),
        _ => return None,
    })
}

/// The scenario names of this module.
pub const NAMES: [&str; 6] =
    ["usercodeGen7", "usercodeGen8", "usercodeGen8DynRate", "usercodeGen8Degrade", "usercodeGen8Mixed", "usercodeGen8Pam4"];
