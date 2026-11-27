<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# vfio-user

A from-scratch, dependency-free Rust **vfio-user server** (spec: QEMU `docs/interop/vfio-user.rst`). A simulator
implements `Device`, owns a `Server`, and calls `Server::poll` between simulation steps; QEMU's `vfio-user-pci` device
then shows the simulated RTL endpoint to a guest as a real PCI device (PLAN.md D8). Only `std` plus a handful of
`extern "C"` libc declarations (`sendmsg`/`recvmsg` with `SCM_RIGHTS`, `mmap`, `poll`, `pread`/`pwrite`, eventfd `write`,
`kill`) in `src/sys.rs`. Linux, 64-bit, host-endian only.

## API

* `Server::bind(path, Config)` / `Server::from_stream(UnixStream, Config)`; `poll(&mut dyn Device, Duration)`.
* `trait Device { config_read, config_write, bar_read(bar, off, data, msg_id) -> ReadStatus, bar_write, reset }`.
  `config_read_deferrable(offset, data, msg_id)` (default: calls `config_read`) lets a config read be deferred the same way.
  `bar_read` may return `ReadStatus::Deferred`; the reply is withheld until `Server::complete_read(msg_id, data)`
  (or `fail_read(msg_id, errno)`). `bar` is the vfio region index (0-5 BARs, 6 ROM, 8 VGA); config is region 7.
* `Server::dma_read(iova, &mut [u8])` / `dma_write(iova, &[u8])`: mmap (or `pread`/`pwrite` for file-I/O mappings) when
  the covering region came with an fd, otherwise `DMA_READ`/`DMA_WRITE` messages to the client (chunked to the
  negotiated `max_data_xfer_size`; other client commands arriving meanwhile are queued for the next `poll`).
* `Server::trigger(IrqType, vector)` writes the registered eventfd (`Ok(false)` if unarmed or masked). `irq_masked(type, vector)`
  tells whether the client has masked it (QEMU masks an INTx line after each interrupt and unmasks it at the guest's end of
  interrupt: a device whose line is still asserted raises it again then); `pending_read_count()` counts deferred reads the client
  is waiting for (a simulator uses it to know it is not idle).
* `Server::command_log()` / `set_echo_log(true)` record every command received.
* `msg` module: header and payload codecs (unit tested).

## Implemented (section names from the spec)

| Command | Status |
|---|---|
| `VERSION` | Replies major 0, minor min(client,1); capabilities `max_msg_fds` (clamped to the client's), `max_data_xfer_size`, `max_dma_maps`, `pgsizes`=4096. No `migration`, `twin_socket`, `write_multiple`, `sparse_mmap_fds`. |
| `DMA_MAP` / `DMA_UNMAP` | Region table; mmap of the passed fd (unaligned file offsets handled), file-I/O mode, message mode. EEXIST on overlap, EINVAL if mmap/file-I/O requested without fd, ENOENT if UNMAP is not an exact match; UNMAP echoes the entry. |
| `DEVICE_GET_INFO` | `RESET\|PCI`, 9 regions, 5 IRQ indices. |
| `DEVICE_GET_REGION_INFO` | BAR0-5, ROM, CONFIG, VGA; sizes from `Config`; flags read/write, never mmap, no capabilities. |
| `DEVICE_GET_IRQ_INFO` | INTx, MSI, MSI-X, ERR, REQ with configurable counts; EVENTFD (+MASKABLE for INTx/MSI). |
| `DEVICE_SET_IRQS` | DATA_EVENTFD+TRIGGER stores eventfds (fewer fds than vectors de-assigns); MASK/UNMASK with NONE or BOOL data; start=count=0 with NONE disables all; invalid combinations/ranges give EINVAL. |
| `REGION_READ` / `REGION_WRITE` | Bounds-checked (EINVAL), dispatched to `Device`; deferred reads supported. |
| `DEVICE_RESET` | Calls `Device::reset`. |
| `DMA_READ` / `DMA_WRITE` | Server-initiated, replies parsed (errors surface as `io::Error`). |
| `GET_REGION_IO_FDS`, `REGION_WRITE_MULTI`, `DEVICE_FEATURE`, `MIG_DATA_*`, unknown | Error reply `ENOSYS`, never a panic. |

## What QEMU 11.0.0 sent (integration test `tests/qemu.rs`)

QEMU 11 wants the socket as an object: `-device '{"driver":"vfio-user-pci","socket":{"type":"unix","path":"..."}}'`
(`socket=<path>` is rejected). Command line:
`timeout 120 qemu-system-x86_64 -machine q35,accel=tcg,memory-backend=mem -nographic -nodefaults -m 256 -object
memory-backend-memfd,id=mem,size=256M,share=on -device <json> -S -monitor stdio`. Observed sequence (numbers in hex
from the `{:x?}` log; the test prints it with `--nocapture`):

```
id=0  VERSION v0.0 {"capabilities": {"pgsizes": 4096, "max_msg_fds": 16, "max_dma_maps": 65535,
                    "max_data_xfer_size": 1048576, "migration": {...}, "write_multiple": true}}
id=1  DMA_MAP fds=1 flags=3 addr=0 size=0x10000000      (whole RAM, memfd)
id=2  DMA_MAP fds=0 flags=1 addr=0xfffc0000 size=0x40000 (ROM/BIOS, read-only, no fd -> message-based)
id=3  DEVICE_GET_INFO
id=4..9, 10  DEVICE_GET_REGION_INFO region=0..5, then 7 (QEMU skips ROM(6) and VGA(8))
id=11 DEVICE_GET_IRQ_INFO index=3 (ERR)
id=12 REGION_READ region=7 off=0 count=0x1000           (whole config space)
id=13..19 config reads/writes (0x30 ROM BAR sizing, 0x10 BAR0, 0x42 MSI ctrl, 0x3d int pin)
id=20 DEVICE_SET_IRQS index=3 DATA_EVENTFD|ACTION_TRIGGER count=1 fds=1  (ERR eventfd)
id=21,22 command reg read/write; id=23 DEVICE_RESET; id=24..30 BAR sizing/zeroing writes
id=31 DMA_UNMAP 0/0x10000000; id=32..35 DMA_MAP re-split around the VGA/ROM holes
      (0/0xc0000 fd, 0xc0000 & 0xe0000 PAM windows no fd, 0x100000/0xff00000 fd at file offset 0x100000)
```

Verified end to end: `info pci` shows `Memory controller: PCI device 1234:5678`, `PCI subsystem 1234:5678`,
`BAR0: 32 bit memory`; `info qtree` gives `bar 0: mem at 0xffffffffffffffff [0xffe]`, i.e. 4096 bytes; the test
writes `de ad be ef` into guest RAM through the server's mmap of the DMA_MAP memfd and QEMU's `xp /4xb` reads
`00001000: 0xde 0xad 0xbe 0xef`; `quit` exits cleanly (exit 0).

## What QEMU 11.0.0 sent for MSI and DMA with a real Linux guest (`tools/guest/run_bar_test.sh`, `CARC_TEST=drv`)

`tools/guest/carc_ref_drv.c` (kernel module, PVE kernel 7.0.6-2-pve) drives the `rtl/pcie4_ref_ep` register map of the
reference endpoint. The server's `GET_IRQ_INFO` reply advertises MSI with 1 vector, EVENTFD|MASKABLE. Observed MSI setup
(hex), exactly one command and no MASK/UNMASK, no disable, no second SET_IRQS:

```
id=165 DEVICE_SET_IRQS size=36 fds=1 { argsz: 0x14, flags: 0x24 (DATA_EVENTFD|ACTION_TRIGGER), index: 1 (MSI), start: 0, count: 1 }
```

It arrives when the guest sets MSI-enable in the capability (after the config-space writes to the MSI control/address/data
registers); before that QEMU only sent `index=3` (ERR) `SET_IRQS` at id=20. `Server::trigger(IrqType::Msi, 0)` then
writes that eventfd and the guest takes the interrupt (16 MSIs for 16 runs). Guest memory arrives as the memfd
`DMA_MAP` (flags 3, fd) at boot and is re-split by later `DMA_UNMAP`/`DMA_MAP` pairs (QEMU sent 18 DMA_MAPs in the run),
so `dma_read`/`dma_write` go through the mmap path. The guest driver result: `GUEST: PASS (carc_ref_drv: 49 checks, 16 MSIs)`.

## MSI-X and INTx with QEMU 11.0.0 (`tools/guest/run_rtl_drv_matrix.sh`, modes `msix`, `intx`)

* MSI-X: `GET_IRQ_INFO` index 2 reports the table size (`Config::with_irq_count(Msix, n)`). QEMU's vfio-pci keeps the guest's MSI-X
  table in QEMU (the table region never reaches the device) and sends only `DEVICE_SET_IRQS` for index 2 when the guest enables
  MSI-X. Observed with the guest driver at `msix=1` (4 vectors): `index 0, count 0, DATA_NONE|TRIGGER` (INTx off), then
  `index 2, start 0, count 1, DATA_EVENTFD|TRIGGER` with **no fd** (MSI-X mode on, no vector armed), then one command per vector
  (`start` 0..3, `count 1`, one eventfd each). QEMU also arms INTx (`index 0` with an eventfd) and sends `DEVICE_RESET` at realize.
  The server therefore cannot learn the message addresses: a
  device that models the real table (the pcie4-carc bridge) writes its own table with a message per vector, as the host kernel
  does for a vfio device, and maps the memory write it sees back to `trigger(Msix, vector)`.
* INTx: index 0, one vector. The device signals the eventfd when it asserts the line; the client masks the line then and unmasks
  it at the guest's end of interrupt, after which a still-asserted device must signal again (`irq_masked` observes this).

## Tests

`cargo test -p vfio-user`: codec unit tests; `tests/protocol.rs` (hand-written client on a socketpair: version/caps,
region/IRQ info, ENOSYS, config sizing + BAR RAM, deferred read, DMA map/unmap/mmap, DMA message fallback with a fake
client, eventfd trigger/mask/disable, MSI-X vectors and INTx mask state, disconnect cleanup); `tests/transport.rs` (split header/body/descriptor reassembly with `poll` returning in between, oversized message, stall timeout, second client refused with prompt EOF while the first keeps working, a client that stops reading); `tests/qemu.rs` (skips if `/usr/bin/qemu-system-x86_64` is
absent; scratch dir via `VFIOUSER_SCRATCH`, default `/mnt/bulk/carc-scratch-models/vfiouser`). The reference endpoint is
`tests/common/mod.rs` (64 KiB BAR0 RAM with the `rtl/pcie4_ref_ep` DMA register window at 0xF000, vendor 0x1234/device
0x5678, BAR sizing, 64-bit MSI capability; the owner of the `Server` calls `RefDevice::service` after each `poll` to run a
pending DMA) and is also served by `examples/ref_endpoint.rs`. The guest end-to-end test is
`CARC_TEST=drv tools/guest/run_bar_test.sh` (builds `tools/guest/carc_ref_drv.ko` via `tools/guest/Makefile`).

## Gaps

* One client at a time. A second connection is accepted and closed at once (it sees EOF; counted by
  `Server::rejected_connections`) and the served client is not disturbed. The socket is non-blocking: `recv_msg`
  reassembles header and body across `poll` calls (descriptors that arrive with a partial header are kept), so a client that
  stalls mid-message never stalls `poll`; `Config::stall_timeout` (30 s) drops a client whose partial message makes no progress,
  `Config::send_timeout` (10 s) drops one that stops reading (a reply or DMA request that cannot be written). A client that is
  dropped ends the served session (the pcie4 bridge ends its run on disconnect); a new client may then connect.
* No migration, `twin_socket`, `write_multiple`/`REGION_WRITE_MULTI`, `sparse_mmap_fds`, region mmap (BARs are always
  message-based) and no `GET_REGION_IO_FDS` (ioeventfd/ioregionfd). Requests to these get ENOSYS.
* DMA table is a linear `Vec` (fine for tens of regions); no dirty-page tracking; DMA_UNMAP requires an exact match.
* `DEVICE_SET_IRQS` data-bool trigger and client-side trigger are accepted and ignored; MSI-X/INTx semantics beyond
  mask state and eventfd storage (e.g. INTx auto-masking, resampling) are not modelled.
* Config space is entirely the device's responsibility (no PCI capability helpers).
* Deferred reads are tested against a hand-written client, not QEMU. The reference device performs its DMA in
  `service()` after `poll` (not inside `bar_write`, which has no `Server` access), so BUSY is briefly observable.
