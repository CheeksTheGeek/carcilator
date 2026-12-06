// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Single bit fuzz of what the UFSHCI checker judges: every bit of a UTP Transfer Request Descriptor and of its first PRDT entry flipped in a valid READ
//! request, and every register of the controller written with every single bit value, with 0 and with all ones, before the controller is enabled and
//! after it is initialised. The rules that fire for each case are pinned in `tests/golden/hci-fuzz.txt` (`UFS_WRITE_GOLDEN=1` regenerates it): a
//! mutant of `hchk.rs` / `hchk_mcq.rs` that changes what is judged changes this file. The descriptor fields are those of JESD223G 6.1.1 (Figure 10)
//! and 6.1.2, the registers those of 5.2 - 5.9.
use ufs::dev::DevCfg;
use ufs::drv::{Drv, HostEnv, PRDTO, RUO, UCD, UCD_SZ, UTRL};
use ufs::hci::reg;
use ufs::sys::Sys;
use ufs::upiu::Upiu;
use ufs::scsi;

fn up() -> Drv<Sys> {
    let mut d = Drv::new(Sys::new(DevCfg::default()), 1);
    d.init_hc().unwrap();
    d.link_startup().unwrap();
    d.setup_lists();
    d
}

fn ids(d: &Drv<Sys>) -> String {
    let mut v: Vec<&str> = d.e.hchk.rules().iter().map(|r| r.id()).collect();
    v.extend(d.e.chk.rules().iter().map(|r| r.id()));
    v.join(" ")
}

#[test]
fn descriptor_bit_flips() {
    let mut s = String::new();
    // a READ (10) of one block through one PRDT entry, in slot 0; word `w` of the UTRD (8 Dwords) or of the PRDT entry (4 Dwords)
    for (what, words) in [("UTRD", 8usize), ("PRDT", 4)] {
        for w in 0..words {
            for bit in 0..32u32 {
                let mut d = up();
                let _ = d.tur(0);
                let _ = d.tur(1);
                let tag = d.next_tag();
                let cmd = Upiu::command(tag, 0, true, false, 4096, &scsi::read10(2, 1));
                d.build(0, &cmd, 2, 4096, true);
                let a = if what == "UTRD" { UTRL + 4 * w as u64 } else { UCD + u64::from(PRDTO) * 4 + 4 * w as u64 };
                let v = d.e.mr32(a) ^ (1 << bit);
                d.e.mw32(a, v);
                d.w(reg::UTRLDBR, 1);
                d.e.idle(2_000_000_000);
                s.push_str(&format!("{what} dw{w} bit {bit:2}: {} | doorbell {:x}\n", ids(&d), d.r(reg::UTRLDBR)));
            }
        }
    }
    let _ = (RUO, UCD_SZ);
    check("descriptor", &s);
}

#[test]
fn register_writes() {
    let mut s = String::new();
    let offs: Vec<u32> = reg::ALL.iter().copied().chain([reg::CONFIG, ufs::mcq::MCQCFG, ufs::mcq::QCFG, ufs::mcq::QCFG + 0x20, ufs::mcq::sqdao(0) + 4, ufs::mcq::sqdao(0) + 8, ufs::mcq::cqdao(0), ufs::mcq::cqisao(0), ufs::mcq::cqisao(0) + 4]).collect();
    let vals: Vec<u32> = std::iter::once(0u32).chain((0..32).map(|b| 1u32 << b)).chain([0xffff_ffff]).collect();
    for state in ["before HCE", "initialised"] {
        for &off in &offs {
            for &v in &vals {
                let mut d = Drv::new(Sys::new(DevCfg::default()), 1);
                if state == "initialised" {
                    d.init_hc().unwrap();
                    d.link_startup().unwrap();
                    d.setup_lists();
                    let _ = d.tur(0);
                }
                d.w(off, v);
                d.e.idle(1_000_000_000);
                let back = d.e.hci.mmio_read(d.e.t, off);
                s.push_str(&format!("{state} write {off:#05x} <- {v:#010x}: {} | reads {back:#x}\n", ids(&d)));
            }
        }
    }
    check("register", &s);
}

fn check(name: &str, s: &str) {
    let path = format!("{}/tests/golden/hci-fuzz-{name}.txt", env!("CARGO_MANIFEST_DIR"));
    if std::env::var_os("UFS_WRITE_GOLDEN").is_some() {
        std::fs::write(&path, s).unwrap();
    }
    let want = std::fs::read_to_string(&path).unwrap_or_else(|_| panic!("{path} (UFS_WRITE_GOLDEN=1 regenerates it)"));
    if want != s {
        let (a, b): (Vec<&str>, Vec<&str>) = (want.lines().collect(), s.lines().collect());
        let at = a.iter().zip(&b).position(|(x, y)| x != y).unwrap_or(a.len().min(b.len()));
        panic!("{name}: first difference at line {}:\nwant {:?}\ngot  {:?}", at + 1, a.get(at), b.get(at));
    }
}
