#!/usr/bin/env python3
"""Render s1_matrix.jsonl as markdown tables.  Usage: report.py [jsonl] [scale-prefix ...]
Rows whose wall time exceeds 60% of CPU time on a build that should be parallel are not flagged
automatically; the load columns (load at start of clean build) are printed so contended rows are visible."""
import json
import sys

path = sys.argv[1] if len(sys.argv) > 1 else "/mnt/bulk/carc-bench/results/s1_matrix.jsonl"
rows = [json.loads(l) for l in open(path)]
want = sys.argv[2:]


def fmt(x):
    return "%.1f" % x


print("| variant | config | clean wall s | clean CPU s | load | incr wall s | incr CPU s | noop s | model text KB | ns/cycle | peak RSS MB |")
print("|---|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|")
for r in rows:
    if want and not any(r["variant"].startswith(w + "-") for w in want):
        continue
    c = r["clean"]
    i = r.get("incr_one_def")
    n = r.get("noop")
    if not c["ok"]:
        print("| %s | %s | FAILED | | | | | | | | |" % (r["variant"], r["tag"]))
        continue
    print(
        "| %s | %s | %s | %s | %s | %s | %s | %s | %s | %s | %s |"
        % (
            r["variant"],
            r["tag"],
            fmt(c["wall"]),
            fmt(c["cpu"]),
            c["load0"],
            fmt(i["wall"]) if i else "-",
            fmt(i["cpu"]) if i else "-",
            ("%.2f" % n["wall"]) if n else "-",
            "%d" % (r["model_text_bytes"] / 1000) if isinstance(r.get("model_text_bytes"), int) else "-",
            ("%.0f" % r["ns_per_cycle"]) if "ns_per_cycle" in r else "-",
            c["maxrss_mb"],
        )
    )
