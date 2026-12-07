# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# HDMI 2.0 TMDS end to end (rtl/hdmi2_ref/tb_hdmi20.sv): scrambling, TMDS bit clock ratio, SCDC polling and Read Request. Format: see tools/hdmi2/run_all.sh.
CONFIGS+=(
  "scr_lo|tmds20|-G TMDS_PS=5000 -G SCR=1 -G RATIO40=0 -G FRAMES=40 -G NPOLL=6"
  "scr_slow|tmds20|-G TMDS_PS=40000 -G SCR=1 -G FRAMES=40"
  "scr_hi|tmds20|-G TMDS_PS=2900 -G SCR=1 -G RATIO40=1 -G MAXRATE=120 -G FRAMES=40 -G NPOLL=6"
  "scr_rr|tmds20|-G TMDS_PS=5000 -G SCR=1 -G RR=1 -G RRCAP=1 -G FRAMES=40 -G NPOLL=1"
  "plain20|tmds20|-G TMDS_PS=40000 -G SCR=0 -G FRAMES=40 -G NPOLL=2"
  "nosc|tmds20|-G TMDS_PS=40000 -G SCR=0 -G HF=1 -G SCDC=0 -G FRAMES=40 -G NPOLL=1"
)
N20="frames>=40,pix_compared>=1000,sscps>=30,scrambled,scdc_reads>=8,scdc_writes>=3,flags_cleared"
RUNS+=(
  "scr_lo|PASS||$N20|"
  "scr_hi|PASS||$N20|"
  "scr_rr|PASS||frames>=40,pix_compared>=1000,sscps>=30,scrambled,scdc_reads>=3,scdc_writes>=3,flags_cleared,rr_serviced|"
  "scr_slow|PASS||$N20|"
  "plain20|PASS||frames>=40,pix_compared>=1000,scdc_reads>=3,scdc_writes>=2|"
  "nosc|PASS||frames>=40,pix_compared>=1000|"
)

# FAULT=15: the clock resumes 120 ms after the ratio write that also enabled scrambling. ONE defect: Link20 attributes it to R13 only (link20.rs ratio_resume_late: the video that cannot
# start while the clock is off is a consequence, not a second R4 report). Test: link20_limits.rs r13_and_r4_one_clock_outage_is_one_defect.
# scr_rr: NPOLL=1 and fewer reads than N20: the sink raises ONE 0 to 1 flag transition (status events at the start of the clock), so there is exactly one Read Request and one
# Update Read (+ write-back + status read); more would need a flag set again, which this sink does not do.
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
  "scr_hi|FAIL:HDMI2-R13|+FAULT=15"
  "scr_rr|FAIL:HDMI2-Q3|+FAULT=19 +RR_FAULT=2"
  "scr_rr|FAIL:HDMI2-Q4|+FAULT=19 +RR_FAULT=3"
  "nosc|FAIL:HDMI2-S1|+FAULT=18"
)

# YCbCr 4:2:0 (7.1, rules Y1 .. Y6): hdmi_src CSP=3 sends the mapped 4:4:4 raster (CB / CR, Y, Y), AVI Y1 Y0 = 11; the foreign sink compares every mapped pixel with hdmi::ycc420::mapped_pixel
#   y420_8    8 bit, 312.5 Mcsc = 625 MHz pixel clock, ratio 1/10, scrambled
#   y420_10   10 bit (GCP CD = 5, HF-VSDB DC_30bit_420), 370 Mcsc, ratio 1/40
#   y420_10nd the same sink without DC_30bit_420 (Y4)
#   y420_pr   8 bit with pixel repetition 1 (every mapped pixel really sent twice, AVI PR = 1: Y2)
#   y420_lo   8 bit at 200 Mcsc = 400 MHz pixel clock (Y1)
CONFIGS+=(
  "y420_8|tmds20|-G TMDS_PS=3200 -G SCR=1 -G CSP=3 -G Y420=1 -G FRAMES=40 -G NPOLL=6"
  "y420_10|tmds20|-G TMDS_PS=2700 -G SCR=1 -G RATIO40=1 -G MAXRATE=120 -G CSP=3 -G DEPTH=30 -G Y420=1 -G FRAMES=40 -G NPOLL=6"
  "y420_10nd|tmds20|-G TMDS_PS=2700 -G SCR=1 -G RATIO40=1 -G MAXRATE=120 -G DC420=0 -G CSP=3 -G DEPTH=30 -G Y420=1 -G FRAMES=40 -G NPOLL=6"
  "y420_pr|tmds20|-G TMDS_PS=3200 -G SCR=1 -G CSP=3 -G PR=1 -G Y420=1 -G FRAMES=40 -G NPOLL=6"
  "y420_lo|tmds20|-G TMDS_PS=5000 -G SCR=1 -G CSP=3 -G Y420=1 -G FRAMES=40 -G NPOLL=6"
)
RUNS+=(
  "y420_8|PASS||$N20|"
  "y420_8|FAIL:HDMI2-Y3|+SRC_FAULT=40"
  "y420_8|FAIL:HDMI2-Y6|+INTERLACED=1"
  "y420_10|PASS||$N20|"
  "y420_10|FAIL:HDMI2-Y5|+SRC_FAULT=41"
  "y420_10nd|FAIL:HDMI2-Y4|"
  "y420_pr|FAIL:HDMI2-Y2|"
  "y420_lo|FAIL:HDMI2-Y1|"
)
