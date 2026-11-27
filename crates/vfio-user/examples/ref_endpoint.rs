// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Serves the reference endpoint on a Unix socket until the client disconnects:
//! `cargo run -p vfio-user --example ref_endpoint -- /path/to/sock`, then
//! `qemu-system-x86_64 ... -device vfio-user-pci,socket=/path/to/sock`.

#[path = "../tests/common/mod.rs"]
mod common;

use std::time::Duration;

fn main() -> std::io::Result<()> {
    let path = std::env::args()
        .nth(1)
        .expect("usage: ref_endpoint <socket-path>");
    let mut server = vfio_user::Server::bind(&path, common::ref_config())?;
    server.set_echo_log(true);
    let mut dev = common::RefDevice::new();
    eprintln!("listening on {path}");
    let mut seen = false;
    loop {
        server.poll(&mut dev, Duration::from_millis(100))?;
        dev.service(&mut server);
        if server.is_connected() {
            seen = true;
        } else if seen {
            return Ok(());
        }
    }
}
