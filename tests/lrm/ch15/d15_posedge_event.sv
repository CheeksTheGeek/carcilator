// EXPECT-ERROR: 15.5.3: event used as boolean via triggered misuse: if (posedge e) illegal
module t; event e; initial if (posedge e) ; endmodule
