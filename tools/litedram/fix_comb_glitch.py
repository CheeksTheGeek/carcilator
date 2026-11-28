#!/usr/bin/env python3
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
"""Post-generation patch for LiteX-emitted Verilog: remove intra-process glitches of `always @(*)` blocks (F6).

LiteX emits every combinational FSM as ONE `always @(*)` block that first assigns a default to each output and then
overrides it, all with blocking assignments:

    always @(*) begin
        main_cmd_ready = 1'd0;                 // default
        ...
        case (state) 2'd2: begin main_cmd_ready = 1'd1; ...
    end

Every blocking assignment is a separate value change on the variable. When the final value equals the previous one the
variable still sees 1 -> 0 -> 1, i.e. two events, and an event-driven simulator wakes every process sensitive to it.
Two such blocks that read each other's outputs (refresher: cmd_ready in, cmd_valid/cmd_last out; multiplexer: cmd_last
in, cmd_ready out) then ping-pong in zero time forever (LiteDRAM refresh, 9.17 us after sys_clk starts; iverilog and
Carcilator both hang). Hardware and levelised simulators (Verilator) never see the intermediate values.

F8 (same script, second part): all `always @(*)` become `always_comb` so they run at time 0.

The fix keeps the RTL semantics and removes the glitch: inside any block that assigns a variable more than once, every
assigned variable `X` is replaced by a block-private shadow `X_cmb`, and `X = X_cmb;` is executed once at the end, so each
output changes at most once per evaluation. Blocks with indexed left-hand sides (`x[i] = ...`) keep those variables as they
are (only the whole-variable outputs are shadowed).

usage: fix_comb_glitch.py <litedram_core.v>   (rewrites in place, prints a count)
"""
import re
import sys

path = sys.argv[1]
lines = open(path).read().split("\n")
decl = {}
for i, l in enumerate(lines):
    m = re.match(r"^reg\s+((?:signed\s+)?(?:\[[^\]]+\]\s*)?(?:signed\s+)?)(\w+)\s*(=[^;]*)?;\s*$", l)
    if m:
        decl[m.group(2)] = m.group(1).strip()

asg = re.compile(r"^\s*(\w+)(\[[^\]]*\])?\s*=\s")
out, i, nblocks, nvars = [], 0, 0, 0
while i < len(lines):
    if lines[i] != "always @(*) begin":
        out.append(lines[i]); i += 1; continue
    j = i + 1
    while lines[j] != "end":
        j += 1
    body = lines[i + 1:j]
    cnt, indexed = {}, set()
    for l in body:
        m = asg.match(l)
        if m and m.group(1) not in ("if", "case", "end", "else"):
            if m.group(2):
                indexed.add(m.group(1))
            cnt[m.group(1)] = cnt.get(m.group(1), 0) + 1
    if not any(c > 1 for c in cnt.values()):
        out.extend(lines[i:j + 1]); i = j + 1; continue
    names = [n for n in cnt if n not in indexed and cnt[n] > 0]
    if not names:
        out.extend(lines[i:j + 1]); i = j + 1; continue
    for n in names:
        assert n in decl, f"no reg declaration for {n} (block at line {i + 1})"
    rx = re.compile(r"\b(" + "|".join(map(re.escape, names)) + r")\b")
    for n in names:
        out.append(f"reg {decl[n]} {n}_cmb;".replace("reg  ", "reg "))
    out.append("always @(*) begin")
    out.extend(rx.sub(lambda m: m.group(1) + "_cmb", l) for l in body)
    for n in names:
        out.append(f"    {n} = {n}_cmb;")
    out.append("end")
    nblocks += 1; nvars += len(names)
    i = j + 1
# Second part (F8): `always @(*)` is NOT evaluated at time 0, so every combinational output keeps its register initialiser (LiteX's
# reset value, e.g. dqspattern_o = 8'd0 where the logic says 8'h55) until the first input event; synthesis sees plain combinational
# logic. `always_comb` is evaluated once at time 0 (IEEE 1800 9.2.2.2) and has the same sensitivity otherwise.
text = "\n".join(out)
nall = text.count("always @(*) begin")
text = text.replace("always @(*) begin", "always_comb begin")
open(path, "w").write(text)
print(f"fix_comb_glitch: shadowed {nvars} outputs in {nblocks} always @(*) blocks; {nall} blocks turned into always_comb")
