#!/usr/bin/env python3
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
"""Find, for every feature the DP rules depend on, the first DisplayPort revision whose specification text contains it and the clause it is in, per revision.

Usage: gen_versions.py [--specs DIR] [--out docs/ref/dp/versions-data.tsv]

The texts are `pdftotext -layout` dumps of the licensed documents (DP 1.0, 1.1, 1.1a, 1.2, 1.4, 2.0; DP 1.3 is not in hand, what it introduced is first seen in 1.4). For each feature a
regular expression names a phrase of the feature; the clause is the number of the nearest heading above its first occurrence in each text. The output TSV (feature, revision, clause,
heading, line) is read by crates/dp/src/rev.rs (include_str!) and gated by crates/dp/tests/versions.rs. Nothing of the texts beyond the heading titles is copied.
"""
import re, sys, os, argparse

REVS = [("1.0", "DP-1.0.txt"), ("1.1", "DP-1.1.txt"), ("1.1a", "DP-1.1a.txt"), ("1.2", "DP-1.2.txt"), ("1.4", "DP-1.4.txt"), ("2.0", "DP-2.0.txt")]

# feature -> (regex of a distinctive phrase, restrict to lines after the table of contents)
FEATURES = {
    "aux_manchester": r"Manchester(-| )II|Manchester Transaction|Manchester encod|self-clock",
    "aux_reply_400us": r"Reply Timer|Reply-Wait Timer|400 ?(us|µs).*(Reply|timer)|(Reply|timer).*400 ?(us|µs)",
    "aux_reply_3_2ms": r"3\.2 ?ms",
    "aux_defer": r"AUX_?DEFER",
    "dpcd_caps": r"MAX_LINK_RATE",
    "dpcd_ext_caps": r"Extended Receiver Capability|02200h",
    "lt_cr": r"CR_DONE",
    "lt_aux_rd_interval": r"TRAINING_AUX_RD_INTERVAL",
    "lt_tps3": r"TPS3\b|Training Pattern Sequence 3",
    "lt_tps4": r"TPS4\b",
    "rate_hbr2": r"5\.4 ?Gbps",
    "rate_hbr3": r"8\.1 ?Gbps",
    "lane_skew": r"(skew|Skew).*(symbol)|(symbol).*(skew|Skew)",
    "hpd_irq": r"IRQ_HPD",
    "link_status_update": r"LINK_STATUS_UPDATED",
    "enhanced_framing": r"Enhanced Framing",
    "sr_512": r"512th",
    "msa": r"Main Stream Attribute|MSA packet",
    "vbid": r"VerticalBlanking|Vertical Blanking Flag|VBID",
    "vbid_compressed": r"CompressedStream",
    "interlace": r"Interlace_?Flag|FieldID",
    "tu_stuffing": r"[Ss]ymbol [Ss]tuffing|Transfer Unit",
    "sdp_ecc": r"Parity Byte|RS ?\(15, ?13\)|Reed-Solomon|Reed Solomon",
    "sdp_audio_ts": r"Audio_TimeStamp",
    "sdp_audio_stream": r"Audio_Stream",
    "sdp_acm": r"Audio_CopyManagement",
    "sdp_isrc": r"ISRC packet|ISRC SDP|ISRC Packet",
    "sdp_vsc": r"Video_Stream_Configuration",
    "sdp_infoframe": r"INFOFRAME SDP|InfoFrame SDP",
    "sdp_pps": r"PPS SDP|Picture Parameter Set",
    "mst": r"VC Payload ID [Tt]able",
    "mst_sideband": r"Sideband MSG|Sideband_MSG",
    "mst_vcpf": r"VC Payload Fill|VCPF",
    "mst_act": r"Allocation Change Trigger|ACT sequence",
    "mst_ecf": r"Encryption Control Field",
    "mst_msg_link_address": r"LINK_ADDRESS",
    "mst_msg_enum_path": r"ENUM_PATH_RESOURCES",
    "mst_msg_remote_i2c": r"REMOTE_I2C_READ",
    "mst_msg_sink_event": r"SINK_EVENT_NOTIFY",
    "mst_version_msg": r"GET_MESSAGE_TRANSACTION_VERSION",
    "fec": r"FEC_DECODE_EN|FEC_PARITY_PH",
    "dsc": r"DSC_ENABLE|DSC bitstream",
    "lttpr": r"PHY_REPEATER_MODE|LT-tunable PHY Repeater",
    "power_state": r"SET_POWER",
    "connected_off": r"CONNECTED_OFF",
    "ext_wake": r"EXTENDED_DPRX_SLEEP_WAKE_TIMEOUT",
    "panel_replay": r"Panel Replay",
    "g128": r"Link Layer Control Packet|LLCP|128b/132b Link Layer",
    "dual_mode": r"Dual-?[Mm]ode",
    "post_lt_adjust": r"POST_LT_ADJ_REQ",
}

HEAD = re.compile(r"^\s{0,12}((?:[A-Z]\.)?\d+(?:\.\d+){0,6})\s{1,8}([A-Z][^\n]{3,90})$")
TABLE = re.compile(r"^\s{0,60}(Table [A-Z0-9]+[-.][0-9]+)\s*:?\s*(.{0,70})")


def load(path):
    with open(path, errors="replace") as f:
        return f.read().split("\n")


def headings(lines):
    out = []
    for i, l in enumerate(lines):
        if "....." in l or len(l) > 140:
            continue
        m = HEAD.match(l)
        if m and not re.search(r"\d{4,}", m.group(2)):
            out.append((i, m.group(1), m.group(2).strip()))
            continue
        t = TABLE.match(l)
        if t and "Continued" not in l:
            out.append((i, t.group(1), t.group(2).strip()))
    return out


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--specs", default="/mnt/ssd/carc-models-specs/dp")
    ap.add_argument("--out", default=None)
    a = ap.parse_args()
    rows = []
    for rev, fn in REVS:
        lines = load(os.path.join(a.specs, fn))
        hs = headings(lines)
        # skip the table of contents: the first heading that is followed by body text (we start at the first line with 'Overview' after 3000)
        start = 0
        for i, l in enumerate(lines):
            if i > 150 and re.match(r"^\s*1\s+(Introduction|Overview|Scope)", l) and "....." not in l:
                start = i
                break
        for feat, rx in FEATURES.items():
            r = re.compile(rx)
            first = None
            for i in range(start, len(lines)):
                if r.search(lines[i]) and "....." not in lines[i]:
                    prev = [h for h in hs if h[0] <= i]
                    c = prev[-1] if prev else (0, "?", "?")
                    if first is None:
                        first = (feat, rev, c[1], c[2], i + 1)
                    # the defining text is not the introduction or the acronym list (chapter 1)
                    if not (c[1] == "1" or c[1].startswith("1.") or c[1].startswith("Table 1-") or c[1].startswith("Table 1.")):
                        first = (feat, rev, c[1], c[2], i + 1)
                        break
            if first:
                rows.append(first)
    if a.out:
        with open(a.out, "w") as f:
            f.write("# feature\trevision\tclause\theading\tline (generated by tools/dp/gen_versions.py from the specification texts; do not edit)\n")
            for r in rows:
                f.write("\t".join(str(x) for x in r) + "\n")
    else:
        for r in rows:
            print("\t".join(str(x) for x in r))


if __name__ == "__main__":
    main()
