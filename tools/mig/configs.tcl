# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
create_project -in_memory -part xcu250-figd2104-2L-e
proc mk {name props} {
  create_ip -name ddr4 -vendor xilinx.com -library ip -module_name $name -dir ./ip
  set ip [get_ips $name]
  foreach {k v} $props { if {[catch {set_property $k $v $ip} e]} { puts "PROPERR $name $k $v" } }
  set f [open ${name}_props.txt w]
  foreach p [lsort [list_property $ip CONFIG.*]] { puts $f "$p = [get_property $p $ip]" }
  close $f
  if {[catch {generate_target {instantiation_template} $ip} e]} { puts "GENERR $name $e" }
  puts "DONE $name [get_property CONFIG.C0.DDR4_DataWidth $ip] [get_property CONFIG.C0.DDR4_AxiSelection $ip] [get_property CONFIG.C0.DDR4_PhyClockRatio $ip] [get_property CONFIG.C0.DDR4_Ecc $ip]"
}
set base [list]
# x64 components (8 x8 parts), native app interface, 4:1
mk mig_x64_native [concat $base [list CONFIG.C0.DDR4_DataWidth 64 CONFIG.C0.DDR4_AxiSelection false]]
# x72 components (9 x8 parts, ECC), native
mk mig_x72_native [concat $base [list CONFIG.C0.DDR4_DataWidth 72 CONFIG.C0.DDR4_Ecc true CONFIG.C0.DDR4_AxiSelection false]]
# x64 components, AXI4 slave
mk mig_x64_axi [concat $base [list CONFIG.C0.DDR4_DataWidth 64 CONFIG.C0.DDR4_AxiSelection true CONFIG.C0.DDR4_AxiIDWidth 4]]
# x72 components, AXI4 slave, ECC
mk mig_x72_axi [concat $base [list CONFIG.C0.DDR4_DataWidth 72 CONFIG.C0.DDR4_Ecc true CONFIG.C0.DDR4_AxiSelection true CONFIG.C0.DDR4_AxiIDWidth 4]]
# x16 parts: 4 x16 = x64, native, with the user-refresh / ZQ-calibration ports
mk mig_x64_x16part [list CONFIG.C0.DDR4_MemoryPart MT40A256M16GE-075E CONFIG.C0.DDR4_DataWidth 64 CONFIG.C0.DDR4_UserRefresh_ZQCS true]
# single-ended system clock, no user refresh, x64 native
mk mig_x64_se [concat $base [list CONFIG.C0.DDR4_DataWidth 64 CONFIG.System_Clock No_Buffer]]
# multi-rank options (PG150: one cs_n, cke, odt per rank): the DIMM memory types are valid at 833..1600 ps only
set mr [list CONFIG.C0.DDR4_TimePeriod 1071 CONFIG.C0.DDR4_InputClockPeriod 9996]
# two UDIMM slots: 2 ranks, x64
mk mig_x64_dual [concat $mr [list CONFIG.C0.DDR4_MemoryType UDIMMs CONFIG.C0.DDR4_Slot Dual CONFIG.C0.DDR4_DataWidth 64 CONFIG.C0.DDR4_AxiSelection false]]
# dual rank RDIMM with ECC: 2 ranks, x72
mk mig_x72_rdimm [concat $mr [list CONFIG.C0.DDR4_MemoryType RDIMMs CONFIG.C0.DDR4_DataWidth 72 CONFIG.C0.DDR4_Ecc true CONFIG.C0.DDR4_AxiSelection false]]
# two LRDIMM slots: 4 ranks, x72 ECC
mk mig_x72_quad [concat $mr [list CONFIG.C0.DDR4_MemoryType LRDIMMs CONFIG.C0.DDR4_Slot Dual CONFIG.C0.DDR4_DataWidth 72 CONFIG.C0.DDR4_Ecc true CONFIG.C0.DDR4_AxiSelection false]]
