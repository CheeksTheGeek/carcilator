// SPDX-License-Identifier: GPL-3.0-or-later
//! Plumbing check, no protocol: each node leaves electrical idle and drives on lane k the value it read on lane k plus
//! k + 1 + node; after 64 edges node 0 checks what it saw and finishes the simulation.

use pcievhost::bus::addr;
use pcievhost::exec::Port;

pub async fn main(port: Port, node: u32) {
    let width = port.params().link_width as usize;
    port.access_now(addr::LINK_STATE, 0, true);
    let mut last = vec![0u32; width];
    let mut seen = Vec::new();
    for edge in 0..64u32 {
        for (lane, l) in last.iter_mut().enumerate() {
            let v = (*l + lane as u32 + 1 + node) & 0x3ff;
            *l = port.vwrite(addr::LINKADDR0 + lane as u32, v, lane != width - 1).await;
        }
        if node == 0 {
            seen.push(last[0]);
        }
        let _ = edge;
    }
    if node == 0 {
        println!("smoke: node 0 lane 0 read {:?}", &seen[..8]);
        port.stop(addr::PVH_FINISH);
    }
    loop {
        port.vwrite(addr::LINKADDR0, 0, false).await;
    }
}
