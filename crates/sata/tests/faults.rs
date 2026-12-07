// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Fault isolation at the pins: every defect of the table in `sata::faults` runs on a full Session (OOB, link, transport, commands) and the checker
//! must report EXACTLY the rule of the defect and no other; the standard program without a defect must be clean and complete.
//! `SATA_WRITE_FAULTS=1` writes `tools/sata/faults.tsv`.

use sata::faults::*;

fn run_one(name: &str) {
    let f = FAULTS.iter().find(|f| f.name == name).unwrap();
    let mut s = Scn::new();
    (f.apply)(&mut s);
    let sess = s.run_traced(std::env::var("SATA_TRACE").as_deref() == Ok(name));
    if let Some(t) = &sess.tap.trace {
        for v in sess.tap.chk.violations.iter().take(12) {
            println!("V {} {} {}", v.t, v.rule.id(), v.msg);
        }
        let first = std::env::var("SATA_AT").ok().and_then(|x| x.parse().ok()).unwrap_or_else(|| sess.tap.chk.violations.first().map(|v| v.t).unwrap_or(0));
        for (tt, i, w) in t.iter().filter(|x| x.0 + 8_000_000 > first && x.0 < first + 2_000_000) {
            println!("{tt} {} {w}", if *i == 0 { "H2D" } else { "D2H" });
        }
    }
    let v = &sess.tap.chk.violations;
    let mut ids: Vec<&str> = v.iter().map(|x| x.rule.id()).collect();
    ids.sort_unstable();
    ids.dedup();
    assert_eq!(ids, vec![f.rule], "{name}: {:#?}", &v[..v.len().min(6)]);
}

macro_rules! fault_tests {
    ($($t:ident => $n:literal),* $(,)?) => { $( #[test] fn $t() { run_one($n); } )* };
}

fault_tests! {
    f_pm_ack_without_accept => "PmAckWithoutAccept", f_pm_before_signature => "PmBeforeSignature", f_slow_partial_exit => "SlowPartialExit",
    f_slow_slumber_exit => "SlowSlumberExit", f_wake_wrong_speed => "WakeAtWrongSpeed",
    f_burst_long => "BurstLong", f_reset_gap_long => "ResetGapLong", f_wake_gap_long => "WakeGapLong", f_five_bursts => "FiveBursts",
    f_active_after_reset => "ActiveAfterReset", f_align_too_soon => "AlignTooSoon", f_align_too_late => "AlignTooLate", f_cominit_late => "ComInitLate",
    f_d102_late => "D102Late", f_align_dwell_short => "AlignDwellShort", f_host_restarts_early => "HostRestartsEarly", f_speed_skipped => "SpeedSkipped",
    f_invalid_code => "InvalidCode", f_control_in_byte1 => "ControlInByte1", f_bad_crc => "BadCrc", f_frame_too_long => "FrameTooLong",
    f_single_align => "SingleAlign", f_align_late => "AlignLate", f_cont_after_one => "ContAfterOne", f_cont_at_startup => "ContAtStartup",
    f_sof_without_rrdy => "SofWithoutRrdy", f_sof_without_xrdy => "SofWithoutXrdy", f_data_in_idle => "DataInIdle", f_hold_not_answered => "HoldNotAnswered",
    f_no_crc_one_dword_fis => "NoCrcOneDwordFis", f_no_wtrm => "NoWtrm", f_status_always_ok => "StatusAlwaysOk", f_wtrm_after_status => "WtrmAfterStatus",
    f_escape_ignored => "EscapeIgnored", f_receiver_primitive_in_idle => "ReceiverPrimitiveInIdle", f_three_pmack => "ThreePmack",
    f_unknown_fis => "UnknownFis", f_short_register_fis => "ShortRegisterFis", f_reserved_bit_set => "ReservedBitSet", f_wrong_direction_fis => "WrongDirectionFis",
    f_pm_port_set => "PmPortSet", f_data_fis_too_big => "DataFisTooBig", f_offset_not_aligned => "OffsetNotAligned", f_bist_flags_conflict => "BistFlagsConflict",
    f_auto_activate_unasked => "AutoActivateUnasked", f_offset_unasked => "OffsetUnasked", f_data_without_context => "DataWithoutContext",
    f_pio_count_wrong => "PioCountWrong", f_fis_in_data_phase => "FisInDataPhase", f_command_while_busy => "CommandWhileBusy",
    f_crc_error_status_wrong => "CrcErrorStatusWrong", f_non_data_no_interrupt => "NonDataNoInterrupt", f_pio_in_no_interrupt => "PioInNoInterrupt",
    f_dma_in_no_interrupt => "DmaInNoInterrupt", f_dma_out_no_interrupt => "DmaOutNoInterrupt", f_ncq_ack_interrupt => "NcqAckInterrupt",
    f_ncq_tag_reused => "NcqTagReused", f_ncq_setup_wrong_buffer => "NcqSetupWrongBuffer", f_ncq_status_stray_tag => "NcqStatusStrayTag",
    f_ncq_read_auto_activate => "NcqReadAutoActivate", f_ncq_setup_zero_count => "NcqSetupZeroCount",
    f_ncq_no_log_read => "NcqNoLogRead", f_signature_wrong => "SignatureWrong", f_id_word76_bit0 => "IdWord76Bit0", f_id_queue_depth32 => "IdQueueDepth32",
    f_id_major_revision => "IdMajorRevision", f_id_udma_modes => "IdUdmaModes", f_id_hardware_config => "IdHardwareConfig",
    f_devslp_too_short => "DevslpTooShort", f_host_wake_in_devslp => "HostWakeInDevslp", f_cont_after_pmnak => "ContAfterPmnak",
    f_pio_out_first_irq => "PioOutFirstIrq", f_signature_before_clear => "SignatureBeforeClear", f_packet_count_wrong => "PacketCountWrong",
    f_host_link_in_devslp => "HostLinkInDevslp", f_devslp_exit_late => "DevslpExitLate", f_devslp_not_enabled => "DevslpNotEnabled", f_devslp_deaf => "DevslpDeaf",
    f_devslp_reduced_return => "DevslpReducedReturn", f_devsleep_word_clear => "DevsleepWordClear", f_devsleep_enable_unsupported => "DevsleepEnableUnsupported",
    f_devsleep_reduced_no_support => "DevsleepReducedNoSupport",
    f_id_enabled_not_supported => "IdEnabledNotSupported", f_set_features_bad_count => "SetFeaturesBadCount", f_id_speed_wrong => "IdSpeedWrong",
}

#[test]
fn the_fault_table_has_unique_names_and_known_rules() {
    let mut names: Vec<&str> = FAULTS.iter().map(|f| f.name).collect();
    names.sort_unstable();
    let n = names.len();
    names.dedup();
    assert_eq!(names.len(), n);
    let rules: Vec<&str> = sata::rules::Rule::ALL.iter().map(|r| r.id()).collect();
    for f in FAULTS {
        assert!(rules.contains(&f.rule), "{} names {}", f.name, f.rule);
    }
    // every fault of the table has a test above
    let src = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/faults.rs")).unwrap();
    for f in FAULTS {
        assert!(src.contains(&format!("\"{}\"", f.name)), "{} has no test", f.name);
    }
    if std::env::var_os("SATA_WRITE_FAULTS").is_some() {
        let mut t = String::from("# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.\n# Generated by crates/sata/tests/faults.rs (SATA_WRITE_FAULTS=1). name <TAB> rule <TAB> side. The partner of the Carcilator runs +SATA_FAULT=<name> and the checker must report exactly <rule>.\n");
        for f in FAULTS {
            t.push_str(&format!("{}\t{}\t{}\n", f.name, f.rule, f.side));
        }
        std::fs::write(concat!(env!("CARGO_MANIFEST_DIR"), "/../../tools/sata/faults.tsv"), t).unwrap();
    }
}

/// The sweep seeds (`+SATA_SEED=1..20` of tools/sata/run_all.sh) vary the HOLD / FIFO pressure patterns: the HOLD defects fire exactly their rule at each.
/// (All faults at all seeds are proven end to end by `FAULT_SWEEP=1 tools/sata/run_all.sh`; a Session run of every one takes too long for a unit test.)
#[test]
fn the_hold_defects_fire_exactly_their_rule_at_all_twenty_sweep_seeds() {
    for f in FAULTS.iter().filter(|f| f.rule == "SATA-L4") {
        for seed in 1..=20u32 {
            let mut s = Scn::new();
            s.seed = seed;
            (f.apply)(&mut s);
            let sess = s.run();
            let mut ids: Vec<&str> = sess.tap.chk.violations.iter().map(|x| x.rule.id()).collect();
            ids.sort_unstable();
            ids.dedup();
            assert_eq!(ids, vec![f.rule], "{} seed {seed}", f.name);
        }
    }
}

#[test]
fn the_standard_program_is_clean_and_complete() {
    let s = Scn::new().run();
    assert!(s.tap.chk.violations.is_empty(), "{:#?}", &s.tap.chk.violations[..s.tap.chk.violations.len().min(6)]);
    let mut s = s;
    let h = s.host.host_mut().unwrap();
    assert_eq!(h.stats.completed, 8, "{}", h.debug_state());
    assert_eq!(h.stats.ncq_completed, 6);
    assert!(s.tap.chk.frames > 50);
}

/// The defect-free twins of the system level faults added with DEVSLP, E8, C3, C11 and C13: the same scenario without the defect is clean AND completes its
/// commands, so each fault above is caught by its rule because of the defect and not because of the scenario.
#[test]
fn the_defect_free_twins_of_the_new_faults_are_clean_and_complete() {
    use sata::host::Cmd;
    let mut cdb = [0u8; 12];
    cdb[0] = 0x12;
    cdb[4] = 36;
    let ds_cmds = || vec![Cmd::Identify, Cmd::SetFeatures { feat: 0x10, code: 9 }, Cmd::Flush];
    let twins: Vec<(&str, Scn, u64)> = vec![
        ("DevslpTooShort", { let mut s = Scn::new(); s.devslp = Some(10_000_000_000); s.devslp_tail = 40_000_000_000; s.cmds = Some(ds_cmds()); s.run_ps = 6_000_000_000; s }, 3),
        ("HostWakeInDevslp", { let mut s = Scn::new(); s.devslp = Some(20_000_000_000); s.devslp_tail = 30_000_000_000; s.cmds = Some(ds_cmds()); s.run_ps = 6_000_000_000; s }, 3),
        ("HostLinkInDevslp", { let mut s = Scn::new(); s.devslp = Some(12_000_000_000); s.devslp_tail = 30_000_000_000; s.cmds = Some(ds_cmds()); s.run_ps = 6_000_000_000; s }, 3),
        ("DevslpExitLate", { let mut s = Scn::new(); s.devslp = Some(12_000_000_000); s.devslp_tail = 32_000_000_000; s.cmds = Some(ds_cmds()); s.run_ps = 6_000_000_000; s }, 3),
        ("DevslpNotEnabled", { let mut s = Scn::new(); s.devslp = Some(12_000_000_000); s.devslp_tail = 30_000_000_000; s.cmds = Some(vec![Cmd::Identify, Cmd::Flush]); s.run_ps = 6_000_000_000; s }, 2),
        ("DevslpReducedReturn", { let mut s = Scn::new(); s.dev.devsleep_reduced = true; s.dphy.devsleep_reduced = true; s.hphy.devsleep_reduced = true; s.pm = true; s.devslp = Some(12_000_000_000); s.devslp_tail = 35_000_000_000; s.cmds = Some(ds_cmds()); s.run_ps = 6_000_000_000; s }, 3),
        ("DevsleepWordClear", { let mut s = Scn::new(); s.cmds = Some(vec![Cmd::Identify, Cmd::SetFeatures { feat: 0x10, code: 9 }, Cmd::Identify]); s }, 3),
        ("DevsleepEnableUnsupported", { let mut s = Scn::new(); s.dev.devsleep = false; s.cmds = Some(vec![Cmd::Identify, Cmd::SetFeatures { feat: 0x10, code: 9 }, Cmd::Flush]); s }, 3),
        ("DevsleepReducedNoSupport", { let mut s = Scn::new(); s.dev.devsleep = false; s.cmds = Some(vec![Cmd::Identify]); s }, 1),
        ("ContAfterPmnak", { let mut s = Scn::new(); s.dev.link.pm_enabled = false; s.dev.link.cont = true; s.pm = true; s.cmds = Some(vec![Cmd::Flush]); s.run_ps = 6_000_000_000; s }, 1),
        ("PioOutFirstIrq", { let mut s = Scn::new(); s.cmds = Some(vec![Cmd::WritePio { lba: 0, data: vec![0x5A; 1024] }]); s }, 1),
        ("SignatureBeforeClear", { let mut s = Scn::new(); s.cmds = Some(vec![Cmd::Flush, Cmd::SoftReset, Cmd::Flush]); s }, 2),
        ("PacketCountWrong", { let mut s = Scn::new(); s.dev.packet = true; s.cmds = Some(vec![Cmd::Packet { cdb, len: 36 }]); s }, 1),
    ];
    for (name, scn, want) in twins {
        let mut s = scn.run();
        let h = s.host.host_mut().unwrap();
        assert_eq!(h.stats.completed, want, "{name}: {}", h.debug_state());
        assert!(s.tap.chk.violations.is_empty(), "{name}: {:#?}", &s.tap.chk.violations[..s.tap.chk.violations.len().min(6)]);
    }
}
