# usage: small.sh OD  (env passes through) -> builds the small designs under od/OD
L=/mnt/ssd/carc-lanes/v8-vx2
for pair in VeeR-EL2:default:dhry VeeR-EH1:hiperf:dhry XuanTie-E902:default:cmark OpenTitan:default:hello BlackParrot:1x1:dhry Vortex:mini:hello Vortex:mini:sgemm; do
  cfg=${pair%:*}; t=${pair##*:}
  ONLY_TESTS=$t OD=$1 bash $L/rm.sh $cfg >> $L/od/$1.log 2>&1
done
echo done > $L/od/$1.done
