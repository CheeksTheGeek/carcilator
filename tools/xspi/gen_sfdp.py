#!/usr/bin/env python3
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
"""Independent SFDP image generator (JESD216H layout from docs/ref/xspi/sfdp.toml) for the SystemVerilog reference target and as the
cross-check of crates/xspi/src/sfdp.rs (crates/xspi/tests/sfdp.rs compares the two images byte for byte).

Usage: gen_sfdp.py [--profile 1|2] [--size-log2 N] [--page-log2 N] (--out FILE.hex | --bin FILE)
The hex file has one byte per line (for $readmemh).
"""
import argparse, os, struct, tomllib, zlib

HERE = os.path.abspath(os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", ".."))

with open(os.path.join(HERE, "docs", "ref", "xspi", "sfdp.toml"), "rb") as f:
    TOML = tomllib.load(f)

VAL = {
    "bfpt": {"addr_bytes": 1, "dtr": 1, "erase4k_instr": 0x20, "erase4k_support": 1, "write_granularity": 1,
             "erase1_size": 12, "erase1_instr": 0x20, "erase2_size": 15, "erase2_instr": 0x52, "erase3_size": 16, "erase3_instr": 0xD8,
             "erase_max_mult": 2, "erase1_time_units": 0, "erase1_time_count": 0, "erase2_time_units": 0, "erase2_time_count": 3,
             "erase3_time_units": 1, "erase3_time_count": 0, "chip_erase_units": 0, "chip_erase_count": 3,
             "page_prog_units": 0, "page_prog_count": 7, "prog_max_mult": 4, "byte_first_units": 0, "byte_first_count": 7,
             "byte_add_units": 0, "byte_add_count": 0, "dpd_unsupported": 0, "dpd_enter_instr": 0xB9, "dpd_exit_instr": 0xAB,
             "dpd_delay_units": 2, "dpd_delay_count": 2, "busy_poll_methods": 0b000010, "soft_reset_methods": 0b011000,
             "cmd_ext": 1, "inband_reset": 0, "driver_strength": 1, "octal_enable_req": 0, "mode_8s_enable": 0b00100, "mode_8s_disable": 1},
    "xspi1": {"sfdp_dummy_20": 0, "rdsr_mod4": 1, "rdsr_lat8": 1, "rdvreg_lat8": 1, "wrsr_mod4": 0, "read_fast_instr": 0xEE,
              "read_fast_wrapped_instr": 0x0C, "rdvreg_instr": 0x85, "rdnvreg_instr": 0, "wrvreg_instr": 0x81, "wrnvreg_instr": 0,
              "dummy_200": 20, "pattern_200": 20, "dummy_166": 16, "pattern_166": 16, "dummy_133": 12, "pattern_133": 12,
              "dummy_100": 8, "pattern_100": 8, "dummy_8d_por": 16},
    "xspi2": {"dummy_200": 20, "pattern_200": 20, "dummy_166": 16, "pattern_166": 16, "dummy_133": 12, "pattern_133": 12,
              "dummy_100": 8, "pattern_100": 8},
}
for n in ["read_sfdp_8d", "read_fast_wrapped", "setup_read_wrap", "erase4k", "erase32k", "erase_chip", "read_flag_status", "read_vreg",
          "write_status_cfg", "clear_flag_status", "write_vreg", "dpd_enter", "dpd_exit", "soft_reset", "reset_enable",
          "reset_enter_default", "enter_default"]:
    VAL["xspi1"]["sup_" + n] = 1
for n in ["xspi_support", "read_reg_wrapped", "read_reg_linear", "read_mem_wrapped", "read_mem_linear", "write_reg_wrapped",
          "write_reg_linear", "write_mem_linear", "write_mem_wrapped", "wren1", "wren2", "sren", "sr_read", "sr_clear", "word_program",
          "sector_erase", "chip_erase", "enter_spi"]:
    VAL["xspi2"]["sup_" + n] = 1


def build(profile, size_log2, page_log2):
    order = ["bfpt", "xspi1" if profile == 1 else "xspi2", "crc"]
    hdr = {h["table"]: h for h in TOML["header"]}
    tables = {}
    for t in order:
        n = 3 if t == "xspi2" else hdr[t]["length"]
        tables[t] = [0] * n
    fields = {t: {f["name"]: f for f in TOML["field"] if f["table"] == t} for t in order}

    def put(t, name, v):
        f = fields[t][name]
        mask = ((1 << (f["hi"] - f["lo"] + 1)) - 1) << f["lo"]
        w = tables[t][f["dw"] - 1]
        tables[t][f["dw"] - 1] = (w & ~mask) | ((v << f["lo"]) & mask)

    for t in order:
        for f in TOML["field"]:
            if f["table"] == t and f["dw"] <= len(tables[t]):
                put(t, f["name"], f["default"])
    bits = 8 << size_log2
    vals = {t: dict(VAL.get(t, {})) for t in order}
    vals["bfpt"]["density"] = (0x80000000 | (size_log2 + 3)) if bits > (1 << 31) else bits - 1
    vals["bfpt"]["page_size_log2"] = page_log2
    for t in order:
        for k, v in vals[t].items():
            put(t, k, v)
    nph = len(order)
    ptp = 8 + 8 * nph
    ptps = []
    for t in order:
        ptps.append(ptp)
        ptp += 4 * len(tables[t])
    out = bytearray(ptp)
    struct.pack_into("<I", out, 0, 0x50444653)
    out[4] = 0x0C
    out[5] = 0x01
    out[6] = nph - 1
    out[7] = 0xFD if profile == 1 else 0xFA
    for i, t in enumerate(order):
        h = hdr[t]
        n = len(tables[t])
        struct.pack_into("<II", out, 8 + 8 * i, h["id_lsb"] | h["minor"] << 8 | h["major"] << 16 | n << 24, ptps[i] | h["id_msb"] << 24)
        for j, w in enumerate(tables[t]):
            struct.pack_into("<I", out, ptps[i] + 4 * j, w)
    crc_at = ptps[-1]
    struct.pack_into("<I", out, crc_at, zlib.crc32(bytes(out[:crc_at])) & 0xFFFFFFFF)
    return bytes(out)


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--profile", type=int, default=1)
    ap.add_argument("--size-log2", type=int, default=20)
    ap.add_argument("--page-log2", type=int, default=8)
    ap.add_argument("--out")
    ap.add_argument("--bin")
    a = ap.parse_args()
    img = build(a.profile, a.size_log2, a.page_log2)
    if a.out:
        with open(a.out, "w") as f:
            f.write("".join("%02x\n" % b for b in img))
    if a.bin:
        with open(a.bin, "wb") as f:
            f.write(img)


main()
