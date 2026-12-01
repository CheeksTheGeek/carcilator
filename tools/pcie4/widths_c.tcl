create_project -in_memory -part xcu50-fsvh2104-2L-e
proc mk {name props} {
  create_ip -name pcie4c_uscale_plus -vendor xilinx.com -library ip -module_name $name -dir ./ip
  set ip [get_ips $name]
  if {[catch {set_property -dict $props $ip} e]} { puts "PROPERR $name $e" }
  set f [open ${name}_props.txt w]
  foreach p [lsort [list_property $ip CONFIG.*]] { puts $f "$p = [get_property $p $ip]" }
  close $f
  generate_target {instantiation_template} $ip
  puts "DONE $name [get_property CONFIG.axisten_if_width $ip] [get_property CONFIG.PL_LINK_CAP_MAX_LINK_SPEED $ip] [get_property CONFIG.PL_LINK_CAP_MAX_LINK_WIDTH $ip] [get_property CONFIG.axisten_freq $ip]"
}
mk pcie4c_w64  [list CONFIG.mode_selection Advanced CONFIG.PL_LINK_CAP_MAX_LINK_SPEED 8.0_GT/s CONFIG.PL_LINK_CAP_MAX_LINK_WIDTH X1 CONFIG.axisten_if_width 64_bit CONFIG.axisten_freq 250]
mk pcie4c_w128 [list CONFIG.mode_selection Advanced CONFIG.PL_LINK_CAP_MAX_LINK_SPEED 8.0_GT/s CONFIG.PL_LINK_CAP_MAX_LINK_WIDTH X4 CONFIG.axisten_if_width 128_bit CONFIG.axisten_freq 250]
mk pcie4c_w256 [list CONFIG.mode_selection Advanced CONFIG.PL_LINK_CAP_MAX_LINK_SPEED 8.0_GT/s CONFIG.PL_LINK_CAP_MAX_LINK_WIDTH X8 CONFIG.axisten_if_width 256_bit CONFIG.axisten_freq 250]
mk pcie4c_w512 [list CONFIG.mode_selection Advanced CONFIG.PL_LINK_CAP_MAX_LINK_SPEED 8.0_GT/s CONFIG.PL_LINK_CAP_MAX_LINK_WIDTH X16 CONFIG.axisten_if_width 512_bit CONFIG.axisten_freq 250]
