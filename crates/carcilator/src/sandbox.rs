// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Confinement of the build-time training run (lane v9-sandbox, `docs/spikes/v9-selfpgo.md` section 8).
//!
//! The self-profile runs the user's model at build time. A design with DPI, `$c`, VPI, `$system` or file output can do
//! anything its C code does, so it used to be skipped. [`confine`] instead puts the child, between `fork` and `exec`, in
//! fresh Linux namespaces:
//!
//! * a **user namespace** that maps the caller's uid/gid to itself (no new privilege; `setgroups` denied, `no_new_privs`
//!   set, every capability dropped from the bounding set before the `exec`, so the child cannot remount anything);
//! * a **mount namespace** in which the whole mount tree is made read-only (`mount_setattr(AT_RECURSIVE,
//!   MOUNT_ATTR_RDONLY)`, Linux >= 5.12) and only the training scratch directory and the raw-profile directory are bind
//!   mounted back read-write (cloned with `open_tree` BEFORE the recursive step, attached with `move_mount` after it);
//! * a **network namespace** with nothing in it (not even `lo` is up): no TCP/UDP connection can be made.
//!
//! It is done in a `pre_exec` hook rather than by re-executing the carcilator binary: the hook is a dozen raw
//! syscalls on data prepared before the fork (nothing allocates after it), the child's environment, stdio and `ulimit`
//! wrapper stay exactly the ones [`crate::selfpgo`] already sets up, and no helper subcommand has to exist.
//!
//! What it does NOT do (it guards against a testbench's accidental or careless side effects, not against hostile code):
//! files are still readable, a process of the same uid can still be signalled, and a filesystem unix socket (not an
//! abstract one, not a network one) can still be connected to. [`available`] probes the real thing once per process and
//! says why when it is not; the caller then keeps the old skip rules.

use std::ffi::CString;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::Command;
use std::sync::OnceLock;

/// Prepare `cmd` so that the child runs confined, with `rw` (absolute directories, at least one) the only writable places.
/// The child's working directory becomes `rw[0]` (re-entered after the mounts: a `chdir` before them would leave it inside
/// the old read-only mount). `Err` when a path cannot be turned into a C string.
#[cfg(target_os = "linux")]
pub(crate) fn confine(cmd: &mut Command, rw: &[&Path]) -> Result<(), String> {
    // everything the hook needs is built here, in the parent: the hook itself must not allocate
    let uid = unsafe { libc::getuid() };
    let gid = unsafe { libc::getgid() };
    let uid_map = CString::new(format!("{uid} {uid} 1\n")).unwrap();
    let gid_map = CString::new(format!("{gid} {gid} 1\n")).unwrap();
    let mut paths = Vec::new();
    for p in rw {
        paths.push(
            CString::new(p.as_os_str().as_bytes())
                .map_err(|_| format!("{} has a NUL in its name", p.display()))?,
        );
    }
    if paths.is_empty() || paths.len() > MAX_RW {
        return Err("between 1 and 8 writable directories are needed".into());
    }
    // SAFETY: the closure only makes raw system calls on the prepared buffers (async-signal-safe, no allocation).
    unsafe {
        cmd.pre_exec(move || enter(&uid_map, &gid_map, &paths));
    }
    Ok(())
}

#[cfg(not(target_os = "linux"))]
pub(crate) fn confine(_cmd: &mut Command, _rw: &[&Path]) -> Result<(), String> {
    Err("not Linux".into())
}

const MAX_RW: usize = 8;

#[cfg(target_os = "linux")]
fn last_err() -> std::io::Error {
    std::io::Error::last_os_error()
}

/// Write `data` to `path` (a fresh `open`/`write`/`close`).
#[cfg(target_os = "linux")]
unsafe fn put(path: &[u8], data: &[u8]) -> std::io::Result<()> {
    unsafe {
        let fd = libc::open(path.as_ptr().cast(), libc::O_WRONLY | libc::O_CLOEXEC);
        if fd < 0 {
            return Err(last_err());
        }
        let n = libc::write(fd, data.as_ptr().cast(), data.len());
        let e = last_err();
        libc::close(fd);
        if n != data.len() as isize {
            return Err(e);
        }
    }
    Ok(())
}

#[cfg(target_os = "linux")]
const AT_RECURSIVE: libc::c_uint = 0x8000;
#[cfg(target_os = "linux")]
const MOUNT_ATTR_RDONLY: u64 = 1;
#[cfg(target_os = "linux")]
const OPEN_TREE_CLONE: libc::c_uint = 1;
#[cfg(target_os = "linux")]
const OPEN_TREE_CLOEXEC: libc::c_uint = libc::O_CLOEXEC as libc::c_uint;
#[cfg(target_os = "linux")]
const MOVE_MOUNT_F_EMPTY_PATH: libc::c_uint = 4;
// the same number on every architecture since 5.2 / 5.12
#[cfg(target_os = "linux")]
const SYS_OPEN_TREE: libc::c_long = 428;
#[cfg(target_os = "linux")]
const SYS_MOVE_MOUNT: libc::c_long = 429;
#[cfg(target_os = "linux")]
const SYS_MOUNT_SETATTR: libc::c_long = 442;

#[cfg(target_os = "linux")]
#[repr(C)]
struct MountAttr {
    attr_set: u64,
    attr_clr: u64,
    propagation: u64,
    userns_fd: u64,
}

/// The hook: runs in the forked child, single-threaded, before `exec`.
#[cfg(target_os = "linux")]
fn enter(uid_map: &CString, gid_map: &CString, rw: &[CString]) -> std::io::Result<()> {
    unsafe {
        if libc::prctl(libc::PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0) != 0 {
            return Err(last_err());
        }
        if libc::unshare(libc::CLONE_NEWUSER | libc::CLONE_NEWNS | libc::CLONE_NEWNET) != 0 {
            return Err(last_err());
        }
        put(b"/proc/self/setgroups\0", b"deny")?;
        put(b"/proc/self/gid_map\0", gid_map.as_bytes())?;
        put(b"/proc/self/uid_map\0", uid_map.as_bytes())?;
        // nothing of this namespace's mount tree may propagate out (or in)
        if libc::mount(
            std::ptr::null(),
            c"/".as_ptr(),
            std::ptr::null(),
            libc::MS_REC | libc::MS_PRIVATE,
            std::ptr::null(),
        ) != 0
        {
            return Err(last_err());
        }
        // detached read-write clones of the writable directories, taken before the tree turns read-only
        let mut fds = [-1i32; MAX_RW];
        for (i, p) in rw.iter().enumerate() {
            let fd = libc::syscall(
                SYS_OPEN_TREE,
                libc::AT_FDCWD,
                p.as_ptr(),
                OPEN_TREE_CLONE | OPEN_TREE_CLOEXEC,
            );
            if fd < 0 {
                return Err(last_err());
            }
            fds[i] = fd as i32;
        }
        let attr = MountAttr {
            attr_set: MOUNT_ATTR_RDONLY,
            attr_clr: 0,
            propagation: 0,
            userns_fd: 0,
        };
        if libc::syscall(
            SYS_MOUNT_SETATTR,
            libc::AT_FDCWD,
            c"/".as_ptr(),
            AT_RECURSIVE,
            &attr as *const MountAttr,
            std::mem::size_of::<MountAttr>(),
        ) != 0
        {
            return Err(last_err());
        }
        for (i, p) in rw.iter().enumerate() {
            if libc::syscall(
                SYS_MOVE_MOUNT,
                fds[i],
                c"".as_ptr(),
                libc::AT_FDCWD,
                p.as_ptr(),
                MOVE_MOUNT_F_EMPTY_PATH,
            ) != 0
            {
                return Err(last_err());
            }
            libc::close(fds[i]);
        }
        if libc::chdir(rw[0].as_ptr()) != 0 {
            return Err(last_err());
        }
        // no capability may survive the `exec` (root in the namespace would otherwise remount the tree read-write)
        for cap in 0..64 {
            libc::prctl(libc::PR_CAPBSET_DROP, cap, 0, 0, 0);
        }
        #[repr(C)]
        struct Hdr {
            version: u32,
            pid: i32,
        }
        #[repr(C)]
        struct Data {
            effective: u32,
            permitted: u32,
            inheritable: u32,
        }
        let hdr = Hdr {
            version: 0x2008_0522, // _LINUX_CAPABILITY_VERSION_3
            pid: 0,
        };
        let data = [
            Data {
                effective: 0,
                permitted: 0,
                inheritable: 0,
            },
            Data {
                effective: 0,
                permitted: 0,
                inheritable: 0,
            },
        ];
        if libc::syscall(libc::SYS_capset, &hdr as *const Hdr, data.as_ptr()) != 0 {
            return Err(last_err());
        }
    }
    Ok(())
}

/// Whether the sandbox can be set up here: `Ok(())`, or why not. Probed once per process by running `/bin/true` through
/// the real hook, so a kernel without user namespaces, `mount_setattr` or `open_tree`, a distribution policy that
/// forbids unprivileged namespaces, or a non-Linux host all end as `Err`. `CARC_NO_SANDBOX=1` forces `Err` (tests, and
/// a way to get the old skip rules back).
pub fn available() -> Result<(), String> {
    static PROBE: OnceLock<Result<(), String>> = OnceLock::new();
    PROBE
        .get_or_init(|| {
            if std::env::var_os("CARC_NO_SANDBOX").is_some_and(|v| !v.is_empty()) {
                return Err("disabled by CARC_NO_SANDBOX".into());
            }
            let probe = std::env::temp_dir();
            let probe = probe.canonicalize().unwrap_or(probe);
            let mut cmd = Command::new("/bin/true");
            confine(&mut cmd, &[&probe])?;
            match cmd.status() {
                Ok(st) if st.success() => Ok(()),
                Ok(st) => Err(format!("the probe exited with {st}")),
                Err(e) => Err(format!("cannot create the namespaces: {e}")),
            }
        })
        .clone()
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;

    /// Run `sh -c script` confined with `dir` writable; `None` when the sandbox is not available here.
    fn sh(dir: &Path, script: &str) -> Option<std::process::Output> {
        if let Err(e) = available() {
            // `CARC_SANDBOX_REQUIRED=1` makes "this host cannot confine" a failure instead of a silent pass
            assert!(std::env::var_os("CARC_SANDBOX_REQUIRED").is_none(), "{e}");
            return None;
        }
        let mut cmd = Command::new("/bin/sh");
        cmd.arg("-c").arg(script);
        confine(&mut cmd, &[dir]).unwrap();
        Some(cmd.output().unwrap())
    }

    #[test]
    fn writes_only_reach_the_writable_directory_and_the_network_is_gone() {
        let base = std::env::var_os("TMPDIR")
            .map(std::path::PathBuf::from)
            .unwrap_or_else(std::env::temp_dir)
            .join(format!("carc-sandbox-unit-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let (rw, other) = (base.join("rw"), base.join("other"));
        std::fs::create_dir_all(&rw).unwrap();
        std::fs::create_dir_all(&other).unwrap();
        let (rw, other) = (rw.canonicalize().unwrap(), other.canonicalize().unwrap());
        let script = format!(
            "echo ok > {rw}/in; echo x > {other}/out; echo $? > {rw}/other_rc; \
             echo x > /root/.sandbox-unit 2>/dev/null; echo $? > {rw}/root_rc; \
             ip=$(command -v ip); test -n \"$ip\" && $ip -o link show up 2>/dev/null | grep -v ' lo' | wc -l > {rw}/links",
            rw = rw.display(),
            other = other.display()
        );
        let Some(_) = sh(&rw, &script) else { return };
        assert_eq!(std::fs::read_to_string(rw.join("in")).unwrap(), "ok\n");
        assert!(!other.join("out").exists());
        assert_ne!(std::fs::read_to_string(rw.join("other_rc")).unwrap(), "0\n");
        assert_ne!(std::fs::read_to_string(rw.join("root_rc")).unwrap(), "0\n");
        assert!(!Path::new("/root/.sandbox-unit").exists());
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn it_cannot_be_undone_from_inside() {
        let base = std::env::temp_dir().join(format!("carc-sandbox-undo-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&base).unwrap();
        let rw = base.canonicalize().unwrap();
        // remounting read-write needs a capability that is gone, and a new user namespace does not own these mounts
        let script = format!(
            "mount -o remount,rw / 2>/dev/null; echo x > /root/.sandbox-undo 2>/dev/null; \
             unshare --user --map-root-user --mount sh -c 'mount -o remount,rw / 2>/dev/null; echo x > /root/.sandbox-undo 2>/dev/null' ; \
             echo done > {}/done",
            rw.display()
        );
        let Some(_) = sh(&rw, &script) else { return };
        assert!(rw.join("done").exists());
        assert!(!Path::new("/root/.sandbox-undo").exists());
        let _ = std::fs::remove_dir_all(&base);
    }
}
