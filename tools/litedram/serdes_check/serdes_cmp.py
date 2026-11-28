#!/usr/bin/env python3
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
"""Analyse a tb_serdes.sv trace: OSERDES latency/bit order, ISERDES latency/bit order, reset recovery.

usage: serdes_cmp.py <DW> <trace>  [--ref <trace>]   (prints one summary; with --ref also compares the summaries)
Time unit: one tick = 625 ps = half a CK period (one DDR slot). Latencies are in ticks measured from the CLKDIV
rising edge that samples D (OSERDES) or from the CLKDIV edge that publishes Q (ISERDES, negative = earlier bits).
"""
import sys

def parse(path):
    od, os_, ib, iq, rs, marks = {}, {}, {}, {}, [], []
    for l in open(path):
        f = l.split()
        if not f:
            continue
        if f[0] == "OD": od[int(f[1])] = int(f[2], 16)
        elif f[0] == "OS": os_[int(f[1])] = int(f[2])
        elif f[0] == "IB": ib[int(f[1])] = int(f[2])
        elif f[0] == "IQ": iq[int(f[1])] = int(f[2], 16)
        elif f[0] == "RS": rs.append((int(f[1]), f[2], f[3]))
        elif f[0] in ("RST+", "RST-"): marks.append((f[0], int(f[1])))
    return od, os_, ib, iq, rs, marks

def tick(t):
    return (t - 625 + 312) // 625

def summarize(dw, path):
    od, os_, ib, iq, rs, marks = parse(path)
    rel = [t for m, t in marks if m == "RST-"]
    rst_on = [t for m, t in marks if m == "RST+"]
    res = {}
    stream = {tick(t): b for t, b in os_.items()}
    # --- OSERDES: first window (before RST+) -----------------------------------------------------------------
    w0 = [t for t in sorted(od) if rel[0] < t < rst_on[0] - 5000]
    hits = {}
    for L in range(-8, 40):
        ok = [all(stream.get(tick(t) + L + j) == (od[t] >> j) & 1 for j in range(dw)) for t in w0]
        hits[L] = ok
    best = [(L, sum(v)) for L, v in hits.items() if sum(v) >= max(1, len(w0) - 4)]
    best.sort(key=lambda x: -x[1])
    res["oserdes_latency_ticks"] = best[0][0] if best else None
    L = res["oserdes_latency_ticks"]
    if L is not None:
        ok = hits[L]
        res["oserdes_first_good_word_after_release"] = ok.index(True)
        res["oserdes_words_ok"] = f"{sum(ok)}/{len(ok)}"
        # reversed-order check
        rev = sum(all(stream.get(tick(t) + L + j) == (od[t] >> (dw - 1 - j)) & 1 for j in range(dw)) for t in w0)
        res["oserdes_reverse_order_matches"] = rev
    # --- OSERDES / ISERDES reset ------------------------------------------------------------------------------
    res["rst_cycles_with_nonzero_oq_or_q"] = sum(1 for t, oq, q in rs if t > rel[0] and (oq != "0" or int(q, 16) != 0))
    during = [(t, oq, q) for t, oq, q in rs if rst_on[0] < t < rel[1] + 1]
    res["during_rst_oq_q"] = sorted(set((oq, q) for _, oq, q in during))
    # --- ISERDES ------------------------------------------------------------------------------------------------
    ibs = {tick(t): b for t, b in ib.items()}
    q0 = [t for t in sorted(iq) if rel[0] < t < rst_on[0] - 5000]
    mask = (1 << dw) - 1
    hits = {}
    for a in range(-24, 8):
        hits[a] = [all(ibs.get(tick(t) + a + j) == (iq[t] >> j) & 1 for j in range(dw)) for t in q0]
    cand = [(a, sum(v)) for a, v in hits.items() if sum(v) >= max(1, len(q0) - 4)]
    cand.sort(key=lambda x: -x[1])
    res["iserdes_first_bit_tick_vs_edge"] = cand[0][0] if cand else None
    a = res["iserdes_first_bit_tick_vs_edge"]
    if a is not None:
        ok = hits[a]
        res["iserdes_first_good_word_after_release"] = ok.index(True)
        res["iserdes_words_ok"] = f"{sum(ok)}/{len(ok)}"
        rev = sum(all(ibs.get(tick(t) + a + j) == (iq[t] >> (dw - 1 - j)) & 1 for j in range(dw)) for t in q0)
        res["iserdes_reverse_order_matches"] = rev
    # --- recovery after the 3-cycle RST pulse (second window) ----------------------------------------------------
    if L is not None:
        w1 = [t for t in sorted(od) if rel[1] <= t < rel[1] + 13 * 5000]
        ok = [all(stream.get(tick(t) + L + j) == (od[t] >> j) & 1 for j in range(dw)) for t in w1]
        res["oserdes_first_good_word_after_rst_pulse"] = ok.index(True) if True in ok else None
        res["oserdes_words_ok_after_rst_pulse"] = "".join("1" if x else "0" for x in ok)
    if a is not None:
        q1 = [t for t in sorted(iq) if rel[1] <= t < rel[1] + 13 * 5000]
        ok = [all(ibs.get(tick(t) + a + j) == (iq[t] >> j) & 1 for j in range(dw)) for t in q1]
        res["iserdes_words_ok_after_rst_pulse"] = "".join("1" if x else "0" for x in ok)
    return res

if __name__ == "__main__":
    dw = int(sys.argv[1]); a = summarize(dw, sys.argv[2])
    for k, v in a.items(): print(f"{k:42s} {v}")
    if "--ref" in sys.argv:
        b = summarize(dw, sys.argv[sys.argv.index("--ref") + 1])
        print("--- vs reference ---")
        bad = 0
        for k in a:
            if a[k] != b.get(k):
                bad += 1; print(f"MISMATCH {k}: ours={a[k]} ref={b.get(k)}")
        print("SERDES-MATCH" if not bad else f"SERDES-MISMATCH ({bad})")
