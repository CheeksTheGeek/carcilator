// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Host program of the maswx/xdma_uart run (`tools/oss/xdma_uart.sh`, `docs/ref/oss-xdma-uart.md`): the design is one XDMA IP whose AXI4-Lite
//! master drives an AXI UART Lite whose serial output is wired to its own input (the design's "serial loopback" demo). The program does
//! what the design's (still missing) Linux UART driver would: reset the FIFOs, send bytes through the TX FIFO over the XDMA AXI4-Lite
//! BAR, read them back from the RX FIFO after the line loopback, then do the same interrupt driven (UART interrupt -> `usr_irq_req` ->
//! XDMA user interrupt 0 -> MSI).

use crate::programs::Dma;
use pcie4_carc::host::Host;

const IRQ: u32 = 0x2000;
// AXI UART Lite registers (PG142; drivers/tty/serial/uartlite.c)
const RX: u64 = 0x0;
const TX: u64 = 0x4;
const STAT: u64 = 0x8;
const CTRL: u64 = 0xC;
const RXVALID: u32 = 1;
const TXEMPTY: u32 = 4;
const IE: u32 = 0x10;

async fn r32(h: &mut Host, a: u64) -> Result<u32, String> {
    let b = h.mem_read(a, 4).await?;
    Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
}

async fn w32(h: &mut Host, a: u64, v: u32) -> Result<(), String> {
    h.mem_write(a, &v.to_le_bytes()).await
}

/// Poll STAT until `bits` are set; the last value (at most `n` polls of 3000 clocks).
async fn wait_stat(h: &mut Host, user: u64, bits: u32, n: u32) -> Result<u32, String> {
    let mut v = 0;
    for _ in 0..n {
        v = r32(h, user + STAT).await?;
        if v & bits == bits {
            break;
        }
        h.idle(3000).await;
    }
    Ok(v)
}

pub async fn xdma_uart(h: &mut Host) -> Result<(), String> {
    let d = Dma::find(h).await?;
    let user = d.user.ok_or("no AXI4-Lite BAR")?;
    let st = r32(h, user + STAT).await?;
    h.check(st & 0xff == u32::from(TXEMPTY), &format!("STAT after reset {st:#x}: TX FIFO empty, RX FIFO empty, interrupt disabled"));
    w32(h, user + CTRL, 3).await?; // reset both FIFOs
    // polled loopback: the bytes leave the TX pin, come back on the RX pin of the same wire
    let msg = b"xdma!\n";
    for b in msg {
        w32(h, user + TX, u32::from(*b)).await?;
    }
    let mut got = Vec::new();
    while got.len() < msg.len() {
        let s = wait_stat(h, user, RXVALID, 100).await?;
        if s & RXVALID == 0 {
            return Err(format!("no byte on the RX FIFO after {} of {} (STAT {s:#x})", got.len(), msg.len()));
        }
        got.push(r32(h, user + RX).await? as u8);
    }
    h.check(got == msg, &format!("{msg:?} sent, {got:?} received through the serial loopback"));
    let st = wait_stat(h, user, TXEMPTY, 10).await?;
    h.check(st & (RXVALID | 0xe0) == 0 && st & TXEMPTY != 0, &format!("STAT after the transfer {st:#x}: both FIFOs empty, no error flag"));

    // interrupt driven: the user interrupt 0 of the XDMA is the UART's `interrupt`
    d.wr(h, IRQ + 0x08, 1).await?; // user_int_enable w1s
    w32(h, user + CTRL, u32::from(IE)).await?;
    w32(h, user + TX, 0xa5).await?;
    h.wait_msi(0, 4_000_000).await?;
    let req = d.rd(h, IRQ + 0x40).await?;
    h.check(req & 1 == 1, &format!("user_int_request {req:#x} while the UART interrupt is high"));
    let s = wait_stat(h, user, RXVALID, 100).await?;
    h.check(s & u32::from(IE) != 0, &format!("STAT {s:#x} shows the interrupt enabled"));
    let b = r32(h, user + RX).await?;
    h.check(b == 0xa5, &format!("interrupt driven byte {b:#x}"));
    // the ISR: mask the XDMA user interrupt, clear the UART's own source (interrupt off, TX-empty condition cleared)
    d.wr(h, IRQ + 0x0c, 1).await?;
    w32(h, user + CTRL, 0).await?;
    h.idle(500).await;
    let req = d.rd(h, IRQ + 0x40).await?;
    h.check(req == 0, &format!("user_int_request {req:#x} after the UART interrupt source cleared"));
    h.print("PCIE4: xdma_uart: serial loopback through the AXI4-Lite BAR, polled and interrupt driven");
    Ok(())
}
