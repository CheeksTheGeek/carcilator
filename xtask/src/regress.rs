// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! `cargo xtask regress`: run Verilator's `test_regress` driver against
//! Carcilator (or, to validate the harness itself, against the reference
//! Verilator) and record one status row per test.
//!
//! Design (recon/05 sections 2 and 4):
//! * `/root/verilator-og-reference/test_regress` is copied to
//!   `/mnt/bulk/carc-regress/<tag>/<simulator>/test_regress`; only the copy is
//!   patched (the driver invoked `perl $VERILATOR_ROOT/bin/verilator`; the patch
//!   drops `perl` so any executable can stand in, and adds the tier hook).
//! * `carcilator` mode: a fake `VERILATOR_ROOT` whose `bin/verilator` is a shell
//!   shim exec'ing the built `carcilator` binary. Everything else in `bin/` and
//!   `include/` points at the reference install so the driver, `make` and
//!   `verilated.mk` keep working.
//! * `verilator` mode: `VERILATOR_ROOT` is the reference install itself.
//!
//! Tiers (diag_text tests only; every other class is judged by the unmodified
//! driver): `S` = exit status, `T` = (severity, code, file, line) of every
//! diagnostic line equals the golden's, `E` = byte exact (after the driver's own
//! log normalisation). The patched driver records, per compare, whether the log
//! was exact or not; the T/S distinction is computed here in Rust.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};

use crate::refv;

/// A compile log containing this string marks a test as `unsupported` rather
/// than `fail`: Carcilator knows it does not implement the feature.
pub const UNSUPPORTED_MARKER: &str = "%Error-CARC-UNSUPPORTED";
/// What the CIR elaborator prints for a construct it does not lower (`Code::Unsupported`).
pub const UNSUPPORTED_MARKER_V2: &str = "%Error-UNSUPPORTED";

pub const REGRESS_ROOT: &str = "/mnt/bulk/carc-regress";

/// The work root: `CARC_REGRESS_ROOT` when set (the default disk ran out of inodes), else
/// [`REGRESS_ROOT`].
fn regress_root() -> PathBuf {
    std::env::var_os("CARC_REGRESS_ROOT").map_or_else(|| PathBuf::from(REGRESS_ROOT), PathBuf::from)
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Tier {
    S,
    T,
    E,
}

impl Tier {
    pub fn parse(s: &str) -> Option<Tier> {
        match s {
            "S" => Some(Tier::S),
            "T" => Some(Tier::T),
            "E" => Some(Tier::E),
            _ => None,
        }
    }
    pub fn letter(self) -> &'static str {
        match self {
            Tier::S => "S",
            Tier::T => "T",
            Tier::E => "E",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Simulator {
    Carcilator,
    Verilator,
}

#[derive(Clone, Debug)]
pub struct Opts {
    pub filter: Option<String>,
    pub jobs: usize,
    pub simulator: Simulator,
    pub check: bool,
    pub tier: Tier,
    pub sample: Option<usize>,
    pub out: Option<PathBuf>,
    pub tag: String,
    /// Use this binary behind the shim instead of building `carcilator`.
    pub carcilator_bin: Option<PathBuf>,
    /// Run the frozen v1 pipeline (`carcilator --reference-port`). Results go to
    /// `docs/regress-status-reference-port.tsv`; `--check` still compares with the baseline.
    pub reference_port: bool,
    /// Front-end acceptance mode: every verilate command is run with `--lint-only` against both
    /// the reference Verilator and Carcilator; a test passes when their exit status agrees.
    /// Results go to `docs/regress-status-frontend.tsv`.
    pub frontend_only: bool,
    /// `--simulator carcilator-interp`: `carcilator --interp` (slang -> CIR -> interpreter). Results
    /// go to `docs/regress-status-v2.tsv` with a `cause` column.
    pub interp: bool,
    /// `--native-check <file>`: run each test's verilate step with the native generator in check
    /// mode (no build) and append `<test>\t<verdict>` to the file; no pass/fail judgement.
    /// `tools/native_gaps.py` ranks the result.
    pub native_check: Option<PathBuf>,
}

fn default_tag() -> String {
    if let Ok(t) = std::env::var("CARC_REGRESS_TAG") {
        return t;
    }
    std::env::var("CARGO_TARGET_DIR")
        .ok()
        .and_then(|d| {
            Path::new(&d)
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
        })
        .unwrap_or_else(|| "main".into())
}

pub fn parse_args(args: &[String]) -> Result<Opts, String> {
    let mut o = Opts {
        filter: None,
        jobs: 24,
        simulator: Simulator::Carcilator,
        check: false,
        tier: Tier::T,
        sample: None,
        out: None,
        tag: default_tag(),
        carcilator_bin: None,
        reference_port: false,
        frontend_only: false,
        interp: false,
        native_check: None,
    };
    let mut it = args.iter();
    while let Some(a) = it.next() {
        let mut val = |name: &str| -> Result<String, String> {
            it.next()
                .cloned()
                .ok_or_else(|| format!("{name} needs a value"))
        };
        match a.as_str() {
            "--filter" => o.filter = Some(val("--filter")?),
            "-j" => {
                o.jobs = val("-j")?
                    .parse()
                    .map_err(|_| "-j needs a number".to_string())?;
                if o.jobs == 0 || o.jobs > 24 {
                    return Err("-j must be 1..=24".into());
                }
            }
            "--simulator" => {
                o.simulator = match val("--simulator")?.as_str() {
                    "carcilator" => Simulator::Carcilator,
                    "verilator" => Simulator::Verilator,
                    "carcilator-interp" => {
                        o.interp = true;
                        Simulator::Carcilator
                    }
                    s => return Err(format!("unknown simulator {s}")),
                }
            }
            "--check" => o.check = true,
            "--native-check" => o.native_check = Some(PathBuf::from(val("--native-check")?)),
            "--reference-port" => o.reference_port = true,
            "--frontend-only" => o.frontend_only = true,
            "--tier" => {
                let v = val("--tier")?;
                o.tier = Tier::parse(&v).ok_or_else(|| format!("unknown tier {v}"))?;
            }
            "--sample" => {
                o.sample = Some(
                    val("--sample")?
                        .parse()
                        .map_err(|_| "--sample needs a number".to_string())?,
                )
            }
            "--out" => o.out = Some(PathBuf::from(val("--out")?)),
            "--tag" => o.tag = val("--tag")?,
            "--carcilator-bin" => o.carcilator_bin = Some(PathBuf::from(val("--carcilator-bin")?)),
            other => return Err(format!("unknown regress option {other}")),
        }
    }
    Ok(o)
}

// ---------------------------------------------------------------------------
// Test catalogue (docs/recon/tests.tsv)

#[derive(Clone, Debug)]
pub struct TestInfo {
    pub name: String,
    pub class: String,
    pub runs_vlt: bool,
}

pub fn parse_catalogue(text: &str) -> Vec<TestInfo> {
    let mut lines = text.lines();
    let Some(header) = lines.next() else {
        return vec![];
    };
    let cols: Vec<&str> = header.split('\t').collect();
    let idx = |n: &str| cols.iter().position(|c| *c == n);
    let (Some(ti), Some(ci), Some(ri)) = (idx("test"), idx("class"), idx("runs_vlt")) else {
        return vec![];
    };
    let mut out = vec![];
    for l in lines {
        let f: Vec<&str> = l.split('\t').collect();
        if f.len() <= ti.max(ci).max(ri) || f[ti].is_empty() {
            continue;
        }
        out.push(TestInfo {
            name: f[ti].to_string(),
            class: f[ci].to_string(),
            runs_vlt: f[ri] == "1",
        });
    }
    out
}

/// Deterministic stratified sample: per class, evenly strided picks, with a
/// quota proportional to the class size (at least one per non-empty class).
pub fn stratified_sample(tests: &[TestInfo], n: usize) -> Vec<TestInfo> {
    if n >= tests.len() {
        return tests.to_vec();
    }
    let mut by_class: BTreeMap<&str, Vec<&TestInfo>> = BTreeMap::new();
    for t in tests {
        by_class.entry(&t.class).or_default().push(t);
    }
    let total = tests.len();
    let mut out = vec![];
    for list in by_class.values() {
        let quota = ((list.len() * n).div_ceil(total)).clamp(1, list.len());
        for k in 0..quota {
            out.push(list[k * list.len() / quota].clone());
        }
    }
    out.sort_by(|a, b| a.name.cmp(&b.name));
    out
}

// ---------------------------------------------------------------------------
// Tier T normaliser

#[derive(Debug, PartialEq, Eq, Clone)]
pub struct DiagTuple {
    pub severity: String,
    pub code: String,
    pub file: String,
    pub line: u32,
}

/// Reduce a Verilator-format log to `(severity, code, file, line)` per
/// diagnostic line. Source echoes, carets, notes, URLs and the
/// `Exiting due to` trailer are dropped.
pub fn diag_tuples(text: &str) -> Vec<DiagTuple> {
    let mut out = vec![];
    for l in text.lines() {
        let Some(rest) = l.strip_prefix('%') else {
            continue;
        };
        let sev_end = rest.find(['-', ':']).unwrap_or(rest.len());
        let severity = &rest[..sev_end];
        if severity.is_empty() || !severity.chars().all(|c| c.is_ascii_alphabetic()) {
            continue;
        }
        let mut tail = &rest[sev_end..];
        let mut code = "-";
        if let Some(t) = tail.strip_prefix('-') {
            let Some(e) = t.find(':') else { continue };
            code = &t[..e];
            tail = &t[e..];
        }
        let Some(msg) = tail.strip_prefix(": ") else {
            continue;
        };
        if msg.starts_with("Exiting due to") {
            continue;
        }
        let (file, line) = locate(msg);
        out.push(DiagTuple {
            severity: severity.to_string(),
            code: code.to_string(),
            file,
            line,
        });
    }
    out
}

/// `file:line[:col]:` at the start of a message, else ("", 0).
fn locate(msg: &str) -> (String, u32) {
    let tok = msg.split_whitespace().next().unwrap_or("");
    let parts: Vec<&str> = tok.trim_end_matches(':').split(':').collect();
    let num = |s: &str| !s.is_empty() && s.chars().all(|c| c.is_ascii_digit());
    let n = parts.len();
    if n >= 3 && num(parts[n - 1]) && num(parts[n - 2]) {
        return (parts[..n - 2].join(":"), parts[n - 2].parse().unwrap_or(0));
    }
    if n >= 2 && num(parts[n - 1]) {
        return (parts[..n - 1].join(":"), parts[n - 1].parse().unwrap_or(0));
    }
    (String::new(), 0)
}

/// Highest tier at which `got` agrees with `golden`.
pub fn achieved_tier(got: &str, golden: &str) -> Tier {
    if got == golden {
        Tier::E
    } else if diag_tuples(got) == diag_tuples(golden) {
        Tier::T
    } else {
        Tier::S
    }
}

// ---------------------------------------------------------------------------
// Status rows

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    pub test: String,
    pub class: String,
    pub status: String,
    pub tier: String,
}

pub const TSV_HEADER: &str = "test\tclass\tstatus\ttier";

pub fn parse_tsv(text: &str) -> BTreeMap<String, Row> {
    let mut m = BTreeMap::new();
    for l in text.lines().skip(1) {
        let f: Vec<&str> = l.split('\t').collect();
        if f.len() == 4 {
            m.insert(
                f[0].to_string(),
                Row {
                    test: f[0].into(),
                    class: f[1].into(),
                    status: f[2].into(),
                    tier: f[3].into(),
                },
            );
        }
    }
    m
}

pub fn render_tsv(rows: &BTreeMap<String, Row>) -> String {
    let mut s = format!("{TSV_HEADER}\n");
    for r in rows.values() {
        s.push_str(&format!(
            "{}\t{}\t{}\t{}\n",
            r.test, r.class, r.status, r.tier
        ));
    }
    s
}

/// Tests that passed in `old` and are not passing in `new`.
pub fn regressions(old: &BTreeMap<String, Row>, new: &BTreeMap<String, Row>) -> Vec<String> {
    old.values()
        .filter(|o| o.status == "pass")
        .filter_map(|o| match new.get(&o.test) {
            Some(n) if n.status != "pass" => Some(format!("{}: pass -> {}", o.test, n.status)),
            _ => None,
        })
        .collect()
}

/// Per-class pass/fail/unsupported/skip counts, rendered as text.
pub fn summarize(rows: &BTreeMap<String, Row>) -> String {
    let mut by: BTreeMap<&str, BTreeMap<&str, usize>> = BTreeMap::new();
    for r in rows.values() {
        *by.entry(&r.class)
            .or_default()
            .entry(&r.status)
            .or_default() += 1;
    }
    let mut s = String::new();
    let mut tot: BTreeMap<&str, usize> = BTreeMap::new();
    for (c, m) in &by {
        let n: usize = m.values().sum();
        s.push_str(&format!("{c:20} n={n:5}"));
        for st in ["pass", "fail", "unsupported", "skip"] {
            let v = m.get(st).copied().unwrap_or(0);
            *tot.entry(st).or_default() += v;
            s.push_str(&format!("  {st}={v}"));
        }
        s.push('\n');
    }
    s.push_str(&format!("{:20} n={:5}", "TOTAL", rows.len()));
    for st in ["pass", "fail", "unsupported", "skip"] {
        s.push_str(&format!("  {st}={}", tot.get(st).copied().unwrap_or(0)));
    }
    s.push('\n');
    s
}

// ---------------------------------------------------------------------------
// Driver patching

fn replace_once(src: &str, from: &str, to: &str) -> Result<String, String> {
    let n = src.matches(from).count();
    if n != 1 {
        return Err(format!("driver patch anchor found {n} times: {from}"));
    }
    Ok(src.replacen(from, to, 1))
}

const HOOK_METHOD: &str = r#"
    def _carc_diag_hook(self, l1s, l2s, fn1, fn2, moretry):
        # Carcilator tier hook (xtask regress). Returns True when the compare is
        # settled without an error. Records every diag_text compare in
        # obj_dir/carc_cmp.tsv: "E" = exact, "M<TAB>got<TAB>golden" = mismatch.
        global _CARC_DIAG
        if _CARC_DIAG is None:
            _CARC_DIAG = set()
            lst = os.environ.get('CARC_DIAG_TESTS')
            if lst and os.path.exists(lst):
                with open(lst, encoding="utf8") as fh:
                    _CARC_DIAG = set(fh.read().split())
        if self.name not in _CARC_DIAG:
            return False
        rec = self.obj_dir + '/carc_cmp.tsv'
        if l1s == l2s:
            with open(rec, 'a', encoding="utf8") as fh:
                fh.write("E\n")
            return False
        if os.environ.get('CARC_TIER', 'E') == 'E':
            if not moretry:
                with open(rec, 'a', encoding="utf8") as fh:
                    fh.write("M\t-\t-\n")
            return False
        got = os.path.abspath(self.obj_dir + '/carc_got_%d.log' % (os.getpid() % 1000003))
        with open(got, 'w', encoding="latin-1") as fh:
            fh.write(''.join(l1s))
        with open(rec, 'a', encoding="utf8") as fh:
            fh.write("M\t" + got + "\t" + os.path.abspath(fn2) + "\n")
        return True

"#;

const SHIM_DISTRO: &str = "def name(pretty=False):\n    return 'carc-regress'\n";

/// Apply the driver patches to `driver.py` source text.
pub fn patch_driver(src: &str) -> Result<String, String> {
    let mut s = src.to_string();
    // 1. compile_vlt_cmd: run the executable directly instead of `perl <script>`.
    s = replace_once(
        &s,
        r#""perl", os.environ["VERILATOR_ROOT"] + "/bin/verilator","#,
        r#"os.environ["VERILATOR_ROOT"] + "/bin/verilator","#,
    )?;
    // 2. Capabilities._verilator_get_supported.
    s = replace_once(
        &s,
        r#"cmd = "perl " + os.environ['VERILATOR_ROOT'] + "/bin/verilator -get-supported ""#,
        r#"cmd = os.environ['VERILATOR_ROOT'] + "/bin/verilator -get-supported ""#,
    )?;
    // 3. _error_cmd_simplify.
    s = replace_once(
        &s,
        r#"if cmd[0] == "perl" and re.search(r'/bin/verilator', cmd[1]):"#,
        r#"if re.search(r'/bin/verilator$', cmd[0]):"#,
    )?;
    // 4. Log-compare retries (a mismatch otherwise costs 10+ seconds).
    s = replace_once(
        &s,
        "Args.log_retries = 10 if (len(Arg_Tests) > 3) else 2",
        "Args.log_retries = int(os.environ.get('CARC_LOG_RETRIES', '10' if (len(Arg_Tests) > 3) else '2'))",
    )?;
    // 5. Tier hook inside the log compare.
    s = replace_once(
        &s,
        "        for lineno_m1 in range(0, max(len(l1s), len(l2s))):\n            l1 = l1s[lineno_m1] if lineno_m1 < len(l1s) else \"*EOF*\\n\"",
        "        if is_logfile and self._carc_diag_hook(l1s, l2s, fn1, fn2, moretry):\n            return False\n        for lineno_m1 in range(0, max(len(l1s), len(l2s))):\n            l1 = l1s[lineno_m1] if lineno_m1 < len(l1s) else \"*EOF*\\n\"",
    )?;
    s = replace_once(
        &s,
        "    def files_identical_sorted(self,",
        &format!("{HOOK_METHOD}    def files_identical_sorted(self,"),
    )?;
    s = replace_once(
        &s,
        "\nclass Runner:",
        "\n_CARC_DIAG = None\n\n\nclass Runner:",
    )?;
    // 6. Per-test CPU limit (`CARC_TEST_CPU_LIMIT` seconds, per process, inherited by the test's compile and
    // simulation): one hanging simulation otherwise holds the whole run (t_func_return_init ran 7 h).
    s = replace_once(
        &s,
        "        # Runs in context of child\n",
        "        # Runs in context of child\n        if os.environ.get('CARC_TEST_CPU_LIMIT') and resource:\n            _lim = int(os.environ['CARC_TEST_CPU_LIMIT'])\n            resource.setrlimit(resource.RLIMIT_CPU, (_lim, resource.getrlimit(resource.RLIMIT_CPU)[1]))\n",
    )?;
    // 7. Capabilities.have_solver: the probe runs `z3 --help || cvc5 --help`. Carcilator solves
    // constraints itself (carcilator-rt `solve`), so in carcilator mode the harness sets
    // CARC_HAVE_SOLVER=1 and the capability is reported present.
    s = replace_once(
        &s,
        "Capabilities._cached_have_solver = bool('usage' in out.casefold())",
        "Capabilities._cached_have_solver = bool('usage' in out.casefold()) or bool(os.environ.get('CARC_HAVE_SOLVER'))",
    )?;
    Ok(s)
}

// ---------------------------------------------------------------------------
// Python glue (selection by regex, status collection)

const GLUE_PY: &str = r#"
import os, pickle, re, sys

def select(rx):
    r = re.compile(rx)
    for n in sys.stdin.read().split():
        if r.search(n):
            print(n)

def collect(objdir):
    for n in sorted(os.listdir(objdir)):
        st = os.path.join(objdir, n, 'V' + n + '.status')
        if not os.path.isfile(st):
            print(n + "\tnostatus\t")
            continue
        try:
            with open(st, 'rb') as fh:
                d = pickle.load(fh)
        except Exception as e:
            print(n + "\tnostatus\tunreadable status: " + str(e).replace("\t", " ").replace("\n", " "))
            continue
        errors = d.get('errors')
        msg = (errors or d.get('_skips') or '')
        msg = str(msg).strip().split("\n")[0].replace("\t", " ")
        if d.get('_ok'):
            state = 'ok'
        elif d.get('_scenario_off') and not errors:
            state = 'off'
        elif d.get('_skips') and not errors:
            state = 'skip'
        else:
            state = 'fail'
        print(n + "\t" + state + "\t" + msg)

if sys.argv[1] == 'select':
    select(sys.argv[2])
elif sys.argv[1] == 'collect':
    collect(sys.argv[2])
"#;

// ---------------------------------------------------------------------------
// Orchestration

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("xtask has a parent directory")
        .to_path_buf()
}

fn run_capture(cmd: &mut Command, stdin: Option<&str>) -> Result<String, String> {
    use std::io::Write;
    cmd.stdout(Stdio::piped()).stderr(Stdio::inherit());
    if stdin.is_some() {
        cmd.stdin(Stdio::piped());
    }
    let mut child = cmd.spawn().map_err(|e| format!("spawn: {e}"))?;
    if let Some(data) = stdin {
        let mut si = child.stdin.take().expect("piped stdin");
        let data = data.to_string();
        let h = std::thread::spawn(move || si.write_all(data.as_bytes()));
        let out = child.wait_with_output().map_err(|e| e.to_string())?;
        let _ = h.join();
        if !out.status.success() {
            return Err(format!("command failed: {}", out.status));
        }
        return Ok(String::from_utf8_lossy(&out.stdout).into_owned());
    }
    let out = child.wait_with_output().map_err(|e| e.to_string())?;
    if !out.status.success() {
        return Err(format!("command failed: {}", out.status));
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

fn carcilator_bin() -> Result<PathBuf, String> {
    if let Ok(p) = std::env::var("CARCILATOR_BIN") {
        return Ok(PathBuf::from(p));
    }
    let target =
        std::env::var("CARGO_TARGET_DIR").map_err(|_| "set CARGO_TARGET_DIR or CARCILATOR_BIN")?;
    let st = Command::new(env!("CARGO"))
        .args(["build", "-p", "carcilator"])
        .status()
        .map_err(|e| format!("cargo build: {e}"))?;
    if !st.success() {
        return Err("cargo build -p carcilator failed".into());
    }
    Ok(Path::new(&target).join("debug/carcilator"))
}

/// Create `<work>/root` (fake VERILATOR_ROOT) for the carcilator mode.
fn make_shim_root(
    work: &Path,
    bin: &Path,
    reference_port: bool,
    frontend_only: bool,
    interp: bool,
) -> Result<PathBuf, String> {
    let ref_root = Path::new(refv::REF_ROOT).join("install/share/verilator");
    let root = work.join("root");
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(root.join("bin")).map_err(|e| e.to_string())?;
    let shim = root.join("bin/verilator");
    let text = if frontend_only {
        frontend_shim(
            bin,
            &Path::new(refv::REF_ROOT).join("install/share/verilator/bin/verilator"),
            &work.join("fe_rec"),
        )
    } else {
        format!(
            "#!/bin/sh\nexec '{}'{}{} \"$@\"\n",
            bin.display(),
            // The goldens are Verilator's: select its behaviour. `CARC_REGRESS_LRM=1` runs the
            // suite with the LRM defaults instead (to count what the defaults change).
            if std::env::var_os("CARC_REGRESS_LRM").is_some_and(|v| v == "1") {
                ""
            } else {
                " --verilator-compat"
            },
            if reference_port {
                " --reference-port"
            } else if interp {
                " --interp"
            } else {
                ""
            }
        )
    };
    fs::write(&shim, text).map_err(|e| e.to_string())?;
    use std::os::unix::fs::{PermissionsExt, symlink};
    fs::set_permissions(&shim, fs::Permissions::from_mode(0o755)).map_err(|e| e.to_string())?;
    for e in fs::read_dir(ref_root.join("bin")).map_err(|e| e.to_string())? {
        let e = e.map_err(|e| e.to_string())?;
        if e.file_name() != "verilator" {
            symlink(e.path(), root.join("bin").join(e.file_name())).map_err(|e| e.to_string())?;
        }
    }
    for d in ["include", "examples"] {
        if ref_root.join(d).exists() {
            symlink(ref_root.join(d), root.join(d)).map_err(|e| e.to_string())?;
        }
    }
    // `find_package(verilator HINTS <root>)` (the driver's CMake flow) finds Carcilator's own
    // package, whose `verilate()` runs the shim; the version file is the reference's.
    fs::copy(
        repo_root().join("tools/cmake/verilator-config.cmake"),
        root.join("verilator-config.cmake"),
    )
    .map_err(|e| format!("tools/cmake/verilator-config.cmake: {e}"))?;
    let ver = ref_root.join("verilator-config-version.cmake");
    if ver.exists() {
        symlink(ver, root.join("verilator-config-version.cmake")).map_err(|e| e.to_string())?;
    }
    Ok(root)
}

/// Shim for `--frontend-only`: runs the reference Verilator and Carcilator on the same
/// command line with `--lint-only` and records both exit statuses (plus Carcilator's first
/// error line) under `rec`, keyed by the test's `-Mdir` basename. The shim exits like the
/// reference; the driver's own verdict is ignored in this mode.
pub fn frontend_shim(carc: &Path, reference: &Path, rec: &Path) -> String {
    format!(
        r#"#!/bin/bash
REF='{reference}'
CARC='{carc}'
REC='{rec}'
for a in "$@"; do
  case "$a" in -get-supported|--get-supported|--version|-V|--getenv|-getenv) exec "$REF" "$@";; esac
done
args=("$@")
lo=0; key=""; prev=""
for a in "$@"; do
  [ "$a" = "--lint-only" ] && lo=1
  if [ "$prev" = "-Mdir" ]; then key="${{a#*obj_vlt/}}"; key="${{key%%/*}}"; fi
  prev="$a"
done
[ $lo = 0 ] && args+=("--lint-only")
[ -z "$key" ] && key=$(basename "$PWD")
mkdir -p "$REC"
t=$(mktemp -d)
env -u VERILATOR_ROOT timeout 120 "$REF" "${{args[@]}}" >"$t/ref" 2>&1; rr=$?
timeout 120 "$CARC" "${{args[@]}}" >"$t/carc" 2>&1; cr=$?
first=$(grep -m1 -E '^%(Error|Warning|Fatal)' "$t/carc" | tr '\t' ' ')
rfirst=$(grep -m1 -E '^%(Error|Warning|Fatal)' "$t/ref" | tr '\t' ' ')
printf '%s\t%s\t%s\t%s\n' "$rr" "$cr" "$first" "$rfirst" >> "$REC/$key.tsv"
cat "$t/ref"
rm -rf "$t"
exit $rr
"#,
        reference = reference.display(),
        carc = carc.display(),
        rec = rec.display()
    )
}

fn copy_test_regress(work: &Path) -> Result<PathBuf, String> {
    let dst = work.join("test_regress");
    let _ = fs::remove_dir_all(&dst);
    fs::create_dir_all(work).map_err(|e| e.to_string())?;
    let st = Command::new("cp")
        .arg("-a")
        .arg(Path::new(refv::ORIGINAL).join("test_regress"))
        .arg(&dst)
        .status()
        .map_err(|e| e.to_string())?;
    if !st.success() {
        return Err("cp -a test_regress failed".into());
    }
    // Tests reach into the repo layout above test_regress (`../nodist/...`,
    // `../docs`, `../.git`); mirror it with symlinks to the read-only original.
    for e in fs::read_dir(refv::ORIGINAL).map_err(|e| e.to_string())? {
        let e = e.map_err(|e| e.to_string())?;
        let n = e.file_name();
        if n == "test_regress" || n == "bin" {
            continue;
        }
        let link = work.join(&n);
        let _ = fs::remove_file(&link);
        std::os::unix::fs::symlink(e.path(), &link).map_err(|e| e.to_string())?;
    }
    let drv = dst.join("driver.py");
    let src = fs::read_to_string(&drv).map_err(|e| e.to_string())?;
    fs::write(&drv, patch_driver(&src)?).map_err(|e| e.to_string())?;
    fs::write(dst.join("distro.py"), SHIM_DISTRO).map_err(|e| e.to_string())?;
    Ok(dst)
}

/// Run a regression pass; returns the exit code.
pub fn run(opts: &Opts) -> Result<ExitCode, String> {
    let repo = repo_root();
    let catalogue = fs::read_to_string(repo.join("docs/recon/tests.tsv"))
        .map_err(|e| format!("docs/recon/tests.tsv: {e}"))?;
    let all: Vec<TestInfo> = parse_catalogue(&catalogue)
        .into_iter()
        .filter(|t| t.runs_vlt)
        .collect();
    let sim_name = match opts.simulator {
        Simulator::Carcilator => "carcilator",
        Simulator::Verilator => "verilator",
    };
    let work = regress_root().join(&opts.tag).join(if opts.frontend_only {
        "carcilator-fe"
    } else if opts.interp {
        "carcilator-interp"
    } else {
        sim_name
    });
    if opts.frontend_only {
        if opts.simulator != Simulator::Carcilator {
            return Err("--frontend-only needs --simulator carcilator".into());
        }
        let _ = fs::remove_dir_all(work.join("fe_rec"));
    }
    fs::create_dir_all(&work).map_err(|e| format!("{}: {e}", work.display()))?;
    let glue = work.join("glue.py");
    fs::write(&glue, GLUE_PY).map_err(|e| e.to_string())?;

    let mut tests = all;
    if let Some(rx) = &opts.filter {
        let names: Vec<String> = tests.iter().map(|t| t.name.clone()).collect();
        let kept = run_capture(
            Command::new("python3")
                .arg("-I")
                .arg(&glue)
                .arg("select")
                .arg(rx),
            Some(&names.join("\n")),
        )?;
        let keep: BTreeSet<&str> = kept.split_whitespace().collect();
        tests.retain(|t| keep.contains(t.name.as_str()));
    }
    if let Some(n) = opts.sample {
        tests = stratified_sample(&tests, n);
    }
    if tests.is_empty() {
        return Err("no tests selected".into());
    }

    let verilator_root = match opts.simulator {
        Simulator::Verilator => {
            let r = Path::new(refv::REF_ROOT).join("install/share/verilator");
            if !r.join("bin/verilator").exists() {
                return Err("reference Verilator missing; run `cargo xtask ref-verilator`".into());
            }
            r
        }
        Simulator::Carcilator => {
            let bin = match &opts.carcilator_bin {
                Some(p) => p.clone(),
                None => carcilator_bin()?,
            };
            make_shim_root(
                &work,
                &bin,
                opts.reference_port,
                opts.frontend_only,
                opts.interp,
            )?
        }
    };
    let tr = copy_test_regress(&work)?;
    let diag_list = work.join("diag_tests.txt");
    let diag: Vec<&str> = tests
        .iter()
        .filter(|t| t.class == "diag_text")
        .map(|t| t.name.as_str())
        .collect();
    fs::write(&diag_list, diag.join("\n")).map_err(|e| e.to_string())?;

    let required = if opts.simulator == Simulator::Verilator {
        Tier::E
    } else {
        opts.tier
    };
    let tmp = work.join("tmp");
    let _ = fs::remove_dir_all(&tmp);
    fs::create_dir_all(&tmp).map_err(|e| e.to_string())?;

    let mut cmd = Command::new("nice");
    cmd.args(["-n", "10", "python3", "driver.py", "--vlt", "-j"])
        .arg(opts.jobs.to_string())
        .current_dir(&tr)
        .env("LC_ALL", "C")
        .env("VERILATOR_ROOT", &verilator_root)
        .env("CARC_TIER", required.letter())
        .env_remove("CARC_HAVE_SOLVER")
        .env("CARC_DIAG_TESTS", &diag_list)
        .env("CARC_LOG_RETRIES", "1")
        .env("CARC_INTERP_TIMEOUT", "60")
        .env(
            "CARC_TEST_CPU_LIMIT",
            std::env::var("CARC_TEST_CPU_LIMIT").unwrap_or_else(|_| "1800".into()),
        )
        .env("CCACHE_DIR", regress_root().join("ccache"))
        .env("TMPDIR", &tmp)
        .env("PYTHONDONTWRITEBYTECODE", "1");
    if opts.simulator == Simulator::Carcilator {
        // Carcilator has its own constraint solver: no z3/cvc5 needed (see `patch_driver`).
        cmd.env("CARC_HAVE_SOLVER", "1");
    }
    if let Some(f) = &opts.native_check {
        let _ = fs::remove_file(f);
        cmd.env("CARCILATOR_NATIVE_CHECK", f)
            .env("CARCILATOR_CODEGEN", "native");
    }
    for t in &tests {
        cmd.arg(format!("t/{}.py", t.name));
    }
    let log = work.join("driver.log");
    let logf = fs::File::create(&log).map_err(|e| e.to_string())?;
    cmd.stdout(logf.try_clone().map_err(|e| e.to_string())?)
        .stderr(logf)
        .stdin(Stdio::null());
    eprintln!(
        "regress[{sim_name}]: {} tests, -j {}, log {}",
        tests.len(),
        opts.jobs,
        log.display()
    );
    let started = std::time::Instant::now();
    let st = cmd.status().map_err(|e| format!("driver.py: {e}"))?;
    eprintln!(
        "regress[{sim_name}]: driver exit {st} after {}s",
        started.elapsed().as_secs()
    );

    if opts.native_check.is_some() {
        return Ok(ExitCode::SUCCESS);
    }
    if opts.frontend_only {
        return frontend_report(opts, &repo, &work, &tests);
    }

    // Collect.
    let objdir = tr.join("obj_vlt");
    let collected = run_capture(
        Command::new("python3")
            .arg("-I")
            .arg(&glue)
            .arg("collect")
            .arg(&objdir),
        None,
    )?;
    let mut state: BTreeMap<String, (String, String)> = BTreeMap::new();
    for l in collected.lines() {
        let f: Vec<&str> = l.splitn(3, '\t').collect();
        if f.len() == 3 {
            state.insert(f[0].into(), (f[1].into(), f[2].into()));
        }
    }

    let mut rows: BTreeMap<String, Row> = BTreeMap::new();
    let mut causes: BTreeMap<String, String> = BTreeMap::new();
    for t in &tests {
        let od = objdir.join(&t.name);
        let (s, _msg) = state
            .get(&t.name)
            .cloned()
            .unwrap_or(("nostatus".into(), String::new()));
        let (status, tier) = judge(&t.class, &s, &od, required);
        if opts.interp && !matches!(status, "pass" | "skip") {
            causes.insert(t.name.clone(), failure_cause(&od, &_msg));
        }
        if matches!(status, "pass" | "skip") {
            let _ = fs::remove_dir_all(&od);
        }
        rows.insert(
            t.name.clone(),
            Row {
                test: t.name.clone(),
                class: t.class.clone(),
                status: status.into(),
                tier: tier.into(),
            },
        );
    }

    // The copied tree is ~13k inodes per tag and every run leaves one behind: keep only the
    // failing tests' object dirs (`CARC_REGRESS_KEEP_TREE=1` keeps the whole copy).
    if std::env::var_os("CARC_REGRESS_KEEP_TREE").is_none()
        && let Ok(rd) = fs::read_dir(&tr)
    {
        for e in rd.flatten() {
            if e.file_name() != "obj_vlt" {
                let p = e.path();
                let _ = if p.is_dir() && !p.is_symlink() {
                    fs::remove_dir_all(&p)
                } else {
                    fs::remove_file(&p)
                };
            }
        }
    }

    if opts.interp {
        return interp_report(opts, &repo, &rows, &causes);
    }
    let out = opts.out.clone().unwrap_or_else(|| {
        repo.join(match opts.simulator {
            Simulator::Carcilator if opts.reference_port && !opts.check => {
                "docs/regress-status-reference-port.tsv"
            }
            Simulator::Carcilator => "docs/regress-status.tsv",
            Simulator::Verilator => "docs/regress-status-verilator.tsv",
        })
    });
    let old = fs::read_to_string(&out)
        .map(|t| parse_tsv(&t))
        .unwrap_or_default();
    print!("{}", summarize(&rows));
    if opts.check {
        let bad = regressions(&old, &rows);
        for b in &bad {
            eprintln!("REGRESSION {b}");
        }
        if bad.is_empty() {
            println!("regress --check: OK ({} rows compared)", rows.len());
            return Ok(ExitCode::SUCCESS);
        }
        return Ok(ExitCode::FAILURE);
    }
    let mut merged = old;
    merged.extend(rows);
    fs::write(&out, render_tsv(&merged)).map_err(|e| format!("{}: {e}", out.display()))?;
    println!("wrote {}", out.display());
    Ok(ExitCode::SUCCESS)
}

/// One recorded `--lint-only` pair for a test.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FeRec {
    pub ref_rc: i32,
    pub carc_rc: i32,
    pub carc_first: String,
    pub ref_first: String,
}

pub fn parse_fe_rec(text: &str) -> Vec<FeRec> {
    text.lines()
        .filter_map(|l| {
            let f: Vec<&str> = l.splitn(4, '\t').collect();
            if f.len() < 2 {
                return None;
            }
            Some(FeRec {
                ref_rc: f[0].parse().ok()?,
                carc_rc: f[1].parse().ok()?,
                carc_first: f.get(2).unwrap_or(&"").to_string(),
                ref_first: f.get(3).unwrap_or(&"").to_string(),
            })
        })
        .collect()
}

/// Front-end verdict: `pass` when every recorded invocation agrees on accept/reject,
/// `unsupported` when Carcilator hit its CARC-UNSUPPORTED marker, `norun` when the
/// test never invoked verilator, else `fail:false-reject` / `fail:false-accept`.
pub fn fe_verdict(recs: &[FeRec]) -> String {
    if recs.is_empty() {
        return "norun".into();
    }
    let mut v = "pass".to_string();
    for r in recs {
        let (ra, ca) = (r.ref_rc == 0, r.carc_rc == 0);
        if r.carc_first.contains("CARC-UNSUPPORTED") {
            return "unsupported".into();
        }
        if ra && !ca {
            return "false-reject".into();
        }
        if !ra && ca {
            v = "false-accept".into();
        }
    }
    v
}

/// Reduce an error line to a cause key: severity-code plus the message with the
/// `file:line:col:` prefix and quoted identifiers/numbers removed.
pub fn cause_key(first: &str) -> String {
    let (head, rest) = match first.split_once(": ") {
        Some(x) => x,
        None => return first.to_string(),
    };
    let mut msg = rest;
    // Drop `file:line:col: ` prefix.
    if let Some((loc, m)) = msg.split_once(": ")
        && loc.contains(':')
        && !loc.contains(' ')
    {
        msg = m;
    }
    let mut out = String::new();
    let mut in_q = false;
    for c in msg.chars() {
        match c {
            '\'' | '"' => {
                in_q = !in_q;
                if !in_q {
                    out.push('?');
                }
            }
            c if in_q => {
                let _ = c;
            }
            c if c.is_ascii_digit() => {
                if !out.ends_with('#') {
                    out.push('#');
                }
            }
            c => out.push(c),
        }
    }
    format!("{head}: {}", out.chars().take(90).collect::<String>())
}

fn frontend_report(
    opts: &Opts,
    repo: &Path,
    work: &Path,
    tests: &[TestInfo],
) -> Result<ExitCode, String> {
    let mut rows: BTreeMap<String, Row> = BTreeMap::new();
    let mut detail = String::from("test\tclass\tverdict\tref_rc\tcarc_rc\tcarc_first\tref_first\n");
    let mut causes: BTreeMap<String, usize> = BTreeMap::new();
    for t in tests {
        let recs = fs::read_to_string(work.join("fe_rec").join(format!("{}.tsv", t.name)))
            .map(|x| parse_fe_rec(&x))
            .unwrap_or_default();
        let verdict = fe_verdict(&recs);
        if let Some(r) = recs.iter().find(|r| (r.ref_rc == 0) != (r.carc_rc == 0)) {
            detail.push_str(&format!(
                "{}\t{}\t{verdict}\t{}\t{}\t{}\t{}\n",
                t.name, t.class, r.ref_rc, r.carc_rc, r.carc_first, r.ref_first
            ));
            if verdict == "false-reject" {
                *causes.entry(cause_key(&r.carc_first)).or_default() += 1;
            }
        }
        let status = match verdict.as_str() {
            "pass" => "pass",
            "unsupported" => "unsupported",
            "norun" => "skip",
            _ => "fail",
        };
        rows.insert(
            t.name.clone(),
            Row {
                test: t.name.clone(),
                class: t.class.clone(),
                status: status.into(),
                tier: if verdict == "pass" {
                    "FE".into()
                } else {
                    verdict
                },
            },
        );
    }
    print!("{}", summarize(&rows));
    let mut by: BTreeMap<&str, usize> = BTreeMap::new();
    for r in rows.values().filter(|r| r.status == "fail") {
        *by.entry(&r.tier).or_default() += 1;
    }
    println!("failures by kind: {by:?}");
    let mut top: Vec<_> = causes.into_iter().collect();
    top.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    println!("top false-reject causes:");
    for (k, n) in top.iter().take(40) {
        println!("{n:6}  {k}");
    }
    let out = opts
        .out
        .clone()
        .unwrap_or_else(|| repo.join("docs/regress-status-frontend.tsv"));
    let old = fs::read_to_string(&out)
        .map(|t| parse_tsv(&t))
        .unwrap_or_default();
    if opts.check {
        let bad = regressions(&old, &rows);
        for b in &bad {
            eprintln!("REGRESSION {b}");
        }
        return Ok(if bad.is_empty() {
            ExitCode::SUCCESS
        } else {
            ExitCode::FAILURE
        });
    }
    let mut merged = old;
    merged.extend(rows);
    fs::write(&out, render_tsv(&merged)).map_err(|e| format!("{}: {e}", out.display()))?;
    let dpath = work.join("frontend_detail.tsv");
    fs::write(&dpath, detail).map_err(|e| e.to_string())?;
    println!("wrote {} and {}", out.display(), dpath.display());
    Ok(ExitCode::SUCCESS)
}

/// Why a test failed under `--interp`: the first diagnostic of the compile log, else of the run
/// log, else the driver's own message, reduced with [`cause_key`].
fn failure_cause(od: &Path, driver_msg: &str) -> String {
    for log in ["vlt_compile.log", "vlt_sim.log", "vlt_run.log", "vlt.log"] {
        let Ok(text) = fs::read_to_string(od.join(log)) else {
            continue;
        };
        if let Some(l) = text.lines().find(|l| {
            l.starts_with("%Error") || l.starts_with("%Fatal") || l.starts_with("%Warning-")
        }) {
            return cause_key(&l.replace('\t', " "));
        }
    }
    let m = driver_msg.trim();
    if m.is_empty() {
        "no diagnostic".into()
    } else {
        format!("driver: {}", m.chars().take(90).collect::<String>())
    }
}

/// Write `docs/regress-status-v2.tsv`: `#` summary lines (counts by class, top 15 causes) then
/// `test class status tier cause` rows.
fn interp_report(
    opts: &Opts,
    repo: &Path,
    rows: &BTreeMap<String, Row>,
    causes: &BTreeMap<String, String>,
) -> Result<ExitCode, String> {
    let summary = summarize(rows);
    print!("{summary}");
    let mut top: BTreeMap<&str, usize> = BTreeMap::new();
    for c in causes.values() {
        *top.entry(c).or_default() += 1;
    }
    let mut top: Vec<_> = top.into_iter().collect();
    top.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(b.0)));
    let mut text = String::from("# carcilator --interp regression (slang -> CIR -> interpreter)\n");
    for l in summary.lines() {
        text.push_str(&format!("# {l}\n"));
    }
    text.push_str("# top 15 failure causes (count, cause)\n");
    for (k, n) in top.iter().take(15) {
        text.push_str(&format!("# {n:6}  {k}\n"));
        println!("{n:6}  {k}");
    }
    text.push_str("test\tclass\tstatus\ttier\tcause\n");
    for r in rows.values() {
        text.push_str(&format!(
            "{}\t{}\t{}\t{}\t{}\n",
            r.test,
            r.class,
            r.status,
            r.tier,
            causes.get(&r.test).map_or("", String::as_str)
        ));
    }
    let out = opts
        .out
        .clone()
        .unwrap_or_else(|| repo.join("docs/regress-status-v2.tsv"));
    fs::write(&out, text).map_err(|e| format!("{}: {e}", out.display()))?;
    println!("wrote {}", out.display());
    Ok(ExitCode::SUCCESS)
}

/// Map driver state + recorded compares to (status, tier).
fn judge(class: &str, state: &str, od: &Path, required: Tier) -> (&'static str, &'static str) {
    match state {
        "skip" | "off" => return ("skip", "-"),
        "ok" => {}
        _ => {
            let unsupported = fs::read_to_string(od.join("vlt_compile.log"))
                .is_ok_and(|l| l.contains(UNSUPPORTED_MARKER) || l.contains(UNSUPPORTED_MARKER_V2));
            return (if unsupported { "unsupported" } else { "fail" }, "-");
        }
    }
    if class != "diag_text" {
        return ("pass", "E");
    }
    let mut achieved = Tier::E;
    if let Ok(rec) = fs::read_to_string(od.join("carc_cmp.tsv")) {
        for l in rec.lines() {
            let f: Vec<&str> = l.split('\t').collect();
            if f[0] == "M" {
                let t = if f.len() == 3 && f[1] != "-" {
                    match (fs::read_to_string(f[1]), fs::read_to_string(f[2])) {
                        (Ok(g), Ok(e)) => achieved_tier(&g, &e),
                        _ => Tier::S,
                    }
                } else {
                    Tier::S
                };
                achieved = achieved.min(t);
            }
        }
    }
    let letter = achieved.letter();
    if achieved >= required {
        ("pass", letter)
    } else {
        ("fail", letter)
    }
}

pub fn main(args: &[String]) -> ExitCode {
    let opts = match parse_args(args) {
        Ok(o) => o,
        Err(e) => {
            eprintln!("regress: {e}");
            return ExitCode::FAILURE;
        }
    };
    match run(&opts) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("regress: {e}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod fe_tests {
    use super::*;

    #[test]
    fn verdicts() {
        let recs = parse_fe_rec("0\t1\t%Error: x\t\n");
        assert_eq!(fe_verdict(&recs), "false-reject");
        assert_eq!(
            fe_verdict(&parse_fe_rec("1\t0\t\t%Error: y\n")),
            "false-accept"
        );
        assert_eq!(fe_verdict(&parse_fe_rec("1\t1\ta\tb\n0\t0\t\t\n")), "pass");
        assert_eq!(fe_verdict(&[]), "norun");
        assert_eq!(
            fe_verdict(&parse_fe_rec("0\t1\tCARC-UNSUPPORTED foo\t\n")),
            "unsupported"
        );
    }

    #[test]
    fn cause_key_strips_location_names_and_numbers() {
        assert_eq!(
            cause_key("%Error: t/a.v:12:3: identifier 'foo' used 3 times"),
            "%Error: identifier ? used # times"
        );
    }
}
