// SPDX-License-Identifier: GPL-3.0-or-later
//! What the scenario programs share: the scoreboard (`verilog/test/pcie_check.h`), glibc's `rand()` (three scenarios fill
//! payloads with it, unseeded), the reset-deassert interrupt flag, the packet field macros of `pcie.h`, and the endpoint's
//! type-0 configuration space (`ConfigureType0PcieCfg`, the same in every scenario's `VUserMain1.c`).

use pcievhost::types::{DLLP_SEQ_ID, Pkt, PktData};
use pcievhost::vprint;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

// ------------------------------------------------------------------ pcie.h packet field macros

/// `TLP_HDR_4DW(pkt)`.
pub fn tlp_hdr_4dw(d: &[PktData]) -> bool {
    d[3] & 0x20 != 0
}
/// `GET_TLP_PAYLOAD_PTR(pkt)`: the index of the payload in the packet data.
pub fn tlp_payload_idx(d: &[PktData]) -> usize {
    if tlp_hdr_4dw(d) { 19 } else { 15 }
}
/// `GET_CPL_TAG(pkt)`.
pub fn cpl_tag(d: &[PktData]) -> i32 {
    i32::from(d[13] & 0xff)
}

// ------------------------------------------------------------------ glibc rand()

/// glibc `rand()`/`srand()` (TYPE_3 additive feedback generator), process-global like the C library's.
pub struct GlibcRand {
    r: Vec<u32>,
}

impl GlibcRand {
    /// `srand(seed)`; an unseeded program behaves as `srand(1)`.
    pub fn new(seed: u32) -> Self {
        let mut r = vec![0u32; 34];
        r[0] = seed;
        for i in 1..31 {
            // r[i] = (16807 * r[i-1]) % 2147483647, as glibc computes it (Schrage, signed)
            let hi = (r[i - 1] as i32) / 127773;
            let lo = (r[i - 1] as i32) % 127773;
            let mut word = 16807i32.wrapping_mul(lo).wrapping_sub(2836i32.wrapping_mul(hi));
            if word < 0 {
                word = word.wrapping_add(2147483647);
            }
            r[i] = word as u32;
        }
        for i in 31..34 {
            r[i] = r[i - 31];
        }
        let mut g = GlibcRand { r };
        for _ in 34..344 {
            g.step();
        }
        g
    }

    fn step(&mut self) -> u32 {
        let n = self.r.len();
        let v = self.r[n - 31].wrapping_add(self.r[n - 3]);
        self.r.push(v);
        if self.r.len() > 64 {
            self.r.drain(..self.r.len() - 34);
        }
        v
    }

    /// `rand()`.
    pub fn rand(&mut self) -> i32 {
        (self.step() >> 1) as i32
    }
}

thread_local! {
    static RAND: RefCell<GlibcRand> = RefCell::new(GlibcRand::new(1));
}

/// The C library's `rand()` (one generator for the whole simulation, as in the C model's process).
pub fn rand() -> i32 {
    RAND.with(|r| r.borrow_mut().rand())
}

// ------------------------------------------------------------------ reset-deassert interrupt

/// `RST_DEASSERT_INT`.
pub const RST_DEASSERT_INT: u32 = 4;

/// The scenario's `static unsigned int Interrupt` and its `ResetDeasserted` handler: `VRegIrq(ResetDeasserted, node)`.
pub fn register_reset_irq(port: &pcievhost::exec::Port) -> Rc<Cell<u32>> {
    let flag = Rc::new(Cell::new(0u32));
    let f = flag.clone();
    port.register_irq(Box::new(move |irq| f.set(f.get() | (irq & RST_DEASSERT_INT))));
    flag
}

// ------------------------------------------------------------------ scoreboard (pcie_check.h)

const CHK_MAX_TAGS: usize = 256;
const CHK_MAX_LEN: usize = 4096;

#[derive(Clone)]
struct ChkEntry {
    valid: bool,
    len: usize,
    off: usize,
    data: Vec<u8>,
}

/// The completion scoreboard of `pcie_check.h` (one per program that includes it).
pub struct Scoreboard {
    tab: Vec<ChkEntry>,
    errors: i32,
    checked: i32,
    unexpected: i32,
    cpls: i32,
}

impl Default for Scoreboard {
    fn default() -> Self {
        Scoreboard {
            tab: vec![ChkEntry { valid: false, len: 0, off: 0, data: Vec::new() }; CHK_MAX_TAGS],
            errors: 0,
            checked: 0,
            unexpected: 0,
            cpls: 0,
        }
    }
}

impl Scoreboard {
    /// `chkExpectRead(tag, addr, data, len)`.
    pub fn expect_read(&mut self, tag: i32, addr: u64, data: &[PktData], len: i32) {
        if !(0..CHK_MAX_TAGS as i32).contains(&tag) {
            vprint!("SCOREBOARD: ***Error --- tag {} out of range\n", tag);
            self.errors += 1;
            return;
        }
        let len = (len.max(0) as usize).min(CHK_MAX_LEN);
        let e = &mut self.tab[tag as usize];
        if e.valid {
            vprint!("SCOREBOARD: ***Error --- tag {:02x} re-registered while still pending\n", tag);
            self.errors += 1;
        }
        e.valid = true;
        e.len = len;
        e.off = (addr & 3) as usize;
        e.data = data[..len].iter().map(|d| (*d & 0xff) as u8).collect();
    }

    /// `chkCompletion(pkt, status)`.
    pub fn completion(&mut self, pkt: &Pkt, status: i32) {
        if pkt.seq == DLLP_SEQ_ID {
            return;
        }
        self.cpls += 1;
        if status != 0 {
            vprint!("SCOREBOARD: ***Error --- completion with bad status 0x{:x}\n", status);
            self.errors += 1;
            return;
        }
        if pkt.byte_count == 0 {
            return;
        }
        let tag = cpl_tag(&pkt.data);
        if !(0..CHK_MAX_TAGS as i32).contains(&tag) || !self.tab[tag as usize].valid {
            self.unexpected += 1;
            return;
        }
        let e = self.tab[tag as usize].clone();
        let p = tlp_payload_idx(&pkt.data);
        let n = pkt.byte_count as usize;
        let mut bad = false;
        if n < e.off + e.len {
            vprint!(
                "SCOREBOARD: ***Error --- tag {:02x} payload {} bytes, need >= {} (off {} + len {})\n",
                tag,
                n,
                e.off + e.len,
                e.off,
                e.len
            );
            self.errors += 1;
            bad = true;
        } else {
            for i in 0..e.len {
                let got = (pkt.at(p + e.off + i) & 0xff) as u8;
                if got != e.data[i] {
                    vprint!("SCOREBOARD: ***Error --- tag {:02x} byte {} = {:02x}, expected {:02x}\n", tag, i, got, e.data[i]);
                    self.errors += 1;
                    bad = true;
                    break;
                }
            }
        }
        if !bad {
            self.checked += 1;
        }
        self.tab[tag as usize].valid = false;
    }

    /// `chkSummary(label)`.
    pub fn summary(&mut self, label: &str) -> i32 {
        let mut outstanding = 0;
        for (i, e) in self.tab.iter().enumerate() {
            if e.valid {
                vprint!("SCOREBOARD: ***Error --- tag {:02x} expected a completion that never arrived\n", i);
                outstanding += 1;
            }
        }
        self.errors += outstanding;
        if self.checked == 0 {
            vprint!(
                "SCOREBOARD: ***Error --- no completions were checked ({} seen, {} unregistered)\n",
                self.cpls,
                self.unexpected
            );
            self.errors += 1;
        }
        if self.errors == 0 {
            vprint!(
                "SCOREBOARD: PASS ({}: {} completions verified byte-exact, {} unregistered)\n",
                label,
                self.checked,
                self.unexpected
            );
        } else {
            vprint!("SCOREBOARD: FAIL ({}: {} error(s), {} verified)\n", label, self.errors, self.checked);
        }
        self.errors
    }

    /// `(errors, checked, unexpected, completions seen)`: the scoreboard's contents (Gen8 scenarios and their tests).
    pub fn stats(&self) -> (i32, i32, i32, i32) {
        (self.errors, self.checked, self.unexpected, self.cpls)
    }

    /// Count a scenario-level failure (for example the link settled at the wrong rate); `summary` then prints FAIL.
    pub fn note_error(&mut self, msg: &str) {
        vprint!("SCOREBOARD: ***Error --- {}\n", msg);
        self.errors += 1;
    }
}

// ------------------------------------------------------------------ type-0 configuration space

/// A packed C configuration-space struct as bytes (the scenarios fill the `union { struct; uint32_t words[] }`).
struct CfgImage {
    b: Vec<u8>,
}

impl CfgImage {
    fn new(bytes: usize, fill: u8) -> Self {
        CfgImage { b: vec![fill; bytes] }
    }
    fn u8(&mut self, off: usize, v: u8) {
        self.b[off] = v;
    }
    fn u16(&mut self, off: usize, v: u16) {
        self.b[off..off + 2].copy_from_slice(&v.to_le_bytes());
    }
    fn u32(&mut self, off: usize, v: u32) {
        self.b[off..off + 4].copy_from_slice(&v.to_le_bytes());
    }
    fn word(&self, i: usize) -> u32 {
        u32::from_le_bytes(self.b[4 * i..4 * i + 4].try_into().unwrap())
    }
}

/// `CFG_PCI_HDR_SIZE_BYTES`, `CFG_PCIE_CAPS_SIZE_BYTES`, `CFG_MSI_CAPS_SIZE_BYTES`, `CFG_PWR_MGMT_CAPS_SIZE_BYTES`.
const HDR: usize = 0x40;
const PCIE_CAPS: usize = 0x3c;
const MSI_CAPS: usize = 0x18;
const PM_CAPS: usize = 0x08;

/// `ConfigureType0PcieCfg(node)` of the scenario endpoints: a type-0 header with PCIe, MSI and power-management
/// capabilities, values and write masks.
pub fn configure_type0_pcie_cfg(e: &mut pcievhost::node::Engine) {
    configure_type0_pcie_cfg_bars(e, false);
}

/// `configure_type0_pcie_cfg` with the BAR2/3 pair as a 64-bit prefetchable BAR (`bar2_64bit`, usercodeEnum's endpoint).
pub fn configure_type0_pcie_cfg_bars(e: &mut pcievhost::node::Engine, bar2_64bit: bool) {
    let write = |e: &mut pcievhost::node::Engine, base: usize, v: &CfgImage, m: &CfgImage, n: usize| {
        for idx in 0..n / 4 {
            e.write_config_space((base + idx * 4) as u32, v.word(idx));
            e.write_config_space_mask((base + idx * 4) as u32, m.word(idx));
        }
    };
    let mut next_cap_ptr = 0usize;

    // type 0 header (cfg_spc_type0_struct_t)
    let (mut t, mut tm) = (CfgImage::new(HDR, 0), CfgImage::new(HDR, 0xff));
    next_cap_ptr += HDR;
    t.u16(0, 0x14fc); // vendor_id
    t.u16(2, 0x0002); // device_id
    t.u16(4, 0x0006); // command
    tm.u16(4, 0xfab8);
    t.u16(6, 0x0010); // status
    t.u8(8, 0x01); // revision_id
    t.u8(9, 0x00); // prog_if
    t.u8(10, 0x80); // subclass
    t.u8(11, 0x02); // class_code
    t.u8(12, 0x00); // cache_line_size
    tm.u8(12, 0x00);
    t.u32(16, 0x0000_0008); // bar[0]: 32-bit, prefetchable, 4K
    tm.u32(16, 0x0000_0fff);
    t.u32(20, 0x0000_0008); // bar[1]: 32-bit, prefetchable, 1K
    tm.u32(20, 0x0000_03ff);
    if bar2_64bit {
        // usercodeEnum's endpoint: bar[2] 64-bit prefetchable (mask: all read-only), bar[3] its upper half (8G)
        t.u32(24, 0x0000_000c);
        t.u32(28, 0x0000_0000);
        tm.u32(28, 0x0000_0001);
        t.u32(32, 0); // bar[4]: disabled
        t.u32(36, 0); // bar[5]: disabled
    } else {
        // every other scenario's endpoint: bar[2..5] = 0
        for k in 2..6 {
            t.u32(16 + 4 * k, 0);
        }
    }
    t.u32(48, 0); // expansion_rom_base_addr
    tm.u32(48, 0x0000_07fe);
    t.u8(52, next_cap_ptr as u8); // capabilities_ptr
    write(e, next_cap_ptr - HDR, &t, &tm, HDR);

    // PCIe capabilities (cfg_spc_pcie_caps_struct_t)
    let (mut c, mut cm) = (CfgImage::new(PCIE_CAPS, 0), CfgImage::new(PCIE_CAPS, 0xff));
    next_cap_ptr += PCIE_CAPS;
    c.u8(0, 0x10); // cap_id
    c.u8(1, next_cap_ptr as u8); // next_cap_ptr
    c.u32(4, 0x0000_0001); // device_caps: max payload 256 bytes
    c.u16(8, 0x2810); // device_control
    cm.u16(8, 0x0000);
    c.u32(12, 0x0003_fc12); // link_caps
    c.u16(16, 0x0000); // link_control
    cm.u16(16, 0xf004);
    c.u16(18, 0x0091); // link_status
    c.u16(48, 0x0002); // link_control2
    cm.u16(48, 0xe06f);
    write(e, next_cap_ptr - PCIE_CAPS, &c, &cm, PCIE_CAPS);

    // MSI capabilities (cfg_spc_msi_caps_struct_t)
    let (mut m, mut mm) = (CfgImage::new(MSI_CAPS, 0), CfgImage::new(MSI_CAPS, 0xff));
    next_cap_ptr += MSI_CAPS;
    m.u8(0, 0x05); // cap_id
    m.u8(1, next_cap_ptr as u8); // next_cap_ptr
    m.u16(2, 0x0080); // mess_control
    mm.u16(2, 0xff8e);
    m.u32(4, 0); // mess_addr_lo
    mm.u32(4, 0x0000_0003);
    m.u32(8, 0); // mess_addr_hi
    mm.u32(8, 0);
    m.u16(12, 0); // mess_data
    mm.u16(12, 0);
    m.u32(16, 0); // mask
    mm.u32(16, 0);
    m.u32(20, 0); // pending
    write(e, next_cap_ptr - MSI_CAPS, &m, &mm, MSI_CAPS);

    // power-management capabilities (pwr_mgmnt_caps_struct_t)
    let (mut p, mut pm) = (CfgImage::new(PM_CAPS, 0), CfgImage::new(PM_CAPS, 0xff));
    next_cap_ptr += PM_CAPS;
    p.u8(0, 0x01); // cap_id
    p.u8(1, 0x00); // next_cap_ptr: last capability
    p.u16(2, 0x0003); // pwr_mgmnt_caps
    p.u16(4, 0x0008); // pwr_mgmnt_control_status
    pm.u16(4, 0xe0fc);
    write(e, next_cap_ptr - PM_CAPS, &p, &pm, PM_CAPS);
}

#[cfg(test)]
mod tests {
    #[test]
    fn glibc_rand_matches_the_c_library() {
        // first values of glibc rand() unseeded (srand(1)), as printed by `for(i<5) printf("%d ", rand())`
        let mut g = super::GlibcRand::new(1);
        let v: Vec<i32> = (0..5).map(|_| g.rand()).collect();
        assert_eq!(v, vec![1804289383, 846930886, 1681692777, 1714636915, 1957747793]);
    }
}
