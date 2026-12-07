#!/usr/bin/env python3
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
"""Generate the SV declarations of the periph foreign modules (crates/periph-carc) from one table.

Usage: gen_shell.py --out FILE [--proto i2c|spi|uart|u16550|jtag|sd ...]      (default: all protocols)

Every module is combinational (no carc_clock): evaluated on every input change, time from the simulation. `wake` is a free-running
clock the testbench connects so that timer-driven models run at least every WAKE_PS (docs: crates/periph-carc/src/lib.rs).
Parameters are `longint` (names as read by the Rust side with Init::param_int). Port names are exactly the ones the Rust side
resolves by name. Open-drain lines are `*_lo` pull-low outputs, wire-ANDed by the testbench.
"""
import argparse

COMMON = {'TIME_UNIT_FS': 1000, 'WAKE_PS': 0}

# module name: (rust class, {param: default}, [(dir, port, width)])
MODULES = {
    'uart': {
        'periph_uart_link': ('UartLink',
            {'BIT_PS': 1000000, 'DATA_BITS': 8, 'PARITY': 0, 'STOP': 1, 'N': 40, 'SEED': 1, 'GAP_MAX': 3, 'PPM': 0, 'RX_PPM': 0, 'START_PS': 2000000},
            [('input', 'wake', 1), ('input', 'rx', 1), ('input', 'errs', 8), ('output', 'tx', 1), ('output', 'done', 1), ('output', 'fail', 1)]),
        'periph_uart_mon': ('UartMonitor',
            {'BIT_PS': 1000000, 'DATA_BITS': 8, 'PARITY': 0, 'STOP': 1, 'ALLOW_BREAK': 0},
            [('input', 'wake', 1), ('input', 'line', 1), ('output', 'viol', 32)]),
    },
    'u16550': {
        'periph_u16550_host': ('U16550Host',
            {'DIV': 2, 'CLK_PS': 10000, 'N': 12, 'SEED': 1, 'START_PS': 2000000},
            [('input', 'wake', 1), ('input', 'rdata', 8), ('input', 'intr', 1), ('input', 'sout', 1), ('input', 'rts', 1), ('input', 'dtr', 1),
             ('input', 'out1', 1), ('input', 'out2', 1), ('output', 'addr', 3), ('output', 'wr', 1), ('output', 'rd', 1), ('output', 'wdata', 8),
             ('output', 'sin', 1), ('output', 'cts', 1), ('output', 'dsr', 1), ('output', 'ri', 1), ('output', 'dcd', 1), ('output', 'done', 1),
             ('output', 'fail', 1)]),
    },
    'jtag': {
        'periph_jtag_drv': ('JtagDriver',
            {'DEVICES': 1, 'ID0': 480837963, 'ID1': 727003255, 'BSR_IN': 166, 'HALF_PS': 50000, 'N': 8, 'SEED': 1, 'START_PS': 2000000},
            [('input', 'wake', 1), ('input', 'tdo', 1), ('input', 'user_q', 32), ('input', 'bsr_out', 8), ('output', 'tck', 1), ('output', 'tms', 1),
             ('output', 'tdi', 1), ('output', 'trst_n', 1), ('output', 'done', 1), ('output', 'fail', 1)]),
        'periph_jtag_tap': ('JtagTap',
            {'IDCODE': 727003255, 'TDO_DELAY_PS': 0},
            [('input', 'wake', 1), ('input', 'tck', 1), ('input', 'tms', 1), ('input', 'tdi', 1), ('input', 'trst_n', 1), ('output', 'tdo', 1), ('output', 'tdo_oe', 1)]),
        'periph_jtag_mon': ('JtagMonitor',
            {'IR_TOTAL': 4, 'DEVICES': 1, 'TCO_MAX_PS': 10000},
            [('input', 'wake', 1), ('input', 'tck', 1), ('input', 'tms', 1), ('input', 'tdi', 1), ('input', 'tdo', 1), ('input', 'tdo_oe', 1), ('output', 'viol', 32)]),
    },
    'spi': {
        'periph_spi_ctrl': ('SpiController',
            {'MODE': 0, 'LSB': 0, 'HALF_PS': 50000, 'SCRIPT': 0, 'N': 40, 'SEED': 1, 'SIZE_LOG2': 20, 'START_PS': 2000000},
            [('input', 'wake', 1), ('input', 'io', 4), ('output', 'sclk', 1), ('output', 'cs_n', 1), ('output', 'io_o', 4),
             ('output', 'io_oe', 4), ('output', 'done', 1), ('output', 'fail', 1)]),
        'periph_spi_flash': ('SpiFlash',
            {'MODE': 0, 'SIZE_LOG2': 20, 'DIV': 200, 'TCO_PS': 3000},
            [('input', 'wake', 1), ('input', 'sclk', 1), ('input', 'cs_n', 1), ('input', 'io', 4), ('output', 'io_o', 4), ('output', 'io_oe', 4)]),
        'periph_spi_mon': ('SpiMonitor',
            {'MODE': 0, 'FLASH': 0, 'MIN_PERIOD_PS': 7519, 'SRP': 0},
            [('input', 'wake', 1), ('input', 'sclk', 1), ('input', 'cs_n', 1), ('input', 'io', 4), ('input', 'c_oe', 4),
             ('input', 't_oe', 4), ('output', 'viol', 32)]),
    },
    'sd': {
        'periph_sd_host': ('SdHost',
            {'SPI': 0, 'BUS4': 0, 'HC': 0, 'CRC': 0, 'FAT': 0},
            [('input', 'wake', 1), ('input', 'cmd', 1), ('input', 'dat', 4), ('output', 'clk', 1), ('output', 'cmd_o', 1), ('output', 'cmd_oe', 1),
             ('output', 'dat_o', 4), ('output', 'dat_oe', 4), ('output', 'done', 1), ('output', 'fail', 1)]),
        'periph_sd_card': ('SdCard',
            {'SPI': 0, 'BUS4': 0, 'HC': 0, 'CRC': 0, 'FAT': 0},
            [('input', 'wake', 1), ('input', 'clk', 1), ('input', 'cmd', 1), ('input', 'dat', 4), ('output', 'cmd_o', 1), ('output', 'cmd_oe', 1),
             ('output', 'dat_o', 4), ('output', 'dat_oe', 4)]),
        'periph_sd_mon': ('SdMonitor',
            {'SPI': 0, 'BUS4': 0, 'HC': 0, 'CRC': 0, 'FAT': 0},
            [('input', 'wake', 1), ('input', 'clk', 1), ('input', 'cmd', 1), ('input', 'dat', 4), ('input', 'h_cmd_oe', 1), ('input', 'h_dat_oe', 4),
             ('input', 'c_cmd_oe', 1), ('input', 'c_dat_oe', 4), ('output', 'viol', 32)]),
    },
    'i2c': {
        'periph_i2c_ctrl': ('I2cController',
            {'MODE': 1, 'HZ': 400000, 'SCRIPT': 0, 'N': 40, 'SEED': 1, 'ADDR': 42, 'REG_LO': 0, 'REG_HI': 15, 'GC': 0, 'BIG': 0, 'HS': 0, 'HSBASE': 0, 'HSHZ': 0, 'START_PS': 2000000},
            [('input', 'wake', 1), ('input', 'scl', 1), ('input', 'sda', 1),
             ('output', 'scl_lo', 1), ('output', 'sda_lo', 1), ('output', 'done', 1), ('output', 'fail', 1)]),
        'periph_i2c_tgt': ('I2cTarget',
            {'KIND': 0, 'ADDR': 42, 'GC': 0, 'STRETCH_PS': 0, 'SDA_DELAY_PS': 0, 'TWC_PS': 200000000},
            [('input', 'wake', 1), ('input', 'scl', 1), ('input', 'sda', 1), ('output', 'scl_lo', 1), ('output', 'sda_lo', 1)]),
        'periph_i2c_mon': ('I2cMonitor',
            {'MODE': 1, 'ASSUME_NO_STRETCH': 1, 'HS': 0},
            [('input', 'wake', 1), ('input', 'scl', 1), ('input', 'sda', 1), ('output', 'viol', 32)]),
    },
}


def decl(d, w, n):
    return f'{d} [{w - 1}:0] {n}' if w > 1 else f'{d} {n}'


def emit(protos):
    L = ['// Generated by tools/periph/gen_shell.py. Do not edit.',
         '// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.',
         '`timescale 1ps/1ps', '']
    for p in protos:
        for mod, (cls, params, ports) in MODULES[p].items():
            L.append(f'(* carc_foreign = "periph_carc::{cls}" *)')
            L.append(f'module {mod} #(')
            allp = dict(params)
            allp.update(COMMON)
            L.append(',\n'.join(f'  parameter longint {k} = {v}' for k, v in allp.items()))
            L.append(') (')
            L.append(',\n'.join('  ' + decl(d, w, n) for d, n, w in ports))
            L += [');', 'endmodule', '']
    return '\n'.join(L)


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument('--out', required=True)
    ap.add_argument('--proto', action='append', choices=sorted(MODULES))
    a = ap.parse_args()
    text = emit(a.proto or sorted(MODULES))
    with open(a.out, 'w') as f:
        f.write(text)


if __name__ == '__main__':
    main()
