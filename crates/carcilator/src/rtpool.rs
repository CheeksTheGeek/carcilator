// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! A prebuilt runtime for generated designs (`docs/spikes/v8-rtpre.md`).
//!
//! Every generated workspace depends on `carcilator-rt` (and through it on `carcilator-trace`,
//! `libc`, `smallvec`, `flate2`, ...), a 3.5-4.5 s build that used to be repeated for every design
//! on a fresh cargo target directory, because its inputs depended on the design: `RUSTFLAGS`
//! (`-Zthreads=<n>` from the size of the biggest crate, the unroll threshold of a single-crate
//! design) were global and so reached the runtime too.
//!
//! Now the design-dependent flags are given as the `rustflags` of the `[profile.release]` of the
//! generated crates only (`-Z profile-rustflags`, through `--config`, so the generated manifests
//! do not change), and the runtime and every other dependency get a fixed set
//! ([`rt_rustflags`]). The runtime is then built once per key (rustc version, runtime sources,
//! `Cargo.lock`, flags) in a pool outside the design's target directory, and a fresh target
//! directory is seeded with a copy of the pool's `release/{deps,.fingerprint,build}`; cargo finds
//! every dependency fresh. Cargo still validates what it finds, so a stale pool entry costs time,
//! never correctness.
//!
//! Concurrency: the pool entry is built under an exclusive `flock` on `<pool>/<key>.lock` (a
//! `std::fs::File` lock; Rust opens files close-on-exec, so no child process inherits it) and
//! published by renaming a finished `<key>.tmp-<pid>` directory to `<pool>/<key>`; a published entry is
//! never modified, so a reader copies it without the lock.
//!
//! `CARC_NO_RT_PREBUILD=1` switches the whole thing off (the old global `RUSTFLAGS`).
//! `CARC_RT_POOL=<dir>` names the pool; else `<$CARCILATOR_TARGET_DIR>/rt-pool`, else
//! `$XDG_CACHE_HOME/carcilator/rt-pool` or `$HOME/.cache/carcilator/rt-pool`.
//! `CARC_RT_RUSTFLAGS="<flags>"` overrides the runtime's flags (an experiment knob).

use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::process::Command;

/// Flags of the runtime crate and its dependencies when nothing overrides them: none. One value for
/// every design. The unroll threshold (what the single-crate designs used to give the runtime too) changes
/// nothing at run time: the runtime's hot kernels are generic or `#[inline]` and are compiled
/// into the design's own crate with the design's flags; instructions:u of EL2 dhry, Vortex sgemm,
/// OpenTitan hello and BlackParrot 1x1 dhry are within 0.001 % with and without it
/// (`docs/spikes/v8-rtpre.md`).
const RT_RUSTFLAGS: &str = "";

/// What a design build needs to pass to cargo when the runtime comes from the pool.
pub(crate) struct Prebuilt {
    /// `rustflags` of the runtime and the other dependencies (`profile.release.package."*"`)
    pub rt_flags: Vec<String>,
}

pub(crate) fn enabled() -> bool {
    std::env::var_os("CARC_NO_RT_PREBUILD").is_none()
}

/// The runtime's own flags, split into cargo-config array entries.
pub(crate) fn rt_rustflags() -> Vec<String> {
    let s = std::env::var("CARC_RT_RUSTFLAGS").unwrap_or_else(|_| {
        // a giant design's self-profile models are more than 2 GB of code (the recorder at opt-level 0 more than 4 GB): their
        // generated crates take the large code model, and the runtime's calls into the allocator shim are then out of the small
        // model's reach too (NVDLA four-state, v11 analysis section 33). The runtime's hot kernels are inlined into the design's crates,
        // so its own code model costs nothing at run time. No unwind tables either (the models abort on panic): `.eh_frame` encodes
        // code addresses in 32 bits too.
        if carc_codegen_native::last_design_giant() {
            "-C code-model=large -C force-unwind-tables=no".to_string()
        } else {
            RT_RUSTFLAGS.to_string()
        }
    });
    s.split_whitespace().map(str::to_owned).collect()
}

/// A TOML array of strings for `cargo --config`.
pub(crate) fn toml_array(flags: &[String]) -> String {
    let items: Vec<String> = flags
        .iter()
        .flat_map(|f| f.split_whitespace())
        .map(|f| format!("{f:?}"))
        .collect();
    format!("[{}]", items.join(","))
}

fn pool_root() -> Option<PathBuf> {
    let non_empty = |k: &str| std::env::var_os(k).filter(|v| !v.is_empty());
    if let Some(p) = non_empty("CARC_RT_POOL") {
        return Some(PathBuf::from(p));
    }
    if let Some(t) = non_empty("CARCILATOR_TARGET_DIR") {
        return Some(PathBuf::from(t).join("rt-pool"));
    }
    let cache = non_empty("XDG_CACHE_HOME")
        .map(PathBuf::from)
        .or_else(|| non_empty("HOME").map(|h| PathBuf::from(h).join(".cache")))?;
    Some(cache.join("carcilator").join("rt-pool"))
}

/// `path = "<dir>"` of the `carcilator-rt` dependency in the manifest of the package `package`
/// of the generated workspace `ws`.
fn rt_path(ws: &Path, package: &str) -> Option<PathBuf> {
    let t = std::fs::read_to_string(ws.join("c").join(package).join("Cargo.toml")).ok()?;
    let line = t.lines().find(|l| l.starts_with("carcilator-rt = "))?;
    let a = line.find("path = \"")? + 8;
    let b = line[a..].find('"')? + a;
    let p = &line[a..b];
    (!p.contains('\\')).then(|| PathBuf::from(p))
}

fn hash_tree(h: &mut Sha256, dir: &Path, rel: &str) {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    let mut entries: Vec<_> = rd.flatten().collect();
    entries.sort_by_key(|e| e.file_name());
    for e in entries {
        let name = e.file_name().to_string_lossy().into_owned();
        let path = e.path();
        let rel = format!("{rel}/{name}");
        if path.is_dir() {
            if name != "target" {
                hash_tree(h, &path, &rel);
            }
        } else if let Ok(bytes) = std::fs::read(&path) {
            h.update(rel.as_bytes());
            h.update((bytes.len() as u64).to_le_bytes());
            h.update(&bytes);
        }
    }
}

/// The key of a pool entry: everything that decides what cargo builds for the runtime.
fn key(rt: &Path, lock: &[u8], user_rustflags: &str, rt_flags: &[String]) -> Option<String> {
    let mut rc = Command::new(std::env::var("RUSTC").unwrap_or_else(|_| "rustc".into()));
    // the pool is keyed on this output: a selected toolchain (`CARC_RUSTC_TOOLCHAIN`) gets its own entries
    carc_codegen_native::apply_toolchain(&mut rc);
    let rustc = rc.arg("-vV").output().ok().filter(|o| o.status.success())?;
    let mut h = Sha256::new();
    h.update(&rustc.stdout);
    h.update(rt.to_string_lossy().as_bytes());
    h.update(lock);
    h.update(user_rustflags.as_bytes());
    h.update(toml_array(rt_flags).as_bytes());
    h.update(carc_codegen_native::rt_pool_manifest().as_bytes());
    hash_tree(&mut h, rt, "rt");
    if let Some(parent) = rt.parent() {
        hash_tree(&mut h, &parent.join("carcilator-trace"), "trace");
    }
    let d = h.finalize();
    Some(d.iter().take(8).map(|b| format!("{b:02x}")).collect())
}

/// Copy `from` into `to`, keeping modification times (cargo compares them with the sources').
fn copy_tree(from: &Path, to: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(to)?;
    for e in std::fs::read_dir(from)? {
        let e = e?;
        let (src, dst) = (e.path(), to.join(e.file_name()));
        let ty = e.file_type()?;
        if ty.is_dir() {
            copy_tree(&src, &dst)?;
        } else if ty.is_symlink() {
            let _ = std::fs::remove_file(&dst);
            std::os::unix::fs::symlink(std::fs::read_link(&src)?, &dst)?;
        } else {
            std::fs::copy(&src, &dst)?;
            let m = std::fs::metadata(&src)?.modified()?;
            std::fs::File::options()
                .write(true)
                .open(&dst)?
                .set_modified(m)?;
        }
    }
    Ok(())
}

/// Build the runtime into `<entry>.tmp-<pid>/target` and rename the directory to `entry`.
fn build_entry(
    entry: &Path,
    ws_lock: &[u8],
    rt: &Path,
    user_rustflags: &str,
    rt_flags: &[String],
) -> Result<(), String> {
    let mut tmp = entry.as_os_str().to_owned();
    tmp.push(format!(".tmp-{}", std::process::id()));
    let tmp = PathBuf::from(tmp);
    let _ = std::fs::remove_dir_all(&tmp);
    let anchor = tmp.join("ws/anchor");
    std::fs::create_dir_all(anchor.join("src")).map_err(|e| e.to_string())?;
    let w =
        |p: PathBuf, c: &[u8]| std::fs::write(&p, c).map_err(|e| format!("{}: {e}", p.display()));
    w(
        tmp.join("ws/Cargo.toml"),
        carc_codegen_native::rt_pool_manifest().as_bytes(),
    )?;
    w(tmp.join("ws/Cargo.lock"), ws_lock)?;
    w(
        anchor.join("Cargo.toml"),
        format!(
            "[package]\nname = \"rtpool-anchor\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n\
             [dependencies]\ncarcilator-rt = {{ path = {:?} }}\n",
            rt.display().to_string()
        )
        .as_bytes(),
    )?;
    w(anchor.join("src/lib.rs"), b"")?;
    let mut cargo = Command::new("cargo");
    carc_codegen_native::apply_toolchain(&mut cargo);
    let out = cargo
        .args(["build", "--offline", "--release", "-p", "carcilator-rt"])
        .args(["-Z", "profile-rustflags"])
        .arg("--manifest-path")
        .arg(tmp.join("ws/Cargo.toml"))
        .arg("--config")
        .arg(format!(
            "profile.release.rustflags={}",
            toml_array(rt_flags)
        ))
        .env("CARGO_TARGET_DIR", tmp.join("target"))
        .env("RUSTC_BOOTSTRAP", "1")
        .env("RUSTFLAGS", carc_codegen_native::rustflags(user_rustflags))
        .output()
        .map_err(|e| format!("cannot run cargo: {e}"))?;
    if !out.status.success() {
        let _ = std::fs::remove_dir_all(&tmp);
        return Err(String::from_utf8_lossy(&out.stderr).into_owned());
    }
    // the sources of the entry are not needed any more
    let _ = std::fs::remove_dir_all(tmp.join("ws"));
    if let Err(e) = std::fs::rename(&tmp, entry) {
        // another process published the same key first: its entry is as good
        let _ = std::fs::remove_dir_all(&tmp);
        if !entry.is_dir() {
            return Err(format!("{}: {e}", entry.display()));
        }
    }
    Ok(())
}

/// The pool entry for this runtime and these flags, built under the pool's lock if it is not there.
fn ensure(
    rt: &Path,
    lock: &[u8],
    user_rustflags: &str,
    rt_flags: &[String],
) -> Result<PathBuf, String> {
    let key = key(rt, lock, user_rustflags, rt_flags).ok_or("no rustc")?;
    let pool = pool_root().ok_or("no pool directory")?;
    std::fs::create_dir_all(&pool).map_err(|e| e.to_string())?;
    let entry = pool.join(&key);
    if entry.is_dir() {
        return Ok(entry);
    }
    let lockf = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(pool.join(format!("{key}.lock")))
        .map_err(|e| e.to_string())?;
    lockf.lock().map_err(|e| e.to_string())?;
    // whoever held the lock may have built it
    if !entry.is_dir() {
        build_entry(&entry, lock, rt, user_rustflags, rt_flags)?;
    }
    drop(lockf);
    Ok(entry)
}

/// Start building the pool entry for the runtime under `crates_root` on a thread of its own, so
/// that a cold pool is filled while the front end and the generator run (they take 10-50 s on a
/// big design, the runtime 3-4 s). [`seed`] needs the same entry and waits for the pool's lock if
/// the build is still going; a warm pool makes this a directory check.
pub(crate) fn prefetch(crates_root: &Path) {
    if !enabled() {
        return;
    }
    let rt = crates_root.join("carcilator-rt");
    let Ok(lock) = std::fs::read(crates_root.join("../Cargo.lock")) else {
        return;
    };
    let user = std::env::var("RUSTFLAGS").unwrap_or_default();
    std::thread::spawn(move || {
        let _ = ensure(&rt, &lock, &user, &rt_rustflags());
    });
}

/// Make `target` (the cargo target directory of the design build of `package` in `ws`) start with
/// the prebuilt runtime. `None`: not possible here (no lock file, no pool directory, the pool
/// build failed): the caller builds the old way, runtime included.
pub(crate) fn seed(
    ws: &Path,
    package: &str,
    target: &Path,
    user_rustflags: &str,
) -> Option<Prebuilt> {
    let rt = rt_path(ws, package)?;
    // The lock `prefetch` keyed the entry on: the repository's, which the generated workspace starts as a copy of. The workspace's
    // own copy is rewritten by its first cargo run (the generated packages added, unused ones pruned, no version changed), so keying
    // on it gave every later build of the design (the profile-use build after the instrumented one) a new key and a serial rebuild
    // of the whole runtime (24 s of Servant's 56 s build). `CARC_RT_POOL_WS_LOCK=1` keys on the workspace's lock (the old way).
    let repo_lock = rt
        .parent()
        .map(|c| c.join("../Cargo.lock"))
        .filter(|_| std::env::var_os("CARC_RT_POOL_WS_LOCK").is_none())
        .and_then(|p| std::fs::read(p).ok());
    let lock = match repo_lock {
        Some(l) => l,
        None => std::fs::read(ws.join("Cargo.lock")).ok()?,
    };
    let rt_flags = rt_rustflags();
    let entry = match ensure(&rt, &lock, user_rustflags, &rt_flags) {
        Ok(e) => e,
        Err(e) => {
            eprintln!("carc: prebuilt runtime unavailable, building it with the design: {e}");
            return None;
        }
    };
    // A target directory that already holds a runtime (a reused slot) keeps it: cargo decides.
    let release = target.join("release");
    let has_rt = std::fs::read_dir(release.join("deps")).is_ok_and(|d| {
        d.flatten().any(|e| {
            e.file_name()
                .to_string_lossy()
                .starts_with("libcarcilator_rt-")
        })
    });
    if !has_rt {
        for sub in [".fingerprint", "build", "deps"] {
            let from = entry.join("target/release").join(sub);
            if from.is_dir()
                && let Err(e) = copy_tree(&from, &release.join(sub))
            {
                // a half-copied directory is harmless (cargo rebuilds what it cannot trust), but
                // the old path is the safe one; say so, a silent fallback hid the cause of a flaky test
                eprintln!(
                    "carc: prebuilt runtime unavailable, building it with the design: copying {}: {e}",
                    from.display()
                );
                return None;
            }
        }
    }
    Some(Prebuilt { rt_flags })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flags_become_a_toml_array() {
        assert_eq!(toml_array(&[]), "[]");
        let f = vec!["-Zthreads=3".to_string(), "-C llvm-args=-x=1".to_string()];
        assert_eq!(
            toml_array(&f),
            "[\"-Zthreads=3\",\"-C\",\"llvm-args=-x=1\"]"
        );
    }

    #[test]
    fn the_runtime_path_is_read_from_the_manifest() {
        let dir = std::env::temp_dir().join(format!("carc-rtpath-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("c/n_top")).unwrap();
        std::fs::write(
            dir.join("c/n_top/Cargo.toml"),
            "[package]\nname = \"n_top\"\n\n[dependencies]\ncarcilator-rt = { path = \"/a/b/carcilator-rt\" }\n",
        )
        .unwrap();
        assert_eq!(
            rt_path(&dir, "n_top"),
            Some(PathBuf::from("/a/b/carcilator-rt"))
        );
        assert_eq!(rt_path(&dir, "other"), None);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
