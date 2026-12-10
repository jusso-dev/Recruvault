#!/usr/bin/env bash
# Idempotent deployment script for Recruvault on Microsoft Azure Container Apps.
#
# Handles:
#   - Azure CLI / Bicep / jq / openssl preflight checks
#   - Required resource provider registration
#   - Companion ACR provisioning + BuildKit linux/amd64 image build (web + migrate)
#   - Immutable @sha256 digest resolution (rejects :latest)
#   - Local chmod 600 secret generation in deploy/azure/.secrets.<env>.env (git-ignored, never printed)
#   - Optional --what-if preview
#   - Bicep deployment (deploy/azure/main.bicep)
#   - Automatic execution of the private VNet recruvault-<env>-migrate Container Apps Job
#   - Post-deployment verification via deploy/azure/verify.sh
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "$0")" && pwd)"
REPO_ROOT="$(cd "$SCRIPT_DIR/../.." && pwd)"

RG=""
LOCATION="australiaeast"
ENV_NAME="prod"
ACR_NAME=""
IMAGE=""
MIGRATE_IMAGE=""
APP_URL=""
TRUSTED_DOMAINS=""
EMAIL_PROVIDER="acs"
EMAIL_FROM=""
ACS_ENDPOINT=""
SMTP_HOST=""
BUILD_IMAGE=false
WHAT_IF=false
SKIP_VERIFY=false
INTERNAL_ONLY=false
ENABLE_BLOB_PE=false
PROTECTED_PROFILE=false

usage() {
  cat <<'EOF'
Usage: ./deploy/azure/deploy.sh [options]

Required:
  -g, --resource-group NAME     Target Azure resource group
  --email-from ADDRESS          Verified sender address (ACS, SMTP, or Resend)

Options:
  -l, --location REGION         Azure region (default: australiaeast)
  -e, --environment NAME        Environment name: dev, test, prod (default: prod)
  --build-image                 Provision ACR (if needed) and build web + migrate images via BuildKit
  --acr-name NAME               Existing ACR name in the target resource group
  --image REF                   Pinned web image digest (registry/recruvault@sha256:...)
  --migrate-image REF           Pinned migrate image digest (registry/recruvault-migrate@sha256:...)
  --app-url URL                 Custom HTTPS URL (leave empty to use Container App FQDN)
  --trusted-domains LIST        Comma-separated trusted domains
  --email-provider PROVIDER     acs | smtp | resend (default: acs)
  --acs-endpoint URL            Azure Communication Services endpoint (when using MI)
  --smtp-host HOST              SMTP relay hostname (when email-provider=smtp)
  --internal-only               Deploy Container Apps Environment as internal-only
  --blob-private-endpoint       Enable Blob Storage Private Endpoint (publicNetworkAccess=Disabled)
  --protected                   Enable PROTECTED profile (internal ingress, Blob PE, ZoneRedundant PG, HA Redis, 365d logs)
  --what-if                     Preview Bicep changes without applying
  --skip-verify                 Skip post-deployment verification script
  -h, --help                    Show this help text
EOF
}

while [[ $# -gt 0 ]]; do
  case "$1" in
    -g|--resource-group) RG="$2"; shift 2 ;;
    -l|--location) LOCATION="$2"; shift 2 ;;
    -e|--environment) ENV_NAME="$2"; shift 2 ;;
    --acr-name) ACR_NAME="$2"; shift 2 ;;
    --image) IMAGE="$2"; shift 2 ;;
    --migrate-image) MIGRATE_IMAGE="$2"; shift 2 ;;
    --app-url) APP_URL="$2"; shift 2 ;;
    --trusted-domains) TRUSTED_DOMAINS="$2"; shift 2 ;;
    --email-provider) EMAIL_PROVIDER="$2"; shift 2 ;;
    --email-from) EMAIL_FROM="$2"; shift 2 ;;
    --acs-endpoint) ACS_ENDPOINT="$2"; shift 2 ;;
    --smtp-host) SMTP_HOST="$2"; shift 2 ;;
    --build-image) BUILD_IMAGE=true; shift ;;
    --internal-only) INTERNAL_ONLY=true; shift ;;
    --blob-private-endpoint) ENABLE_BLOB_PE=true; shift ;;
    --protected) PROTECTED_PROFILE=true; INTERNAL_ONLY=true; ENABLE_BLOB_PE=true; shift ;;
    --what-if) WHAT_IF=true; shift ;;
    --skip-verify) SKIP_VERIFY=true; shift ;;
    -h|--help) usage; exit 0 ;;
    *) echo "Unknown argument: $1" >&2; usage; exit 1 ;;
  esac
done

[[ -n "$RG" ]] || { echo "Error: --resource-group is required." >&2; exit 1; }
[[ -n "$EMAIL_FROM" ]] || { echo "Error: --email-from is required." >&2; exit 1; }

for bin in az jq openssl; do
  command -v "$bin" >/dev/null 2>&1 || { echo "Error: $bin is required." >&2; exit 1; }
done

az account show >/dev/null 2>&1 || { echo "Error: run 'az login' first." >&2; exit 1; }

echo "==> Ensuring resource group '$RG' in '$LOCATION'..."
az group create -n "$RG" -l "$LOCATION" -o none

echo "==> Ensuring required Azure resource providers are registered..."
for ns in Microsoft.App Microsoft.DBforPostgreSQL Microsoft.Cache Microsoft.Storage Microsoft.Network Microsoft.OperationalInsights Microsoft.Insights Microsoft.Security Microsoft.ContainerRegistry; do
  state=$(az provider show --namespace "$ns" --query registrationState -o tsv 2>/dev/null || echo "NotRegistered")
  if [[ "$state" != "Registered" ]]; then
    az provider register --namespace "$ns" -o none
  fi
done

if [[ "$BUILD_IMAGE" == "true" ]]; then
  if [[ -z "$ACR_NAME" ]]; then
    echo "==> Provisioning private Azure Container Registry..."
    ACR_NAME=$(az deployment group create \
      -g "$RG" \
      -n "recruvault-${ENV_NAME}-acr" \
      -f "$SCRIPT_DIR/acr.bicep" \
      -p environmentName="$ENV_NAME" location="$LOCATION" \
      --query properties.outputs.acrName.value -o tsv)
  fi

  APP_VERSION=$(node -p "require('$REPO_ROOT/package.json').version" 2>/dev/null || echo "0.1.0")
  COMMIT_SHA=$(git -C "$REPO_ROOT" rev-parse --short=7 HEAD 2>/dev/null || echo "local")
  TAG="${APP_VERSION}-${COMMIT_SHA}"
  BUILD_DOMAINS="${TRUSTED_DOMAINS:-localhost}"

  echo "==> Building linux/amd64 web + migrate images in ACR '$ACR_NAME' (tag: $TAG)..."
  az acr run \
    --registry "$ACR_NAME" \
    --resource-group "$RG" \
    --file "$SCRIPT_DIR/acr-build.yaml" \
    --platform linux/amd64 \
    --set "TAG=${TAG}" \
    --set "TRUSTED_DOMAINS=${BUILD_DOMAINS}" \
    "$REPO_ROOT"

  ACR_SERVER=$(az acr show -g "$RG" -n "$ACR_NAME" --query loginServer -o tsv)
  WEB_DIGEST=$(az acr repository show --name "$ACR_NAME" --image "recruvault:${TAG}" --query digest -o tsv)
  MIG_DIGEST=$(az acr repository show --name "$ACR_NAME" --image "recruvault-migrate:${TAG}" --query digest -o tsv)
  IMAGE="${ACR_SERVER}/recruvault@${WEB_DIGEST}"
  MIGRATE_IMAGE="${ACR_SERVER}/recruvault-migrate@${MIG_DIGEST}"
  echo "==> Pinned web image:     $IMAGE"
  echo "==> Pinned migrate image: $MIGRATE_IMAGE"
fi

[[ -n "$IMAGE" && -n "$MIGRATE_IMAGE" ]] || {
  echo "Error: provide --build-image OR both --image and --migrate-image." >&2
  exit 1
}

if [[ "$IMAGE" == *":latest" || "$MIGRATE_IMAGE" == *":latest" ]]; then
  echo "Error: floating :latest tags are rejected. Pin an immutable @sha256 digest." >&2
  exit 1
fi

# Generate or load local deployment secrets (chmod 600, never printed)
SECRETS_FILE="$SCRIPT_DIR/.secrets.${ENV_NAME}.env"
if [[ ! -f "$SECRETS_FILE" ]]; then
  echo "==> Generating fresh deployment secrets in $SECRETS_FILE (chmod 600)..."
  umask 077
  cat > "$SECRETS_FILE" <<EOF
RECRUVAULT_DEPLOY_POSTGRES_PASSWORD="$(openssl rand -base64 36 | tr -dc 'A-Za-z0-9' | head -c 28)Aa1!"
RECRUVAULT_DEPLOY_BETTER_AUTH_SECRET="$(openssl rand -hex 32)"
RECRUVAULT_DEPLOY_LINK_SESSION_SECRET="$(openssl rand -hex 32)"
RECRUVAULT_DEPLOY_LOCAL_KEK="$(openssl rand -hex 32)"
RECRUVAULT_DEPLOY_BOOTSTRAP_TOKEN="$(openssl rand -hex 32)"
RECRUVAULT_DEPLOY_INNGEST_EVENT_KEY="$(openssl rand -hex 32)"
RECRUVAULT_DEPLOY_INNGEST_SIGNING_KEY="$(openssl rand -hex 32)"
EOF
  chmod 600 "$SECRETS_FILE"
  echo "    NOTE: Store LOCAL_KEK and BOOTSTRAP_TOKEN in Azure Key Vault / operator vault."
fi

# shellcheck disable=SC1090
source "$SECRETS_FILE"

EXTRA_PARAMS=(
  "environmentName=${ENV_NAME}"
  "location=${LOCATION}"
  "image=${IMAGE}"
  "migrateImage=${MIGRATE_IMAGE}"
  "emailProvider=${EMAIL_PROVIDER}"
  "emailFrom=${EMAIL_FROM}"
  "postgresAdminPassword=${RECRUVAULT_DEPLOY_POSTGRES_PASSWORD}"
  "betterAuthSecret=${RECRUVAULT_DEPLOY_BETTER_AUTH_SECRET}"
  "linkSessionSecret=${RECRUVAULT_DEPLOY_LINK_SESSION_SECRET}"
  "localKek=${RECRUVAULT_DEPLOY_LOCAL_KEK}"
  "bootstrapToken=${RECRUVAULT_DEPLOY_BOOTSTRAP_TOKEN:-}"
  "inngestEventKey=${RECRUVAULT_DEPLOY_INNGEST_EVENT_KEY}"
  "inngestSigningKey=${RECRUVAULT_DEPLOY_INNGEST_SIGNING_KEY}"
  "internalIngressOnly=${INTERNAL_ONLY}"
  "enableStoragePrivateEndpoint=${ENABLE_BLOB_PE}"
)

[[ -n "$ACR_NAME" ]] && EXTRA_PARAMS+=("acrName=${ACR_NAME}")
[[ -n "$APP_URL" ]] && EXTRA_PARAMS+=("appUrl=${APP_URL}")
[[ -n "$TRUSTED_DOMAINS" ]] && EXTRA_PARAMS+=("trustedDomains=${TRUSTED_DOMAINS}")
[[ -n "$ACS_ENDPOINT" ]] && EXTRA_PARAMS+=("azureCommunicationEndpoint=${ACS_ENDPOINT}")
[[ -n "$SMTP_HOST" ]] && EXTRA_PARAMS+=("smtpHost=${SMTP_HOST}")
[[ -n "${RECRUVAULT_DEPLOY_ACS_CONNECTION_STRING:-}" ]] && EXTRA_PARAMS+=("azureCommunicationConnectionString=${RECRUVAULT_DEPLOY_ACS_CONNECTION_STRING}")
[[ -n "${RECRUVAULT_DEPLOY_RESEND_API_KEY:-}" ]] && EXTRA_PARAMS+=("resendApiKey=${RECRUVAULT_DEPLOY_RESEND_API_KEY}")
[[ -n "${RECRUVAULT_DEPLOY_RESEND_WEBHOOK_SECRET:-}" ]] && EXTRA_PARAMS+=("resendWebhookSecret=${RECRUVAULT_DEPLOY_RESEND_WEBHOOK_SECRET}")
[[ -n "${RECRUVAULT_DEPLOY_SMTP_PASS:-}" ]] && EXTRA_PARAMS+=("smtpPass=${RECRUVAULT_DEPLOY_SMTP_PASS}")

if [[ "$PROTECTED_PROFILE" == "true" ]]; then
  EXTRA_PARAMS+=(
    "postgresSkuTier=GeneralPurpose"
    "postgresSkuName=Standard_D2ds_v4"
    "postgresStorageSizeGB=128"
    "postgresHighAvailabilityMode=ZoneRedundant"
    "postgresBackupRetentionDays=35"
    "postgresGeoRedundantBackup=Enabled"
    "redisSkuName=Balanced_B3"
    "redisHighAvailability=Enabled"
    "zoneRedundantContainerApps=true"
    "webCpu=2.0"
    "webMemory=4Gi"
    "webMinReplicas=2"
    "trustedProxyHops=2"
    "logRetentionInDays=365"
  )
fi

if [[ "$WHAT_IF" == "true" ]]; then
  echo "==> Running Bicep what-if preview..."
  az deployment group what-if \
    -g "$RG" \
    -f "$SCRIPT_DIR/main.bicep" \
    -p "${EXTRA_PARAMS[@]}"
  exit 0
fi

echo "==> Deploying Recruvault Bicep template to '$RG'..."
az deployment group create \
  -g "$RG" \
  -n "recruvault-${ENV_NAME}-$(date -u +%Y%m%d%H%M%S)" \
  -f "$SCRIPT_DIR/main.bicep" \
  -p "${EXTRA_PARAMS[@]}" \
  -o none

echo "==> Triggering private VNet database migration + AGSVA seed job..."
MIGRATE_JOB="recruvault-${ENV_NAME}-migrate"
EXEC_NAME=$(az containerapp job start -g "$RG" -n "$MIGRATE_JOB" --query name -o tsv)
echo "    Started execution: $EXEC_NAME — waiting for completion..."
for _ in $(seq 1 60); do
  STATUS=$(az containerapp job execution show -g "$RG" -n "$MIGRATE_JOB" --job-execution-name "$EXEC_NAME" --query properties.status -o tsv)
  if [[ "$STATUS" == "Succeeded" ]]; then
    echo "    Migration job succeeded."
    break
  elif [[ "$STATUS" == "Failed" ]]; then
    echo "Error: migration job '$EXEC_NAME' failed. Inspect ContainerAppConsoleLogs_CL in Log Analytics." >&2
    exit 1
  fi
  sleep 5
done

if [[ "$SKIP_VERIFY" != "true" ]]; then
  "$SCRIPT_DIR/verify.sh" -g "$RG" -e "$ENV_NAME"
fi
