#!/bin/bash
# NIST/FAEST scheme devnet campaign on the perf devbox (see ~/perf-tools/RUNBOOK.md).
#  1. e2e under an SLH-DSA-SHA2-128s direct sequencer (mach205) with direct SLH-DSA PQ P2P required.
#  2. Block propagation (follower enqueue - block timestamp), idle and at 1,000 secp256k1 TPS, per sequencer key.
#  3. Load sweeps for the new schemes behind a Falcon-512 sequencer, batcher throttle disabled, 400M gas.
set -uo pipefail
export PATH=$HOME/work/pq-base/tools/go/bin:$HOME/.cargo/bin:$HOME/.foundry/bin:$PATH
W=~/work/pq-base; OUT=$W/nist-out; LOCK=$W/cpu.lock; mkdir -p $OUT
R=http://127.0.0.1:7545; F=http://127.0.0.1:8945; L1=http://127.0.0.1:4545
log() { echo "[$(date +%T) load=$(cut -d' ' -f1-3 /proc/loadavg)] $*"; }
cleanup() { log CLEANUP; (cd $W/devnet && just --justfile etc/docker/Justfile down >/dev/null 2>&1) || true; ~/perf-tools/perf lock release >/dev/null 2>&1 || true; }
trap cleanup EXIT
~/perf-tools/perf lock acquire --desc "pq-base NIST/FAEST devnet campaign"

log "build base-pq + load tester"
cd $W/base && git fetch -q origin bb/implement-post-quantum-base-transaction-signature-schemes && git checkout -q --detach FETCH_HEAD && log "base $(git log --oneline -1)"
flock -s $LOCK cargo build -q --locked --release -p base-pq -p base-load-tester-bin 2>&1 | tail -3
cd $W/devnet && log "devnet $(git log --oneline -1)"
set -a; . etc/docker/devnet-env; set +a
export L2_BASE_DENIM_BLOCK=25 L2_BASE_EVEREST_BLOCK=100 L2_BASE_ZENITH_BLOCK=100 BASE_FEATURES=mach205
just --justfile etc/docker/Justfile down >/dev/null 2>&1
if [ "${SKIP_BUILD:-0}" != 1 ]; then
  log "build images (BASE_FEATURES=mach205)"
  flock -s $LOCK docker compose --env-file etc/docker/devnet-env -f etc/docker/docker-compose.yml build setup-devnet 2>&1 | tail -2
  PROFILE=release ZK_HOST_PROFILE=release BASE_SUCCINCT_ELF_REQUIRE=0 flock -s $LOCK docker buildx bake -f etc/docker/docker-bake.hcl devnet --load 2>&1 | tail -4
  log "BAKE_EXIT=${PIPESTATUS[0]}"
fi
SC=""
addrvar() { case $1 in slh-dsa-sha2-128s) echo SEQUENCER_PQ_SLH_DSA_ADDR;; *) echo "SEQUENCER_PQ_$(echo $1 | tr 'a-z-' 'A-Z_')_ADDR";; esac; }

# up <seq_scheme> <seq_epoch 0|1> <p2p_scheme|""> <p2p_epoch 0|1> <sign_threads> <pq_system 0|1>
up() {
  log "UP seq=$1 epoch=$2 p2p=${3:-none} p2p_epoch=$4 threads=$5 pq_system=$6"
  just --justfile etc/docker/Justfile down >/dev/null 2>&1
  ( set -a; . etc/docker/devnet-env; set +a
    export L2_BASE_DENIM_BLOCK=25 L2_BASE_EVEREST_BLOCK=100 L2_BASE_ZENITH_BLOCK=100
    export L2_ACTIVATION_ADMIN_ADDR="$SEQUENCER_ADDR" L2_PQ_SEQUENCER_SCHEME=$1 SEQUENCER_SIGNER_FLAG=--p2p.sequencer.pq-seed SEQUENCER_SIGNER_VALUE="$SEQUENCER_PQ_SEED"
    v=$(addrvar $1); export SEQUENCER_ADDR="${!v}" L2_PQ_SEQUENCER_SIGN_THREADS=$5
    [ "$2" = 1 ] && export L2_PQ_SEQUENCER_EPOCH=1 L2_PQ_SEQUENCER_EPOCH_ENABLED=true
    files=(-f etc/docker/docker-compose.yml -f etc/docker/docker-compose.pq-sequencer.yml -f etc/docker/docker-compose.local-no-throttle.yml)
    if [ -n "$3" ]; then
      export L2_PQ_P2P_SCHEME=$3 L2_PQ_P2P_REQUIRED=1 L2_PQ_P2P_REQUIRED_ENABLED=true
      [ "$4" = 1 ] && export L2_PQ_P2P_EPOCH=1 L2_PQ_P2P_EPOCH_ENABLED=true
      files+=(-f etc/docker/docker-compose.pq-p2p.yml)
    fi
    [ "$6" = 1 ] && export L2_PQ_SYSTEM_ADDRESSES=1 L2_ACTIVATION_ADMIN_ADDR="$ANVIL_ACCOUNT_5_ADDR"
    docker compose --env-file etc/docker/devnet-env "${files[@]}" up -d --no-build --remove-orphans 2>&1 | tail -2
    for i in $(seq 1 150); do bn=$(cast block-number --rpc-url $R 2>/dev/null || echo 0); fn=$(cast block-number --rpc-url $F 2>/dev/null || echo 0); [ "$bn" -ge 130 ] && [ "$fn" -ge 125 ] && break; sleep 2; done
    log "reached builder=$bn follower=$fn"
    SC=$(sed -n 's/.*"SystemConfigProxy"[[:space:]]*:[[:space:]]*"\(0x[0-9a-fA-F]*\)".*/\1/p' .devnet/l2/configs/l1-addresses.json | head -1)
    cast send --rpc-url $L1 --private-key $DEPLOYER_KEY $SC "setGasLimit(uint64)" 400000000 2>&1 | grep -E "^status"
    for i in $(seq 1 40); do g=$(cast block latest --rpc-url $R | awk '/^gasLimit/{print $2}'); [ "$g" = 400000000 ] && break; sleep 2; done
    log "gasLimit=$g"
    [ "$6" = 1 ] && ./etc/scripts/devnet/pq-system-addresses.sh handoff "$R" 2>&1 | tail -3
    docker logs base-builder 2>&1 | grep -iE "signing time|Authenticated PQ peer|mach205" | head -4
    docker logs base-client 2>&1 | grep -iE "Authenticated PQ peer" | head -2
  )
  SC=$(sed -n 's/.*"SystemConfigProxy"[[:space:]]*:[[:space:]]*"\(0x[0-9a-fA-F]*\)".*/\1/p' .devnet/l2/configs/l1-addresses.json | head -1)
}
lag() { local a=$(( $(cast block-number --rpc-url $R) + 1 )); sleep $2; local b=$(cast block-number --rpc-url $R); echo "LAG $1 $(python3 $W/gossip_lag.py $a $b)"; }
sf() { echo "$(cat .devnet/l2/builder/static_files/static_file_transactions_* 2>/dev/null | wc -c) $(du -sb .devnet/l2/builder/static_files 2>/dev/null | cut -f1)"; }
# load <tag> <cfg> : runs the load tester, prints its summary, block range and static-file growth
load() {
  local b0=$(cast block-number --rpc-url $R) s0=$(sf)
  curl -s -m 5 http://127.0.0.1:7090/metrics > $OUT/$1.metrics.before
  ( cd $W/base && LOAD_TEST_OUTPUT=$OUT/$1.json FUNDER_KEY=0xac0974bec39a17e36ba4a6b4d238ff944bacb478cbed5efcae784d7bf4f2ff80 timeout 600 target/release/base-load-tester $2 > $OUT/$1.log 2>&1 )
  local rc=$? b1=$(cast block-number --rpc-url $R) s1=$(sf)
  curl -s -m 5 http://127.0.0.1:7090/metrics > $OUT/$1.metrics.after
  echo "LOAD $1 exit=$rc blocks=$b0..$b1 static_before=($s0) static_after=($s1)"
  grep -E '^Signing|^TPS|^Pacing|^Depth|^Shortfalls|^Block Fill|Block Latency|^Totals|^Gas:' $OUT/$1.log
  LAST_RANGE="$((b0+1)) $b1"
}
mk() { # name type gas rate senders
  cat > $OUT/$1.yaml <<Y
transaction_submission_rpcs:
  - "$R"
query_rpc: "$R"
sender_count: $5
block_time: "200ms"
target_gps: $(( $4 * $3 ))
in_flight_per_sender: 16
batch_size: 20
duration: "30s"
seed: $(( 300 + $4 / 100 ))
funding_amount: "${FUND:-200000000000000000}"
skip_drain: true
transactions:
  - {weight: 100, type: $2}
Y
}

# ---- 1. e2e under SLH-DSA-SHA2-128s direct sequencer + direct SLH-DSA P2P
up slh-dsa-sha2-128s 0 slh-dsa-sha2-128s 0 8 1
lag seq-slh-dsa-sha2-128s-t8-idle 45
log "e2e"
BASE_PQ_FUNDER_KEY=0xac0974bec39a17e36ba4a6b4d238ff944bacb478cbed5efcae784d7bf4f2ff80 $W/base/target/release/base-pq e2e --rpc-url $R --follower-rpc-url $F --out $OUT/e2e-report.md > $OUT/e2e.jsonl 2> $OUT/e2e.err
log "E2E exit=$? passed=$(grep -c '| passed |' $OUT/e2e-report.md) failed=$(grep -c '| failed |' $OUT/e2e-report.md)"
load seq-slh-dsa-sha2-128s-t8-k1 $W/load-out/k1-1000.yaml; echo "LAG seq-slh-dsa-sha2-128s-t8-k1000 $(python3 $W/gossip_lag.py $LAST_RANGE)"

# ---- 2. block propagation per sequencer key (P2P identity = same scheme, direct unless epoch)
for cfg in "slh-dsa-sha2-128s 0 1" "falcon512 0 8" "ml-dsa-44 0 8" "ml-dsa-87 0 8" "slh-dsa-sha2-128f 0 8" "slh-dsa-shake-128s 0 8" "slh-dsa-shake-128f 0 8" "leansphincs 1 8" "faest-128f 1 8"; do
  set -- $cfg
  up $1 $2 $1 $2 $3 0
  lag seq-$1-e$2-t$3-idle 45
  load seq-$1-e$2-t$3-k1 $W/load-out/k1-1000.yaml; echo "LAG seq-$1-e$2-t$3-k1000 $(python3 $W/gossip_lag.py $LAST_RANGE)"
done

# ---- 3. load sweeps behind a Falcon-512 sequencer (no PQ P2P), as in the earlier ceiling runs
up falcon512 0 "" 0 8 0
sweep() { # type gas rates...
  local t=$1 g=$2; shift 2
  for r in "$@"; do
    mk sw-$t-$r eip8430_transfer_$t $g $r $(( r < 400 ? 100 : r / 4 ))
    load sw-$t-$r $OUT/sw-$t-$r.yaml
    sleep 20
  done
}
sweep mldsa44 120000 1000 2000 3000
sweep mldsa65 150000 1000 2000
sweep mldsa87 180000 700 1400
sweep slhdsa_sha2_128f 430000 200 400
sweep slhdsa_shake_128s 310000 300 600
sweep slhdsa_shake_128f 720000 200 400
FUND=2000000000000000000 sweep faest_128s 2400000 400 800
sweep faest_128f 750000 400 800
log "CAMPAIGN_DONE"
