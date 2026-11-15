#!/usr/bin/env python3
"""v9-c910: write a probe testbench (tb.v + hierarchical $display probe) for XuanTie-C910 and build it with
tools/bench/rtlmeter_carc.py (FILE_SUBST=tb.v=<out>, ONLY_TESTS=hello, SKIP_REF=1, RTLMETER_COMPAT=0 | two-state).

gen_probe.py <out tb.v> change   [modules...]   per-cycle change log "PRC cyc name value" of every port of the core's
                                                 main units (compare ours vs the two-state control, ours' X = wildcard)
gen_probe.py <out tb.v> window LO HI inst:module...   full port/reg dump "PRW cyc name value" for cycles LO..HI
Example inst for the IDU: x_ct_top_0.x_ct_core.x_ct_idu_top.x_ct_idu_id_dp:ct_idu_id_dp
"""
import re, sys
S = "/mnt/bulk/carc-bench/rtlmeter/designs/XuanTie-C910/src/"
CORE = "x_ct_top_0.x_ct_core."
MODS = [(CORE + "x_ct_ifu_top", "ct_ifu_top"), (CORE + "x_ct_idu_top", "ct_idu_top"), (CORE + "x_ct_iu_top", "ct_iu_top"),
        (CORE + "x_ct_lsu_top", "ct_lsu_top"), (CORE + "x_ct_rtu_top", "ct_rtu_top"), (CORE + "x_ct_cp0_top", "ct_cp0_top"),
        (CORE + "x_ct_vfpu_top", "ct_vfpu_top"), ("x_ct_top_0.x_ct_mmu_top", "ct_mmu_top"), ("x_ct_top_0.x_ct_biu_top", "ct_biu_top")]
DECL = re.compile(r"^\s*(?:input|output|inout|wire|reg)\s+(?:wire\s+|reg\s+)?(\[[^\]]*\]\s*)?([A-Za-z_][A-Za-z0-9_]*)\s*;", re.M)


def sigs(inst, mod, regs):
    t = open(S + mod + ".v").read()
    seen = set()
    for m in DECL.finditer(t):
        rng, nm = m.group(1), m.group(2)
        if nm in seen or (rng and not re.match(r"\[\s*\d+\s*:\s*\d+\s*\]", rng.strip())):
            continue
        if not regs and not re.match(r"\s*(input|output|inout)", m.group(0)):
            continue
        seen.add(nm)
        w = 1
        if rng:
            r = re.match(r"\[\s*(\d+)\s*:\s*(\d+)\]", rng.strip())
            w = int(r.group(1)) - int(r.group(2)) + 1
        yield nm, w


def main():
    out, mode = sys.argv[1], sys.argv[2]
    src = open(S + "tb.v").read()
    decl, body = [], []
    if mode == "change":
        i = 0
        for inst, mod in MODS:
            for nm, w in sigs(inst, mod, False):
                decl.append("  reg [%d:0] pv%d;" % (w - 1, i))
                sig = "`CPU_TOP.%s.%s" % (inst, nm)
                body.append('    if (%s !== pv%d) begin $display("PRC %%0d %s.%s %%h", pr_cyc, %s); pv%d = %s; end'
                            % (sig, i, inst.split(".")[-1], nm, sig, i, sig))
                i += 1
        gate = "pr_cyc >= 30"
        end = 4230
    else:
        lo, hi = int(sys.argv[3]), int(sys.argv[4])
        for spec in sys.argv[5:]:
            inst, mod = spec.split(":")
            for nm, w in sigs("x_ct_top_0.x_ct_core." + inst if not inst.startswith("x_ct_top") else inst, mod, True):
                path = inst if inst.startswith("x_ct_top") else "x_ct_top_0.x_ct_core." + inst
                body.append('    $display("PRW %%0d %s.%s %%h", pr_cyc, `CPU_TOP.%s.%s);' % (mod, nm, path, nm))
        gate = "pr_cyc >= %d && pr_cyc <= %d" % (lo, hi)
        end = hi + 1
    probe = """
  integer pr_cyc = 0;
%s
  task pr_scan;
  begin
%s
  end
  endtask
  always @(posedge clk) begin
    pr_cyc <= pr_cyc + 1;
    if (%s) pr_scan;
    if (pr_cyc == %d) begin $display("PRDONE"); $finish; end
  end
""" % ("\n".join(decl), "\n".join(body), gate, end)
    k = '`include "__rtlmeter_top_include.vh"'
    assert k in src
    open(out, "w").write(src.replace(k, probe + k))


main()
