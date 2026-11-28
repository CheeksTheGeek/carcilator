# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
create_project -in_memory -part xcu250-figd2104-2L-e
create_ip -name ddr4 -vendor xilinx.com -library ip -module_name p -dir ./ip
set ip [get_ips p]
set f [open defaults_props.txt w]
foreach p [lsort [list_property $ip CONFIG.*]] { puts $f "$p = [get_property $p $ip]" }
close $f
puts "DONE probe"
