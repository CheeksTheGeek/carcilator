#!/usr/bin/env python3
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
"""Generate a standalone LiteDRAM core around a LiteDRAM SIMULATION PHY (LPDDR4SimPHY / LPDDR5SimPHY) as Verilog, into a scratch directory.

LiteDRAM's own generator (litedram.gen / litedram_gen) has no branch for these PHYs: they exist for LiteDRAM's Verilator co-simulation (litedram/phy/lpddr4/simsoc.py,
litedram/phy/lpddr5/simsoc.py). This script is that SoC with the soft CPU, the UART and the Migen DRAM simulator (LPDDR4Sim / LPDDR5Sim) removed and what the
standalone generator gives its cores added: a Wishbone slave for the CSR bus (the bench runs the BIOS' initialisation sequence through it), a native user port,
`init_done`, and the DRAM pins as plain ports (every tri-state pad split into `<name>_o` / `<name>_i` / `<name>_oe`). The PHY is LiteDRAM's, unmodified.

Usage (in the venv of tools/oss/litedram_env.sh):
  litedram_simphy.py --phy lpddr4|lpddr5 --sys-mhz <f> --out <dir> [--name litedram_core]
Writes <dir>/gateware/<name>.v, <dir>/software/include/generated/*.h (csr, sdram_phy, soc, mem) and <dir>/csr.csv.
The clock input ports of the core (the simulation PHY serialises with five related clocks) are named <clock>_clk; the bench makes them.
"""
import argparse
import os

from migen import *

from litex.build.generic_platform import Pins, Subsignal
from litex.soc.integration.soc import SoCCore
from litex.soc.integration.builder import Builder
from litex.soc.interconnect import wishbone

from litedram import modules as litedram_modules
from litedram.core.controller import ControllerSettings
from litedram.gen import LiteDRAMCoreControl, get_native_user_port_ios
from litedram.phy.sim_utils import Clocks, CRG, Platform


def lpddr4_pads():
    return ("lpddr4", 0,
        Subsignal("clk",     Pins(1)),
        Subsignal("cke",     Pins(1)),
        Subsignal("odt",     Pins(1)),
        Subsignal("reset_n", Pins(1)),
        Subsignal("cs",      Pins(1)),
        Subsignal("ca",      Pins(6)),
        Subsignal("dq_o",    Pins(16)), Subsignal("dq_i",  Pins(16)), Subsignal("dq_oe",  Pins(1)),
        Subsignal("dqs_o",   Pins(2)),  Subsignal("dqs_i", Pins(2)),  Subsignal("dqs_oe", Pins(1)),
        Subsignal("dmi_o",   Pins(2)),  Subsignal("dmi_i", Pins(2)),  Subsignal("dmi_oe", Pins(1)),
    )


def lpddr5_pads():
    return ("lpddr5", 0,
        Subsignal("reset_n", Pins(1)),
        Subsignal("ck",      Pins(1)),
        Subsignal("cs",      Pins(1)),
        Subsignal("ca",      Pins(7)),
        Subsignal("dq_o",    Pins(16)), Subsignal("dq_i",    Pins(16)), Subsignal("dq_oe",    Pins(1)),
        Subsignal("wck",     Pins(2)),
        Subsignal("rdqs_o",  Pins(2)),  Subsignal("rdqs_i",  Pins(2)),  Subsignal("rdqs_oe",  Pins(1)),
        Subsignal("dmi_o",   Pins(2)),  Subsignal("dmi_i",   Pins(2)),  Subsignal("dmi_oe",   Pins(1)),
    )


def lpddr5_clocks(f, wck_ck_ratio=2, dfi_converter_ratio=1):
    # litedram/phy/lpddr5/simsoc.py get_clocks(), unchanged
    defs = {"phy": dfi_converter_ratio, "ck": dfi_converter_ratio, "ck_ddr": 2 * dfi_converter_ratio, "ca_ddr": 4 * dfi_converter_ratio,
            "wck_ddr": 2 * wck_ck_ratio * dfi_converter_ratio}
    clocks = {"sys": dict(freq_hz=f)}
    for name, ratio in defs.items():
        clocks[f"sys{ratio}x"] = dict(freq_hz=ratio * f)
        clocks[f"sys{ratio}x_180"] = dict(freq_hz=ratio * f, phase_deg=180)
    return Clocks(clocks)


def lpddr4_clocks(f):
    return Clocks({
        "sys":          dict(freq_hz=f),
        "sys8x":        dict(freq_hz=8 * f),
        "sys8x_ddr":    dict(freq_hz=2 * 8 * f),
        "sys8x_90":     dict(freq_hz=8 * f, phase_deg=90),
        "sys8x_90_ddr": dict(freq_hz=2 * 8 * f, phase_deg=2 * 90),
    })


class Core(SoCCore):
    def __init__(self, platform, clocks, phy_name, sys_clk_freq):
        platform.add_extension([("init_done", 0, Pins(1)), ("init_error", 0, Pins(1)), ("user_clk", 0, Pins(1)), ("user_rst", 0, Pins(1))])
        SoCCore.__init__(self, platform, clk_freq=sys_clk_freq, cpu_type=None, integrated_rom_size=0, integrated_sram_size=0,
                         with_timer=False, with_ctrl=False, with_uart=False, csr_data_width=32, ident="")
        self.submodules.crg = CRG(platform, clocks)
        if phy_name == "lpddr4":
            from litedram.phy.lpddr4.simphy import LPDDR4SimPHY
            module = litedram_modules.MT53E256M16D1(sys_clk_freq, "1:8")
            pads = platform.request("lpddr4")
            self.submodules.ddrphy = phy = LPDDR4SimPHY(sys_clk_freq=sys_clk_freq, aligned_reset_zero=True, masked_write=True)
            outs = ["clk", "cke", "odt", "reset_n", "cs", "ca", "dq_o", "dqs_o", "dmi_o", "dq_oe", "dqs_oe", "dmi_oe"]
            ins = ["dq_i", "dqs_i", "dmi_i"]
        else:
            # the LPDDR5 simulation SoC (litedram/phy/lpddr5/simsoc.py) with 1:1 DFI (no rate converter), WCK:CK 2:1: its example module and PHY unchanged
            from litedram.phy.lpddr5.simphy import LPDDR5SimPHY
            from litedram.phy.lpddr5.simsoc import LPDDR5ExampleModule
            module = LPDDR5ExampleModule(sys_clk_freq, "1:1")
            pads = platform.request("lpddr5")
            self.submodules.ddrphy = phy = LPDDR5SimPHY(sys_clk_freq=sys_clk_freq, aligned_reset_zero=True, masked_write=True, wck_ck_ratio=2)
            outs = ["ck", "cs", "ca", "dq_o", "wck", "rdqs_o", "dmi_o", "reset_n", "dq_oe", "rdqs_oe", "dmi_oe"]
            ins = ["dq_i", "rdqs_i", "dmi_i"]
        for p in outs:
            self.comb += getattr(pads, p).eq(getattr(phy.pads, p))
        for p in ins:
            self.comb += getattr(phy.pads, p).eq(getattr(pads, p))
        settings = ControllerSettings()
        settings.auto_precharge = False
        settings.with_refresh = True
        self.add_sdram("sdram", phy=phy, module=module, size=0x01000000, with_soc_interconnect=False, l2_cache_size=8, l2_cache_min_data_width=0,
                       controller_settings=settings)
        # DRAM control / status and the CSR bus as a Wishbone slave (the bench is its master)
        self.ddrctrl = LiteDRAMCoreControl()
        self.comb += platform.request("init_done").eq(self.ddrctrl.init_done.storage)
        self.comb += platform.request("init_error").eq(self.ddrctrl.init_error.storage)
        wb_bus = wishbone.Interface()
        self.bus.add_master(master=wb_bus)
        platform.add_extension(wb_bus.get_ios("wb_ctrl"))
        self.comb += wb_bus.connect_to_pads(platform.request("wb_ctrl"), mode="slave")
        self.comb += platform.request("user_clk").eq(ClockSignal())
        self.comb += platform.request("user_rst").eq(ResetSignal())
        # one native user port
        user_port = self.sdram.crossbar.get_port()
        platform.add_extension(get_native_user_port_ios("native_0", user_port.address_width, user_port.data_width))
        io = platform.request("user_port_native_0")
        self.comb += [
            user_port.cmd.valid.eq(io.cmd_valid), io.cmd_ready.eq(user_port.cmd.ready), user_port.cmd.we.eq(io.cmd_we), user_port.cmd.addr.eq(io.cmd_addr),
            user_port.wdata.valid.eq(io.wdata_valid), io.wdata_ready.eq(user_port.wdata.ready), user_port.wdata.we.eq(io.wdata_we), user_port.wdata.data.eq(io.wdata_data),
            io.rdata_valid.eq(user_port.rdata.valid), user_port.rdata.ready.eq(io.rdata_ready), io.rdata_data.eq(user_port.rdata.data),
        ]


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--phy", default="lpddr4", choices=("lpddr4", "lpddr5"))
    ap.add_argument("--sys-mhz", type=float, required=True)
    ap.add_argument("--out", required=True)
    ap.add_argument("--name", default="litedram_core")
    a = ap.parse_args()
    f = a.sys_mhz * 1e6
    clocks = lpddr4_clocks(f) if a.phy == "lpddr4" else lpddr5_clocks(f)
    io = [lpddr4_pads() if a.phy == "lpddr4" else lpddr5_pads()]
    platform = Platform(io, clocks)
    soc = Core(platform, clocks, a.phy, f)
    builder = Builder(soc, output_dir=a.out, compile_gateware=False, compile_software=False, generate_doc=False, csr_csv=os.path.join(a.out, "csr.csv"))
    try:
        builder.build(build_name=a.name)
    except ImportError as e:
        # the simulation toolchain then writes a Verilator harness, which needs a data package that is not installed; the Verilog and the headers are written by then
        if "tapcfg" not in str(e) or not os.path.exists(os.path.join(a.out, "gateware", a.name + ".v")):
            raise
    g = os.path.join(a.out, "gateware")
    for fn in ["build_%s.sh" % a.name, "sim_header.h", "sim_init.cpp", "variables.mak"]:
        p = os.path.join(g, fn)
        if os.path.exists(p):
            os.remove(p)


if __name__ == "__main__":
    main()
