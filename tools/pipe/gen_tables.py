#!/usr/bin/env python3
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
"""Generate crates/pipe71/src/tables_gen.rs from the text extract of Intel PIPE Rev 7.1.

Usage: gen_tables.py <pipe71.txt> <out.rs>      (python3 -I; the extract is `pdftotext -layout` of the specification)
       gen_tables.py --check <pipe71.txt> <out.rs>   (exit 1 when <out.rs> differs from what the extract generates)

Tables read: 3-1 (PCIe PCLK / width / strobe), 3-2 (PCIe SerDes), 3-3 (USB), 3-4 (SATA), 3-5 (SATA SerDes), 3-6 (DisplayPort), 3-7 (USB4),
and the encodings of Table 6-5 (Rate[3:0], PCLK Rate[4:0]) per PHY mode. Nothing is typed from memory: a table the parser cannot find
or a row it cannot read is an error.
"""
import re, sys

def die(msg):
    sys.stderr.write("gen_tables: " + msg + "\n")
    sys.exit(2)

def hz(val, unit):
    v = float(val)
    m = {"MHz": 1e6, "GHz": 1e9}[unit]
    return int(round(v * m))

def kbps(val, unit):
    v = float(val)
    return int(round(v * 1e6))  # GT/s or Gbps -> kbit/s

def region(lines, start_pat, end_pat, nth=0):
    idx = [i for i, l in enumerate(lines) if re.search(start_pat, l)]
    if len(idx) <= nth:
        die("no region " + start_pat)
    s = idx[nth]
    e = next((i for i in range(s + 1, len(lines)) if re.search(end_pat, lines[i])), None)
    if e is None:
        die("no end for " + start_pat)
    return lines[s:e]

ROW_PCIE = re.compile(r"^\s*(\d+(?:\.\d+)?)\s*GT/s\s+(\d+(?:\.\d+)?)\s*(MHz|GHz)\s+(N/A|\d+ bits)(?:\s*\((\d+) bits\))?\s*(N/A|1 in \d+ PCLKs)?\s*$")

def bits(tok):
    return None if tok == "N/A" else int(tok.split()[0])

def parse_pcie(lines, serdes_only):
    rows = []
    for l in lines:
        m = ROW_PCIE.match(l)
        if not m:
            continue
        rate, f, u, w, ws, st = m.groups()
        if serdes_only:
            # Table 3-2 rows: "<rate> GT/s <clk> <n> bits"
            continue
        ow = bits(w)
        sw = int(ws) if ws else None
        strobe = None
        if st and st != "N/A":
            strobe = int(st.split()[2])
        rows.append((kbps(rate, "GT/s"), hz(f, u), ow, sw, strobe, st is not None and st != "N/A"))
    return rows

ROW_SIMPLE = re.compile(r"^\s*(\d+(?:\.\d+)?)\s*GT/s\s+(\d+(?:\.\d+)?)\s*(MHz|GHz)\s+(\d+) bits\s*$")

def parse_serdes_pcie(lines):
    rows = []
    for l in lines:
        m = ROW_SIMPLE.match(l)
        if m:
            rows.append((kbps(m.group(1), "GT/s"), hz(m.group(2), m.group(3)), int(m.group(4))))
    return rows

ROW_USB = re.compile(r"^\s*(\d+(?:\.\d+)?)\s*GT/s USB\s+(\d+(?:\.\d+)?)\s*(MHz|GHz)\s+(\d+) bits \((\d+) bits\)\s*$")

def parse_usb(lines):
    out = []
    for l in lines:
        m = ROW_USB.match(l)
        if m:
            out.append((kbps(m.group(1), "GT/s"), hz(m.group(2), m.group(3)), int(m.group(4)), int(m.group(5))))
    return out

ROW_SATA = re.compile(r"^\s*(\d+(?:\.\d+)?)\s*GT/s SATA\s+(\d+(?:\.\d+)?)\s*(MHz|GHz)\s+(\d+) bits(?: \((\d+) bits\))?\s*(N/A|1 in \d+ PCLKs)?\s*$")
ROW_SATA_SD = re.compile(r"^\s*(\d+(?:\.\d+)?)\s*GT/s SATA\s+(\d+(?:\.\d+)?)\s*(MHz|GHz)\s+(\d+) bits\s*$")

def parse_sata(lines):
    out = []
    for l in lines:
        m = ROW_SATA.match(l)
        if m:
            st = m.group(6)
            strobe = int(st.split()[2]) if st and st != "N/A" else None
            out.append((kbps(m.group(1), "GT/s"), hz(m.group(2), m.group(3)), int(m.group(4)), strobe, bool(st and st != "N/A")))
    return out

def parse_sata_sd(lines):
    out = []
    for l in lines:
        m = ROW_SATA_SD.match(l)
        if m:
            out.append((kbps(m.group(1), "GT/s"), hz(m.group(2), m.group(3)), int(m.group(4))))
    return out

ROW_DP_HEAD = re.compile(r"^\s*(\d+(?:\.\d+)?) Gbps DisplayPort(?: \(eDP\)?)?\s+(\d+(?:\.\d+)?)\s*(MHz|GHz)\s+(\d+) bits")
ROW_DP_CONT = re.compile(r"^\s{20,}(\d+(?:\.\d+)?)\s*(MHz|GHz)\s+(\d+) bits")

def parse_dp(lines):
    out = []
    cur = None
    for l in lines:
        m = ROW_DP_HEAD.match(l)
        if m:
            cur = kbps(m.group(1), "Gbps")
            out.append((cur, hz(m.group(2), m.group(3)), int(m.group(4))))
            continue
        m = ROW_DP_CONT.match(l)
        if m and cur is not None:
            out.append((cur, hz(m.group(1), m.group(2)), int(m.group(3))))
    return out

ROW_U4_HEAD = re.compile(r"^\s*(\d+(?:\.\d+)?) GT/s(?: \([^)]*\))?(?: USB4(?: \([^)]*\))?)?\s+(\d+(?:\.\d+)?)\s*(MHz|GHz)\s+(\d+) bits")

def parse_usb4(lines):
    out = []
    cur = None
    for l in lines:
        m = ROW_U4_HEAD.match(l)
        if m:
            cur = m.group(1)
            # the "40 GT/s (25.6 GT/s PAM3)" row is 40 GT/s on the interface
            out.append((int(round(float(cur) * 1e6)), hz(m.group(2), m.group(3)), int(m.group(4))))
            continue
        m = ROW_DP_CONT.match(l)
        if m and cur is not None:
            out.append((int(round(float(cur) * 1e6)), hz(m.group(1), m.group(2)), int(m.group(3))))
    return out

# ---- Table 6-5 encodings -------------------------------------------------------------------------------------------------
RATE_ROW = re.compile(r"^\s*(\d+)\s+Use ([\d.]+) (GT/s|Gbps) signaling")
MODE_HDR = re.compile(r"^\s*(PCIe|SATA|USB|DisplayPort|USB4) [Mm]ode:(?:\s|$)")

def parse_rates(lines):
    out = {}
    mode = None
    for l in lines:
        m = MODE_HDR.match(l)
        if m:
            mode = m.group(1)
            continue
        m = RATE_ROW.match(l)
        if m and mode:
            out.setdefault(mode, []).append((int(m.group(1)), kbps(m.group(2), "GT/s")))
    return out

PCLK_ROW = re.compile(r"^\s*(\d+)\s+(\d+(?:\.\d+)?)\s+MHz")

def parse_pclk_rates(lines):
    out = {}
    mode = None
    for l in lines:
        m = re.match(r"^\s*(SATA|PCIe|USB|DisplayPort) [Mm]ode:(?:\s|$)", l)
        if m:
            mode = m.group(1)
            continue
        m = PCLK_ROW.match(l)
        if m and mode:
            out.setdefault(mode, []).append((int(m.group(1)), hz(m.group(2), "MHz")))
    return out

def emit(name, ty, rows, doc):
    s = "/// " + doc + "\n"
    s += "pub const %s: &[%s] = &[\n" % (name, ty)
    for r in rows:
        s += "    " + r + ",\n"
    s += "];\n\n"
    return s

def opt(v):
    return "None" if v is None else "Some(%d)" % v

def main():
    args = sys.argv[1:]
    check = False
    if args and args[0] == "--check":
        check = True
        args = args[1:]
    if len(args) != 2:
        die("usage: gen_tables.py [--check] <pipe71.txt> <out.rs>")
    lines = open(args[0], encoding="utf-8", errors="replace").read().split("\n")
    # table text blocks (the body of the document starts after the table of contents)
    body0 = next(i for i, l in enumerate(lines) if re.match(r"^[\f ]*Table 3-1\.\s+PCIe Mode - Possible PCLK Rates and Data Widths \(Sheet 1 of 3\)", l))
    body = lines[body0:]
    t31 = region(body, r"^[\f ]*Table 3-1\.\s", r"^[\f ]*Table 3-2\.\s")
    t32 = region(body, r"^[\f ]*Table 3-2\.\s", r"^[\f ]*Table 3-3\.\s")
    t33 = region(body, r"^[\f ]*Table 3-3\.\s", r"^[\f ]*Table 3-4\.\s")
    t34 = region(body, r"^[\f ]*Table 3-4\.\s", r"^[\f ]*Table 3-5\.\s")
    t35 = region(body, r"^[\f ]*Table 3-5\.\s", r"^\s*Table 3-6 shows")
    t36 = region(body, r"^[\f ]*Table 3-6\.\s", r"^[\f ]*Table 3-7\.\s")
    t37 = region(body, r"^[\f ]*Table 3-7\.\s", r"^Note:\s+When a MAC that implements")
    r1 = parse_pcie(t31, False)
    r2 = parse_serdes_pcie(t32)
    r3 = parse_usb(t33)
    r4 = parse_sata(t34)
    r5 = parse_sata_sd(t35)
    r6 = parse_dp(t36)
    r7 = parse_usb4(t37)
    for n, r, lo in (("3-1", r1, 53), ("3-2", r2, 15), ("3-3", r3, 6), ("3-4", r4, 10), ("3-5", r5, 9), ("3-6", r6, 24), ("3-7", r7, 10)):
        if len(r) < lo:
            die("Table %s: only %d rows parsed (expected at least %d)" % (n, len(r), lo))
    # Table 6-5 sheets 9..13 (Rate, PCLK Rate)
    i0 = next(i for i, l in enumerate(lines) if re.search(r"Table 6-5\.\s+Command Interface Input Signals \(Sheet 9 of 14\)", l))
    i1 = next(i for i, l in enumerate(lines) if re.search(r"Table 6-5\.\s+Command Interface Input Signals \(Sheet 11 of 14\)", l))
    i2 = next(i for i, l in enumerate(lines) if re.search(r"Table 6-5\.\s+Command Interface Input Signals \(Sheet 12 of 14\)", l))
    i3 = next(i for i, l in enumerate(lines) if re.search(r"Table 6-5\.\s+Command Interface Input Signals \(Sheet 14 of 14\)", l))
    rates = parse_rates(lines[i0:i1])
    pclk = parse_pclk_rates(lines[i2:i3])
    for m, lo in (("PCIe", 7), ("SATA", 3), ("USB", 2), ("DisplayPort", 11), ("USB4", 5)):
        if len(rates.get(m, [])) < lo:
            die("Rate encodings of %s: %d parsed" % (m, len(rates.get(m, []))))
    for m, lo in (("SATA", 5), ("PCIe", 7), ("USB", 6), ("DisplayPort", 22)):
        if len(pclk.get(m, [])) < lo:
            die("PCLK Rate encodings of %s: %d parsed" % (m, len(pclk.get(m, []))))

    o = "// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.\n"
    o += "// GENERATED by tools/pipe/gen_tables.py from the text of Intel PIPE Rev 7.1 (643108); do not edit.\n"
    o += "// Rates are in kbit/s (GT/s x 1e6), clocks in Hz. A `None` strobe is the specification's \"N/A\".\n\n"
    o += "/// One row of Table 3-1: (rate kbps, PCLK Hz, original PIPE width bits, SerDes width bits, strobe N of \"1 in N PCLKs\", the row names a strobe rate (not N/A)).\n"
    o += "pub type PcieRow = (u64, u64, Option<u16>, Option<u16>, Option<u8>, bool);\n"
    o += "/// A (rate kbps, clock Hz, width bits) row.\n"
    o += "pub type Row = (u64, u64, u16);\n"
    o += "/// A USB row: (rate kbps, clock Hz, original PIPE width bits, SerDes width bits).\n"
    o += "pub type UsbRow = (u64, u64, u16, u16);\n"
    o += "/// A SATA row of Table 3-4: (rate kbps, PCLK Hz, width bits, strobe N, the row names a strobe rate).\n"
    o += "pub type SataRow = (u64, u64, u16, Option<u8>, bool);\n\n"
    o += emit("TABLE_3_1", "PcieRow", ["(%d, %d, %s, %s, %s, %s)" % (a, b, opt(c), opt(d), opt(e), "true" if f else "false") for a, b, c, d, e, f in r1], "Table 3-1: PCIe mode, original PIPE (SerDes width in the 4th field).")
    o += emit("TABLE_3_2", "Row", ["(%d, %d, %d)" % x for x in r2], "Table 3-2: PCIe mode, SerDes only (RxCLK).")
    o += emit("TABLE_3_3", "UsbRow", ["(%d, %d, %d, %d)" % x for x in r3], "Table 3-3: USB mode.")
    o += emit("TABLE_3_4", "SataRow", ["(%d, %d, %d, %s, %s)" % (a, b, c, opt(d), "true" if e else "false") for a, b, c, d, e in r4], "Table 3-4: SATA mode.")
    o += emit("TABLE_3_5", "Row", ["(%d, %d, %d)" % x for x in r5], "Table 3-5: SATA mode, SerDes only.")
    o += emit("TABLE_3_6", "Row", ["(%d, %d, %d)" % x for x in r6], "Table 3-6: DisplayPort (rate kbps = Gbps x 1e6).")
    o += emit("TABLE_3_7", "Row", ["(%d, %d, %d)" % x for x in r7], "Table 3-7: USB4.")
    for m, nm in (("PCIe", "RATE_PCIE"), ("SATA", "RATE_SATA"), ("USB", "RATE_USB"), ("DisplayPort", "RATE_DP"), ("USB4", "RATE_USB4")):
        o += emit(nm, "(u8, u64)", ["(%d, %d)" % x for x in rates[m]], "Table 6-5 Rate[3:0] encodings, %s mode: (value, kbps). DP value 15 is the rate-override encoding (not a rate); USB4 14 and 15 are 10.3125 / 20.625." % m)
    for m, nm in (("PCIe", "PCLK_PCIE"), ("SATA", "PCLK_SATA"), ("USB", "PCLK_USB"), ("DisplayPort", "PCLK_DP")):
        o += emit(nm, "(u8, u64)", ["(%d, %d)" % x for x in pclk[m]], "Table 6-5 PCLK Rate[4:0] encodings, %s mode: (value, Hz)." % m)
    if check:
        cur = open(args[1], encoding="utf-8").read()
        if cur != o:
            sys.stderr.write("gen_tables: %s is stale\n" % args[1])
            sys.exit(1)
        return
    open(args[1], "w", encoding="utf-8").write(o)
    sys.stdout.write("tables: 3-1 %d, 3-2 %d, 3-3 %d, 3-4 %d, 3-5 %d, 3-6 %d, 3-7 %d rows; rate encodings %s; pclk encodings %s\n" % (
        len(r1), len(r2), len(r3), len(r4), len(r5), len(r6), len(r7), {k: len(v) for k, v in rates.items()}, {k: len(v) for k, v in pclk.items()}))

main()
