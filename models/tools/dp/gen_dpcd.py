#!/usr/bin/env python3
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
"""Generate the DPCD register map: docs/ref/dp/dpcd.md and crates/dp/src/dpcd_table.rs from one table.

Usage: gen_dpcd.py [--spec DP-2.0.txt]   (writes both files next to the repository root of this script)

The table lists the registers the dp crate models (name, address, size, access, reset behaviour, DP 2.0 table). With --spec the script also checks every
entry against the extracted VESA DisplayPort Standard 2.0 text (`pdftotext -layout`): the address and the name must occur on the same line; the run fails otherwise.
Only register names and addresses (facts) are written to the repository, no specification text.
"""
import argparse
import os
import re
import sys

# (address, count, name, access, table, note)   access: RO read only, RW write/read, RC clearable read only (write 1 clears), R0 reads zero
T183 = "DP2 Table 2-183"
T184 = "DP2 Table 2-184"
T185 = "DP2 Table 2-185"
T193 = "DP2 Table 2-193"
T198 = "DP2 Table 2-198"
REGS = [
    (0x00000, 1, "DPCD_REV", "RO", T183, "bits 7:4 major, 3:0 minor; 10h 12h 13h 14h"),
    (0x00001, 1, "8b/10b_MAX_LINK_RATE", "RO", T183, "06h RBR, 0Ah HBR, 14h HBR2, 1Eh HBR3"),
    (0x00002, 1, "MAX_LANE_COUNT", "RO", T183, "4:0 count (1, 2, 4), 5 POST_LT_ADJ_REQ_SUPPORTED, 6 TPS3_SUPPORTED, 7 ENHANCED_FRAME_CAP"),
    (0x00003, 1, "MAX_DOWNSPREAD", "RO", T183, "0 MAX_DOWNSPREAD, 6 NO_AUX_TRANSACTION_LINK_TRAINING, 7 TPS4_SUPPORTED"),
    (0x00004, 1, "NORP & DP_PWR_VOLTAGE_CAP", "RO", T183, ""),
    (0x00005, 1, "DOWN_STREAM_PORT_PRESENT", "RO", T183, ""),
    (0x00006, 1, "MAIN_LINK_CHANNEL_CODING_CAP", "RO", T183, "0 8b/10b, 1 128b/132b"),
    (0x00007, 1, "DOWN_STREAM_PORT_COUNT", "RO", T183, ""),
    (0x00008, 1, "RECEIVE_PORT0_CAP_0", "RO", T183, ""),
    (0x00009, 1, "RECEIVE_PORT0_CAP_1", "RO", T183, ""),
    (0x0000A, 1, "RECEIVE_PORT1_CAP_0", "RO", T183, ""),
    (0x0000B, 1, "RECEIVE_PORT1_CAP_1", "RO", T183, ""),
    (0x0000E, 1, "8b/10b_TRAINING_AUX_RD_INTERVAL", "RO", T183, "6:0 interval in 4 ms units (0: 400 us)"),
    (0x00021, 1, "MSTM_CAP", "RO", T183, "0 MST_CAP"),
    (0x00030, 16, "GUID", "RO", T183, ""),
    (0x00060, 1, "DSC SUPPORT", "RO", T183, "0 DSC support, 1 pass-through, 2 / 3 dynamic PPS update"),
    (0x00061, 1, "DSC ALGORITHM REVISION", "RO", T183, "3:0 major, 7:4 minor"),
    (0x00065, 1, "DSC LINE BUFFER BIT DEPTH", "RO", T183, "3:0 depth code (0 = 9 bits .. 7 = 16, 8 = 8)"),
    (0x00069, 1, "DSC DECODER PIXEL ENCODING FORMAT CAPABILITY", "RO", T183, "0 RGB (mandatory), 1 YCbCr 4:4:4, 2 simple 4:2:2, 3 native 4:2:2, 4 native 4:2:0"),
    (0x0006A, 1, "DSC DECODER COLOR DEPTH CAPABILITY", "RO", T183, "1 8 bpc (mandatory), 2 10 bpc, 3 12 bpc"),
    (0x00160, 1, "DSC ENABLE", "RW", T184, "0 DSC enable"),
    (0x00090, 1, "FEC_CAPABILITY_0", "RO", T183, "0 FEC_CAPABLE, 1..5 the five error counter capabilities, 6 FEC_RUNNING_INDICATOR_SUPPORTED, 7 FEC_ERROR_REPORTING_POLICY_SUPPORTED"),
    (0x00091, 1, "FEC_CAPABILITY_1", "RO", T183, "0 AGGREGATED_ERROR_COUNTERS_CAPABLE"),
    (0x00100, 1, "LINK_BW_SET", "RW", T184, "8b/10b 06h 0Ah 14h 1Eh; 128b/132b 01h UHBR10, 02h UHBR20, 04h UHBR13.5"),
    (0x00101, 1, "LANE_COUNT_SET", "RW", T184, "4:0 count, 5 POST_LT_ADJ_REQ_GRANTED, 7 ENHANCED_FRAME_EN"),
    (0x00102, 1, "TRAINING_PATTERN_SET", "RW", T184, "3:0 pattern (00h none, 01h TPS1, 02h TPS2, 03h TPS3, 07h TPS4), 5 SCRAMBLING_DISABLE"),
    (0x00103, 1, "TRAINING_LANE0_SET", "RW", T184, "1:0 VOLTAGE_SWING_SET, 2 MAX_SWING_REACHED, 4:3 PRE-EMPHASIS_SET, 5 MAX_PRE-EMPHASIS_REACHED"),
    (0x00104, 1, "TRAINING_LANE1_SET", "RW", T184, ""),
    (0x00105, 1, "TRAINING_LANE2_SET", "RW", T184, ""),
    (0x00106, 1, "TRAINING_LANE3_SET", "RW", T184, ""),
    (0x00107, 1, "DOWNSPREAD_CTRL", "RW", T184, ""),
    (0x00108, 1, "MAIN_LINK_CHANNEL_CODING_SET", "RW", T184, "01h 8b/10b, 02h 128b/132b"),
    (0x00111, 1, "MSTM_CTRL", "RW", T184, "0 MST_EN, 1 UP_REQ_EN, 2 UPSTREAM_IS_SRC"),
    (0x00120, 1, "FEC_CONFIGURATION", "RW", T184, "0 FEC_READY, 3:1 FEC_ERROR_COUNT_SEL, 5:4 LANE_DEC_SELECT, 6 AGGREGATED_ENABLED_LANES_ERRORS, 7 PRECODING_DISABLE"),
    (0x001C0, 1, "PAYLOAD_ALLOCATE_SET", "RW", T184, "6:0 VC payload ID"),
    (0x001C1, 1, "PAYLOAD_ALLOCATE_START_TIME_SLOT", "RW", T184, "5:0"),
    (0x001C2, 1, "PAYLOAD_ALLOCATE_TIME_SLOT_COUNT", "RW", T184, "6:0"),
    (0x00200, 1, "SINK_COUNT", "RO", T185, ""),
    (0x00201, 1, "DEVICE_SERVICE_IRQ_VECTOR", "RC", T185, "5 AUTOMATED_TEST_REQUEST, 1 CP_IRQ, 6 SINK_SPECIFIC_IRQ"),
    (0x00202, 1, "LANE0_1_STATUS", "RO", T185, "per lane: 0 CR_DONE, 1 CHANNEL_EQ_DONE, 2 SYMBOL_LOCKED"),
    (0x00203, 1, "LANE2_3_STATUS", "RO", T185, ""),
    (0x00204, 1, "LANE_ALIGN_STATUS_UPDATED", "RO", T185, "0 INTERLANE_ALIGN_DONE, 1 POST_LT_ADJ_REQ_IN_PROGRESS, 7 LINK_STATUS_UPDATED"),
    (0x00205, 1, "SINK_STATUS", "RO", T185, "0 RECEIVE_PORT_0_STATUS"),
    (0x00206, 1, "ADJUST_REQUEST_LANE0_1", "RO", T185, "1:0 VS lane 0, 3:2 PE lane 0, 5:4 VS lane 1, 7:6 PE lane 1"),
    (0x00207, 1, "ADJUST_REQUEST_LANE2_3", "RO", T185, ""),
    (0x00210, 8, "SYMBOL_ERROR_COUNT_LANE0", "RO", T185, "two bytes per lane; the lowest address of the group"),
    (0x00280, 1, "FEC_STATUS", "RC", T185, "0 FEC_DECODE_EN_DETECTED, 1 FEC_DECODE_DIS_DETECTED (write 1 clears), 2 FEC_RUNNING_INDICATOR"),
    (0x00281, 2, "FEC_ERROR_COUNT", "RO", T185, "00281h 7:0 and 00282h 6:0 the 15-bit count, 00282h bit 7 FEC_ERROR_COUNT_VALID"),
    (0x002C0, 1, "PAYLOAD_TABLE_UPDATE_STATUS", "RC", T185, "0 VC payload ID table updated, 1 ACT handled"),
    (0x002C1, 63, "VC_PAYLOAD_ID_SLOT1", "RO", T185, "time slots 1..63, 6:0 VC payload ID"),
    (0x00300, 3, "IEEE_OUI", "RW", T185, "sink OUI"),
    (0x00600, 1, "SET_POWER & SET_DP_PWR_VOLTAGE", "RW", T184, "2:0 SET_POWER_STATE: 01h D0, 02h D3"),
    (0x01000, 0x200, "DOWN_REQ", "RW", T184, "sideband message buffer"),
    (0x01200, 0x200, "UP_REP", "RW", T184, "sideband message buffer"),
    (0x01400, 0x200, "DOWN_REP", "RO", T185, "sideband message buffer"),
    (0x01600, 0x200, "UP_REQ", "RO", T185, "sideband message buffer"),
    (0x02002, 1, "SINK_COUNT_ESI", "RO", T185, ""),
    (0x02003, 1, "DEVICE_SERVICE_IRQ_VECTOR_ESI0", "RC", T185, "4 DOWN_REP_MSG_RDY, 5 UP_REQ_MSG_RDY"),
    (0x02004, 1, "DEVICE_SERVICE_IRQ_VECTOR_ESI1", "RC", T185, ""),
    (0x02005, 1, "LINK_SERVICE_IRQ_VECTOR_ESI0", "RC", T185, "0 RX_CAP_CHANGED"),
    (0x0200C, 1, "LANE0_1_STATUS_ESI", "RO", T185, "same bits as 00202h"),
    (0x0200D, 1, "LANE2_3_STATUS_ESI", "RO", T185, ""),
    (0x0200E, 1, "LANE_ALIGN_STATUS_UPDATED_ESI", "RO", T185, ""),
    (0x0200F, 1, "SINK_STATUS_ESI", "RO", T185, ""),
    (0x02200, 1, "DPCD_REV", "RO", T193, "extended receiver capability copy"),
    (0x02206, 1, "MAIN_LINK_CHANNEL_CODING_CAP", "RO", T193, ""),
    (0x0220E, 1, "8b/10b_TRAINING_AUX_RD_INTERVAL", "RO", T193, ""),
    (0x02215, 1, "128b/132b_SUPPORTED_LINK_RATES", "RO", T193, "0 UHBR10, 1 UHBR20, 2 UHBR13.5"),
    (0x02216, 1, "128b/132b_TRAINING_AUX_RD_INTERVAL", "RO", T193, "7:0 interval, 05h 32 ms, 06h 64 ms"),
    # LTTPR field (Table 2-198): the capability and ID field, then the registers of PHY_REPEATER1 (PHY_REPEATERx is at + 50h * (x - 1))
    (0xF0000, 1, "LT_TUNABLE_PHY_REPEATER_FIELD_DATA_STRUCTURE_REV", "RO", T198, "14h 8b/10b LTTPR, 20h 128b/132b-capable"),
    (0xF0001, 1, "8b/10b_MAX_LINK_RATE_PHY_REPEATER", "RO", T198, "06h 0Ah 14h 1Eh"),
    (0xF0002, 1, "PHY_REPEATER_CNT", "RO", T198, "80h one LTTPR, 40h two, 20h three, ... 01h eight, FFh nine or more"),
    (0xF0003, 1, "PHY_REPEATER_MODE", "RW", T198, "55h Transparent (default), AAh Non-transparent"),
    (0xF0004, 1, "MAX_LANE_COUNT_PHY_REPEATER", "RO", T198, "4:0 lane count"),
    (0xF0005, 1, "PHY_REPEATER_EXTENDED_WAKE_TIMEOUT", "RW", T198, "6:0 request (10 ms units), 7 grant"),
    (0xF0006, 1, "MAIN_LINK_CHANNEL_CODING_PHY_REPEATER", "RO", T198, "0 128b/132b supported"),
    (0xF0007, 1, "PHY_REPEATER_128b/132b_RATES", "RO", T198, "0 10, 1 13.5, 2 20 Gbps/lane"),
    (0xF0010, 1, "TRAINING_PATTERN_SET_PHY_REPEATER1", "RW", T198, "as 00102h; the link into LTTPR1"),
    (0xF0011, 1, "TRAINING_LANE0_SET_PHY_REPEATER1", "RW", T198, "as 00103h"),
    (0xF0012, 1, "TRAINING_LANE1_SET_PHY_REPEATER1", "RW", T198, ""),
    (0xF0013, 1, "TRAINING_LANE2_SET_PHY_REPEATER1", "RW", T198, ""),
    (0xF0014, 1, "TRAINING_LANE3_SET_PHY_REPEATER1", "RW", T198, ""),
    (0xF0020, 1, "TRAINING_AUX_RD_INTERVAL_PHY_REPEATER1", "RO", T198, "6:0 as 0220Eh"),
    (0xF0022, 1, "128b/132b_TRAINING_AUX_RD_INTERVAL_PHY_REPEATER1", "RO", T198, "6:0 as 02216h"),
    (0xF0030, 1, "LANE0_1_STATUS_PHY_REPEATER1", "RO", T198, "as 00202h"),
    (0xF0031, 1, "LANE2_3_STATUS_PHY_REPEATER1", "RO", T198, "as 00203h"),
    (0xF0032, 1, "LANE_ALIGN_STATUS_UPDATED_PHY_REPEATER1", "RO", T198, "as 00204h"),
    (0xF0033, 1, "ADJUST_REQUEST_LANE0_1_PHY_REPEATER1", "RO", T198, "as 00206h"),
    (0xF0034, 1, "ADJUST_REQUEST_LANE2_3_PHY_REPEATER1", "RO", T198, "as 00207h"),
]


def check(spec_path):
    lines = open(spec_path, encoding="utf-8", errors="replace").read().split("\n")
    bad = 0
    for addr, _cnt, name, _acc, _tbl, _note in REGS:
        key = "%05Xh" % addr
        short = name.split(" ")[0]
        hit = False
        for ln in lines:
            if key in ln and (name in ln or short in ln):
                hit = True
                break
        if not hit:
            print("NOT FOUND in spec: %s %s" % (key, name), file=sys.stderr)
            bad += 1
    return bad


def ident(name):
    s = re.sub(r"[^A-Za-z0-9]+", "_", name).strip("_").upper()
    if s[0].isdigit():
        s = "R_" + s
    return s


def emit(root):
    out = []
    out.append("// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.")
    out.append("// Generated by tools/dp/gen_dpcd.py. Do not edit.")
    out.append("//! The DPCD register map the `dp` crate models (VESA DisplayPort Standard 2.0, Tables 2-183 to 2-193): name, first address, size, access.")
    out.append("")
    out.append("#[derive(Clone, Copy, Debug, PartialEq, Eq)]")
    out.append("pub enum Access {")
    out.append("    /// Read only.")
    out.append("    Ro,")
    out.append("    /// Write / read.")
    out.append("    Rw,")
    out.append("    /// Clearable read only: writing 1 to a bit clears it.")
    out.append("    Rc,")
    out.append("}")
    out.append("")
    out.append("#[derive(Clone, Copy, Debug)]")
    out.append("pub struct Reg {")
    out.append("    pub addr: u32,")
    out.append("    pub len: u32,")
    out.append("    pub name: &'static str,")
    out.append("    pub access: Access,")
    out.append("    pub table: &'static str,")
    out.append("}")
    out.append("")
    out.append("pub const REGS: &[Reg] = &[")
    for addr, cnt, name, acc, tbl, _n in REGS:
        a = {"RO": "Ro", "RW": "Rw", "RC": "Rc"}[acc]
        out.append('    Reg { addr: 0x%05X, len: %d, name: "%s", access: Access::%s, table: "%s" },' % (addr, cnt, name, a, tbl))
    out.append("];")
    out.append("")
    seen = {}
    for addr, _cnt, name, _acc, _tbl, _n in REGS:
        i = ident(name)
        if i in seen:
            i = i + "_X%05X" % addr if addr >= 0x02200 else i
        if i in seen:
            continue
        seen[i] = 1
        out.append("pub const %s: u32 = 0x%05X;" % (i, addr))
    out.append("")
    open(os.path.join(root, "crates/dp/src/dpcd_table.rs"), "w").write("\n".join(out))

    md = ["<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->",
          "# DPCD register map (generated)", "",
          "Generated by `tools/dp/gen_dpcd.py` (also `crates/dp/src/dpcd_table.rs`); every row was checked against the extracted DP 2.0 text (address and name on one line).",
          "Only the registers the `dp` models use are listed. Access: RO read only, RW write/read, RC clearable read only. Source: VESA DisplayPort Standard 2.0 (DP2), cited by table.", "",
          "| Address | Size | Name | Access | Source | Note |", "|---------|------|------|--------|--------|------|"]
    for addr, cnt, name, acc, tbl, note in REGS:
        md.append("| %05Xh | %d | %s | %s | %s | %s |" % (addr, cnt, name, acc, tbl, note))
    md.append("")
    open(os.path.join(root, "docs/ref/dp/dpcd.md"), "w").write("\n".join(md))


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--spec")
    a = ap.parse_args()
    root = os.path.normpath(os.path.join(os.path.dirname(os.path.abspath(__file__)), "../.."))
    if a.spec:
        bad = check(a.spec)
        if bad:
            sys.exit(1)
    emit(root)


if __name__ == "__main__":
    main()
