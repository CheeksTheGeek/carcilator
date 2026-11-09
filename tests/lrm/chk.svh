// Shared helper for LRM probes. A rule module prints exactly one PASS/FAIL line for its id.
`define CHK(ID, COND) begin if (COND) $display("PASS %s", ID); else $display("FAIL %s", ID); end
