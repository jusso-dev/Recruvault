#!/usr/bin/env bash
# 12-point post-deployment security and readiness verification for Recruvault on Azure.
set -euo pipefail

RG=""
ENV_NAME="prod"

while [[ $# -gt 0 ]]; do
  case "$1" in
    -g|--resource-group) RG="$2"; shift 2 ;;
    -e|--environment) ENV_NAME="$2"; shift 2 ;;
    *) echo "Usage: $0 -g <resource-group> [-e <env>]" >&2; exit 1 ;;
  esac
done

[[ -n "$RG" ]] || { echo "Error: -g <resource-group> is required." >&2; exit 1; }

PREFIX="recruvault-${ENV_NAME}"
PASS=0
FAIL=0

check() {
  local label="$1"
  local cond="$2"
  if [[ "$cond" == "true" ]]; then
    echo "  [PASS] $label"
    PASS=$((PASS + 1))
  else
    echo "  [FAIL] $label"
    FAIL=$((FAIL + 1))
  fi
}

echo "==> Verifying Recruvault Azure posture in resource group '$RG' ($ENV_NAME)..."

PG_NAME=$(az postgres flexible-server list -g "$RG" --query "[?starts_with(name,'${PREFIX}-pg-')].name | [0]" -o tsv)
PG_PUB=$(az postgres flexible-server show -g "$RG" -n "$PG_NAME" --query network.publicNetworkAccess -o tsv)
check "1. PostgreSQL publicNetworkAccess is Disabled ($PG_NAME)" "$( [[ "$PG_PUB" == "Disabled" ]] && echo true || echo false )"

PG_NSG=$(az network nsg show -g "$RG" -n "${PREFIX}-pg-nsg" --query "securityRules[?name=='DenyOtherVnetInbound'].access | [0]" -o tsv 2>/dev/null || echo "")
check "2. PostgreSQL subnet NSG denies non-app VNet inbound" "$( [[ "$PG_NSG" == "Deny" ]] && echo true || echo false )"

PE_NSG=$(az network nsg show -g "$RG" -n "${PREFIX}-pe-nsg" --query "securityRules[?name=='DenyOtherVnetInbound'].access | [0]" -o tsv 2>/dev/null || echo "")
check "3. Private Endpoints subnet NSG denies non-app VNet inbound" "$( [[ "$PE_NSG" == "Deny" ]] && echo true || echo false )"

ST_NAME=$(az storage account list -g "$RG" --query "[?starts_with(name,'rv')].name | [0]" -o tsv)
ST_PUB=$(az storage account show -g "$RG" -n "$ST_NAME" --query allowBlobPublicAccess -o tsv)
ST_SHARED=$(az storage account show -g "$RG" -n "$ST_NAME" --query allowSharedKeyAccess -o tsv)
ST_ACL=$(az storage account show -g "$RG" -n "$ST_NAME" --query networkRuleSet.defaultAction -o tsv)
ST_TLS=$(az storage account show -g "$RG" -n "$ST_NAME" --query minimumTlsVersion -o tsv)
check "4. Blob Storage blocks public access ($ST_NAME)" "$( [[ "$ST_PUB" == "false" ]] && echo true || echo false )"
check "5. Blob Storage disables shared keys (Managed Identity only)" "$( [[ "$ST_SHARED" == "false" ]] && echo true || echo false )"
check "6. Blob Storage firewall defaultAction is Deny + TLS 1.2" "$( [[ "$ST_ACL" == "Deny" && "$ST_TLS" == "TLS1_2" ]] && echo true || echo false )"

WEB_HTTPS=$(az containerapp show -g "$RG" -n "${PREFIX}-web" --query properties.configuration.ingress.allowInsecure -o tsv)
WEB_EXT=$(az containerapp show -g "$RG" -n "${PREFIX}-web" --query properties.configuration.ingress.external -o tsv)
WEB_FQDN=$(az containerapp show -g "$RG" -n "${PREFIX}-web" --query properties.configuration.ingress.fqdn -o tsv)
check "7. Web Container App enforces HTTPS-only ingress" "$( [[ "$WEB_HTTPS" == "false" ]] && echo true || echo false )"

CLAMAV_EXT=$(az containerapp show -g "$RG" -n "${PREFIX}-clamav" --query properties.configuration.ingress.external -o tsv)
check "8. ClamAV daemon ingress is strictly internal (TCP 3310)" "$( [[ "$CLAMAV_EXT" == "false" ]] && echo true || echo false )"

INNGEST_EXT=$(az containerapp show -g "$RG" -n "${PREFIX}-inngest" --query properties.configuration.ingress.external -o tsv 2>/dev/null || echo "cloud")
check "9. Self-hosted Inngest ingress is strictly internal (or Cloud mode)" "$( [[ "$INNGEST_EXT" == "false" || "$INNGEST_EXT" == "cloud" ]] && echo true || echo false )"

if [[ "$WEB_EXT" == "true" ]]; then
  LIVE_CODE=$(curl -sS -o /dev/null -w "%{http_code}" "https://${WEB_FQDN}/api/live" || echo "000")
  check "10. Live probe /api/live responds 200 on https://${WEB_FQDN}" "$( [[ "$LIVE_CODE" == "200" ]] && echo true || echo false )"

  HEALTH_JSON=$(curl -sS "https://${WEB_FQDN}/api/health" || echo "{}")
  HEALTH_DB=$(echo "$HEALTH_JSON" | jq -r '.database // "unknown"')
  HEALTH_ST=$(echo "$HEALTH_JSON" | jq -r '.storage // "unknown"')
  check "11. Readiness /api/health confirms PostgreSQL + Blob Storage MI ok" "$( [[ "$HEALTH_DB" == "ok" && "$HEALTH_ST" == "ok" ]] && echo true || echo false )"

  HSTS=$(curl -sSI "https://${WEB_FQDN}/api/live" | grep -i '^strict-transport-security:' || true)
  INNGEST_UNAUTH=$(curl -sS -o /dev/null -w "%{http_code}" -X PUT "https://${WEB_FQDN}/api/inngest" || echo "000")
  check "12. Security headers (HSTS) active and unsigned /api/inngest rejected ($INNGEST_UNAUTH)" "$( [[ -n "$HSTS" && "$INNGEST_UNAUTH" == "401" ]] && echo true || echo false )"
else
  echo "  [INFO] Internal-only ingress detected — run checks 10-12 from inside the VNet / Bastion / Front Door."
fi

echo "==> Verification summary: ${PASS} passed, ${FAIL} failed."
[[ "$FAIL" -eq 0 ]]
