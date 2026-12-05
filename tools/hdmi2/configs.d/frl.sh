# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# FRL end-to-end configurations and runs (format: tools/hdmi2/run_all.sh). Time is scaled by 1000 (SCALE: 500 cycles of the 2000 ps character clock are one specification millisecond).
#   frl4   4 lanes, rate 6, the sink trains at every rate: clean runs, symbol / character errors (corrected, counted, no violation), every source fault, every sink fault
#   frl4fb the sink's link fails above FRL_Rate 5 (rate fallback 6 -> 5; T8 when the source does not leave rate 6)
#   frl4ffe the sink needs two TxFFE update requests at rate 6 (T9 when the source ignores them)
#   frl4end the sink never finishes training (T3 when the source ignores the FLT timer)
#   frl3   3 lanes, rate 2
CONFIGS+=(
  "frl4|frl|-G LANES=4 -G RATE0=6"
  "frl4fb|frl|-G LANES=4 -G RATE0=6 -G SINK_PASS_MAX=5"
  "frl4ffe|frl|-G LANES=4 -G RATE0=6 -G SINK_FFE=2"
  "frl4end|frl|-G LANES=4 -G RATE0=6 -G SINK_ENDLESS=1 -G RUN_CYC=300000"
  "frl3|frl|-G LANES=3 -G RATE0=2 -G SINK_PASS_MAX=2"
)
RUNS+=(
  "frl4|PASS|+FAULT=0|sbs>=20,lines>=6,tribytes>=100,locked>=4,accesses>=20,rate>=6|"
  "frl4|PASS|+FAULT=40|corrected>=2,lines>=6,locked>=4|"
  "frl4|PASS|+FAULT=41|corrected>=2,lines>=6,locked>=4|"
  "frl4|FAIL:HDMI21-F4|+FAULT=1||"
  "frl4|FAIL:HDMI21-F5|+FAULT=2||"
  "frl4|FAIL:HDMI21-F6|+FAULT=3||"
  "frl4|FAIL:HDMI21-F7|+FAULT=4||"
  "frl4|FAIL:HDMI21-F8|+FAULT=5||"
  "frl4|FAIL:HDMI21-F11|+FAULT=6||"
  "frl4|FAIL:HDMI21-F12|+FAULT=7||"
  "frl4|FAIL:HDMI21-F3|+FAULT=8||"
  "frl4|FAIL:HDMI21-F1|+FAULT=9||"
  "frl4|FAIL:HDMI21-F2|+FAULT=10||"
  "frl4|FAIL:HDMI21-R1|+FAULT=11||"
  "frl4|FAIL:HDMI21-T1|+FAULT=12||"
  "frl4|FAIL:HDMI21-T2|+FAULT=13||"
  "frl4|FAIL:HDMI21-T4|+FAULT=14||"
  "frl4|FAIL:HDMI21-T5|+FAULT=15||"
  "frl4|FAIL:HDMI21-T11|+FAULT=16||"
  "frl4|FAIL:HDMI21-T13|+FAULT=18||"
  "frl4|FAIL:HDMI21-T12|+FAULT=21||"
  "frl4|FAIL:HDMI21-F9|+FAULT=22||"
  "frl4|FAIL:HDMI21-F10|+FAULT=23||"
  "frl4|FAIL:HDMI21-T6|+SINK_FAULT=1||"
  "frl4|FAIL:HDMI21-T7|+SINK_FAULT=2||"
  "frl4|FAIL:HDMI21-L2|+SINK_FAULT=3||"
  "frl4|FAIL:HDMI21-R2|+SINK_FAULT=4 +FAULT=40||"
  "frl4|FAIL:HDMI21-R3|+SINK_FAULT=5||"
  "frl4|FAIL:HDMI21-L4|+SINK_FAULT=6||"
  "frl4fb|PASS|+FAULT=0|sbs>=20,lines>=6,rate>=5|"
  "frl4fb|FAIL:HDMI21-T8|+FAULT=19||"
  "frl4ffe|PASS|+FAULT=0|sbs>=20,lines>=6,rate>=6|"
  "frl4ffe|FAIL:HDMI21-T9|+FAULT=17||"
  "frl4end|FAIL:HDMI21-T3|+FAULT=20||"
  "frl3|PASS|+FAULT=0|sbs>=20,lines>=6,locked>=3,rate>=2|"
  "frl3|PASS|+FAULT=40|corrected>=2,lines>=6,locked>=3|"
)
