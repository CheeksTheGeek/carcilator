# PCIe Gen8 (256 GT/s) in the Rust pcieVhost

Status: implemented. Everything below is marked **[public]** (from public PCI-SIG announcements, as reported by the sources
listed) or **[defined here]** (the model's own definition, with the reasoning). The PCIe 8.0 specification is not public and
no copy is on this machine (pcisig.com is not reachable from here either); the C fork stops at Gen7, so Gen8 has **no C
reference and no oracle run**. Owner's direction: implement it from scratch, define what is not public, document every choice.

Public sources (secondary; PCI-SIG's own pages were not fetchable):

* The Register, 2025-08-08, "Confirmed: PCIe 8.0 will double version 7.0's speed and reach 256.0 GT/s":
  https://www.theregister.com/2025/08/08/pcie_8_spec_speed_announced/ (256 GT/s, ~1 TB/s bidirectional x16, spec due 2028,
  FEC/latency goals, power-reduction emphasis).
* Granite River Labs, 2025-08-18, "PCIe 8.0 market 2028 / 256 GT/s":
  https://www.graniteriverlabs.com/en-us/industry-insights/pcie8-market-2028-256gts (256.0 GT/s raw rate; PAM4, Flit Mode and
  FEC expected to be reused from 6.0/7.0; backwards compatibility with earlier generations as a goal; SI at 256 GT/s over copper
  "pushing current techniques to their limits").
* Tom's Hardware headline (article body not retrievable): https://www.tomshardware.com/tech-industry/pci-sig-announces-pcie-8-0-spec-with-twice-the-bandwidth-1tb-s-of-peak-bandwidth-256-gt-s-per-lane-and-a-possible-new-connector
  (256 GT/s per lane, 1 TB/s, possible new connector).

## Decision list

| # | Item | Source | Value / reasoning |
|---|------|--------|-------------------|
| 1 | Line rate | **[public]** | 256 GT/s per lane (twice Gen7's 128, four times Gen6's 64). |
| 2 | Signalling | **[public]** (as "expected to be reused") | PAM4, as Gen6/Gen7. The model's 4-level SI path (`levels = 4`) is reused. |
| 3 | Encoding / flit | **[public]** (reuse expected) + **[defined here]** | Flit mode, 1b/1b, 256-byte flit with the Gen6 DLP/CRC/FEC layout. Reused unchanged: no public statement of a different flit size, and the owner's rule was to reuse unless a reason is documented (none found). |
| 4 | FEC | **[public]** (FEC exists, targets unlisted) + **[defined here]** | The Gen6 3-way interleaved Reed-Solomon (GF(2^8), NPAR=4) of `fec.rs`, unchanged. Whether Gen8 changes the code is not public. |
| 5 | CRC | **[defined here]** | The Gen6 flit CRC (`flit6_codec.rs`), unchanged (same reason as 3). |
| 6 | TS data-rate identifier | **[defined here]** | `TS_DATA_RATE_GEN8 = 0x37` (0b110111). Reasoning below. |
| 7 | `PcieGen::Gen8` | **[defined here]** | Next enum value (8); ordering by speed is kept, so `negotiate_rate` (the lower generation) works unchanged. |
| 8 | `CONFIG_DATA_RATE_GEN8` | **[defined here]** | 202. `consts.rs` mirrors the C headers (0..=99 used); `tl.rs` took 200/201; 202 is the next free value. New constants live in `crates/pcievhost/src/gen8.rs`, not in `consts.rs`. |
| 9 | Rate negotiation | **[defined here]**, same rule as Gen3..7 | Each end advertises its maximum in the TS rate symbol; the committed rate is the lower generation. Gen8 pair -> Gen8 through the same Recovery path (`Recovery.RcvrCfg` -> `recovery_equalization` -> `commit_data_rate`) as Gen6/Gen7; a Gen7-max partner -> Gen7 in either direction; Gen5-max -> Gen5. |
| 10 | Precoding | **[defined here]** | On at Gen8, as at Gen5/6/7: `CONFIG_DATA_RATE_GEN8` sets `precoding_enable = 1`; the mod-4 PAM4 precoder of `si/pam4.rs` and the EQ-TS precode-request bit are reused. |
| 11 | Equalization phases | **[defined here]** | The behavioural 4-phase Recovery.Equalization of Gen3+ (phase 0..3 in the EC field, EQ payload carried not computed), reused. No Gen8-specific preset table is public, so none is invented. |
| 12 | SKP ordered sets | **[defined here]** | 1b/1b encoding, Control SKP only (no alternation), the Gen6/Gen7 interval table (`skp_sched.rs`). |
| 13 | Lane margining | **[defined here]** | Allowed at Gen8 (gate `margin_rate_ok` is "16 GT/s and above"). |
| 14 | Degradation | **[defined here]** | `gen6_rate_downshift(Gen8) = Gen7`; the Gen6 width-degrade policy (lane-fail mask -> x8 etc.) runs at Gen8 (gated by `is_gen6_plus`, which now includes Gen8). |
| 15 | Flit mode at Gen8 | **[defined here]** | `CONFIG_DATA_RATE_GEN8` sets `flit_mode_enable = 1`; Flit-Mode-Supported (TS Symbol 4 bit 0) is set in the identifier, so the wire flit negotiation sees both ends. L0s stays refused in flit mode. |
| 16 | SI loss scaling | **[defined here]** | `si/gen8.rs`: loss of the same channel at the Gen8 Nyquist is the Gen6-Nyquist loss times `IL(4fN)/IL(fN) = 0.6*sqrt(4)+0.4*4 = 2.8` under the existing `si_channel` model (Gen7: `0.6*sqrt(2)+0.4*2 = 1.6485`). Gen8/Gen7 = 1.6985, which is **not** the Gen7 factor squared (the model is not multiplicative across octaves). |
| 17 | Live SI path | **[defined here]** | As Gen7: `CONFIG_DATA_RATE_GEN8` only switches the SI sublayer to 4 levels (PAM4). The channel loss stays the user's `CONFIG_SI_CHANNEL_LOSS_DB`; `si_gen8_eval` is the explicit evaluation API that applies the scaling. |
| 18 | Display names | **[defined here]** | `pcie_gen_name` ("Gen8"), `pcie_gen_rate_str` ("256 GT/s"); the TS display (`displink.rs`) prints `GEN8` for identifier 0x37. Existing prints (including the shared "Gen6 link config APPLIED" line, which now also appears for Gen7/Gen8 commits) are unchanged. |
| 19 | Scenario prints | **[defined here]** | New text only for Gen8: `---> Gen8 PHY: SI sublayer switched to PAM4 ...` (own `configure_pcie` arm; the Gen6/Gen7 arm and its text are untouched). |

### The identifier encoding (item 6)

The TS data-rate symbol is 8 bits: bits 0..5 (`TS_DATA_RATE_MASK = 0x3F`) hold the rate identifier, bit 6 is
change-auto, bit 7 change-speed, so the mask cannot grow. The existing values:

```
Gen1 0x02 000010     Gen4 0x1E 011110     Gen7 0x3F 111111
Gen2 0x06 000110     Gen5 0x3E 111110
Gen3 0x0E 001110     Gen6 0x2F 101111
```

Gen1..Gen5 are cumulative speed vectors in bits 1..5 (bit 0 clear). Gen6 and Gen7 set bit 0, which is Symbol 4 bit 0 =
Flit Mode Supported (`MODTS_RATE_FLIT_MODE_SUP`): the Recovery code derives "Flit Mode negotiated on the wire" from exactly
that bit of both ends' symbols, so **a Gen8 identifier must have bit 0 set**. Gen7 is all-ones, Gen6 is the only non-cumulative
precedent. Of the 6-bit values with bit 0 set only 0x2F and 0x3F were taken; `0b110111 = 0x37` was chosen (among the free ones)
as it keeps the legacy 2.5/5.0 bits 1,2 that the Gen6/7 symbols carry and keeps the "16 and 32 GT/s" vector bits 4,5 like Gen7 and differs from Gen7
in a single bit (bit 3, the 8 GT/s vector bit), i.e. "Gen7 minus 8.0": it reads as the next point of the 6/7 family and does not
alias any existing value. `0x37` is also not reachable by flag bits on another rate (flags are bits 6,7).

Consequences, all pinned by tests:

* **Pre-Gen8 engines (and the C reference) decode 0x37 as Gen1** (unknown encodings map to Gen1). A Gen8 end facing such a
  partner therefore settles at Gen1, the same behaviour any unknown encoding gets. Within this model every engine knows Gen8.
* The differential tests against the C reference sweep every rate encoding; they skip identifier 0x37 (helper
  `is_gen8_rate` in `crates/pcievhost/tests/common/mod.rs`), the single deliberate difference from C.

### Closing note on "defined here"

Everything marked **[defined here]** is the model's definition, usable for verification of the model's own link behaviour; none
of it is claimed to match the PCIe 8.0 specification when published. If the specification differs (identifier, flit size, FEC,
EQ), the single places to change are `gen8.rs` (identifier, selector), `si/gen8.rs`, and the Gen8 rows of `ltssm_rate.rs`.

## Where it is implemented

| File | Change |
|------|--------|
| `crates/pcievhost/src/gen8.rs` | `TS_DATA_RATE_GEN8`, `CONFIG_DATA_RATE_GEN8`, `PCIE_GEN8`. |
| `crates/pcievhost/src/ltssm_rate.rs` | `PcieGen::Gen8`, both rate maps, `is_gen6_plus`, names. |
| `crates/pcievhost/src/ltssm.rs`, `utils.rs`, `displink.rs` | the three private `is_gen3_plus` copies (RX EQ-TS parsing needs the `utils.rs` one), `data_rate_config`, TS display. |
| `crates/pcievhost/src/pcie.rs` | `configure_pcie` Gen8 arm; margining gate. |
| `crates/pcievhost/src/skp_sched.rs`, `gen6_nego.rs` | 1b/1b encoding, downshift Gen8 -> Gen7. |
| `crates/pcievhost/src/si/gen8.rs` | loss scale 2.8, `si_gen8_eval`. |
| `crates/pcievhost-scenarios/src/uc_genrate.rs` | one rate-parameterised closed loop (same traffic as `usercodeGen6`) behind `usercodeGen7Rate`, `usercodeGen8`, `usercodeGen8Pam4`, `usercodeGen8Degrade`, `usercodeGen8DynRate` (Gen1 -> Gen5 -> Gen8), `usercodeGen8Mixed` (Gen8 host, Gen7-max endpoint, must settle at Gen7). `usercodeGen7Rate` is the Gen7 leg of the differential; the C-oracle-backed `usercodeGen7` (oracle/extra-scenarios) is a separate, G3-checked scenario. |

## Tests

* `crates/pcievhost/tests/kat_test_gen8.rs`: identifier literal/uniqueness/flit bit, decode round trip with flag bits, C
  decodes 0x37 as Gen1, negotiation matrix over all 8 generations, downshift/SKP, selector non-collision, names, SI scale 2.8
  and Gen8/Gen7 ratio, SI eval worse than Gen7.
* `crates/pcievhost-scenarios/tests/gen8.rs`: all scenarios pass their scoreboard; settled rates (Gen8, Mixed both ways -> Gen7,
  Gen8 vs Gen5-max -> Gen5, dynamic 0x02/0x3E/0x37 on both nodes, Degrade x8); a wrong expected rate fails the scoreboard;
  **differential**: the TLPs delivered at each node, the endpoint's memory/config state and the host scoreboard contents are
  identical at Gen6, Gen7, Gen8 and Gen8-PAM4 (checked non-vacuous: packets and memory contents present, rates differ).
* `oracle/gen8.sh` (and `--self-test`): b2b verdict lines with exact counts of the `Recovery: negotiated data rate 0xNN` prints.
* G3 on the five existing scenarios is unchanged (byte-identical lane traces against the oracle).
