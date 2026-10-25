# Deliberate divergences from Verilator

| Area | Verilator | Carcilator | Why |
|---|---|---|---|
| Unsized literal width (`V3Number` parse) | unbounded: `max(32, digits*4)` bits | clamped to `--max-num-width` (65536), excess digits warn `Too many digits` | untrusted source must not force unbounded allocation |
| `$display` field width (`V3Number::displayed`) | negative width throws, huge width allocates freely | negative pads 0, >1 MiB capped, both reported as errors | same |
