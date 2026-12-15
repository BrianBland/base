import re,os,sys
tag=sys.argv[1]; runs=sys.argv[2:]
N={"exec":"reth_base_builder_native_payload_execution_duration","root":"reth_base_builder_native_payload_state_root_duration","build":"reth_base_builder_native_payload_build_duration","seal":"reth_base_node_sequencer_seal_pipeline_duration","b2b":"reth_base_node_sequencer_block_to_block_duration","txs":"reth_base_builder_txs_included_per_block"}
print("run            txs/blk p50   build p50/p99 ms    exec p50/p99 ms   root p50 ms   seal p50/p99 ms   block-to-block p50/p99/max ms")
for r in runs:
    f="%s-%s.metrics.after"%(tag,r)
    if not os.path.exists(f): continue
    t=open(f).read()
    def q(name,quant,extra=""):
        m=re.search(r"^%s\{%squantile=\"%s\"\} ([0-9.eE+-]+)"%(re.escape(name),extra,quant),t,re.M)
        return float(m.group(1))*1000 if m else float("nan")
    txs=q(N["txs"],"0.5",'flow="standard",')/1000
    print("%-13s %9.0f    %6.2f/%6.2f     %6.2f/%6.2f     %6.2f      %5.2f/%5.2f     %6.1f/%6.1f/%6.1f" % (r,txs,q(N["build"],"0.5"),q(N["build"],"0.99"),q(N["exec"],"0.5"),q(N["exec"],"0.99"),q(N["root"],"0.5"),q(N["seal"],"0.5"),q(N["seal"],"0.99"),q(N["b2b"],"0.5"),q(N["b2b"],"0.99"),q(N["b2b"],"1")))
