# Checks lrm_vcd.vcd produced by vcd.sv against LRM 21.7.2 (value change dump file format). Prints PASS/FAIL lines.
import re, sys
t = open(sys.argv[1]).read()
def chk(i, c): print(('PASS ' if c else 'FAIL ') + i)
chk('21.7.vcd-has-timescale', '$timescale' in t and re.search(r'\$timescale\s+(1|10|100)\s*(s|ms|us|ns|ps|fs)\s+\$end', t) is not None)
chk('21.7.vcd-has-date-version', '$date' in t and '$version' in t)
chk('21.7.vcd-scope-module', re.search(r'\$scope module t \$end', t) is not None)
chk('21.7.vcd-nested-scope', re.search(r'\$scope module u \$end', t) is not None)
chk('21.7.vcd-var-reg-vector', re.search(r'\$var reg 8 (\S+) a \[7:0\] \$end', t) is not None or re.search(r'\$var reg 8 (\S+) a \$end', t) is not None)
chk('21.7.vcd-var-real', re.search(r'\$var real 64 \S+ r \$end', t) is not None)
chk('21.7.vcd-var-wire', re.search(r'\$var wire 1 \S+ w \$end', t) is not None)
chk('21.7.vcd-enddefinitions', '$enddefinitions $end' in t)
m = re.search(r'\$var reg 8 (\S+) a', t); aid = m.group(1) if m else '?'
dv = t.split('$enddefinitions $end')[-1]
chk('21.7.vcd-initial-dumpvars', re.search(r'#0\s*\$dumpvars.*?\$end', dv, re.S) is not None)
chk('21.7.vcd-initial-x4', re.search(r'bx \S+', dv.split('#1')[0]) is not None)
chk('21.7.vcd-vector-change', ('b1011010 ' + aid) in dv)
chk('21.7.vcd-real-change', re.search(r'r1\.5 \S+', dv) is not None)
chk('21.7.vcd-dumpoff-x', re.search(r'\$dumpoff\s+bx ' + re.escape(aid) + r'(\s|$)', dv) is not None)
# a changes at #3 while the dump is off: no #3 marker (LRM 21.7.1.3); $dumpon at #4 dumps the current value
off = re.search(r'\$dumpoff(.*?)\$dumpon', dv, re.S)
chk('21.7.vcd-no-changes-while-off', off is not None and '#3' not in off.group(1) and re.search(r'\$dumpon\s+b10001 ' + re.escape(aid), dv) is not None)
chk('21.7.vcd-dumpon', '$dumpon' in dv)
chk('21.7.vcd-dumpall', '$dumpall' in dv)
chk('21.7.vcd-time-markers', all(('#%d' % i) in dv for i in (1, 2, 4)))
chk('21.7.vcd-vector-no-leading-zeros', 'b01011010' not in dv)
