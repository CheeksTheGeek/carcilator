"""Classify a stdout difference between our run and the Verilator reference (stdlib only).

`classify(cfg, ours, ref)` -> (kind, label, lines): kind is "same", "documented" (every differing line is one the docs
explain; label names the cause) or "differs" (lines = the unexplained differing lines, a real difference until proven
otherwise). `ours`/`ref` are line lists with the RTLMeter timestamp prefix and the `- ` statistics lines already removed.

Documented causes (docs/spikes/v10-calip.md):
* Caliptra: `caliptra_top_tb_soc_bfm.sv` draws `BootFSM_BrkPoint = $urandom_range(1,0)` at time 0. Verilator has already
  evaluated sixteen `force ... = $urandom()` right-hand sides (test-vector key-vault forces) by then, in its initial
  process, so its draw is a later element of the stream than ours (the LRM evaluates a force's RHS when the force runs).
  Ours draws 1 (breakpoint set: the BFM polls the flow status and writes BOOTFSM_GO), Verilator 0 (skips that step).
* Vortex, HammerBlade: reset-time X assertion messages that only a four-state simulator prints (v9-bench section 3 item 3).
"""
import difflib
import re

_CALIPTRA = [
    re.compile(r"^SoC: Polling Flow Status\.\.\.$"),
    re.compile(r"^\s*>>> SoC: Ready for Fuses deasserted after polling +\d+ times$"),
    re.compile(r"^SoC: Writing BootGo register$"),
    re.compile(r"^SoC: Breakpoint not set; skipping BOOTFSM_GO step$"),
]
_XASSERT = [re.compile(r"(?i)assert|^%(Error|Warning)")]
RULES = [
    ("Caliptra:", "BootFSM_BrkPoint $urandom_range draw (Verilator evaluates force RHS $urandom at time 0)", _CALIPTRA),
    ("Vortex", "reset-time X assertion messages (four-state)", _XASSERT),
    ("HammerBlade", "reset-time X assertion messages (four-state)", _XASSERT),
]


def classify(cfg, ours, ref):
    if ours == ref:
        return "same", "", []
    changed = [l[1:] for l in list(difflib.unified_diff(ref, ours, lineterm="", n=0))[2:] if l[:1] in "+-"]
    changed = [l for l in changed if l.strip()]  # blank lines follow the documented messages (display of `\n`)
    for prefix, label, pats in RULES:
        if cfg.startswith(prefix):
            bad = [l for l in changed if not any(p.search(l) for p in pats)]
            return ("documented", label, []) if not bad else ("differs", "", bad)
    return "differs", "", changed
