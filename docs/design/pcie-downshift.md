# Downward speed changes and link width negotiation (opt-in)

Status: implemented, both options default OFF. With them off the engine runs the C-exact path: `oracle/g3.sh` on usercode,
usercodeGen2/3/6/7, usercodeDynRate, usercodeRetrain, usercodeGen6Degrade and `oracle/gen8.sh` are unchanged.

The PCIe Base Specification is not on this machine (see `pcie-gen8.md`). Every rule below is marked **[recall]** (what the
specification says, from memory of PCIe Base 5.0/6.0, not re-checked against the text) or **[defined here]** (the model's own
definition, which may be a simplification of the specification). Nothing is claimed beyond that.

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
| D10 | Not modelled: Link Control 2 writes / Target Link Speed as the trigger (the application asks through `Host::change_rate`), autonomous speed changes, a failed higher-rate RcvrLock falling back to the previous rate, the speed_change bit and EIOS/electrical idle of Recovery.Speed, retimers. The PCI Express capability's Link Status current speed stays the seeded value (it is not updated by any retrain). | |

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
| W2 | Valid widths are x16, x8, x4, x2, x1 and the width is the widest valid one that fits the lowest contiguous usable lanes counted from lane 0 and the port's own maximum (`link_opts::negotiated_width`). x12 (a valid specification width) is left out: `cfg_negotiated_width` has no code for it. | the ladder is **[recall]**; x12 omitted is **[defined here]** |
| W3 | Both ends take the decision from what is on the wire (the lanes on which they received TS2s), so they agree without a side channel. The specification has the downstream port decide and the upstream port follow the lane numbers it is sent; the model has no such asymmetry. | **[defined here]** |
| W4 | A failed lane (`CONFIG_GEN6_LANE_FAIL`, `CoreCfg::lane_fail`) drives nothing in training sequences (the partner sees no TS there) and its receive side is ignored, at every rate and from Detect on (the knob used to act only at Gen6+ Recovery, as a printed number). Lane 0 cannot fail (`validate` refuses it). | **[defined here]**; lane reversal (lane 0 failed, lane 15 used as lane 0) exists in the specification and is not modelled |
| W5 | At the end of Configuration (after Configuration.Idle) each end sets the width of its data path to the negotiated lanes (every later TX/RX stripe, scrambler lane, flit column uses it) and puts the other lanes in electrical idle. The status observer (`cfg_negotiated_width`) reports it from L0 on. | **[defined here]** |
| W6 | Detect restores the full port width, so a hot reset or a retrain through Detect negotiates again from scratch. Recovery never changes the width: a lane failure after Configuration is not acted on (the specification re-enters Configuration from Recovery for a width change; that and up-configuration are not modelled). | **[defined here]** |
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
