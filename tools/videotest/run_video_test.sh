#!/bin/zsh
# usage: run_video_test.sh <label> <mbps> <seconds>
# Sends a video-like TCP stream from the peer through `natprobe forward` and reports
# throughput and frame delay per 10 s. Needs ssh access to the peer (PEER=user@host).
S=${0:A:h}; ROOT=${S:h:h}; PEER=${PEER:?set PEER=user@host}
LOG=$ROOT/results/$(date +%F)-video-$1.log; mkdir -p $ROOT/results
ssh -o BatchMode=yes $PEER "/usr/bin/python3 - $2 $3" < $S/video_source.py &
SRC=$!
cd $ROOT/tools
/usr/bin/python3 -u -m natprobe forward --peer $PEER --listen 5999 --target 127.0.0.1:5998 --report 10 > $LOG 2>&1 &
FWD=$!
for i in $(seq 1 45); do grep -q -E "forwarding|Error|Traceback|failed" $LOG 2>/dev/null && break; sleep 1; done
/usr/bin/python3 $S/video_sink.py 5999 | tee -a $LOG.sink
sleep 3
kill -TERM $FWD 2>/dev/null; wait $SRC 2>/dev/null
echo "--- tunnel stats:"; grep "conns" $LOG | sed -E 's/ \| local->peer.*\| ping/ | ping/; s/ \| silent.*//'
