# Vivado (batch): generate the qdma (QDMA Subsystem for PCI Express, PG302) IP v5.1 for xcu250 in the variants below and write each
# variant's CONFIG dump (<name>_props.txt) and instantiation template (<name>/<name>.veo). Nothing generated is committed;
# tools/qdma/ports_table.py turns the templates into docs/ref/qdma_ports.md.
create_project -in_memory -part xcu250-figd2104-2L-e
proc mk {name props} {
  file mkdir ./ip
  create_ip -name qdma -vendor xilinx.com -library ip -version 5.1 -module_name $name -dir ./ip
  set ip [get_ips $name]
  # one property at a time, in order: the legal values depend on the ones set before them
  foreach {k v} $props { if {[catch {set_property $k $v $ip} e]} { puts "PROPERR $name $k=$v $e" } }
  set f [open ${name}_props.txt w]
  foreach p [lsort [list_property $ip CONFIG.*]] { puts $f "$p = [get_property $p $ip]" }
  close $f
  generate_target {instantiation_template} $ip
  puts "DONE $name [get_property CONFIG.axi_data_width $ip] [get_property CONFIG.dma_intf_sel_qdma $ip] sriov=[get_property CONFIG.SRIOV_CAP_ENABLE $ip] byp=[get_property CONFIG.dsc_byp_mode $ip]"
}
set common {CONFIG.mode_selection Advanced CONFIG.pl_link_cap_max_link_speed 8.0_GT/s}
mk qdma_mm_st512        [concat $common {CONFIG.pl_link_cap_max_link_width X16 CONFIG.axi_data_width 512_bit CONFIG.dma_intf_sel_qdma AXI_MM_and_AXI_Stream_with_Completion}]
mk qdma_mm_st512_sriov  [concat $common {CONFIG.pl_link_cap_max_link_width X16 CONFIG.axi_data_width 512_bit CONFIG.dma_intf_sel_qdma AXI_MM_and_AXI_Stream_with_Completion CONFIG.SRIOV_CAP_ENABLE true CONFIG.PF0_SRIOV_CAP_INITIAL_VF 4 CONFIG.PF1_SRIOV_CAP_INITIAL_VF 4 CONFIG.PF2_SRIOV_CAP_INITIAL_VF 4 CONFIG.PF3_SRIOV_CAP_INITIAL_VF 4}]
mk qdma_mm512           [concat $common {CONFIG.pl_link_cap_max_link_width X16 CONFIG.axi_data_width 512_bit CONFIG.dma_intf_sel_qdma AXI_MM}]
mk qdma_st512           [concat $common {CONFIG.pl_link_cap_max_link_width X16 CONFIG.axi_data_width 512_bit CONFIG.dma_intf_sel_qdma AXI_Stream_with_Completion}]
mk qdma_mm_st256        [concat $common {CONFIG.pl_link_cap_max_link_width X8 CONFIG.axi_data_width 256_bit CONFIG.dma_intf_sel_qdma AXI_MM_and_AXI_Stream_with_Completion}]
mk qdma_mm_st128        [concat $common {CONFIG.pl_link_cap_max_link_width X4 CONFIG.axi_data_width 128_bit CONFIG.dma_intf_sel_qdma AXI_MM_and_AXI_Stream_with_Completion}]
mk qdma_mm_st512_byp    [concat $common {CONFIG.pl_link_cap_max_link_width X16 CONFIG.axi_data_width 512_bit CONFIG.dma_intf_sel_qdma AXI_MM_and_AXI_Stream_with_Completion CONFIG.dsc_byp_mode Descriptor_bypass_and_internal CONFIG.dsc_bypass_rd_out true CONFIG.dsc_bypass_wr_out true}]
mk qdma_st512_byp       [concat $common {CONFIG.pl_link_cap_max_link_width X16 CONFIG.axi_data_width 512_bit CONFIG.dma_intf_sel_qdma AXI_Stream_with_Completion CONFIG.dsc_byp_mode Descriptor_bypass_and_internal CONFIG.dsc_bypass_rd_out true CONFIG.dsc_bypass_wr_out true}]
