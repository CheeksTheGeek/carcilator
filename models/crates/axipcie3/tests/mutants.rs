// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Tests that close the survivors of the first mutation run of crates/axipcie3/src/chk.rs (docs/ref/axipcie3/mutation-report.md): each pins one
//! decision of the monitor that the fault-isolation traces did not reach.
use axipcie3::chk::{Ctl, MPort, MonCfg, Monitor, Snap, Violation};
use axipcie3::rules::Rule;

const P: u64 = 4000;
const T0: u64 = 1_000_000;

fn cfg() -> MonCfg {
    MonCfg { data_bytes: 16, period_ps: P, apertures: vec![(0x4000_0000, 0x4000_ffff)] }
}

fn base() -> Snap {
    Snap { sys_rst_n: true, axi_aresetn: true, axi_ctl_aresetn: true, msi_vector_width: 2, ..Default::default() }
}

fn run(snaps: Vec<Snap>) -> Vec<Violation> {
    let mut m = Monitor::new(cfg());
    for (k, mut s) in snaps.into_iter().enumerate() {
        s.t_ps = T0 + P * k as u64;
        m.step(&s);
    }
    m.violations
}

fn only(v: &[Violation], rule: Rule, t: u64) {
    assert!(!v.is_empty() && v.iter().all(|x| x.rule == rule), "want only {rule:?}, got {v:?}");
    assert_eq!(v[0].t_ps, t, "wrong picosecond: {v:?}");
}

fn has(v: &[Violation], rule: Rule, t: u64) -> bool {
    v.iter().any(|x| x.rule == rule && x.t_ps == t)
}

fn mw(addr: u64, len: u8, size: u8, burst: u8) -> Snap {
    Snap { m: MPort { aw_valid: true, aw_ready: true, aw_addr: addr, aw_len: len, aw_size: size, aw_burst: burst, ..Default::default() }, ..base() }
}

fn mr(addr: u64, len: u8, size: u8, burst: u8, valid: bool, ready: bool) -> Snap {
    Snap { m: MPort { ar_valid: valid, ar_ready: ready, ar_addr: addr, ar_len: len, ar_size: size, ar_burst: burst, ..Default::default() }, ..base() }
}

#[test]
fn handshake_needed_for_every_master_check() {
    // a bad burst offered without the handshake is not a violation on AW, AR or W; the handshake makes it one
    let aw = |v, r| Snap { m: MPort { aw_valid: v, aw_ready: r, aw_burst: 0, aw_size: 4, ..Default::default() }, ..base() };
    assert!(run(vec![aw(true, false), aw(false, true)]).is_empty());
    only(&run(vec![aw(true, true)]), Rule::MstBurst, T0);
    assert!(run(vec![mr(0, 0, 4, 0, true, false), mr(0, 0, 4, 0, false, true)]).is_empty());
    only(&run(vec![mr(0, 0, 4, 0, true, true)]), Rule::MstBurst, T0);
    let w = |v, r| Snap { m: MPort { w_valid: v, w_ready: r, w_strb: 0x0ff1, w_last: true, ..Default::default() }, ..base() };
    assert!(run(vec![w(true, false), w(false, true)]).is_empty());
    only(&run(vec![w(true, true)]), Rule::MstStrobe, T0);
}

fn ctl_write(addr: u32, data: u32) -> Snap {
    Snap { ctl: Ctl { aw_valid: true, aw_ready: true, aw_addr: addr, w_valid: true, w_ready: true, w_data: data, ..Default::default() }, ..base() }
}

fn ctl_read(addr: u32, data: u32, int_out: bool) -> Vec<Snap> {
    vec![
        Snap { ctl: Ctl { ar_valid: true, ar_ready: true, ar_addr: addr, ..Default::default() }, ..base() },
        Snap { ctl: Ctl { r_valid: true, r_ready: true, r_data: data, ..Default::default() }, interrupt_out: int_out, ..base() },
    ]
}

#[test]
fn interrupt_out_follows_decode_mask_and_global_disable() {
    let mask = |m| ctl_write(0x13c, m);
    // mask 0b11: a decode read of bit 20 (not masked in) does not demand interrupt_out; bit 0 does
    let mut t = vec![mask(0x3)];
    t.extend(ctl_read(0x138, 1 << 20, false));
    assert!(run(t).is_empty());
    let mut t = vec![mask(0x1)];
    t.extend(ctl_read(0x138, 1, false));
    only(&run(t), Rule::IntOut, T0 + 2 * P);
    // the value is what counts: bit 3 read while only bit 0 is unmasked
    let mut t = vec![mask(0x1)];
    t.extend(ctl_read(0x138, 0x8, false));
    assert!(run(t).is_empty());
    // the register is found at 0x138..0x13b, and nothing else is
    let mut t = vec![mask(0x1)];
    t.extend(ctl_read(0x13b, 1, false));
    only(&run(t), Rule::IntOut, T0 + 2 * P);
    for other in [0x13c, 0x134, 0x140] {
        let mut t = vec![mask(0x1)];
        t.extend(ctl_read(other, 1, false));
        assert!(run(t).is_empty(), "read of {other:#x}");
    }
    // interrupt_out high with mask 0 is a violation, with any mask bit set it is not, and global disable (bit 8 of 0x134) forbids it again
    only(&run(vec![Snap { interrupt_out: true, ..base() }]), Rule::IntOut, T0);
    assert!(run(vec![mask(0x8), Snap { interrupt_out: true, ..base() }]).is_empty());
    assert!(run(vec![mask(0x1), Snap { interrupt_out: true, ..base() }]).is_empty());
    only(&run(vec![mask(0x1), ctl_write(0x134, 0x100), Snap { interrupt_out: true, ..base() }]), Rule::IntOut, T0 + 2 * P);
    assert!(run(vec![mask(0x1), ctl_write(0x134, 0x100), ctl_write(0x134, 0), Snap { interrupt_out: true, ..base() }]).is_empty());
    // a read that arrives with Global Disable set does not demand it
    let mut t = vec![mask(0x1), ctl_write(0x134, 0x100)];
    t.extend(ctl_read(0x138, 1, false));
    assert!(run(t).is_empty());
}

#[test]
fn msi_vector_count_clamps_at_32() {
    let at = |width: u8, vec: u8| -> Vec<Snap> {
        (0..3).map(|k| Snap { msi_enable: true, msi_vector_width: width, msi_vector_num: vec, intx_msi_request: k == 1, intx_msi_grant: k == 2, ..base() }).collect()
    };
    assert!(run(at(5, 31)).is_empty());
    only(&run(at(6, 40)), Rule::MsiVector, T0 + P);
    assert!(run(at(7, 31)).is_empty());
    only(&run(at(7, 32)), Rule::MsiVector, T0 + P);
}

#[test]
fn ctl_reset_must_stay_low_while_sys_rst_n_is_low() {
    let t = vec![Snap { sys_rst_n: false, axi_ctl_aresetn: false, axi_aresetn: false, ..base() }, Snap { sys_rst_n: false, axi_ctl_aresetn: true, axi_aresetn: false, ..base() }];
    let v = run(t);
    assert!(has(&v, Rule::RstCtl, T0 + P), "{v:?}");
}

#[test]
fn boundary_arithmetic_of_the_4k_check() {
    // start at an even address, end on an odd byte: the page compare must not look at bit 0 (0x4, 1 DW, size 2: bytes 4..7)
    assert!(run(vec![mw(0x4, 0, 2, 1)]).is_empty());
    // an odd start address (byte beat): bit 0 of the start is not part of the page compare
    let v = run(vec![mw(0x5, 0, 0, 1)]);
    assert!(v.iter().all(|x| x.rule != Rule::MstBoundary), "{v:?}");
    // a byte-wide two-beat burst whose second byte is the first of the next page: crosses
    let v = run(vec![mw(0x0fff, 1, 0, 1)]);
    assert!(has(&v, Rule::MstBoundary, T0), "{v:?}");
    // two beats of 16 B from 0xff0 end at 0x1010: crosses; one beat ends at 0x1000: does not
    only(&run(vec![mw(0x0ff0, 1, 4, 1)]), Rule::MstBoundary, T0);
    assert!(run(vec![mw(0x0ff0, 0, 4, 1)]).is_empty());
    // the widest beat (size 7, 128 B): 0xf80 + 2 x 128 crosses, 0xf00 + 2 x 128 ends exactly at the boundary
    let v = run(vec![mw(0x0f80, 1, 7, 1)]);
    assert!(has(&v, Rule::MstBoundary, T0), "{v:?}");
    let v = run(vec![mw(0x0f00, 1, 7, 1)]);
    assert!(v.iter().all(|x| x.rule != Rule::MstBoundary), "{v:?}");
}
