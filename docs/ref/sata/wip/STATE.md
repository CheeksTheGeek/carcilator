# SATA lane state

COMPLETE for the scope stated in docs/ref/sata/README.md (not done, stated there: SV host reference, SV NCQ / PIO-out / ATAPI / power states, LiteSATA RTL at the pins, AHCI).
Final evidence (see the lane report): cargo test 160 passed, clippy -D warnings clean for sata and sata-carc (tools/sata/test.sh), run_all.sh 129 of 129 (model 85, SV ref 36, speed pairs 8),
mutation 129 + 548 mutants 0 unexplained, LiteSATA own tests 50 passed + CRC / scrambler differential.
Scratch: /mnt/bulk/carc-scratch-models/sata/{out,out2,out3,oss,tmp}; build: CARGO_TARGET_DIR=/mnt/bulk/carc-target/sata.
