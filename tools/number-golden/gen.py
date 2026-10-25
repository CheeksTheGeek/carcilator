#!/usr/bin/env -S uv run --script
# /// script
# requires-python = ">=3.10"
# dependencies = []
# ///
"""Generate crates/carc-number/tests/golden/v3number.tsv.

Oracle: the UNMODIFIED reference V3Number.cpp (copied to ref/), compiled with g++
against stubs/ and driven by driver.cpp.  This script (1) builds the operand
sets, (2) feeds `op<TAB>a<TAB>b` lines to the driver, (3) writes the driver's
`op<TAB>a<TAB>b<TAB>result_ascii` lines, prefixed by a '#' header, to the TSV.

Usage:  tools/number-golden/gen.py [out.tsv]      (needs g++; TMPDIR honoured)
"""
import os
import random
import subprocess
import sys
import tempfile
from pathlib import Path

HERE = Path(__file__).resolve().parent
ROOT = HERE.parent.parent
OUT = Path(sys.argv[1]) if len(sys.argv) > 1 else ROOT / "crates/carc-number/tests/golden/v3number.tsv"

WIDTHS = [1, 7, 8, 31, 32, 33, 63, 64, 65, 127, 128, 300]
rng = random.Random(0x5EED_0003)


# ---- operand construction -------------------------------------------------
def bits_of(v, w):
    return format(v & ((1 << w) - 1), "b").zfill(w)


def lit(bits, signed=False):
    """Operand literal (hex when 2-state, binary when it contains x/z)."""
    w = len(bits)
    s = "s" if signed else ""
    if set(bits) <= {"0", "1"}:
        return f"{w}'{s}h{int(bits, 2):x}"
    return f"{w}'{s}b{bits}"


def two_state_pool(w):
    ones = (1 << w) - 1
    mins = 1 << (w - 1)
    pool = [0, 1, ones, mins, mins - 1 if w > 1 else 0, (mins + 1) & ones,
            rng.getrandbits(w), rng.getrandbits(w), rng.getrandbits(min(w, 4)),
            rng.getrandbits(w) & rng.getrandbits(w) & rng.getrandbits(w)]
    return [bits_of(v, w) for v in pool]


def four_state_pool(w):
    out = ["x" * w, "z" * w]
    b = list(bits_of(rng.getrandbits(w), w))
    for _ in range(max(1, w // 8)):
        b[rng.randrange(w)] = rng.choice("xz")
    out.append("".join(b))
    m = list(bits_of(rng.getrandbits(w), w))
    m[0] = "x"
    out.append("".join(m))
    lo = list(bits_of(rng.getrandbits(w), w))
    lo[-1] = "z"
    out.append("".join(lo))
    return out


def pick(pool, n):
    return [rng.choice(pool) for _ in range(n)]


rows = []  # (op, a, b)


def add(op, a, b=""):
    rows.append((op, a, b))


# ---- binary same-width ops --------------------------------------------------
ARITH = ["add", "sub", "mul", "mul_s", "div", "div_s", "mod_div", "mod_div_s",
         "pow_uu", "pow_su", "pow_ss", "pow_us", "and", "or", "xor"]
CMP = ["eq", "neq", "case_eq", "case_neq", "wild_eq", "wild_neq", "lt", "lt_s", "lte",
       "lte_s", "gt", "gt_s", "gte", "gte_s", "log_and", "log_or", "log_eq", "log_if",
       "buf_if1"]
SIGNED_OPS = {"mul_s", "div_s", "mod_div_s", "lt_s", "lte_s", "gt_s", "gte_s", "pow_su", "pow_ss"}

for w in WIDTHS:
    tp, fp = two_state_pool(w), four_state_pool(w)
    for op in ARITH + CMP:
        sg = op in SIGNED_OPS
        n2, n4 = (1, 1) if op in ARITH else (1, 1)
        pairs = [(rng.choice(tp), rng.choice(tp)) for _ in range(n2)]
        # fixed edge pairs: sign boundary and all-ones
        pairs.append((tp[3], tp[2]))   # minS op -1
        if op in ARITH:
            pairs.append((tp[3], tp[1]))  # minS op 1
            pairs.append((tp[2], tp[0]))  # -1 op 0 (div by zero)
        pairs += [(rng.choice(fp), rng.choice(tp)), (rng.choice(tp), rng.choice(fp))][:n4]
        if op in ARITH:
            pairs.append((rng.choice(fp), rng.choice(fp)))
        for a, b in pairs:
            add(op, lit(a, sg), lit(b, sg))

# Extra signed/wide pinning at the 64/65-bit boundary (review focus).
for w in (63, 64, 65, 127):
    ones = (1 << w) - 1
    mins = 1 << (w - 1)
    maxs = mins - 1
    specials = [0, 1, 2, 3, ones, ones - 1, mins, mins + 1, maxs, 0xFFFFFFFF, 1 << 32,
                (1 << 32) - 1, (1 << 63) & ones, ((1 << 64) - 1) & ones, 0x7FFFFFFFFFFFFFFF & ones]
    pairs = [(a, b) for a in specials for b in specials]
    rng.shuffle(pairs)
    for op in ["div_s", "mod_div_s", "mul_s", "lt_s", "gt_s", "lte_s", "gte_s", "div", "mod_div", "mul"]:
        for a, b in pairs[:8]:
            sg = op in SIGNED_OPS
            add(op, lit(bits_of(a, w), sg), lit(bits_of(b, w), sg))
    # arithmetic shift of negatives
    for amt in (0, 1, 31, 32, 33, 63, 64, 65, w - 1, w, w + 5):
        add("shift_rs", lit(bits_of(mins, w), True), lit(bits_of(amt, 8 if amt < 256 else 16)))
        add("shift_rs", lit(bits_of(maxs, w), True), lit(bits_of(amt, 8 if amt < 256 else 16)))
        add("shift_rs", lit(bits_of(mins | 0x5A5A, w), True), lit(bits_of(amt, 8 if amt < 256 else 16)))

# ---- shifts -----------------------------------------------------------------
for w in WIDTHS:
    tp, fp = two_state_pool(w), four_state_pool(w)
    for op in ("shift_l", "shift_r", "shift_rs"):
        sg = op == "shift_rs"
        for _ in range(1):
            a = rng.choice(tp)
            for rw, amt in [(3, 1), (6, w % 64), (32, min(w, 2**31)), (w, w - 1 if w > 1 else 0),
                            (33, 1 << 32), (65, 1 << 64 | 1 if True else 0), (8, 0)]:
                add(op, lit(a, sg), lit(bits_of(amt, rw)))
        add(op, lit(rng.choice(fp), sg), lit(bits_of(2, 4)))
        add(op, lit(rng.choice(tp), sg), lit(rng.choice(four_state_pool(5))))

# ---- unary ----------------------------------------------------------------
UNARY = ["not", "negate", "red_and", "red_or", "red_xor", "log_not", "is_unknown",
         "one_hot", "one_hot0", "count_ones", "clog2", "most_set_bit_p1", "bits_non_xz",
         "bits_one", "bits_xz", "bits_z", "assign_same", "assign_non_xz"]
for w in WIDTHS:
    tp, fp = two_state_pool(w), four_state_pool(w)
    for op in UNARY:
        for a in [tp[rng.choice([2, 3])], rng.choice(tp), rng.choice(fp)]:
            add(op, lit(a))

# ---- accessors / predicates ----------------------------------------------
PRED = ["width_to_fit", "count_ones_m", "most_set_bit_p1_m", "least_set_bit_p1", "is_all_z",
        "is_all_x", "is_eq_zero", "is_neq_zero", "is_eq_one", "is_eq_all_ones",
        "is_four_state", "is_any_x", "is_any_xz", "is_any_z", "is_negative", "has_z",
        "fits_in_uint", "ascii", "ascii_bare", "emit_c"]
for w in WIDTHS:
    tp, fp = two_state_pool(w), four_state_pool(w)
    for op in PRED:
        if w in (7, 31, 63, 127) and op not in ("ascii", "emit_c"):
            continue
        for a in ([tp[3], rng.choice(tp), rng.choice(fp)] if op != "emit_c" else [tp[3], rng.choice(tp)]):
            for sg in (False, True):
                if op in ("ascii", "ascii_bare", "emit_c", "is_negative") or not sg:
                    add(op, lit(a, sg))
    for a in [tp[2], tp[3], tp[6]]:
        # toUInt & friends assert on four-state operands, so only 2-state here
        for op in ("to_uint", "to_sint", "to_uquad", "to_squad", "to_decimal_s", "to_decimal_u"):
            add(op, lit(a, op.endswith("_s") or op in ("to_sint", "to_squad")))
        add("to_string", lit(a))
        add("edata_word", lit(a), "0")
        add("edata_word", lit(a), str((w - 1) // 32))
        add("data_byte", lit(a), "0")
        add("data_byte", lit(a), str((w - 1) // 8))
    for bit in sorted({0, w - 1, w, -1}) if w in (1, 7, 33, 64, 65, 128) else []:
        for op in ("bit_is0", "bit_is1", "bit_is_x", "bit_is_z", "bit_is_xz", "bit_is1_extend"):
            for a in (rng.choice(fp), tp[3]):
                add(op, lit(a, True), str(bit))
    for a, b in [(tp[1], tp[1]), (tp[1], tp[2]), (fp[0], fp[0]), (fp[2], fp[2]), (fp[0], fp[1])]:
        add("is_case_eq", lit(a), lit(b))
        add("is_lt_xz", lit(a), lit(b))
        add("is_lt_xz", lit(tp[6]), lit(tp[7]))
    add("is_bits_zero", lit(tp[3]), f"{w - 1}:0")
    add("is_bits_zero", lit(tp[0]), f"{w - 1}:{w // 2}")

# ---- $display style formatting ---------------------------------------------
for w in WIDTHS:
    tp, fp = two_state_pool(w), four_state_pool(w)
    fmts = ["%b", "%0b", "%h", "%0h", "%o", "%d", "%0d", "%x", "%t", "%u", "%s", "%c"]
    if w in (7, 33, 65):
        fmts += ["%5d", "%-8h", "%08b", "%0o", "%z"]
    for fmt in fmts:
        for a, sg in [(tp[3], True), (rng.choice(tp), False), (fp[0], False), (fp[2], True)]:
            if fmt in ("%u", "%z") and set(a) - {"0", "1"}:
                continue  # 4-state packed output is not a text form
            add("fmt", lit(a, sg), fmt)

# ---- width changing ops -----------------------------------------------------
for w in WIDTHS:
    tp, fp = two_state_pool(w), four_state_pool(w)
    for extra in (1, 33):
        for op in ("extend_s", "extend_xz"):
            for a in (tp[3], tp[6], fp[3], fp[0]):
                add(op, lit(a, True), str(w + extra))
    for nw in (1, 33, w + 2):
        for a in (tp[6], fp[2]):
            add("assign_w", lit(a), str(nw))
    for nw in (1, 8, 33, 64, w):
        add("clean", lit(tp[2]), str(nw))
    for n in (1, 3):
        if w * n <= 700:
            for a in (tp[6], fp[2]):
                add("repl", lit(a), str(n))
    sels = [(w - 1, 0), (w - 1, w - 1), (w // 2, w // 4), (w + 3, w - 1), (w + 5, w + 1),
            (w + 40, 0), (min(w - 1, 64), 0), (min(w - 1, 63), min(w - 1, 31))]
    for msb, lsb in sels:
        if lsb > msb:
            continue
        for a in (tp[6], fp[2]):
            add("sel", lit(a), f"{msb}:{lsb}")
    for dw, lsb, sw in [(w, 0, w), (w + 8, 3, w), (w + 70, 33, w), (w + 8, 8, 1)]:
        for a in (tp[6], fp[2]):
            add("sel_into", lit(a), f"{dw}:{lsb}:{sw}")
    for ls, sw, ch in [(0, w, "1"), (0, w, "x"), (0, w, "z"), (0, w, "0"), (w // 2, w - w // 2, "1")]:
        add("set_range", lit(tp[1]), f"{ls}:{sw}:{ch}") if sw <= w - ls else None
        add("set_range", lit(tp[6]), f"{ls}:{sw}:{ch}") if sw <= w - ls else None

for w1 in (1, 8, 32, 33, 64, 65, 128):
    for w2 in (1, 7, 31, 33, 64, 100):
        for fs in (False, True):
            a = rng.choice(four_state_pool(w1) if fs else two_state_pool(w1))
            b = rng.choice(two_state_pool(w2))
            add("concat", lit(a), lit(b))
            add("concat", lit(b), lit(a))

for w in (8, 32, 64, 128):
    tp = two_state_pool(w)
    for amt in (1, 3, 8, w):
        add("stream_l", lit(tp[6]), lit(bits_of(amt, 32)))
    for ctrl in [("1'b1", "1'b0", "1'b0"), ("1'b0", "1'b0", "1'b0"), ("1'bx", "1'b1", "1'bz"), ("1'b1", "1'bx", "1'bz")]:
        add("count_bits", lit(rng.choice(four_state_pool(w))), "|".join(ctrl))
        add("count_bits", lit(rng.choice(tp)), "|".join(ctrl))

# ---- parsing -----------------------------------------------------------------
PARSE = [
    "0", "1", "42", "4294967295", "4294967296", "18446744073709551615", "18446744073709551616",
    "123456789012345678901234567890", "1_000_000",
    "8'hff", "8'HFF", "8'hFF", "8'sh80", "8'b1010_1010", "4'b10x1", "4'b10X1", "4'b1?z1", "4'bzzzz",
    "4'bx", "8'bx", "8'bz", "8'bxz", "8'h?", "8'hx5", "8'h5x", "16'hzz_zz", "12'o777", "12'o7x7",
    "9'o777", "9'o1777", "3'o7", "3'o17", "8'd255", "8'd256", "8'sd127", "8'sd200", "8'd0",
    "32'd1", "32'sd4294967295", "64'd18446744073709551615", "65'd18446744073709551616",
    "100'd1267650600228229401496703205375", "100'h1_ffff_ffff_ffff_ffff_ffff_ffff",
    "1'b0", "1'b1", "1'bx", "1'bz", "1'sb1", "2'sb10", "7'b1", "7'bx", "7'bz1",
    "'hff", "'b101", "'o17", "'d10", "'sh80000000", "'h1_0000_0000", "'h123456789abcdef0123",
    "'bx", "'bz", "'x", "'z", "'1", "'0", "'X", "'Z", "'sd5", "'shF",
    "8'd", "8'b", "'h", "8'h_", "8'b102", "8'o9", "8'hg", "8'q1", "4'd1x", "4'dx", "4'dz",
    "4'd?", "8'd1_2_3", "0'h1", "300'h1", "300'hff_ffff_ffff_ffff_ffff_ffff_ffff_ffff_ffff_ffff_ffff_ffff_ffff_ffff_ffff_ffff_ffff_ffff_ffff_ffff_ffff_ffff",
    "33'h1ffffffff", "33'h3ffffffff", "32'hffffffffff", "4'b1111_1111", "5'bx0000", "5'bz0000",
    "64'h8000_0000_0000_0000", "65'h1_0000_0000_0000_0000", "63'h7fff_ffff_ffff_ffff",
    "128'hdeadbeef_cafebabe_0123_4567_89ab_cdef", "12'hxz?", "6'ox7", "24'shff_ffff", "8'sb1",
    "1'h1", "1'h3", "2'h3", "2'h4", "3'd7", "3'd8", "10'd1023", "10'd1024", "'d4294967296",
    "-8'sd3", "5", "5'd", "'", "", "abc",
]
for t in PARSE:
    add("parse", t)
for t in ("r:0.0", "r:1.5", "r:-2.25", "r:1e300", "r:1e-300", "r:0.1", "r:3.0", "r:123456789.123456789",
          "r:inf", "r:-inf", "r:nan", "r:-0.0", "r:1e16", "r:1e17", "r:4503599627370496.0"):
    add("parse", t)
for t in ("s:", "s:a", "s:hello", "s:with space"):
    add("parse", t)

# ---- double -----------------------------------------------------------------
DVALS = ["r:0.0", "r:1.5", "r:-2.25", "r:3.0", "r:0.1", "r:1e300", "r:-1e300", "r:1e-300", "r:2.5",
         "r:-0.5", "r:-3.5", "r:inf", "r:-inf", "r:nan", "r:4294967296.5", "r:9.3e18", "r:-9.3e18",
         "r:1e10", "r:-0.0", "r:123456.789"]
for d in DVALS:
    for op in ("negate_d", "r_to_is32", "r_to_is64", "r_to_i_round_s32", "r_to_i_round_s64", "real_to_bits", "parse", "ascii", "to_real_string", "to_double"):
        if op == "to_double":
            continue
        add(op, d)
    add("fmt", d, "%f")
    add("fmt", d, "%e")
    add("fmt", d, "%g")
    add("fmt", d, "%0.3f")
for a in DVALS[:12]:
    for b in DVALS[:12:4]:
        for op in ("add_d", "sub_d", "mul_d", "div_d", "pow_d", "eq_d", "neq_d", "gt_d", "gte_d", "lt_d", "lte_d"):
            add(op, a, b)
for w in (8, 32, 33, 64, 65, 100):
    for a in two_state_pool(w)[:4]:
        add("i_to_rd", lit(a))
        add("is_to_rd", lit(a, True))
for a in two_state_pool(64):
    add("bits_to_real_d", lit(a))

# ---- string -----------------------------------------------------------------
SVALS = ["s:", "s:a", "s:Hello", "s:abc def", "s:12345", "s:ab"]
for a in SVALS:
    for op in ("len_n", "to_lower_n", "to_upper_n", "ascii", "to_string", "cvt_pack_string",
               "atoi_n10", "atoi_n16", "atoi_n8", "atoi_n2", "atoreal_n"):
        add(op, a)
    for b in SVALS:
        for op in ("concat_n", "eq_n", "neq_n", "gt_n", "gte_n", "lt_n", "lte_n"):
            add(op, a, b)
        add("compare_nn", a, f"{b}|0")
        add("compare_nn", a, f"{b}|1")
    for n in (0, 1, 3):
        add("repl_n", a, str(n))
    for i in (0, 1, 2, 10):
        add("getc_n", a, lit(bits_of(i, 32)))
    for lo, hi in ((0, 1), (1, 3), (0, 100), (2, 1)):
        add("substr_n", a, f"{lit(bits_of(lo, 32))}|{lit(bits_of(hi, 32))}")
    add("putc_n", a, f"{lit(bits_of(0, 32))}|8'h5a")
    add("putc_n", a, f"{lit(bits_of(1, 32))}|8'h00")
    add("putc_n", a, f"{lit(bits_of(50, 32))}|8'h41")
for a in ("8'h61", "24'h616263", "32'h00006162", "16'h4142", "40'h48656c6c6f"):
    add("to_string", a)
    add("cvt_pack_string", a)
    add("ascii", a)
add("n_to_i", "s:abc")

# ---- run the oracle ------------------------------------------------------
tmp = Path(os.environ.get("TMPDIR", tempfile.gettempdir()))
tmp.mkdir(parents=True, exist_ok=True)
exe = tmp / "number-golden-driver"
subprocess.run(
    ["g++", "-std=c++20", "-O1", "-I", str(HERE / "stubs"), "-I", str(HERE / "ref"),
     str(HERE / "driver.cpp"), str(HERE / "ref/V3Number.cpp"), str(HERE / "ref/V3Hash.cpp"),
     "-o", str(exe)], check=True)

# de-duplicate while keeping order
seen, uniq = set(), []
for r in rows:
    if r not in seen:
        seen.add(r)
        uniq.append(r)

inp = "".join(f"{op}\t{a}\t{b}\n" for op, a, b in uniq)
# Run each row in its own batch of 1 only if the batch aborts, to isolate fatal asserts.
def run(batch):
    p = subprocess.run([str(exe)], input="".join(f"{o}\t{a}\t{b}\n" for o, a, b in batch),
                       capture_output=True, text=True)
    return p


good, dropped = [], []
CH = 200
for i in range(0, len(uniq), CH):
    batch = uniq[i:i + CH]
    p = run(batch)
    if p.returncode == 0:
        good += p.stdout.splitlines()
        continue
    for r in batch:  # isolate offenders
        q = run([r])
        if q.returncode == 0:
            good += q.stdout.splitlines()
        else:
            dropped.append((r, q.stderr.strip()))

header = [
    "# v3number.tsv -- golden equivalence data for crates/carc-number (generated; do not edit)",
    "# Oracle: UNMODIFIED reference src/V3Number.cpp (Verilator 5.x, /root/verilator-og-reference)",
    "#   compiled with g++ against minimal stubs of V3Error/V3Global/AstNode (tools/number-golden/stubs),",
    "#   driven by tools/number-golden/driver.cpp.  Regenerate: tools/number-golden/gen.py",
    "# Columns: op<TAB>a<TAB>b<TAB>result_ascii.  b may hold several operands joined by '|'.",
    "# Operand syntax: W'[s]{b,h}DIGITS (V3Number::create) | r:<f64> (real) | s:<text> (string).",
    "# Result is V3Number::ascii() of the output (output width fixed by the op, see driver.cpp),",
    "#   a scalar for predicate/accessor ops, the formatted text for 'fmt', or ERR when V3Number",
    "#   raised v3error.  Warnings (WIDTHTRUNC/WIDTHDIGITS/WIDTHCONCAT) are not errors.",
    f"# Rows: {len(good)}   (dropped because the reference aborts on a UASSERT: {len(dropped)})",
]
OUT.parent.mkdir(parents=True, exist_ok=True)
OUT.write_text("\n".join(header + good) + "\n")
print(f"wrote {OUT}: {len(good)} rows, {len(dropped)} dropped")
for r, e in dropped[:40]:
    print("DROPPED", r, e[:100])
