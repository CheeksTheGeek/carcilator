#!/usr/bin/env python3
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
"""Generate the LPDDR5/5X SPD field table (JESD406-5D, Release 1.3) from one data table, cross-checked against the spec text.

Usage: python3 -I tools/spd/gen_fields.py [--spec /mnt/ssd/carc-models-specs/spd/clean.txt] [--check]

Outputs (committed):
  crates/spd/src/fieldtab.rs   the `FIELDS` table the Rust model, the coverage gate and the tests use
  docs/ref/spd/fields.md       the same table as a document

The spec text is NOT committed (licensed). `--spec` points at the pdftotext extraction (`tools/spd/extract.sh` makes it); when the
file exists the script verifies the table against it:
  * every byte-number row of Tables 9 and 10, of Annexes A.8, A.9 and of the Blocks 8-9 table is covered by a field here,
  * every field whose `label` is marked verbatim occurs in the spec text (whitespace normalised).
Without `--spec` the check is skipped (CI machines without the licensed PDF), the outputs are still reproducible.
With `--check` the outputs are compared with the files on disk and nothing is written.

Row: (first byte, last byte, hi bit, lo bit, id, name, kind, applies, cite)
  kind     D defined field, R reserved (must be coded 0), F free (supplier or end-user data)
  applies  A every module type, S solder down (0x0B), C CAMM2 (0x08), O SOCAMM2 (0x09), N a module type with no annex in this revision
  hi/lo    bit range inside EACH byte of first..last (7,0 for whole bytes)
"""
import argparse
import os
import re
import sys

ROOT = os.path.abspath(os.path.join(os.path.dirname(__file__), '..', '..'))

# name starting with '=' is a verbatim spec label (checked against the spec text, the '=' is dropped)
F = []


def f(first, last, hi, lo, ident, name, kind, applies, cite):
    F.append((first, last, hi, lo, ident, name, kind, applies, cite))


def byte(b, ident, name, kind='D', applies='A', cite=''):
    f(b, b, 7, 0, ident, name, kind, applies, cite)


T9 = 'Table 9'
T10 = 'Table 10'

# ---------------------------------------------------------------------------------------------------- blocks 0-1 (Table 9)
f(0, 0, 6, 4, 'size_code', '=Number of Bytes in SPD Device and Beta Level (SPD Bytes Total)', 'D', 'A', 'Byte 0')
f(0, 0, 7, 7, 'beta4', 'Beta Level bit 4', 'D', 'A', 'Byte 0')
f(0, 0, 3, 0, 'beta30', 'Beta Level bits 3~0', 'D', 'A', 'Byte 0')
f(1, 1, 7, 4, 'rev_enc', '=SPD Revision for Base Configuration Parameters (Encoding Level)', 'D', 'A', 'Byte 1')
f(1, 1, 3, 0, 'rev_add', 'SPD Revision for Base Configuration Parameters (Additions Level)', 'D', 'A', 'Byte 1')
f(2, 2, 7, 0, 'key_dram', '=Key Byte / Host Bus Command Protocol Type', 'D', 'A', 'Byte 2')
f(3, 3, 7, 7, 'hybrid', 'Hybrid module', 'D', 'A', 'Byte 3')
f(3, 3, 6, 4, 'hybrid_media', 'Hybrid Media', 'D', 'A', 'Byte 3')
f(3, 3, 3, 0, 'module_type', '=Key Byte / Module Type (Base Module Type)', 'D', 'A', 'Byte 3')
f(4, 4, 7, 6, 'bank_groups', '=SDRAM Density and Banks (Bank Group Bits)', 'D', 'A', 'Byte 4')
f(4, 4, 5, 4, 'bank_addr', 'Bank Address Bits', 'D', 'A', 'Byte 4')
f(4, 4, 3, 0, 'density', 'Total SDRAM capacity, per die, in Gigabits', 'D', 'A', 'Byte 4')
f(5, 5, 7, 6, 'rsv5', '=SDRAM Addressing (Reserved bits 7~6)', 'R', 'A', 'Byte 5')
f(5, 5, 5, 3, 'rows', 'Row Address Bits', 'D', 'A', 'Byte 5')
f(5, 5, 2, 0, 'bank_col', 'Bank/Bank Group Address Bits + Column Address Bits', 'D', 'A', 'Byte 5')
f(6, 6, 7, 7, 'nonmono', '=SDRAM Package Type (SDRAM Package Type)', 'D', 'A', 'Byte 6')
f(6, 6, 6, 4, 'dies', 'Die per SDRAM Package', 'D', 'A', 'Byte 6')
f(6, 6, 3, 1, 'dq_ratio', 'Total Pkg DQs Divided by DRAM Die Data Width', 'D', 'A', 'Byte 6')
f(6, 6, 0, 0, 'loading_idx', 'Signal Loading Index', 'D', 'A', 'Byte 6')
f(7, 8, 7, 0, 'rsv7_8', '=Reserved - Must be coded as 0x00', 'R', 'A', T9)
f(9, 9, 7, 6, 'ppr', '=Optional SDRAM Features (Post Package Repair)', 'D', 'A', 'Byte 9')
f(9, 9, 5, 5, 'soft_ppr', 'Soft PPR', 'D', 'A', 'Byte 9')
f(9, 9, 4, 0, 'rsv9', 'Optional SDRAM Features (reserved bits 4~0)', 'R', 'A', 'Byte 9')
f(10, 11, 7, 0, 'rsv10_11', 'Reserved - Must be coded as 0x00', 'R', 'A', T9)
f(12, 12, 7, 7, 'rsv12', '=Module Organization (Reserved bit 7)', 'R', 'A', 'Byte 12')
f(12, 12, 6, 6, 'byte_mode', 'Byte Mode Identification', 'D', 'A', 'Byte 12')
f(12, 12, 5, 3, 'pkg_ranks', 'Package Ranks Per Sub-Channel', 'D', 'A', 'Byte 12')
f(12, 12, 2, 0, 'die_width', 'DRAM Die Data Width', 'D', 'A', 'Byte 12')
f(13, 13, 7, 3, 'rsv13', '=Bus Width (Reserved bits 7~3)', 'R', 'A', 'Byte 13')
f(13, 13, 2, 0, 'subch_width', 'System Sub-Channel Bus Width, in bits', 'D', 'A', 'Byte 13')
f(14, 15, 7, 0, 'rsv14_15', 'Reserved - Must be coded as 0x00', 'R', 'A', T9)
f(16, 16, 7, 6, 'load_dq', '=Signal Loading (Data/Strobe/Mask Loading)', 'D', 'A', 'Byte 16')
f(16, 16, 5, 3, 'load_ca', 'Command/Address/Clock Loading', 'D', 'A', 'Byte 16')
f(16, 16, 2, 0, 'load_cs', 'Chip Select Loading', 'D', 'A', 'Byte 16')
f(17, 17, 7, 4, 'rsv17', '=Timebases (Reserved bits 7~4)', 'R', 'A', 'Byte 17')
f(17, 17, 3, 2, 'mtb', 'Medium Timebase (MTB)', 'D', 'A', 'Byte 17')
f(17, 17, 1, 0, 'ftb', 'Fine Timebase (FTB)', 'D', 'A', 'Byte 17')
byte(18, 'tck_min_mtb', '=Minimum Cycle Time (tCKAVGmin), MTB', cite='Byte 18')
byte(19, 'tck_max_mtb', '=Maximum Cycle Time (tCKAVGmax), MTB', cite='Byte 19')
f(20, 23, 7, 0, 'rsv20_23', 'Reserved - Must be coded as 0x00', 'R', 'A', T9)
byte(24, 'taa_mtb', '=Minimum CAS Latency Time (tAAmin), MTB', cite='Byte 24')
byte(25, 'rsv25', 'Reserved - Must be coded as 0x00', 'R', cite='Byte 25')
byte(26, 'trcd_mtb', '=Minimum RAS to CAS Delay Time (tRCDmin), MTB', cite='Byte 26')
byte(27, 'trpab_mtb', '=All Banks Minimum Row Precharge Delay Time (tRPabmin), MTB', cite='Byte 27')
byte(28, 'trppb_mtb', '=Per Bank Minimum Row Precharge Delay Time (tRPpbmin), MTB', cite='Byte 28')
byte(29, 'trfcab_lsb', 'All Banks Minimum Refresh Recovery Delay Time (tRFCabmin), MTB, LSB', cite='Byte 29')
byte(30, 'trfcab_msb', 'All Banks Minimum Refresh Recovery Delay Time (tRFCabmin), MTB, MSB', cite='Byte 30')
byte(31, 'trfcpb_lsb', 'Per Bank Minimum Refresh Recovery Delay Time (tRFCpbmin), MTB, LSB', cite='Byte 31')
byte(32, 'trfcpb_msb', 'Per Bank Minimum Refresh Recovery Delay Time (tRFCpbmin), MTB, MSB', cite='Byte 32')
f(33, 119, 7, 0, 'rsv33_119', 'Reserved - Must be coded as 0x00', 'R', 'A', T9)
byte(120, 'trppb_ftb', '=Per Bank Minimum Row Precharge Delay Time (tRPpbmin), FTB', cite='Byte 120')
byte(121, 'trpab_ftb', '=All Banks Minimum Row Precharge Delay Time (tRPabmin), FTB', cite='Byte 121')
byte(122, 'trcd_ftb', '=Minimum RAS to CAS Delay Time (tRCDmin), FTB', cite='Byte 122')
byte(123, 'taa_ftb', '=Minimum CAS Latency Time (tAAmin), FTB', cite='Byte 123')
byte(124, 'tck_max_ftb', '=Maximum Cycle Time (tCKAVGmax), FTB', cite='Byte 124')
byte(125, 'tck_min_ftb', '=Minimum Cycle Time (tCKAVGmin), FTB', cite='Byte 125')
f(126, 127, 7, 0, 'rsv126_127', 'Reserved -- must be coded as 0x00', 'R', 'A', T9)
f(128, 191, 7, 0, 'block2', '=Reserved for future use', 'R', 'A', 'Table 7 (block 2)')

# ---------------------------------------------------------------------------------------------------- annex A.0 (Table 10)
f(192, 192, 7, 4, 'annex_enc', '=SPD Revision for SPD bytes 192~447 (Encoding Level)', 'D', 'A', 'Byte 192')
f(192, 192, 3, 0, 'annex_add', 'SPD Revision for SPD bytes 192~447 (Additions Level)', 'D', 'A', 'Byte 192')
f(193, 193, 7, 3, 'rsv193', '=Hashing Sequence (Reserved bits 7~3)', 'R', 'A', 'Byte 193')
f(193, 193, 2, 0, 'hash_seq', 'Serial Number Hashing Sequence', 'D', 'A', 'Byte 193')
for (b, p, lab) in [(194, 'spd', 'SPD'), (198, 'pmic0', 'PMIC 0'), (202, 'pmic1', 'PMIC 1'), (206, 'pmic2', 'PMIC 2'), (210, 'ts', 'Thermal Sensor')]:
    byte(b, f'{p}_mfr0', f'={lab} Manufacturer ID Code, First Byte', cite=T10)
    byte(b + 1, f'{p}_mfr1', f'={lab} Manufacturer ID Code, Second Byte', cite=T10)
    if p == 'ts':
        f(b + 2, b + 2, 7, 7, 'ts0', 'Thermal Sensor 0 installed', 'D', 'A', 'Module Device Information')
        f(b + 2, b + 2, 6, 6, 'ts1', 'Thermal Sensor 1 installed', 'D', 'A', 'Module Device Information')
        f(b + 2, b + 2, 5, 4, 'ts_rsv', 'Thermal Sensor Device Type (reserved bits 5~4)', 'R', 'A', 'Module Device Information')
        f(b + 2, b + 2, 3, 0, 'ts_type', f'={lab} Device Type', 'D', 'A', T10)
    else:
        f(b + 2, b + 2, 7, 7, f'{p}_inst', f'{lab} Devices Installed', 'D', 'A', 'Module Device Information')
        f(b + 2, b + 2, 6, 4, f'{p}_rsv', f'{lab} Device Type (reserved bits 6~4)', 'R', 'A', 'Module Device Information')
        f(b + 2, b + 2, 3, 0, f'{p}_type', f'={lab} Device Type', 'D', 'A', T10)
    byte(b + 3, f'{p}_rev', f'={lab} Revision Number' if p != 'spd' else 'SPD Device Revision Number', cite=T10)
f(214, 228, 7, 0, 'rsv214_228', '=Reserved', 'R', 'A', T10)
f(229, 229, 7, 3, 'rsv229', 'Additional Support Devices (reserved bits 7~3)', 'R', 'A', 'Byte 229')
f(229, 229, 2, 2, 'tvs_mgmt', 'Vin_mgmt Transient Voltage Suppression (TVS)', 'D', 'A', 'Byte 229')
f(229, 229, 1, 1, 'tvs_bulk', 'Vin_bulk Transient Voltage Suppression (TVS)', 'D', 'A', 'Byte 229')
f(229, 229, 0, 0, 'fuse_bulk', 'Vin_bulk Fuse', 'D', 'A', 'Byte 229')
f(230, 230, 7, 5, 'rsv230', '=Module Nominal Height (Reserved bits 7~5)', 'R', 'A', 'Byte 230')
f(230, 230, 4, 0, 'height', 'Module Nominal Height max, in mm', 'D', 'A', 'Byte 230')
f(231, 231, 7, 4, 'thick_back', '=Module Maximum Thickness (Back)', 'D', 'A', 'Byte 231')
f(231, 231, 3, 0, 'thick_front', 'Module Maximum Thickness (Front)', 'D', 'A', 'Byte 231')
f(232, 232, 7, 5, 'card_rev', '=Reference Raw Card Used (Design Revision)', 'D', 'A', 'Byte 232')
f(232, 232, 4, 0, 'card_ref', 'Reference Design', 'D', 'A', 'Byte 232')
f(233, 233, 7, 4, 'temp_range', '=DIMM Attributes (Operating Temperature Range)', 'D', 'A', 'Byte 233')
f(233, 233, 3, 3, 'rsv233', 'DIMM Attributes (reserved bit 3)', 'R', 'A', 'Byte 233')
f(233, 233, 2, 2, 'heat_spreader', 'Heat Spreader', 'D', 'A', 'Byte 233')
f(233, 233, 1, 0, 'dram_rows', '# of rows of DRAMs on Module', 'D', 'A', 'Byte 233')
f(234, 234, 7, 7, 'rsv234a', '=Module Organization (Reserved bit 7)', 'R', 'A', 'Byte 234')
f(234, 234, 6, 6, 'rank_mix', 'Rank Mix', 'D', 'A', 'Byte 234')
f(234, 234, 5, 3, 'mod_ranks', 'Number of Package Ranks per Sub-Channel', 'D', 'A', 'Byte 234')
f(234, 234, 2, 0, 'rsv234b', 'Module Organization (reserved bits 2~0)', 'R', 'A', 'Byte 234')
f(235, 235, 7, 5, 'subchannels', '=Memory Channel Bus Width (Number of Sub-Channels per DIMM)', 'D', 'A', 'Byte 235')
f(235, 235, 4, 3, 'bus_ext', 'Bus width extension per Sub-Channel, in bits', 'D', 'A', 'Byte 235')
f(235, 235, 2, 0, 'bus_width', 'Primary bus width per Sub-Channel, in bits', 'D', 'A', 'Byte 235')
f(236, 239, 7, 0, 'rsv236_239', '=Reserved', 'R', 'A', T10)

# ---------------------------------------------------------------------------------------------------- annexes A.1 / A.8 / A.9
f(240, 447, 7, 0, 'a1_rsv', '=Reserved', 'R', 'S', 'Annex A.1')
for (b, n) in [(240, 0), (244, 1)]:
    byte(b, f'ck{n}_mfr0', f'=Clock Driver {n} Manufacturer ID Code, First Byte', applies='C', cite='Annex A.8')
    byte(b + 1, f'ck{n}_mfr1', f'=Clock Driver {n} Manufacturer ID Code, Second Byte', applies='C', cite='Annex A.8')
    f(b + 2, b + 2, 7, 7, f'ck{n}_inst', f'Clock Driver {n} Devices Installed', 'D', 'C', 'Annex A.8')
    f(b + 2, b + 2, 6, 4, f'ck{n}_rsv', f'Clock Driver {n} Device Type (reserved bits 6~4)', 'R', 'C', 'Annex A.8')
    f(b + 2, b + 2, 3, 0, f'ck{n}_type', f'=Clock Driver {n} Device Type', 'D', 'C', 'Annex A.8')
    byte(b + 3, f'ck{n}_rev', f'=Clock Driver {n} Revision Number', applies='C', cite='Annex A.8')
f(248, 261, 7, 0, 'a8_rsv1', '=Reserved', 'R', 'C', 'Annex A.8')
f(262, 262, 7, 5, 'a8_rsv2', 'Module Capacitance - VDDQ (reserved bits 7~5)', 'R', 'C', 'Annex A.8')
f(262, 262, 4, 0, 'vddq_cap', '=Module Capacitance - VDDQ', 'D', 'C', 'Annex A.8')
f(263, 447, 7, 0, 'a8_rsv3', '=Reserved', 'R', 'C', 'Annex A.8')
for n in range(4):
    b = 240 + 4 * n
    byte(b, f'vr{n}_mfr0', f'=Voltage Regulator {n} Manufacturer ID Code, First Byte', applies='O', cite='Annex A.9')
    byte(b + 1, f'vr{n}_mfr1', f'=Voltage Regulator {n} Manufacturer ID Code, Second Byte', applies='O', cite='Annex A.9')
    f(b + 2, b + 2, 7, 7, f'vr{n}_inst', f'Voltage Regulator {n} Device Installed', 'D', 'O', 'Annex A.9')
    f(b + 2, b + 2, 6, 5, f'vr{n}_rsv', f'Voltage Regulator {n} Power Rail Sourcing (reserved bits 6~5)', 'R', 'O', 'Annex A.9')
    f(b + 2, b + 2, 4, 4, f'vr{n}_vddq', f'Voltage Regulator {n} sources VDDQ', 'D', 'O', 'Annex A.9')
    f(b + 2, b + 2, 3, 3, f'vr{n}_vdd2', f'Voltage Regulator {n} sources combined VDD2', 'D', 'O', 'Annex A.9')
    f(b + 2, b + 2, 2, 2, f'vr{n}_vdd2l', f'Voltage Regulator {n} sources VDD2L', 'D', 'O', 'Annex A.9')
    f(b + 2, b + 2, 1, 1, f'vr{n}_vdd2h', f'Voltage Regulator {n} sources VDD2H', 'D', 'O', 'Annex A.9')
    f(b + 2, b + 2, 0, 0, f'vr{n}_vdd1', f'Voltage Regulator {n} sources VDD1', 'D', 'O', 'Annex A.9')
    byte(b + 3, f'vr{n}_rev', f'=Voltage Regulator {n} Revision Number', applies='O', cite='Annex A.9')
f(256, 447, 7, 0, 'a9_rsv', '=Reserved', 'R', 'O', 'Annex A.9')
f(240, 447, 7, 0, 'annex_other', 'Module Type Specific Information (no annex in this revision)', 'F', 'N', 'Table 7')

# ---------------------------------------------------------------------------------------------------- block 7, blocks 8-9, 10-15
f(448, 509, 7, 0, 'block7_rsv', 'Reserved for future use (must be programmed as 0)', 'R', 'A', 'Table 7 (block 7)')
byte(510, 'crc_lsb', 'Cyclical Redundancy Code (CRC) for SPD Bytes 0~509, Least Significant Byte', cite='Table 7 (block 7)')
byte(511, 'crc_msb', 'Cyclical Redundancy Code (CRC) for SPD Bytes 0~509, Most Significant Byte', cite='Table 7 (block 7)')
byte(512, 'mod_mfr0', "=Module Manufacturer's ID Code, First Byte", cite='Blocks 8~9')
byte(513, 'mod_mfr1', "=Module Manufacturer's ID Code, Second Byte", cite='Blocks 8~9')
byte(514, 'mod_loc', '=Module Manufacturing Location', cite='Blocks 8~9')
f(515, 516, 7, 0, 'mod_date', '=Module Manufacturing Date', 'D', 'A', 'Blocks 8~9')
f(517, 520, 7, 0, 'mod_serial', '=Module Serial Number', 'D', 'A', 'Blocks 8~9')
f(521, 550, 7, 0, 'mod_part', '=Module Part Number', 'D', 'A', 'Blocks 8~9')
byte(551, 'mod_rev', '=Module Revision Code', cite='Blocks 8~9')
byte(552, 'dram_mfr0', "=DRAM Manufacturer's ID Code, First Byte", cite='Blocks 8~9')
byte(553, 'dram_mfr1', "=DRAM Manufacturer's ID Code, Second Byte", cite='Blocks 8~9')
byte(554, 'dram_step', '=DRAM Stepping', cite='Blocks 8~9')
f(555, 639, 7, 0, 'mod_data', "=Module Manufacturer's Specific Data", 'F', 'A', 'Blocks 8~9')
f(640, 1023, 7, 0, 'user', '=End User Programmable', 'F', 'A', 'Blocks 10~15')

# ---------------------------------------------------------------------------------------------------- spec rows to cross-check
# byte numbers of the rows printed by the spec's tables, per table: each must be covered by a field here
SPEC_TABLES = {
    'Table 9': list(range(0, 33)) + [120, 121, 122, 123, 124, 125],
    'Table 10': [192, 193, 194, 198, 202, 206, 210, 229, 230, 231, 232, 233, 234, 235],
    'Annex A.8': [240, 244, 262],
    'Annex A.9': [240, 244, 248, 252],
    'Blocks 8~9': [512, 513, 514, 515, 517, 521, 551, 552, 553, 554, 555],
}


def norm(s):
    return re.sub(r'\s+', ' ', s.replace('’', "'")).strip().lower()


def verify(spec_path):
    text = norm(open(spec_path, encoding='utf-8').read())
    bad = []
    for row in F:
        name = row[5]
        if name.startswith('='):
            label = norm(name[1:])
            # labels with a parenthesised refinement are checked on the part before it and the part inside it separately
            m = re.match(r'(.*?) \((.*)\)$', label)
            parts = [m.group(1)] if m else [label]
            if m and not re.search(r'(bits? \d|reserved|encoding|level)', m.group(2)):
                parts.append(m.group(2))
            for p in parts:
                if p.rstrip('.') not in text:
                    bad.append((row[0], row[4], p))
    starts = {r[0] for r in F}
    for tab, rows in SPEC_TABLES.items():
        for b in rows:
            if not any(r[0] <= b <= r[1] for r in F):
                bad.append((b, tab, 'byte row missing from the field table'))
    # the byte-number rows of Table 9 that the spec text prints: "  NN  0xNNN  <function>"
    rows9 = set(int(m.group(1)) for m in re.finditer(r'(?:^|\n)\s*(\d+)\s+0x0[0-7][0-9A-F]\s', open(spec_path, encoding='utf-8').read()))
    for b in sorted(rows9):
        if b < 128 and b not in starts and not any(r[0] <= b <= r[1] for r in F):
            bad.append((b, 'Table 9', 'spec row not covered'))
    return bad


def rust():
    o = ['// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.',
         '// GENERATED by tools/spd/gen_fields.py from the LPDDR5/5X SPD layout (JESD406-5D release 1.3). Do not edit.',
         '//! The bit-level field table: every bit of SPD bytes 0..1023 for each module type belongs to exactly one row.',
         '',
         'use crate::layout::{Applies, Field, Kind};',
         '',
         'pub const FIELDS: &[Field] = &[']
    for (a, b, hi, lo, ident, name, kind, app, cite) in F:
        o.append(f'    Field {{ first: {a}, last: {b}, hi: {hi}, lo: {lo}, id: "{ident}", name: "{name.lstrip("=")}", kind: Kind::{kind}, applies: Applies::{app}, cite: "{cite}" }},')
    o.append('];')
    o.append('')
    return '\n'.join(o)


def doc():
    o = ['<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->',
         '# LPDDR5/5X SPD field table (JESD406-5D, release 1.3)', '',
         'GENERATED by `tools/spd/gen_fields.py` (do not edit); the Rust table is `crates/spd/src/fieldtab.rs`. Kind: D defined, R reserved (coded 0), F free',
         '(supplier / end-user data). Applies: A every module type, S solder down (key byte 3 = 0x0B), C CAMM2 (0x08), O SOCAMM2 (0x09), N a module',
         'type without an annex in this revision. Bits are per byte of the range. Names are the spec labels, shortened; the spec text itself is',
         'not reproduced here.', '',
         '| Bytes | Hex | Bits | Id | Field | Kind | Applies | Source |', '|---|---|---|---|---|---|---|---|']
    for (a, b, hi, lo, ident, name, kind, app, cite) in F:
        by = f'{a}' if a == b else f'{a}~{b}'
        hx = f'0x{a:03X}' if a == b else f'0x{a:03X}~0x{b:03X}'
        bits = 'all' if (hi, lo) == (7, 0) else (f'{hi}' if hi == lo else f'{hi}~{lo}')
        o.append(f'| {by} | {hx} | {bits} | {ident} | {name.lstrip("=")} | {kind} | {app} | {cite} |')
    o.append('')
    return '\n'.join(o)


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument('--spec', default='/mnt/ssd/carc-models-specs/spd/clean.txt')
    ap.add_argument('--check', action='store_true')
    a = ap.parse_args()
    if os.path.exists(a.spec):
        bad = verify(a.spec)
        for b in bad:
            print('SPEC MISMATCH', b)
        if bad:
            sys.exit(1)
        print(f'spec cross-check passed ({len(F)} rows)')
    else:
        print('spec text not found: cross-check skipped')
    outs = {os.path.join(ROOT, 'crates/spd/src/fieldtab.rs'): rust(), os.path.join(ROOT, 'docs/ref/spd/fields.md'): doc()}
    for p, t in outs.items():
        if a.check:
            if open(p).read() != t:
                print('OUT OF DATE', p)
                sys.exit(1)
        else:
            os.makedirs(os.path.dirname(p), exist_ok=True)
            open(p, 'w').write(t)
    print('ok')


main()
