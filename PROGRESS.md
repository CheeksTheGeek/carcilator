# v9-heldwk progress
- Part 1 done: non-idempotent comb units are event-driven (`DynReason::NonIdempotent`); `Unit::covered` follows chains of constant extracts; reducers xheldwk.sv, xidem2d.sv.
- Part 2: premise wrong (every benchmark design flattens before seqconst: already per instance); reducer xinstconst.sv; OpenPiton finding: v9-xconst fold is +2.5 % instructions there.
- Left: final gates (fmt/clippy done; full CARC_XB_CHECK=1 test of carc-codegen-native + carc-opt running), hand-back.
