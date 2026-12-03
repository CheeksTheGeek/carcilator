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
Lane at Gen 2 / Gen 3, twice that on a Symmetric Link, none at Gen 4); a Port requests CLx entry (either end, so requests cross) after 20 us in CL0 and only on a Link with no packet for 40 us (`Cfg::tl_busy_until`), CL0s
on every generation, and the Router's objections to CL1 / CL2 reach the Port (`LowerRequest::ObjectClx`: CL_NACK / CL0s_ACK answers); both Ports of the Link keep the PM Secondary bit as 4.2.3.1 asks (DFP primary).
There is no wait after a CLx exit any more: the Port model delivers what the partner sends from the moment its receiver sees the partner's TS2, and holds its own Transport Layer data until a
resumed Symmetric Link is bonded again. The Port lines of a Link in
CL1 / CL2 with nothing pending are not stepped (the 500 ms and 10 s runs): a Transport Layer request still wakes the Link, polled once per Domain step.

## 2. Findings in the layers (fixed or recorded)

* Router (`crates/usb4`): in a Low Power state there are no periodic Credit Grants and no Credit Syncs, a grant after a dequeue still goes out (Table 5-11): `Router::set_low_power`,
  `RouterPort` forwards the Link state; a Router that holds a packet objects to CL1 / CL2 (`LowerRequest::ObjectClx`); a queued packet wakes the Link (Table 5-11: Tunneled and Control
  Packets trigger the transition to Active even when they wait for credits).
* Host Router Reset kept the Links up but lost the Plugged / Router Detected bits and the first Credit Grant: the Router now detects the far end again (`link_event`), as after a plug.
  6.10 also disconnects each Downstream Facing Port (SBTX low for tDisconnectTx) and the Device Routers behind it are reset with their Upstream Facing Port. Done (`Router::disconnect_on_hrr`): the
  Downstream Facing Port disconnects (`LowerRequest::Disconnect`), the Device Router behind it is reset with its Upstream Facing Port, both Ports start Lane Initialization again
  (`Cfg::reconnect`), the Link checker starts over at the end of an intended Disconnect (`CheckCfg::reconnect`), and the `hrr` run enumerates the Domain again with a new Connection Manager.
* Transport Layer checker: U4-F3 counts while the Link is Active (restarts when it is Active again), a Credit Grant for a Path that was just torn down starts no obligation (the egress
  Adapter drops it, 5.3.2.1.3); tests `crates/usb4/tests/boundary_lp.rs`, `router_lp.rs`.
* Logical Layer Port, all found by this integration and fixed in `crates/usb4-ll` (regression tests `clx_inflight.rs`, `clx_cross.rs`, `reconnect.rs`; checker rules U4L-L10 / L11 / L12 with negatives
  and Carcilator fault runs): CL0s (and any CLx entry) on a bonded RS-FEC Link produced Lane 1 on its own (an undefined Ordered Set; now both Lanes together); a CL0s (TX) Port dropped what
  its partner kept sending; data right after a CLx exit was dropped by a partner still in TS2 / Lane Bonding; a CL0s exit of a Symmetric Link lacked the De-skew Ordered Set (4.2.1.6.5.1.1
  step 5; the checker follows it); crossing requests (4.2.1.6.1.2: the PM primary rejects as long as the request arrives, the secondary accepts, CL1 over CL2, an unsent request is
  withdrawn); the responder ignored every request after the first CL_NACK; a Gen 4 exit started LFPS before tEnterLFPS1 after the transmitters went off.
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
Links between the same two Routers: the Router model has one Link per Lane 0 Adapter). The TMU accuracy requirements of 7.5 are measured on the time stamps of the Ports' own
Time Sync Notification Ordered Sets (`tests/tmu_acc.rs`): at Gen 4 the worst error of an Inversed Bi-Directional handshake is 0.56 ns (tHiAccuracy 2 ns met); at Gen 3 the specification asks for a time
stamp resolution of 8 ns only (7.2.1), so one handshake is accurate to under 8 ns, not to 2 ns, and LowRes Mode (4 ns) exists for Gen 2 / Gen 3 only (7.3.1): that needs the filtering of many handshakes,
not modelled. The cts-map rows that named the accuracy as `na` point at these tests.

## 5. Gates on the final tree

`cargo test --workspace --release` and `cargo clippy --workspace --all-targets -- -D warnings` (the workspace test ran before the last three small commits; `tools/usb4/test.sh`, `tools/usb4-ll/test.sh`,
`tools/usb4-int/test.sh` (cargo test, clippy of the crate and of the out-of-workspace Carcilator crate) ran on the final tree). Carcilator: `tools/usb4/run_all.sh` 120 runs, `tools/usb4-ll/run_all.sh` in
three partitions (37 + 36 + 48 runs, the asymmetric configurations rerun on the final checker: 16 runs) and its seed sweep (240 + 240 + the third partition), `tools/usb4-int/run_all.sh` 17 runs and the seed sweep
(10 seeds of each traffic configuration), all matching; `carcilator-runs.txt`. Mutation (`tools/usb4-int/mutate.py`, `mutation-report.tsv`): 19 mutants of the new checker and interface code, every
one killed or explained, 0 unexplained. The Carcilator runs of `tools/usb4/run_all.sh` caught a regression (U4-F4 after a hot re-plug) that no Rust test did; it is fixed and `chk-removed-hop0` records it.

Not done: the TMU accuracy requirements of 7.5 (see section 4), the CTS rows 5.103 / 5.104 / 5.105 / 7.044 / 7.045 and the Logical Layer rows that need a CM driven Lane Disable / Enable or an
invalid-index sideband negative.
