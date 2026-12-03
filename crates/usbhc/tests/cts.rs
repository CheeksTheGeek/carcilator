// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The xHCI Compliance Test Specification (revision 1.21) mapped test by test: each TD is a driver-visible rule (`rule`), an exercised
//! run or unit test (`test`: a test function of this crate, or a counter the Carcilator gate requires positive), or not applicable
//! with the reason (`not`). `docs/ref/usbhc/cts.md` is generated from this table; the gate checks that every TD of the specification's
//! table of contents is listed, every named rule exists and every named test function exists. `USBHC_WRITE_CATALOGUE=1` regenerates.

use std::collections::BTreeSet;

struct Row(&'static str, &'static str, &'static str, &'static str);

const R: &str = "rule";
const T: &str = "test";
const N: &str = "not";

#[rustfmt::skip]
const TABLE: &[Row] = &[
    Row("1.01", "PCI Configuration Register Test", N, "PCI configuration space belongs to the PCIe shell (pcie4-carc / xdma-carc), not to the xHC register model"),
    Row("1.02", "Capability Register Test", R, "XHCI-V10 XHCI-V11; test register_defaults_after_reset (reserved-bit checks of HCCPARAMS2 are not made)"),
    Row("1.03", "Register Default Value Test", T, "register_defaults_after_reset"),
    Row("1.04", "Command and Status Registers Test", T, "register_access_types"),
    Row("1.05", "Extended Capabilities Registers Test", T, "extended_capabilities_and_bios_handoff"),
    Row("1.06", "PORTPMSC Register Test", R, "XHCI-L3 XHCI-L4 XHCI-L6 XHCI-L8; test a_correct_extended_session_raises_nothing_for_20_seeds_on_every_device (PORTPMSC and PORTHLPMC are written and the controller's behaviour read back)"),
    Row("1.07", "FLADJ Register Test", N, "FLADJ is a PCI configuration register (see 1.01)"),
    Row("1.08", "PORTLI Register Test", N, "PORTLI reads 0: no link error counters are modelled"),
    Row("1.09", "Protocol Speed ID Test", T, "extended_capabilities_and_bios_handoff (the SuperSpeed PSI dwords)"),
    Row("1.10", "Extended Property Test", N, "optional Get / Set Extended Property: the model answers TRB Error (optional_and_invalid_commands_answer_trb_error)"),
    Row("2.01", "Command and Event Ring Test", R, "XHCI-R7 XHCI-R9 XHCI-R10 XHCI-T1 XHCI-V1 XHCI-V3; run: every Carcilator run"),
    Row("2.02", "Interrupter Test", R, "XHCI-R6; run: tools/usbhc/run_all.sh IRQ run (counter irqs)"),
    Row("2.03", "Command Ring Control Register Test", R, "XHCI-R5 XHCI-C13"),
    Row("2.04", "Command Ring Stop Test", T, "command_ring_wraps_and_aborts; run counter cmd_stops"),
    Row("2.05", "Command Ring Abort Test", T, "command_ring_wraps_and_aborts"),
    Row("2.06", "Event Ring Size Change Test", N, "the ERST is read once per ERSTBA write: resizing a running ring is not modelled"),
    Row("2.07", "Event Ring Full Test", T, "event_ring_full_is_reported_and_clears"),
    Row("2.08", "Transfer Ring Test", R, "XHCI-T1 XHCI-T3 XHCI-T4 XHCI-T5 XHCI-T6 XHCI-T7 XHCI-T8; run counters bulk_out bulk_in control"),
    Row("2.09", "Secondary Event Ring Test", N, "the model routes events by Interrupter Target but no driver or negative uses interrupter 1 and up"),
    Row("2.10", "Event Data TRB Test", N, "the model executes Event Data TRBs; the driver never queues one (no run, no negative)"),
    Row("2.11", "Command Ring Link TRB Test", T, "command_ring_wraps_and_aborts"),
    Row("2.12", "Transfer Ring Link TRB Test", R, "XHCI-T2; test short_packet_and_ring_wrap"),
    Row("2.13", "Test Removed", N, "removed from the specification"),
    Row("2.14", "Test Removed", N, "removed from the specification"),
    Row("2.15", "Interrupt Blocking Test", R, "XHCI-E1 XHCI-V15; test a_correct_extended_session_raises_nothing_for_20_seeds_on_every_device (an OUT TD with IOC and BEI, then one without)"),
    Row("2.16", "Partial TD", N, "partial TDs (a TD whose TRBs are not all queued) are never processed: the model waits for the whole TD"),
    Row("2.17", "EOB Test", N, "USB 3 bursts / End of Burst are not modelled (protocol-level USB 3 backend)"),
    Row("2.18", "Isoch Error Completion Test", N, "needs isochronous error injection on the device"),
    Row("2.19", "PID Mismatch Test", N, "needs a device that sends the wrong PID"),
    Row("2.20", "Evaluate Next TRB Test", R, "XHCI-E2; test a_correct_extended_session_raises_nothing_for_20_seeds_on_every_device (an IN TD whose Normal TRB has ENT and is chained to an Event Data TRB)"),
    Row("2.21", "Short Packet PAE Test", R, "XHCI-V17; test a_correct_extended_session_raises_nothing_for_20_seeds_on_every_device (the Short Packet event and the Event Data event behind it, HCCPARAMS1.PAE = 1)"),
    Row("2.22", "Stopped-Short Packet Test", N, "Stopped - Length Invalid and Stopped - Short Packet are not generated: a stopped TD has transferred nothing, the completion code is Stopped (see 5.18)"),
    Row("2.23", "U3 Entry Capability Test", N, "HCCPARAMS2.U3C = 0: the model completes a U3 entry at once and always reports PLC"),
    Row("3.01", "SuperSpeed Device Attach and Detach Test", T, "port_attach_detach_disable_and_warm_reset"),
    Row("3.02", "USB 2.0 Device Attach and Detach Test", T, "port_attach_detach_disable_and_warm_reset"),
    Row("3.03", "Port Power Test", N, "HCCPARAMS1.PPC = 0: ports are always powered"),
    Row("3.04", "SuperSpeed Port Disable Test", T, "port_attach_detach_disable_and_warm_reset"),
    Row("3.05", "USB 2.0 Port Disable Test", T, "port_attach_detach_disable_and_warm_reset"),
    Row("3.06", "SuperSpeed Port Warm Reset Test", T, "port_attach_detach_disable_and_warm_reset"),
    Row("3.07", "SuperSpeed Port Suspend and Resume Test", R, "XHCI-L1 XHCI-L2 XHCI-L5 XHCI-V14; test a_correct_extended_session_raises_nothing_for_20_seeds_on_every_device (endpoints stopped with SP, PLS = U3, resume, endpoints restarted)"),
    Row("3.08", "USB 2.0 Port Suspend and Resume Test", R, "XHCI-L1 XHCI-L2 XHCI-L5 XHCI-V14; test a_correct_extended_session_raises_nothing_for_20_seeds_on_every_device (full- and high-speed devices)"),
    Row("3.09", "SuperSpeed Port Remote Wakeup Test", N, "remote wakeup is not modelled"),
    Row("3.10", "USB 2.0 Port Remote Wakeup Test", N, "remote wakeup is not modelled by the controller (the usb crate's device and UTMI link model it)"),
    Row("3.11", "USB2 Hardware LPM Test", R, "XHCI-L4 XHCI-L6 XHCI-L7 XHCI-L8 XHCI-V19; test a_correct_extended_session_raises_nothing_for_20_seeds_on_every_device (a software L1 request, then Hardware LPM entry after the L1 Timeout and exit on activity)"),
    Row("3.12", "PORTSC Register Test", R, "XHCI-P1; test port_attach_detach_disable_and_warm_reset"),
    Row("3.13", "U1/U2 Test", R, "XHCI-L3; test a_correct_extended_session_raises_nothing_for_20_seeds_on_every_device (U1 Timeout and U2 Timeout of a SuperSpeed port: entry after the idle time, exit on activity)"),
    Row("3.14", "Integrated Hub Test", N, "no hub model behind the root ports"),
    Row("3.15", "Overcurrent Test", N, "overcurrent inputs do not exist in the model"),
    Row("3.16", "Hot Port Reset Test", T, "super_speed_enumerates_and_loops_back (port reset of an enabled SuperSpeed port is a Hot Reset)"),
    Row("3.17", "Field Test", N, "a field test with real devices"),
    Row("4.01", "Enable and Disable Slot Command Test", R, "XHCI-C9 XHCI-D2 XHCI-V5"),
    Row("4.02", "Address Device Command Test", R, "XHCI-C1 XHCI-C6 XHCI-C7 XHCI-C8 XHCI-P2 XHCI-V6"),
    Row("4.03", "Configure Endpoint Command Test", R, "XHCI-C2 XHCI-C3 XHCI-C4 XHCI-C5 XHCI-C12 XHCI-V7"),
    Row("4.04", "Evaluate Context Command Test", R, "XHCI-C7; run: full-speed enumeration evaluates the EP0 Max Packet Size"),
    Row("4.05", "Reset Endpoint Command Test", R, "XHCI-C10 XHCI-V8; run counter recoveries"),
    Row("4.06", "Stop Endpoint Command Test", R, "XHCI-V16; run counter stops"),
    Row("4.07", "Set TR Dequeue Pointer Command Test", R, "XHCI-C11; run counter recoveries"),
    Row("4.08", "Reset Device Command Test", T, "run counter resets (tools/usbhc/run_all.sh)"),
    Row("4.09", "Negotiate Bandwidth Command Test", N, "optional command: answers TRB Error (optional_and_invalid_commands_answer_trb_error)"),
    Row("4.10", "Set Latency Tolerance Value Command Test", N, "optional command: answers TRB Error"),
    Row("4.11", "Get Port Bandwidth Command Test", N, "optional command: answers TRB Error"),
    Row("4.12", "Force Header Command Test", N, "optional command: answers TRB Error"),
    Row("4.13", "Disable Slot Test", R, "XHCI-C9; run: every session ends with Disable Slot"),
    Row("4.14", "Secondary Bandwidth Domain Test", N, "no bandwidth management (the hub topology of 4.3.7 is modelled, its bandwidth domains are not)"),
    Row("4.15", "Force Stopped Event Test", N, "needs Force Event"),
    Row("4.16", "Invalid Command Test", T, "optional_and_invalid_commands_answer_trb_error"),
    Row("4.17", "Set TR Dequeue Pointer - Streams", N, "Set TR Dequeue Pointer for a stream is not issued by the driver: the Stream Context's dequeue pointer is read back after each TD (XHCI-V12)"),
    Row("4.18", "Stream Array Bounds Checking", R, "XHCI-S3 XHCI-S4; test a_correct_extended_session_raises_nothing_for_20_seeds_on_every_device (Stream IDs 0, 65535 and beyond the array, Stream Context Types)"),
    Row("4.19", "Configure All Endpoints Test", N, "the loopback device has 3 - 5 endpoints, never 30"),
    Row("4.20", "Slot Speed Test", R, "XHCI-C7 XHCI-V6 (the slot speed follows the port speed; full, high and super speed runs)"),
    Row("5.01", "Control Loopback Test", T, "run counter control (tools/usbhc/run_all.sh)"),
    Row("5.02", "Bulk Loopback Tests", T, "run counters bulk_out bulk_in; init_enumerate_loopback_fs"),
    Row("5.03", "Interrupt Loopback Test", T, "run counter interrupt; interrupt_and_control_out"),
    Row("5.04", "Isochronous Loopback Test", T, "run counters iso_out iso_in"),
    Row("5.05", "Control Loopback behind High Speed Hub Test", R, "XHCI-H1 XHCI-H3 XHCI-H4 XHCI-V13; test a_correct_extended_session_raises_nothing_for_20_seeds_on_every_device (control transfers to a full-speed function behind a High-speed hub, Route String 1)"),
    Row("5.06", "Bulk Loopback behind High Speed Hub Test", R, "XHCI-H3; test a_correct_extended_session_raises_nothing_for_20_seeds_on_every_device (a bulk loopback through the hub)"),
    Row("5.07", "Interrupt Loopback behind High Speed Hub Test", N, "the interrupt endpoint of the function behind the hub is not exercised (the hub flow loops bulk data back)"),
    Row("5.08", "Isochronous Loopback behind High Speed Hub Test", N, "isochronous transfers through the hub are not exercised"),
    Row("5.09", "Short Packet Test", R, "XHCI-V9; test short_packet_and_ring_wrap"),
    Row("5.10", "Stall Error Test", R, "XHCI-V8; test stall_halts_the_endpoint_and_recovery_works"),
    Row("5.11", "USB Transaction Error Test", N, "needs transaction error injection on the bus"),
    Row("5.12", "Babble Detected Error Test", N, "needs babble injection"),
    Row("5.13", "Bulk Stream Protocol Test", R, "XHCI-S1 XHCI-S2 XHCI-S3 XHCI-S4 XHCI-V12; test a_correct_extended_session_raises_nothing_for_20_seeds_on_every_device (a linear Primary Stream Array and a primary array with Secondary Stream Arrays, data looped back on each stream)"),
    Row("5.14", "Immediate Data Transfer Test", R, "XHCI-T6 (Setup Stage IDT); IDT in Data Stage TRBs is executed by the model but not queued by the driver"),
    Row("5.15", "Device Notification Test", N, "device notifications are not modelled"),
    Row("5.16", "Interrupt Interval Test", R, "XHCI-I1 XHCI-I2 XHCI-V18; test a_correct_extended_session_raises_nothing_for_20_seeds_on_every_device (three interrupt IN transfers one service interval apart)"),
    Row("5.17", "Isochronous Interval Test", N, "isochronous scheduling by Frame ID / interval is not modelled"),
    Row("5.18", "Stopped Transfer Event Test", R, "XHCI-V16; test a_correct_extended_session_raises_nothing_for_20_seeds_on_every_device (Stop Endpoint on an IN TD the device NAKs: the Stopped event, then the restarted TD completes)"),
    Row("5.19", "Mixed Traffic Test", T, "two_devices_two_slots; the session mixes control, bulk, interrupt and isochronous"),
    Row("5.23", "CErr Retries Test", N, "needs error injection on the bus; retries are the usb crate host model's"),
    Row("5.24", "Packets Pending Analyzer Test", N, "needs a USB 3 bus analyzer"),
    Row("5.25", "SetAddress Test", R, "XHCI-T9"),
    Row("5.26", "Ping Test", N, "needs a bus analyzer (the usb crate's checker covers PING at the packet level)"),
    Row("5.27", "Resume LFPS Test", N, "needs a USB 3 bus analyzer"),
    Row("5.28", "Isochronous Analyzer Test", N, "needs a bus analyzer"),
    Row("5.29", "Interrupt on Short Packet with no IOC Test", N, "ISP without IOC is executed by the model (short-packet event rules) but never queued by the driver"),
    Row("5.30", "Force Link PM Accept Analyzer Test", N, "needs a USB 3 bus analyzer"),
    Row("6.01", "Bus Traffic Analyzer Test", N, "needs a bus analyzer"),
    Row("6.02", "HCRST Analyzer Test", N, "needs a bus analyzer"),
];

fn spec_ids() -> Option<BTreeSet<String>> {
    let s = std::fs::read_to_string("/mnt/ssd/carc-models-specs/usbhc/xHCI-ComplianceTestSpec-r1_21_CLEAN.txt").ok()?;
    let mut out = BTreeSet::new();
    for l in s.lines() {
        let t = l.trim_start();
        let Some(r) = t.strip_prefix("TD") else { continue };
        let r = r.trim_start_matches(['.', ' ']);
        let b = r.as_bytes();
        if b.len() > 5 && b[0].is_ascii_digit() && b[1] == b'.' && b[2].is_ascii_digit() && b[3].is_ascii_digit() && b[4] == b' ' && b[5].is_ascii_uppercase() {
            out.insert(r[..4].to_string());
        }
    }
    Some(out)
}

fn render() -> String {
    let mut s = String::from("<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->\n# xHCI compliance test specification mapping\n\nGenerated from `crates/usbhc/tests/cts.rs` (`USBHC_WRITE_CATALOGUE=1`). Source: xHCI Compliance Test Specification revision 1.21 (the test descriptions TD 1.01 - TD 6.02 of its table of contents). `rule`: a driver-visible rule of `docs/ref/usbhc/rules.md` checks what the test checks (the exact negatives are `tests/xhci_rules.rs`); `test`: exercised by the named unit test or run counter; `not`: not checkable here, with the reason.\n\n| TD | Title | Disposition | Rules / tests / reason |\n|----|-------|-------------|------------------------|\n");
    for Row(id, title, kind, what) in TABLE {
        s.push_str(&format!("| {id} | {title} | {kind} | {what} |\n"));
    }
    let n = |k: &str| TABLE.iter().filter(|r| r.2 == k).count();
    s.push_str(&format!("\n{} tests: {} checked by rules, {} exercised by tests or runs, {} not checkable (reasons above).\n", TABLE.len(), n(R), n(T), n(N)));
    s
}

#[test]
fn the_table_lists_every_test_description_of_the_specification() {
    let ids: BTreeSet<String> = TABLE.iter().map(|r| r.0.to_string()).collect();
    assert_eq!(ids.len(), TABLE.len(), "duplicate rows");
    match spec_ids() {
        Some(spec) => {
            assert!(spec.len() > 90, "the spec scan found only {} TDs", spec.len());
            let missing: Vec<_> = spec.difference(&ids).collect();
            let extra: Vec<_> = ids.difference(&spec).collect();
            assert!(missing.is_empty() && extra.is_empty(), "missing {missing:?}, not in the specification {extra:?}");
        }
        None => eprintln!("cts: specification text not available; skipping the completeness check"),
    }
}

#[test]
fn every_named_rule_and_test_exists() {
    let rules: BTreeSet<&str> = usbhc::xhci::checker::Rule::ALL.iter().map(|r| r.id()).collect();
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/tests");
    let mut src = String::new();
    for e in std::fs::read_dir(dir).unwrap() {
        src.push_str(&std::fs::read_to_string(e.unwrap().path()).unwrap_or_default());
    }
    let tools = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../tools/usbhc/run_all.sh")).unwrap_or_default();
    for Row(id, _, kind, what) in TABLE {
        if *kind == N {
            continue;
        }
        let mut named = 0;
        for w in what.split(|c: char| !(c.is_alphanumeric() || c == '-' || c == '_')) {
            if let Some(r) = w.strip_prefix("XHCI-") {
                assert!(rules.contains(w), "TD {id}: unknown rule XHCI-{r}");
                named += 1;
            } else if !["cmd_stops", "iso_out", "iso_in", "bulk_out", "bulk_in"].contains(&w) && w.contains('_') && w.chars().all(|c| c.is_lowercase() || c == '_' || c.is_ascii_digit()) && w.len() > 8 {
                assert!(src.contains(&format!("fn {w}")), "TD {id}: no test function {w}");
                named += 1;
            }
        }
        // run counters named in the text must exist in the gate's counter lists
        if what.contains("run counter") {
            for c in ["cmd_stops", "recoveries", "stops", "resets", "control", "bulk_out", "bulk_in", "interrupt", "iso_out", "iso_in", "irqs"] {
                if what.contains(c) {
                    assert!(tools.contains(c), "TD {id}: run counter {c} is not in run_all.sh");
                }
            }
            named += 1;
        }
        assert!(named > 0, "TD {id}: a {kind} row must name a rule, a test function or a run counter");
    }
}

#[test]
fn the_catalogue_file_matches_the_table() {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../docs/ref/usbhc/cts.md");
    let want = render();
    if std::env::var_os("USBHC_WRITE_CATALOGUE").is_some() {
        std::fs::write(path, &want).unwrap();
    }
    assert_eq!(std::fs::read_to_string(path).expect("docs/ref/usbhc/cts.md (USBHC_WRITE_CATALOGUE=1 regenerates it)"), want);
}
