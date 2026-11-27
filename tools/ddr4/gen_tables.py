#!/usr/bin/env python3
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
"""Generate crates/ddr4/src/generated.rs from the JESD79-4C extraction in docs/ref/ddr4/*.toml.

Usage:
    python3 tools/ddr4/gen_tables.py            # rewrite crates/ddr4/src/generated.rs
    python3 tools/ddr4/gen_tables.py --check    # exit 1 if the committed file differs from a fresh generation

The generated file is committed. It carries an FNV-1a 64 hash of every source TOML; the crate test
`generated_tables_match_toml` recomputes the hashes from `include_str!` of the same TOML files, so a TOML edit without a
regeneration fails `cargo test` without Python.

Every symbolic cell (`expr`, `ns_expr`, `base + plus`) is mapped to a typed `Formula` variant; an unknown expression is a
hard error here, never a silently dropped row.
"""
import os
import sys
import tomllib

ROOT = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
REF = os.path.join(ROOT, "docs", "ref", "ddr4")
OUT = os.path.join(ROOT, "crates", "ddr4", "src", "generated.rs")
SOURCES = ["timing.toml", "speed_bins.toml", "commands.toml", "mode_registers.toml"]

GRADES = ["DDR4-1600", "DDR4-1866", "DDR4-2133", "DDR4-2400", "DDR4-2666", "DDR4-2933", "DDR4-3200"]

UNITS = {
    "nCK": "Unit::Nck", "ps": "Unit::Ps", "ns": "Unit::Ns", "us": "Unit::Us", "tCK": "Unit::Tck",
    "tCK(avg)": "Unit::Tck", "tCK(avg)/2": "Unit::HalfTck", "UI": "Unit::Ui", "": "Unit::Blank", "-": "Unit::Blank",
}

# expr / ns_expr strings as printed -> Formula variant (Rust source).
FORMULAS = {
    "tMOD(min) + tCPDED(min)": "Formula::TmodPlusTcpded",
    "tMOD + tCAL": "Formula::TmodPlusTcal",
    "WL+4+WR+1": "Formula::WlPlusBurstPlusWrPlus1 { burst: 4 }",
    "WL+2+WR+1": "Formula::WlPlusBurstPlusWrPlus1 { burst: 2 }",
    "WL+4+(tWR/tCK(avg))": "Formula::WlPlusBurstPlusTwr { burst: 4 }",
    "WL+2+(tWR/tCK(avg))": "Formula::WlPlusBurstPlusTwr { burst: 2 }",
    "tMOD": "Formula::Tmod",
    "tMOD(min)": "Formula::Tmod",
    "tXS(min)": "Formula::Txs",
    "tXS": "Formula::Txs",
    "tXPR": "Formula::Txpr",
    "tXMP(min) + tXSDLL(min)": "Formula::TxmpPlusTxsdll",
    "tMOD(min) + AL + PL": "Formula::TmodPlusAlPlusPl",
    "tISmin + tIHmin": "Formula::TisPlusTih",
    "tDLLK(min)": "Formula::Tdllk",
    "tCKSRX(min)": "Formula::Tcksrx",
    "tCKE(min)": "Formula::Tcke",
    "tCKE(min) + 1nCK": "Formula::TckePlus1",
    "tCKE(min) + 1nCK + PL": "Formula::TckePlus1PlusPl",
    "tCK(avg)min + tJIT(per)min_tot": "Formula::TckAvgMinPlusJitMin",
    "tCK(avg)max + tJIT(per)max_tot": "Formula::TckAvgMaxPlusJitMax",
    "RL+4+1": "Formula::RlPlus4Plus1",
    "Programmed WR + roundup(tRP / tCK(avg))": "Formula::ProgrammedWrPlusNrp",
    "(1 + 0.68*ln(n)) * tJIT(per)_total_min": "Formula::TerrNper { max: false }",
    "(1 + 0.68*ln(n)) * tJIT(per)_total_max": "Formula::TerrNper { max: true }",
    "PL": "Formula::Pl",
    "9*tREFI": "Formula::NineTrefi",
    "tMOD+4nCK": "Formula::TmodPlus4",
    "tRFC(min)+10ns": "Formula::TrfcPlus10ns",
    "tRFC4(min)+10ns": "Formula::Trfc4Plus10ns",
    "base": "Formula::TrefiBase",
    "tREFI(base)": "Formula::TrefiBase",
    "tREFI(base)/2": "Formula::TrefiBaseDiv(2)",
    "tREFI(base)/4": "Formula::TrefiBaseDiv(4)",
    "tREFI(base)/8": "Formula::TrefiBaseDiv(8)",
}


BODY_MARKER = "// ---- BODY (hashed) ----"


def fnv1a64(data: bytes) -> int:
    h = 0xCBF29CE484222325
    for b in data:
        h ^= b
        h = (h * 0x100000001B3) & 0xFFFFFFFFFFFFFFFF
    return h


def milli(x) -> int:
    """Exact thousandths of the printed number (the printed values have at most three decimals)."""
    m = round(float(x) * 1000)
    if abs(m - float(x) * 1000) > 1e-6:
        raise SystemExit(f"value {x} has more than three decimals")
    return m


def rs(s) -> str:
    return '"' + str(s).replace("\\", "\\\\").replace('"', '\\"') + '"'


def formula(s: str) -> str:
    if s not in FORMULAS:
        raise SystemExit(f"unknown expression {s!r}: add it to FORMULAS and to Formula in src/spec.rs")
    return FORMULAS[s]


def lim(cell) -> str:
    if cell is None:
        return "Lim::Absent"
    keys = set(cell)
    if keys == {"value"}:
        return f"Lim::Value {{ milli: {milli(cell['value'])}, exclusive: false }}"
    if keys == {"value", "exclusive"}:
        return f"Lim::Value {{ milli: {milli(cell['value'])}, exclusive: {str(bool(cell['exclusive'])).lower()} }}"
    if keys == {"rule", "nck", "ns"}:
        assert cell["rule"] == "max"
        return f"Lim::MaxNckNs {{ nck: {int(cell['nck'])}, ns_milli: {milli(cell['ns'])} }}"
    if keys == {"rule", "nck", "ns_expr"}:
        assert cell["rule"] == "max"
        return f"Lim::MaxNckFormula {{ nck: {int(cell['nck'])}, formula: {formula(cell['ns_expr'])} }}"
    if keys == {"ns_expr"}:
        return f"Lim::Formula({formula(cell['ns_expr'])})"
    if keys == {"expr"}:
        return f"Lim::Formula({formula(cell['expr'])})"
    if keys == {"expr", "rule", "nck", "ns", "plus"}:
        assert cell["rule"] == "max" and cell["plus"] == "PL" and cell["expr"] == "max(5nCK,10ns) + PL"
        return f"Lim::Formula(Formula::MaxNckNsPlusPl {{ nck: {int(cell['nck'])}, ns_milli: {milli(cell['ns'])} }})"
    if keys == {"expr", "plus", "plus_ns"}:
        assert cell["plus"] == "PL" and cell["expr"] == f"PL+{cell['plus_ns']}ns"
        return f"Lim::Formula(Formula::PlPlusNs {{ ns_milli: {milli(cell['plus_ns'])} }})"
    if keys == {"base", "plus"}:
        p = cell["plus"]
        assert set(p) == {"rule", "nck", "ns"} and p["rule"] == "max"
        return f"Lim::BasePlus {{ base: {rs(cell['base'])}, nck: {int(p['nck'])}, ns_milli: {milli(p['ns'])} }}"
    if keys == {"na"}:
        return "Lim::Na"
    if keys == {"blank"}:
        return "Lim::Blank"
    if keys == {"see_note"}:
        return f"Lim::SeeNote({int(cell['see_note'])})"
    raise SystemExit(f"unknown cell form {cell!r}")


def variant(p) -> str:
    if "pagesize" in p:
        ps = {"2K": "PageSize::K2", "1K": "PageSize::K1", "1/2K": "PageSize::Half"}[p["pagesize"]]
        return f"Variant::Page({ps})"
    if "refresh_mode" in p:
        mode = int(p["refresh_mode"].removesuffix("X"))
        hot = "85C<Tcase" in p["temp"]
        return f"Variant::Refresh {{ mode: {mode}, hot: {str(hot).lower()} }}"
    if "density" in p:
        gb = int(p["density"].removesuffix("Gb"))
        opt = {None: "RfcOption::Default", "default": "RfcOption::Default", "optional-1": "RfcOption::Optional1",
               "optional-2": "RfcOption::Optional2"}[p.get("option")]
        return f"Variant::Density {{ gb: {gb}, option: {opt} }}"
    return "Variant::None"


def gen_timing(t) -> list[str]:
    out = ["pub static TIMING_ROWS: &[TimingRow] = &["]
    for p in t["param"]:
        if p["grade"] == "all":
            g = "None"
        elif p["grade"] in GRADES:
            g = f"Some({GRADES.index(p['grade'])})"
        else:
            raise SystemExit(f"unknown grade {p['grade']}")
        if "value" in p:  # tREFI rows: top-level value + expr
            mn = f"Lim::Value {{ milli: {milli(p['value'])}, exclusive: false }}"
            mx = "Lim::Absent"
            # the expr must be a known formula (documentation of the derivation)
            formula(p["expr"])
        else:
            mn, mx = lim(p.get("min")), lim(p.get("max"))
        unit = UNITS[p["unit"]]
        if unit == "Unit::Blank":
            for c in (p.get("min"), p.get("max")):
                if c is not None and set(c) in ({"value"}, {"value", "exclusive"}):
                    raise SystemExit(f"{p['id']}: plain value with blank unit")
        notes = ", ".join(str(n) for n in p.get("notes", []))
        out.append(
            f"    TimingRow {{ id: {rs(p['id'])}, name: {rs(p['name'])}, group: {rs(p['group'])}, grade: {g}, "
            f"variant: {variant(p)}, min: {mn}, max: {mx}, unit: {unit}, notes: &[{notes}], src: {rs(p['src'])} }},"
        )
    out.append("];")
    return out


def gen_bins(b) -> list[str]:
    out = ["pub static SPEED_BINS: &[SpeedBinRow] = &["]
    for x in b["bin"]:
        def ps(v):
            return milli(v)

        def opt(key):
            return f"Some({ps(x[key])})" if key in x else "None"

        rows = []
        for r in x["cl"]:
            cwl = ", ".join(str(c) for c in r["cwl"])
            if r.get("reserved"):
                rows.append(
                    f"ClRow {{ cwl: &[{cwl}], cl: {r['cl']}, cl_dbi: {r['cl_dbi']}, tck_min_ps: 0, tck_max_ps: 0, "
                    f"max_incl: false, reserved: true, optional: false }}")
            else:
                rows.append(
                    f"ClRow {{ cwl: &[{cwl}], cl: {r['cl']}, cl_dbi: {r['cl_dbi']}, tck_min_ps: {ps(r['tck_min_ns'])}, "
                    f"tck_max_ps: {ps(r['tck_max_ns'])}, max_incl: {str(bool(r.get('max_incl', False))).lower()}, "
                    f"reserved: false, optional: {str(bool(r.get('optional', False))).lower()} }}")
        assert x["tRAS_ns"]["max"] == "9*tREFI"

        def lst(k):
            return ", ".join(str(c) for c in x.get(k, []))

        out.append(
            f"    SpeedBinRow {{ name: {rs(x['name'])}, rate: {x['data_rate_mts']}, cl_nrcd_nrp: {rs(x['cl_nrcd_nrp'])}, taa_min_ps: {ps(x['tAA_ns']['min'])}, "
            f"taa_max_ps: {ps(x['tAA_ns']['max'])}, trcd_ps: {ps(x['tRCD_ns'])}, trp_ps: {ps(x['tRP_ns'])}, "
            f"tras_min_ps: {ps(x['tRAS_ns']['min'])}, trc_ps: {ps(x['tRC_ns'])}, "
            f"taa_opt_ps: {opt('tAA_optional_min_ns')}, trcd_opt_ps: {opt('tRCD_optional_min_ns')}, "
            f"trp_opt_ps: {opt('tRP_optional_min_ns')}, trc_opt_ps: {opt('tRC_optional_min_ns')}, "
            f"dbi_add: {x['tAA_dbi_add_nck']}, supported_cl: &[{lst('supported_cl')}], "
            f"supported_cl_optional: &[{lst('supported_cl_optional')}], supported_cwl: &[{lst('supported_cwl')}], "
            f"cl_rows: &[{', '.join(rows)}], src: {rs(x['src'])} }},"
        )
    out.append("];")
    bands = [r for r in b["cwl_rule"] if r["id"] == "band_to_cwl_set"][0]["bands"]
    out.append("pub static CWL_BANDS: &[CwlBand] = &[")
    for band in bands:
        cwl = ", ".join(str(c) for c in band["cwl"])
        out.append(f"    CwlBand {{ cwl: &[{cwl}], tck_min_ps: {milli(band['tck_min_ns'])}, "
                   f"tck_max_ps: {milli(band['tck_max_ns'])}, max_incl: {str(bool(band['max_incl'])).lower()} }},")
    out.append("];")
    return out


def gen_commands(c) -> list[str]:
    out = ["pub static COMMAND_ROWS: &[CommandRow] = &["]
    for r in c["command"]:
        f = [rs(r[k]) for k in ("abbr", "name", "cke_prev", "cke_cur", "cs_n", "act_n", "ras_n_a16", "cas_n_a15",
                                 "we_n_a14", "bg", "ba", "c2_c0", "a12_bc_n", "a17_a13_a11", "a10_ap", "a9_a0")]
        notes = ", ".join(str(n) for n in r.get("notes", []))
        out.append(
            f"    CommandRow {{ abbr: {f[0]}, name: {f[1]}, cke_prev: {f[2]}, cke_cur: {f[3]}, cs_n: {f[4]}, act_n: {f[5]}, "
            f"ras_n_a16: {f[6]}, cas_n_a15: {f[7]}, we_n_a14: {f[8]}, bg: {f[9]}, ba: {f[10]}, c2_c0: {f[11]}, "
            f"a12_bc_n: {f[12]}, a17_a13_a11: {f[13]}, a10_ap: {f[14]}, a9_a0: {f[15]}, notes: &[{notes}] }},")
    out.append("];")
    out.append("pub static CKE_ROWS: &[CkeRow] = &[")
    for r in c["cke_row"]:
        notes = ", ".join(str(n) for n in r.get("notes", []))
        out.append(f"    CkeRow {{ current_state: {rs(r['current_state'])}, cke_prev: {rs(r['cke_prev'])}, "
                   f"cke_cur: {rs(r['cke_cur'])}, cmd_n: {rs(r['cmd_n'])}, action_n: {rs(r['action_n'])}, notes: &[{notes}] }},")
    out.append("];")
    return out


def gen_mrs(m) -> list[str]:
    out = ["pub static MODE_REGISTER_ROWS: &[MrRow] = &["]
    for r in m["mr"]:
        fields = []
        for f in r["field"]:
            bits = ", ".join(rs(b) for b in f["bits"])
            enc = ", ".join(f"({rs(e['code'])}, {rs(e['meaning'])})" for e in f.get("encoding", []))
            fields.append(f"MrFieldRow {{ name: {rs(f['name'])}, bits: &[{bits}], encoding: &[{enc}] }}")
        out.append(f"    MrRow {{ index: {r['index']}, name: {rs(r['name'])}, select: {rs(r['select'])}, src: {rs(r['src'])}, "
                   f"fields: &[\n        {(',' + chr(10) + '        ').join(fields)},\n    ] }},")
    out.append("];")
    return out


def generate() -> str:
    data = {}
    hashes = {}
    for s in SOURCES:
        raw = open(os.path.join(REF, s), "rb").read()
        hashes[s] = fnv1a64(raw)
        data[s] = tomllib.loads(raw.decode("utf-8"))
    lines = [
        "// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.",
        "// @generated by tools/ddr4/gen_tables.py from docs/ref/ddr4/*.toml (JESD79-4C extraction). Do not edit.",
        "// Regenerate: python3 tools/ddr4/gen_tables.py ; check: python3 tools/ddr4/gen_tables.py --check",
        "#![allow(clippy::all)]",
        "use crate::spec::*;",
        "",
        "/// FNV-1a 64 of each source TOML at generation time (checked by the `generated_tables_match_toml` test).",
        "pub const SOURCE_HASHES: &[(&str, u64)] = &[",
    ]
    for s in SOURCES:
        lines.append(f"    ({rs(s)}, 0x{hashes[s]:016x}),")
    lines.append("];")
    body = [""]
    body += gen_timing(data["timing.toml"])
    body.append("")
    body += gen_bins(data["speed_bins.toml"])
    body.append("")
    body += gen_commands(data["commands.toml"])
    body.append("")
    body += gen_mrs(data["mode_registers.toml"])
    body_text = "\n".join(body) + "\n"
    lines.append("")
    lines.append("/// FNV-1a 64 of everything after the BODY marker line (checked by `generated_body_is_unmodified`).")
    lines.append(f"pub const BODY_HASH: u64 = 0x{fnv1a64(body_text.encode('utf-8')):016x};")
    lines.append(BODY_MARKER)
    return "\n".join(lines) + "\n" + body_text


def main():
    text = generate()
    if "--check" in sys.argv[1:]:
        cur = open(OUT, encoding="utf-8").read() if os.path.exists(OUT) else ""
        if cur != text:
            print(f"{OUT} is stale: run python3 tools/ddr4/gen_tables.py", file=sys.stderr)
            sys.exit(1)
        print("generated.rs is up to date")
        return
    with open(OUT, "w", encoding="utf-8") as f:
        f.write(text)
    print(f"wrote {OUT}")


if __name__ == "__main__":
    main()
