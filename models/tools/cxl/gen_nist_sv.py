#!/usr/bin/env python3
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
"""Convert the NIST CAVP GCM-256 vectors with a 96-bit IV (crates/cxl/tests/nist/*.rsp, public data) into the $readmemh file of the SystemVerilog known-answer bench
(rtl/cxl_ref/tb_gcmkat.sv). One record per vector, 2336 bits, most significant field first:
  key(256) iv(96) tag(128) aadlen(16) ptlen(16) taglen(16) flags(16) aad(768) pt(512) ct(512)
bytes inside aad / pt / ct: byte k at bits [W-1-8k -: 8] of the field; lengths in bytes (taglen in bits); flags bit 0 = decrypt vector, bit 1 = authentication must fail
(the decrypt vectors that carry FAIL have no plaintext). Usage: gen_nist_sv.py [--check]   (--check: the committed file must equal the regenerated one)"""
import os
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.normpath(os.path.join(HERE, "..", ".."))
NIST = os.path.join(ROOT, "crates", "cxl", "tests", "nist")
OUT = os.path.join(ROOT, "rtl", "cxl_ref", "nist_gcm96.mem")


def parse(path):
    vecs, cur, ivlen, taglen = [], None, 0, 0
    for line in open(path):
        line = line.strip()
        if line.startswith("[IVlen"):
            ivlen = int(line.split("=")[1].strip(" ]"))
        elif line.startswith("[Taglen"):
            taglen = int(line.split("=")[1].strip(" ]"))
        elif line.startswith("Count"):
            cur = {"ivlen": ivlen, "taglen": taglen, "fail": False, "pt": ""}
            vecs.append(cur)
        elif cur is not None:
            if line == "FAIL":
                cur["fail"] = True
            elif "=" in line:
                k, v = line.split("=", 1)
                cur[k.strip().lower()] = v.strip()
    return vecs


def pad(hexs, nbytes):
    assert len(hexs) // 2 <= nbytes
    return hexs + "00" * (nbytes - len(hexs) // 2)


def record(v, decrypt):
    flags = (1 if decrypt else 0) | (2 if v["fail"] else 0)
    s = v["key"] + v["iv"] + v["tag"].ljust(32, "0")
    s += "%04x%04x%04x%04x" % (len(v["aad"]) // 2, len(v["ct"]) // 2, v["taglen"], flags)
    s += pad(v["aad"], 96) + pad(v["pt"], 64) + pad(v["ct"], 64)
    assert len(s) == 2336 // 4, len(s)
    return s


def main():
    lines = []
    for name, dec in (("gcmEncryptExtIV256.rsp", False), ("gcmDecrypt256.rsp", True)):
        for v in parse(os.path.join(NIST, name)):
            if v["ivlen"] == 96:
                lines.append(record(v, dec))
    text = "\n".join(lines) + "\n"
    if "--check" in sys.argv:
        if not os.path.exists(OUT) or open(OUT).read() != text:
            print("rtl/cxl_ref/nist_gcm96.mem is stale: run tools/cxl/gen_nist_sv.py")
            sys.exit(1)
        print("nist_gcm96.mem: %d records, current" % len(lines))
        return
    open(OUT, "w").write(text)
    print("%d records" % len(lines))


main()
