# Downward speed changes and link width negotiation (opt-in)

Status: implemented, every option default OFF (sections 1 and 2: downward speed change and width negotiation; sections 3 to 7: the second batch, speed changes through the PCI Express capability, autonomous changes, Recovery.Speed with electrical idle and its fallback, lane reversal and x12). With them off the engine runs the C-exact path: `oracle/g3.sh` on usercode,
usercodeGen2/3/6/7, usercodeDynRate, usercodeRetrain, usercodeGen6Degrade and `oracle/gen8.sh` are unchanged.

The rules below were first written without the PCIe Base Specification and are marked **[recall]** (from memory of Base 5.0/6.0)
or **[defined here]** (the model's own definition). The specification has since been read against every rule: section 8
("Specification audit, 2026-11") gives the clause, the verdict and the corrections for each rule ID, and supersedes the
[recall] / [defined here] markers wherever it says otherwise. Clause numbers are those of PCI Express Base Specification
Revision 6.0 (Non-Flit and Flit Mode); the licensed text is not reproduced.

Enabling (the engine selectors live in `crates/pcievhost/src/link_opts.rs`, outside `consts.rs`):

| option | engine selector (`configure_pcie`) | `CoreCfg` / shell |
|---|---|---|
| downward speed change | `CONFIG_TL_ALLOW_DOWNSHIFT` = 203 | `allow_downshift`, param `ALLOW_DOWNSHIFT`, `+PCIE4_ALLOW_DOWNSHIFT=1` |
| width negotiation | `CONFIG_TL_NEGOTIATE_WIDTH` = 204 | `negotiate_width`, `rc_link_width`, `lane_fail`; params `NEGOTIATE_WIDTH`, `RC_LINK_WIDTH`, `LANE_FAIL`; `+PCIE4_NEGOTIATE_WIDTH=1 +PCIE4_RC_WIDTH=<n> +PCIE4_LANE_FAIL=<hex>` |

## 1. Downward speed change

Before: `Host::change_rate`/`Core::request_rate_change` to a lower rate walked Recovery and the status ports showed the new rate,
but the engine kept the coding it had: after Gen3+ -> Gen1/2 the link still ran 128b/130b, and after Gen6+ -> Gen5 and below it
was still in flit mode (nothing but the Gen6/7/8 `CONFIG_DATA_RATE` arms ever sets `flit_mode_enable`, nothing clears it).

Rules, in the order Recovery applies them (`Engine::recovery`, `Engine::downshift_commit` in `ltssm.rs`):

| # | Rule | Source |
|---|---|---|
| D1 | A speed change is requested by both ends advertising the target in the TS data-rate symbol in Recovery.RcvrLock/RcvrCfg; the committed rate is the lower of the local target and the rate the partner advertised (the existing `negotiate_rate`). A change is "down" when the committed rate is below the rate the link entered Recovery at. | **[recall]** that a speed change goes through Recovery and the rate is the highest both support; the symmetric request by both ends is **[defined here]** (as `ltssm_change_rate` already is) |
| D2 | A downshift is the same path as an upward change (RcvrLock, RcvrCfg, Recovery.Speed, Recovery.Idle, L0): `cfg_ltssm_state` leaves L0 and returns, `cfg_current_speed` and the symbol ratio follow at Recovery.Speed. | **[recall]** (Recovery is the only way to change speed) |
| D3 | Encoding follows the rate: 8b/10b at 2.5 and 5 GT/s, 128b/130b at 8, 16 and 32 GT/s. A committed rate below Gen3 therefore switches the engine's coding from 128b/130b back to 8b/10b (`commit_data_rate`), at the same point of Recovery on both ends. | **[recall]** |
| D4 | Equalization is run only for a committed Gen3+ rate (including a downshift Gen5 -> Gen4: the four phases run again at the lower rate). A target of Gen1/2 runs none. | the "no EQ at 2.5/5" half is **[recall]**; re-running the four phases on every entry to a Gen3+ rate (the specification only requires an equalization when the rate has not been equalized before) is **[defined here]**, it is what the upward path already did |
| D5 | **Leaving flit mode.** Flit mode is a property of the rate in this model: committed rate below Gen6 clears `flit_mode_enable` (framing back to STP/END TLPs, DLLPs) and the flit-negotiated flag, and with the SI sublayer on returns it to 2-level signalling. | **[defined here]**. As I recall the specification negotiates Flit Mode once, in Configuration, and it then applies at every rate of 8 GT/s and above until the link goes down; a flit-mode link does not leave flit mode on a speed change. The model's Gen6/7/8 are the flit rates and Gen3-5 non-flit, so "Gen6+ -> Gen5 leaves flit" is this model's definition, needed because the engine has no flit mode at Gen3-5 |
| D6 | Below Gen3 the per-direction precoding commit made by the last equalization (TX precode, RX de-precode) is cleared. | **[defined here]** (precoding exists only where equalization ran) |
| D7 | **8b/10b resynchronisation.** The 8b/10b scrambler (a 16-bit LFSR, reset by every COM) does not run while the link is in 128b/130b and the two ends freeze it at slightly different points. After the switch both ends run the TS2 handshake of Recovery.RcvrCfg again in the new coding (>= 8 TS2 received, >= 16 sent), whose COMs reset both LFSRs together, before Recovery.Idle's scrambled idle data. Without it every TLP after a Gen3 -> Gen2 / Gen4 -> Gen1 change is garbled ("Tlp header/frame length mismatch", NAK storm). | **[defined here]**. The specification does this differently: Recovery.Speed puts the link in electrical idle after EIOS (>= 800 ns), changes rate, and re-enters Recovery.RcvrLock at the new rate with a fresh TS1 stream, whose COM resets the scrambler. The model has no electrical-idle step in Recovery.Speed (it never had one upward), so the handshake is repeated instead |
| D8 | The skip ordered set interval the root complex configured for Gen3+ (`CONFIG_ENABLE_SKIPS` 20000 symbol times) is kept after a downshift to 8b/10b. | **[defined here]** (the 8b/10b interval of 1180-1538 symbols is not modelled) |
| D9 | A change to the same rate is a retrain, an upward change is unchanged: the option is a strict no-op unless the committed rate is below the entry rate (tested: identical engine state with the option on and off for upward changes). | **[defined here]** |
| D10 | Not modelled: retimers, equalization redo requests, a failed RcvrLock at the *previous* rate (the existing watchdog to Detect is all there is). Modelled since the first batch, as options: Link Control 2 / Link Control writes as the trigger (section 3), autonomous speed and width changes (section 4), the speed_change bit, EIOS/electrical idle of Recovery.Speed and the fall back to the previous rate when RcvrLock fails at the new one (section 5). Link Status' current speed and negotiated width are updated after every training and retrain (section 3, S5). | |

Without the option `Host::change_rate` and `Core::request_rate_change` refuse a lower target (an error naming the option), as
the engine only supported upward changes.

Tests: `crates/pcievhost-scenarios/tests/link_opts.rs` (two engines back to back: coding, observed rate and precoding of both
ends after every change, the same with the option off as negative control, upward changes identical on/off) and
`crates/pcie4-carc/tests/diff_paths.rs` (`downshift_*`: Gen4 -> Gen1, Gen6 -> Gen3, Gen3 -> Gen2 -> Gen4, a chain Gen8 -> Gen1
one generation at a time, Gen6 -> Gen2 -> ..., through the `retrain_seq` host program: BAR0 traffic written and read back,
every byte checked, before and after each change; `cfg_current_speed` in L0 and the engine's coding at the end).

## 2. Link width negotiation

Before: the Configuration state's width came from a ladder over the lanes Polling had seen, but `LinkState()` hands Configuration
an `active_lanes` of 0 (a C bug the port reproduces), so it checked lane 0 only; the data path always striped over the port's
lane count and `cfg_negotiated_width` reported it. `CONFIG_GEN6_LANE_FAIL` only changed a number printed at Gen6+ ("the physical
PHY stays fixed-width").

Rules (`Engine::configuration`, `send_ts_internal`, `codec::decode`):

| # | Rule | Source |
|---|---|---|
| W1 | Configuration.Linkwidth.Start/Accept: the link is formed from the lanes that received TS2s in Polling.Configuration; a port narrower than the other (x16 against x4) trains on the narrower's lanes, a downstream port may select any valid width up to its maximum that the lanes support. | **[recall]** |
| W2 | Valid widths are x16, x8, x4, x2, x1 and the width is the widest valid one that fits the lowest contiguous usable lanes counted from lane 0 and the port's own maximum (`link_opts::negotiated_width`). x12 (a valid specification width) joins the ladder under `CONFIG_TL_X12` (`negotiated_width_x12`, section 6); without it x12 is left out. | the ladder is **[recall]**; x12 omitted without the option is **[defined here]** |
| W3 | Both ends take the decision from what is on the wire (the lanes on which they received TS2s), so they agree without a side channel. The specification has the downstream port decide and the upstream port follow the lane numbers it is sent; the model has no such asymmetry. | **[defined here]** |
| W4 | A failed lane (`CONFIG_GEN6_LANE_FAIL`, `CoreCfg::lane_fail`) drives nothing in training sequences (the partner sees no TS there) and its receive side is ignored, at every rate and from Detect on (the knob used to act only at Gen6+ Recovery, as a printed number). Lane 0 cannot fail (`validate` refuses it). | **[defined here]**; lane reversal (the partner's lane 0 arriving on the highest lane) is the separate option of section 6, not a failed lane 0 |
| W5 | At the end of Configuration (after Configuration.Idle) each end sets the width of its data path to the negotiated lanes (every later TX/RX stripe, scrambler lane, flit column uses it) and puts the other lanes in electrical idle. The status observer (`cfg_negotiated_width`) reports it from L0 on. | **[defined here]** |
| W6 | Detect restores the full port width, so a hot reset or a retrain through Detect negotiates again from scratch. Recovery never changes the width; a lane failure after Configuration is not acted on. A width change of a link that is up (narrower, or wider again) is `Engine::ltssm_change_width` (section 4, A5); nothing starts one on a lane failure. | **[defined here]** |
| W7 | The Gen6 degrade policy still runs at Gen6+ (its print and `get_gen6_nego_width`), now reporting at most the real width. | **[defined here]** |
| W8 | Model artifact fixed under the option: the decoder's training-sequence tracking kept the symbol of the *last* lane it decoded as "lane 0's last symbol" (`codec.c`, `last_lane0_sym`). With a partner that drives fewer lanes the empty lanes hide the COM that starts a TS and no TS is ever recognised (the wider end never leaves Polling.Active). The option makes it lane 0's symbol; unset, the C behaviour is unchanged. | **[defined here]** (a model bug, not a specification matter) |

Shell: `rc_link_width` is the root complex's own port width (the host engine's `Params::link_width`), `CoreCfg::negotiated_width`
is the same rule applied analytically for the fast path (its `FastLink` lanes, default link-up time, `cfg_negotiated_width`) and
for the seeded Link Status register, so both paths report the same width. `rc_link_width` and `lane_fail` require
`negotiate_width` (`validate`).

Tests: `crates/pcievhost-scenarios/tests/link_opts.rs` (`the_link_negotiates_the_width_both_ends_can_run`: nine width/failed-lane
combinations at Gen1, Gen3 and Gen6, both engines agree, observer and data-path width equal the expectation; the option-off
control keeps the configured width) and `diff_paths.rs` (`width_is_negotiated_from_the_lanes_both_ends_can_run`: x16 with the
partner at x4, x8 with lanes 4-7 failed, x16 against x1, a single failed lane, on both paths, with `pio_smoke` traffic checked
and a transit-time measurement proving the data path really stripes over the negotiated lanes: ceil(wire bytes / lanes) + 1
engine clocks; `gen6_degrade_shows_in_cfg_negotiated_width`: the Gen6 degrade-style mask at Gen6/7/8).

## 3. Speed changes through the PCI Express capability, and Link Status

Before: the application asked for a speed change through `Host::change_rate` only, and the capability's Link Status current speed
and negotiated width were seeded once from the IP configuration and never changed by a training or a retrain. Enabling: nothing
(this part needs no engine option: the shell core acts on the configuration registers the host writes). Engine side: the registers
live in the endpoint engine's configuration space; `LtssmObs` (outside the engine's task) carries what the registers need.

| # | Rule | Source |
|---|---|---|
| S1 | Software starts a speed change by writing the Target Link Speed field (Link Control 2 bits 3:0) and then 1 to the Retrain Link bit (Link Control bit 5) of the port's PCI Express capability; the link retrains through Recovery toward the target when both ends support it. `Host::retrain_via_config(target)` does the two configuration writes (byte enables of the low half only), and waits for both engines to be back at L0. | **[recall]** (register names, fields and bit positions from PCIe Base 5.0/6.0; not re-checked) |
| S2 | The model's root complex has no configuration space, so the endpoint's capability stands for the link's registers (Retrain Link and the autonomous-change controls are Downstream Port registers in the specification). | **[defined here]** |
| S3 | Retrain Link reads 0: the endpoint program clears it as soon as it sees it (between engine clocks, never while the LTSSM is out of L0) and hands the Target Link Speed to the core (`EpMail::cfg_retrain`), which starts the change on both engines (`Core::request_rate_change`). | reads-0 is **[recall]**; the handshake **[defined here]** |
| S4 | The target is capped at the speed of the endpoint's Link Capabilities (`CoreCfg::link_gen`); 0 keeps the current speed; a target below the current speed retrains at the current speed unless `allow_downshift` is on. The root complex's own `rc_link_gen` is a capability of the initial training only (as for `Host::change_rate`). | **[defined here]** (the specification leaves a target the port cannot reach to the implementation) |
| S5 | **Link Status after every training and retrain.** At L0, `sync_link_status` (`cfgspace.rs`, run every engine clock by the endpoint program, a write only when something changed) puts the current link speed (bits 3:0, the generation number 1..8: the specification encodes 2.5 to 64 GT/s only) and the negotiated width (bits 9:4, the lane count) into Link Status; Link Training (bit 11) is set while the LTSSM is out of L0 after link-up and the speed/width fields are left alone then; DLL Link Active (bit 13) stays set through a retrain, as the status port `user_lnk_up` does. | the fields **[recall]**; generation numbers above 5 and "bit 11 only after link-up" **[defined here]** |
| S6 | Link Bandwidth Management Status (bit 14) is set at the completion of a retrain started by Retrain Link (the core marks it) and by a change made to correct unreliable operation (the fallback after a failed RcvrLock, section 5); Link Autonomous Bandwidth Status (bit 15) by a change indicated as autonomous (section 4), and by that alone: the two bits are complementary. Both are write-1-to-clear: a masked configuration write of 1 clears the bit, of 0 leaves it, a write never sets it (`mem.rs` `write_config_space_w1c`, unit test `config_space_write_one_to_clear_bits`; unmarked words behave as in the C). | **[recall]**: RW1C and the causes as the base specification words them. Checked against the text of the two descriptions quoted in a public mailing-list message (Lukas Wunner, linux-pci, 2020-02, citing the 4.0 base specification 7.8.8): LABS "autonomously changed Link speed or width ... for reasons other than to attempt to correct unreliable Link operation", LBMS "changed Link speed or width to attempt to correct unreliable Link operation, either through an LTSSM timeout or a higher level process"; the Retrain Link cause of LBMS is from memory, the page elides it |
| S7 | Link Status 2 (the upper half of Link Control 2): Equalization Complete and Phases 1 to 3 Successful (bits 1 to 4, together) once Recovery.Equalization ran at a Gen3+ rate since the link last came up from Detect; Retimer Presence Detected / Two Retimers (bits 6 and 7) from the engine's retimer latch (`Engine::get_link_status2`, qualified by Link Capabilities 2). Current De-emphasis Level (bit 0) and the per-rate equalization registers of 16 GT/s and above are not modelled: one group of bits stands for every Gen3+ rate. | positions **[recall]**; the single group **[defined here]** |
| S8 | Fast path: the registers keep the seeded values (it has no LTSSM); `retrain_via_config` is refused there ("needs the composed path"). | **[defined here]** |

Not changed: a retrain needs an idle link (the engines do not serve the application while they retrain); the hold-off of
configuration writes during a retrain is not modelled.

Tests: `crates/pcie4-carc/tests/diff_paths.rs` (`link_status_registers_report_the_trained_link`: both paths, Gen1 to Gen4,
x1 to x16 and x12, the status ports agree; `a_retrain_started_through_link_control_updates_link_status`: Gen1 -> 3 -> 2 -> 3 ->
8 (capped) -> 1 through the `retrain_cfg` program, Link Status speed/width/bits and Link Status 2 at every stage, the RW1C
clear, a downward target without the option, the fast-path refusal), `crates/pcievhost/src/mem.rs` (RW1C).

## 4. Autonomous speed and width changes (`CONFIG_TL_AUTONOMOUS` = 208, `CoreCfg::autonomous`, `+PCIE4_AUTONOMOUS=1`)

| # | Rule | Source |
|---|---|---|
| A1 | The endpoint may ask for a speed change (`Engine::ltssm_autonomous_change`, `Core::request_autonomous_change`) or a width change (`ltssm_autonomous_width`, `request_autonomous_width`) on its own account. The option's value is the byte offset of the PCI Express capability in the engine's configuration space (the shell passes 0x60); the engine reads it. | **[defined here]** |
| A2 | Hardware Autonomous Speed Disable (Link Control 2 bit 5) refuses the speed request, Hardware Autonomous Width Disable (Link Control bit 9) the width request; a refusal changes nothing and returns false / an error (the core checks before the engines start, the engine checks again). | the bits' meaning and positions **[recall]** |
| A3 | A speed change this end asked for sets the Autonomous Change bit (symbol 4 bit 6, `TS_DATA_RATE_CHANGE_AUTO`) in its Recovery training sequences; the partner records it. | **[recall]** (the bit exists in the TS data-rate symbol; I do not remember it being used for more) |
| A4 | When the rate (or width) changed and either end flagged the change autonomous, `LtssmObs::bw_events` carries Link Autonomous Bandwidth Status (only) on both ends; the endpoint program writes it into Link Status (rule S6). A change the root complex asked for raises no autonomous event (it raises Link Bandwidth Management through Retrain Link, S6). | **[recall]**: LABS "must be set if the Physical Layer reports a speed or width change was initiated by the Downstream component that was indicated as an autonomous change" (quoted in the message cited at S6); that a change not so indicated sets LBMS instead is from memory; the single register set (the endpoint's) is **[defined here]** |
| A5 | **Width change** (`Engine::ltssm_change_width(width, autonomous)`, `Host::change_width`; needs `CONFIG_TL_NEGOTIATE_WIDTH`): L0 -> Recovery (at the rate the link runs at) -> Configuration -> L0. Both ends are given the same width and negotiate at most that many lanes (`LtssmState::width_cap`); the lanes outside it go to electrical idle at the end of Configuration (W5); calling it again with a larger width widens the link up to the ports' (up-configuration, by the same path; the port's full lane count drives again for the re-negotiation). Recovery does not run its Recovery.Idle for a width change (Recovery.RcvrCfg leads straight to Configuration, as in the specification; the idle exit waits for idle data the partner may already have stopped sending, which hung a widening after a fallback), and Configuration keeps the rate (`obs_l0` shows the running rate, not the Gen1 of an initial training). | the path is **[recall]** (a width change goes Recovery -> Configuration); both ends told the same width **[defined here]** |

Not modelled: the endpoint changing speed or width by itself for a reason (nothing in the model asks); a speed change that is
not reciprocated by the root complex program (the harness starts both halves, as for `Host::change_rate`).

Tests: `crates/pcievhost-scenarios/tests/link_opts2.rs` (`an_autonomous_speed_change_sets_the_bandwidth_events`,
`an_autonomous_width_change_narrows_and_widens_the_link`: events on both ends for the autonomous change and none for the requested
one, refusals by both disable bits and with the option off, traffic at every step) and `diff_paths.rs`
(`an_autonomous_speed_change_shows_in_link_status`, `an_autonomous_width_change_shows_in_link_status_and_the_status_ports`: the same
through the shell, Link Status bits 14/15, `cfg_negotiated_width` x8 -> x4).

## 5. Recovery.Speed: EIOS, electrical idle, the new rate's training, and the fallback (`CONFIG_TL_SPEED_EI` = 207, `CoreCfg::speed_ei`, `+PCIE4_SPEED_EI=1`)

Before: a speed change had no electrical-idle step ("the model has no electrical-idle step in Recovery.Speed, it never had one
upward", D7) and nothing could fail. Under the option (both engines):

| # | Rule | Source |
|---|---|---|
| R1 | After Recovery.RcvrCfg of a speed change (both ends decide from the rate the partner advertises in its training sequences, D1) the TS2s carry the Speed Change bit (symbol 4 bit 7); RcvrCfg ends when 8 TS2 were received and 16 sent, or when the partner's EIOS arrives after 8 TS2 (the partner was first to leave and its TS2 stream has stopped). | the Speed Change bit **[recall]**; the early exit **[defined here]** |
| R2 | Recovery.Speed: an EIOS sequence (two EIOSs at 5.0 GT/s, one otherwise: `send_eiosq`'s rule), then every lane in electrical idle for at least 800 ns of the rate being left, counted in symbol times (`link_opts::speed_ei_ticks`: 200 at Gen1, 400, 800, 1600, 3200, 6400, 12800, 25600 at Gen8). | EIOS counts and the 800 ns minimum **[recall]**; the symbol time (10 bits at 8b/10b, 8 bits above, the 130/128 of the coding ignored) **[defined here]** |
| R3 | The switch (observed rate; below Gen3 also the 128b/130b -> 8b/10b coding, flit exit and the precoding commit, i.e. what `downshift_commit` does without its resynchronising TS2 handshake) happens in the middle of the idle time, when both ends are silent, so it needs no alignment tighter than half the idle time. The 8b/10b scrambler is resynchronised by the COMs of the new RcvrLock's TS1s, which is what D7's handshake stood in for. | **[defined here]** |
| R4 | Recovery.RcvrLock at the new rate: TS1s at the new rate until 8 TS1 or TS2 are received; bounded by `SPEED_LOCK_TIMEOUT` = 4096 engine clocks (the specification's 24 ms timeouts are out of reach of a symbol-clocked model; the bound keeps a failure test short). Then RcvrCfg (8 TS2 received, 16 sent), Recovery.Equalization at a Gen3+ rate with the existing rules (D4, coding switch after it for a Gen3+ target), Recovery.Idle. | the structure **[recall]**; the bound **[defined here]** |
| R5 | **Fallback.** A lock that does not complete returns both ends to the previous rate: EIOS, electrical idle again, the old rate (a Gen3+ old rate re-commits its coding through the equalization that follows, as for any retrain at that rate), RcvrLock and RcvrCfg at the old rate. `LtssmObs::speed_fallbacks` counts it, Link Bandwidth Management Status is raised (S6; a reliability-motivated change, not an autonomous one), and `recovery` returns the old rate to the rest of the state; `ltssm_change_rate` then records the rate the link is at as the committed rate (`ltssm_committed_rate`, which `ltssm_retrain`, the L1 exit, `send_eiosq` and `ltssm_change_width` read), not the target that failed, and the data-rate configuration the application set for the target goes back to the previous rate. | **[recall]** (a speed change whose new-rate lock fails goes back to the rate it came from); EIOS/idle/retrain steps **[defined here]** |
| R6 | **Fault injection** `CONFIG_TL_FAIL_RATE` = 209 (value: a generation 1..8; `CoreCfg::speed_fail_rate`, `+PCIE4_SPEED_FAIL=<gen>`, endpoint only): when a speed change commits that generation this end drives nothing and ignores its receiver in the new rate's RcvrLock, so the partner sees no TS either. Lane 0 cannot be failed with `CONFIG_GEN6_LANE_FAIL` (the lock looks at lane 0), hence a knob that fails the rate. Both ends time out at the same clock and fall back together; asymmetric failures (one direction only) are not modelled. | **[defined here]** |
| R7 | Without the option nothing above exists (`speed_ei` off: Recovery is byte-identical to the first batch), `allow_downshift` still decides whether a downward change switches the coding back; with both on the coding switch moves from after RcvrCfg (D7) to the idle (R3). | **[defined here]** |

Not modelled: a failed lock at the *previous* rate after the fallback (the existing watchdog to Detect only), Recovery.Speed
entered from other states (L0s/L1 exit directed speed changes), the equalization-redo requests of the specification.

Tests: `link_opts2.rs` (`recovery_speed_holds_electrical_idle_and_keeps_the_matrix`: the downshift matrix of section 1 plus upward
changes with the option on, both ends agreeing, traffic byte-exact after every change, and the pins show electrical idle of at least
the 800 ns minimum of the rate left at every change and none without the option;
`the_electrical_idle_minimum_is_800_ns_of_the_rate_left`; `a_failed_lock_at_the_new_rate_falls_back_to_the_previous_one`: Gen1 -> 3
failing at the endpoint, Gen3 -> 4 at the root complex, Gen2 -> 4, Gen4 -> 2 (coding restored to 128b/130b), Gen6 -> 3 (flit mode
restored), each followed by a good change; two EIOS sequences, one fallback counted, the Bandwidth Management event raised, traffic
byte-exact; `no_fallback_without_a_failure`; `after_a_fallback_a_retrain_and_width_changes_stay_at_the_rate_the_link_is_at`: after a fallback a plain retrain
and width changes keep the rate, start no further speed change and fall back no further, which fails without the committed-rate rule of R5) and `diff_paths.rs` (`a_failed_lock_after_a_retrain_through_link_control_falls_back`:
the whole chain through the shell, Link Status shows the old speed).

## 6. Lane reversal (`CONFIG_TL_LANE_REVERSAL` = 205, `CoreCfg::lane_reversal`, `+PCIE4_LANE_REVERSAL=1`) and x12 (`CONFIG_TL_X12` = 206, `CoreCfg::x12`, `+PCIE4_X12=1`)

Both need `CONFIG_TL_NEGOTIATE_WIDTH`.

| # | Rule | Source |
|---|---|---|
| L1 | Lane reversal: when the partner's lane 0 arrives on this port's highest lane of the negotiated width (the board crosses the lanes), the port numbers its lanes in reverse (logical lane k = physical lane N-1-k). | **[recall]** (optional for either port in Configuration.Lanenum.Wait/Accept) |
| L2 | Only the upstream port (node != 0; node 0 is the downstream port of the bench) finds and performs the reversal: in Lanenum.Wait it reflects the lane numbers it receives (lane j sends the number received on lane j, its own index until the downstream port's numbers arrive), so the downstream port's lane i sees number i; the downstream port never reverses. Crossed wires with an upstream port that lacks the option never converge: both ends leave Configuration only by expired watchdogs (counted by `LtssmObs::watchdog_timeouts`) and the programs never get a link that carries traffic. | the reflection is **[recall]** (the upstream port echoes the lane numbers of the downstream port); only-upstream **[defined here]** |
| L3 | At the start of Lanenum.Accept the upstream port, if the numbers received are exactly N-1-j on lane j, installs the reversal in the wrapper (`link_opts::LANE_REVERSE` = 211, width N): the model's lane l (< N) is physical lane N-1-l on the pins in and out and in the electrical-idle bits, so symbols, per-lane scrambler seeds, lane numbers and flit columns all run in logical order, on both directions. A permutation that is neither the identity nor the full reversal is not accepted. Detect clears it. | **[defined here]** (the specification allows only the reversal of the whole width) |
| L4 | With reversal either end may find the other already in Configuration.Complete while it is still in Lanenum.Accept (the reflecting port leaves Lanenum.Wait as soon as the numbers are valid, the other when its own numbers are accepted): under the option Lanenum.Accept also ends when two TS2s are received (the specification's exit of Lanenum.Accept is the receipt of TS2s; the model's loop counts TS1s only, and without this the lagging end waits for the 20000-iteration watchdog, which the test counts: `LtssmObs::watchdog_timeouts`). | **[recall]** TS2 exit; the TS1-count loop **[C-exact]**, the extra exit **[defined here]** |
| L5 | The reversal is over the negotiated width, so an x4 link on an x16 port reverses its four lanes. Reversal together with failed lanes is not modelled (the usable-lane mask is taken from Polling, before the reversal is known). | **[defined here]** |
| X1 | x12 joins the width ladder under `CONFIG_TL_X12`: x16, x12, x8, x4, x2, x1 (`link_opts::negotiated_width_x12`; ports may be 12 lanes wide, a x16 port against a x12 one settles at x12, a x12 port that lost its upper lanes at x8). | **[recall]** (x12 is a valid link width of the base specification) |
| X2 | Not at flit rates: a flit does not divide into 12 lanes. The engine decides the width in Configuration at the rate it was trained to reach (x12 falls to x8 when that is Gen6 or above); the shell refuses `x12` with `link_gen` or `rc_link_gen` of 6 or more (both ends must decide alike before they know the rate). | **[defined here]** |
| X3 | `cfg_negotiated_width` has code 5 for x12 (PG213's 3-bit port has 0..4 for x1..x16); Link Status shows 12; the fast path agrees (`CoreCfg::negotiated_width`, `width_code_of`). | **[defined here]** |
| W9 | **Known limitation of the width options at 8b/10b with a long skip interval** (not new, found while testing x12 and reversed links). The 8b/10b scrambler advances per lane of a row; the wider end counted rows of its full width until Configuration narrowed it, so after a narrowing the two ends' scramblers stay out of step until the next COM (a SKP ordered set), which with the 20000-symbol interval the Gen3+ runs configure is a long time. Gen1/Gen2 runs keep the default skip interval and are unaffected, and 128b/130b reseeds its scramblers at every packet. The tests of this file keep the default interval at 8b/10b. | **[defined here]** (a model artifact) |

Tests: `link_opts2.rs` (`lanes_reversed_at_x4_x8_x16_still_carry_traffic`: Gen1 and Gen3, crossed wires over the width, memory writes in
both directions byte-exact, the upstream port reversed and the downstream not, no watchdog; `a_reversed_narrow_link_in_a_wide_port`;
`reversal_is_detected_not_assumed`: straight wires with the option on change nothing, crossed wires without support do not train;
`x12_is_a_width_when_enabled`; `a_wide_port_with_a_narrower_partner_carries_traffic_both_ways`; `the_ladder_with_x12`) and `diff_paths.rs`
(`reversed_lanes_carry_the_program_traffic`: through the shell, same program result and link-up time as straight lanes;
`x12_links`: both paths, status ports and Link Status, validation).

## 7. Summary of the engine selectors (all in `link_opts.rs`, none in `consts.rs`)

| selector | value | option |
|---|---|---|
| `CONFIG_TL_ALLOW_DOWNSHIFT` | 203 | section 1 |
| `CONFIG_TL_NEGOTIATE_WIDTH` | 204 | section 2 |
| `CONFIG_TL_LANE_REVERSAL` | 205 | section 6 |
| `CONFIG_TL_X12` | 206 | section 6 |
| `CONFIG_TL_SPEED_EI` | 207 | section 5 |
| `CONFIG_TL_AUTONOMOUS` | 208 (value: PCI Express capability offset) | section 4 |
| `CONFIG_TL_FAIL_RATE` | 209 (value: generation) | section 5, R6 |
| wrapper register `LANE_REVERSE` | 211 | section 6, L3 |

The G3 oracle, `oracle/gen8.sh` and every existing test run unchanged with all of them off.

## 8. Specification audit, 2026-11 (PCI Express Base Specification 6.0)

Verdicts: **confirmed** (the clause says this), **corrected** (the behaviour differed and was fixed, with a test), **model
definition** (the model deliberately differs or simplifies; the clause is given so that the deviation is explicit, and every
such deviation is outside the C-exact default path or is a limit of the engine), **not modelled**.

### Corrections made

1. **R2/R5 fallback idle time (`CONFIG_TL_SPEED_EI`).** Recovery.Speed idles "at least 800 ns on a successful speed negotiation
   (successful_speed_negotiation = 1b) or at least 6 us on an unsuccessful speed negotiation" (4.2.7.4.3). `successful_speed_negotiation`
   is reset on every entry to Recovery.RcvrLock and set by a completed RcvrCfg (4.2.7.4.1), so the entry to Recovery.Speed after a failed
   RcvrLock at the new rate is an unsuccessful one: the fallback now idles at least `SPEED_EI_MIN_FALLBACK_NS` = 6000 ns. The EIOS sequence
   (one EIOS, two at 5.0 GT/s, 4.2.5.3) and the idle time of the fallback are those of the rate being left, which is the failed new rate (they
   were those of the rate the change started from). Tests: `a_failed_lock_at_the_new_rate_falls_back_to_the_previous_one` (longest idle at least
   6 us of the failed rate), `the_electrical_idle_minimum_is_800_ns_of_the_rate_left`.
2. **R1 TS2 count of a speed change.** Recovery.RcvrCfg leaves for Recovery.Speed only after "at least 32 TS2 Ordered Sets ... with the
   speed_change bit set to 1b after receiving one" for 8b/10b and "at least 128" for 128b/130b and 1b/1b, besides 8 received (4.2.7.4.4);
   the model sent 16. The speed-change RcvrCfg now sends 32 (coding of the rate being left at or below Gen2) or 128. The ordinary RcvrCfg exit of
   Recovery.Idle (16 TS2, 4.2.7.4.4) is unchanged. The PIPE MAC of `crates/pcie-pipe` (`mac.rs`, RecCfg with speed_change) sent 16 and left before the engine's EIOS, so `pcie-pipe` `widths` failed until it was given the same 32.
3. **A2 Hardware Autonomous Width Disable.** The bit forbids reducing the width for reasons other than reliability ("A Port must not
   initiate reducing the Link width ...", 4.2.7.5; the L0p rules, 4.2.6.7, also require an up-size to the configured width with the bit set); the model
   refused every autonomous width request. It now refuses a reduction only (`Engine::autonomous_refusal(speed, narrower)`, `Core::request_autonomous_width`).
   Hardware Autonomous Speed Disable (Link Control 2 bit 5) refuses every autonomous speed change ("Any ... Port with the ... bit clear is permitted
   to autonomously change the Link speed", 6.11; reliability-motivated changes ignore it) and is unchanged. Test:
   `hardware_autonomous_width_disable_forbids_only_a_reduction`.

### Rule by rule

| rule | clause | verdict |
|---|---|---|
| D1 committed rate = highest rate both ports advertise | 4.2.7.4.4 "the highest data rate that can be supported by both Ports" | confirmed |
| D2 a speed change goes Recovery.RcvrLock, RcvrCfg, Speed, RcvrLock, RcvrCfg, Idle | 4.2.7.4, Figure 4-52 | confirmed |
| D3 8b/10b at 2.5 and 5.0 GT/s, 128b/130b at 8 to 32 GT/s, 1b/1b at 64 GT/s | 4.2.1, 4.2.2, 4.2.3.1 | confirmed (Gen7/Gen8 are not in Base 6.0: `pcie-gen8.md`) |
| D4 equalization on every entry to a Gen3+ rate | 4.2.4 and 4.2.7.4.1: equalization when the rate's `equalization_done` variable is 0 or Perform Equalization is set | model definition (the model re-runs it each time; also the C-exact upward path) |
| D5 leaving flit mode when the rate falls below Gen6 | 4.2.3, 7.5.3.x Link Status 2 bit 10: Flit Mode is negotiated once and applies at every rate until Detect (flits exist with 8b/10b and 128b/130b) | **model definition, deviates**: the engine has flit framing only at its Gen6+ rates; a faithful model would keep flit mode below Gen6 |
| D6 precoding commit cleared below Gen3 | 4.2.4 (precoding is requested per rate in equalization) | model definition |
| D7 8b/10b resynchronisation by repeating the TS2 handshake | 4.2.7.4.3: the link idles, changes rate and re-enters RcvrLock whose COMs reset the scrambler | model definition for the option without `speed_ei` (replaced by R3 with it) |
| D8 skip interval kept after a downshift | 4.2.8 clock tolerance compensation (SKP intervals 1180 to 1538 symbols at 8b/10b) | model definition (test knob) |
| D9 same-rate change = retrain | 4.2.7.4 | confirmed |
| D10 not modelled list | failed lock at the previous rate: 4.2.7.4.1 sends the link to Recovery.Speed with 2.5 GT/s as the new rate | not modelled (clause now recorded) |
| W1 link formed from the lanes that received TS2 in Polling.Configuration, narrower partner wins | 4.2.7.3.1 to 4.2.7.3.2 | confirmed |
| W2 width ladder x16, x8, x4, x2, x1 | 4.2.7.3.2 and Link Capabilities Maximum Link Width encodings (x1, x2, x4, x8, x12, x16, x32) | confirmed (x32 not modelled) |
| W3 both ends decide from the wire | 4.2.7.3.1.1 (the Downstream Port selects the Link number) and 4.2.7.3.2.2 (the Upstream Port follows) | model definition (symmetric) |
| W4 failed lane drives nothing and is ignored | 4.2.7.3.1 (only lanes that detected a receiver and received TS are active) | confirmed |
| W5 unused lanes to electrical idle after Configuration | 4.2.7.3.5 / 4.2.7.3.6 | confirmed |
| W6 Detect restores the width; a hot reset renegotiates | 4.2.7.11: Hot Reset ends in Detect (2 ms timeout or after two TS1 with Hot Reset) | confirmed |
| W7 to W9 | Gen6 degrade policy, decoder lane-0 tracking, 8b/10b scrambler alignment after narrowing | model artifacts (no clause) |
| S1 Target Link Speed (Link Control 2 [3:0]) then Retrain Link (Link Control bit 5) | 7.5.3.7, 7.5.3.19 | confirmed; both registers are Downstream Port registers (S2) |
| S3 Retrain Link reads 0 | 7.5.3.7 | confirmed |
| S5 Link Status: speed [3:0] (0001b = 2.5 GT/s ... 0111b), width [9:4] (x1 000001b ... x16 010000b), Link Training [11], DLL Link Active [13] | 7.5.3.8 Table 7-26 | confirmed for a port; **Link Training, LBMS and LABS are Reserved and hardwired 0 for Endpoints**, so the endpoint's capability is a stand-in for the root port's registers (S2), a model decision |
| S6 LBMS set after any write of 1 to Retrain Link and by a reliability change; LABS by an autonomous one; both RW1C | 7.5.3.8 Table 7-26; 4.2.7.4.3 | confirmed. Note the clause: LBMS is set "following any write of 1b to the Retrain Link bit" and in Recovery.Speed on a change not indicated autonomous |
| S7 Link Status 2 bits | 7.5.3.20 | confirmed |
| A3 Autonomous Change bit = Symbol 4 bit 6, Speed Change = bit 7 | 4.2.5.1 Table 4-25; 4.2.7.4.4 "An Upstream Port must set its Autonomous Change bit ... if it intends to change the Link bandwidth for autonomous reasons" | confirmed (the model end that asks is the endpoint, an Upstream Port) |
| A4 LABS only for an autonomous change | 4.2.7.4.3 | confirmed |
| A5 width change = L0 -> Recovery -> Configuration | 4.2.7.5 "Next state is Recovery if directed to change Link width"; 4.2.7.4.4 (a width change leaves RcvrCfg for Configuration) | confirmed |
| R1 TS2 with speed_change, 8 received | 4.2.7.4.4 | **corrected** (32/128 sent) |
| R2 EIOS (two at 5.0 GT/s, one otherwise), then idle, rate switch only after the receivers idle | 4.2.5.3, 4.2.7.4.3 | confirmed; minimum **corrected** for the fallback (6 us) |
| R3 the switch in the middle of the idle | 4.2.7.4.3 "frequency ... changed ... only after the Receiver Lanes have entered Electrical Idle" | confirmed |
| R4 RcvrLock at the new rate, 8 TS1/TS2 | 4.2.7.4.1; the 24 ms timeout is bounded to `SPEED_LOCK_TIMEOUT` clocks | confirmed (bound is the model's) |
| R5 failed lock at the new rate returns to the rate Recovery was entered at | 4.2.7.4.1 "changed_speed_recovery = 1b ... reverted back to the speed it was when Recovery was entered" | confirmed; idle **corrected**; a failure with `changed_speed_recovery = 0b` (new rate 2.5 GT/s) not modelled |
| R6 fault injection | none | model definition |
| L1 lane reversal optional, Upstream Port reflects the lane numbers | 4.2.7.3.2.2 (case 1: "the Upstream Port transmits the same Lane numbers back") | confirmed |
| L2 only the Upstream Port reverses | 4.2.7.3.2.2 and 4.2.7.3.3.1: either port may support reversal ("up to the Downstream Port to optionally fix the Lane ordering") | model definition (subset) |
| L3 whole-width reversal only | 4.2.7.3.2.2 (reversed numbering n-1 to 0), 4.2.7.3.3.1 (the condition is strictly Downstream Lane 0 receiving lane number n-1) | confirmed |
| L4 Lanenum.Accept also ends on TS2 | 4.2.7.3.3 "Next state is Configuration.Complete" on matching TS1s; the TS2 exit is the model's | model definition |
| X1 x12 | Link Capabilities encoding 001100b | confirmed |
| X2 no x12 at flit rates | none found (Flit Mode defines placement for the valid widths) | model definition |
| Disabled, Loopback, L0s, L1, L2, Hot Reset | 4.2.7.9, 4.2.7.10, 4.2.7.6, 4.2.7.7, 4.2.7.8, 4.2.7.11 | outside the options; only Hot Reset is touched (W6) |
