# v8-mask: masking waste of the EH1 hiperf BHT write port

Lane v8-mask, branch `lane/v8-mask` from `lane/v8-wake2` (705cbdc).

## Shape
`bht_bank_sel[i][k][j]` (2048 bodies) reads 6 variables (`bht_wr_en0..2`, `bht_wr_addr0..2`), ~37 ops: per port
`en[i] & (addr[3:0]==j) & (addr[7:4]==k)`, ORed. `bht_bank_wr_data` (2048 bodies) reads 7 (adds `data0..2`),
~29 ops: `mux(en2&..., d2, mux(en1&..., d1, d0))`, one 2-bit write into a 4096-bit variable. All are single-block
continuous assigns that differ only in constants. The address and the data move in most cycles, the enables rarely
(the enable is a bank bit of an 8-bit vector). A per-step input compare cannot help: the inputs really change.

## Fix: `carc_opt::guardq` (default on, `CARC_NO_GUARDQ=1` off, `CARC_GUARDQ_MIN` default 32, `CARC_GUARDQ_LOG=1|2`)
In a continuous-assign body, a whole-variable read whose every use is killed by a 1-bit enable (`x & y` with the
enable in `y`'s conjuncts, or the then-arm of a mux whose condition carries it), or flows only into total pure ops
that are themselves irrelevant, is redirected to a new variable `Q = en ? U : 0` (one new assign per (enable, U)
group). The bit select of the enable vector is also read from its own 1-bit variable. With the enable low `Q` and the
bit stay constant, so the 2048 steps are not woken; with it set `Q == U`, so every value is unchanged. Hooked next to
`seqconst` in `design.rs` (flat single-instance design, same exclusions; falls back to the original if the rewritten
design is not emitted statically or a new step is event-driven).
Exactness: two-state enables and reads only (an unknown enable is refused: the test `bhtmask_x.sv` shows native ==
interp with Z/X enables); no `/ % **` in the cone; a group is dropped when the body's written variable reaches the
guarded or enable variable through combinational logic (would close a loop; test `guardq_ripple.sv`).

## Tests (static_path.rs)
`write_port_decoders_run_only_for_the_addressed_entry` (64-entry reducer, red 8283/8283 cluster runs, green 8283/3401),
`write_port_decoders_over_unknown_enables_equal_the_interpreter`, `guarded_reads_do_not_close_a_loop_through_the_written_vector`.

## Same-binary A/B (instructions G, min of 5, stdout md5 identical; fb = CARC_NO_GUARDQ=1, fg = default)
| design | fb | fg |
|---|---|---|
| EH1 hiperf | 10.984 | 6.885 (-37.3 %) |
| EH1 asic | 10.765 | 10.740 (-0.2 %) |
| EH1 default | 7.978 | 7.817 (-2.0 %) |
| EL2 asic | 19.974 | 19.898 (-0.4 %) |
| EH2 default | 17.123 | 15.991 (-6.6 %) |
| E902 | 12.342 | 12.342 (no group, identical) |
| C906 | 5.481 | 5.425 (-1.0 %) |
| OpenTitan hello (min of 3) | 18.229 | 17.801 (-2.3 %) |
Minimum group size: 8 lost on EL2 (+0.5 %) and C906 (+0.7 %); 32 loses nowhere; 64 was +0.16 % on EL2. Effects of
+-0.5 % on the small designs are cluster-boundary perturbation, not mechanism.
