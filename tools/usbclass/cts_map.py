#!/usr/bin/env python3
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
"""Extract every checkable item of the USB-IF compliance test specifications under /mnt/ssd/carc-models-specs/usbcts and map each one to
a usbclass rule, a run (a test that exercises it), or "not-checkable" with a reason.

Usage: cts_map.py --specs DIR --out DIR      writes cts-ids.txt (doc, id, title) and compliance-map.tsv (+ compliance-map.md)
       cts_map.py --check                    (no specs needed) verifies that the committed map covers the committed id list

The committed files are the gate: tests/compliance.rs requires every id of cts-ids.txt to have a row in compliance-map.tsv, every rule
named there to exist in the rule catalogue and every `run` row to name a test that exists. Regenerate after changing the rules below.
"""
import argparse, os, re, sys, collections

# ---------------------------------------------------------------------------------------------------------------------------------
# extraction
# ---------------------------------------------------------------------------------------------------------------------------------

def lines(path):
    with open(path, errors="replace") as f:
        return f.read().split("\n")


def msc(specs):
    out = []
    L = lines(os.path.join(specs, "MSC-compliance-1.1a.txt"))
    for i, l in enumerate(L):
        m = re.match(r"^\s+(5\.\d+\.\d+)\s+(\S.*)$", l)
        if m and not l.strip().startswith("5.1.1 ") or (m and m.group(1) == "5.1.1"):
            t = m.group(2).strip()
            out.append(("MSC-1.1a", m.group(1), t[:110]))
    return dedup(out)


def uvc(specs, fname, doc):
    out = []
    L = lines(os.path.join(specs, fname))
    for i, l in enumerate(L):
        m = re.match(r"^\s+(6\.\d+\.\d+)\s+(\S.*)$", l)
        if m:
            t = m.group(2).strip()
            j = i + 1
            while j < len(L) and L[j].strip() and not re.match(r"^\s+(Specification Ref|Test Description)", L[j]) and j < i + 3:
                t += " " + L[j].strip()
                j += 1
            out.append((doc, m.group(1), t[:110]))
    return dedup(out)


def uasp(specs):
    out = []
    L = lines(os.path.join(specs, "UASP-ComplianceTestSpec-v0.9b.txt"))
    for l in L:
        m = re.match(r"^(5\.\d+(?:\.\d+)*) ([A-Z]{2}_\d\d) (.*)$", l)
        if m:
            out.append(("UASP-0.9b", m.group(2), m.group(3).strip()[:110]))
        m = re.match(r"^(4\.\d+)\s+\[UAS\]\s*(.*)$", l)
        if m:
            out.append(("UASP-0.9b", "A" + m.group(1), m.group(2).strip()[:110]))
    return dedup(out)


def uac3(specs):
    out = []
    for l in lines(os.path.join(specs, "UAC3-ComplianceTestSpec-v1.10.txt")):
        m = re.match(r"^(3\.2\.\d+)\. (.*?)(?: \(.*\))?\s*$", l)
        if m and "Test" in m.group(2) and "...." not in l:
            out.append(("UAC3-1.10", m.group(1), m.group(2).strip()[:110]))
    return dedup(out)


def bb(specs):
    out = []
    for l in lines(os.path.join(specs, "Billboard_Class_CV_Compliance_Tests-ver_1.1.txt")):
        m = re.match(r"^(TD \d+\.\d+) (.*Test.*)$", l)
        if m and "...." not in l:
            out.append(("Billboard-CV-1.1", m.group(1).replace(" ", ""), m.group(2).strip()[:110]))
    return dedup(out)


def usb3cv(specs):
    """The class sections of the USB 3.2 CV: assertion rows that name a class, subclass, protocol or interface association."""
    out = []
    L = lines(os.path.join(specs, "USB_3.2_CV_Compliance_Tests-ver_1.22.txt"))
    for i, l in enumerate(L):
        m = re.match(r"^\s*(9\.\d+(?:\.\d+)*#\d+)\s+(.*)$", l)
        if m:
            t = m.group(2) + " " + (L[i + 1].strip() if i + 1 < len(L) else "")
            if re.search(r"[Cc]lass|[Ii]nterface [Aa]ssociation|IAD|bFunction", t):
                out.append(("USB3.2-CV-1.22", m.group(1), t.strip()[:110]))
    return dedup(out)


def bridge(specs):
    """The assertion table of the USB Type-C Bridge compliance specification: one item per assertion number (`3.1#2`, `4.2.3#5`); the text is
    the assertion description, the last column of the table (the test number or `Untestable` / `Not tested` / `N/A (Host)`) is kept in it."""
    out = []
    L = lines(os.path.join(specs, "USBTypeCBridge-ComplianceTestSpec-v1.02.txt"))
    cur = None
    for l in L[115:2200]:
        m = re.match(r"^\s*(\d+(?:\.\d+)*#\d+)\s+(.*)$", l)
        if m:
            cur = [m.group(1), m.group(2).strip()]
            out.append(cur)
        elif cur and l.strip() and not l.strip().startswith(("Subsection", "Assertion", "Number", "Page", "USB Command")):
            cur[1] += " " + l.strip()
    return dedup([("Bridge-CTS-1.02", a, re.sub(r"\s+", " ", t)[:110]) for a, t in out])


def dedup(rows):
    seen, res = set(), []
    for r in rows:
        if (r[0], r[1]) not in seen:
            seen.add((r[0], r[1]))
            res.append(r)
    return res

# ---------------------------------------------------------------------------------------------------------------------------------
# mapping
# ---------------------------------------------------------------------------------------------------------------------------------

R = "rule"
RUN = "run"
FAM = "family"
NC = "not-checkable"

REASONS = {
    "ch9": "USB 2.0 / 3.2 chapter 9 device-framework behaviour: judged by the usb / usb3 protocol checkers (rules USB-D*, U3-D*), not by a class rule",
    "cbi": "Control/Bulk/Interrupt transport (CBI, protocol 00h / 01h) is not modelled; only Bulk-Only and UAS are",
    "multi": "needs more than one device or run (serial number uniqueness across devices)",
    "stim": "needs a stimulus the host driver does not issue (it is a device-conformance probe); the device model and checker rules for it exist where noted in the rule catalogue",
    "unit": "AudioControl / VideoControl unit, effect, processing or extension unit descriptor or control not modelled (terminals, clock sources, streaming interfaces and the clock requests are)",
    "ctl": "camera / processing / extension unit control request semantics (brightness, exposure, focus, ...) are device specific and not modelled",
    "badd": "Basic Audio Device Definition profile not modelled",
    "scsi": "SCSI data content beyond the subset of crates/usbclass/src/scsi.rs (VPD designators, version descriptors, REPORT LUNS) is not modelled",
    "uas": "UAS protocol behaviour beyond single and sequential commands (queue full, task set full, abort of queued commands, link-level ERDY / NRDY) is not modelled; link level is judged by the usb3 lane's rules",
    "phys": "needs the physical layer, power or timing stimulus (suspend, L1 / L2, remote wake, enumeration timing) judged by the usb / usb3 lanes",
    "media": "needs audio / video payload content analysis (capture quality, codecs, encoders) beyond payload framing",
    "enc": "UVC 1.5 encoding units, still image capture, H.264 / VP8 / MPEG-2 payloads and streaming frame types are not modelled",
    "pdspec": "the message formats of USB PD authentication and firmware update (USB Type-C Authentication, USB PD Firmware Update) are not in the specification set: the Bridge only carries them (rule BRG-12 checks the transport)",
    "host": "a requirement on the OS class driver that is not visible on the bus beyond the request fields (rules BRG-4, BRG-5 and BRG-13 judge those)",
    "mfg": "manufacturer / string content or vendor descriptor policy that is not a class protocol rule",
}


def pick(doc, i, t):
    s = t.lower()
    if doc == "MSC-1.1a":
        d = {
            "5.1.1": (R, "MSC-4"), "5.1.2": (R, "MSC-4"), "5.1.3": (R, "MSC-4"), "5.1.4": (NC, "multi"), "5.1.5": (R, "MSC-1"), "5.1.6": (R, "MSC-1"),
            "5.1.7": (R, "MSC-1"), "5.1.8": (R, "MSC-2"), "5.1.9": (NC, "cbi"), "5.1.10": (NC, "cbi"), "5.1.11": (NC, "cbi"), "5.1.12": (NC, "cbi"),
            "5.2.1": (R, "BOT-19"), "5.2.2": (R, "BOT-19"), "5.2.3": (R, "BOT-1 BOT-2 BOT-3 SCSI-6"), "5.2.4": (NC, "stim"),
            "5.2.5": (RUN, "msc.rs:thirteen_cases case 1 (Hn = Dn, direction bit 0) and msc_host.rs sessions"),
            "5.3.1": (R, "BOT-10"), "5.3.2": (R, "BOT-10"), "5.3.3": (R, "BOT-11"), "5.3.4": (R, "BOT-12"), "5.3.5": (R, "BOT-13"),
            "5.4.1": (R, "BOT-19"), "5.4.2": (NC, "ch9"), "5.5.1": (NC, "stim"), "5.5.2": (NC, "stim"), "5.5.3": (R, "BOT-20"), "5.5.4": (R, "BOT-20"),
            "5.5.5": (R, "BOT-20"), "5.5.6": (R, "BOT-20 BOT-9"), "5.5.7": (R, "BOT-20 BOT-9"),
            "5.6.1": (R, "BOT-16"), "5.6.2": (R, "BOT-15"), "5.6.3": (R, "BOT-15"), "5.6.4": (R, "BOT-16 BOT-17"), "5.6.5": (R, "BOT-16 BOT-17"),
            "5.6.6": (R, "BOT-16"), "5.6.7": (R, "BOT-15"), "5.6.8": (R, "BOT-15"), "5.6.9": (R, "BOT-16"), "5.6.10": (R, "BOT-15"), "5.6.11": (R, "BOT-16"),
            "5.6.12": (R, "BOT-16"), "5.6.13": (R, "BOT-15"),
            "5.7.1": (RUN, "msc_host.rs:msc_session (TEST UNIT READY, INQUIRY, REQUEST SENSE, READ CAPACITY, READ(10), WRITE(10), MODE SENSE) against the device model"),
            "5.7.2": (RUN, "msc_host.rs:msc_session (optional commands: READ CAPACITY(16), READ / WRITE(16), MODE SENSE(6)) and the failing-command path"),
            "5.8.1": (R, "BOT-21"), "5.8.2": (R, "SCSI-2"),
        }
        return d.get(i, (NC, "stim"))
    if doc == "Bridge-CTS-1.02":
        sec, n = i.split("#")
        n = int(n)
        if re.search(r"untestable|not tested|Not Tested", t, re.I):
            return (NC, "pdspec") if re.search(r"Firmware|Authentication", t) else (NC, "host")
        d = {
            "1.4": (R, "BRG-3"), "3.1": (R, "BRG-1"), "3.2.1": (R, "BRG-3"), "3.2.1.1": (R, "BRG-4"), "3.2.1.2": (R, "BRG-9"),
            "3.2.2": (R, "BRG-3"), "3.2.2.1": (R, "BRG-4"), "3.2.2.2": (R, "BRG-4"), "3.2.2.3": (R, "BRG-9"), "3.2.3": (R, "BRG-3"),
            "3.2.3.1": (R, "BRG-4"), "3.2.3.2": (R, "BRG-9"), "3.2.4": (R, "BRG-3"), "3.2.4.1": (R, "BRG-4"), "3.2.4.2": (R, "BRG-9"),
            "4": (R, "BRG-5"), "4.1.1": (R, "BRG-5"), "4.2.1": (R, "BRG-5"),
        }
        if sec == "2":
            return (NC, "host")
        if sec == "3.1":
            if n == 1:
                return (NC, "ch9")
            if 7 <= n <= 18:
                return (R, "BRG-2 BRG-8") if n == 12 else (R, "BRG-2")
            if n in (22, 23):
                return (R, "BRG-9")
            return (R, "BRG-1")
        if sec == "5.1":
            return (NC, "ch9")
        if sec.startswith("5.8"):
            return (NC, "phys")
        if sec == "5.2":
            return (R, "BRG-11") if n == 1 else (R, "BRG-10") if n <= 4 else (R, "BRG-4") if n <= 6 else (R, "BRG-13") if n <= 19 else (R, "BRG-11") if n <= 21 else (NC, "host")
        if sec in ("5.2.1", "5.2.2"):
            return (R, "BRG-11 BRG-7")
        if sec == "5.2.3":
            return (R, "BRG-10 BRG-7")
        if sec == "5.2.4":
            return (R, "BRG-6 BRG-10")
        if sec == "5.2.5":
            return (R, "BRG-13")
        if sec in ("5.3", "5.3.1", "5.3.2", "5.5"):
            return (R, "BRG-12")
        if sec == "5.4" or sec == "5.4.1":
            return (NC, "pdspec")
        if sec == "5.7":
            return (R, "BRG-11")
        if sec == "3.2.2.2" and n == 1:
            return (R, "BRG-12")
        if sec == "3.2.2.3" and n == 5:
            return (R, "BRG-9 BRG-12")
        if sec == "3.2.4.2" and n == 1:
            return (R, "BRG-12")
        if sec in d:
            return d[sec]
        if sec == "4.1.2":
            return (R, "BRG-7") if n == 1 else (R, "BRG-6")
        if re.match(r"^4\.2\.\d+$", sec):
            if re.search(r"Response", t) and re.search(r"Data|bmAttributes|bNumConnectors|Operation Mode|Connector Status|Error Information|PDO|Vendor", t) and not re.search(r"Indicator|Data Length", t):
                return (R, "BRG-8")
            if re.search(r"Response|Indicator|Data Length", t) and not re.search(r"Command field|Command shall", t):
                return (R, "BRG-7")
            if re.search(r"Data field|Data structure|bNumConnectors|bmAttributes|bcd|PDO", t):
                return (R, "BRG-8")
            return (R, "BRG-5")
        return (NC, "host")
    if doc == "Billboard-CV-1.1":
        return (R, "BB-1 BB-2 BB-3")
    if doc == "UAC3-1.10":
        d = {"3.2.1": (R, "UAC-1"), "3.2.2": (R, "GEN-2"), "3.2.3": (R, "UAC-3"), "3.2.4": (R, "UAC-5"), "3.2.6": (R, "UAC-1"), "3.2.9": (R, "UAC-2"),
             "3.2.10": (R, "UAC-2"), "3.2.20": (R, "UAC-2"), "3.2.24": (R, "UAC-3"), "3.2.36": (R, "UAC-4"), "3.2.54": (R, "UAC-6 UAC-7"),
             "3.2.58": (R, "UAC-8"), "3.2.37": (NC, "media"), "3.2.27": (NC, "unit")}
        if i in d:
            return d[i]
        if re.search(r"badd", s):
            return (NC, "badd")
        if re.search(r"input terminal|output terminal|clock source", s):
            return (R, "UAC-2")
        if re.search(r"audio streaming interface descriptor|streaming interface descriptor", s):
            return (R, "UAC-3")
        if re.search(r"isochronous audio data endpoint", s):
            return (R, "UAC-5")
        if re.search(r"audio format", s):
            return (R, "UAC-4")
        if re.search(r"header|descriptor test", s) and re.search(r"ac interface|header", s):
            return (R, "UAC-1")
        if re.search(r"descriptor test", s):
            return (NC, "unit")
        if re.search(r"clock", s) and re.search(r"request", s):
            return (R, "UAC-6 UAC-7") if "source" in s else (NC, "unit")
        if re.search(r"control|capture|memory|l1|inten|string", s):
            return (NC, "unit")
        return (NC, "unit")
    if doc == "UASP-0.9b":
        n = i
        d = {
            "DS_01": (R, "UASP-2"), "DS_02": (R, "UASP-2"), "DS_03": (R, "UASP-2"), "DS_04": (R, "UASP-2"), "DS_05": (R, "UASP-2"), "DS_06": (R, "UASP-2"),
            "DS_07": (R, "UASP-2"), "DS_08": (R, "UASP-2"), "DS_09": (R, "GEN-3"), "DS_10": (R, "UASP-1"), "DS_11": (R, "UASP-1"), "DS_12": (R, "GEN-3"),
            "VH_01": (R, "UASP-4"), "VH_02": (R, "UASP-4"), "VH_03": (R, "UASP-4"), "VH_04": (R, "UASP-4"), "VH_05": (R, "UASP-5"), "VH_06": (R, "UASP-5"),
            "HS_07": (R, "UASP-5 UASP-9"), "VH_07": (R, "UASP-6"), "VH_08": (R, "UASP-6"), "VH_09": (NC, "uas"), "VH_10": (NC, "uas"),
            "HS_01": (R, "UASP-6"), "HS_02": (R, "UASP-6"), "HS_03": (NC, "uas"), "HS_04": (R, "UASP-7"), "HS_05": (NC, "scsi"), "HS_06": (NC, "scsi"),
            "VS_01": (R, "UASP-3"), "VS_02": (NC, "uas"), "VS_03": (NC, "uas"), "VS_04": (NC, "uas"), "VS_05": (NC, "uas"), "VS_06": (NC, "uas"),
            "VS_07": (NC, "uas"), "VS_08": (NC, "uas"), "VS_09": (R, "UASP-5"), "VS_10": (R, "UASP-5"), "SS_08": (R, "UASP-5 UASP-9"),
            "SS_01": (R, "UASP-6"), "SS_02": (R, "UASP-6"), "SS_03": (R, "UASP-6"), "SS_04": (NC, "uas"), "SS_05": (R, "UASP-7"), "SS_06": (NC, "scsi"),
            "SS_07": (NC, "scsi"), "VA_01": (R, "UASP-4"), "VA_02": (R, "UASP-4"), "VA_03": (R, "UASP-4"), "VA_04": (R, "UASP-4"), "VA_05": (R, "UASP-6 UASP-8"),
            "VA_06": (R, "SCSI-1"), "VA_07": (RUN, "uasp.rs:uasp_session (TEST UNIT READY)"), "VA_08": (R, "SCSI-3"), "VA_09": (NC, "scsi"),
            "VA_10": (R, "UASP-4"), "VA_11": (R, "UASP-4"), "VA_12": (NC, "scsi"), "VA_13": (NC, "scsi"),
            "SA_01": (R, "UASP-7"), "SA_02": (R, "UASP-7"), "SA_03": (R, "UASP-7"), "SA_04": (R, "UASP-7"), "SA_05": (R, "UASP-7"), "SA_06": (R, "UASP-7"),
            "SA_07": (R, "UASP-7"), "SA_08": (R, "UASP-7"), "SA_09": (R, "UASP-7"),
        }
        if n in d:
            return d[n]
        if n.startswith("A4."):
            if "tag" in s:
                return (R, "UASP-5")
            if "single usb packet" in s or "information unit" in s:
                return (R, "UASP-4")
            if "pipe usage" in s or "descriptor" in s:
                return (R, "UASP-2")
            if "task management" in s:
                return (R, "UASP-7")
            if "sense iu" in s:
                return (R, "UASP-8")
            if "stream" in s:
                return (R, "UASP-3")
            return (NC, "uas")
        return (NC, "uas")
    if doc.startswith("UVC"):
        if re.search(r"probe|commit", s):
            return (R, "UVC-6 UVC-7")
        if re.search(r"payload header|fid|eof|pts|scr", s):
            return (R, "UVC-8 UVC-9")
        if re.search(r"encod|still|h\.264|vp8|mpeg|frame based|stream based|temporal|dv ", s):
            return (NC, "enc")
        if re.search(r"vc interface header|video control interface header|bincollection|bainterfacenr", s):
            return (R, "UVC-1")
        if re.search(r"terminal descriptor|source id|entity id|unique", s):
            return (R, "UVC-2")
        if re.search(r"input header|output header|vs interface|streaming interface", s):
            return (R, "UVC-3")
        if re.search(r"format|frame descriptor|interval|bits per pixel|guid|dwmax", s):
            return (R, "UVC-4")
        if re.search(r"endpoint|alternate|bandwidth|isochronous|bulk|wmaxpacket", s):
            return (R, "UVC-5")
        if re.search(r"interface association|iad", s):
            return (R, "GEN-2")
        if re.search(r"processing unit|extension unit|selector unit|camera terminal|control", s):
            return (NC, "ctl")
        if re.search(r"device descriptor|configuration descriptor|string|device_qualifier|qualifier|binterface|bnum", s):
            return (R, "GEN-3") if "bnum" in s else (NC, "ch9")
        return (NC, "unit")
    if doc == "USB3.2-CV-1.22":
        if re.search(r"interface association|iad", s):
            return (R, "GEN-2")
        return (NC, "ch9")
    return (NC, "stim")

# ---------------------------------------------------------------------------------------------------------------------------------

def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--specs", default="/mnt/ssd/carc-models-specs/usbcts")
    ap.add_argument("--out", default=os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "..", "docs", "ref", "usbclass"))
    a = ap.parse_args()
    rows = []
    rows += msc(a.specs)
    rows += uvc(a.specs, "USB_Video_Class_Compliance_1_1.txt", "UVC-1.1")
    rows += uvc(a.specs, "USB_Video_Class_Compliance_UVC_1.5_Addendum_M1.txt", "UVC-1.5")
    rows += uasp(a.specs)
    rows += uac3(a.specs)
    rows += bb(a.specs)
    rows += bridge(a.specs)
    rows += usb3cv(a.specs)
    os.makedirs(a.out, exist_ok=True)
    with open(os.path.join(a.out, "cts-ids.txt"), "w") as f:
        f.write("# doc\tid\ttitle  (generated by tools/usbclass/cts_map.py from /mnt/ssd/carc-models-specs/usbcts)\n")
        for r in rows:
            f.write("\t".join(r) + "\n")
    cnt = collections.Counter()
    with open(os.path.join(a.out, "compliance-map.tsv"), "w") as f:
        f.write("# doc\tid\tstatus\trules-or-run\treason\n")
        for doc, i, t in rows:
            st, x = pick(doc, i, t)
            # keyword matches (not an explicit per-item decision) only say that the rule covers the subject of the item
            if st == R and (doc.startswith("UVC") or doc in ("UAC3-1.10", "USB3.2-CV-1.22") or i.startswith("A4.") or (doc == "Bridge-CTS-1.02" and (i.startswith("4.") or i.startswith("5.")))):
                st = FAM
            if st == NC:
                f.write(f"{doc}\t{i}\t{st}\t-\t{REASONS[x]}\n")
            elif st == RUN:
                f.write(f"{doc}\t{i}\t{st}\t{x}\t-\n")
            else:
                f.write(f"{doc}\t{i}\t{st}\t{x}\t-\n")
            cnt[(doc, st)] += 1
    with open(os.path.join(a.out, "compliance-map.md"), "w") as f:
        f.write("<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->\n# Compliance test map\n\n")
        f.write("Generated by `tools/usbclass/cts_map.py` from the compliance specifications under `/mnt/ssd/carc-models-specs/usbcts`; the rows are in\n`compliance-map.tsv`, the extracted items in `cts-ids.txt`, and `tests/compliance.rs` gates that the two agree and that every rule and run named exists.\n\n")
        f.write("`rule`: a catalogue rule of `rules.md` reports the defect (each rule has a negative test). `family`: chosen by keyword, the rule covers the subject of the item but the exact field of the item may be narrower or wider than the rule text (read the rule). `run`: a session of the host driver against the device model\nexercises the item. `not-checkable`: the reason is in the table of reasons below.\n\n")
        f.write("| document | items | rule | family | run | not-checkable |\n|---|---|---|---|---|---|\n")
        docs = sorted({d for d, _ in cnt})
        for d in docs:
            f.write(f"| {d} | {sum(cnt[(d, s)] for s in (R, FAM, RUN, NC))} | {cnt[(d, R)]} | {cnt[(d, FAM)]} | {cnt[(d, RUN)]} | {cnt[(d, NC)]} |\n")
        f.write("\n## Reasons an item is not checkable\n\n")
        for k, v in REASONS.items():
            f.write(f"* {v}\n")
    print({f"{d}/{s}": c for (d, s), c in sorted(cnt.items())})


if __name__ == "__main__":
    main()
