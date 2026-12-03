<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# USB4 integration: the Transport / Router layer over the Logical Layer

`crates/usb4-int` runs the Router model and Connection Manager of `crates/usb4` over real `crates/usb4-ll` Ports: the Links of a Domain are pairs of Logical Layer Ports (lane initialization,
training, CL0, RS-FEC at Gen 3, PAM3 at Gen 4), the Connection Manager enumerates the chain, and PCIe / USB3 / DP tunnels carry data across. Neither layer's default behaviour changed:
`usb4::net::Domain` is the direct Domain unless a `Carrier` is installed.

## 1. How the two interfaces meet

| Piece | Where |
|---|---|
| `usb4::net::Carrier` / `Domain::carrier` / `Domain::plug_carried` | `crates/usb4/src/net.rs`: a Carrier moves the packets of every Link instead of the direct links; the Domain's logs (`wire`, `link_log`, `lp_log`) feed the Transport Layer checker exactly as for a direct Domain |
| `usb4_int::LlEnd` | one `Port` as a `usb4::iface::LogicalPort`, driving a `usb4::iface::TransportPort` (`RouterPort` for a Router) through it |
| `usb4_int::LlCarrier`, `LlNet`, `LinkSpec` | the carrier, the Domain builder, the per-Link configuration (Gen 3 / Gen 4, RS-FEC, lanes, bonding, CLx) |
| `usb4_int::env` | `IntEnv`: the Domain, the tunnel traffic generators / checkers of `usb4-carc` (`traffic.rs`, included by path, one source), the Transport Layer checker fed live, the Connection Manager scenarios (`long_scenario`, `short_scenario`) |
| `usb4_int::scen`, `crates/usb4-int-carc` | the scenarios by number, and the Carcilator foreign module that runs them (`tools/usb4-int/run_all.sh`) |

Transmit is PULL: the Port's byte queue is refilled with the next packet only when it holds fewer than 16 bytes, so the Router's own scheduling and credit accounting decide what goes
next and the Logical Layer sends Idle Packets when there is none (README usb4 section 4). Receive is a byte stream cut into packets by the header Length field after the Idle Packets
were dropped. `LowerRequest::Wake / ObjectClx / Retrain / Disconnect` and `LinkEvent::Cl0 / State / Unplug / RecoveryDone` are the other direction of the interface.

Defined here (the specifications leave them open or the line model needs them): a lost Link is reported to the Router only when the Port goes back to Lane Initialization (never for a
retrain inside Phase 5 or a CLx exit); the Transport Layer checker is told a Link is Active from the moment its first end reaches CL0; an idle Router is asked for a packet every 100 ns
(a packet that just arrived is forwarded at once); the Transport Layer keeps non-Idle headers at least one concurrent Data Symbol apart with Idle Packets (Table 5-12: 8 / 16 bytes per
Lane at Gen 2 / Gen 3, twice that on a Symmetric Link, none at Gen 4); after a CLx exit the Transport Layer waits 5 us before it sends (the partner's receiver is not necessarily enabled
the moment this end reaches CL0: without the wait the first packets after a wake were lost); only the Downstream Facing Port requests CLx entry, after 20 us in CL0 and only on a Link
with no packet for 40 us (`Cfg::tl_busy_until`), CL0s only at Gen 4; both Ports of the Link keep the PM Secondary bit as 4.2.3.1 asks (DFP primary). The Port lines of a Link in
CL1 / CL2 with nothing pending are not stepped (the 500 ms and 10 s runs): a Transport Layer request still wakes the Link, polled once per Domain step.

## 2. Findings in the layers (fixed or recorded)

* Router (`crates/usb4`): in a Low Power state there are no periodic Credit Grants and no Credit Syncs, a grant after a dequeue still goes out (Table 5-11): `Router::set_low_power`,
  `RouterPort` forwards the Link state; a Router that holds a packet objects to CL1 / CL2 (`LowerRequest::ObjectClx`); a queued packet wakes the Link (Table 5-11: Tunneled and Control
  Packets trigger the transition to Active even when they wait for credits).
* Host Router Reset kept the Links up but lost the Plugged / Router Detected bits and the first Credit Grant: the Router now detects the far end again (`link_event`), as after a plug.
  6.10 also disconnects each Downstream Facing Port (SBTX low for tDisconnectTx) and the Device Routers behind it are reset with their Upstream Facing Port. NOT done: `Port::disconnect`
  leaves the Port in `Phase::Disconnecting` for good (no reconnect), and the Link checker has no notion of an intended Disconnect (its sideband rules report it), so the Link is not
  retrained, the credit counters of the two ends are out of step afterwards and the Domain is not enumerated again in the `hrr` run. This is an open gap of the Logical Layer model.
* Transport Layer checker: U4-F3 counts while the Link is Active (restarts when it is Active again), a Credit Grant for a Path that was just torn down starts no obligation (the egress
  Adapter drops it, 5.3.2.1.3); tests `crates/usb4/tests/boundary_lp.rs`, `router_lp.rs`.
* Logical Layer Port: CL0s on a bonded RS-FEC Gen 2 / Gen 3 Link sends an undefined Ordered Set on Lane 1 in its ACK / NACK while Transport Layer data is in flight (the Carcilator CL0s
  runs are single lane); the integration does not enable CL0s there and does not pass objections to CL1 / CL2 on to the Port (`LlEnd::object`); requests that cross are only resolved by
  the PM Secondary bit, and a Port that sent a CL2_REQ and then met the partner's accepted request stays in a state the model does not leave (the integration never lets both request);
  data sent in the first microseconds after a CLx exit is lost at the partner (5 us wait above). These are recorded, not hidden: no limit was changed to get a run through.
* Link checker (`usb4-ll`): the CL0s exit of the new lane of an asymmetric transition is also opened from the arrival view (item 4 below).

## 3. Runs

`tools/usb4-int/run_all.sh` builds one Carcilator testbench per configuration (`rtl/usb4_int/tb_usb4_int.sv`, foreign module `usb4_int_carc::Usb4IntEnv`) and runs: `long3` / `long4` (the four Router
scenario over Gen 3 RS-FEC / Gen 4 PAM3: PCIe, two DP, USB3 tunnels, Time Posting, TMU, DP BW), `short3` / `short4`, `clx3` / `clx4` (CL1 / CL2, CL0s at Gen 4, Wake under traffic),
`idom` (Inter-Domain handshake of two Host Routers across a Link: UUID and Properties Block both ways, Inter-Domain Service specification 2, 4), `hrr` (Host Router Reset with the
full tHRReset = 500 ms: the Router is Uninitialized Plugged afterwards; the Link stays up, see section 2), `post` (Time Posting 10 s ahead over a Link that sleeps). Fault runs: a traffic defect (U4-X1, U4-U2, U4-U3, U4-G2),
a Host Interface defect (U4-I10 at 500 ms), a Router that never applies a Post Time (U4-T10 at 2 s after the 10 s), an Inter-Domain response with the wrong Sequence Number (U4-S2). A fault
run counts only when exactly its own rule ID is listed. `sweep` runs the seeds. The rules of the Transport Layer (`U4-*`) and of the Logical Layer (`U4L-*`) are both listed in the RULES line.

## 4. CTS rows moved to covered

TD 5.102 Minimum Headers Gap (`tests/gap.rs`, Gen 3 Symmetric and single lane, measured on the received byte stream), TD 7.046 time synchronization over one single-lane Link. Still `na`
with reasons: 5.103, 5.104, 5.105 (connector level timing: the Port's interface is byte level, so tCGtoPkt / tPktFwd cannot be measured at the connector), 7.044 / 7.045 (two single-lane
Links between the same two Routers: the Router model has one Link per Lane 0 Adapter). The TMU accuracy requirements of 7.5 (tHiAccuracy 2 ns, tLowAccuracy 4 ns) are not covered: the Port
sends no Time Sync Notification Ordered Set and its line grid is 6.6 ns (Gen 3) / 1.094 ns (Gen 4).

## 5. Gates on the final tree

`cargo test --workspace --release` and `cargo clippy --workspace --all-targets -- -D warnings` (the workspace test ran before the last three small commits; `tools/usb4/test.sh`, `tools/usb4-ll/test.sh`,
`tools/usb4-int/test.sh` (cargo test, clippy of the crate and of the out-of-workspace Carcilator crate) ran on the final tree). Carcilator: `tools/usb4/run_all.sh` 120 runs, `tools/usb4-ll/run_all.sh` in
three partitions (37 + 36 + 48 runs, the asymmetric configurations rerun on the final checker: 16 runs) and its seed sweep (240 + 240 + the third partition), `tools/usb4-int/run_all.sh` 17 runs and the seed sweep
(10 seeds of each traffic configuration), all matching; `carcilator-runs.txt`. Mutation (`tools/usb4-int/mutate.py`, `mutation-report.tsv`): 19 mutants of the new checker and interface code, every
one killed or explained, 0 unexplained. The Carcilator runs of `tools/usb4/run_all.sh` caught a regression (U4-F4 after a hot re-plug) that no Rust test did; it is fixed and `chk-removed-hop0` records it.

Not done: the TMU accuracy requirements of 7.5 (see section 4), the CTS rows 5.103 / 5.104 / 5.105 / 7.044 / 7.045 and the Logical Layer rows that need a CM driven Lane Disable / Enable or an
invalid-index sideband negative, the reconnect after a Host Router Reset (section 2).
