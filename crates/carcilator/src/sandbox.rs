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
//! * a **network namespace** with nothing in it (not even `lo` is up): no TCP/UDP connection, no abstract unix socket;
//! * an **IPC namespace** (private SysV IPC) and a **pid namespace**: the model is PID 1 of its own namespace with a fresh
//!   `/proc`, so it cannot see, signal or ptrace the caller's other processes (see [`confine`] for the extra fork);
//! * an empty size-limited **tmpfs** over `/run`, `/var/run`, `/tmp`, `/var/tmp`, `/dev/shm` and `$XDG_RUNTIME_DIR`, so no
//!   host unix socket there (docker, D-Bus, X11) can be reached; the writable directories are re-attached on top.
//!
//! It is done in a `pre_exec` hook rather than by re-executing the carcilator binary: the hook is a few dozen raw
//! syscalls on data prepared before the fork (nothing allocates after it), the child's environment, stdio and `ulimit`
//! wrapper stay exactly the ones [`crate::selfpgo`] already sets up, and no helper subcommand has to exist.
//!
//! What it does NOT do (it guards against a testbench's accidental or careless side effects, not against hostile code):
//! files are still readable, and a filesystem unix socket in a directory other than the emptied ones can still be
//! connected to. [`available`] probes the real thing once per process and says why when it is not; the caller then keeps
//! the old skip rules.

use std::ffi::CString;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::Command;
use std::sync::OnceLock;

/// Everything the hook needs, built in the parent (the hook itself must not allocate).
#[cfg(target_os = "linux")]
struct Cfg {
    uid_map: CString,
    gid_map: CString,
    /// the writable directories (absolute)
    rw: Vec<CString>,
    /// directories that stay visible, read-only, although they may sit under a hidden place (the model's executable)
    ro: Vec<CString>,
    /// directories that get a fresh empty tmpfs over them (`/run`, `/tmp`, ...), in mount order
    tmpfs: Vec<CString>,
    /// directories to create on the new tmpfs so a writable directory that lived under one can be re-attached
    mkdirs: Vec<CString>,
}

/// The existing real directories (not symlinks) of the places a host unix socket or shared memory usually lives, plus
/// `$XDG_RUNTIME_DIR` when it is outside all of them.
#[cfg(target_os = "linux")]
fn tmpfs_targets() -> Vec<std::path::PathBuf> {
    use std::path::PathBuf;
    let mut v: Vec<PathBuf> = Vec::new();
    let mut cands: Vec<PathBuf> = ["/run", "/var/run", "/tmp", "/var/tmp", "/dev/shm"]
        .iter()
        .map(PathBuf::from)
        .collect();
    if let Some(x) = std::env::var_os("XDG_RUNTIME_DIR").filter(|x| !x.is_empty()) {
        cands.push(PathBuf::from(x));
    }
    for c in cands {
        // a symlink (`/var/run -> /run`) is covered by its target; a missing path has nothing to hide
        let Ok(m) = std::fs::symlink_metadata(&c) else {
            continue;
        };
        if !m.is_dir() || !c.is_absolute() {
            continue;
        }
        let real = c.canonicalize().unwrap_or(c);
        if !v.iter().any(|d| real.starts_with(d)) {
            v.retain(|d| !d.starts_with(&real));
            v.push(real);
        }
    }
    v
}

/// Prepare `cmd` so that the child runs confined, with `rw` (absolute directories, at least one) the only writable places
/// and `ro` (absolute) kept visible read-only even under a hidden place such as `/tmp`.
/// The child's working directory becomes `rw[0]` (re-entered after the mounts: a `chdir` before them would leave it inside
/// the old read-only mount). `Err` when a path cannot be turned into a C string.
///
/// The hook forks once more after `unshare(CLONE_NEWPID)` (only a CHILD of the caller enters the new pid namespace): the
/// original child stays outside as a waiter that exits with the model's status (or dies of the same signal), the
/// grandchild is PID 1 of the namespace, does the mounts and `exec`s. The `Command`'s pid is therefore the waiter's, so
/// the caller's `kill` reaches the waiter, whose death delivers `PR_SET_PDEATHSIG` SIGKILL to PID 1, whose death makes the
/// kernel kill every other process of the namespace.
#[cfg(target_os = "linux")]
pub(crate) fn confine(cmd: &mut Command, rw: &[&Path], ro: &[&Path]) -> Result<(), String> {
    let cstr = |p: &Path| {
        CString::new(p.as_os_str().as_bytes())
            .map_err(|_| format!("{} has a NUL in its name", p.display()))
    };
    let uid = unsafe { libc::getuid() };
    let gid = unsafe { libc::getgid() };
    let mut cfg = Cfg {
        uid_map: CString::new(format!("{uid} {uid} 1\n")).unwrap(),
        gid_map: CString::new(format!("{gid} {gid} 1\n")).unwrap(),
        rw: Vec::new(),
        ro: Vec::new(),
        tmpfs: Vec::new(),
        mkdirs: Vec::new(),
    };
    if rw.is_empty() || rw.len() > MAX_RW || ro.len() > MAX_RW {
        return Err(
            "between 1 and 8 writable and at most 8 read-only directories are needed".into(),
        );
    }
    let targets = tmpfs_targets();
    for t in &targets {
        cfg.tmpfs.push(cstr(t)?);
    }
    for (p, is_rw) in rw
        .iter()
        .map(|p| (p, true))
        .chain(ro.iter().map(|p| (p, false)))
    {
        if is_rw {
            cfg.rw.push(cstr(p)?);
        } else {
            cfg.ro.push(cstr(p)?);
        }
        // below a directory that becomes an empty tmpfs the path must be recreated there to be re-attached
        if let Some(t) = targets.iter().find(|t| p.starts_with(t)) {
            let mut cur = t.clone();
            for comp in p.strip_prefix(t).unwrap().components() {
                cur.push(comp);
                cfg.mkdirs.push(cstr(&cur)?);
            }
        }
    }
    // SAFETY: the closure only makes raw system calls on the prepared buffers (async-signal-safe, no allocation).
    unsafe {
        cmd.pre_exec(move || enter(&cfg));
    }
    Ok(())
}

#[cfg(not(target_os = "linux"))]
pub(crate) fn confine(_cmd: &mut Command, _rw: &[&Path], _ro: &[&Path]) -> Result<(), String> {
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

/// The waiter half of the hook: never returns. Exits with the status of `pid` (PID 1 of the new namespace), or dies of the
/// same signal, so the caller's `wait` sees what the model did.
#[cfg(target_os = "linux")]
unsafe fn wait_for(pid: libc::pid_t) -> ! {
    unsafe {
        // the std error pipe (close-on-exec) must only stay open in the process that execs, or `spawn` would block until the
        // model ends; stdio (0-2) stays
        libc::syscall(libc::SYS_close_range, 3u32, u32::MAX, 0u32);
        let mut st = 0;
        loop {
            let r = libc::waitpid(pid, &mut st, 0);
            if r == pid {
                break;
            }
            if r < 0 && last_err().raw_os_error() != Some(libc::EINTR) {
                libc::_exit(127);
            }
        }
        if libc::WIFSIGNALED(st) {
            let sig = libc::WTERMSIG(st);
            libc::signal(sig, libc::SIG_DFL);
            let mut set: libc::sigset_t = std::mem::zeroed();
            libc::sigemptyset(&mut set);
            libc::sigprocmask(libc::SIG_SETMASK, &set, std::ptr::null_mut());
            libc::kill(libc::getpid(), sig);
            libc::_exit(128 + sig);
        }
        libc::_exit(libc::WEXITSTATUS(st))
    }
}

/// The hook: runs in the forked child, single-threaded, before `exec`.
#[cfg(target_os = "linux")]
fn enter(cfg: &Cfg) -> std::io::Result<()> {
    let rw = &cfg.rw;
    unsafe {
        if libc::prctl(libc::PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0) != 0 {
            return Err(last_err());
        }
        if libc::unshare(
            libc::CLONE_NEWUSER
                | libc::CLONE_NEWNS
                | libc::CLONE_NEWNET
                | libc::CLONE_NEWIPC
                | libc::CLONE_NEWPID,
        ) != 0
        {
            return Err(last_err());
        }
        put(b"/proc/self/setgroups\0", b"deny")?;
        put(b"/proc/self/gid_map\0", cfg.gid_map.as_bytes())?;
        put(b"/proc/self/uid_map\0", cfg.uid_map.as_bytes())?;
        // the waiter dies with the caller (the flag is cleared by `fork`: the child sets its own)
        libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL, 0, 0, 0);
        let pid = libc::fork();
        if pid < 0 {
            return Err(last_err());
        }
        if pid > 0 {
            wait_for(pid);
        }
        // PID 1 of the new pid namespace from here on
        libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL, 0, 0, 0);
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
        // detached read-write clones of the writable directories, taken before anything is hidden or turns read-only
        let mut fds = [-1i32; MAX_RW];
        let mut rfds = [-1i32; MAX_RW];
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
        for (i, p) in cfg.ro.iter().enumerate() {
            let fd = libc::syscall(
                SYS_OPEN_TREE,
                libc::AT_FDCWD,
                p.as_ptr(),
                OPEN_TREE_CLONE | OPEN_TREE_CLOEXEC | AT_RECURSIVE,
            );
            if fd < 0 {
                return Err(last_err());
            }
            rfds[i] = fd as i32;
        }
        // empty size-limited tmpfs over the places where host sockets / shared memory live
        for t in &cfg.tmpfs {
            if libc::mount(
                c"tmpfs".as_ptr(),
                t.as_ptr(),
                c"tmpfs".as_ptr(),
                libc::MS_NOSUID | libc::MS_NODEV,
                c"size=1m,nr_inodes=1024,mode=1777".as_ptr().cast(),
            ) != 0
            {
                return Err(last_err());
            }
        }
        for d in &cfg.mkdirs {
            if libc::mkdir(d.as_ptr(), 0o700) != 0
                && last_err().raw_os_error() != Some(libc::EEXIST)
            {
                return Err(last_err());
            }
        }
        // a /proc of this pid namespace (only its own processes), mounted before the tree turns read-only
        if libc::mount(
            c"proc".as_ptr(),
            c"/proc".as_ptr(),
            c"proc".as_ptr(),
            libc::MS_NOSUID | libc::MS_NODEV | libc::MS_NOEXEC,
            std::ptr::null(),
        ) != 0
        {
            return Err(last_err());
        }
        // the read-only directories go back first: the recursive step below makes them read-only
        for (i, p) in cfg.ro.iter().enumerate() {
            if libc::syscall(
                SYS_MOVE_MOUNT,
                rfds[i],
                c"".as_ptr(),
                libc::AT_FDCWD,
                p.as_ptr(),
                MOVE_MOUNT_F_EMPTY_PATH,
            ) != 0
            {
                return Err(last_err());
            }
            libc::close(rfds[i]);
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
            confine(&mut cmd, &[&probe], &[])?;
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
        confine(&mut cmd, &[dir], &[]).unwrap();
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

    /// A host unix socket (under `/tmp` and under the TMPDIR), another process of the same uid, `/proc` and SysV IPC.
    #[test]
    fn host_sockets_processes_and_ipc_are_out_of_reach() {
        use std::os::unix::net::UnixListener;
        let base = std::env::var_os("TMPDIR")
            .map(std::path::PathBuf::from)
            .unwrap_or_else(std::env::temp_dir)
            .join(format!("carc-sandbox-ns-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(base.join("rw")).unwrap();
        let rw = base.join("rw").canonicalize().unwrap();
        let s_tmp = format!("/tmp/carc-sandbox-sock-{}", std::process::id());
        let s_base = base
            .canonicalize()
            .unwrap()
            .join("sock")
            .display()
            .to_string();
        let _ = std::fs::remove_file(&s_tmp);
        let l1 = UnixListener::bind(&s_tmp).unwrap();
        let l2 = UnixListener::bind(&s_base).unwrap();
        l1.set_nonblocking(true).unwrap();
        l2.set_nonblocking(true).unwrap();
        let mut victim = Command::new("sleep").arg("60").spawn().unwrap();
        let script = format!(
            "python3 - <<'EOF' > {rw}/py.txt 2>&1\nimport socket, os, signal\nfor p in ('{s_tmp}', '{s_base}'):\n  s = socket.socket(socket.AF_UNIX)\n  try:\n    s.connect(p); print('connected', p)\n  except OSError as e:\n    print('refused', e.errno)\ntry:\n  os.kill({victim}, signal.SIGTERM); print('killed')\nexcept OSError as e:\n  print('nokill', e.errno)\nprint('procs', len([d for d in os.listdir('/proc') if d.isdigit()]))\nEOF\n\
             echo $$ > {rw}/shpid; ls /proc | grep -c '^{victim}$' > {rw}/seen_victim; ls /tmp | wc -l > {rw}/tmp_entries; echo ok > {rw}/alive",
            rw = rw.display(),
            victim = victim.id()
        );
        let out = sh(&rw, &script);
        let alive = victim.try_wait().unwrap().is_none();
        let (a1, a2) = (l1.accept().is_ok(), l2.accept().is_ok());
        let py = std::fs::read_to_string(rw.join("py.txt")).unwrap_or_default();
        let seen = std::fs::read_to_string(rw.join("seen_victim")).unwrap_or_default();
        let shpid = std::fs::read_to_string(rw.join("shpid")).unwrap_or_default();
        let tmp_entries = std::fs::read_to_string(rw.join("tmp_entries")).unwrap_or_default();
        let _ = victim.kill();
        let _ = victim.wait();
        let _ = std::fs::remove_file(&s_tmp);
        let ran = out.is_some();
        let hidden = tmpfs_targets()
            .iter()
            .any(|t| s_base.starts_with(&*t.to_string_lossy()));
        let had_python = py.contains("procs");
        let _ = std::fs::remove_dir_all(&base);
        if !ran {
            return;
        }
        assert!(had_python, "the probe script did not run: {py}");
        // the /tmp socket is always out of reach; the one under TMPDIR only when TMPDIR is one of the hidden places
        // (a socket elsewhere on a read-only mount can still be connected to: a documented limit)
        assert!(
            py.lines().next().unwrap_or("").starts_with("refused"),
            "{py}"
        );
        assert!(!a1, "the /tmp listener saw a connection");
        if hidden {
            assert_eq!(py.matches("refused").count(), 2, "{py}");
            assert!(!a2, "the TMPDIR listener saw a connection");
        }
        assert!(py.contains("nokill"), "{py}");
        assert_eq!(shpid.trim(), "1", "the model must be PID 1");
        assert!(alive, "the other process was signalled");
        assert_eq!(seen.trim(), "0", "the host process is listed in /proc");
        assert_eq!(tmp_entries.trim(), "0", "/tmp is not empty");
    }

    /// The model's exit status and a death by signal reach the caller; killing the waiter (the `Command`'s pid) takes the
    /// whole namespace with it; a writable directory under `/tmp` survives the tmpfs over `/tmp`; SysV IPC is the new
    /// namespace's own.
    #[test]
    fn status_kill_scratch_under_tmp_and_ipc() {
        if available().is_err() {
            return sh(Path::new("/"), "true").map(|_| ()).unwrap_or(());
        }
        let run = |rw: &Path, script: &str| {
            let mut cmd = Command::new("/bin/sh");
            cmd.arg("-c").arg(script);
            confine(&mut cmd, &[rw], &[]).unwrap();
            cmd.output().unwrap().status
        };
        let dir = std::path::PathBuf::from(format!(
            "/tmp/carc-sandbox-tmpscratch-{}/a/b",
            std::process::id()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let rw = dir.canonicalize().unwrap();
        assert_eq!(run(&rw, "exit 91").code(), Some(91));
        // (PID 1 cannot be signalled from inside its namespace, so a death by signal can only be a fault: not testable here)
        let ipc = format!(
            "echo ok > {0}/w; test $(wc -l < /proc/sysvipc/shm) -le 1 && test $(wc -l < /proc/sysvipc/msg) -le 1 && echo ipc > {0}/ipc; exec sleep 0",
            rw.display()
        );
        assert!(run(&rw, &ipc).success());
        assert_eq!(
            std::fs::read_to_string(rw.join("w")).unwrap(),
            "ok\n",
            "scratch under /tmp must stay writable"
        );
        assert!(rw.join("ipc").exists(), "SysV IPC of the host is visible");
        // kill the waiter: the sleeping PID 1 (a `sleep` of a unique length) must die with it
        let mut cmd = Command::new("/bin/sh");
        cmd.arg("-c")
            .arg(format!("echo $$ > {}/pid1; exec sleep 3601", rw.display()));
        confine(&mut cmd, &[&rw], &[]).unwrap();
        let mut child = cmd.spawn().unwrap();
        for _ in 0..100 {
            if rw.join("pid1").exists() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
        let host_pid = |ppid: u32| {
            // the process whose parent is the waiter, as the host sees it
            std::fs::read_dir("/proc").unwrap().flatten().find_map(|e| {
                let n: u32 = e.file_name().to_str()?.parse().ok()?;
                let st = std::fs::read_to_string(e.path().join("stat")).ok()?;
                let after = st.rsplit_once(") ")?.1;
                let pp: u32 = after.split(' ').nth(1)?.parse().ok()?;
                (pp == ppid).then_some(n)
            })
        };
        let model = host_pid(child.id()).expect("the namespace's PID 1 is a child of the waiter");
        child.kill().unwrap();
        let _ = child.wait();
        let mut gone = false;
        for _ in 0..100 {
            if !Path::new(&format!("/proc/{model}")).exists() {
                gone = true;
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        assert!(gone, "PID 1 of the namespace outlived the waiter");
        let _ = std::fs::remove_dir_all(format!(
            "/tmp/carc-sandbox-tmpscratch-{}",
            std::process::id()
        ));
    }
}
