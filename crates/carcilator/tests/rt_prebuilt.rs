// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! The prebuilt runtime pool (`carcilator::rtpool`): two native builds that start at the same time
//! share one pool entry (one build of the runtime, no leftovers), each design's fresh target
//! directory gets the pool's runtime instead of compiling its own, and the executables run.
//! `CARC_NO_RT_PREBUILD=1` builds the old way (the runtime compiled in the design's target).
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::SystemTime;

const SV: &str = "module t;
  int n = 0;
  initial begin
    repeat (3) #1 n = n + 1;
    $display(\"n=%0d\", n);
    $finish;
  end
endmodule
";

fn scratch(tag: &str) -> PathBuf {
    let tmp = std::env::var_os("TMPDIR")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join(format!("carc-rtpre-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).unwrap();
    tmp
}

/// Build `SV` natively in `dir` (target directory `dir/target`, pool `pool`); returns the run output.
fn build_and_run(dir: &Path, pool: &Path, env: &[(&str, &str)]) -> String {
    std::fs::write(dir.join("t.sv"), SV).unwrap();
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_carcilator"));
    cmd.current_dir(dir)
        .args(["--binary", "--timing", "-Mdir", "obj", "t.sv"])
        .env("CARCILATOR_CODEGEN", "native-only")
        .env("CARCILATOR_TARGET_DIR", dir.join("target"))
        .env("CARC_RT_POOL", pool);
    for (k, v) in env {
        cmd.env(k, v);
    }
    let b = cmd.output().unwrap();
    assert!(
        b.status.success(),
        "{}{}",
        String::from_utf8_lossy(&b.stdout),
        String::from_utf8_lossy(&b.stderr)
    );
    let r = Command::new(dir.join("obj/Vt")).output().unwrap();
    String::from_utf8_lossy(&r.stdout)
        .lines()
        .filter(|l| !l.starts_with("- "))
        .map(|l| format!("{l}\n"))
        .collect()
}

/// Modification time of the runtime's rlib under `root` (any `deps` directory below it).
fn rt_rlib_mtime(root: &Path) -> Option<SystemTime> {
    fn walk(d: &Path, out: &mut Vec<PathBuf>) {
        let Ok(rd) = std::fs::read_dir(d) else { return };
        for e in rd.flatten() {
            let p = e.path();
            if p.is_dir() {
                walk(&p, out);
            } else if p
                .file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.starts_with("libcarcilator_rt-") && n.ends_with(".rlib"))
            {
                out.push(p);
            }
        }
    }
    let mut v = Vec::new();
    walk(root, &mut v);
    assert!(
        v.len() <= 1,
        "more than one runtime rlib under {root:?}: {v:?}"
    );
    v.first()?.metadata().ok()?.modified().ok()
}

fn entries(pool: &Path) -> Vec<String> {
    let mut v: Vec<String> = std::fs::read_dir(pool)
        .unwrap()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| !n.ends_with(".lock"))
        .collect();
    v.sort();
    v
}

#[test]
fn concurrent_builds_share_one_prebuilt_runtime() {
    let tmp = scratch("conc");
    let pool = tmp.join("pool");
    let (a, b) = (tmp.join("a"), tmp.join("b"));
    std::fs::create_dir_all(&a).unwrap();
    std::fs::create_dir_all(&b).unwrap();
    let (ra, rb) = std::thread::scope(|s| {
        let ha = s.spawn(|| build_and_run(&a, &pool, &[]));
        let hb = s.spawn(|| build_and_run(&b, &pool, &[]));
        (ha.join().unwrap(), hb.join().unwrap())
    });
    assert_eq!((ra.as_str(), rb.as_str()), ("n=3\n", "n=3\n"));
    // one entry, no half-built `.tmp-<pid>` directory
    let e = entries(&pool);
    assert_eq!(e.len(), 1, "{e:?}");
    assert!(!e[0].contains(".tmp-"), "{e:?}");
    // both designs link the pool's rlib: same bytes, same modification time (never recompiled)
    let want = rt_rlib_mtime(&pool.join(&e[0])).expect("runtime rlib in the pool");
    assert_eq!(rt_rlib_mtime(&a.join("target")), Some(want));
    assert_eq!(rt_rlib_mtime(&b.join("target")), Some(want));
    let _ = std::fs::remove_dir_all(&tmp);
}

/// A self-profiled build (the instrumented build, then the profile-use build) and the prefetch started before generation all
/// use ONE pool entry: the key comes from the repository's lock, not the workspace's copy that the first cargo run rewrites
/// (which gave the profile-use build a key of its own and a serial rebuild of the runtime). With the old keying
/// (`CARC_RT_POOL_WS_LOCK=1`) the same build leaves two entries.
#[test]
fn a_self_profiled_build_builds_the_runtime_once() {
    let one = |tag: &str, env: &[(&str, &str)]| {
        let tmp = scratch(tag);
        let pool = tmp.join("pool");
        std::fs::create_dir_all(tmp.join("a")).unwrap();
        let mut e = vec![("CARC_SELF_PROFILE_MIN_BYTES", "1")];
        e.extend_from_slice(env);
        let r = build_and_run(&tmp.join("a"), &pool, &e);
        let n = entries(&pool).len();
        let _ = std::fs::remove_dir_all(&tmp);
        (r, n)
    };
    let (r, n) = one("sp", &[]);
    assert_eq!(r, "n=3\n");
    assert_eq!(n, 1, "the runtime was built for more than one pool key");
    let (r, n) = one("spws", &[("CARC_RT_POOL_WS_LOCK", "1")]);
    assert_eq!(r, "n=3\n");
    assert_eq!(
        n, 2,
        "the old keying no longer differs: this test proves nothing"
    );
}

#[test]
fn the_switch_builds_the_runtime_in_the_design_target() {
    let tmp = scratch("off");
    let pool = tmp.join("pool");
    std::fs::create_dir_all(tmp.join("a")).unwrap();
    let r = build_and_run(&tmp.join("a"), &pool, &[("CARC_NO_RT_PREBUILD", "1")]);
    assert_eq!(r, "n=3\n");
    assert!(!pool.exists(), "{:?}", entries(&pool));
    assert!(rt_rlib_mtime(&tmp.join("a/target")).is_some());
    let _ = std::fs::remove_dir_all(&tmp);
}
