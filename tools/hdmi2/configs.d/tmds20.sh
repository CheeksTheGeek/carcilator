# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# HDMI 2.0 TMDS end to end (rtl/hdmi2_ref/tb_hdmi20.sv): scrambling, TMDS bit clock ratio, SCDC polling and Read Request. Format: see tools/hdmi2/run_all.sh.
CONFIGS+=(
  "scr_lo|tmds20|-G TMDS_PS=5000 -G SCR=1 -G RATIO40=0 -G FRAMES=40 -G NPOLL=6"
  "scr_slow|tmds20|-G TMDS_PS=40000 -G SCR=1 -G FRAMES=40"
  "scr_hi|tmds20|-G TMDS_PS=2900 -G SCR=1 -G RATIO40=1 -G MAXRATE=120 -G FRAMES=40 -G NPOLL=6"
  "scr_rr|tmds20|-G TMDS_PS=5000 -G SCR=1 -G RR=1 -G RRCAP=1 -G FRAMES=40"
  "plain20|tmds20|-G TMDS_PS=40000 -G SCR=0 -G FRAMES=40 -G NPOLL=2"
  "nosc|tmds20|-G TMDS_PS=40000 -G SCR=0 -G HF=1 -G SCDC=0 -G FRAMES=40 -G NPOLL=1"
)
N20="frames>=40,pix_compared>=1000,sscps>=30,scrambled,scdc_reads>=8,scdc_writes>=3,flags_cleared"
RUNS+=(
  "scr_lo|PASS||$N20|"
  "scr_hi|PASS||$N20|"
  "scr_rr|PASS||$N20,rr_serviced|"
  "scr_slow|PASS||$N20|"
  "plain20|PASS||frames>=40,pix_compared>=1000,scdc_reads>=3,scdc_writes>=2|"
  "nosc|PASS||frames>=40,pix_compared>=1000|"
)

# fault runs (HDMI2-R13 with R4: a clock that resumes 120 ms after the write also starts the scrambled video later than 100 ms after Scrambling_Enable, both in the same write):
# fault runs: each is caught by exactly its rule (the HDMI RULES line lists that id and no other)
RUNS+=(
  "scr_lo|FAIL:HDMI2-R5|+FAULT=4"
  "scr_lo|FAIL:HDMI2-R6|+FAULT=5"
  "scr_lo|FAIL:HDMI2-R7|+FAULT=6"
  "scr_lo|FAIL:HDMI2-R8|+FAULT=7"
  "scr_lo|FAIL:HDMI2-R9|+FAULT=8"
  "scr_lo|FAIL:HDMI2-R10|+FAULT=9"
  "scr_lo|FAIL:HDMI2-R11|+FAULT=10"
  "scr_slow|FAIL:HDMI2-R4|+FAULT=3"
  "scr_lo|FAIL:HDMI2-S3|+FAULT=11"
  "scr_lo|FAIL:HDMI2-S8|+FAULT=17"
  "scr_rr|FAIL:HDMI2-S16|+FAULT=13"
  "scr_lo|FAIL:HDMI2-S6|+SINK_BUG=1"
  "scr_lo|FAIL:HDMI2-S14|+SINK_BUG=2"
  "scr_hi|FAIL:HDMI2-R1|+FAULT=1"
  "scr_hi|FAIL:HDMI2-R2|+FAULT=2"
  "scr_hi|FAIL:HDMI2-R12|+FAULT=14"
  "scr_hi|FAIL:HDMI2-R13,HDMI2-R4|+FAULT=15"
  "scr_rr|FAIL:HDMI2-Q3|+FAULT=19 +RR_FAULT=2"
  "scr_rr|FAIL:HDMI2-Q4|+FAULT=19 +RR_FAULT=3"
  "nosc|FAIL:HDMI2-S1|+FAULT=18"
)
