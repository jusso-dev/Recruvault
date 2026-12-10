#!/usr/bin/env bash
# Safe resource group teardown for Recruvault on Microsoft Azure.
set -euo pipefail

RG=""
WHAT_IF=false
YES=false

while [[ $# -gt 0 ]]; do
  case "$1" in
    -g|--resource-group) RG="$2"; shift 2 ;;
    --what-if) WHAT_IF=true; shift ;;
    --yes) YES=true; shift ;;
    *) echo "Usage: $0 -g <resource-group> [--what-if] [--yes]" >&2; exit 1 ;;
  esac
done

[[ -n "$RG" ]] || { echo "Error: -g <resource-group> is required." >&2; exit 1; }

echo "==> Resources in '$RG':"
az resource list -g "$RG" --query "[].{name:name, type:type, location:location}" -o table

KV_COUNT=$(az keyvault list -g "$RG" --query "length(@)" -o tsv 2>/dev/null || echo "0")
if [[ "$KV_COUNT" -gt 0 ]]; then
  echo "WARNING: $KV_COUNT Key Vault(s) with purge protection detected in '$RG'."
  echo "         Soft-deleted vaults retain their names for the configured retention period (default 90 days)."
fi

if [[ "$WHAT_IF" == "true" ]]; then
  echo "==> --what-if specified; no resources deleted."
  exit 0
fi

if [[ "$YES" != "true" ]]; then
  read -r -p "Type the resource group name '$RG' to permanently delete all resources: " CONFIRM
  [[ "$CONFIRM" == "$RG" ]] || { echo "Aborted."; exit 1; }
fi

echo "==> Deleting resource group '$RG'..."
az group delete -n "$RG" --yes --no-wait
echo "==> Deletion queued. Track with: az group show -n '$RG'"
