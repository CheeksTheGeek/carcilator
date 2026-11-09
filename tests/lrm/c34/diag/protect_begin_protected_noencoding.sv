`pragma protect begin_protected
`pragma protect data_method = "aes128-cbc"
`pragma protect encoding = (enctype = "raw")
`pragma protect data_block
garbage not valid
`pragma protect end_protected
module t; initial $finish; endmodule
