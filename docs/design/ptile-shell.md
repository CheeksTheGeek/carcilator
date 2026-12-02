# Intel P-tile Avalon-ST shell (PLAN.md section 5.2, sibling of `pcie-tl-shell.md`)

Proprietary (owner rule: everything from public documentation; no vendor simulation model, example design or IP file is used or read).

## What it is for

A user's Agilex 7 / Stratix 10 DX design instantiates Intel's P-tile Avalon Streaming IP for PCI Express (`p0_rx_st_*`, `p0_tx_st_*`,
`tl_cfg`, credits, FLR, ...). RTL simulation needs the vendor's encrypted model, which Carcilator cannot run. This shell is a drop-in: the
IP's module name (from the user's configuration), its port list for the configured mode, the Avalon-ST rules; behind it the pcie4
transaction core (endpoint engine + root complex + the existing host programs), so driver-level tests of the user's RTL run in Carcilator.

## Sources (what each decision rests on)

* Intel/Altera 683059 "P-Tile Avalon Streaming IP for PCI Express User Guide" v26.1.1 (2026-10-07): every port, width, rule
  (`docs/ref/intel_ptile_ports.md`, `docs/ref/intel_ptile_rules.md`). Read from the HTML topics of docs.altera.com; figures were rendered
  from their SVG. The PDF was not obtainable. Open points are `[I]` everywhere.
* Intel/Altera 683501 "R-Tile Avalon Streaming IP for PCI Express User Guide" v26.1.1 (2026-10-23): `docs/ref/intel_rtile_ports.md` and the
  "R-tile deltas" of the rule document. **No R-tile shell**: its shape differs (four segments with separate header/data/prefix valids, an
  init/ack/update credit handshake instead of a cumulative limit bus, RX ready tied high, no `tl_cfg`).

## Decisions

**PS1. The seam.** The shell does not reimplement the link, the root complex or the host programs: `PtileCore` wraps `pcie4_carc::Core` through `ptile_carc::bridge::Bridge`
(as `xdma-carc` does) and converts between the P-tile's Avalon-ST interface and the PG213 CQ/CC/RQ/RC streams of an inner core configured
Dword-aligned, no straddle, client tags (so the application owns tags, as on the P-tile). pcie4-carc received three additive accessors
only (`Core::tx_fc`, `Core::cfg_word`, `Core::cpl_id`, plus the `EpMail::tx_fc` counters they read): single-function behaviour is unchanged.

**PS2. Segments.** x16: two 256-bit segments, x8: one (guide Tbl 51). TLP data fills segments in index order then segment 0 of the next cycle;
`sop[1]` only when the TLP in progress ends in segment 0 (PT-FR-03/04). RX is laid out by `ptile_axis::Packer`; TX is parsed by the
checker's state machine (the TX interface has no `empty`: the Length field says where the data ends).

**PS3. Ready.** TX readyLatency 3: the application may drive valid in cycle t only if `tx_st_ready_o` was high at t-3 (PT-RD-01); RX
readyLatency/allowance 27: the model sends in a cycle only if `rx_st_ready_i` was high `+PTILE_RX_LAT` (default 27, any 0..27) cycles earlier.

**PS4. Credits.** `tx_cdts_limit_o` is the endpoint engine's absolute transmit flow-control limit per counter (the partner's UpdateFC counts) in
the TDM order of Tbl 57 (header counters mod 2^12, data mod 2^16, infinite Completion credits as 0xFFF/0xFFFF plus consumed). The IP reports
link-up 128 cycles after the inner link so the limits are initialised (PT-CR-01 holds from the first value). The application's RX buffer is
unlimited (the interface is optional and off by default).

**PS5. Configuration and interrupts.** `tl_cfg_ctl/add/func` serve Tbl 74 for PF0 from the endpoint's configuration space; there are no MSI/MSI-X request
ports: the application builds the MWr from `tl_cfg` (the reference does), INTx is `app_int_i[0]` -> the inner core's INTx logic (the Command
register's Interrupt Disable bit gates it as on the hardware), FLR is `flr_rcvd_pf_o[0]` held until `flr_completed_pf_i[0]`.

**PS6. Checker.** `+PTILE_CHECK` runs `ptile-axis`'s checker every edge on the whole interface (67 rules). A violation stops the run at once with
`PCIE4: FAIL (PTILE-CHK <rule> ...)` so a fault is never a timeout; findings on `[I]` rules stop the run too unless `+PTILE_INFER_WARN`.

**PS7. SR-IOV (PFs 1..3 and VFs).** The inner core is configured multi-function (`CoreCfg::multi`, `MultiFn`: PFs with ARI numbers 0..3, the VFs of PF p numbered after the PFs;
configuration accesses to functions other than 0 travel as Type 1 / ARI Type 0 TLPs and are served by the core). `ptile_carc::conv::FnMap` converts between the core's ARI function numbers
and the interface's (PF, `vf_active`, VF number): RX `rx_st_func_num_o` / `_vf_active_o` / `_vf_num_o` come from the CQ descriptor's target function (and, for completions, from the low byte of the
Requester ID); the TX header ID field `tx_st_hdr_i[95:80]` = {vf_num, vf_active, func_num} becomes the RQ descriptor's requester (bus, ARI function) or the CC descriptor's completer function.
`[I]` The VF number counts from 0 within its PF (11-bit field, 2K VFs). `[I]` At most 4 PFs and 60 VFs are modelled (the core's limit); the guide's 8 PFs / 2K VFs are not.
`tl_cfg_func_o` sweeps the PFs (each PF's 0x00..0x1d in turn, rule PT-CF-01); a VF's configuration space is **not** on `tl_cfg` (guide 3.2.1.2): the application follows it through the CII
(item 3) or, without it, has to trust the driver. FLR per function: PFs keep `flr_rcvd_pf_o[pf]` high until `flr_completed_pf_i[pf]`; a VF gets a one-cycle `flr_rcvd_vf_o` pulse with
`flr_rcvd_pf_num_o` / `flr_rcvd_vf_num_o` (queued pulses are separated by an idle cycle), answered by a one-cycle `flr_completed_vf_i` with the numbers; between notification and answer the shell discards
the function's posted requests and completions and answers its non-posted requests Unsupported Request (guide 3.2.1.4; multi-function configurations only, PF0 of a single-function configuration is
unchanged). The VF error flag interface (guide 3.2.1.2.1) is generated for an SR-IOV configuration and tied 0. Rules PT-VF-01..04 and PT-FL-05..08.
`rtl/ptile_ref_sr` is the function-aware reference application (a context per function: own BAR0 RAM, register window, MSI-X table; one DMA engine serving the contexts with a GO pending).

**PS8. Bifurcation (2x8, 4x4).** `ptile_mode` `2x8` / `4x4` generates one foreign module per port (`<ip>_core_p<k>`, parameters `PORT`, `NPORTS`; `port<k>_<key>` in the configuration overrides `<key>` for
port k, the Device ID defaults to base + k), each with its own `ptile_carc::PtileCore`: its own pcie4 core (own link, configuration space, root complex and host program), Avalon-ST checker
(Completion buffer depth of the port, Tbl 59) and FLR / interrupt state; shared: `coreclkout_hip` (one clock for every port, guide F.2 Constraint 1), `pin_perst_n` (one PERST# resets every
port), `ninit_done`, the serial lanes. Host programs per port: `+PORT<k>_PCIE4_HOST=<program>` (any `+NAME` of `pcie4_carc::build_core` can be given per port as `+PORT<k>_NAME`, the unprefixed
one is the default of every port; `pcie4_carc::build_core_with`). The simulation ends when every port's host program has ended (the last one calls `$finish`; a failure on any port stops at once with
`PCIE4: FAIL (..., instance tb.dut.core_p<k>)`); verdict lines say `PCIE4: PASS (port <k>: <program>: n checks)` and `PTILE-CHK: PASS (port <k>: ...)`. All foreign modules of one design share one signature
(the simulator links them to one entry point), so Ports 1.. drive the 10-bit tag port Port 0 alone has in the guide into a wire of their own. The x4 port is a 128-bit segment
(`ptile_axis::Mode::X4`, 4 data DWs, `empty` 2 bits `[I]`, the inner core's 128-bit interfaces). The x4 ports are Root Port only in the guide (Tbl 10): the `4x4` mode is generated in Root Port mode (PS10); the endpoint x4 segment mode remains in the checker and in the R-tile shell (whose x4 ports are EP / RP / BP). Rules PT-MP-01 (tags 0..255 on
Ports 1..3) and PT-MP-02 (negotiated width within the port's lanes). Not modelled: independent per-port warm resets, the lane map, VF error flags of Port 1, vfio-user on several ports (one socket).

**PS9. CII (configuration intercept interface, guide 4.11).** `"cii_enabled": "true"` generates the `p<n>_cii_*` ports. The one place that sees every configuration request with its function,
offset, data and byte enables is `pcie4_carc::host::Host::cfg_access` (the pcievhost engine of the composed path serves function 0's writes internally), so the interface is built there: when the
shell enables `pcie4_carc::cii::Cii` the host posts a `CiiReq` BEFORE it puts the request on the link and waits for the shell's answer; `ptile_carc::cii::CiiPort` shows it to the application as `cii_req_o` with
`cii_func_num_o` / `cii_wr_vf_active_o` / `cii_vf_num_o` (from the ARI function), `cii_addr_o` (DW address), `cii_hdr_first_be_o`, `cii_wr_o` (writes only), `cii_dout_o` (the register value, first byte in [7:0]); the request is
held at least 6 cycles and released once `cii_halt_i` has been low 3 cycles (`[I]`: Fig. 41 has no numbers; the guide says `cii_req` may fall "many cycles" after `cii_halt` does), the override of the last cycle (`cii_override_en_i` /
`cii_override_din_i`) replaces the write data (the host sends the replaced data) or the read completion's data (the host returns it), and two requests are 2 cycles apart. Reads are intercepted too, the VSEC range 0xD00..0xFFF
is just another access (the application serves it by overriding reads). `cfg_read_many` falls back to single reads while the CII is on. Not modelled: the guide's list of accesses that are not visible (PF AER Uncorrectable Error
Mask / Severity writes, some reads), CII on the vfio-user path with several ports at once (it works per core; untested). Rules PT-CI-01..06. The reference application `ptile_ref_sr` (CII = 1) follows every VF's
bus-master and MSI-X bits from the intercepted writes (the way a VF's state reaches an application that has no `tl_cfg` for VFs), serves 16 VSEC registers (0xD00 BLOCK_BME: it overrides VF Command writes to clear bus master; 0xD04
HALT: it holds `cii_halt_i` for that many cycles on every other request; 0xD08.. scratch), and under +PTILE_FAULT=30 never releases `cii_halt_i`, under 31 raises `cii_override_en_i` with no request.

**PS10. Root Port mode (the `4x4` mode, Configuration Mode 2 "RP/BP", guide Tbl 10; the x8 ports of Mode 1 are "EP/BP", so the `4x4` ports are the only Root-Port-only ports of the P-tile).** The user's RTL is the root
port and the model is the endpoint (device) behind it: `ptile_carc::rp::RpCore` (a `ROLE`/`RP` parameter of the one foreign signature `PtileCore`; `ptile_mode` `4x4` is Root Port, an endpoint 4x4 no longer exists). *Port set*: `ptile_carc`/`tools/ptile/ports.py`
derive it from the guide's EP / RP column of each table: absent (EP only) `app_int_i`, `10bits_tag_req_en_o`, `msi_pnd_*`, all `flr_*` (and no SR-IOV, VF error flags, CII, PRS: a Root Port has one PF); present (RP only) `int_status_o` (tied 0: the device never
raises INTx), `apps_pm_xmt_turnoff_i`, `app_init_rst_i` (not read); the Hard IP reconfiguration interface ("always enabled in the Root Port or TLP Bypass mode", 4.12) is served. Hot plug (`sys_*`, 4.8) is optional and not generated. *Behind the ports*: the
inner `pcie4_carc::Core` is built with the registered host program `rp_tunnel` (`Host::rp_pump`, an additive `HostMail::rp` tunnel in `pcie4-carc/src/host.rs`; disabled it changes nothing: the single-function behaviour is proved unchanged by the
`tools/pcie4/run_all.sh` diff): the root-complex engine forwards every TLP the application sends (`rp.tx`, wire-order payload) and hands every TLP the link delivers (`rp.rx`) to the shell, which packs it on the RX interface; the endpoint engine is the device's
link, configuration space (BARs, Command, Device Control: served by the engine) and CQ / CC / RQ / RC streams, which `ptile_carc::bridge::Bridge` turns into TLPs for `rp::RpDevice`: a 64 KiB BAR0 RAM, a register window at 0xF000 (`SRC_LO SRC_HI LEN DST CTRL STATUS IRQ_LO IRQ_HI IRQ_DATA TEST_DONE ID`)
with a DMA engine that reads LEN bytes of the root port's memory in MRRS chunks, writes them back behind the source in MPS chunks, and sends the message-signalled interrupt as a memory write to the programmed address (completions to PIO reads are split at 64-byte
boundaries). *The Root Port's own configuration space* (`rp::RpCfg`: a Type 1 header, class 0x060400, primary / secondary / subordinate bus, memory base / limit, Command, a PCI Express capability at 0x60 with Device Control / Link Status) is what the application
reaches through `hip_reconfig_*` (byte addressed, accepted when `waitrequest` is low, data 4 cycles later `[I]`) and what `tl_cfg_*` reports. *Verdict*: there is no host program; the application writes `TEST_DONE` (errors in [15:0], checks in [31:16]) and the shell prints
`PCIE4: PASS (port k: rp_ref: n checks, ...)` / `PTILE-CHK: PASS (port k: ...)` and ends the simulation when every port has. `[I]` The credit limits the application sees are infinite (the engines flow-control the link; the model does not track the device's receive credits).
Rules PT-RP-01 (the TX ID field is 0: R-tile 4.3.1.4 spells it out, the P-tile says the IP supplies it), PT-RP-02 (a Type 0 configuration request is for the Secondary Bus Number the application programmed `[I]`), PT-RP-03 (a memory request is inside the Memory Base / Limit window `[I]`);
for a Root Port the checker also follows the configuration requests' tags (PT-ID-02 / PT-ID-04). The reference application is `rtl/ptile_rp_ref` (a behavioral root port: reconfiguration programming, enumeration with Type 0 configuration TLPs, BAR0 PIO, two DMAs of 256 and 2048 bytes with their
interrupts, the verdict; faults 4 / 5 / 40 / 41 / 42 per port).

**PS11. P-tile Root Port: x16, hot plug, `int_status_o`, finite TX credits, byte parity (2026-12-01).** *x16 (Configuration Mode 0, EP/RP/BP, Tbl 10; Port Mode is the IP-level parameter: `ptile_port_mode`: `endpoint` / `root_port`, one role for every port: `gen_shell.py` refuses a differing `port<k>_ptile_port_mode`; x8 and 2x8 are Endpoint only, 4x4 Root Port only)*:
`rtl/ptile_rp_ref_x16` is the TWO-SEGMENT Root Port application around the single-segment `rtl/ptile_rp_ref`: RX slots of both segments are queued (rx ready low above 64 slots) and handed to the root port one per cycle; the root port's TX slots are queued, a TLP starts only when all its slots are queued and the slots follow in segment order (a TLP that
ends in segment 0 is followed by the next one's first slot in segment 1: PT-FR-03 / 04), valid only in ready cycles (3 cycles). `RpCore` already framed any mode (`Packer` / `Unpacker`); the checker's Completion buffer depth follows the port (1144 / 572 / 286). The run prints `PTILE: Root Port: ... n TX TLP(s) and m RX TLP(s) started in segment 1 (2 segments)`
(`expect_rp_hp`). *Finite TX credits*: `partner_credits` (the guide's Table 54 Endpoint credits of the port since PS12, a selectable small partner header 4 / 4, data 32 / 4 for the exhaustion runs), Completion infinite, returned `CREDIT_RTT` = 48 cycles after the link took a TLP (`[I]`); `tx_cdts_limit_o` reports the cumulative limits, `ptile_rp_ref` (`CRED = 1`) tracks them from the TDM stream and starts a TLP only when they cover it;
`+PTILE_FAULT=47` sends without credits and ends in PT-CR-05 (`credit_slack` is 0 now). *Hot plug* (`hot_plug_enabled`, Tbl 70: eight inputs including `sys_mrl_sensor_chged_i` and `sys_pre_det_chged_i`, which set MRL Sensor Changed / Presence Detect Changed; the R-tile has the states only): the Slot registers of `RpCfg` (`explicit_chg`), rules PT-HP-01 / PT-AE-01 `[I]` (an event that raises
`int_status_o` is serviced within 5000 cycles; faults 45 / 46). *`int_status_o`* (Tbl 62: legacy interrupts in Root Port mode, "the source ... is logged in the Root Port Interrupt Status registers") is driven: hot plug event, AER root error or the device's INTx. The error messages of the device (`R_ERR`) and INTx now terminate in the Root Port as on the R-tile
(`on_arrival`). *Byte parity* (`parity_enabled`, Tbl 52 / 56: one bit per byte of data, header and prefix; `rx_par_err_o` pulses with the injected RX corruption (PS12), `tx_par_err_o` pulses with a bad TX parity; the parity function is `[I]` the XOR of the byte): the shell drives the RX parity and reads the TX parity; the generated testbench derives the application's TX parity from its buses, checks the IP's RX parity and
`+PTILE_PAR_FAULT` (`+PTILE_PAR_FAULT_PORT=<k>`) flips one header parity bit: rule PT-PA-01. Samples `ptile_x16_rp`, `ptile_x16_rp_hp` (hot plug + parity), `ptile_4x4_hp`; fault runs `x16rp-*` and `port2-*` of `tools/ptile/faults.py`. PTM: the P-tile guide has none. Mixed roles: not allowed except in TLP Bypass (PS13).

**PS12. Parity source `rx_par_err_o`, per-port hot plug / AER faults, credits, the `[I]` constants (2026-12-01).** *`rx_par_err_o`* (Tbl 56: "Asserted for a single cycle to indicate that a parity error was detected in a TLP at the input of the RX buffer. This error is logged as an uncorrectable internal error in the VSEC registers. If this error occurs, you must reset the Hard IP because parity errors can leave the Hard IP in an unknown state"): `+PTILE_RX_PAR_FAULT` (`+PTILE_RX_PAR_FAULT_PORT=<k>`) corrupts one data bit of the first RX TLP with data after the byte parity bits were computed from the intact data, drives `rx_par_err_o` for that one cycle (`PtileCore::rx_data_seg`, the corruption is in the segment that carries the data) and the checker ends the run with PT-PA-02 (class M, `rules_gate.rs` negative); the generated testbench's own RX parity compare is off for this plusarg (the IP's check is the rule). Runs `x16rp-rx-parity` (single x16 Root Port with the parity ports) and `port1-rx-parity` / `port3-rx-parity` (the 4x4 Root Ports with hot plug and parity: `mp4x4hp`). The guide's register bits for the same events ("[8] RX Transaction Layer parity error reported by the IP core", "[7] TX Transaction Layer parity error", the VSEC error status) are not modelled (the VSEC registers are not served).
*Per-port faults*: `run_all.sh` `expect_fail <label> <rule> <port>` demands exactly one FAIL line naming the rule and `instance tb.dut.core_p<port>` and no `PCIE4: PASS (port <port>:` (the other ports may have passed already); `port<k>-hot-plug-unserviced` (45, PT-HP-01) and `port<k>-aer-unserviced` (46, PT-AE-01) run in each of the four Root Ports of `ptile_4x4_hp` (`faults.py`; the run prints the other ports' verdicts before the failing port's rule).
*TX credits*: `ptile_carc::rp::partner_credits` takes the link partner's credits from Table 54 "Credits Advertised by the P-tile PCIe Hard IP" (Scaled Flow Control disabled), the partner read as a P-tile Endpoint of the same port: core_x16 (Port 0) PH 127, PD 1456, NPH 127, NPD 392; core_x8 (Port 1) 127 / 760 / 127 / 196; core_x4 (Ports 2 / 3) 127 / 396 / 127 / 112; Completion credits infinite (Tbl 57: a Completion Header credit value of 0xFFF and Data 0xFFFF; Tbl 59 "In Endpoint mode, when Completion credits are infinite"). A tiny partner (header 4 / 4, data 32 / 4: defined here `[I]`) is selectable with `+PTILE_PARTNER_CREDITS=small`: the credit-exhaustion faults (47: PT-CR-05, `x16rp-tx-without-credits`, `port2-tx-without-credits`) and the pass run `xrp16-*-small-credits` use it, because the guide's sizes are never exhausted by a run. `CREDIT_RTT` = 48 cycles stays defined here `[I]` (Base 6.0 2.6.1 bounds the UpdateFC interval from above only: 30 us (-0%/+50%); the guide's flow control protocol error: 200 us).
*Byte parity function* (`byte_parity`): the P-tile guide (Tbl 56, the `tx_st_*_par_i` rows) gives the mapping ("Bit [0] corresponds to tx_st_data_i[7:0], bit [1] corresponds to tx_st_data_i[15:8], and so on") and that "By default, the PCIe Hard IP generates the parity for the TX data. Any parity bytes provided on these signals will not be used", but neither the word "even" nor "odd" nor a function; searches: `parity`, `even`, `odd`, `XOR`, `par_` over the whole text (the only other parity text is the register bits [8] / [7] above). The R-tile guide of the same IP family says "Parity generation is done via a 32:1 XOR (i.e. there is one parity bit for every 32 bits ...)" (683501 4.3.1.1 Tbl 56 / 58): an XOR-reduce of the covered bits, which is what the byte parity of the model computes per byte; the P-tile choice stays `[I]` by analogy (the XOR of the byte, the "even parity" bit). The R-tile's own constants (hot reset, PME_Turn_Off, PTM dialogue, TX credit sizes) and their search: `rtile-shell.md` RS18; the P-tile does not model PME_Turn_Off / hot reset (not read).

**PS13. TLP Bypass (2026-12-01; guide 3.3, Tbl 41).** The P-tile guide defines it as the R-tile's does (`rtile-shell.md` RS19: forwarded Configuration TLPs, TLPs sent as they are, the Lite configuration space behind the "User Avalon-MM interface" of 3.3.3, TLPBYPASS_ERR_EN / _STATUS at 0x104194 / 0x104190, Tbl 42 / 43 with the R-tile's bit layout, "In the TLP bypass mode, there is no restriction on the tag allocation since the P-Tile PCIe Hard IP does not do any tag management" 4.4.8,
`tl_cfg_*` "not valid in that mode" 4.10): modelled with the same pieces. Table 41: x16 UP | DN; x8x8 UP/UP, UP/DN, EP*/UP, UP/EP*, DN/DN; x4x4x4x4 UP/UP/UP/UP, DN/DN/DN/DN ("(*) TLP Bypass is not enabled in Endpoint mode"; TLP Bypass can be enabled per port, Tbl 85). `ptile_port_mode` `tl_bypass_upstream` / `tl_bypass_downstream` with `port<k>_ptile_port_mode`; the topologies of Table 41 except the two with an Endpoint port (**not modelled**: the Endpoint port next to a Bypass
port would need the inner endpoint engine on one port and the root complex model on the other with one foreign signature and the reconfiguration interface on both: `gen_shell.py` refuses EP/UP and UP/EP with that quote; DN/UP is not in Table 41 and is refused too). Port table (`ports.py`, `docs/ref/intel_ptile_ports.md` section "TLP Bypass"): the EP-only rows, the Root Port rows (`int_status_o`, `apps_pm_xmt_turnoff_i`, hot plug) and the "EP/RP" rows (`app_err_*`, the completion timeout interface: `P.NOT_BP`) are absent, `app_init_rst_i` ("RP/BP") is
present on Downstream ports, `rx_st_tlp_abort_o` ("bypass mode only") on both and tied 0, the Hard IP reconfiguration interface is core-driven. Shells: `ptile_carc::rp::RpCore` with `cfg.bp == 2` for Downstream (no Root Port configuration space, the Lite space, application requester ID as it is), `ptile_carc::up::PtileUpCore` for Upstream (the shared `ptile_carc::bp::RcModel`; the P-tile interface: TDM credit limits, ready latency, 1 or 2 segments); checker `CheckCfg::bp` and **PT-BP-01** `[I]`. Applications: `rtl/ptile_rp_ref` `BP = 1`, `rtl/ptile_up_ref`,
and `rtl/ptile_rp_ref_x16` (parameters `BP` / `UP`) on the x16 core. Samples `ptile_x16_bp_up` / `_dn`, `ptile_2x8_bp_ud`, `ptile_4x4_bp_up` / `_dn`; runs `bpx16u`, `bpx16d`, `bp2x8ud`, `bp4x4up`, `bp4x4dn`; faults `bp-up-cfg-write-not-completed`, `bp-mixed-port0-up-cfg-write-not-completed` (PT-BP-01), `bp-4x4-port3-dn-tx-without-credits` (PT-CR-05 in port 3). The gaps of RS19 apply (Appendix D filter, malformed TLP / `serr_out_o`, ECRC strip, the application's write-back of the capabilities).

## Gates

* `crates/ptile-axis/tests/rules_gate.rs`: rule IDs of the document = `RULES` = negative tests (counts printed), clean baseline in both modes,
  every negative fires its own rule, the gate fails on a blind checker.
* `tools/ptile/test.sh`: port table document freshness, generator output re-checked against the table with 14 mutations (dropped/changed/flipped
  ports, dropped/duplicated ties, swapped ports, header lists) caught, ptile-axis and ptile-carc tests, clippy -D warnings.
* `tools/ptile/run_all.sh`: `rtl/ptile_ref` (PIO + DMA requester + MSI/MSI-X/INTx, the register map of `rtl/pcie4_ref_ep`) under Carcilator with the
  host programs `pio_smoke`, `dma_e2e`, `msix_pba` on both modes, both paths, RX readyLatency 27 and 0, TX ready jitter, checker clean; fault runs
  (`tools/ptile/faults.py`) each end with their own rule ID.

## Status and known gaps (2026-11-29)

* `tools/ptile/run_all.sh` (x16 and x8, composed and fast, RX readyLatency 27 and 0, TX ready jitter): `pio_smoke`, `dma_e2e`, `msix_pba`, the interrupt / reset
  programs of `crates/ptile-carc/src/programs.rs` (`ptile_intx`, `ptile_flr`, `ptile_msix_vec`, `ptile_msi_off`, multi-vector `ptile_msi` on `ptile_x8_mv`) and
  `ptile_tag10` (10-bit tags T8 and T9, a PASID prefix on the write-back) PASS with `PTILE-CHK: PASS`; 15 fault / guard runs end with their own rule ID
  (PT-FR-12, PT-FR-07, PT-RD-01, PT-RD-02, PT-ID-03, PT-ID-02, PT-ID-01, PT-IN-01, PT-IN-02 x2, PT-IN-04, PT-FL-03, PT-ID-06, PT-FR-08) or the FLR guard.
* **Guest run (`tools/ptile/run_guest.sh x8`, `run_guest_matrix.sh`)**: the first guest run reported `timeout ... waiting for read completion tag 0x1a`. Cause
  (found with `+PTILE_TRACE`): the application of the P-tile guide pulses `flr_completed_pf_i` once, but `ptile_ref` held it while `flr_rcvd_pf_o` was high and
  the shell re-armed the inner core's FLR completion on every cycle of that hold, so `flr_rcvd_pf_o` never fell; QEMU's device reset (an FLR) was followed by
  the restore of the MSI-X table and a read, and the reference dropped every request that arrived while `flr_rcvd_pf_o` was high (`q_rp <= q_wp`). Fixed on both
  sides: the shell counts the first completion pulse of an FLR only and drops `flr_rcvd_pf_o` when the inner core has finished (rules PT-FL-03 one-cycle
  pulse, PT-FL-04 the output falls); the reference acts on the rising edge, flushes its queued TX TLPs and resets every register. The DSN
  capability (guide Tbl 99: `dsn_enabled`, `dsn_dw1`, `dsn_dw2`) is a static configuration. All nine modes of `tools/guest/run_rtl_drv_matrix.sh`
  (default, hold-link, qemu-late, msix, intx, flr, ext, big, combined) pass on x8 with the checker clean.
* 10-bit tags (guide 4.4.8): the bridge strips T9/T8 of a request (the inner tag is 8 bits; the guide forbids sharing the low 8 bits of 8- and 10-bit tags, so
  the low byte identifies the request) and restores them on its completions; `p0_10bits_tag_req_en_o[0]` follows Device Control 2 bit 12. Prefixes: accepted and
  counted, dropped (the inner link carries none). Rules PT-ID-05 (completion carries T9/T8), PT-ID-06 (T9/T8 only while the port is high).
* **SR-IOV (2026-11-29, PS7)**: `ptile_sriov`, `ptile_vf_flr` on `ptile_x8_sriov` (2 PFs, 4 + 2 VFs) and `ptile_x16_sriov` PASS composed and fast with `PTILE-CHK: PASS (56 rules at the time; 67 now)`; the function-aware reference `ptile_ref_sr` also passes `pio_smoke`, `dma_e2e`, `msix_pba`, `ptile_flr`, `ptile_intx`, `ptile_msix_vec` on the single-function x8 configuration; faults PT-VF-01, PT-VF-02, PT-FL-06, PT-FL-07 end with their rule. Open: PF INTx for PFs 1.. (`app_int_i[n>0]` is not forwarded), the VF error flags, 8 PFs / 2K VFs, the PF FLR taking its VFs along is the core's (no per-VF notification).
* **Bifurcation and CII (2026-11-29, PS8, PS9)**: `tools/ptile/run_all.sh` runs `2x8` (a host program per port, traffic on every port, composed and fast, TX jitter, RX readyLatency 0) with `PTILE-CHK: PASS (port <k>: ...)` for every port, and `4x4` as four Root Ports (PS10: `rtl/ptile_rp_ref` on every port, 74 checks each, `PCIE4: PASS (port <k>: rp_ref: 74 checks, 0 error(s); device: 5 PIO reads, 18 PIO writes, 8 DMA reads, 9 DMA writes, 2 interrupt(s))`, composed and fast, TX jitter and RX readyLatency 0); per-port fault runs end in the checker of the port that has the fault; `ptile_cii` and the SR-IOV programs on the CII configuration PASS; PT-CI-04 / PT-CI-05 fault runs. The RX flow control interface, hot plug, PRS, hard-IP reconfiguration (VF configuration reads through it) are not modelled. The LTSSM output is coarse. Link-up is
  reported 128 cycles after the inner link (an `[I]` choice).
* `ptile_ref` waits 48 cycles (a tl_cfg sweep and a half) before it looks at the MSI/MSI-X enable and mask bits, because `tl_cfg` is time-multiplexed; its
  MSI vector is `IRQ_CTRL[23:16]`.
* **Root Port mode (PS10)**: 67 rules (`PT-RP-01..03` added, negatives in `crates/ptile-axis/tests/rules_gate.rs`); the five Root Port fault runs (`tools/ptile/faults.py`: PT-ID-03 on port 2, PT-ID-02 on port 3, PT-RP-01 on port 1, PT-RP-02 on port 0, PT-RP-03 on port 2) each end in the checker of the port with the fault. Gaps: hot plug (`sys_*`), `int_status_o` (tied 0), PME_Turn_Off / `app_init_rst_i` (not read), the credit limits the application sees are infinite `[I]`, the Root Port's own configuration space is a Type 1 header with a PCI Express capability only (no AER, no link control side effects: Retrain / Disable are accepted and ignored), MSI-X and legacy interrupts from the device are not modelled (its interrupt is a memory write), one device (function 0) behind each port (TLP Bypass: PS13).
* The R-tile shell is in `rtile-shell.md`; the inner half is shared (`ptile_carc::bridge`). The R-tile Root Port mode (`rtile-shell.md` RS11) reuses this shell's `rp` module (device, Root Port configuration space, tunnel). The P-tile's Configuration Mode 0 (x16: EP/RP/BP) is a Root Port too since 2026-12-01 (PS11).

* **2026-11-30 (shared pieces with the R-tile, `rtile-shell.md` RS13 / RS14)**: `ptile_ref_sr` now has contexts `V0..V7` (8 PFs, 248 VFs; the P-tile's `gen_shell.py` accepts `pf_count` up to 8 and, since 2026-12-01, up to 2048 VFs: 16-bit function offsets, `rtile-shell.md` RS16), `ptile_sriov_scale` and `ptile_intx_pf` run on the shared bridge; `ptile_rp_ref` has the R-tile's AER / hot plug steps behind parameters (off for the P-tile);
  `RpCfg` has the Slot, AER and Root Error registers, `RpDevice` the `R_ERR` / `R_INTX` registers. Done since (PS11): Configuration Mode 0 as a Root Port, hot plug, `int_status_o`, finite TX credits, byte parity; PTM is not in the P-tile guide.
