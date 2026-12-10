# Recruvault on Microsoft Azure — Deployment Guide

This guide walks platform administrators through deploying, hardening, verifying, and upgrading self-hosted **Recruvault** on **Azure Container Apps** using the Bicep templates and automation scripts under `deploy/azure/`.

Every deployment is **idempotent**: re-running `deploy.sh`, `Deploy-RecruvaultAzure.ps1`, or `az deployment group create` against the same resource group converges only what changed (for example, rolling out new pinned `@sha256` digests for `web` and `migrate`).

## Contents

1. [What gets deployed](#1-what-gets-deployed)
2. [Prerequisites & workstation tooling](#2-prerequisites--workstation-tooling)
3. [Azure RBAC roles required](#3-azure-rbac-roles-required)
4. [Building & pinning the container images](#4-building--pinning-the-container-images)
5. [First-time deployment](#5-first-time-deployment)
6. [Enterprise & sovereign features](#6-enterprise--sovereign-features)
7. [Post-deployment verification](#7-post-deployment-verification)
8. [Upgrades & rollbacks](#8-upgrades--rollbacks)
9. [Complete Bicep parameter & output reference](#9-complete-bicep-parameter--output-reference)
10. [Troubleshooting](#10-troubleshooting)

---

## 1. What gets deployed

![Recruvault on Microsoft Azure logical architecture](diagrams/export/01-logical-architecture.png)

One Azure resource group holds one isolated Recruvault environment (`dev`, `test`, or `prod`). Globally unique names (PostgreSQL, Redis, Storage Account, ACR, Key Vault) append a deterministic 6-character suffix derived from `uniqueString(resourceGroup().id)` so multiple environments never collide.

| Layer | Resources (`deploy/azure/main.bicep`) | Security & Availability Posture |
|---|---|---|
| **Networking** | VNet `recruvault-<env>-vnet` (`10.62.0.0/16`), 3 subnets (`apps` `/23`, `postgres` `/24`, `private-endpoints` `/24`), `pg-nsg`, `pe-nsg`, Private DNS Zones | PostgreSQL and Managed Redis have **zero public IP** (`publicNetworkAccess: Disabled`); `pg-nsg` allows only TCP `5432` from `apps-subnet`; `pe-nsg` allows only TCP `10000`/`443` from `apps-subnet` |
| **Compute** | Container Apps Environment `recruvault-<env>-apps` (Workload Profiles: `Consumption`), `recruvault-<env>-web` (1–5 replicas), internal `recruvault-<env>-clamav`, internal `recruvault-<env>-inngest`, manual `recruvault-<env>-migrate` Job | Non-root Alpine runtime, HTTPS-only (`allowInsecure: false`), Startup/Liveness (`/api/live`) and Readiness (`/api/health`) probes, `TRUSTED_PROXY_HOPS` |
| **Database** | Azure Database for PostgreSQL Flexible Server v16 (`recruvault-<env>-pg-<hash>`) | Private VNet-integrated, `sslmode=require`, `recruvault` + `inngest` databases, 14–35d PITR backups, optional `ZoneRedundant` HA |
| **Queue State** | Azure Managed Redis (`recruvault-<env>-redis-<hash>`) + Private Endpoint (`recruvault-<env>-redis-pe`) | TLS 1.2 port `10000` (`clientProtocol: Encrypted`), `NoCluster`, `NoEviction` for durable self-hosted Inngest locks & state |
| **Document Storage** | Storage Account `rv<env>st<hash>`, private container `recruvault-documents`, Microsoft Defender for Storage | **Least-privilege default:** `allowSharedKeyAccess: false`, `allowBlobPublicAccess: false`, `allowCrossTenantReplication: false`, `defaultAction: Deny`, 14-day soft delete, container-scoped `Storage Blob Data Contributor` on `recruvault-<env>-storage-mi`, stores envelope-encrypted ciphertext only |
| **Registry (Companion)** | Azure Container Registry (`deploy/azure/acr.bicep`) | `adminUserEnabled: false`, pulled via dedicated `recruvault-<env>-acr-pull` Managed Identity (`AcrPull` only) |
| **Observability** | Log Analytics Workspace (`recruvault-<env>-logs`) + Application Insights (`recruvault-<env>-ai`) + Diagnostic Settings | 90–730d retention, container console/system logs, PostgreSQL, Blob, and Redis diagnostics |
| **Secret Escrow (Optional)** | Azure Key Vault Premium (`deploy/azure/keyvault.bicep`) | RBAC-only, purge protection enabled, 90-day soft delete, `AuditEvent` diagnostics to Log Analytics |

---

## 2. Prerequisites & workstation tooling

### Azure subscription & region

- An active Azure subscription (Pay-As-You-Go, Enterprise Agreement, or CSP) in your Microsoft Entra ID tenant.
- Recommended Australian regions: **`australiaeast`** (Sydney — 3 Availability Zones, Container Apps Workload Profiles, PostgreSQL Flexible Server v16, Managed Redis, Defender for Storage, ACS Email) or **`australiacentral`** (Canberra — government workloads).
- Required resource providers (registered automatically by `deploy.sh`):
  `Microsoft.App`, `Microsoft.DBforPostgreSQL`, `Microsoft.Cache`, `Microsoft.Storage`, `Microsoft.Network`, `Microsoft.OperationalInsights`, `Microsoft.Insights`, `Microsoft.Security`, `Microsoft.ContainerRegistry`.

### Workstation CLI tools

| Tool | Minimum Version | Install (macOS) | Install (Windows) |
|---|---|---|---|
| Azure CLI (`az`) | `2.65+` | `brew install azure-cli` | `winget install Microsoft.AzureCLI` |
| Bicep CLI (`az bicep`) | `0.30+` | `az bicep install` | `az bicep install` |
| `jq` (Bash scripts) | `1.6+` | `brew install jq` | N/A (use PowerShell 7) |
| `openssl` (Bash scripts) | `3.x` | Built-in / Homebrew | N/A (PowerShell uses `.NET RNG`) |
| PowerShell 7 (`pwsh`) | `7.4+` | `brew install --cask powershell` | `winget install Microsoft.PowerShell` |

Sign in and confirm the active tenant and subscription:

```bash
az login --tenant <tenant-guid>
az account set --subscription <subscription-guid>
az account show --query "{name:name, id:id, tenantId:tenantId, user:user.name}" -o table
```

---

## 3. Azure RBAC roles required

| Mode | Required Deployment-Time Role | Notes |
|---|---|---|
| **Recommended (Least-Privilege Managed Identity)** | **Contributor** + **Role Based Access Control Administrator** (or **Owner**) on the target resource group | Required to create the container-scoped `Storage Blob Data Contributor` and `AcrPull` role assignments. Runtime workloads hold zero control-plane roles. |
| **Custom Data-Plane Storage Role (`useCustomStorageRole=true`)** | **Owner** (or custom role with `Microsoft.Authorization/roleDefinitions/write`) | Creates a custom RBAC definition with zero ARM management `actions` and strict blob `dataActions`. |
| **Contributor-Only Fallback** | **Contributor** on the target resource group | Pass `storageAuth='ConnectionString'` and omit `acrName` (supply registry credentials). Not recommended for production. |

---

## 4. Building & pinning the container images

![Recruvault on Microsoft Azure build, Bicep IaC and safe upgrade pipeline](diagrams/export/05-deployment-pipeline.png)

Recruvault builds two targets from `Dockerfile`:

1. **`runner`** (`recruvault:<tag>`) — minimal Next.js 16 standalone production server with zero package managers.
2. **`migrate`** (`recruvault-migrate:<tag>`) — minimal runtime tools image containing `drizzle-kit`, `tsx`, `drizzle/`, and `src/db/seed.ts`.

Use `deploy/azure/acr-build.yaml` with `az acr run` to build both images natively on `linux/amd64` inside ACR with `DOCKER_BUILDKIT=1` (no local Docker daemon required):

```bash
# 1. Provision the private ACR (admin user disabled)
ACR_NAME=$(az deployment group create \
  -g rg-recruvault-prod \
  -n recruvault-prod-acr \
  -f deploy/azure/acr.bicep \
  -p environmentName=prod location=australiaeast \
  --query properties.outputs.acrName.value -o tsv)

# 2. Build both linux/amd64 targets in Azure using Docker BuildKit
APP_VERSION=$(node -p "require('./package.json').version")
COMMIT_SHA=$(git rev-parse --short=7 HEAD)
TAG="${APP_VERSION}-${COMMIT_SHA}"

az acr run \
  --registry "$ACR_NAME" \
  --resource-group rg-recruvault-prod \
  --file deploy/azure/acr-build.yaml \
  --platform linux/amd64 \
  --set "TAG=${TAG}" \
  --set "TRUSTED_DOMAINS=recruvault.agency.gov.au" \
  .

# 3. Resolve immutable @sha256 digests (never deploy :latest)
ACR_SERVER=$(az acr show -g rg-recruvault-prod -n "$ACR_NAME" --query loginServer -o tsv)
WEB_DIGEST=$(az acr repository show --name "$ACR_NAME" --image "recruvault:${TAG}" --query digest -o tsv)
MIG_DIGEST=$(az acr repository show --name "$ACR_NAME" --image "recruvault-migrate:${TAG}" --query digest -o tsv)
export RECRUVAULT_AZURE_IMAGE="${ACR_SERVER}/recruvault@${WEB_DIGEST}"
export RECRUVAULT_AZURE_MIGRATE_IMAGE="${ACR_SERVER}/recruvault-migrate@${MIG_DIGEST}"
```

---

## 5. First-time deployment

### Option A — Automated script (Recommended: Bash or PowerShell 7)

The deployment scripts handle preflight checks, provider registration, ACR provisioning + BuildKit image builds, local `chmod 600` secret generation (never printed, git-ignored), `--what-if` preview, Bicep deployment, private VNet database migration execution, and 12-point post-deploy verification:

**macOS / Linux / WSL:**
```bash
# Standard production deployment with Azure Communication Services Email
./deploy/azure/deploy.sh \
  --resource-group rg-recruvault-prod \
  --location australiaeast \
  --environment prod \
  --email-provider acs \
  --email-from DoNotReply@recruvault.agency.gov.au \
  --acs-endpoint https://recruvault-prod-acs.australia.communication.azure.com \
  --build-image

# High-assurance / PROTECTED profile (internal ingress, Blob PE, ZoneRedundant PG, HA Redis, 365d logs)
./deploy/azure/deploy.sh \
  --resource-group rg-recruvault-prod \
  --location australiaeast \
  --environment prod \
  --email-provider acs \
  --email-from DoNotReply@recruvault.agency.gov.au \
  --acs-endpoint https://recruvault-prod-acs.australia.communication.azure.com \
  --app-url https://recruvault.agency.gov.au \
  --trusted-domains recruvault.agency.gov.au \
  --protected \
  --build-image
```

**Windows / PowerShell 7:**
```powershell
./deploy/azure/Deploy-RecruvaultAzure.ps1 `
  -ResourceGroupName rg-recruvault-prod `
  -Location australiaeast `
  -EnvironmentName prod `
  -EmailProvider acs `
  -EmailFrom DoNotReply@recruvault.agency.gov.au `
  -AcsEndpoint https://recruvault-prod-acs.australia.communication.azure.com `
  -BuildImage
```

> **Provisioning duration:** First-run provisioning on an empty resource group takes **15–20 minutes** (PostgreSQL Flexible Server VNet delegation and Azure Managed Redis Private Endpoint provision in parallel). Subsequent upgrades take **1–2 minutes**.

### Option B — Direct Azure CLI + `main.bicepparam`

```bash
export RECRUVAULT_AZURE_ENV="prod"
export RECRUVAULT_AZURE_ACR_NAME="$ACR_NAME"
export RECRUVAULT_AZURE_EMAIL_PROVIDER="acs"
export RECRUVAULT_AZURE_EMAIL_FROM="DoNotReply@recruvault.agency.gov.au"
export RECRUVAULT_AZURE_ACS_ENDPOINT="https://recruvault-prod-acs.australia.communication.azure.com"

export RECRUVAULT_DEPLOY_POSTGRES_PASSWORD="$(openssl rand -base64 36 | tr -dc 'A-Za-z0-9' | head -c 28)Aa1!"
export RECRUVAULT_DEPLOY_BETTER_AUTH_SECRET="$(openssl rand -hex 32)"
export RECRUVAULT_DEPLOY_LINK_SESSION_SECRET="$(openssl rand -hex 32)"
export RECRUVAULT_DEPLOY_LOCAL_KEK="$(openssl rand -hex 32)"
export RECRUVAULT_DEPLOY_BOOTSTRAP_TOKEN="$(openssl rand -hex 32)"
export RECRUVAULT_DEPLOY_INNGEST_EVENT_KEY="$(openssl rand -hex 32)"
export RECRUVAULT_DEPLOY_INNGEST_SIGNING_KEY="$(openssl rand -hex 32)"

az group create -n rg-recruvault-prod -l australiaeast
az deployment group what-if -g rg-recruvault-prod -f deploy/azure/main.bicep -p deploy/azure/main.bicepparam
az deployment group create  -g rg-recruvault-prod -f deploy/azure/main.bicep -p deploy/azure/main.bicepparam
az containerapp job start   -g rg-recruvault-prod -n recruvault-prod-migrate
```

---

## 6. Enterprise & sovereign features

### 6.1 First-owner `/setup` bootstrap and token retirement

1. Retrieve the generated `BOOTSTRAP_TOKEN` from `deploy/azure/.secrets.<env>.env` (or your Key Vault escrow) and deliver it to the initial organisation owner via an out-of-band channel (never email).
2. The first owner visits `https://<your-host>/setup`, registers their account, clicks the email verification link, and submits the organisation name, `BOOTSTRAP_TOKEN`, and a freshly generated customer encryption key (saved outside Recruvault).
3. Once `/setup` completes, it closes permanently across all replicas. **Retire `BOOTSTRAP_TOKEN`** immediately by clearing it from your secret store and re-running Bicep with `bootstrapToken=''`.
4. Leave `allowRecruiterSignup=false`; onboard additional recruiters, reviewers, and compliance officers from **Settings → Users and roles**.

### 6.2 Custom domain & TLS

1. Deploy first with `appUrl=''` to confirm `/api/live` and `/api/health` on the Container Apps HTTPS FQDN.
2. Fetch `customDomainVerificationId` (`az containerapp show -g rg-recruvault-prod -n recruvault-prod-web --query properties.customDomainVerificationId -o tsv`), create the DNS `CNAME` and `asuid.<subdomain>` TXT records, and bind a managed TLS certificate (or terminate custom TLS on Azure Front Door Premium / App Gateway WAF v2 when `internalIngressOnly=true`).
3. Re-run deployment with `--app-url https://recruvault.agency.gov.au --trusted-domains recruvault.agency.gov.au` (and rebuild the web image with matching `TRUSTED_DOMAINS` for Next.js remote image allowlisting).

### 6.3 Azure Communication Services Email (Managed Identity vs Connection String)

- **Managed Identity (Recommended):** Create an Azure Communication Services resource + Email Communication Services domain in the **Australia** data location, verify SPF/DKIM/DMARC DNS records, and grant `recruvault-<env>-web`'s System-Assigned Managed Identity (`webPrincipalId` output) the **Communication and Email Service Owner** (or custom email-send) role on the ACS resource. Pass `emailProvider=acs` and `azureCommunicationEndpoint=https://<acs>.australia.communication.azure.com`.
- **Connection String Fallback:** Set `RECRUVAULT_DEPLOY_ACS_CONNECTION_STRING` before running `deploy.sh`.
- **Enterprise SMTP or Resend:** Pass `--email-provider smtp --smtp-host smtp.agency.internal` or `--email-provider resend` (with `RECRUVAULT_DEPLOY_RESEND_API_KEY` and `RECRUVAULT_DEPLOY_RESEND_WEBHOOK_SECRET`).

### 6.4 Azure Key Vault Premium escrow (`deploy/azure/keyvault.bicep`)

Provision a purge-protected, RBAC-only Key Vault Premium to escrow operator copies of `LOCAL_KEK`, `BETTER_AUTH_SECRET`, and backup archive keys in a separate access domain from PostgreSQL and Blob backups:

```bash
LA_ID=$(az monitor log-analytics workspace show -g rg-recruvault-prod -n recruvault-prod-logs --query id -o tsv)
az deployment group create \
  -g rg-recruvault-prod \
  -n recruvault-prod-kv \
  -f deploy/azure/keyvault.bicep \
  -p environmentName=prod location=australiaeast skuName=premium logAnalyticsWorkspaceId="$LA_ID"
```

### 6.5 ClamAV inline scanning + Microsoft Defender for Storage

![Recruvault on Microsoft Azure document security, envelope encryption and crypto-shredding](diagrams/export/06-security-controls.png)

- `recruvault-<env>-clamav` runs internally on TCP `3310`. On first boot it downloads ClamAV virus signatures (2–4 minutes). During that window `/api/health` reports `status: "degraded", scanner: "unavailable"` and document uploads fail closed until `clamd` responds `PONG`.
- Microsoft Defender for Storage (`enableDefenderForStorage=true`) adds platform threat detection on `rv<env>st<hash>`.

---

## 7. Post-deployment verification

Run the 12-point verification script after every deployment or upgrade:

```bash
# macOS / Linux
./deploy/azure/verify.sh -g rg-recruvault-prod -e prod

# Windows / PowerShell 7
./deploy/azure/Test-RecruvaultAzure.ps1 -ResourceGroupName rg-recruvault-prod -EnvironmentName prod
```

It verifies:

1. PostgreSQL `publicNetworkAccess == Disabled`
2. PostgreSQL subnet NSG (`pg-nsg`) denies non-app VNet inbound
3. Private Endpoints subnet NSG (`pe-nsg`) denies non-app VNet inbound
4. Blob Storage `allowBlobPublicAccess == false`
5. Blob Storage `allowSharedKeyAccess == false` (Managed Identity only)
6. Blob Storage firewall `defaultAction == Deny` + `minimumTlsVersion == TLS1_2`
7. Web Container App `allowInsecure == false` (HTTPS-only)
8. ClamAV Container App `ingress.external == false`
9. Inngest Container App `ingress.external == false`
10. `GET /api/live` returns HTTP `200`
11. `GET /api/health` reports `database: "ok"` and `storage: "ok"` (confirming Managed Identity Blob access)
12. `Strict-Transport-Security` header present AND unsigned `PUT /api/inngest` returns HTTP `401`

---

## 8. Upgrades & rollbacks

1. Record the currently running digests:
   ```bash
   az containerapp show -g rg-recruvault-prod -n recruvault-prod-web --query "properties.template.containers[0].image" -o tsv
   az containerapp job show -g rg-recruvault-prod -n recruvault-prod-migrate --query "properties.template.containers[0].image" -o tsv
   ```
2. Verify PostgreSQL PITR backup freshness (or take a manual snapshot/dump).
3. Run `./deploy/azure/deploy.sh ... --build-image` (or pass newly pinned `--image` and `--migrate-image` digests).
4. `deploy.sh` updates the Bicep deployment, runs `recruvault-<env>-migrate`, waits for `Succeeded`, and executes `verify.sh`.
5. **Rollback:** If a code regression occurs without an incompatible schema change, re-run `deploy.sh` with the previous pinned `--image` and `--migrate-image` digests. If a forward-only migration caused an issue, restore PostgreSQL via Azure PITR to the timestamp before the upgrade (see [Operations Runbook](operations-runbook.md#7-backup--point-in-time-restore-pitr-drill)).

---

## 9. Complete Bicep parameter & output reference

### Key Parameters (`deploy/azure/main.bicep`)

| Parameter | Default | Description |
|---|---|---|
| `location` | `resourceGroup().location` | Azure region (`australiaeast` recommended) |
| `environmentName` | `'prod'` | Environment label (`dev`, `test`, `prod`, 2–16 chars) |
| `image` | *(required)* | Pinned `@sha256` web (`runner`) image |
| `migrateImage` | *(required)* | Pinned `@sha256` migration (`migrate`) image |
| `appUrl` | `''` | Custom `https://` origin (defaults to ACA HTTPS FQDN) |
| `trustedDomains` | `''` | Comma-separated CSP/image hostnames |
| `trustedProxyHops` | `1` | `1` for ACA ingress; `2` behind Front Door / App Gateway |
| `storageAuth` | `'ManagedIdentity'` | `'ManagedIdentity'` (`allowSharedKeyAccess: false`) or `'ConnectionString'` |
| `useCustomStorageRole` | `false` | Creates zero-control-plane custom Blob data role |
| `enableStoragePrivateEndpoint` | `false` | Sets Storage `publicNetworkAccess: Disabled` + Blob Private Endpoint |
| `enableDefenderForStorage` | `true` | Enables Microsoft Defender for Storage on-upload scanning |
| `inngestMode` | `'self-hosted'` | `'self-hosted'` (internal ACA + PG + Redis) or `'cloud'` |
| `emailProvider` | `'acs'` | `'acs'`, `'smtp'`, or `'resend'` |
| `emailFrom` | *(required)* | Verified sender email address |
| `internalIngressOnly` | `false` | Disables public IP on ACA Environment for Front Door / App GW WAF |
| `zoneRedundantContainerApps` | `false` | Enables multi-AZ Container Apps Environment |
| `postgresSkuTier` / `postgresSkuName` | `'Burstable'` / `'Standard_B2s'` | Use `'GeneralPurpose'` / `'Standard_D2ds_v4'` for ZoneRedundant HA |
| `postgresHighAvailabilityMode` | `'Disabled'` | `'Disabled'`, `'SameZone'`, or `'ZoneRedundant'` |
| `redisSkuName` / `redisHighAvailability` | `'Balanced_B0'` / `'Disabled'` | Use `'Balanced_B3'` / `'Enabled'` for enterprise SLA |
| `logRetentionInDays` | `90` | 30–730 days (`365`+ for ISM) |

### Outputs (`deploy/azure/main.bicep`)

`appUrl`, `webFqdn`, `webAppName`, `webPrincipalId`, `migrateJobName`, `clamavAppName`, `inngestAppName`, `containerEnvironmentName`, `postgresServerName`, `postgresFqdn`, `redisName`, `storageAccountName`, `storageBlobEndpoint`, `storageContainerName`, `storageManagedIdentityClientId`, `acrPullIdentityPrincipalId`, `logAnalyticsWorkspaceName`, `logAnalyticsCustomerId`, `appInsightsName`, `vnetName`.

---

## 10. Troubleshooting

| Symptom | Likely Cause | Resolution |
|---|---|---|
| `/api/health` returns `200` with `status: "degraded", scanner: "unavailable"` | ClamAV is still downloading initial virus signatures (first 2–4 min) or OOM-killed with <2 GiB RAM | Check `recruvault-<env>-clamav` console logs in Log Analytics; ensure `clamavMemory >= 2Gi`. |
| `/api/health` returns `503` with `storage: "unavailable"` | RBAC propagation delay (up to 3 min after first deploy) or Storage firewall blocking subnet | Wait 2 minutes and retry; verify `recruvault-<env>-storage-mi` holds `Storage Blob Data Contributor` on container `recruvault-documents`. |
| `/api/health` returns `200` with `jobs: "backlog"` | Self-hosted Inngest cannot reach `https://<webFqdn>/api/inngest` or `INNGEST_SIGNING_KEY` mismatch | Verify `recruvault-<env>-inngest` logs and confirm `INNGEST_SIGNING_KEY` is 64 hex characters matching `web`. |
| Web revision crashes on boot with `Invalid environment configuration` | Startup fail-closed check in `src/lib/env.ts` rejected missing/reused secret or non-HTTPS `APP_URL` | Query `ContainerAppConsoleLogs_CL` for the exact field error; fix parameter and re-run `deploy.sh`. |
| `az acr run` fails with `unauthorized` or quota error | ACR SKU or subscription Tasks quota | Verify `az acr show` and ensure ACR Tasks are enabled in the subscription. |
