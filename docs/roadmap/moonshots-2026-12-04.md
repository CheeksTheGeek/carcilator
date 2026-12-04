<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# carc-models moonshots: 42 ideas building on what exists (4 December 2026)

## How to read this

Each idea has the same sections:
- **What it is**: the idea in concrete terms.
- **Why it would land**: what changes for the world if it works.
- **What we already have**: the existing assets it builds on. This is what makes it cheap for us and expensive for others.
- **What's missing**: the work still to do.
- **First demo**: the smallest convincing proof, and a rough effort.
- **Hard parts / risks**: where it could fail.
- **Odds someone in our position thinks of it**: the probability that a capable team with exactly our assets and context would come up with it independently. A low number means the idea needs a combination of things that only this setup has. These are judgment calls, not measurements.

### The assets the ideas draw on

| Asset | Where it lives | What it gives us |
|---|---|---|
| **Carcilator** | `/root/carcilator` | A Rust, Verilator-style SystemVerilog simulator on slang. It turns SV into Rust, compiles it with rustc, and uses an interpreter only as a reference. |
| **sv-lang** | `/root/lab/slang` | Our Rust bindings to the slang SV front end, published on crates.io. |
| **vj** | `/root/vj` | A second Rust simulator: four-state and event-driven, on LLVM. |
| **carc-models** | `/root/lab/carc-models` | 112 crates, about 710k lines of Rust, about 1,130+ cited rules, fault isolation, mutation testing, SV references, version history. Covers PCIe, CXL, USB 2/3/4/PD/host controllers/classes, DP, HDMI, Ethernet, DDR1–5, LPDDR1–6, GDDR4–7, HBM2–4, SPHBM4, DDR5 modules, NVMe, SD and the on-chip buses. |
| **vfio-user + QEMU loop** | `crates/vfio-user`, `tools/guest` | A real Linux driver in a QEMU guest drives RTL through our own vfio-user server and the Rust PCIe core. |
| **Open-source design harness** | `tools/oss` | 17+ unmodified open-source designs passing: Corundum, verilog-pcie, LitePCIe, LiteDRAM, OpenNIC, SD controllers and others. |
| **AMD Alveo U250** | Currently off the bus; the RTX 3090 has its slot | A big FPGA with 64 GB DDR4 and a proven custom-RTL flow, plus NANDi and the Qwen/LFM accelerators already run on it. It needs re-seating, or a second host, to be used again. |
| **RTX 3090** | CT100 | 24 GB, CUDA 13.1, validated at Gen4 x16. |
| **sky130 GDS→netlist reverse-engineering pipeline** | CT106 `/root/asic/tools` | Recovers a netlist from a chip layout. Validated exactly (an isomorphic netlist) on the Jane Street warm-up. |
| **Lattice CertusPro-NX work** | eda container | prjoxide fuzzing, SERDES/PCS configuration capture, IOLOGIC enums. We also defeated the evaluation-IP bitstream encryption by intercepting bitgen's plaintext. |
| **Xilinx 7-series bitstream RE** | VM 107, prjxray | 7-series bitstream reverse-engineering. |
| **eWAL** | CT106 `/root/ewal` | Waveform analysis: protocol extraction, SVA-like checks, a query DSL. |
| **NANDi** | — | The owner's eVVP hardware emulator, ported to the U250. |
| **Agent fleet discipline** | — | Gated parallel lanes, mutation closure, "each fault caught by its own rule only" as a merge gate. |
| **Spec library** | `/root/hw-specs`, `/mnt/ssd/carc-models-specs` | Full USB-IF tree, PCIe Base versions, JEDEC DRAM specs, CXL, UCIe, Ethernet, SD, HDMI, PIPE and more. |

---

# A. Turning standards documents into executable artefacts

## 1. Spec-to-verification-IP compiler

**What it is.** Input: a standards PDF (say, a new JEDEC LPDDR revision, or UCIe 3.0). Output, fully automatically:
1. a rule table where every row is a short cited quote with a clause number;
2. a Rust timing and four-state pin model generated from the spec's tables;
3. an independent SystemVerilog reference;
4. a fault-injection campaign where each fault is caught by exactly its own rule;
5. a mutation-closed checker with zero unexplained survivors;
6. a seed sweep;
7. a compliance map;
8. a per-rule version history against the previous revision.

The agent fleet does the work. The gates we already enforce decide whether the output ships. Agents don't need to be trusted; they are forced through mechanical proofs.

**Why it would land.** Today a new protocol revision takes a VIP vendor 6–18 months and a team of engineers. Our 8-day sprint already produced dozens of families. Packaged as a compiler, a new standard could have verified, proven verification IP in days. Whoever publishes first defines the reference model for a new standard.

**What we already have.**
- All the gates.
- The per-family layout (`crates/<fam>`, `crates/<fam>-carc`, `tools/<fam>`, `docs/ref/<fam>`).
- Generators such as `gen_shell.py`.
- The mutation tools: `tools/mutate/mutate.py`, `mutate_port.py`.
- The `run_all.sh` contract with its zero-run guard.
- The spec-extract pipeline (pdftotext into `/mnt/ssd/carc-models-specs`).
- A proven agent-lane recipe.

**What's missing.**
- A single driver that takes a spec and produces the lane plan.
- Table extraction from PDFs (timing tables are the hard part).
- A standard template crate.
- Automatic gate wiring.
- Survivor-triage automation.
- A "definition of done" checker that fails a family unless every gate has a non-zero run count.

**First demo.** Feed it a spec we haven't done (xSPI/JESD251, or ONFI) with no human in the loop. Show the families produced against a hand-written one. Effort: 1–2 weekly budget cycles.

**Hard parts / risks.**
- PDF tables with merged cells and footnotes.
- Specs that state rules in prose spread across chapters.
- Licensing: the specs must be owned by the user; we only ship cited short quotes.
- "AI-generated VIP" will draw scepticism unless the proof bundle comes with it.

**Odds: 35%.** "Use an LLM to write VIP" is obvious, and many people will think of it. What isn't obvious is gating the output on fault specificity and mutation closure so it can be trusted. A team with our gates would likely see it, but probably later.

---

## 2. Errata found by disagreement

**What it is.** Each family has two independent implementations, the Rust model and the SV reference, written from the same text. When they disagree and both can cite the spec, the spec itself is ambiguous or self-contradictory. Collect these systematically across every family, minimise them to a smallest example, and submit them as errata to JEDEC, PCI-SIG, USB-IF, the CXL Consortium and VESA.

**Why it would land.** Standards bodies get errata from member companies' engineers, one at a time, by hand. Machine-found errata at scale, each with a minimal waveform showing both readings, would be a first. "We found N ambiguities in the DDR5 standard" is a headline, and it makes us a reference voice in the standards world.

**What we already have.**
- Dual implementations per family.
- The E2E runs between Rust and SV.
- Disagreements we have already met and resolved: tDAL under CRC+DM is still open, and there were DP++ encoding questions and bcdUSB rules.
- Cited rule tables.

**What's missing.**
- A disagreement classifier: our bug, or the spec's ambiguity.
- A minimiser that shrinks a disagreeing run to the smallest stimulus.
- An erratum writing template.
- A membership or contact route into each standards body (some only accept errata from members).

**First demo.** The DDR4 tDAL under CRC+DM question, written up as a proper erratum with both readings and waveforms, plus 2–3 more found by a sweep over existing families. Effort: about 1 week.

**Hard parts / risks.** Most disagreements are our bugs, not the spec's; triage has to be strict. Standards bodies may be slow or closed. Publishing licensed spec text is limited to short quotes.

**Odds: 15%.** Most teams treat a disagreement as a bug to fix and move on. Seeing the disagreement stream as a product needs dual implementations at scale, which almost nobody has.

---

## 3. Rule-level diff between spec revisions

**What it is.** Because each rule carries its version history (which revision added, changed or removed it, cited to that revision), we can produce an exact, machine-checked answer to "what changed between PCIe 5.0 and 6.0" or "between USB4 v1 and v2". The output is a list of rules with old and new text and impact, not a marketing slide. Each changed rule comes with a test that passes under the old revision and fails under the new one, or the reverse.

**Why it would land.** Every chip team moving a controller up a revision spends weeks reading redlines. A cited, test-backed diff is directly sellable, and nobody else has per-rule history to compute it from.

**What we already have.** `crates/pcie-rev` with rule histories across Base spec revisions, including the fix for the 33 tile rules. `spec_rev` parameters in the checkers (`SpecRev::V6_0`). Several spec versions in `/mnt/ssd/carc-models-specs/pcie-base/versions`.

**What's missing.** Extending version history to all families. A diff renderer. Revision-switch tests (the same stimulus, different verdicts by revision).

**First demo.** The PCIe 5.0 → 6.0 → 7.0 rule diff (7.0 needs the spec) as an HTML or PDF report with per-rule tests. Effort: a few days.

**Hard parts / risks.** Rules that were renumbered or split across revisions. Specs we don't have yet (PCIe 7.0).

**Odds: 20%.** Once you have per-rule history the idea is natural, but almost nobody else has per-rule history.

---

## 4. Signed compliance certificates

**What it is.** For a customer design, produce a certificate listing:
- every applicable rule;
- whether it was exercised;
- the fault-isolation proof that our checker for it works;
- mutation evidence;
- the seeds, the simulator version and the model commit.

Everything is hashed and signed, and the certificate can be replayed by anyone with the same inputs.

**Why it would land.** VIP reports today are "trust our tool". A reproducible, signed proof changes the conversation with customers, auditors and safety assessors (automotive ISO 26262 and avionics DO-254 care about tool qualification).

**What we already have.** Deterministic runs. Rule IDs. Fault-isolation matrices. Mutation results tables (`docs/ref/*/mutation-results/*.tsv`). Exact commit pinning.

**What's missing.** A certificate format. A replay tool. Signing infrastructure. Mapping to tool-qualification frameworks.

**First demo.** A certificate for Corundum's PCIe interface, replayed on a second machine to the same hash. Effort: about 1 week.

**Hard parts / risks.** Determinism across machines and toolchain versions. The legal meaning of "certificate", so it needs careful wording.

**Odds: 15%.**

---

## 5. Formal proof of rule specificity

**What it is.** Today we show by injection that each fault fires only its own rule. This idea proves it for all inputs. Compile each checker rule to SVA or SMT, then for each pair of rules (A, B) prove that any trace violating only A's condition never fires B. Where the proof fails, the solver returns a counter-example trace, which is either a real overlap to fix or a rule to split.

**Why it would land.** Our main differentiator (rule specificity) goes from heavily tested to mathematically proven. Nobody in VIP has this.

**What we already have.** Checkers written as explicit rule conditions. The SV references, which can carry SVA. sv-lang and slang, which can parse SVA.

**What's missing.**
- A translator from Rust checker rules into an SMT-friendly form. It could go through the SV reference instead, using SymbiYosys or a bounded model checker.
- Bounding temporal depth.
- Infrastructure to run the solver.

**First demo.** Prove pairwise specificity for the AXI or APB rule set; it is small and stateless enough. Effort: 1–2 weeks.

**Hard parts / risks.** State explosion for deep protocols such as USB4 CLx or the PCIe LTSSM, where bounded proofs are the realistic outcome. Translating Rust semantics.

**Odds: 10%.** Formal people don't think about fault specificity, and VIP people don't do formal.

---

## 6. Executable interoperability matrices

**What it is.** Given two devices described by their spec revision and optional-feature settings (for example a USB4 v2 host with CLx disabled and a USB4 v1 device with asymmetric links), compute from our rule sets and models whether they interoperate, which rules decide it, and which negotiation path they take. Then run the actual pairing in simulation to confirm.

**Why it would land.** Interoperability is decided at physical plugfests today. A computed matrix, with a simulated proof per cell, would interest standards bodies, OEMs and anyone integrating parts from several vendors.

**What we already have.** Configurable models (spec revision, option flags). Back-to-back harnesses for USB, PCIe and DP. Negotiation logic: LTSSM, USB4 link setup, PD contracts.

**What's missing.** A feature-space enumerator. A cell runner. A matrix renderer.

**First demo.** A USB PD 3.x source/sink contract matrix across PPS, EPR and AVS options. Effort: about 1 week.

**Hard parts / risks.** Combinatorial explosion; pairwise sampling may be needed.

**Odds: 10%.**

---

# B. Real silicon and FPGAs

## 7. The same checker in simulation and in silicon

**What it is.** Synthesise our SystemVerilog reference checkers onto an FPGA (the U250, or a smaller board) as live protocol monitors next to a real design. On silicon they fire the same rule IDs with the same clause citations as in Carcilator. A bug seen in the lab maps one-to-one to a rule seen in simulation.

**Why it would land.** Pre-silicon and post-silicon teams speak different languages today: simulation logs versus logic-analyser captures. One shared vocabulary of cited rule IDs, in both worlds, is something every chip company wants and no vendor sells.

**What we already have.**
- The SV references. Some are synthesizable, and the rest need a synth-clean subset.
- A proven U250 custom-RTL flow, though bitstreams have to be built in VM 105.
- Hard-won lessons on silicon-only handshake bugs and Vivado/Verilator divergence.

**What's missing.** A synthesizable checker subset (no `$display`, bounded queues). A rule-event FIFO read out over PCIe or JTAG. A host tool that maps events to rule text. U250 access: it is currently out of the machine.

**First demo.** An AXI-stream or DDR4 checker on the U250 next to the on-card DDR4 controller, triggered by a known fault. Effort: 1–2 weeks, plus hardware access.

**Hard parts / risks.** Timing closure at line rate. Resource budget. The U250 being physically removed.

**Odds: 12%.**

---

## 8. A $0 protocol analyser

**What it is.** Use an FPGA board, or a capture front end, to record real traffic between commercial devices: an NVMe SSD's PCIe link, a USB4 dock, a DDR4 bus via an interposer. Replay the capture through our checkers offline, or live (idea 7), and report violations by clause.

**Why it would land.** Protocol analysers from Teledyne LeCroy and Keysight cost $50k–$200k per protocol. A checker that is spec-cited and mutation-tested is arguably more trustworthy than theirs.

**What we already have.** Checkers that consume pin-level or symbol-level streams. eWAL for capture formats. FPGA capture experience.

**What's missing.** Physical capture. High-speed SerDes capture is the hard part, so this works for lower speeds first: USB 2, SD, SPI, I2C, I3C, DDR at low speed. Then come capture-format adapters.

**First demo.** USB 2.0 full-speed capture from a real device, via a cheap FPGA or a logic analyser, checked with our USB 2 rules. Effort: a few days.

**Hard parts / risks.** Gigabit-class capture needs real hardware (SerDes and retimers). Legal limits on probing commercial products are minimal, but publishing results needs care.

**Odds: 10%.**

---

## 9. A sigrok plugin

**What it is.** Port the rule checkers into sigrok/PulseView protocol decoders, or a Rust plugin, so a $15 logic analyser shows `USB-D6 violated: bcdUSB 0x0200 on FS-only device, USB 2.0 §9.6.1` next to the waveform.

**Why it would land.** Spec-grade checking reaches hobbyists, students and small hardware startups. Huge goodwill, and a funnel into the paid product.

**What we already have.** Checkers for USB 2, SD, SPI, I2C, I3C, JTAG and UART-class peripherals.

**What's missing.** A sigrok decoder API binding (Python decoders today; a Rust-to-Python bridge, or a native srd plugin). Mapping sample streams onto checker inputs.

**First demo.** An I2C/I3C and SPI rule decoder in PulseView. Effort: a few days.

**Hard parts / risks.** It touches licensing: sigrok is GPL and our models are proprietary. That needs a process boundary or a separately licensed open subset.

**Odds: 15%.**

---

## 10. A compliance league table for real products

**What it is.** Systematically capture traffic from commercial products (SSDs, USB hubs, Thunderbolt/USB4 docks, DP monitors, PD chargers) and publish which rules each one violates, with citations and captures.

**Why it would land.** Media-friendly ("We tested 50 USB-C chargers against the PD spec: 31 broke it"), and consumers and reviewers care. It shows real-world value right away. Vendors may get defensive.

**What we already have.** Checkers. Of all the targets, USB PD is the easiest to capture: CC line BMC at 300 kbit/s, readable with cheap hardware.

**What's missing.** Capture hardware, a product sample set, a careful publication process (legal review, giving vendors notice).

**First demo.** USB PD captures from 10 chargers, checked against our PD 3.x rules. Effort: about 1 week plus buying the hardware.

**Hard parts / risks.** Legal and reputational risk, so false positives must be zero. Responsible-disclosure etiquette.

**Odds: 7%.**

---

## 11. Rust models compiled to FPGA as emulation transactors

**What it is.** Hardware emulators (Palladium, ZeBu, Veloce) run designs at MHz speeds, but need "transactors" (synthesizable protocol models) to talk to them. We already have SV references; compile those, or a synthesizable subset generated from the Rust model, onto the FPGA next to the user's design. That gives emulation-speed runs with the same cited checkers.

**Why it would land.** Emulation transactors are among the most expensive verification products sold. A verified, rule-cited transactor family on a commodity FPGA is disruptive.

**What we already have.** SV references, FPGA flows, NANDi (the owner's emulator, already ported to the U250), SCE-MI models (`crates/scemi`).

**What's missing.**
- A synthesizable subset of each reference.
- A host link over SCE-MI or our own protocol.
- Integration with NANDi.

**First demo.** A DDR4 or AXI transactor on the U250 driving a user design under NANDi. Effort: 2–4 weeks.

**Hard parts / risks.** Synthesizability of complex models. FPGA access.

**Odds: 8%.** It needs both emulator and VIP experience; we have NANDi plus the models.

---

## 12. Simulation models of FPGA hard IP built from fuzzed bitstreams

**What it is.** Lattice ships its CertusPro-NX hard PCIe/SERDES blocks with encrypted evaluation IP and no open simulation models. We have fuzzed the SERDES/PCS configuration space and defeated the evaluation-IP encryption. Combine that knowledge with our PCIe models to produce an open simulation model of the hard block: a configuration bitstream goes in, and the block's behaviour comes out.

**Why it would land.** Open-source FPGA users get a simulation model of a hard block for the first time. It's a strong signal of capability ("they modelled a vendor's encrypted hard IP from the bits").

**What we already have.** LFCPNX SERDES/PCS config capture (`get_params` parsing `PCSX1.v`), the eval-decrypt crack, the prjoxide database, our PCIe PHY/PIPE/LTSSM models.

**What's missing.**
- Mapping configuration fields onto model parameters.
- Behaviour validation, which is hard without the real chip: a CertusPro-NX board would help.

**First demo.** A configuration-driven PIPE-level model of the LFCPNX PCIe block that enumerates against our Gen1/Gen2 root complex. Effort: 2–3 weeks.

**Hard parts / risks.**
- Legal: publishing anything derived from broken encryption needs care. Interoperability exemptions vary by jurisdiction, so the safest route is to publish only clean-room behaviour models.
- Fidelity without real hardware.

**Odds: 3%.** It needs bitstream fuzzing, an encryption break and protocol models together. Almost nobody has all three.

---

## 13. The first fully open-source PCIe design on CertusPro-NX

**What it is.** An end-to-end open flow:
1. Yosys and nextpnr (with the IOLOGIC/SERDES gaps we're closing) build a design that configures the hard PCIe block from our fuzzed configuration knowledge.
2. Our models verify it in Carcilator first.
3. A real Linux host enumerates the board.

**Why it would land.** Open FPGA toolchains have never driven a hard PCIe block on this family. Delivered, it's a landmark for the open-hardware community and a strong demonstration of everything we've built.

**What we already have.** Partial nextpnr/ecpprog/yosys support (IDCODE, IOLOGIC gearing FASM emission), SERDES/PCS configuration capture, the PCIe models, the vfio-user loop.

**What's missing.**
- nextpnr packing for SERDES/ECLK, which is the biggest gap per our notes.
- The bitstream for the PCIe hard block.
- A physical CertusPro-NX board in a PCIe slot.
- Debugging on hardware.

**First demo.** Simulation-only first: the open-flow netlist plus the hard-block model (idea 12), enumerated by our root complex in Carcilator. Then hardware. Effort: 1–2 months.

**Hard parts / risks.** Hard-block configuration completeness. Hardware access. Physical slot space on pve.

**Odds: 2%.**

---

# C. Simulation technology nobody else has

## 14. Time travel across the whole system

**What it is.** Record everything nondeterministic across the stack (QEMU, the Linux guest, vfio-user messages, the Rust PCIe core, Carcilator's RTL, the models' random seeds) so the whole system replays deterministically. Then add reverse stepping. From a kernel panic, rewind to the exact TLP, clock cycle and RTL signal that started it.

**Why it would land.** Hardware/software co-debug is notoriously painful because each layer has its own notion of time. Unified time-travel debugging across a kernel and RTL doesn't exist publicly.

**What we already have.** Deterministic simulation (staged-WOCB determinism in vj, deterministic Carcilator). Our own vfio-user server, so we control the boundary. QEMU record/replay (icount mode) exists upstream.

**What's missing.**
- A logical clock shared between QEMU icount and simulation time.
- A message log at the vfio-user boundary.
- Checkpoints of simulation state.
- A debugger front end (gdb for the guest plus a waveform view for RTL, synchronised).

**First demo.** Deterministic replay of the `run_rtl_drv_test.sh` scenario, bit-identical twice, then "jump to the cycle of TLP #N". Effort: 2–3 weeks.

**Hard parts / risks.** QEMU replay limits with external devices. Checkpointing simulation state cheaply (see idea 20).

**Odds: 15%.**

---

## 15. Pointing from a failed rule to the faulty RTL

**What it is.** When a user's design trips rule X, use two things to rank the RTL regions most likely at fault:
1. our knowledge of which design behaviours each rule observes;
2. a mutation campaign on the user's RTL: which RTL mutations fire rule X.

The output is "rule U4L-L8 failed; 78% likely in `link_ctl.sv:210-240`".

**Why it would land.** It turns a red test into a suspect line: debugging time drops from days to minutes. The rule specificity we built makes the signal clean, where a noisy checker would make this useless.

**What we already have.** Mutation tooling, which can be pointed at user RTL instead of our models. Unique rule IDs. sv-lang for RTL structure.

**What's missing.** An SV mutation engine (we have Rust mutation). A ranking model. A UI.

**First demo.** Inject a bug into Corundum's PCIe path, show the ranking puts the right line first. Effort: 1–2 weeks.

**Hard parts / risks.** The cost of RTL mutation runs (each mutant is a rebuild), which is mitigated by idea 20.

**Odds: 10%.**

---

## 16. Testbench-quality scoring as a service

**What it is.** Mutate the customer's RTL systematically and measure how many mutants their own testbench catches. That gives a score per module, per interface and per rule category, and lists the classes of bug their tests would miss.

**Why it would land.** Verification managers live by coverage numbers that don't measure detection. A mutation score measures detection directly. Certitude (Synopsys) does something similar, but it is expensive and closed. We'd add rule-level attribution through our models.

**What we already have.** Mutation discipline and tooling, sv-lang, Carcilator for fast reruns.

**What's missing.** An SV mutation operator set, shared with idea 15. Scaling (fork-based, idea 20). Report generation.

**First demo.** Score the testbenches of 3 open-source designs and publish the results. Effort: 1–2 weeks.

**Hard parts / risks.** Equivalent mutants (we know how to argue these). Compute cost.

**Odds: 20%.**

---

## 17. Agents that target unhit rules

**What it is.** For a user design, list every rule from our models that the user's testbench never exercised. Agents then write stimulus to hit each one, and either produce a passing run (the rule is now covered) or a violation (a bug found).

**Why it would land.** Coverage closure is the most labour-intensive part of verification. Spec-defined coverage, closed by agents, is a big productivity claim.

**What we already have.** Rule maps, rule-hit counters in checkers, agent-lane experience.

**What's missing.** Per-rule hit reporting across all families. Stimulus APIs that agents can drive. Lane templates.

**First demo.** Take LiteDRAM's DDR4 testbench, list unhit DDR4 rules, and have agents close 50% of them. Effort: about 1 week.

**Hard parts / risks.** Some rules are only reachable with fault injection, not legal stimulus.

**Odds: 25%.**

---

## 18. Mass differential fuzzing of simulators

**What it is.** Run the same designs and the same protocol traffic in Carcilator, vj, Verilator and Icarus (plus any commercial simulator available). Our models act as an impartial referee: every protocol rule must give the same verdict on the same waveform. Any simulator that diverges has a bug, localised by the first rule disagreement.

**Why it would land.** Simulator bugs are among the most dangerous in hardware, because they hide real bugs. A systematic, protocol-aware finder publishes lots of simulator bugs and makes Carcilator's own correctness claims credible.

**What we already have.** Two of our own simulators. The real-RTL harnesses. Known Verilator/LRM divergences, already documented (automatic re-init, static-in-loop, randcase weights). The LRM PDF and clause maps.

**What's missing.** The models need DPI/VPI or a cocotb attachment to run under Verilator and Icarus. A divergence minimiser.

**First demo.** Run 10 open-source designs × 3 simulators and report divergences. Effort: 1–2 weeks.

**Hard parts / risks.** Attaching Rust models to the other simulators (DPI wrappers).

**Odds: 20%.**

---

## 19. Seed sweeps on the GPU

**What it is.** Carcilator emits Rust. Compile the generated simulation code, or a GPU-specific emission mode, for the RTX 3090 using rust-gpu, CUDA via rustc's NVPTX backend, or our own kernel generator. Run thousands of seeds or fault variants in parallel, one per GPU thread or warp.

**Why it would land.** Today we sweep 20 seeds. Sweeping a million seeds, or every fault × every seed, changes what "verified" means. GPU RTL simulation is a research topic (RTLflow and others), but combining it with cited protocol models and fault isolation is new.

**What we already have.** The Rust code generator, a 24 GB 3090 with CUDA 13.1, and a known performance profile.

**What's missing.**
- A GPU code-emission mode: no heap, SIMT-friendly state layout.
- Models runnable on GPU, which is hard for the complex ones; simple checkers port easily.
- Collecting results.

**First demo.** A small AXI design plus checker, 100k seeds on the 3090, compared with the CPU. Effort: 2–4 weeks.

**Hard parts / risks.** Divergent control flow on SIMT. Model complexity. Four-state value representation.

**Odds: 15%.**

---

## 20. Fork-at-state fault injection

**What it is.** Run a simulation to the interesting moment (link trained, DRAM initialised, USB enumerated) once. Snapshot it with copy-on-write, via OS `fork()` or explicit state-struct copies. Then fan out thousands of fault variants from that point instead of re-running the long setup each time.

**Why it would land.** Our fault and mutation campaigns spend most of their time on repeated setup: DP runs took about 15 minutes each, and USB4 boundary tests about 10 minutes per mutant. A 10–100× cut in campaign cost makes exhaustive closure practical everywhere.

**What we already have.** Carcilator's state is Rust structs, which makes it copyable. Fault injection keyed by plusargs.

**What's missing.**
- A "fork here" API in Carcilator runtime and the models.
- Making foreign models snapshot-safe (they are `Send`, but they need `Clone` or a serialisation path).
- A fault scheduler.

**First demo.** A DP fault campaign with fork-at-link-trained, measured against the current wall-clock. Effort: about 1 week.

**Hard parts / risks.** File handles and sockets inside models (vfio-user). Memory use at high fan-out (watch the OOM lessons).

**Odds: 15%.**

---

# D. AI and agents

## 21. An autonomous verification engineer

**What it is.** Point it at a hardware repository. It:
1. finds the design's external interfaces (PCIe, DDR, USB, AXI) from port names and structure via sv-lang;
2. wires the matching carc-models;
3. builds under Carcilator;
4. runs traffic, collects rule violations, and minimises each failure;
5. files issues with spec citations and waveforms.

**Why it would land.** It's the product everyone imagines when they hear "AI for hardware". We would be the ones who can show it working with mechanical proof behind every bug report.

**What we already have.** Every piece in isolation: interface port tables (`*_ports.json` for MIG, P-tile, R-tile, XDMA, QDMA), the open-source harness scripts, agent lanes.

**What's missing.** Interface detection heuristics. A wiring generator. A bug-report minimiser. An end-to-end driver.

**First demo.** Run it on an open-source repo nobody here has touched and get a real, accepted issue upstream. Effort: 2–3 weeks.

**Hard parts / risks.** Wiring is hard across vendor shells (resets, clocks). False positives damage credibility.

**Odds: 30%.**

---

## 22. A hardware-debugging benchmark

**What it is.** Package our corpus of rules × injected faults × waveforms × ground-truth rule IDs × minimal fixes as a public benchmark for AI hardware debugging. Example tasks:
- "Given this failing waveform, name the violated rule and the clause."
- "Given this mutant, write the test that kills it."
- "Given this RTL bug, locate the line."

**Why it would land.** AI labs need hardware benchmarks; SWE-bench changed software AI evaluation. Ours comes with ground truth for free, because fault isolation produced it. Being the dataset everyone reports against is lasting credibility.

**What we already have.** Thousands of labelled fault runs, mutation survivors with tests that killed them, and git history of real bug fixes in the models (natural "before/after" pairs).

**What's missing.** Packaging, a split into public and held-out sets, a scorer, and licensing decisions (the models stay proprietary while the benchmark is open, using only waveforms and rule IDs plus short citations).

**First demo.** 500 tasks across 5 families plus a baseline score from a few current models. Effort: 1–2 weeks.

**Hard parts / risks.** Leaking proprietary model behaviour. Spec-quote limits.

**Odds: 12%.**

---

## 23. A small "is this waveform legal?" model

**What it is.** Train or fine-tune a compact model on our rules, waveforms and violations so it answers waveform legality questions with clause citations. It could run locally on the 3090.

**Why it would land.** A spec expert in a box. Useful inside the debugging loop and in sigrok (idea 9), and as a product feature.

**What we already have.** Training data as a side product of the fault corpus, plus local GPU inference infrastructure in CT100.

**What's missing.** Waveform encoding, training, evaluation (using idea 22).

**First demo.** A model that names the correct rule on 80%+ of held-out fault waveforms for one family. Effort: 2–3 weeks.

**Hard parts / risks.** It can never replace the checker, which stays the oracle. Positioning it as an assistant is the safe framing.

**Odds: 20%.**

---

## 24. A fully self-closing loop

**What it is.** Wire it so that every surviving mutant, failing seed and unhit rule automatically becomes an agent task. Agents fix or argue it, the gates verify, and merges happen without a human. The library converges to closure on its own, continuously.

**Why it would land.** It turns the library into a self-maintaining system, and today's sprint shows the pieces work.

**What we already have.** Lanes, gates, `parked-lanes.md` as a manual queue, the mutation results tables.

**What's missing.** A task queue generated from the results, merge automation with the gate, cost controls (usage pacing), and stall detection (the lane anchoring-stall lessons).

**First demo.** Run unattended for 48 hours on USB4 survivors and reach 0 unexplained. Effort: about 1 week.

**Hard parts / risks.** Runaway quota use. Agents producing weak equivalence arguments, which needs a reviewer gate. Integration hygiene (worktree and branch sprawl lessons).

**Odds: 25%.**

---

# E. Whole systems

## 25. Boot a whole PC in simulation, every bus checked

**What it is.** A complete system in Carcilator:
- an open RISC-V CPU core;
- DDR5 through our module models (RCD, DB, PMIC, SPD hub);
- a PCIe root complex with an NVMe SSD model;
- an xHCI controller with USB devices;
- a DP or HDMI display output.

Linux boots to a login prompt, and every interface is checked against cited rules the whole way.

**Why it would land.** "We booted Linux in simulation and proved every bus followed its standard the whole time" is a demo nobody has given. It is the ultimate integration test of both Carcilator and the library.

**What we already have.** Most of the device models, the DDR5 module set, NVMe, xHCI, DP, and the RISC-V debug models.

**What's missing.**
- A RISC-V SoC with these controllers (open-source: LiteX can generate one).
- Simulation speed: booting Linux in RTL takes hours to days, so fork and snapshot from idea 20 help.
- Glue.

**First demo.** LiteX SoC plus LiteDRAM (DDR4 first) booting Linux to a shell under Carcilator with the DDR checkers live. Effort: 3–6 weeks.

**Hard parts / risks.** Simulation speed. SoC integration. Making sure the models never slow the boot excessively.

**Odds: 10%.**

---

## 26. Virtual boards for driver developers before tape-out

**What it is.** Package the vfio-user + QEMU + Carcilator loop as a product: a chip team hands over RTL, and their driver developers get a virtual board months before silicon. A real kernel, real drivers, and RTL behind them, with our rule checkers flagging any illegal transaction either side makes.

**Why it would land.** Driver bring-up is often the critical path after tape-out. Vendors sell co-simulation, but closed, expensive, and without spec-cited checking at the boundary.

**What we already have.** A working loop with GUEST: PASS at every width. Our own vfio-user implementation.

**What's missing.** Packaging, speed, multi-function and SR-IOV support, documentation.

**First demo.** A Corundum NIC driver (mqnic) running against Corundum RTL through the loop. Effort: 2–3 weeks.

**Hard parts / risks.** RTL simulation speed against driver timeouts.

**Odds: 20%.**

---

## 27. CI for open-source hardware

**What it is.** A GitHub app that runs popular open-source hardware projects (Corundum, LiteX/LiteDRAM/LitePCIe, verilog-pcie, OpenTitan, Rocket/BOOM, VexRiscv SoCs) against our models on every pull request, and posts rule violations as review comments with citations.

**Why it would land.** Open hardware gets a standards gate it never had. Massive visibility and goodwill. It's a showcase of the proprietary models running as a free service.

**What we already have.** `tools/oss` with 17+ designs running unmodified. GitHub integration (gh).

**What's missing.** Service infrastructure, compute budget, per-project configuration, rate limiting.

**First demo.** Nightly runs against upstream heads of 5 projects with a public dashboard. Effort: about 1 week.

**Hard parts / risks.** Compute cost. Project maintainers' reception (it has to be useful, not noisy).

**Odds: 20%.**

---

## 28. Hardware preservation

**What it is.** Add legacy-bus models (ISA, PCI, AGP, SCSI, IDE, early USB 1.1) so old RTL (period cores, open-source retro hardware) and old drivers (vintage Linux and DOS-era drivers inside QEMU) run again, checked against the original specs.

**Why it would land.** Emulators exist for whole machines, but RTL-level, spec-checked preservation doesn't. Retro computing has a huge, passionate audience.

**What we already have.** The legacy interconnect spec extract directory (`legacy-interconnect`). Modelling patterns. The QEMU loop.

**What's missing.** The models themselves. A PCI 2.x model is a short step from our PCIe configuration space work.

**First demo.** A period-correct open-source PCI device core enumerated by an old Linux kernel in QEMU through our PCI model. Effort: 2–3 weeks.

**Hard parts / risks.** Spec availability for older standards.

**Odds: 8%.**

---

## 29. Pre-silicon memory exploration for LLM accelerators

**What it is.** Use our picosecond-exact HBM2/3/4, LPDDR5/6, GDDR6/7 and DDR5 models to run real LLM inference memory traces, either captured from our own accelerator work or synthetic per model architecture. The output: for a given accelerator design, which memory gives what tokens/s, at what pin count and power, with cited timing.

**Why it would land.** Every AI chip startup makes this decision, usually with spreadsheets or coarse simulators (DRAMSim, Ramulator). Cited, picosecond-exact memory models with real traces are a step up.

**What we already have.** The memory models. LLM accelerators we built on the U250 (Qwen bit-exact at about 15.6 tok/s, LFM). The NCM accelerator.

**What's missing.** A trace-driven front end for the models (they are pin- or command-level; they need a controller in front). Power modelling (not in the specs at the same level). Report generation.

**First demo.** Qwen3.5-0.8B decode traces against DDR4, HBM3 and LPDDR5X, with tokens/s per configuration. Effort: 2–3 weeks.

**Hard parts / risks.** Controller scheduling policy dominates results, so it needs a fair, configurable controller.

**Odds: 10%.**

---

## 30. The full LLM accelerator in simulation

**What it is.** Take the Qwen and LFM accelerator RTL we built for the U250, run it entirely in Carcilator with our DDR4 (and then HBM) models replacing the real card's memory, and show outputs stay bit-exact. Then swap the memory system in simulation while preserving bit-exact output, measuring the performance change.

**Why it would land.** It combines a real AI accelerator, a real LLM, our simulator and our memory models into one story: "we design AI hardware, simulate it with proven memory models, and run it on real silicon".

**What we already have.** The accelerator RTL and its golden models. The bit-exact methodology. The memory models. The MIG shell model (`ddr4-mig`).

**What's missing.**
- Simulation speed for a full inference: use small token counts.
- The memory-interface wrapper.
- Fork snapshots for speed.

**First demo.** One token of Qwen3.5-0.8B generated bit-exact in Carcilator with the DDR4/MIG model. Effort: 2–4 weeks.

**Hard parts / risks.** Simulation time; the AXI/MIG interface wiring.

**Odds: 5%.**

---

# F. Security

## 31. Malicious-device fuzzing with RTL in the loop

**What it is.** Turn our models from well-behaved peers into adversaries: a PCIe device that sends malformed or out-of-spec TLPs, a USB device with hostile descriptors, a CXL device that lies about capabilities. Drive real Linux drivers through vfio-user with a fuzzing engine (coverage-guided by kernel coverage). Our rule knowledge makes the fuzzer spec-aware: it knows exactly which rules it is breaking, so it can explore the edges systematically.

**Why it would land.** DMA attacks, BadUSB and Thunderclap-style research are high-impact security areas. A spec-aware hostile device that finds kernel CVEs gets attention in both security and hardware circles.

**What we already have.** The vfio-user loop, configurable fault injection in every model, the USB device and class models, the xHCI model.

**What's missing.**
- Fuzzer integration: syzkaller-style coverage from the guest kernel (KCOV).
- Crash triage.
- A disclosure process.

**First demo.** Fuzz the Linux xHCI or a USB class driver with hostile descriptors from our USB models, and report any crash. Effort: 1–2 weeks.

**Hard parts / risks.** Responsible disclosure. Making sure fuzzing runs are capped (OOM lessons).

**Odds: 12%.**

---

## 32. A CXL IDE and TDISP attack lab

**What it is.** Our CXL IDE model (with NIST-verified crypto) and a TDISP device-assignment model become an attack lab for confidential computing: replay attacks, key-refresh races, ordering attacks, state-machine confusion during device assignment to a confidential VM.

**Why it would land.** Confidential computing (Intel TDX, AMD SEV-SNP, Arm CCA) depends on device assignment being secure. Few public tools test it.

**What we already have.** CXL IDE with the SV IDE reference. PCIe configuration and capability models.

**What's missing.** TDISP/SPDM models, an attack scenario library, a target (a hypervisor/TDX stack in QEMU).

**First demo.** An IDE replay or out-of-order attack scenario against our own IDE checker, then against a real software stack. Effort: 2–4 weeks.

**Hard parts / risks.** Getting a realistic confidential-computing software target in QEMU.

**Odds: 8%.**

---

## 33. Checking a fabricated chip from its layout

**What it is.**
1. Take a chip's layout (sky130 GDS from an open-shuttle chip to start; later, imaged dies).
2. Recover the netlist with our GDS→netlist pipeline.
3. Simulate the recovered netlist in Carcilator against our protocol models.
4. Prove the fabricated chip implements the spec, or find behaviour the RTL didn't have: a hardware trojan, a fab-induced bug, or a mismatch from what the vendor claims.

**Why it would land.** Supply-chain trust in chips is a national-security-level concern. "We read a chip's layout and proved it speaks USB correctly" (or found that it doesn't) is a demo from the far end of the trust problem. I don't know of anyone else who holds both ends.

**What we already have.** The sky130 GDS→netlist pipeline (exact on the Jane Street warm-up), Carcilator for gate-level simulation, and the protocol models.

**What's missing.**
- Gate-level simulation support for sky130 standard cells in Carcilator.
- A target: an open-shuttle chip with a protocol interface (Efabless/ChipIgnite designs with SPI, UART, USB 1.1 or Wishbone are public).
- Scaling the RE pipeline to larger layouts.

**First demo.** Take a public sky130 design with a SPI or Wishbone interface, recover its netlist from GDS, and show it passes our SPI/Wishbone rules, and fails if we insert a small trojan in the layout. Effort: 2–4 weeks.

**Hard parts / risks.** Gate-level simulation performance. Imaged dies (rather than given GDS) are a much harder imaging problem, outside our current scope.

**Odds: 3%.**

---

## 34. Find kernel spec violations by bisecting history

**What it is.** Run every Linux release's drivers (xhci, nvme, usb-storage, pci core) against our models through the vfio-user loop, with checkers flagging every spec-illegal sequence the driver produces. When a violation appears, bisect the kernel's git history to the exact commit that introduced it.

**Why it would land.** It mechanically audits decades of driver history, and it might also explain long-standing "quirky device" workarounds.

**What we already have.** The guest loop (busybox initramfs on the pve kernel), device models with host-side checkers.

**What's missing.** A kernel-build matrix (fast builds and cached kernels), a bisect harness, and model coverage for the controllers drivers expect (xHCI as a PCIe device behind our core, which is mostly there).

**First demo.** NVMe driver across 20 kernel versions, with any violations bisected. Effort: 1–2 weeks.

**Hard parts / risks.** Old kernels and modern QEMU compatibility. Build times.

**Odds: 5%.**

---

# G. Running the process in reverse

## 35. Generate the hardware from the verified model

**What it is.** The spec-generated model already encodes every rule and timing. Generate synthesizable RTL from it: a DDR5 controller, a USB4 router, a PD policy engine. Check the result against the same dual implementation and checkers. The verification IP becomes the IP.

**Why it would land.** Correct-by-construction protocol controllers, verified before they exist, would disrupt the IP-licensing market (Synopsys/Cadence DesignWare controllers).

**What we already have.** Precise models and checkers. SV references, which are a starting point for synthesizable RTL.

**What's missing.** A synthesizable architecture (the models are behavioural). Area, timing and power-aware generation. Physical-design closure.

**First demo.** An APB/AXI-lite peripheral controller or SPI-flash controller generated from the model and passing every rule, then synthesised on the U250 or a Lattice part. Effort: 2–4 weeks for a small one.

**Hard parts / risks.** Behavioural models don't map neatly to efficient hardware. Complex controllers need real microarchitecture work.

**Odds: 10%.**

---

## 36. Spec → RTL → open-shuttle tape-out → verify the die

**What it is.** The full loop:
1. generate a controller (idea 35);
2. tape it out on an open shuttle (sky130 or gf180);
3. when the die comes back, check it on the bench with silicon checkers (idea 7);
4. also check it from its own layout (idea 33).

The specification becomes silicon, and the silicon is proven against the specification.

**Why it would land.** It's a complete, public story from standard to silicon and back, by a tiny team.

**What we already have.** The pieces for each stage, as described in their own ideas.

**What's missing.** An open-shuttle slot (cost and timing), a packaging and bench board, and the prerequisites.

**First demo.** Tape out a model-derived SPI/I2C/I3C peripheral. Effort: months, mostly waiting on the shuttle.

**Hard parts / risks.** Shuttle availability and turnaround. Bench equipment.

**Odds: 3%.**

---

## 37. Signal integrity merged with protocol rules

**What it is.** Extend the models below the digital level: generate PAM4/NRZ eye, jitter and equalisation models from the specs' electrical chapters. When a protocol rule fails (a CRC error, a retrain), trace it to the channel condition that caused it: insertion loss, crosstalk, a bad FFE preset. Protocol checking and signal-integrity analysis become one connected story.

**Why it would land.** SI and protocol verification use completely separate tools and teams today. A joined-up view ("this LTSSM retrain is caused by this eye-closure under this preset") is new.

**What we already have.** PAM4 PHY models (Gen6 PAM4 scenarios), the electrical spec sections, and our timing generation approach.

**What's missing.** Statistical channel models, IBIS-AMI-like equalisation, and the linkage from symbol errors to rule events.

**First demo.** A PCIe Gen6 lane with a configurable channel that produces the expected FBER, showing the retry rules firing at the right error rates. Effort: 3–4 weeks.

**Hard parts / risks.** SI physics depth; credibility against established SI tools.

**Odds: 8%.**

---

# H. Business and ecosystem

## 38. The first serious verification IP on crates.io

**What it is.** Publish families as Rust crates (per-family crates, with source-available or binary-only licensing for the proprietary parts) so anyone with `cargo` can add a DDR5 model or USB4 checker to their simulator, Rust-based test framework or cocotb-equivalent.

**Why it would land.** Developers can try it in a minute instead of after a three-month sales process. We already publish sv-lang and vj on crates.io and hold the `carcilator` name.

**What we already have.** Crate structure, crates.io publishing experience, Rust-native APIs.

**What's missing.** A licensing model for proprietary crates (crates.io wants open-source licences, so this may need an alternative registry or binary distribution), documentation, API stabilisation.

**First demo.** An open-licensed starter subset (APB, AXI-lite, SPI) on crates.io as a funnel. Effort: a few days.

**Hard parts / risks.** The licensing tension between proprietary models and crates.io norms.

**Odds: 25%.**

---

## 39. Become a standard's official executable reference

**What it is.** Offer our model, with its proof bundle, to a standards body as the official executable reference for a spec: the definitive model that member companies test against. Young standards such as UCIe and CXL are the best targets.

**Why it would land.** Standards bodies want reference models but rarely have them. Being the reference makes us part of the standard itself.

**What we already have.** The UCIe (round 4 in progress) and CXL (rounds 1–4) models, rule maps, compliance maps.

**What's missing.** Membership, a relationship, a licence arrangement acceptable to the body, and finishing UCIe.

**First demo.** A complete UCIe adapter/link-layer model with a full compliance map, presented to the UCIe Consortium. Effort: weeks of model work plus slow relationship-building.

**Hard parts / risks.** Standards politics. Big vendors in those bodies may resist.

**Odds: 10%.**

---

## 40. A yearly "State of protocol compliance in open hardware" report

**What it is.** Annually, run every major open-source hardware project against our models, and publish what violates which rules, with citations, minimal reproductions and fixes sent upstream.

**Why it would land.** Credibility and marketing in one artefact. Every fix accepted upstream is a public endorsement.

**What we already have.** The open-source harness with 17+ designs, `docs/ref/oss-*.md` notes per design.

**What's missing.** A broader design set, triage, writing, and upstream engagement.

**First demo.** A first edition covering the 17 designs we already run. Effort: 1–2 weeks.

**Hard parts / risks.** Being fair (some "violations" are intentional simplifications). Zero false positives.

**Odds: 15%.**

---

## 41. Pay per proven rule

**What it is.** Price the product per rule: customers pay for exactly the rules they need, and each comes with its proof bundle (citation, fault-isolation evidence, mutation evidence, version history).

**Why it would land.** VIP is sold today as a per-protocol, per-seat, all-or-nothing licence. Per-rule pricing with proofs is a radically transparent model only we can offer, because only we have the proof per rule.

**What we already have.** Rule IDs, proofs per rule, and the infrastructure to compile subsets.

**What's missing.** Packaging, licence enforcement, a storefront.

**First demo.** A pricing page and a generated per-rule proof bundle for one family. Effort: a few days for the mock-up.

**Hard parts / risks.** Customers may prefer simple pricing. Proofs must stay valid across versions.

**Odds: 10%.**

---

## 42. Run old kernels and old designs as a regression archive

**What it is.** A permanent public dataset of designs, kernels and traffic captures with known verdicts that any new simulator, model or checker must reproduce. It's a reference test fixture for the whole field: the "conformance suite for simulators and VIP".

**Why it would land.** It becomes the standard yardstick. Every new simulator gets measured on our archive, and our name is on it.

**What we already have.** The open-source harness, rule verdicts, kernels and guest images, the LRM clause maps from Carcilator.

**What's missing.** Packaging, hosting, versioning, a scorer.

**First demo.** A first release with 17 designs × verdicts, plus a scorer, with Verilator and Icarus scored against it. Effort: 1–2 weeks.

**Hard parts / risks.** Hosting cost, keeping proprietary models out of the public dataset (verdicts only).

**Odds: 8%.**

---

# Summary and ranking

## All ideas by odds (lowest = most unique to us)

| Rank | # | Idea | Odds |
|---|---|---|---|
| 1 | 13 | First fully open-source PCIe design on CertusPro-NX | 2% |
| 2 | 12 | Hard-IP simulation models from fuzzed bitstreams | 3% |
| 3 | 33 | Checking a fabricated chip from its layout | 3% |
| 4 | 36 | Spec → RTL → tape-out → verify the die | 3% |
| 5 | 30 | Full LLM accelerator in simulation with memory models | 5% |
| 6 | 34 | Kernel spec violations bisected through history | 5% |
| 7 | 10 | Compliance league table for real products | 7% |
| 8 | 11 | Rust models compiled to FPGA transactors | 8% |
| 9 | 28 | Hardware preservation | 8% |
| 10 | 32 | CXL IDE / TDISP attack lab | 8% |
| 11 | 37 | Signal integrity merged with protocol rules | 8% |
| 12 | 42 | Regression archive for the field | 8% |
| 13 | 5 | Formal proof of rule specificity | 10% |
| 14 | 6 | Executable interoperability matrices | 10% |
| 15 | 15 | Rule-to-RTL blame | 10% |
| 16 | 25 | Boot a whole PC in simulation | 10% |
| 17 | 29 | Memory exploration for LLM accelerators | 10% |
| 18 | 35 | Generate the hardware from the model | 10% |
| 19 | 39 | Official executable reference | 10% |
| 20 | 41 | Pay per proven rule | 10% |
| 21 | 8 | $0 protocol analyser | 10% |
| 22 | 7 | Same checker in simulation and silicon | 12% |
| 23 | 22 | Hardware-debugging benchmark | 12% |
| 24 | 31 | Malicious-device fuzzing | 12% |
| 25 | 2 | Errata found by disagreement | 15% |
| 26 | 4 | Signed compliance certificates | 15% |
| 27 | 9 | sigrok plugin | 15% |
| 28 | 14 | Whole-system time travel | 15% |
| 29 | 19 | GPU seed sweeps | 15% |
| 30 | 20 | Fork-at-state fault injection | 15% |
| 31 | 40 | Yearly compliance report | 15% |
| 32 | 3 | Rule-level spec diff | 20% |
| 33 | 16 | Testbench-quality scoring | 20% |
| 34 | 18 | Differential simulator fuzzing | 20% |
| 35 | 23 | Waveform-legality model | 20% |
| 36 | 26 | Virtual boards for driver developers | 20% |
| 37 | 27 | CI for open-source hardware | 20% |
| 38 | 17 | Agents targeting unhit rules | 25% |
| 39 | 24 | Self-closing loop | 25% |
| 40 | 38 | VIP on crates.io | 25% |
| 41 | 21 | Autonomous verification engineer | 30% |
| 42 | 1 | Spec-to-VIP compiler | 35% |

## The five worth betting on

1. **#33, checking a fabricated chip from its layout.** The most unique combination we own: the GDS reverse-engineering pipeline, Carcilator and the cited models. The headline writes itself.
2. **#13 with #12, fully open-source PCIe on CertusPro-NX.** It uses work almost nobody knows we did (Lattice fuzzing and the evaluation-IP crack). A first for the open-FPGA community.
3. **#7, the same checker in simulation and silicon.** Everyone in the chip industry wants pre- and post-silicon debug to share one vocabulary.
4. **#5 with #4, proven rule specificity and signed certificates.** Our differentiator goes from "tested hard" to "proven".
5. **#22, the hardware-debugging benchmark.** The corpus already exists as a by-product. Releasing it makes us the yardstick the AI labs report against.

## Cheapest to start (demo within 1–2 weeks from what's on main)

- **#3, rule-level spec diff:** PCIe history already exists.
- **#27, CI for open-source hardware:** the harness already runs 17+ designs.
- **#16, testbench-quality scoring:** mutation tooling exists, it needs SV operators.
- **#31, malicious-device fuzzing:** the vfio-user loop and fault injection already exist.
- **#20, fork-at-state fault injection:** it pays for itself immediately by speeding up our own mutation closure.
- **#40, yearly compliance report:** the first edition is mostly writing up what we already run.

## Dependencies between ideas

- **#20 (fork-at-state)** speeds up #15, #16, #19, #25, #30 and #34.
- **#12 (hard-IP model)** is the step before #13 (open-source PCIe on CertusPro-NX).
- **#35 (generate RTL)** comes before #36 (tape-out). #36 then uses #7 and #33 to verify the die.
- **#22 (benchmark)** supplies training and evaluation data for #23.
- **#1 (spec compiler)** plus **#24 (self-closing loop)** together turn the library into a factory.
- **#7 (silicon checkers)** is the base for **#8 (protocol analyser)** and **#11 (transactors)**.
- **#2 (errata)** and **#39 (official reference)** reinforce each other's standing with standards bodies.

## Caveats

- Odds are judgment, not data. None of these has been checked against the literature or the market; do a short prior-art search before building any of them.
- Several ideas (#12, #13) touch legally sensitive ground: decrypted evaluation IP, or reverse-engineered hard blocks. Only clean-room behaviour models should be published, after legal review.
- Hardware ideas (#7, #8, #11, #13, #36) need FPGA or board access. The U250 is currently off the bus, so re-seating it or using a second host is a prerequisite.
- Ideas that publish findings about third parties (#10, #34, #40) need zero false positives and responsible-disclosure etiquette.
