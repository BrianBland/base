# Usage: gossip_lag.py <from_block> <to_block>
# For each block: follower enqueue time (base-client log) minus the block's timestamp (ms precision from the builder RPC).
import subprocess,json,re,sys,datetime,urllib.request,statistics
a,b=int(sys.argv[1]),int(sys.argv[2])
def rpc(m,p):
    req=urllib.request.Request("http://127.0.0.1:7545",data=json.dumps({"jsonrpc":"2.0","id":1,"method":m,"params":p}).encode(),headers={"content-type":"application/json"})
    return json.load(urllib.request.urlopen(req,timeout=10))["result"]
logs=subprocess.run(["docker","logs","base-client"],capture_output=True,text=True)
text=logs.stdout+logs.stderr
ansi=re.compile(r"\x1b\[[0-9;]*m")
enq={}
for line in text.splitlines():
    if "Enqueuing external unsafe payload" not in line: continue
    l=ansi.sub("",line)
    m=re.match(r"(\S+)\s",l); n=re.search(r"block_number=(\d+)",l)
    if m and n:
        t=datetime.datetime.strptime(m.group(1)[:26]+"+0000","%Y-%m-%dT%H:%M:%S.%f%z").timestamp()
        enq.setdefault(int(n.group(1)),t)
lags=[];sizes=[]
for n in range(a,b+1):
    blk=rpc("eth_getBlockByNumber",[hex(n),False])
    ts=int(blk.get("timestampMs","0x0"),16)/1000 if blk.get("timestampMs") else int(blk["timestamp"],16)
    if n in enq: lags.append((enq[n]-ts)*1000)
    sizes.append(int(blk["size"],16))
lags.sort()
pct=lambda p: lags[min(len(lags)-1,int(p*len(lags)))]
print("blocks %d-%d: follower saw %d of %d; follower enqueue minus block timestamp: p50=%.0f ms p90=%.0f ms p99=%.0f ms max=%.0f ms; block size bytes mean=%.0f max=%d" % (a,b,len(lags),b-a+1,pct(.5),pct(.9),pct(.99),lags[-1],statistics.mean(sizes),max(sizes)))
