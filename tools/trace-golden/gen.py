#!/usr/bin/env -S uv run --script
# /// script
# requires-python = ">=3.10"
# dependencies = []
# ///
"""Generate crates/carcilator-trace/tests/golden/<scenario>.{vcd,fst,saif}.

Oracle: the UNMODIFIED reference verilated_vcd_c / verilated_fst_c (+ fstcpp) /
verilated_saif_c (copied to ref/), compiled with g++ against stubs/ and driven by
driver.cpp, which replays a scenario file (the same files the Rust tests replay).
This script (1) writes the seeded random scenario, (2) builds the driver, (3) runs every
crates/carcilator-trace/tests/scenarios/*.scn through it for each of the three formats.

Usage:  tools/trace-golden/gen.py [--keep-build]      (needs g++, liblz4.so.1, zlib; TMPDIR honoured)
"""
import os
import random
import subprocess
import sys
import tempfile
from pathlib import Path

HERE = Path(__file__).resolve().parent
ROOT = HERE.parent.parent
CRATE = ROOT / "crates/carcilator-trace"
SCN = CRATE / "tests/scenarios"
GOLD = CRATE / "tests/golden"
LZ4 = "/usr/lib/x86_64-linux-gnu/liblz4.so.1"

SOURCES = ["verilated", "verilated_threads", "verilated_vcd_c", "verilated_fst_c", "verilated_saif_c"]


# ---- seeded random scenario -----------------------------------------------
def hexval(rng, bits):
    nd = (bits + 3) // 4
    v = rng.getrandbits(bits)
    if rng.random() < 0.15:
        v = 0
    elif rng.random() < 0.1:
        v = (1 << bits) - 1
    return format(v, "x").zfill(nd)


def write_random(path):
    """Many widths, nested scopes, ~600 steps: crosses VCD write-buffer flush points and
    FST wave-block flushes.  Every code is assigned in the first dump."""
    rng = random.Random(0x5EED_7A4C)
    lines = ["# Seeded random scenario (written by tools/trace-golden/gen.py).",
             "timeunit 1ns", "timeres 1ps"]
    sigs = []  # (code, form, bits)
    body = []
    code = 1
    depth_names = ["top"]
    body.append("push top module 0 0")
    for scope in range(5):
        body.append(f"push s{scope} module 0 0")
        for k in range(14):
            kind = rng.choice(["bit", "bus", "bus", "bus", "quad", "wide", "double", "event"])
            name = f"n{scope}_{k}"
            if kind == "bit":
                bits, span = 1, 1
                body.append(f"decl {code} {name} bit 0 0 -1 var none logic 0")
            elif kind == "event":
                bits, span = 1, 1
                body.append(f"decl {code} {name} event 0 0 -1 var none event 0")
            elif kind == "bus":
                bits = rng.choice([1, 2, 3, 7, 8, 9, 15, 16, 17, 31, 32])
                span = 1
                body.append(f"decl {code} {name} bus {bits - 1} 0 -1 var none logic 0")
            elif kind == "quad":
                bits = rng.choice([33, 40, 63, 64])
                span = 2
                body.append(f"decl {code} {name} quad {bits - 1} 0 -1 var none longint 0")
            elif kind == "wide":
                bits = rng.choice([65, 96, 100, 128, 129, 200, 257])
                span = (bits + 31) // 32
                body.append(f"decl {code} {name} wide {bits - 1} 0 -1 var none logic 0")
            else:
                bits, span = 64, 2
                body.append(f"decl {code} {name} double 63 0 -1 var none double 0")
            sigs.append((code, kind, bits))
            code += span
        body.append("pop")
    body.append("pop")
    lines.append(f"codes {code - 1}")
    lines += body

    def emit(c, kind, bits):
        if kind == "event":
            return f"e {c}"
        if kind == "double":
            bitsv = rng.choice([0x3FF0000000000000, 0xC000000000000000, 0x4009000000000000,
                                rng.getrandbits(52) | (0x3FF << 52), 0, 0x8000000000000000])
            return f"d {c} {bitsv:016x}"
        return f"v {c} {hexval(rng, bits)}"

    t = 0
    for step in range(600):
        lines.append(f"dump {t}")
        for c, kind, bits in sigs:
            if step == 0 or rng.random() < 0.3:
                lines.append(emit(c, kind, bits))
        if step in (150, 400):
            lines.append("flush")
        t += rng.choice([1, 1, 2, 5, 10, 1000])
    lines.append("close")
    path.write_text("\n".join(lines) + "\n")


# ---- driver build ----------------------------------------------------------
def build(work):
    ref = HERE / "ref"
    objs = []
    for s in SOURCES:
        o = work / f"{s}.o"
        subprocess.run(["g++", "-std=c++20", "-O1", "-w", "-pthread", f"-I{ref}",
                        f"-I{HERE / 'stubs'}", "-c", str(ref / f"{s}.cpp"), "-o", str(o)],
                       check=True, cwd=ref)
        objs.append(str(o))
    d = work / "driver.o"
    subprocess.run(["g++", "-std=c++20", "-O1", "-w", "-pthread", f"-I{ref}",
                    f"-I{HERE / 'stubs'}", "-c", str(HERE / "driver.cpp"), "-o", str(d)],
                   check=True, cwd=ref)
    exe = work / "driver"
    subprocess.run(["g++", "-pthread", "-o", str(exe), str(d), *objs, LZ4, "-lz"], check=True)
    return exe


def main():
    write_random(SCN / "random.scn")
    GOLD.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory() as td:
        work = Path(td)
        exe = build(work)
        for scn in sorted(SCN.glob("*.scn")):
            for fmt in ("vcd", "fst", "saif"):
                out = GOLD / f"{scn.stem}.{fmt}"
                subprocess.run([str(exe), str(scn), fmt, str(out)], check=True)
                print(f"{out.relative_to(ROOT)}  {out.stat().st_size} bytes")


if __name__ == "__main__":
    main()
