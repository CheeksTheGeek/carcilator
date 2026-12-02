// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Configuration-space conformance rules (PCI Express Base Specification 6.0, chapter 7 and 9.3): a pure checker over the
//! image the core seeds (`cfgspace::image_pf`, `cfgspace::image_vf`: `(offset, reset value, read-only mask)` per word, mask bit 1 =
//! read-only) and over the registers before and after a Function Level Reset. Every rule is cited to a clause (the specification is
//! licensed and not reproduced); the catalogue [`RULES`] and the negatives in the tests are gated against each other.

use crate::cfg::CoreCfg;
use crate::cfgspace::*;

/// Which Function an image belongs to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FnKind {
    /// Physical Function `n` (0 = the lowest-numbered PF; every core has one).
    Pf(usize),
    Vf,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Violation {
    pub rule: &'static str,
    pub detail: String,
}

/// (rule, clause of PCI Express Base Specification 6.0, one-line statement).
pub const RULES: &[(&str, &str, &str)] = &[
    ("CS-HDR-01", "7.5.1.1.9", "Header Type: layout 0; Multi-Function Device bit Set exactly when there are several non-VF Functions; VF reads 0"),
    ("CS-HDR-02", "7.5.1.1.1, 7.5.1.1.2", "Vendor ID is not FFFFh and Vendor/Device ID are read-only; a VF reads FFFFh in both"),
    ("CS-HDR-03", "7.5.1.1.3", "Command: Special Cycle, MWI, VGA Snoop, IDSEL Stepping, Fast Back-to-Back are read-only 0; a VF has only Bus Master Enable"),
    ("CS-HDR-04", "7.5.1.1.4, 7.5.1.1.11", "Status: Capabilities List set iff the Capabilities Pointer is non-zero; Interrupt Status read-only"),
    ("CS-HDR-05", "7.5.1.2.1", "BAR: memory type bits 00b/10b, I/O bit 1 reserved 0, size a power of two with the type bits read-only; a VF has no BARs"),
    ("CS-HDR-06", "7.5.1.1.12, 7.5.1.1.13", "Interrupt Pin is 0..4 and read-only, Interrupt Line is writable when a pin is used; a VF reads 0"),
    ("CS-CAP-01", "7.5.1.1.11, 7.9.1", "capability list: pointers 40h..FFh, DW aligned, no loop, header read-only, known IDs once each, PCI Express capability present"),
    ("CS-PM-01", "7.5.2.1, 7.5.2.2", "PM: version 011b, No_Soft_Reset Set, PowerState writable, D1/D2 not advertised, no other writable bit but PME_En/PME_Status"),
    ("CS-MSI-01", "7.7.1.2 to 7.7.1.5", "MSI: 64-bit layout, MMC <= 5, only Enable and Multiple Message Enable writable, address[1:0] and data[31:16] read-only"),
    ("CS-PCIE-01", "7.5.3.2, 7.5.3.3", "PCI Express capability: version 2, Device/Port Type Endpoint; Device Capabilities MPS supported <= 101b"),
    ("CS-PCIE-02", "7.5.3.4", "Device Control: PF reset value 2810h (relaxed ordering, no snoop, MRRS 512 B, MPS 128 B); a VF reads 0"),
    ("CS-PCIE-03", "7.5.3.4", "Device Control: Extended Tag Enable writable only with the capability, Phantom Functions and Aux Power PM Enable hardwired 0, Initiate FLR writable iff FLR Capable, a VF writes only Initiate FLR"),
    ("CS-PCIE-04", "7.5.3.6", "Link Capabilities: speed 1..7 (8 = model extension), width x1..x16, ASPM Optionality Compliance Set, DL Active Reporting 0 for an Endpoint, read-only"),
    ("CS-PCIE-05", "7.5.3.18", "Link Capabilities 2: Supported Link Speeds Vector contiguous from 2.5 GT/s, bit 0 reserved, top bit = Maximum Link Speed"),
    ("CS-PCIE-06", "7.5.3.7, 7.5.3.8", "Link Status read-only except the RW1C bits 14 and 15; current speed / width within the capabilities"),
    ("CS-PCIE-07", "7.5.3.19", "Link Control 2: Target Link Speed reset within the Maximum, Hardware Autonomous Speed Disable writable, Link Status 2 read-only"),
    ("CS-PCIE-08", "7.5.3.16", "Device Control 2: bits whose Device Capabilities 2 capability is absent are RsvdP (read-only 0); Device Status 2 read-only"),
    ("CS-MSIX-01", "7.7.2.1 to 7.7.2.4", "MSI-X: ID 11h, Table Size <= 2047 read-only, Function Mask / Enable the only writable bits, Table / PBA BIR names an implemented BAR"),
    ("CS-EXT-01", "7.6.3", "extended capability list from 100h: ID/version, Next Offset 0 or DW aligned above FFh, no loop, no overlap, VF has none"),
    ("CS-EXT-02", "7.9.3", "DSN: ID 0003h version 1, the two data DWs read-only"),
    ("CS-EXT-03", "7.8.8", "ARI: ID 000Eh version 1 in every PF of a multi-function core, Next Function Number = next PF or 0, control read-only"),
    ("CS-SRIOV-01", "9.3.3.1 to 9.3.3.8", "SR-IOV: ID 0010h version 1, TotalVFs >= InitialVFs, NumVFs writable, VF Enable and VF MSE writable, Function Dependency Link = the PF"),
    ("CS-SRIOV-02", "9.3.3.3.5", "SR-IOV Control: ARI Capable Hierarchy is RW in the lowest-numbered PF and hardwired 0 in every other PF"),
    ("CS-SRIOV-03", "9.3.3.9 to 9.3.3.14", "SR-IOV: First VF Offset and VF Stride non-zero, Supported Page Sizes contain the six required sizes, System Page Size defaults to 4 KB, VF BARs memory only"),
    ("CS-FLR-01", "6.6.2", "FLR: registers return to their initial values except those the clause names (MPS, ASPM Control, RCB, CCC, Extended Synch, ECPM, HAWD, HASD, Link Status)"),
];

struct Img<'a> {
    w: &'a [(u32, u32, u32)],
}

impl Img<'_> {
    fn v(&self, o: u32) -> u32 {
        self.w.iter().find(|x| x.0 == o).map_or(0, |x| x.1)
    }
    /// Read-only mask (an absent word is read-only).
    fn ro(&self, o: u32) -> u32 {
        self.w.iter().find(|x| x.0 == o).map_or(!0, |x| x.2)
    }
    fn rw(&self, o: u32) -> u32 {
        !self.ro(o)
    }
    fn has(&self, o: u32) -> bool {
        self.w.iter().any(|x| x.0 == o)
    }
}

struct Out(Vec<Violation>);

impl Out {
    fn bad(&mut self, rule: &'static str, ok: bool, detail: impl FnOnce() -> String) {
        if !ok {
            self.0.push(Violation { rule, detail: detail() });
        }
    }
}

/// Check one Function's seeded image. `c` is the IP configuration the image was made from.
pub fn check(img: &[(u32, u32, u32)], kind: FnKind, c: &CoreCfg) -> Vec<Violation> {
    check_at(img, kind, c, pcie_rev::SpecRev::V6_0)
}

/// [`check`] against Base Specification revision `rev` (default 6.0): a rule that did not exist at the revision is off (`pcie_rev::HISTORY`),
/// the PCI Express Capability Version is the revision's (1 in 1.0, 2 from 2.0), the Maximum Link Speed and the Link Capabilities of the
/// revision are the ones it defines (the ASPM Optionality Compliance bit from 3.0, speeds up to the revision's highest rate).
pub fn check_at(img: &[(u32, u32, u32)], kind: FnKind, c: &CoreCfg, rev: pcie_rev::SpecRev) -> Vec<Violation> {
    let mut v = check_all(img, kind, c, rev);
    if rev != pcie_rev::SpecRev::V6_0 {
        v.retain(|x| pcie_rev::applies(x.rule, rev));
    }
    v
}

fn check_all(img: &[(u32, u32, u32)], kind: FnKind, c: &CoreCfg, rev: pcie_rev::SpecRev) -> Vec<Violation> {
    let lim = rev.limits();
    let at6 = rev == pcie_rev::SpecRev::V6_0;
    let i = Img { w: img };
    let mut o = Out(Vec::new());
    let vf = kind == FnKind::Vf;
    let pf = if let FnKind::Pf(n) = kind { n } else { 0 };
    let npf = c.multi.as_ref().map_or(1, |m| m.pfs as usize);
    // --- header
    let ht = i.v(0x0c);
    o.bad("CS-HDR-01", ht >> 16 & 0x7f == 0 && (ht >> 23 & 1 == 1) == (!vf && npf > 1) && i.ro(0x0c) >> 16 & 0xff == 0xff, || format!("Header Type word {ht:#x} ({npf} PFs, vf {vf})"));
    let id = i.v(0x00);
    if vf {
        o.bad("CS-HDR-02", id == 0xffff_ffff && i.ro(0) == !0, || format!("VF ID word {id:#x}"));
    } else {
        o.bad("CS-HDR-02", id & 0xffff != 0xffff && i.ro(0) == !0, || format!("ID word {id:#x} mask {:#x}", i.ro(0)));
    }
    let hardwired = 1 << 3 | 1 << 4 | 1 << 5 | 1 << 7 | 1 << 9;
    let cmd_rw = i.rw(0x04) & 0xffff;
    o.bad("CS-HDR-03", cmd_rw & hardwired == 0 && i.v(0x04) & hardwired == 0, || format!("Command writable {cmd_rw:#x}"));
    if vf {
        o.bad("CS-HDR-03", cmd_rw & !(1 << 2) == 0, || format!("VF Command writable {cmd_rw:#x}"));
    }
    let (ptr, st) = (i.v(0x34) & 0xff, i.v(0x04) >> 16);
    o.bad("CS-HDR-04", (st >> 4 & 1 == 1) == (ptr != 0) && i.rw(0x04) & STATUS_INTX == 0, || format!("Status {st:#x}, Capabilities Pointer {ptr:#x}"));
    // BARs
    let mut b = 0u32;
    while b < 6 {
        let off = 0x10 + 4 * b;
        let (v, ro) = (i.v(off), i.ro(off));
        let mut step = 1;
        if vf {
            o.bad("CS-HDR-05", v == 0 && ro == !0, || format!("VF BAR{b} {v:#x}"));
        } else if v & 1 == 1 {
            o.bad("CS-HDR-05", v & 2 == 0 && ro & 3 == 3 && (ro | 3).wrapping_add(1).is_power_of_two(), || format!("I/O BAR{b} {v:#x} mask {ro:#x}"));
        } else if v != 0 || ro != !0 {
            let ty = v >> 1 & 3;
            let ok_ty = ty == 0 || ty == 2;
            let lo_ok = ro & 0xf == 0xf && ((ro | 0xf) == !0 || (ro.wrapping_add(1)).is_power_of_two());
            o.bad("CS-HDR-05", ok_ty && lo_ok, || format!("memory BAR{b} {v:#x} mask {ro:#x}"));
            if ty == 2 {
                step = 2;
            }
        }
        b += step;
    }
    let pin = i.v(0x3c) >> 8 & 0xff;
    o.bad("CS-HDR-06", pin <= 4 && i.ro(0x3c) >> 8 & 0xff == 0xff && if vf { i.v(0x3c) == 0 && i.ro(0x3c) == !0 } else { (pin == 0) == (c.intx_pin == 0) && i.rw(0x3c) & 0xff == 0xff }, || format!("Interrupt word {:#x} mask {:#x}", i.v(0x3c), i.ro(0x3c)));
    // --- capability list
    let mut seen = Vec::new();
    let mut at = ptr;
    let (mut has_pcie, mut ok_list) = (false, true);
    while at != 0 {
        if !(0x40..=0xfc).contains(&at) || at & 3 != 0 || seen.contains(&at) {
            ok_list = false;
            break;
        }
        seen.push(at);
        let h = i.v(at);
        let idv = h & 0xff;
        has_pcie |= idv == 0x10;
        let known = [0x01, 0x05, 0x10, 0x11].contains(&idv);
        let dup = seen.iter().filter(|&&a| i.v(a) & 0xff == idv).count() > 1;
        ok_list &= known && !dup && i.ro(at) & 0xffff == 0xffff;
        at = h >> 8 & 0xff;
    }
    o.bad("CS-CAP-01", ok_list && has_pcie, || format!("capability list {seen:x?} (PCI Express capability {has_pcie})"));
    // --- PM (PFs)
    if !vf && i.has(PM_CAP) {
        let (pmc, pmcsr) = (i.v(PM_CAP) >> 16, i.v(PMCSR));
        let rw = i.rw(PMCSR) & 0xffff;
        o.bad("CS-PM-01", pmc & 7 == 3 && pmc & (3 << 9) == 0 && pmcsr & 8 != 0 && rw & 8 == 0 && rw & 3 == 3 && rw & !(3 | 1 << 8 | 1 << 15) == 0, || format!("PMC {pmc:#x} PMCSR {pmcsr:#x} writable {rw:#x}"));
    }
    // --- MSI (PFs)
    if !vf && i.has(MSI_CAP) {
        let ctl = i.v(MSI_CAP) >> 16;
        let rw = i.rw(MSI_CAP) >> 16;
        let mmc = ctl >> 1 & 7;
        o.bad("CS-MSI-01", ctl & 0x80 != 0 && mmc <= 5 && rw == 0x71 && i.ro(MSI_CAP + 4) & 3 == 3 && i.ro(MSI_CAP + 12) >> 16 == 0xffff, || format!("MSI control {ctl:#x} writable {rw:#x} addr mask {:#x} data mask {:#x}", i.ro(MSI_CAP + 4), i.ro(MSI_CAP + 12)));
    }
    // --- PCI Express capability (a VF's configuration space always has the default layout; a PF's is the core's `caps`)
    let caps = if vf { crate::cfg::CapMap::LEGACY } else { c.caps };
    let (pcie_cap, msix_cap, dev_ctl, link_ctl, link_ctl2) = (caps.pcie, caps.msix, caps.dev_ctl(), caps.link_ctl(), caps.link_ctl2());
    let pc = i.v(pcie_cap);
    let (ver, ty) = (pc >> 16 & 0xf, pc >> 20 & 0xf);
    let dcap = i.v(pcie_cap + 4);
    o.bad("CS-PCIE-01", ver == u32::from(lim.pcie_cap_version) && ty == 0 && dcap & 7 <= 5, || format!("PCI Express capabilities {:#x}, Device Capabilities {dcap:#x}", pc >> 16));
    let dctl = i.v(dev_ctl) & 0xffff;
    let drw = i.rw(dev_ctl) & 0xffff;
    o.bad("CS-PCIE-02", dctl == if vf { 0 } else { 0x2810 }, || format!("Device Control reset {dctl:#x}"));
    let flr_cap = dcap >> 28 & 1 == 1;
    let phantom = dcap >> 3 & 3 != 0;
    let ext_cap = dcap >> 5 & 1 == 1;
    let want_rw = if vf {
        if flr_cap { DEVCTL_FLR } else { 0 }
    } else {
        let mut m = 0x7fff & !(1 << 9) & !(1 << 10) | if flr_cap { DEVCTL_FLR } else { 0 };
        if !ext_cap {
            m &= !(1 << 8);
        }
        if phantom {
            m |= 1 << 9;
        }
        m
    };
    o.bad("CS-PCIE-03", drw == want_rw, || format!("Device Control writable {drw:#x}, want {want_rw:#x} (FLR cap {flr_cap}, ext tag {ext_cap})"));
    if !vf {
        let (lc, lw) = (i.v(pcie_cap + 0x0c), (i.v(pcie_cap + 0x0c) >> 4) & 0x3f);
        let spd = lc & 0xf;
        // (speed codes 1 to 6 are 2.5 to 64.0 GT/s; 7 and 8 are model extensions that exist at the default revision only)
        let max_code = if at6 { 8 } else { match lim.max_rate_x10 { 25 => 1, 50 => 2, 80 => 3, 160 => 4, 320 => 5, _ => 6 } };
        o.bad("CS-PCIE-04", (1..=max_code).contains(&spd) && [1, 2, 4, 8, 16].contains(&lw) && (lc & LNKCAP_ASPM_OPT != 0 || rev < pcie_rev::SpecRev::V3_0) && lc & 1 << 20 == 0 && i.ro(pcie_cap + 0x0c) == !0, || format!("Link Capabilities {lc:#x}"));
        let vec = i.v(pcie_cap + 0x2c) & 0xff;
        let top = 31u32.saturating_sub(vec.leading_zeros());
        o.bad("CS-PCIE-05", vec & 1 == 0 && vec != 0 && ((vec >> 1) + 1).is_power_of_two() && top == spd.min(7), || format!("Supported Link Speeds Vector {vec:#x}, Maximum Link Speed {spd}"));
        let lsw = i.v(link_ctl) >> 16;
        let (cs, cw) = (lsw & 0xf, lsw >> 4 & 0x3f);
        let lrw = i.rw(link_ctl) >> 16;
        o.bad("CS-PCIE-06", lrw == LNKSTA_LBMS | LNKSTA_LABS && (1..=spd).contains(&cs) && cw >= 1 && cw <= lw, || format!("Link Status {lsw:#x} writable {lrw:#x}"));
        let (tgt, l2rw) = (i.v(link_ctl2) & 0xf, i.rw(link_ctl2));
        o.bad("CS-PCIE-07", tgt >= 1 && tgt <= spd && l2rw & LINKCTL2_HASD != 0 && l2rw >> 16 == 0, || format!("Link Control 2 {:#x} writable {l2rw:#x}", i.v(link_ctl2)));
        let d2rw = i.rw(pcie_cap + 0x28);
        let d2cap = i.v(pcie_cap + 0x24);
        let allowed = DEVCTL2_RW
            | if d2cap & DEVCAP2_TAG10_REQ != 0 { DEVCTL2_TAG10_EN } else { 0 }
            | if d2cap & 0xf != 0 { DEVCTL2_CTO_VALUE } else { 0 }
            | if d2cap & 0x10 != 0 { DEVCTL2_CTO_DISABLE } else { 0 };
        // the capability bits the model advertises: 10-Bit Tag Requester (17) and the Completion Timeout ranges / Disable (4:0)
        o.bad("CS-PCIE-08", d2cap & !(DEVCAP2_TAG10_REQ | DEVCAP2_CTO) != 0 || d2rw & !allowed == 0, || format!("Device Control 2 writable {d2rw:#x} with Device Capabilities 2 {d2cap:#x}"));
    }
    // --- MSI-X
    if i.has(msix_cap) {
        let m = i.v(msix_cap);
        let (tb, pb) = (i.v(msix_cap + 4), i.v(msix_cap + 8));
        let bars = if vf { c.multi.as_ref().map(|m| m.vf_bars) } else { Some(c.bars) };
        let impl_bar = |bir: u32| bars.is_some_and(|b| b.get(bir as usize).is_some_and(|x| x.size != 0));
        let ok = m & 0xff == 0x11 && i.rw(msix_cap) >> 16 == 0xc000 && (i.ro(msix_cap + 4), i.ro(msix_cap + 8)) == (!0, !0) && impl_bar(tb & 7) && impl_bar(pb & 7) && tb & 7 <= 5 && pb & 7 <= 5;
        o.bad("CS-MSIX-01", ok, || format!("MSI-X {m:#x} table {tb:#x} PBA {pb:#x} writable {:#x}", i.rw(msix_cap)));
    }
    // --- extended capabilities
    if vf {
        o.bad("CS-EXT-01", !img.iter().any(|w| w.0 >= 0x100 && w.1 != 0), || "a VF has extended capabilities".to_string());
        return o.0;
    }
    let mut at = 0x100u32;
    let mut caps: Vec<(u32, u32, u32)> = Vec::new(); // (offset, id, length)
    let mut ok = true;
    let mut first = true;
    while at != 0 {
        let h = i.v(at);
        if (!(0x100..=0xffc).contains(&at) || at & 3 != 0 || caps.iter().any(|c| c.0 == at) || (h == 0 && !first) || i.ro(at) != !0 || h >> 16 & 0xf != 1) && !(first && h == 0) {
            ok = false;
            break;
        }
        if h == 0 {
            break;
        }
        first = false;
        let len = match h & 0xffff {
            3 => 12,
            0xe => 8,
            0x10 => 0x40,
            _ => {
                ok = false;
                break;
            }
        };
        if caps.iter().any(|&(a, _, l)| at < a + l && a < at + len) {
            ok = false;
            break;
        }
        caps.push((at, h & 0xffff, len));
        at = h >> 20 & 0xfff;
    }
    o.bad("CS-EXT-01", ok, || format!("extended capability list {caps:x?}"));
    let find = |id: u32| caps.iter().find(|c| c.1 == id).map(|c| c.0);
    if let Some(d) = find(3) {
        o.bad("CS-EXT-02", i.v(d) & 0xffff == 3 && i.ro(d + 4) == !0 && i.ro(d + 8) == !0, || format!("DSN header {:#x}", i.v(d)));
    }
    let multi = c.multi.is_some();
    let ari = find(0xe);
    if multi {
        match ari {
            Some(a) => {
                let nf = i.v(a + 4) >> 8 & 0xff;
                let want = if pf + 1 < npf { pf as u32 + 1 } else { 0 };
                o.bad("CS-EXT-03", nf == want && i.ro(a + 4) >> 16 == 0xffff && i.ro(a + 4) & 0xff == 0xff, || format!("ARI Next Function Number {nf}, want {want}"));
            }
            None => o.bad("CS-EXT-03", false, || "no ARI capability in a multi-function core".to_string()),
        }
    } else {
        o.bad("CS-EXT-03", ari.is_none(), || "ARI in a single-function core".to_string());
    }
    let has_sr = c.multi.as_ref().is_some_and(|m| m.vf_count(pf) != 0);
    match (find(0x10), has_sr) {
        (Some(s), true) => {
            let m = c.multi.as_ref().expect("multi");
            let (ini, tot) = (i.v(s + 0x0c) & 0xffff, i.v(s + 0x0c) >> 16);
            let ctl_rw = i.rw(s + SRIOV_CONTROL) & 0xffff;
            let num_rw = i.rw(s + SRIOV_NUMVFS) & 0xffff;
            o.bad("CS-SRIOV-01", ini <= tot && tot == u32::from(m.vf_count(pf)) && ctl_rw & (SRIOV_VF_ENABLE | SRIOV_VF_MSE) == SRIOV_VF_ENABLE | SRIOV_VF_MSE && num_rw == 0xffff && i.v(s + SRIOV_NUMVFS) >> 16 & 0xff == pf as u32 && i.ro(s + 0x0c) == !0, || format!("SR-IOV Initial/Total {ini}/{tot}, control writable {ctl_rw:#x}, NumVFs writable {num_rw:#x}"));
            let lowest = pf == 0;
            o.bad("CS-SRIOV-02", (ctl_rw & SRIOV_ARI_HIER != 0) == lowest && ctl_rw & !(SRIOV_VF_ENABLE | SRIOV_VF_MSE | SRIOV_ARI_HIER) == 0, || format!("SR-IOV Control writable {ctl_rw:#x} in PF{pf}"));
            let (off, stride) = (i.v(s + 0x14) & 0xffff, i.v(s + 0x14) >> 16);
            let sizes = i.v(s + 0x1c);
            let mut vfbar_ok = true;
            let mut b = 0;
            while b < 6 {
                let v = i.v(s + SRIOV_VF_BAR + 4 * b);
                vfbar_ok &= v & 1 == 0 && (v >> 1 & 3 == 0 || v >> 1 & 3 == 2);
                b += if v >> 1 & 3 == 2 { 2 } else { 1 };
            }
            o.bad("CS-SRIOV-03", off != 0 && stride != 0 && sizes & 0x553 == 0x553 && i.v(s + 0x20) == 1 && sizes & 1 == 1 && vfbar_ok, || format!("First VF Offset {off}, Stride {stride}, Supported Page Sizes {sizes:#x}, System Page Size {:#x}", i.v(s + 0x20)));
        }
        (None, false) => {}
        (a, b) => o.bad("CS-SRIOV-01", false, || format!("SR-IOV capability {a:x?} but the PF has VFs: {b}")),
    }
    o.0
}

/// A Function Level Reset against the image: `before` the registers when the FLR was written, `after` once it ended. Every word the
/// image defines must read its initial value after the FLR, except the bits the clause says an FLR leaves alone (and the Link
/// Status halves and the data words of the DSN, which describe the Link and the device).
pub fn check_flr(img: &[(u32, u32, u32)], before: &dyn Fn(u32) -> u32, after: &dyn Fn(u32) -> u32) -> Vec<Violation> {
    let mut o = Out(Vec::new());
    for &(off, init, _) in img {
        let keep = match off {
            x if x == DEV_CTL => FLR_KEEP_DEVCTL,
            x if x == LINK_CTL => FLR_KEEP_LINKCTL | 0xffff_0000,
            x if x == LINK_CTL2 => FLR_KEEP_LINKCTL2 | 0xffff_0000,
            x if x == DSN_CAP + 4 || x == DSN_CAP + 8 => !0,
            _ => 0,
        };
        let want = init & !keep | before(off) & keep;
        let got = after(off);
        o.bad("CS-FLR-01", got == want, || format!("word {off:#x}: after the FLR {got:#x}, expected {want:#x} (initial {init:#x}, before {:#x})", before(off)));
    }
    o.0
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cfg::{BarCfg, MultiCfg};

    fn single() -> CoreCfg {
        let mut c = CoreCfg { msix_enabled: true, msix_table_size: 16, msix_table_off: 0xe000, msix_pba_off: 0xf800, dsn_enabled: true, intx_pin: 1, link_gen: 4, link_width: 8, ..Default::default() };
        c.bars[0].size = 0x10000;
        c.bars[2] = BarCfg { size: 1 << 20, is64: true, prefetch: true, io: false };
        c
    }

    fn multi() -> CoreCfg {
        let mut c = single();
        let mut vf_bars = [BarCfg::default(); 6];
        vf_bars[0] = BarCfg { size: 0x8000, is64: true, ..Default::default() };
        c.multi = Some(MultiCfg { pfs: 2, vfs: [3, 0, 0, 0], vfs_hi: [0; 4], vf_device_id: 0xa03f, vf_bars, vf_msix_table_size: 4, vf_msix_table_off: 0, vf_msix_pba_off: 0x800 });
        c
    }

    fn mutate(img: &[(u32, u32, u32)], o: u32, f: impl Fn(u32, u32) -> (u32, u32)) -> Vec<(u32, u32, u32)> {
        let mut v = img.to_vec();
        let w = v.iter_mut().find(|w| w.0 == o).unwrap_or_else(|| panic!("no word {o:#x}"));
        let (a, b) = f(w.1, w.2);
        w.1 = a;
        w.2 = b;
        v
    }

    fn rules(v: &[Violation]) -> Vec<&'static str> {
        let mut r: Vec<_> = v.iter().map(|x| x.rule).collect();
        r.dedup();
        r
    }

    #[test]
    fn the_seeded_images_conform() {
        for (name, c) in [("single", single()), ("multi", multi()), ("no-msi-msix-dsn", CoreCfg { msi_enabled: false, ..Default::default() }), ("tag10", CoreCfg { tag10_req: true, ..single() }), ("tag10-multi", CoreCfg { tag10_req: true, ..multi() }), ("pg213-layout", CoreCfg { caps: crate::cfg::CapMap::PG213, ..single() }), ("pg213-layout-no-msix", CoreCfg { caps: crate::cfg::CapMap::PG213, msix_enabled: false, ..single() })] {
            let n = c.multi.as_ref().map_or(1, |m| m.pfs as usize);
            for pf in 0..n {
                let v = check(&image_pf(&c, pf), FnKind::Pf(pf), &c);
                assert!(v.is_empty(), "{name} PF{pf}: {v:#?}");
            }
            if let Some(m) = &c.multi {
                let img = image_vf(&c, m.vf_msix_table_size, m.vf_msix_table_off, m.vf_msix_pba_off);
                let v = check(&img, FnKind::Vf, &c);
                assert!(v.is_empty(), "{name} VF: {v:#?}");
            }
        }
    }

    /// One negative per rule: the mutated image must report exactly that rule among its violations, the clean one none.
    #[test]
    fn every_rule_has_a_negative() {
        let c = single();
        let m = multi();
        let base = image_pf(&c, 0);
        let mbase = image_pf(&m, 0);
        let m1 = image_pf(&m, 1);
        let vf = image_vf(&m, 4, 0, 0x800);
        let sr = sriov_cap(&m);
        type Case<'a> = (&'a str, Box<dyn Fn(pcie_rev::SpecRev) -> Vec<Violation> + 'a>);
        let cases: Vec<Case<'_>> = vec![
            ("CS-HDR-01", Box::new(|r| check_at(&mutate(&mbase, 0x0c, |v, r| (v & !(1 << 23), r)), FnKind::Pf(0), &m, r))),
            ("CS-HDR-01", Box::new(|r| check_at(&mutate(&base, 0x0c, |v, r| (v | 1 << 23, r)), FnKind::Pf(0), &c, r))),
            ("CS-HDR-02", Box::new(|r| check_at(&mutate(&vf, 0x00, |_, r| (0x9064_ffff, r)), FnKind::Vf, &m, r))),
            ("CS-HDR-02", Box::new(|r| check_at(&mutate(&base, 0x00, |_, r| (0x9064_ffff, r)), FnKind::Pf(0), &c, r))),
            ("CS-HDR-03", Box::new(|r| check_at(&mutate(&base, 0x04, |v, _| (v, 0)), FnKind::Pf(0), &c, r))),
            ("CS-HDR-03", Box::new(|r| check_at(&mutate(&vf, 0x04, |v, _| (v, !0x0404)), FnKind::Vf, &m, r))),
            ("CS-HDR-04", Box::new(|r| check_at(&mutate(&base, 0x04, |v, r| (v & !(1 << 20), r)), FnKind::Pf(0), &c, r))),
            ("CS-HDR-04", Box::new(|r| check_at(&mutate(&base, 0x04, |v, _| (v, 0xffff_0000 & !STATUS_INTX)), FnKind::Pf(0), &c, r))),
            ("CS-HDR-05", Box::new(|r| check_at(&mutate(&base, 0x10, |v, r| (v | 2, r)), FnKind::Pf(0), &c, r))),
            ("CS-HDR-05", Box::new(|r| check_at(&mutate(&base, 0x10, |v, _| (v, 0x0000_fff0)), FnKind::Pf(0), &c, r))),
            ("CS-HDR-06", Box::new(|r| check_at(&mutate(&base, 0x3c, |v, r| (v | 5 << 8, r)), FnKind::Pf(0), &c, r))),
            ("CS-CAP-01", Box::new(|r| check_at(&mutate(&base, PM_CAP, |v, r| (v & !0xff00 | 0x30 << 8, r)), FnKind::Pf(0), &c, r))),
            ("CS-CAP-01", Box::new(|r| check_at(&mutate(&base, MSI_CAP, |v, r| (v & !0xff00 | (PM_CAP << 8), r)), FnKind::Pf(0), &c, r))),
            ("CS-PM-01", Box::new(|r| check_at(&mutate(&base, PMCSR, |v, r| (v & !8, r)), FnKind::Pf(0), &c, r))),
            ("CS-PM-01", Box::new(|r| check_at(&mutate(&base, PM_CAP, |v, r| (v | 1 << 25, r)), FnKind::Pf(0), &c, r))),
            ("CS-MSI-01", Box::new(|r| check_at(&mutate(&base, MSI_CAP, |v, r| (v | 6 << 17, r)), FnKind::Pf(0), &c, r))),
            ("CS-MSI-01", Box::new(|r| check_at(&mutate(&base, MSI_CAP + 12, |v, _| (v, 0)), FnKind::Pf(0), &c, r))),
            ("CS-PCIE-01", Box::new(|r| check_at(&mutate(&base, PCIE_CAP, |v, r| (v & !(0xf << 16) | 1 << 16, r)), FnKind::Pf(0), &c, r))),
            ("CS-PCIE-01", Box::new(|r| check_at(&mutate(&base, PCIE_CAP, |v, r| (v | 5 << 20, r)), FnKind::Pf(0), &c, r))),
            ("CS-PCIE-02", Box::new(|r| check_at(&mutate(&base, DEV_CTL, |_, r| (0, r)), FnKind::Pf(0), &c, r))),
            ("CS-PCIE-02", Box::new(|r| check_at(&mutate(&vf, DEV_CTL, |_, r| (0x2810, r)), FnKind::Vf, &m, r))),
            ("CS-PCIE-03", Box::new(|r| check_at(&mutate(&base, DEV_CTL, |v, _| (v, 0xffff_0000)), FnKind::Pf(0), &c, r))),
            ("CS-PCIE-03", Box::new(|r| check_at(&mutate(&vf, DEV_CTL, |v, _| (v, 0xffff_0000)), FnKind::Vf, &m, r))),
            ("CS-PCIE-04", Box::new(|r| check_at(&mutate(&base, PCIE_CAP + 0x0c, |v, r| (v & !LNKCAP_ASPM_OPT, r)), FnKind::Pf(0), &c, r))),
            ("CS-PCIE-04", Box::new(|r| check_at(&mutate(&base, PCIE_CAP + 0x0c, |v, r| (v & !0x3f0 | 12 << 4, r)), FnKind::Pf(0), &c, r))),
            ("CS-PCIE-05", Box::new(|r| check_at(&mutate(&base, PCIE_CAP + 0x2c, |_, r| (0b1010, r)), FnKind::Pf(0), &c, r))),
            ("CS-PCIE-06", Box::new(|r| check_at(&mutate(&base, LINK_CTL, |v, _| (v, 0)), FnKind::Pf(0), &c, r))),
            ("CS-PCIE-06", Box::new(|r| check_at(&mutate(&base, LINK_CTL, |v, r| (v & 0xffff | 9 << 16 | 1 << 20, r)), FnKind::Pf(0), &c, r))),
            ("CS-PCIE-07", Box::new(|r| check_at(&mutate(&base, LINK_CTL2, |_, r| (7, r)), FnKind::Pf(0), &c, r))),
            ("CS-PCIE-07", Box::new(|r| check_at(&mutate(&base, LINK_CTL2, |v, _| (v, 0)), FnKind::Pf(0), &c, r))),
            ("CS-PCIE-08", Box::new(|r| check_at(&mutate(&base, PCIE_CAP + 0x28, |v, _| (v, 0)), FnKind::Pf(0), &c, r))),
            ("CS-MSIX-01", Box::new(|r| check_at(&mutate(&base, MSIX_CAP, |v, _| (v, 0)), FnKind::Pf(0), &c, r))),
            ("CS-MSIX-01", Box::new(|r| check_at(&mutate(&base, MSIX_CAP + 4, |v, r| (v & !7 | 4, r)), FnKind::Pf(0), &c, r))),
            ("CS-EXT-01", Box::new(|r| check_at(&mutate(&base, DSN_CAP, |v, r| (v & !(0xf << 16) | 2 << 16, r)), FnKind::Pf(0), &c, r))),
            ("CS-EXT-01", Box::new(|r| check_at(&mutate(&mbase, ari_cap(&m), |v, r| (v & 0xfffff | DSN_CAP << 20, r)), FnKind::Pf(0), &m, r))),
            ("CS-EXT-01", Box::new(|r| check_at(&mutate(&vf, 0x00, |v, r| (v, r)).into_iter().chain([(0x100, 0x0001_0003, !0)]).collect::<Vec<_>>(), FnKind::Vf, &m, r))),
            ("CS-EXT-02", Box::new(|r| check_at(&mutate(&base, DSN_CAP + 4, |v, _| (v, 0)), FnKind::Pf(0), &c, r))),
            ("CS-EXT-03", Box::new(|r| check_at(&mutate(&mbase, ari_cap(&m) + 4, |_, r| (3 << 8, r)), FnKind::Pf(0), &m, r))),
            ("CS-EXT-03", Box::new(|r| check_at(&mbase.iter().copied().filter(|w| w.0 != ari_cap(&m)).collect::<Vec<_>>(), FnKind::Pf(0), &m, r))),
            ("CS-SRIOV-01", Box::new(|r| check_at(&mutate(&mbase, sr + 0x0c, |_, r| (2 | 1 << 16, r)), FnKind::Pf(0), &m, r))),
            ("CS-SRIOV-01", Box::new(|r| check_at(&mutate(&mbase, sr + SRIOV_NUMVFS, |v, _| (v, !0)), FnKind::Pf(0), &m, r))),
            ("CS-SRIOV-02", Box::new(|r| check_at(&mutate(&mbase, sr + SRIOV_CONTROL, |v, _| (v, !(SRIOV_VF_ENABLE | SRIOV_VF_MSE))), FnKind::Pf(0), &m, r))),
            ("CS-SRIOV-03", Box::new(|r| check_at(&mutate(&mbase, sr + 0x1c, |_, r| (0x1, r)), FnKind::Pf(0), &m, r))),
            ("CS-SRIOV-03", Box::new(|r| check_at(&mutate(&mbase, sr + 0x14, |v, r| (v & 0xffff, r)), FnKind::Pf(0), &m, r))),
        ];
        // PF1 of the multi-function core has no SR-IOV capability: a PF without VFs must not carry one
        assert!(check(&m1, FnKind::Pf(1), &m).is_empty());
        let sr1 = m1.iter().copied().chain([(sr, 0x0001_0010, !0u32)]).collect::<Vec<_>>();
        let mut hit = std::collections::BTreeSet::new();
        let (mut on, mut off) = (0, 0);
        for (want, f) in &cases {
            let got = f(pcie_rev::SpecRev::V6_0);
            assert!(got.iter().any(|v| v.rule == *want), "negative for {want} was not caught: {:?}", rules(&got));
            hit.insert(*want);
            // every Base revision: a rule that did not exist is off. (CS-PCIE-01 and CS-PCIE-04 are limit rules, swept by
            // `capability_version_and_link_speed_limits_follow_the_revision`.)
            if *want == "CS-PCIE-01" || *want == "CS-PCIE-04" {
                continue;
            }
            for rev in pcie_rev::SpecRev::ALL {
                let got = f(rev);
                let flagged = got.iter().any(|v| v.rule == *want);
                assert_eq!(flagged, pcie_rev::oracle::applies(want, rev), "{want} at spec_rev {rev}: {:?}", rules(&got));
                if flagged { on += 1 } else { off += 1 }
            }
        }
        assert!(on > 0 && off > 0, "the sweep never saw a rule switched off ({off}) or on ({on})");
        assert!(check(&mutate(&sr1, ari_cap(&m) , |v, r| (v | sr << 20, r)), FnKind::Pf(1), &m).iter().any(|v| v.rule == "CS-SRIOV-01"));
        // (CS-SRIOV-02 on a PF other than the lowest: the bit writable in PF1 is the violation)
        let mut pf1 = image_pf(&{
            let mut m2 = m.clone();
            m2.multi.as_mut().unwrap().vfs = [3, 2, 0, 0];
            m2
        }, 1);
        let m2 = {
            let mut m2 = m.clone();
            m2.multi.as_mut().unwrap().vfs = [3, 2, 0, 0];
            m2
        };
        assert!(check(&pf1, FnKind::Pf(1), &m2).is_empty(), "{:?}", check(&pf1, FnKind::Pf(1), &m2));
        let w = pf1.iter_mut().find(|w| w.0 == sr + SRIOV_CONTROL).unwrap();
        w.2 &= !SRIOV_ARI_HIER;
        let v = check(&pf1, FnKind::Pf(1), &m2);
        assert!(v.iter().any(|v| v.rule == "CS-SRIOV-02"), "{v:?}");
        hit.insert("CS-SRIOV-02");
        // FLR (CS-FLR-01): the keep bits survive, the rest returns to the initial value
        let img = base.clone();
        let init = |o: u32| img.iter().find(|w| w.0 == o).map_or(0, |w| w.1);
        let before = |o: u32| if o == LINK_CTL { init(o) | 1 << 9 | 1 << 8 } else if o == DEV_CTL { init(o) & !0xe0 | 0x20 | 1 << 8 } else { init(o) ^ if o == 0x04 { 6 } else { 0 } };
        let good = |o: u32| match o {
            x if x == LINK_CTL => init(o) | 1 << 9 | 1 << 8,
            x if x == DEV_CTL => init(o) & !0xe0 | 0x20,
            _ => init(o),
        };
        assert!(check_flr(&img, &before, &good).is_empty());
        let drops_hawd = |o: u32| if o == LINK_CTL { init(o) } else { good(o) };
        let keeps_command = |o: u32| if o == 0x04 { before(o) } else { good(o) };
        let drops_mps = |o: u32| if o == DEV_CTL { init(o) } else { good(o) };
        for (n, f) in [("HAWD", &drops_hawd as &dyn Fn(u32) -> u32), ("Command", &keeps_command), ("MPS", &drops_mps)] {
            assert!(!check_flr(&img, &before, f).is_empty(), "an FLR that {n}");
            hit.insert("CS-FLR-01");
        }
        for (id, _, _) in RULES {
            assert!(hit.contains(id), "rule {id} has no negative");
        }
        assert_eq!(hit.len(), RULES.len());
    }

    /// Limits that changed between revisions, checked on the seeded images: the PCI Express Capability Version is 1h in Base 1.0 and 2h from 2.0
    /// (CS-PCIE-01), and a core advertises only link speeds its revision defines (5.0 GT/s from 2.0, 8.0 from 3.0, 16.0 from 4.0: CS-PCIE-04).
    #[test]
    fn capability_version_and_link_speed_limits_follow_the_revision() {
        use pcie_rev::SpecRev;
        for gen_ in 1u32..=4 {
            let c = CoreCfg { link_gen: gen_, ..single() };
            let img = image_pf(&c, 0);
            for rev in SpecRev::ALL {
                let got = rules(&check_at(&img, FnKind::Pf(0), &c, rev));
                assert_eq!(got.contains(&"CS-PCIE-01"), rev == SpecRev::V1_0, "Gen{gen_} core, Capability Version 2, at spec_rev {rev}: {got:?}");
                let defined = rev.rate_defined([25, 50, 80, 160][gen_ as usize - 1]);
                assert_eq!(got.contains(&"CS-PCIE-04"), !defined, "Gen{gen_} core at spec_rev {rev}: {got:?}");
            }
        }
        // the default revision is 6.0 and every seeded image conforms there (`the_seeded_images_conform`)
        let c = single();
        assert!(check_at(&image_pf(&c, 0), FnKind::Pf(0), &c, SpecRev::V6_0).is_empty());
        assert_eq!(SpecRev::default(), SpecRev::V6_0);
    }

    /// A core that is built to Base 3.0 (Gen3, 8.0 GT/s) conforms at 3.0 and has no rule left to break at 2.0 that exists only from 3.0:
    /// the Link Capabilities 2 rule (the Supported Link Speeds Vector) is off before 3.0 whatever the register holds.
    #[test]
    fn a_gen3_core_conforms_at_its_own_revision() {
        use pcie_rev::SpecRev;
        let c = CoreCfg { link_gen: 3, ..single() };
        let img = image_pf(&c, 0);
        assert!(check_at(&img, FnKind::Pf(0), &c, SpecRev::V3_0).is_empty(), "{:?}", check_at(&img, FnKind::Pf(0), &c, SpecRev::V3_0));
        assert!(check_at(&mutate(&img, PCIE_CAP + 0x2c, |_, r| (0b1010, r)), FnKind::Pf(0), &c, SpecRev::V2_0).iter().all(|v| v.rule != "CS-PCIE-05"));
        assert!(check_at(&mutate(&img, PCIE_CAP + 0x2c, |_, r| (0b1010, r)), FnKind::Pf(0), &c, SpecRev::V3_0).iter().any(|v| v.rule == "CS-PCIE-05"));
    }

    #[test]
    fn catalogue_ids_are_unique_and_cited() {
        let mut ids: Vec<_> = RULES.iter().map(|r| r.0).collect();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), RULES.len());
        assert!(RULES.iter().all(|r| !r.1.is_empty() && !r.2.is_empty()));
    }
}
