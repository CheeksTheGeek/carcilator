// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Integration test against the real client: QEMU's `vfio-user-pci` device (skipped if QEMU is not installed).

mod common;

use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};

use common::{RefDevice, ref_config};
use vfio_user::Server;

const QEMU: &str = "/usr/bin/qemu-system-x86_64";
const PATTERN: [u8; 4] = [0xde, 0xad, 0xbe, 0xef];

fn scratch() -> PathBuf {
    let d = PathBuf::from(
        std::env::var("VFIOUSER_SCRATCH")
            .unwrap_or_else(|_| "/mnt/bulk/carc-scratch-models/vfiouser".into()),
    );
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn wait_for(
    rx: &mpsc::Receiver<String>,
    what: &str,
    secs: u64,
    mut pred: impl FnMut(&str) -> bool,
) -> Vec<String> {
    let end = Instant::now() + Duration::from_secs(secs);
    let mut seen = Vec::new();
    while let Some(left) = end.checked_duration_since(Instant::now()) {
        match rx.recv_timeout(left) {
            Ok(l) => {
                let hit = pred(&l);
                seen.push(l);
                if hit {
                    return seen;
                }
            }
            Err(_) => break,
        }
    }
    panic!(
        "timed out waiting for {what}; monitor output so far:\n{}",
        seen.join("\n")
    );
}

#[test]
fn qemu_sees_reference_endpoint() {
    if !std::path::Path::new(QEMU).exists() {
        eprintln!("skipping: {QEMU} not installed");
        return;
    }
    let dir = scratch();
    let sock = dir.join(format!("vu-{}.sock", std::process::id()));
    let mut server = Server::bind(&sock, ref_config()).unwrap();
    server.set_echo_log(true);

    let stop = Arc::new(AtomicBool::new(false));
    let dma_addr = Arc::new(AtomicU64::new(u64::MAX));
    let (stop2, dma2) = (stop.clone(), dma_addr.clone());
    let srv = std::thread::spawn(move || {
        let mut dev = RefDevice::new();
        let mut dma_checked = false;
        while !stop2.load(Ordering::Relaxed) {
            server.poll(&mut dev, Duration::from_millis(20)).unwrap();
            if !dma_checked {
                // First mapped region with a passed fd and room: write a pattern and read it back via our mapping.
                if let Some(r) = server
                    .dma_regions()
                    .into_iter()
                    .find(|r| r.direct && r.size >= 0x2000)
                {
                    let a = r.iova + 0x1000;
                    server.dma_write(a, &PATTERN).unwrap();
                    let mut b = [0u8; 4];
                    server.dma_read(a, &mut b).unwrap();
                    assert_eq!(b, PATTERN);
                    dma2.store(a, Ordering::SeqCst);
                    dma_checked = true;
                }
            }
        }
        let regions = server.dma_regions();
        let log: Vec<String> = server.command_log().iter().map(|r| r.to_string()).collect();
        (log, regions, dev.bar0(), server.is_connected())
    });

    let errlog = std::fs::File::create(dir.join("qemu-stderr.txt")).unwrap();
    // QEMU 11 takes the SocketAddress as an object, so the device is given in JSON form.
    let dev_json = format!(
        r#"{{"driver":"vfio-user-pci","socket":{{"type":"unix","path":"{}"}}}}"#,
        sock.display()
    );
    let mut child = Command::new("timeout")
        .args([
            "120",
            QEMU,
            "-machine",
            "q35,accel=tcg,memory-backend=mem",
            "-nographic",
            "-nodefaults",
            "-m",
            "256",
        ])
        .args(["-object", "memory-backend-memfd,id=mem,size=256M,share=on"])
        .args(["-device", &dev_json, "-S", "-monitor", "stdio"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::from(errlog))
        .spawn()
        .expect("spawn qemu");
    let pid = child.id();
    let mut stdin = child.stdin.take().unwrap();
    let stdout = child.stdout.take().unwrap();
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        for l in BufReader::new(stdout).lines().map_while(Result::ok) {
            let _ = tx.send(l.replace('\r', ""));
        }
    });

    // Wait for the monitor prompt, then ask for the PCI tree.
    wait_for(&rx, "monitor banner", 60, |l| {
        l.contains("monitor - type 'help'")
    });
    stdin.write_all(b"info pci\n").unwrap();
    let lines = wait_for(&rx, "BAR0 line of the vfio-user device", 60, |l| {
        l.contains("BAR0")
    });
    let text = lines.join("\n");
    println!("--- info pci ---\n{text}");
    assert!(
        text.contains("Memory controller: PCI device 1234:5678"),
        "vendor:device/class missing:\n{text}"
    );
    assert!(text.contains("PCI subsystem 1234:5678"), "{text}");
    assert!(
        lines.last().unwrap().contains("BAR0: 32 bit memory"),
        "{text}"
    );
    // The BAR is unassigned under -S (no firmware ran), so `info pci` has no size; `info qtree` prints
    // `bar 0: mem at <base> [<last>]` where last = base + size - 1 (base is all-ones: unassigned).
    stdin.write_all(b"info qtree\n").unwrap();
    let lines = wait_for(&rx, "qtree bar 0", 60, |l| l.contains("bar 0:"));
    let bar = lines.last().unwrap().trim().to_string();
    println!("--- info qtree ---\n{bar}");
    let rest = bar.split("mem at ").nth(1).expect("bar 0 is a memory BAR");
    let hex = |s: &str| u64::from_str_radix(s.trim().trim_start_matches("0x"), 16).unwrap();
    let base = hex(rest.split_whitespace().next().unwrap());
    let last = hex(rest.split('[').nth(1).unwrap().trim_end_matches(']'));
    assert_eq!(
        last.wrapping_sub(base).wrapping_add(1),
        0x10000,
        "BAR0 must be 64 KiB: {bar}"
    );

    // DMA: the pattern the server wrote into guest RAM through the mmap'd memfd must be visible to the guest.
    let t0 = Instant::now();
    while dma_addr.load(Ordering::SeqCst) == u64::MAX {
        assert!(
            t0.elapsed() < Duration::from_secs(30),
            "no DMA_MAP with an fd arrived"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
    let a = dma_addr.load(Ordering::SeqCst);
    stdin
        .write_all(format!("xp /4xb {a:#x}\n").as_bytes())
        .unwrap();
    let lines = wait_for(&rx, "xp output", 30, |l| l.contains(": 0xde 0xad"));
    println!("--- xp ---\n{}", lines.join("\n"));
    assert!(
        lines.last().unwrap().contains("0xde 0xad 0xbe 0xef"),
        "guest does not see the DMA pattern"
    );

    stdin.write_all(b"quit\n").unwrap();
    drop(stdin);
    let t0 = Instant::now();
    let status = loop {
        if let Some(s) = child.try_wait().unwrap() {
            break Some(s);
        }
        if t0.elapsed() > Duration::from_secs(20) {
            vfio_user::sys::signal_pid(pid, 15); // the `timeout` wrapper, by PID; it forwards SIGTERM to QEMU
            break child.wait().ok();
        }
        std::thread::sleep(Duration::from_millis(50));
    };
    println!("qemu exit: {status:?}");
    stop.store(true, Ordering::Relaxed);
    let (log, regions, bar0, _) = srv.join().unwrap();
    println!(
        "--- command sequence received from QEMU ({} commands) ---",
        log.len()
    );
    for l in &log {
        println!("{l}");
    }
    println!("final DMA regions at shutdown: {regions:x?}; BAR0 config value {bar0:#x}");
    use vfio_user::msg::command_name as n;
    let names: Vec<&str> = log
        .iter()
        .map(|l| l.split_whitespace().nth(1).unwrap())
        .collect();
    assert_eq!(names[0], n(vfio_user::msg::CMD_VERSION));
    for need in [
        "DEVICE_GET_INFO",
        "DEVICE_GET_REGION_INFO",
        "DMA_MAP",
        "REGION_READ",
    ] {
        assert!(names.contains(&need), "QEMU never sent {need}");
    }
    let _ = std::fs::remove_file(&sock);
}
