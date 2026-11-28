<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# ACE and CHI at the pins under Carcilator

What `crates/amba` had (checker + transaction-level coherent system models) and what was added so that RTL can sit on a coherent bus.

## ACE (`amba::ace_pin`, `amba-carc/src/ace.rs`, `rtl/amba_ref/ace_lite_dma.sv`)

```
AceManager x N  (cache, AR/AW/W/R/B, AC/CR/CD, RACK/WACK)      ace_lite_dma (RTL) x M or AceLiteManager (Rust twin)
        \                                                     /
         `----------- AceInterconnect (snoop filter, per-line ordering, memory) ----------'
                     AceMonitor on every port: pins -> ace::Ev -> ace::Checker + coherence scoreboard + stall detector
```

* Every handshake is on the real channels (128-bit data, 64 B line = 4 beats, 8-bit ids). The monitor builds `ace::Ev` from the signal
  values of the cycle: R / B / RACK / WACK / AC / CR / CD handshakes, AR / AW requests with `ARDOMAIN` / `ARSNOOP` / `ARBAR` etc.
* Off-pin channel (`World`): golden data per line, each caching manager's line states and data, and the cache-state reports (`Ev::Trans`).
  A report carries its producer's cycle number; the monitor feeds the reports of cycle `c - 1` to the checker before the bus events of cycle
  `c`, so a report always follows the bus event that caused it and the result does not depend on the order in which foreign modules are
  evaluated within an edge (`tests/ace_pins.rs::evaluation_order_does_not_matter` runs both orders). Two rules make that true: a caching
  manager does not store in the cycle a snoop finishes (the interconnect samples the golden line at the CR handshake), and the single-writer /
  "every valid copy is the golden line" scoreboard looks at the managers' real states, never at the snoop filter.
* Scoreboard split: caching managers own the lines `0..store_lines` (stores, write-backs); the I/O managers own the lines above them (several
  of them interleave: line `own_lo + k * stride + off`) and read back what they wrote (the RTL DMA does that byte by byte in SV); caching
  managers load the I/O managers' lines, so a WriteUnique that fails to invalidate a copy is a stale load.
* Faults (`+AMBA_FAULT=n`, armed at cycle 2000): 1 stale data (interconnect answers from memory over dirty snoop data) caught by the data
  scoreboard, 2 illegal state (manager installs UniqueClean after a shared ReadShared) ST-6, 3 missing snoop single-writer scoreboard / ST-10,
  4 missing RACK ACK-4 at the end-of-run check; the run ends through the monitor's stall detector (no bus activity for `STALL` cycles with
  managers not done) or its cycle limit, then `flush` runs `Checker::finish`, so the verdict never depends on a testbench timeout.

## CHI (`amba::chi_pin`, `amba::chi_fabric`, `amba-carc/src/chi.rs`, `rtl/amba_ref/chi_rni.sv`)

* `chi_pin`: flit packing / unpacking bit-exact to IHI0050 E.b Tables 13-6 .. 13-9 for `NodeID_Width` 7, `Req_Addr_Width` 48, 256-bit data:
  REQ 135, RSP 65, SNP 96, DAT 370 bits (the table minimums). Known-answer tests of the field positions and a random round trip.
* `chi_fabric`: the RN-I of `chi_sys` is brought out to a real link: REQ / RSP / DAT `FLITV` + flit, `LCRDV` credit pulses, `LINKACTIVEREQ` /
  `ACK` handshakes, link flits (opcode 0) returning credits at shutdown. `PinMon` turns the pins into `chi::Ev` (`LINKACTIVE` changes, `LCRDV`
  pulses, flits in causal order), `ChiFabric` sequences the run (bring-up, traffic, drain, credit return, STOP, `finish`) and has a stall
  detector (a lost `CompAck` leaves the Home waiting for ever: the run ends by the model, `RSP-6` fires in `finish`).
* `ChiLinkMonitor`: an independent monitor on the same pins with its own checker.
* RTL: `chi_rni.sv` (ReadOnce, WriteUniquePtl / Full, ReadNoSnp, WriteNoSnpFull, Request Retry, L-credit counters both ways, link bring-up
  and shutdown); `chi_pin` + `ChiRni` are its Rust twin, tested in `tests/chi_pins.rs`.
* Faults: `+AMBA_FAULT=1..5` stale data, illegal state (ST-3), missing snoop (single-writer / ST-1), credit leak (LNK-6), missing CompAck
  (RSP-6); `+RNI_FAULT=1` the RTL sends one link flit more than its credits (LNK-1 at the pins).

## Gaps (honest list)

* CHI RN-F / HN-F / SN-F are not separate foreign modules: they are the `chi_sys` nodes behind one `ChiFabricF`; only the RN-I link is at the
  pins (RN-F <-> HN-F and HN-F <-> SN-F are modelled flit queues with the same credit machinery). DCT / DMT / DWT, atomics, stash,
  exclusives, DVM, ACE5 / barriers are not modelled at the pins either.
* No four-state handling on the ACE / CHI pins: an X on a control input reads as 0 (the DDR4 MIG AXI slave has `MIG-X-2`; there is no
  equivalent for these two protocols yet).
* The existing 30-odd Carcilator end-to-end builds of `tools/amba/run_all.sh` / `run_apb_ahb.sh` link the extended `amba-carc`; see the
  commit message for how many of them were rebuilt and run.
