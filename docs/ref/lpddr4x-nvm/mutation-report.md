<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# LPDDR4X-NVM checker: mutation report

`tools/lpddr4x-nvm/mutate.sh` offsets, for each of the 78 rules whose limit is resolved from `timing.toml`, the picosecond arm and the clock-count arm of the
limit the checker uses by +1 and -1 (`LP4NVM_MUTATE=rule:<id>:ps|nck:<delta>`, crates/lpddr4x-nvm/src/mutation.rs, cargo feature `mutation`), and runs the CHK
suite, then the exact / kat / smoke / scenario suites. Raw results: `tools/lpddr4x-nvm/mutation-results.tsv`; table: `tools/lpddr4x-nvm/mutation_table.py`.

**312 mutants: 152 killed by CHK, 43 killed by the exact / kat suites, 117 equivalent, 0 unexplained.**

* 107 equivalent mutants offset an arm that the limit does not have (`ps = 0` or `nck = 0`): +-1 of an absent arm is a limit nobody asked for (+1 makes a
  new 1 ps / 1 nCK requirement that every test clock already meets, -1 makes a negative one).
* 10 equivalent mutants offset a clock-count arm no legal stimulus separates from the ps arm: tRCD nCK -1 (the arm, 4, is the length of ACT-1 + ACT-2),
  tZQRESET nCK +-1 (3 nCK binds only above a 16.7 ns clock), tZQLAT nCK -1 (8 nCK ties with 30 ns at the slowest grade clock, 3.75 ns), tXCBT_Short /
  Middle / Long nCK +-1 (5 nCK binds only above 40 / 50 ns clocks, and is the same window from the same edge as tXP, 5 nCK). Clocks slower than the
  slowest grade are legal (JESD326-4A §4.25 gives only a minimum) but outside the speed table; they are not exercised.

Cell letters: K = killed by the CHK suite, F = killed by another suite, e = equivalent (above), `?` = not run. A cell is `+1/-1`.

| rule | nCK arm | ps arm |
|---|---|---|
| CK_change | K/K | F/F |
| MRR_to_MRW | K/K | e/e |
| RD_to_CKEL | e/e | K/K |
| RD_to_MRR | K/K | e/e |
| RD_to_MRW | K/K | e/e |
| tCACD | K/K | e/e |
| tCAENT | e/e | K/K |
| tCCD | K/K | e/e |
| tCCD_MPC | K/K | e/e |
| tCH_abs | e/e | K/K |
| tCK_abs | e/e | K/F |
| tCKCKEH | K/K | K/K |
| tCKE | K/K | K/K |
| tCKE_DEVRST | e/e | K/K |
| tCKEHCS | K/K | K/K |
| tCKEHDQS | e/e | K/K |
| tCKELCK | K/K | K/K |
| tCKELCS | K/K | K/K |
| tCKFSPE | K/K | F/F |
| tCKLCSH | e/e | K/K |
| tCKLCSL | e/e | K/K |
| tCKPRECS | K/K | F/F |
| tCKPSTCS | K/K | F/F |
| tCL_abs | e/e | K/K |
| tCMDCKE | K/K | K/K |
| tCS_VREF | K/K | e/e |
| tCSCKE | e/e | K/K |
| tCSCKEH | e/e | K/K |
| tCSHCKH | e/e | K/K |
| tCSHI_1 | e/e | K/K |
| tCSHI_2 | e/e | K/K |
| tCSLCKH | e/e | K/K |
| tDHtrain | e/e | K/K |
| tDQSCKE | e/e | K/K |
| tDStrain | e/e | K/K |
| tFC_Long | e/e | F/F |
| tFC_Middle | e/e | F/F |
| tFC_Short | e/e | F/F |
| tIHD | e/e | K/K |
| tINIT1 | e/e | K/K |
| tINIT2 | e/e | K/K |
| tINIT3 | e/e | K/K |
| tINIT4 | K/K | e/e |
| tINIT5 | e/e | K/K |
| tISU | e/e | K/K |
| tLP4RH | e/e | K/K |
| tLP4RP | e/e | K/K |
| tMRD | K/K | F/F |
| tMRR | K/K | e/e |
| tMRRI | K/K | K/K |
| tMRW | K/K | F/F |
| tMRWCKEL | K/K | K/K |
| tPW_RST | e/e | K/K |
| tRC | K/K | F/F |
| tRCD | K/e | K/F |
| tRCN | K/K | F/F |
| tRRD | K/K | e/e |
| tRRDN | K/K | e/e |
| tRTRRD | K/K | e/e |
| tSDO | K/K | F/F |
| tSPI_CK | e/e | K/K |
| tSPI_CKH | e/e | K/F |
| tSPI_CKL | e/e | K/F |
| tSPR | e/e | K/K |
| tVRCG_DISABLE | e/e | F/F |
| tVRCG_ENABLE | e/e | F/F |
| tVREFCA_LONG | e/e | K/K |
| tVREFCA_SHORT | e/e | K/K |
| tXCBT_Long | e/e | K/K |
| tXCBT_Middle | e/e | K/K |
| tXCBT_Short | e/e | K/K |
| tXP | K/K | K/K |
| tZQCAL | K/e | F/F |
| tZQLAT | K/e | K/F |
| tZQRESET | e/e | F/F |
| VREF_time_Long | e/e | F/F |
| VREF_time_Middle | e/e | F/F |
| VREF_time_Short | e/e | F/F |
