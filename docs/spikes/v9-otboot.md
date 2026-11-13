# v9-otboot: OpenTitan at the LRM default boots to the first SW line, then stalls: why

Lane `v9-otboot` (2026-11-13), base cc56d770. CPUs 28-31, count-based metrics only. Scratch `/mnt/ssd/carc-lanes/v9-otboot`.
Builds used: two OpenTitan harness builds (b1 census + probes, b1b boot-ROM load/store/instruction probes), both at `/mnt/bulk/carc-bench/v9-otboot/b1`.

## 1. Corrections to v9-xarrf section 5 (the census was over-read)

* The "X for the whole run" census lists (`xalways`, 52 386 names) are dominated by variables the native model never materialises
  (`unused_sig`, `d_o` of generic flops, inlined `core_rst_n = Stub ? '0 : rst_ni` with `rst_ni` known, `racl_policies_i` ...). A variable that is
  inlined into its readers keeps its initial X in the census. **Do not read "X in every sample" as X in the design.**
* pwrmgr's `u_slow_fsm.state_q` is **not** X natively: probes (`+probe2`, b1) show it reset at t=15 (`rst_slow_ni` X -> 0 at t=15, a real negedge)
  and walk 0000100010 -> 0110101111 (t=6655) -> ... -> 0011011010 (t=7255, `slow_req=1`); interpreter and native agree event for event on
  the first 160 monitor lines (`MON`), and rstmgr/pwrmgr register files (`control_main_pd_n_qs`, `reset_info_por_qs`) hold their reset value 1 from t=15.
* The reducer for the slow FSM alone (`pwrmgr_slow_fsm` + a clock/reset X -> 0 at t=15 with the clock edge in the same time step, both orders)
  gives the same final state in interpreter and native. No engine defect on that path (hypotheses 1 and 2 of v9-xarrf are closed).
* No load by the Ibex data port returns X in 80 000 clocks (`XLOAD` probe: 0 lines).

## 2. What the boot ROM does at the stall (ROM decoded)

`rom.vmem` is stored scrambled. A tiny testbench around the real `rom_ctrl_scrambled_rom` (interpreter, 40 s) reads every logical word:
`/mnt/ssd/carc-lanes/v9-otboot/romdump/rom.hex` (8192 words), validated against the instruction words the b1 model fetched at 0xabe8..0xac04.
Disassembled with `llvm-objdump-19 -d --mattr=+c,+m,+zicsr,+zba,+zbb` (`rom.dis`).

* 0x8080: register clear, then OTP window reads (`0x40130800 + 0xdc` = lc state ...), **entropy complex enable** at 0x8120..0x814e
  (entropy_src CONF 0x41160024 = 0x02649999, MODULE_ENABLE 0x41160020 = 6, csrng CTRL 0x41150014 = 0x9666, edn0 CTRL 0x41170014 = 0x9966).
* 0x8240 `main`: first SW line (`InBootRom` store to 0x411f0080 at n=76 511, tick 765 125, as Verilator), ROM_EXEC_EN read at OTP 0x104
  (0xffffffff) and CPUCTRL at 0x108 (0x1): both **correct** (checked in a reducer around the real `otp_ctrl`: `RD 904 = ffffffff, 908 = 1`, vmem words 0x82/0x84).
* 0xabb2: a hardened 1000-iteration fill (two stores of 0xffffffff per iteration, 11 clocks each = 11 000 clocks, n = 76 700 .. 87 700). Not the stall.
* then `jal 0x9692` at 0x83c2: **polls the flash_ctrl STATUS register (base 0x41000000 + 0x174, field `init_wip` bit 4) after writing INIT**; the pc samples at
  n >= 88 000 are this loop (0x96xx/0x97xx = poll + status read, 0xade2 = memcpy, 0x9ce4 = a ret). Verilator leaves this loop within ~6 800 clocks
  (the InTest line is at n = 94 513), ours never does (130 000+ clocks).

## 3. Why flash init does not finish (in progress)

`init_wip = flash_phy_busy | ctrl_init_busy`. After INIT the flash lcmgr requests the OTP flash keys (`flash_otp_key_i`), the OTP KDI needs
`kdi_en_i = pwr_otp_o.otp_done` and then entropy from EDN (`FetchEntropySt`), EDN needs csrng and entropy_src (enabled by the ROM at 0x8120).
The flash macro model itself initialises correctly at t = 9015 (both interpreter runs: default and `--x-initial 0`).
