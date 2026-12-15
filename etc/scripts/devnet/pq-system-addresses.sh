#!/usr/bin/env bash
# Checks that every privileged L2 role on a running devnet is held by its post-quantum address
# (etc/docker/README.md, "Post-quantum system addresses").
#
#   pq-system-addresses.sh <builder RPC URL> [L1 RPC URL]
#       Prints role, address, expected PQ address and match/MISMATCH for the L2 ProxyAdmin owner,
#       each fee vault's recipient and withdrawal network, the activation-registry admin and the
#       unsafe block signer (read from the L1 SystemConfig). Exits 1 on any mismatch.
#
#   pq-system-addresses.sh handoff <builder RPC URL>
#       Run once right after start by `L2_PQ_SYSTEM_ADDRESSES=1 just devnet up-single zenith`. The
#       genesis holders (DEPLOYER_KEY for the ProxyAdmin and the vaults, ANVIL_ACCOUNT_5_KEY for the
#       activation registry) hand their roles to PQ_SYSTEM_OWNER_ADDR and PQ_ACTIVATION_ADMIN_ADDR,
#       then the L2 rows are checked. Steps already done are skipped.
set -euo pipefail

source "$(dirname "${BASH_SOURCE[0]}")/common.sh"
export PATH="$HOME/.foundry/bin:$PATH"

DEVNET_ROOT="${DEVNET_ROOT:-$SCRIPT_DIR/../../../.devnet}"
PROXY_ADMIN=0x4200000000000000000000000000000000000018
FEE_VAULTS=(
  "SequencerFeeVault:0x4200000000000000000000000000000000000011"
  "BaseFeeVault:0x4200000000000000000000000000000000000019"
  "L1FeeVault:0x420000000000000000000000000000000000001a"
  "OperatorFeeVault:0x420000000000000000000000000000000000001B"
)
ACTIVATION_REGISTRY=0x8453000000000000000000000000000000000001
# `Types.WithdrawalNetwork.L2`: vault fees pay out on L2, so no L1 key is involved.
WITHDRAWAL_NETWORK_L2=1
RPC_WAIT_SECONDS=300

usage() {
  echo "usage: $0 <builder RPC URL> [L1 RPC URL] | $0 handoff <builder RPC URL>" >&2
  exit 2
}

lower() {
  tr '[:upper:]' '[:lower:]' <<<"$1"
}

mismatches=0

# call <rpc> <address> <signature>: a failed read shows up as a mismatching row, not an abort.
call() {
  cast call --rpc-url "$1" "$2" "$3" || echo unreadable
}

# row <role> <actual> <expected>
row() {
  local status=match
  [[ "$(lower "$2")" == "$(lower "$3")" ]] || status=MISMATCH
  [[ "$status" == match ]] || mismatches=$((mismatches + 1))
  printf "%-38s | %-42s | %-42s | %s\n" "$1" "$2" "$3" "$status"
}

header() {
  printf "%-38s | %-42s | %-42s | %s\n" "Role" "Address" "Expected" "Status"
  printf "%s\n" "---------------------------------------+--------------------------------------------+--------------------------------------------+---------"
}

check_l2_roles() {
  local rpc=$1 entry name vault
  row "L2 ProxyAdmin owner" "$(call "$rpc" "$PROXY_ADMIN" 'owner()(address)')" "$PQ_SYSTEM_OWNER_ADDR"
  for entry in "${FEE_VAULTS[@]}"; do
    name="${entry%%:*}"
    vault="${entry##*:}"
    row "$name recipient" "$(call "$rpc" "$vault" 'recipient()(address)')" "$PQ_SYSTEM_OWNER_ADDR"
    row "$name withdrawal network" "$(call "$rpc" "$vault" 'withdrawalNetwork()(uint8)')" "$WITHDRAWAL_NETWORK_L2"
  done
  row "Activation-registry admin" "$(call "$rpc" "$ACTIVATION_REGISTRY" 'admin()(address)')" "$PQ_ACTIVATION_ADMIN_ADDR"
}

check_unsafe_block_signer() {
  local l1_rpc=$1 system_config actual expected
  # No jq dependency: the file is a flat JSON object of name/address pairs.
  system_config="$(sed -n 's/.*"SystemConfigProxy"[[:space:]]*:[[:space:]]*"\(0x[0-9a-fA-F]*\)".*/\1/p' "$DEVNET_ROOT/l2/configs/l1-addresses.json" | head -n 1)"
  if [[ -z "$system_config" ]]; then
    echo "ERROR: SystemConfigProxy not found in $DEVNET_ROOT/l2/configs/l1-addresses.json" >&2
    return 1
  fi
  actual="$(call "$l1_rpc" "$system_config" 'unsafeBlockSigner()(address)')"
  case "${L2_PQ_SEQUENCER_SCHEME:-}" in
    falcon512) expected="$SEQUENCER_PQ_FALCON512_ADDR" ;;
    leansphincs) expected="$SEQUENCER_PQ_LEANSPHINCS_ADDR" ;;
    slh-dsa-sha2-128s) expected="$SEQUENCER_PQ_SLH_DSA_ADDR" ;;
    ml-dsa-44) expected="$SEQUENCER_PQ_ML_DSA_44_ADDR" ;;
    ml-dsa-65) expected="$SEQUENCER_PQ_ML_DSA_65_ADDR" ;;
    ml-dsa-87) expected="$SEQUENCER_PQ_ML_DSA_87_ADDR" ;;
    slh-dsa-sha2-128f) expected="$SEQUENCER_PQ_SLH_DSA_SHA2_128F_ADDR" ;;
    slh-dsa-shake-128s) expected="$SEQUENCER_PQ_SLH_DSA_SHAKE_128S_ADDR" ;;
    slh-dsa-shake-128f) expected="$SEQUENCER_PQ_SLH_DSA_SHAKE_128F_ADDR" ;;
    faest-128s) expected="$SEQUENCER_PQ_FAEST_128S_ADDR" ;;
    faest-128f) expected="$SEQUENCER_PQ_FAEST_128F_ADDR" ;;
    *)
      # The scheme the devnet started with is unknown here, so any PQ sequencer key matches.
      expected="$SEQUENCER_PQ_FALCON512_ADDR"
      for candidate in "$SEQUENCER_PQ_LEANSPHINCS_ADDR" "$SEQUENCER_PQ_SLH_DSA_ADDR" \
        "$SEQUENCER_PQ_ML_DSA_44_ADDR" \
        "$SEQUENCER_PQ_ML_DSA_65_ADDR" \
        "$SEQUENCER_PQ_ML_DSA_87_ADDR" \
        "$SEQUENCER_PQ_SLH_DSA_SHA2_128F_ADDR" \
        "$SEQUENCER_PQ_SLH_DSA_SHAKE_128S_ADDR" \
        "$SEQUENCER_PQ_SLH_DSA_SHAKE_128F_ADDR" \
        "$SEQUENCER_PQ_FAEST_128S_ADDR" \
        "$SEQUENCER_PQ_FAEST_128F_ADDR"; do
        [[ "$(lower "$actual")" != "$(lower "$candidate")" ]] || expected="$candidate"
      done
      ;;
  esac
  row "Unsafe block signer (L1 SystemConfig)" "$actual" "$expected"
}

wait_for_block() {
  local rpc=$1 target=$2 deadline=$((SECONDS + RPC_WAIT_SECONDS)) head
  until head="$(cast block-number --rpc-url "$rpc" 2>/dev/null)" && ((head >= target)); do
    if ((SECONDS >= deadline)); then
      echo "ERROR: $rpc did not reach L2 block $target within ${RPC_WAIT_SECONDS}s" >&2
      exit 1
    fi
    sleep 1
  done
}

handoff() {
  local rpc=$1 entry vault
  wait_for_block "$rpc" 1
  if [[ "$(lower "$(call "$rpc" "$PROXY_ADMIN" 'owner()(address)')")" != "$(lower "$PQ_SYSTEM_OWNER_ADDR")" ]]; then
    # The vaults accept setRecipient only from the ProxyAdmin owner, so they move first.
    for entry in "${FEE_VAULTS[@]}"; do
      vault="${entry##*:}"
      cast send --rpc-url "$rpc" --private-key "$DEPLOYER_KEY" "$vault" 'setRecipient(address)' "$PQ_SYSTEM_OWNER_ADDR" >/dev/null
    done
    cast send --rpc-url "$rpc" --private-key "$DEPLOYER_KEY" "$PROXY_ADMIN" 'transferOwnership(address)' "$PQ_SYSTEM_OWNER_ADDR" >/dev/null
  fi
  # setAdmin needs Cobalt's state-backed activation admin.
  wait_for_block "$rpc" "$L2_BASE_COBALT_BLOCK"
  if [[ "$(lower "$(call "$rpc" "$ACTIVATION_REGISTRY" 'admin()(address)')")" != "$(lower "$PQ_ACTIVATION_ADMIN_ADDR")" ]]; then
    cast send --rpc-url "$rpc" --private-key "$ANVIL_ACCOUNT_5_KEY" "$ACTIVATION_REGISTRY" 'setAdmin(address)' "$PQ_ACTIVATION_ADMIN_ADDR" >/dev/null
  fi
  header
  check_l2_roles "$rpc"
}

if [[ "${1:-}" == handoff ]]; then
  [[ $# -eq 2 ]] || usage
  handoff "$2"
else
  [[ $# -ge 1 && $# -le 2 ]] || usage
  header
  check_l2_roles "$1"
  check_unsafe_block_signer "${2:-$L1_RPC_URL}"
fi

if ((mismatches > 0)); then
  echo "$mismatches mismatch(es)" >&2
  exit 1
fi
