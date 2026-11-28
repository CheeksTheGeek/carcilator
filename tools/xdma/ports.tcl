# Vivado batch: generate the xdma (DMA/Bridge Subsystem for PCI Express, PG195) IP for xcu250 in the main variants and write
# each variant's CONFIG dump (<name>_props.txt) and instantiation template (<name>/<name>.veo). Nothing generated is committed;
# tools/xdma/ports_table.py turns the templates into docs/ref/xdma_ports.md.
create_project -in_memory -part xcu250-figd2104-2L-e
proc mk {name props} {
  create_ip -name xdma -vendor xilinx.com -library ip -module_name $name -dir ./ip
  set ip [get_ips $name]
  # one property at a time, in order: the legal widths depend on the link speed/width set before them
  foreach {k v} $props { if {[catch {set_property $k $v $ip} e]} { puts "PROPERR $name $k=$v $e" } }
  set f [open ${name}_props.txt w]
  foreach p [lsort [list_property $ip CONFIG.*]] { puts $f "$p = [get_property $p $ip]" }
  close $f
  generate_target {instantiation_template} $ip
  puts "DONE $name [get_property CONFIG.axi_data_width $ip] [get_property CONFIG.xdma_axi_intf_mm $ip] [get_property CONFIG.pl_link_cap_max_link_speed $ip] [get_property CONFIG.pl_link_cap_max_link_width $ip] lite=[get_property CONFIG.axilite_master_en $ip] byp=[get_property CONFIG.axist_bypass_en $ip] slv=[get_property CONFIG.xdma_axilite_slave $ip]"
}
set common {CONFIG.mode_selection Advanced CONFIG.functional_mode DMA CONFIG.pf0_device_id 9038}
# name  width  link  intf  extras
set mm_lite {CONFIG.axilite_master_en true CONFIG.axilite_master_size 1 CONFIG.xdma_axilite_slave true}
mk xdma_mm64  [concat $common {CONFIG.pl_link_cap_max_link_speed 5.0_GT/s CONFIG.pl_link_cap_max_link_width X1 CONFIG.axi_data_width 64_bit CONFIG.axisten_freq 250 CONFIG.xdma_axi_intf_mm AXI_Memory_Mapped} $mm_lite]
mk xdma_mm128 [concat $common {CONFIG.pl_link_cap_max_link_speed 8.0_GT/s CONFIG.pl_link_cap_max_link_width X4 CONFIG.axi_data_width 128_bit CONFIG.axisten_freq 250 CONFIG.xdma_axi_intf_mm AXI_Memory_Mapped} $mm_lite]
mk xdma_mm256 [concat $common {CONFIG.pl_link_cap_max_link_speed 8.0_GT/s CONFIG.pl_link_cap_max_link_width X8 CONFIG.axi_data_width 256_bit CONFIG.axisten_freq 250 CONFIG.xdma_axi_intf_mm AXI_Memory_Mapped} $mm_lite]
mk xdma_mm512 [concat $common {CONFIG.pl_link_cap_max_link_speed 8.0_GT/s CONFIG.pl_link_cap_max_link_width X16 CONFIG.axi_data_width 512_bit CONFIG.axisten_freq 250 CONFIG.xdma_axi_intf_mm AXI_Memory_Mapped} $mm_lite]
mk xdma_mm64_min [concat $common {CONFIG.pl_link_cap_max_link_speed 5.0_GT/s CONFIG.pl_link_cap_max_link_width X1 CONFIG.axi_data_width 64_bit CONFIG.axisten_freq 250 CONFIG.xdma_axi_intf_mm AXI_Memory_Mapped}]
mk xdma_mm128_bypass [concat $common {CONFIG.pl_link_cap_max_link_speed 8.0_GT/s CONFIG.pl_link_cap_max_link_width X4 CONFIG.axi_data_width 128_bit CONFIG.axisten_freq 250 CONFIG.xdma_axi_intf_mm AXI_Memory_Mapped CONFIG.axist_bypass_en true} $mm_lite]
mk xdma_st64  [concat $common {CONFIG.pl_link_cap_max_link_speed 5.0_GT/s CONFIG.pl_link_cap_max_link_width X1 CONFIG.axi_data_width 64_bit CONFIG.axisten_freq 250 CONFIG.xdma_axi_intf_mm AXI_Stream} $mm_lite]
mk xdma_st128 [concat $common {CONFIG.pl_link_cap_max_link_speed 8.0_GT/s CONFIG.pl_link_cap_max_link_width X4 CONFIG.axi_data_width 128_bit CONFIG.axisten_freq 250 CONFIG.xdma_axi_intf_mm AXI_Stream} $mm_lite]
mk xdma_st256 [concat $common {CONFIG.pl_link_cap_max_link_speed 8.0_GT/s CONFIG.pl_link_cap_max_link_width X8 CONFIG.axi_data_width 256_bit CONFIG.axisten_freq 250 CONFIG.xdma_axi_intf_mm AXI_Stream} $mm_lite]
mk xdma_st512 [concat $common {CONFIG.pl_link_cap_max_link_speed 8.0_GT/s CONFIG.pl_link_cap_max_link_width X16 CONFIG.axi_data_width 512_bit CONFIG.axisten_freq 250 CONFIG.xdma_axi_intf_mm AXI_Stream} $mm_lite]
mk xdma_st64_min [concat $common {CONFIG.pl_link_cap_max_link_speed 5.0_GT/s CONFIG.pl_link_cap_max_link_width X1 CONFIG.axi_data_width 64_bit CONFIG.axisten_freq 250 CONFIG.xdma_axi_intf_mm AXI_Stream}]
mk xdma_mm128_msix [concat $common {CONFIG.pl_link_cap_max_link_speed 8.0_GT/s CONFIG.pl_link_cap_max_link_width X4 CONFIG.axi_data_width 128_bit CONFIG.axisten_freq 250 CONFIG.xdma_axi_intf_mm AXI_Memory_Mapped CONFIG.pf0_msix_enabled true CONFIG.pf0_msix_cap_table_size 01F CONFIG.xdma_num_usr_irq 4} $mm_lite]
# descriptor bypass (dsc_bypass_rd = H2C channels, dsc_bypass_wr = C2H channels, one bit per channel), four channels, bridge mode
set mm128 {CONFIG.pl_link_cap_max_link_speed 8.0_GT/s CONFIG.pl_link_cap_max_link_width X4 CONFIG.axi_data_width 128_bit CONFIG.axisten_freq 250 CONFIG.xdma_axi_intf_mm AXI_Memory_Mapped}
set st128 {CONFIG.pl_link_cap_max_link_speed 8.0_GT/s CONFIG.pl_link_cap_max_link_width X4 CONFIG.axi_data_width 128_bit CONFIG.axisten_freq 250 CONFIG.xdma_axi_intf_mm AXI_Stream}
mk xdma_mm128_dscbyp [concat $common $mm128 {CONFIG.dsc_bypass_rd 0001 CONFIG.dsc_bypass_wr 0001} $mm_lite]
mk xdma_st128_dscbyp [concat $common $st128 {CONFIG.dsc_bypass_rd 0001 CONFIG.dsc_bypass_wr 0001} $mm_lite]
mk xdma_mm128_4ch [concat $common $mm128 {CONFIG.xdma_rnum_chnl 4 CONFIG.xdma_wnum_chnl 4 CONFIG.dsc_bypass_rd 0011 CONFIG.dsc_bypass_wr 0101} $mm_lite]
mk xdma_st128_4ch [concat $common $st128 {CONFIG.xdma_rnum_chnl 4 CONFIG.xdma_wnum_chnl 4} $mm_lite]
mk xdma_bridge128 {CONFIG.mode_selection Advanced CONFIG.functional_mode AXI_Bridge CONFIG.pf0_device_id 9038 CONFIG.pl_link_cap_max_link_speed 8.0_GT/s CONFIG.pl_link_cap_max_link_width X4 CONFIG.axi_data_width 128_bit CONFIG.axisten_freq 250}
