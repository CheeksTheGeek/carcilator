# Deliberate divergences from Verilator

| Area | Verilator | Carcilator | Why |
|---|---|---|---|
| Unsized literal width (`V3Number` parse) | unbounded: `max(32, digits*4)` bits | clamped to `--max-num-width` (65536), excess digits warn `Too many digits` | untrusted source must not force unbounded allocation |
| `$display` field width (`V3Number::displayed`) | negative width throws, huge width allocates freely | negative pads 0, >1 MiB capped, both reported as errors | same |
| Template module when every instance overrides a parameter (`V3Param`) | keeps the unspecialized `PAR-TEMPL` module in the netlist | emits it only when the design needs one (the `hier` fixture matches) | slang elaborates only instantiated bodies; deferred (`T10`) |
| Module definition order in the netlist (`V3LinkCells`) | order of the cell-resolution walk | sorted by (level, package/plain/specialized, first-seen order) | approximates the reference on the fixtures; revisit with larger designs |
| `~&`, `~\|`, `~^` (Nand/Nor/Xnor nodes) | not separate nodes pre-`V3Const`; `widthcommit` keeps `NOT(AND)` form | built as `Not(And)`, `Not(Or)`, `Not(Xor)` | same shape; recorded so later passes do not look for dedicated nodes |
| Packed range of a data type | the declared range (`[7:0]`, `[8:1]`) | always `[w-1:0]` | slang canonical types keep only bounds on arrays; the tree diff ignores ranges |
| `@(*)` / implicit event lists | `SENITEM [COMBO]` per read variable | approximated or reported unsupported | slang does not expose the implicit sensitivity set |
| `UNPACKARRAYDTYPE` width | element width | element width (matches the dump `(w8)u[0:3]`) | recorded because the product `w*count` is the natural alternative |
| Remaining tree-diff differences on `counter`, `alu`, `hier`, `widths` | none (goldens) | none with `skip_typetable` | TYPETABLE order and uniquing are not compared |
