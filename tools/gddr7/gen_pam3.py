#!/usr/bin/env python3
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# Generates docs/ref/gddr7/pam3.toml: the PAM3 signalling levels and every symbol-coding table of JESD239F section 2.9,
# the burst data mapping (Figure 7) as data with its structural coverage proof, the CRC / scrambler / ERR encodings.
# Usage: python3 -I tools/gddr7/gen_pam3.py <spec text from pdftotext -layout> docs/ref/gddr7/pam3.toml
# The 11b7S table (Table 8, 2048 rows), the 5b3S table (Table 9) and the 7b4S table (Table 11) are parsed from the
# specification text; everything else is transcribed here from the tables / the rendered Figure 7 (p.23), Figure 122 (p.222).
import re
import sys

SPEC, OUT = sys.argv[1], sys.argv[2]
LINES = open(SPEC, encoding="utf8").read().split("\n")


def seg(start_pat, end_pat):
    i = next(k for k, l in enumerate(LINES) if k > 2000 and re.search(start_pat, l))
    j = next(k for k in range(i + 1, len(LINES)) if re.search(end_pat, LINES[k]))
    return LINES[i:j]


# ---- Table 8: 11b7S (hex 11-bit code -> 14-bit symbol word, symbol s = bits [2s+1:2s], 11 = +1, 01 = 0, 00 = -1)
t8 = seg(r"Table 8 — 11b7S Encoder/Decoder Table", r"2\.9\.3 +Recommended Implementation")
enc = {}
for l in t8:
    tk = l.split()
    if len(tk) >= 2 and len(tk) % 2 == 0 and all(re.fullmatch(r"0x[0-9a-f]{3}", tk[i]) for i in range(0, len(tk), 2)):
        for i in range(0, len(tk), 2):
            enc[int(tk[i], 16)] = int(tk[i + 1], 16)
assert sorted(enc) == list(range(2048)), "Table 8 parse incomplete"
assert len(set(enc.values())) == 2048
for v in enc.values():
    assert all(((v >> (2 * s)) & 3) != 2 for s in range(7)), "invalid 10b symbol in Table 8"

# ---- Table 9: 5b3S ; b[0:4] printed bit 0 first
SYM = {"+1": 1, "0": 0, "-1": -1, "X": None}
t9 = seg(r"Table 9 — 5b3S Encoder/Decoder Table", r"Table 10 — Check Bit")
tab9 = {}
for l in t9:
    tk = l.split()
    if len(tk) in (5, 10) and re.fullmatch(r"[01]{5}", tk[0]):
        for k in range(0, len(tk), 5):
            b = tk[k]
            if tk[k + 1] == "X":
                tab9[b] = (None, None, None, int(tk[k + 4].replace("+", "")))
            else:
                tab9[b] = (SYM[tk[k + 1]], SYM[tk[k + 2]], SYM[tk[k + 3]], int(tk[k + 4]))
assert len(tab9) == 32

# ---- Table 11: 7b4S ; b[5:11] printed bit 5 first. The three printed column groups; the last group's lower rows are
# elided ("...") in the printed table and are all X for b[5]b[6]b[7] = 101 and 11x (rows 1010000..1111111).
t11 = seg(r"Table 11 — 7b4S Encoding/Decoding Table", r"2\.10 Static Data Scrambler")
tab11 = {}
for l in t11:
    tk = l.split()
    if len(tk) in (15, 10, 5) and re.fullmatch(r"[01]{7}", tk[0]):
        for k in range(0, len(tk), 5):
            if re.fullmatch(r"[01]{7}", tk[k]):
                if tk[k + 1] == "X":
                    tab11[tk[k]] = None
                else:
                    tab11[tk[k]] = tuple(SYM[x] for x in tk[k + 1:k + 5])
for i in range(128):
    k = format(i, "07b")
    if k not in tab11:
        assert k[:3] in ("101", "110", "111") or k.startswith("1") and i >= 80, k
        tab11[k] = None
assert len(tab11) == 128


def q(s):
    return '"' + str(s).replace("\\", "\\\\").replace('"', '\\"') + '"'


# ---- Figure 7 burst mapping (rendered p.23). data lane = DQ0..DQ7 (8 x 32 bits b0..b31); encoder E1..E23 (11 data bits
# each, 7 symbols each), R = the 3-bit data remainder (3b2S), MD = the Severity/Poison 2b1S symbol, CRC = 12 symbols.
LANE_BITS = {
    0: [("E1", 0, 11), ("E2", 0, 11), ("E3", 0, 10)],
    1: [("E4", 0, 11), ("E5", 0, 11), ("E6", 0, 9), ("E3", 10, 1)],
    2: [("E7", 0, 11), ("E8", 0, 11), ("E9", 0, 8), ("E6", 9, 2)],
    3: [("E10", 0, 11), ("E11", 0, 11), ("E12", 0, 7), ("E9", 8, 3)],
    4: [("E13", 0, 11), ("E14", 0, 11), ("R", 0, 3), ("E12", 7, 4), ("E15", 8, 3)],
    5: [("E16", 0, 11), ("E17", 0, 11), ("E15", 0, 8), ("E18", 9, 2)],
    6: [("E19", 0, 11), ("E20", 0, 11), ("E18", 0, 9), ("E21", 10, 1)],
    7: [("E22", 0, 11), ("E23", 0, 11), ("E21", 0, 10)],
}
# symbol slots: pin -> list of (ui_first, ui_last, encoder, first_symbol_index)
PIN_SYMS = {
    "DQ0": [(0, 6, "E1", 0), (7, 7, "E3", 0), (8, 14, "E2", 0), (15, 15, "E3", 1)],
    "DQ1": [(0, 6, "E4", 0), (7, 7, "E6", 0), (8, 14, "E5", 0), (15, 15, "E6", 1)],
    "DQ2": [(0, 6, "E7", 0), (7, 7, "E9", 0), (8, 14, "E8", 0), (15, 15, "E9", 1)],
    "DQ3": [(0, 6, "E10", 0), (7, 7, "E12", 0), (8, 14, "E11", 0), (15, 15, "E12", 1)],
    "DQ4": [(0, 6, "E13", 0), (7, 7, "R", 0), (8, 14, "E14", 0), (15, 15, "R", 1)],
    "DQ5": [(0, 6, "E16", 0), (7, 7, "E15", 0), (8, 14, "E17", 0), (15, 15, "E15", 1)],
    "DQ6": [(0, 6, "E19", 0), (7, 7, "E18", 0), (8, 14, "E20", 0), (15, 15, "E18", 1)],
    "DQ7": [(0, 6, "E22", 0), (7, 7, "E21", 0), (8, 14, "E23", 0), (15, 15, "E21", 1)],
    "DQ8": [(0, 4, "E3", 2), (5, 9, "E6", 2), (10, 14, "E9", 2), (15, 15, "E12", 2)],
    "DQ9": [(0, 4, "E21", 2), (5, 9, "E18", 2), (10, 14, "E15", 2), (15, 15, "E12", 3)],
    "DQE": [(0, 0, "MD", 0), (1, 3, "E12", 4), (4, 15, "CRC", 0)],
}

# structural proof: each encoder 11 data bits once, 7 symbols once; 256 data bits once; 176 slots once
bits = {}
for lane, parts in LANE_BITS.items():
    b = 0
    for e, first, n in parts:
        for k in range(n):
            bits.setdefault(e, {})[first + k] = (lane, b)
            b += 1
    assert b == 32, lane
for e in [f"E{i}" for i in range(1, 24)]:
    assert sorted(bits[e]) == list(range(11)), e
assert sorted(bits["R"]) == [0, 1, 2]
cover = {}
slots = {}
for pin, parts in PIN_SYMS.items():
    for u0, u1, e, s0 in parts:
        for u in range(u0, u1 + 1):
            s = s0 + (u - u0)
            assert (pin, u) not in slots
            slots[(pin, u)] = (e, s)
            cover.setdefault(e, set()).add(s)
assert len(slots) == 176
for i in range(1, 24):
    assert cover[f"E{i}"] == set(range(7)), i
assert cover["R"] == {0, 1} and cover["MD"] == {0} and cover["CRC"] == set(range(12))
allbits = {v for e in bits for v in bits[e].values()}
assert len(allbits) == 256

o = []
o.append("# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. Data extracted from JEDEC JESD239F for internal use; the specification itself is not reproduced.")
o.append("# GENERATED by tools/gddr7/gen_pam3.py - do not edit.")
o.append("")
o.append("[meta]")
o.append('source = "JEDEC JESD239F section 2.9 (PAM3), 2.10 (scrambler), 2.11 (ERR), 7.1 (CRC)"')
o.append('symbol_binary = "2 bits per symbol: 11 = +1, 01 = 0, 00 = -1, 10 = invalid (Table 4, p.12)"')
o.append('word_order = "7S / 3b2S words: symbol s occupies bits [2s+1:2s] of the printed binary word (Table 5 prints S1 above S0, MSB first; Table 8 words b[13:0]); symbol 0 is transmitted first (Figure 7 note 2: LSB first)"')
o.append('data_lane_numbering = "defined here: the 256-bit burst is 8 lanes x 32 bits, lane = DQ index, bit b = beat b (Figure 9 p.27 D0[31:0]..D7[31:0]); flat index = lane*32 + b"')
o.append("")
o.append("[[level]]")
o.append('binary = "11"\ntrit = 1\nnominal_pct_vddq = 100.0\nsrc = "JESD239F Table 4 (p.12)"\n')
o.append("[[level]]")
o.append('binary = "10"\ntrit = "invalid"\nsrc = "JESD239F Table 4 (p.12)"\n')
o.append("[[level]]")
o.append('binary = "01"\ntrit = 0\nnominal_pct_vddq = 75.0\nsrc = "JESD239F Table 4 (p.12)"\n')
o.append("[[level]]")
o.append('binary = "00"\ntrit = -1\nnominal_pct_vddq = 50.0\nsrc = "JESD239F Table 4 (p.12)"\n')
o.append("# Table 5 (p.14): 3b2S, bits b2 b1 b0 -> (S1, S0)")
T5 = [("000", 0, -1), ("001", -1, 1), ("010", 1, -1), ("011", 0, 1), ("100", -1, -1), ("101", -1, 0), ("110", 1, 0), ("111", 1, 1)]
for b, s1, s0 in T5:
    o.append("[[enc3b2s]]")
    o.append('bits = "%s"\ns1 = %d\ns0 = %d\nsrc = "JESD239F Table 5 (p.14)"\n' % (b, s1, s0))
o.append('[enc3b2s_invalid]\nbinary_word = "0101"\ntrits = [0, 0]\nnote = "the printed Invalid row: internal word 0101 (S1 = 0, S0 = 0) is not produced by any 3-bit input; decoding it is an error"\nsrc = "JESD239F Table 5 (p.14)"\n')
o.append("# Table 6 (p.14): 2b1S for SEV / PSN (SEV prevails; SEV = 1 makes PSN don't care)")
o.append('[[enc2b1s]]\nsev = 1\npsn = "x"\nbinary = "00"\ntrit = -1\nsrc = "JESD239F Table 6 (p.14)"\n')
o.append('[[enc2b1s]]\nsev = 0\npsn = 1\nbinary = "01"\ntrit = 0\nsrc = "JESD239F Table 6 (p.14)"\n')
o.append('[[enc2b1s]]\nsev = 0\npsn = 0\nbinary = "11"\ntrit = 1\nsrc = "JESD239F Table 6 (p.14)"\n')
o.append("# Table 7 (p.15): SEV / PSN on DQE in NRZ: beat S0 = SEV, beat S1 = PSN (H = 1)")
o.append('[[nrz_sevpsn]]\nsev = 1\npsn = "x"\ns0 = "L"\ns1 = "x"\nsrc = "JESD239F Table 7 (p.15)"\n')
o.append('[[nrz_sevpsn]]\nsev = 0\npsn = 1\ns0 = "H"\ns1 = "L"\nsrc = "JESD239F Table 7 (p.15)"\n')
o.append('[[nrz_sevpsn]]\nsev = 0\npsn = 0\ns0 = "H"\ns1 = "H"\nsrc = "JESD239F Table 7 (p.15)"\n')
o.append("# ERR signal coding (Tables 12 and 13, p.28-29): PAM3 trit on ERR in both PAM3 and NRZ mode, pulse = 1 nCK4")
o.append('[[err]]\ntrit = 1\nbinary = "11"\nmeaning = "no error"\nsrc = "JESD239F Table 12 (p.28)"\n')
o.append('[[err]]\ntrit = 0\nbinary = "01"\nmeaning = "WRCRC error (DPP parity error in DPP mode)"\nsrc = "JESD239F Table 12 (p.28)"\n')
o.append('[[err]]\ntrit = -1\nbinary = "00"\nmeaning = "CAPAR error"\nsrc = "JESD239F Table 12 (p.28)"\n')
o.append('[[err_sev2err]]\ntrit = 0\nmeaning = "severity (SEV2ERR mode, MR5 OP9 = 1, NRZ only)"\nsrc = "JESD239F Table 13 (p.29)"\n')
o.append('[err_priority]\nrule = "if CAPAR and WRCRC errors are to be signalled on the same cycle only CAPAR is signalled"\nsrc = "JESD239F section 2.11 (p.28)"\n')
o.append("# Table 9 (p.25): 5b3S: b[0:4] printed bit 0 first -> t[0:1], t[2:3], t[4:5] and the check bit")
for b in sorted(tab9):
    a = tab9[b]
    o.append("[[enc5b3s]]")
    o.append('b04 = "%s"' % b)
    if a[0] is None:
        o.append("trits = []")
    else:
        o.append("trits = [%d, %d, %d]" % a[:3])
    o.append("chk = %d" % a[3])
    o.append('src = "JESD239F Table 9 (p.25)"\n')
o.append("# Table 10 (p.25): check-bit truth table b_p")
for b5, bp in (("11010", "000"), ("11011", "001"), ("11100", "010"), ("11101", "011"), ("11110", "100"), ("11111", "101")):
    o.append('[[checkbit]]\nb04 = "%s"\nbp = "%s"\nsrc = "JESD239F Table 10 (p.25)"\n' % (b5, bp))
o.append("# Table 11 (p.26): 7b4S: b[5:11] printed bit 5 first -> t[6:7], t[8:9], t[10:11], t[12:13]; rows 1010000..1111111 invalid (X)")
for b in sorted(tab11):
    a = tab11[b]
    o.append("[[enc7b4s]]")
    o.append('b5_11 = "%s"' % b)
    o.append("trits = [" + (", ".join(str(x) for x in a) if a else "") + "]")
    o.append('src = "JESD239F Table 11 (p.26)"\n')
o.append("# Table 8 (p.16-22): 11b7S as the printed 14-bit word per 11-bit input, hex, index = input")
o.append("[enc11b7s]")
o.append('src = "JESD239F Table 8 (p.16-22); reproduced by the recommended implementation of Figure 8 (p.24), verified in crates/gddr7 tests"')
o.append("words = [")
for i in range(0, 2048, 16):
    o.append("  " + ", ".join("0x%04x" % enc[k] for k in range(i, i + 16)) + ",")
o.append("]\n")
o.append("# Figure 7 (p.23): burst data mapping. Encoder bit list: for each of an encoder's 11 data bits (b0 first), the (lane, beat).")
o.append('[burst_map]\nsrc = "JESD239F Figure 7 (p.23, rendered page; the watermark hides some cells, those recovered by the structural constraint below are marked derived)"')
o.append('derived = ["E12 / R / E15 on lane 4 (bits 22-31): R bit 2 and the E12 / E15 boundary", "E9 bits 8-10 on lane 3", "E21 bit 10 on lane 6"]')
o.append('structural_proof = "each of E1..E23 covers its 11 data bits and 7 symbol slots exactly once; the 256 lane bits are covered once; the 176 (pin, UI) slots are covered once (asserted by gen_pam3.py and by the crates/gddr7 pam3 tests)"')
o.append("")
for e in [f"E{i}" for i in range(1, 24)] + ["R"]:
    o.append("[[burst_map.encoder]]")
    o.append('name = "%s"' % e)
    o.append("kind = %s" % q("3b2S (3 data bits)" if e == "R" else "11b7S"))
    o.append("data_bits = [" + ", ".join("[%d, %d]" % bits[e][k] for k in sorted(bits[e])) + "]")
    sl = sorted((s, p, u) for (p, u), (ee, s) in slots.items() if ee == e)
    o.append("symbols = [" + ", ".join('["%s", %d]' % (p, u) for s, p, u in sl) + "]")
    o.append("")
o.append("[burst_map.meta]")
o.append('md = ["DQE", 0]')
o.append('crc = [' + ", ".join('["DQE", %d]' % u for u in range(4, 16)) + "]")
o.append('crc_order = "DQE UI 4..9 = Enc_crc_even bits [1:0]..[11:10] (symbols 0..5), UI 10..15 = Enc_crc_odd symbols 0..5 (Figure 122, p.222)"')
o.append('nrz = "NRZ: 8 lanes x 32 beats on DQ0..DQ7; DQE beats 0,1 = Table 7 SEV/PSN, 8..19 = Enc_crc_even bits 0..11, 20..31 = Enc_crc_odd bits 0..11, beats 2..7 unused (Figure 123, p.222)"')
o.append("")
o.append("# Section 7.1 CRC (p.219-223)")
o.append("[crc]")
o.append('polynomial = "x^9 + x^7 + x^4 + x^2 + x + 1 (0x14b), applied separately to the even and the odd bit streams (CRC-9 even / odd), 164 input bits each"')
o.append('input_even = "crc_even_in[163:0] (index 0 first): PAM3: for DQ0..DQ9 the even bits 0,2,..30 of the 32-bit encoded word Enc_data_DQn (16 bits per DQ, DQ0 at index 0..15 ... DQ9 at 144..159), index 160 = Enc_MD[0], 161..163 = Enc_data_DQE[0,2,4]; NRZ: DQ0..DQ7 even beats at 0..127, indices 128..159 and 161..163 are 1, index 160 = Enc_MD[0]"')
o.append('input_odd = "same with the odd bits 1,3,..31 and Enc_MD[1], Enc_data_DQE[1,3,5]"')
o.append('encoding = "crc 9 bits [2:0],[5:3],[8:6] each through 3b2S to 4 bits: Enc_crc[3:0],[7:4],[11:8]; CRC disabled: all ones"')
o.append('src = "JESD239F section 7.1 Figures 121-125 (p.220-223)"')
o.append("")
o.append("[scrambler]")
o.append('rule = "bitwise XOR of the 256 data bits (8 DQ x 32 UI, as in NRZ) with the 32-bit code per DQ, before PAM3 encoding on reads and after PAM3 decoding on writes; MR20 programs it; default 0"')
o.append('code_mapping = "32-bit code: MR20 OP[7:0] with OP[11:9] = byte address 000..011 selects code bits [7:0],[15:8],[23:16],[31:24]; 111 = all four bytes; 8-bit code: the byte is replicated, OP[11:9] ignored"')
o.append('src = "JESD239F section 2.10 Figure 9 (p.27), MR20 Table 43"')
open(OUT, "w").write("\n".join(o) + "\n")
print("ok 11b7s", len(enc), "5b3s", len(tab9), "7b4s", len(tab11))
