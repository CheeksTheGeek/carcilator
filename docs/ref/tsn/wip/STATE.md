# TSN family: state and resume notes (lane tsn)

Plan (slices; each ends in a commit):
1. skeleton, rule catalogue, GCL scheduler (8.6.9) + port checker, SV reference, Carcilator monitor, run_all, mutate, sweep  [in progress]
2. credit-based shaper (8.6.8.2, 34, Qdx), transmission selection (8.6.8), VLAN/PCP/traffic-class tables (6.9.3, 8.6.6)
3. frame preemption (8.6.8.4 hold/release, 6.7.2, 802.3br via eth::merge)
4. PSFP (8.6.5, 8.6.10): stream filter, stream gate, flow meter, max SDU
5. gPTP (802.1AS-2025): messages, intervals, pdelay, NRR, asCapable, BMCA, timing limits
6. bridge-port and end-station models; version history; compliance map
7. open-source RTL (tools/oss/tsn.sh, docs/ref/oss-tsn.md)
8. mutation to zero unexplained, 20-seed sweep, final gates

Spec extracts: /mnt/ssd/carc-models-specs/ethernet/IEEE-802.1{Q-2022,AS-2025,Qcw-2023,Qdj-2024,Qdx-2024,Qdy-2025}.txt (pdftotext -layout)
Scratch: /mnt/bulk/carc-scratch-models/tsn (rd.sh prints a filtered line range of an extract), target /mnt/bulk/carc-target/tsn
OSS candidate: fast-codesign/OpenTSN3.4 (Mulan PSL v2) cloned in scratch; its sim flow is VCS/Verdi + Altera libs (check feasibility with iverilog/verilator);
alternative Pilszje/TSN-NI (SystemVerilog, 802.1Qbv NI, AGPL-3.0)
