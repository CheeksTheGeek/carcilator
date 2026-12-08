#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# Build the E2E testbench of one Agilex EMIF shell under Carcilator: the port-exact shell (tools/agilexemif/gen_shell.py <config>), its testbench nets, the foreign
# controller core of crates/ddr4-mig-carc (DDR4, with the DDR4 component models) crates/ddr5-mc-carc (DDR5) crates/lpddr5-mc-carc (LPDDR5) or crates/lpddr4-mc-carc (LPDDR4), behind the DFI PHY module of crates/dfi-phy-carc,
# and rtl/agilex_emif/tb_agilex.sv (the SV reference; agx7fi_ddr4: Avalon-MM core agilex_fi_core.sv and tb_agx7fi.sv).
# Usage: tools/agilexemif/build.sh <agx5_ddr4|agx5_ddr5|agx5_lpddr5|agx5_lpddr4|agx7m_ddr4|agx7m_ddr5|agx7m_lpddr5|agx7fi_ddr4> <out dir>      Run: <out dir>/obj/Vtb [+DDR4_PATH=fast] +DDR4_UNINIT=zero [+NOPS=..] [+SEED=..]
#   [+MFAULT=n] [+AGX_FAULT=n] [+RESV=1 +AGX_ALLOW=BTYPE-1] [+NONARROW=1 +AGX_NARROW=0]
# Env: CARC, CARC_SRC (see LANE-RULES), CPUS (taskset list, default 3), CARC_TAG (target dir prefix, default agilexemif), TMPDIR.
set -eu
HERE=$(cd "$(dirname "$0")/../.." && pwd)
CFG=$1; OUT=$2
CARC=${CARC:-/mnt/bulk/carc-target/models-bin-e97c/release/carcilator}
CARC_SRC=${CARC_SRC:-/mnt/bulk/carc-scratch-models/carc-e97c}
CPUS=${CPUS:-3}
[ -f "$CARC_SRC/crates/carcilator-rt/Cargo.toml" ] || { echo "CARC_SRC=$CARC_SRC has no crates/carcilator-rt"; exit 1; }
export PATH=/root/.cargo/bin:$PATH
export TMPDIR=${TMPDIR:-/mnt/bulk/carc-scratch-models/agilexemif/tmp}
mkdir -p "$TMPDIR" "$OUT"
OUT=$(cd "$OUT" && pwd)
case $CFG in
  agx5_*) FAM=AGX5;; agx7m_*) FAM=AGX7M;; agx7fi_*) FAM=AGX7FI;; *) echo "unknown config $CFG"; exit 1;;
esac
case $CFG in *_ddr4) MEM=DDR4;; *_ddr5) MEM=DDR5;; *_lpddr5) MEM=LPDDR5;; *_lpddr4) MEM=LPDDR4;; esac
python3 -I "$HERE/tools/agilexemif/gen_shell.py" "$CFG" --name agilex_emif_0 -o "$OUT/shell.sv" --tb "$OUT"
python3 -I "$HERE/tools/agilexemif/check_ports.py" "$OUT/shell.sv" "$CFG"
# the port list re-derived from the guide's text (not the JSON the generator reads): LPDDR4 (Agilex 5 UG-817467 Tables 70-100)
case $CFG in agx5_lpddr4) python3 -I "$HERE/tools/agilexemif/check_guide.py" LPDDR4 "$OUT/shell.sv";; agx7fi_ddr4) python3 -I "$HERE/tools/agilexemif/check_guide.py" FI "$OUT/shell.sv";; esac
CORE="$HERE/rtl/agilex_emif/agilex_ddr4_core.sv"; TBSV="$HERE/rtl/agilex_emif/tb_agilex.sv"
case $CFG in agx7fi_*) CORE="$HERE/rtl/agilex_emif/agilex_fi_core.sv"; TBSV="$HERE/rtl/agilex_emif/tb_agx7fi.sv";; esac
export CARCILATOR_CODEGEN=native
export CARCILATOR_TARGET_DIR=${CARCILATOR_TARGET_DIR:-/mnt/bulk/carc-target/${CARC_TAG:-agilexemif}-$CFG}
cd "$OUT"
if [ "$MEM" = DDR4 ]; then
  for c in ddr4-carc ddr4-mig-carc; do sed "s|@CARC_RT@|$CARC_SRC/crates/carcilator-rt|" "$HERE/crates/$c/Cargo.toml.in" > "$HERE/crates/$c/Cargo.toml"; done
  python3 -I "$HERE/tools/ddr4/gen_shell.py" 8 4 DDR4-2666U --tck 750 --name ddr4_comp -o "$OUT/comp.sv"
  exec taskset -c "$CPUS" "$CARC" --binary --build --no-self-profile -Mdir obj --top-module tb -Wno-fatal -Wno-MULTIDRIVEN -D$FAM -DDDR4 \
    -I"$HERE/rtl/ddr4_mig" -I"$OUT" "$OUT/comp.sv" "$HERE/rtl/ddr4_mig/ddr4_mig_cores.sv" "$CORE" "$OUT/shell.sv" "$TBSV" \
    --rust-dep ddr4-carc="$HERE/crates/ddr4-carc" --rust-dep ddr4-mig-carc="$HERE/crates/ddr4-mig-carc"
elif [ "$MEM" = LPDDR4 ]; then
  # LPDDR4 link of the configuration: Agilex 5 = LPDDR4-3200 8 Gb at DFI 1:2 (the 625 ps clock, 1250 ps DFI clock)
  for c in dfi-phy-carc lpddr4-mc-carc; do sed "s|@CARC_RT@|$CARC_SRC/crates/carcilator-rt|" "$HERE/crates/$c/Cargo.toml.in" > "$HERE/crates/$c/Cargo.toml"; done
  AGXT=${AGX_CARGO_TARGET:-/mnt/bulk/carc-target/lp4e2e-cargo}
  (cd "$HERE/crates/dfi-phy-carc" && CARGO_TARGET_DIR=$AGXT taskset -c "$CPUS" cargo build -j2 --release --bin dfi_params 2>&1 | tail -2)
  $AGXT/release/dfi_params lpddr4 2 625 3200 8 > "$OUT/dfi_params.svh"
  exec taskset -c "$CPUS" "$CARC" --binary --build --no-self-profile -Mdir obj --top-module tb -Wno-fatal -D$FAM -DLPDDR4 \
    -I"$OUT" -I"$HERE/rtl/dfi_ref" "$HERE/rtl/dfi_ref/dfi_phy.sv" "$HERE/rtl/agilex_emif/agilex_lpddr4_core.sv" "$OUT/shell.sv" "$HERE/rtl/agilex_emif/tb_agilex.sv" \
    --rust-dep dfi-phy-carc="$HERE/crates/dfi-phy-carc" --rust-dep lpddr4-mc-carc="$HERE/crates/lpddr4-mc-carc"
elif [ "$MEM" = LPDDR5 ]; then
  # LPDDR5 link of the configuration: Agilex 5 = bank group architecture at DFI 1:4 (6400 Mbps); M-Series = 16-bank architecture at DFI 1:2 (3200 Mbps)
  case $CFG in agx5_*) LP="1 4 1250 6400 bg";; *) LP="1 2 1250 6400 b16";; esac
  for c in dfi-phy-carc lpddr5-mc-carc; do sed "s|@CARC_RT@|$CARC_SRC/crates/carcilator-rt|" "$HERE/crates/$c/Cargo.toml.in" > "$HERE/crates/$c/Cargo.toml"; done
  AGXT=${AGX_CARGO_TARGET:-/mnt/bulk/carc-target/lpddr5e2e-cargo}
  (cd "$HERE/crates/dfi-phy-carc" && CARGO_TARGET_DIR=$AGXT taskset -c "$CPUS" cargo build -j2 --release --bin dfi_params 2>&1 | tail -2)
  # shellcheck disable=SC2086
  $AGXT/release/dfi_params lpddr5 $LP > "$OUT/dfi_params.svh"
  exec taskset -c "$CPUS" "$CARC" --binary --build --no-self-profile -Mdir obj --top-module tb -Wno-fatal -D$FAM -DLPDDR5 \
    -I"$OUT" -I"$HERE/rtl/dfi_ref" "$HERE/rtl/dfi_ref/dfi_phy.sv" "$HERE/rtl/agilex_emif/agilex_lpddr5_core.sv" "$OUT/shell.sv" "$HERE/rtl/agilex_emif/tb_agilex.sv" \
    --rust-dep dfi-phy-carc="$HERE/crates/dfi-phy-carc" --rust-dep lpddr5-mc-carc="$HERE/crates/lpddr5-mc-carc"
else
  for c in dfi-phy-carc ddr5-mc-carc; do sed "s|@CARC_RT@|$CARC_SRC/crates/carcilator-rt|" "$HERE/crates/$c/Cargo.toml.in" > "$HERE/crates/$c/Cargo.toml"; done
  (cd "$HERE/crates/dfi-phy-carc" && CARGO_TARGET_DIR=${AGX_CARGO_TARGET:-/mnt/bulk/carc-target/agilexemif-cargo} taskset -c "$CPUS" cargo build -j2 --release --bin dfi_params 2>&1 | tail -2)
  ${AGX_CARGO_TARGET:-/mnt/bulk/carc-target/agilexemif-cargo}/release/dfi_params ddr5 16 16 4800 B > "$OUT/dfi_params.svh"
  echo "localparam int P_REFSB = 0;" >> "$OUT/dfi_params.svh"
  echo "localparam int P_DENSITY = 16;" >> "$OUT/dfi_params.svh"
  exec taskset -c "$CPUS" "$CARC" --binary --build --no-self-profile -Mdir obj --top-module tb -Wno-fatal -D$FAM -DDDR5 \
    -I"$OUT" -I"$HERE/rtl/dfi_ref" "$HERE/rtl/dfi_ref/dfi_phy.sv" "$HERE/rtl/agilex_emif/agilex_ddr5_core.sv" "$OUT/shell.sv" "$HERE/rtl/agilex_emif/tb_agilex.sv" \
    --rust-dep dfi-phy-carc="$HERE/crates/dfi-phy-carc" --rust-dep ddr5-mc-carc="$HERE/crates/ddr5-mc-carc"
fi
