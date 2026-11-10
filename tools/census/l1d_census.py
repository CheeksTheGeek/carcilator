#!/usr/bin/env python3 -I
"""Static cache-line census of a generated carc-codegen-native `main.rs` (v8-l1d).

usage: l1d_census.py MAIN_RS OUT.json

Exact where the generated text is explicit, an upper bound elsewhere:
  * field offsets/sizes: computed from the `#[repr(C)]` struct text (natural alignment, u128 = 16),
    the base of `D0` is assumed 64-byte aligned;
  * a field read/write touches the whole field, except `w_get/w_put(&s.gN.vM, W, LSB, N)` which
    touches bytes LSB/8 .. (LSB+N-1)/8, and `track::snap(&s.gN.vM)` of N bytes (the change-detection
    snapshot), which touches the N bytes from the field's address;
  * the callee closure (`u0_N(s)` ...) is followed, so a clocked arm includes its units;
  * heap contents of `Vec` queues and arrays handled through pointers are not modelled (only the
    24-byte headers).
Records, per function: lines read / written (by field kind) and bytes (by kind).
"""
import json, re, sys

src = open(sys.argv[1]).read()
lines = src.split("\n")

# ---------------------------------------------------------------- types
def tsize(t):
    t = t.strip()
    m = {"u8": (1, 1), "i8": (1, 1), "bool": (1, 1), "u16": (2, 2), "i16": (2, 2), "u32": (4, 4), "i32": (4, 4),
         "u64": (8, 8), "i64": (8, 8), "usize": (8, 8), "u128": (16, 16), "i128": (16, 16), "f64": (8, 8)}
    if t in m:
        return m[t]
    if t.startswith("["):
        # [T; N]
        inner, n = re.match(r"\[(.*);\s*(\d+)\]$", t).groups()
        s, a = tsize(inner)
        return (s * int(n), a)
    if t.startswith("*"):
        return (8, 8)
    if t.startswith("Vec<"):
        return (24, 8)
    if t in STRUCTS:
        return STRUCTS[t]
    raise ValueError(t)

STRUCTS = {}      # name -> (size, align)
FIELDS = {}       # struct -> [(name, offset, size, type)]
struct_re = re.compile(r"^pub struct (D0g?\d*) \{$")
order = []
i = 0
raw = {}
while i < len(lines):
    m = struct_re.match(lines[i])
    if m:
        name = m.group(1)
        j = i + 1
        fl = []
        while lines[j] != "}":
            f = lines[j].strip().rstrip(",")
            assert f.startswith("pub "), f
            n, t = f[4:].split(": ", 1)
            fl.append((n, t))
            j += 1
        raw[name] = fl
        order.append(name)
        i = j
    i += 1
for name in order:  # D0g* first, D0 last (file order)
    off = 0
    al = 1
    out = []
    for n, t in raw[name]:
        s, a = tsize(t)
        off = (off + a - 1) // a * a
        out.append((n, off, s, t))
        off += s
        al = max(al, a)
    size = (off + al - 1) // al * al
    STRUCTS[name] = (size, al)
    FIELDS[name] = out

# flat field table of D0: key "gN.vM" or "dm" -> (offset, size, kind)
def kind_of(n):
    m = re.match(r"([a-z]+)\d*$", n)
    p = m.group(1) if m else n
    return {"v": "var", "n": "nba", "np": "trig", "tp": "trig", "ip": "misc", "q": "queue", "dm": "dirty", "cm": "dirty",
            "rn": "dirty", "om": "dirty", "dq": "misc", "am": "misc", "rs": "mark", "re": "mark", "ps": "misc"}.get(p, "misc")

FLAT = {}
TYPES = {}
d0off = 0
for n, off, s, t in FIELDS["D0"]:
    if t in FIELDS:
        for n2, off2, s2, t2 in FIELDS[t]:
            FLAT[f"{n}.{n2}"] = (off + off2, s2, kind_of(n2), tsize(t2)[1])
            TYPES[f"{n}.{n2}"] = t2
    else:
        FLAT[n] = (off, s, kind_of(n), tsize(t)[1])
        TYPES[n] = t
D0_SIZE = STRUCTS["D0"][0]

# ---------------------------------------------------------------- functions
fn_re = re.compile(r"^(?:pub(?:\(crate\))? )?fn ([A-Za-z_0-9]+)\(")
starts = []
for ln, l in enumerate(lines):
    m = fn_re.match(l)
    if m:
        starts.append((ln, m.group(1)))
item_re = re.compile(r"^(#\[|pub |fn |impl |struct |unsafe |static |const |use )")
FN = {}
for k, (ln, name) in enumerate(starts):
    e = ln + 1
    while e < len(lines) and not item_re.match(lines[e]):
        e += 1
    FN[name] = (ln, e)

acc_re = re.compile(r"s\.((?:g\d+\.)?[a-z]+\d*)((?:\[[^\]]*\]|\.\d+)*)")
w_re = re.compile(r"w_(get|put)\((&mut |&)?$")
call_re = re.compile(r"\b([a-z]\d*_\d+|[a-z]+\d+)\(s[,)]")
wr_op = re.compile(r"\s*(?:=(?!=)|\|=|&=|\^=|<<=|>>=|\+=|-=|\*=)")

def analyse_text(text):
    """-> dict field -> {'r': [(lo,hi)], 'w': [(lo,hi)]} byte ranges relative to the field; snap spans separate."""
    res = {}
    snaps = []   # (field, nbytes)
    calls = set()
    for m in acc_re.finditer(text):
        f = m.group(1)
        if f not in FLAT:
            # s.q123.is_empty() etc: queue header; kind_of via name
            continue
        off, size, kind, _al = FLAT[f]
        pre = text[max(0, m.start() - 70):m.start()]
        post = text[m.end():m.end() + 12]
        lo, hi = 0, size
        mode = "r"
        idx = m.group(2)
        ia = False
        if idx.startswith("[") and kind != "queue":
            tm = re.match(r"\[(.*);\s*(\d+)\]$", TYPES[f])
            if tm:
                es = tsize(tm.group(1))[0]
                cm = re.match(r"\[(\d+)\]", idx)
                if cm and int(cm.group(1)) < int(tm.group(2)):
                    lo, hi = int(cm.group(1)) * es, (int(cm.group(1)) + 1) * es
                else:
                    ia = True
                    hi = es
        pm = re.search(r"(snap(?:::<[^>]*>)?\(|w_get\(|w_put\(|diff_t\(|ne_all\()(&mut |&)?$", pre)
        if pm:
            fnm, amp = pm.group(1), pm.group(2)
            if fnm.startswith("snap"):
                # span: N from `let rbK: [u8; N] =` before, or `snap::<_, N>`
                nm = re.search(r"snap::<[^,>]*,\s*(\d+)>\($", pre)
                if nm:
                    n = int(nm.group(1))
                else:
                    nm = re.search(r"\[u8;\s*(\d+)\]\s*=\s*(?:carcilator_rt::native::)?(?:track::)?$", pre[:pm.start()])
                    n = int(nm.group(1)) if nm else size
                snaps.append((f, n))
                continue
            if fnm.startswith("w_get") or fnm.startswith("w_put"):
                # w_get(&X, W, LSB, N)
                am = re.match(r",\s*(\d+),\s*(\d+),\s*(\d+)", text[m.end():m.end() + 40])
                if am:
                    w, lsb, n = map(int, am.groups())
                    lo, hi = lsb // 8, min(size, (lsb + n - 1) // 8 + 1)
                mode = "w" if fnm.startswith("w_put") else "r"
                ent = res.setdefault(f, {"r": [], "w": []})
                ent[mode].append((lo, hi, False))
                if mode == "w":
                    ent["r"].append((lo, hi, False))   # sub-word put is a read-modify-write
                continue
        if pre.endswith("&mut "):
            mode = "w"
            ent = res.setdefault(f, {"r": [], "w": []})
            ent["w"].append((lo, hi, ia)); ent["r"].append((lo, hi, ia))
            continue
        # plain write if followed by assignment operator
        mp = re.match(r"(?:\[[^\]]*\]|\.\d+)*", text[m.end() - len(m.group(2)):m.end() + 40])
        tail = text[m.end():m.end() + 6]
        if wr_op.match(tail):
            ent = res.setdefault(f, {"r": [], "w": []})
            ent["w"].append((lo, hi, ia))
            if not re.match(r"\s*=(?!=)", tail):
                ent["r"].append((lo, hi, ia))
            continue
        ent = res.setdefault(f, {"r": [], "w": []})
        ent["r"].append((lo, hi, ia))
    for m in call_re.finditer(text):
        if m.group(1) in FN:
            calls.add(m.group(1))
    return res, snaps, calls

CACHE = {}
def fn_closure(name, seen=None):
    """merged (res, snaps) for `name` and callees."""
    if name in CACHE:
        return CACHE[name]
    seen = seen or set()
    if name in seen:
        return {}, []
    seen = seen | {name}
    a, b = FN[name]
    text = "\n".join(lines[a:b])
    res, snaps, calls = analyse_text(text)
    for c in sorted(calls):
        if c == name:
            continue
        r2, s2 = fn_closure(c, seen)
        for f, e in r2.items():
            ent = res.setdefault(f, {"r": [], "w": []})
            ent["r"] += e["r"]; ent["w"] += e["w"]
        snaps += s2
    CACHE[name] = (res, snaps)
    return res, snaps

def merge(rngs):
    merged = []
    for lo, hi in sorted(rngs):
        if merged and lo <= merged[-1][1]:
            merged[-1][1] = max(merged[-1][1], hi)
        else:
            merged.append([lo, hi])
    return merged

def summarize(res, snaps):
    """-> per kind: sets of lines read / written (exact ranges), bytes, and `ia` = number of fields
    accessed by a data-dependent array index (one element, one unknown line, per field and mode)"""
    out = {}
    explicit = set()
    det = {}
    for f, e in res.items():
        off, size, kind, _al = FLAT[f]
        o = out.setdefault(kind, {"rl": set(), "wl": set(), "rb": 0, "wb": 0, "ria": 0, "wia": 0})
        d = []
        for mode, key, bkey, ikey in (("r", "rl", "rb", "ria"), ("w", "wl", "wb", "wia")):
            fixed = [(lo, hi) for lo, hi, ia in e[mode] if not ia]
            idxd = [(lo, hi) for lo, hi, ia in e[mode] if ia]
            nb = 0
            for lo, hi in merge(set(fixed)):
                if hi <= lo:
                    continue
                nb += hi - lo
                for L in range((off + lo) // 64, (off + hi - 1) // 64 + 1):
                    o[key].add(L)
                    explicit.add(L)
            if idxd:
                o[ikey] += 1
                nb += max(h - l for l, h in idxd)
            d.append(nb)
            d.append(1 if idxd else 0)
            o[bkey] += nb
        det[f] = [d[0], d[2], d[1], d[3]]   # rbytes, wbytes, r-indexed, w-indexed
    snapl = set()
    snapb = 0
    for f, n in snaps:
        off, size, kind, _al = FLAT[f]
        snapb += n
        for L in range(off // 64, (off + n - 1) // 64 + 1):
            snapl.add(L)
    res_out = {k: {"rl": sorted(v["rl"]), "wl": sorted(v["wl"]), "rb": v["rb"], "wb": v["wb"], "ria": v["ria"], "wia": v["wia"]} for k, v in out.items()}
    res_out["snap"] = {"rl": sorted(snapl - explicit), "wl": [], "rb": snapb, "wb": 0, "ria": 0, "wia": 0, "all": sorted(snapl)}
    res_out["det"] = det
    return res_out

out = {"d0_size": D0_SIZE, "fields": {k: list(v) for k, v in FLAT.items()}, "dc": {}, "arm": {}, "fn": {}}

# comb clusters
for name in FN:
    if re.fullmatch(r"dc\d+", name):
        res, snaps = fn_closure(name)
        out["dc"][name[2:]] = summarize(res, snaps)

# clocked arms: `crunK` bodies split by `   N => {` arms
arm_re = re.compile(r"^\s+(\d+) => \{")
for name in FN:
    if re.fullmatch(r"(crun|ccm)\d+", name):
        a, b = FN[name]
        cur = None
        buf = []
        arms = {}
        for l in lines[a:b]:
            m = arm_re.match(l)
            if m:
                if cur is not None:
                    arms[cur] = "\n".join(buf)
                cur = int(m.group(1)); buf = [l]
            elif cur is not None:
                buf.append(l)
        if cur is not None:
            arms[cur] = "\n".join(buf)
        for bit, text in arms.items():
            res, snaps, calls = analyse_text(text)
            for c in sorted(calls):
                r2, s2 = fn_closure(c)
                for f, e in r2.items():
                    ent = res.setdefault(f, {"r": [], "w": []})
                    ent["r"] += e["r"]; ent["w"] += e["w"]
                snaps += s2
            out["arm"][f"{name}.{bit}"] = summarize(res, snaps)

# everything else of interest
for name in ("eval_post", "sync_out", "dw0", "silent_wake"):
    if name in FN:
        res, snaps = fn_closure(name)
        out["fn"][name] = summarize(res, snaps)

json.dump(out, open(sys.argv[2], "w"))
print("fields", len(FLAT), "D0 size", D0_SIZE, "dc", len(out["dc"]), "arms", len(out["arm"]))
