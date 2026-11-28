// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Each `DevFaults` knob of the device model, run through host <-> device on the checked line: the checker must report exactly the rule
//! the knob is documented to break (and the clean device none).

use usb::Rule;
use usb::desc::{Setup, dtype};
use usb::device::{DevFaults, Device};
use usb::host::{Host, HostCfg};
use usb::link::{DevKind, LineBus, block_on};

fn run(f: DevFaults) -> Vec<Rule> {
    let mut dev = Device::bulk_loopback(false);
    dev.faults = f;
    let bus = LineBus::new(dev, DevKind::Fs);
    let cfg = HostCfg { hs_capable: false, retries: 1, nak_limit: 20, ..Default::default() };
    let mut host = Host::new(bus, cfg);
    // errors of the host program are expected for some knobs; the checker's verdict is what is compared
    let _ = block_on(async {
        host.enumerate(5).await?;
        host.control(Setup::get_descriptor(dtype::DEVICE, 0, 8), &[]).await?;
        host.bulk_out(1, &[1, 2, 3, 4, 5]).await?;
        host.bulk_in(1, 5).await?;
        host.bulk_out(1, &[6, 7]).await?;
        host.bulk_in(1, 2).await
    });
    host.bus.wire.chk.finish(host.bus.wire.t + 50_000_000_000);
    host.bus.wire.chk.rules()
}

#[test]
fn the_clean_device_raises_nothing() {
    assert_eq!(run(DevFaults::default()), vec![]);
}

#[test]
fn every_device_fault_knob_is_caught_by_its_own_rule() {
    let cases: Vec<(&str, DevFaults, Rule)> = vec![
        ("bad_crc_in", DevFaults { bad_crc_in: true, ..Default::default() }, Rule::Crc16),
        ("stuck_toggle", DevFaults { stuck_toggle: true, ..Default::default() }, Rule::DataToggle),
        ("no_handshake", DevFaults { no_handshake: true, ..Default::default() }, Rule::MissingHandshake),
        ("bad_pid_check", DevFaults { bad_pid_check: true, ..Default::default() }, Rule::PidCheck),
        ("response_delay_bits", DevFaults { response_delay_bits: Some(12.0), ..Default::default() }, Rule::IpdResponse),
        ("total_length_error", DevFaults { total_length_error: 1, ..Default::default() }, Rule::ConfigTotalLength),
        ("extra_descriptor_bytes", DevFaults { extra_descriptor_bytes: 4, ..Default::default() }, Rule::GetDescriptorLength),
        ("bad_status_stage", DevFaults { bad_status_stage: true, ..Default::default() }, Rule::StatusStage),
    ];
    let mut bad = Vec::new();
    for (name, f, rule) in cases {
        let got = run(f);
        if got != vec![rule] {
            bad.push(format!("{name}: expected [{}] got {:?}", rule.id(), got.iter().map(|r| r.id()).collect::<Vec<_>>()));
        }
    }
    assert!(bad.is_empty(), "{}", bad.join("; "));
}
