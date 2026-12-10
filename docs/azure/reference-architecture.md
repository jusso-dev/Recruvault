# Recruvault on Microsoft Azure — Reference Architecture

Recruvault runs as a self-hosted, single-subscription **Azure Container Apps** stack deployed via Bicep (`deploy/azure/main.bicep`). Every component — web compute, inline ClamAV malware scanning, self-hosted Inngest background job orchestration, PostgreSQL database, Managed Redis queue state, envelope-encrypted document blobs, secrets, and telemetry — remains strictly inside the customer's own Azure subscription and chosen Australian region (`australiaeast` or `australiacentral`).

All architecture figures below are generated deterministically from [diagrams/build_drawio.py](diagrams/build_drawio.py) into an editable multi-page draw.io workbook ([diagrams/recruvault-azure.drawio](diagrams/recruvault-azure.drawio)) using **official Microsoft Azure icons** (`img/lib/azure2/...`) styled in the Kelpie documentation brand palette.

---

## 1. Logical Architecture

![Recruvault on Microsoft Azure logical architecture](diagrams/export/01-logical-architecture.png)

### Core Components

| Azure Service | Resource Name Pattern | Purpose | Minimum Production Sizing |
|---|---|---|---|
| **Azure Container Apps Environment** | `recruvault-<env>-apps` | VNet-integrated Workload Profiles environment (`Consumption`) | 1 environment per deployment |
| **Container App: Web** | `recruvault-<env>-web` | Next.js 16 standalone web, BetterAuth, Vault crypto, API v1, MCP, `/api/inngest` | `1.0 vCPU / 2 GiB`, 1–5 replicas (`2.0 vCPU / 4 GiB`, 2–5 replicas for PROTECTED) |
| **Container App: Inngest** | `recruvault-<env>-inngest` | Self-hosted signed Inngest (`--no-ui`, internal HTTP 8288): outbox drain, reminders, retention purge, reconciler, backups | `0.5 vCPU / 1 GiB`, 1 replica (or Inngest Cloud) |
| **Container App: ClamAV** | `recruvault-<env>-clamav` | Internal `clamd` TCP `3310` (`zINSTREAM`) scanning plaintext uploads before envelope encryption | `1.0 vCPU / 2 GiB`, 1–2 replicas |
| **Container Apps Job: Migrate** | `recruvault-<env>-migrate` | Manual-trigger private VNet job applying Drizzle schema migrations + AGSVA reference vocabulary seed | `0.5 vCPU / 1 GiB` (one-shot per release) |
| **Azure Database for PostgreSQL Flexible Server** | `recruvault-<env>-pg-<hash>` | Application & Inngest databases (`PostgreSQL 16`, private delegated subnet, `sslmode=require`) | `Standard_B2s` (small prod); `Standard_D2ds_v4` + `ZoneRedundant` HA (enterprise/PROTECTED) |
| **Azure Managed Redis** | `recruvault-<env>-redis-<hash>` | Durable queue & lock store for self-hosted Inngest (`Encrypted`, `NoCluster`, `NoEviction`, TLS 1.2 port `10000`) | `Balanced_B0` (dev/small prod); `Balanced_B3` + HA `Enabled` (enterprise/PROTECTED) |
| **Azure Storage Account (Blob)** | `rv<env>st<hash>` | Private container `recruvault-documents` (`allowBlobPublicAccess=false`, `allowSharedKeyAccess=false`, 14-day soft delete) | `Standard_ZRS` (prod) or `Standard_GZRS` (geo-redundant) |
| **Microsoft Defender for Storage** | `current` (scoped to storage) | Defense-in-depth storage threat detection complementing inline ClamAV plaintext scanning | Enabled by default (`enableDefenderForStorage=true`, cap `5000 GB/mo`) |
| **Azure Container Registry (ACR)** | `rv<env>acr<hash>` | Hosts pinned `linux/amd64` `recruvault` & `recruvault-migrate` images (`@sha256:...`), pulled via Managed Identity `AcrPull` | `Basic` (dev/small); `Premium` + Private Link (PROTECTED) |
| **Log Analytics Workspace** | `recruvault-<env>-logs` | Central container console/system logs and PostgreSQL / Blob / Redis diagnostics | `PerGB2018`, 90 days default (`365`+ days for ISM) |
| **Application Insights** | `recruvault-<env>-ai` | Workspace-backed application telemetry and availability monitoring | Workspace-backed on `recruvault-<env>-logs` |
| **Azure Communication Services (Email)** | Customer ACS resource | Australian-resident transactional email (`EMAIL_PROVIDER=acs`) for auth, invitations, OTPs, and alerts | Optional; alternatives are on-prem SMTP relay or Resend |
| **Azure Key Vault (Optional)** | `rv-<env>-kv-<hash>` | RBAC, purge-protected escrow for operator `LOCAL_KEK`, backup keys, and recovery secrets | `Premium` (FIPS 140-3 Level 3 HSM-backed) recommended |

Globally unique resource names (PostgreSQL, Redis, Storage Account, ACR, Key Vault) append a deterministic 6-character suffix derived from `uniqueString(resourceGroup().id)` so separate environments (`dev`, `test`, `prod`) and repeated Bicep runs never collide.

---

## 2. Network Topology & Data Flows

![Recruvault on Microsoft Azure VNet isolation and network data flows](diagrams/export/02-network-data-flows.png)

### VNet & Subnet Layout (Default `10.62.0.0/16`)

| Subnet | Default CIDR | Delegation / Endpoints | NSG / Policy | Purpose |
|---|---|---|---|---|
| `recruvault-<env>-apps-subnet` | `10.62.0.0/23` | Delegated to `Microsoft.App/environments`; Service Endpoint `Microsoft.Storage` | Environment-managed + optional Hub Firewall UDR | Hosts `web`, `inngest`, `clamav`, and `migrate` Container Apps Job |
| `recruvault-<env>-postgres-subnet` | `10.62.2.0/24` | Delegated to `Microsoft.DBforPostgreSQL/flexibleServers` | `recruvault-<env>-pg-nsg` (TCP `5432` from `apps-subnet` ONLY; deny all other VNet inbound) | Hosts PostgreSQL Flexible Server privately (`publicNetworkAccess: Disabled`) |
| `recruvault-<env>-private-endpoints-subnet` | `10.62.3.0/24` | `privateEndpointNetworkPolicies: Enabled` | `recruvault-<env>-pe-nsg` (TCP `10000` Redis & TCP `443` Blob PE from `apps-subnet` ONLY; deny all other VNet inbound) | Hosts Azure Managed Redis Private Endpoint and optional Blob Storage Private Endpoint |

### Network Security Invariants

1. **Zero public database access:** PostgreSQL Flexible Server enforces `publicNetworkAccess: 'Disabled'` with zero public IP or firewall rules. Only `apps-subnet` can reach TCP `5432` via `pg-nsg`.
2. **Zero public Redis access:** Azure Managed Redis enforces `publicNetworkAccess: 'Disabled'`, `clientProtocol: 'Encrypted'`, `minimumTlsVersion: '1.2'`, `clusteringPolicy: 'NoCluster'`, and `evictionPolicy: 'NoEviction'`, reachable exclusively via its Private Endpoint on TCP `10000`.
3. **Zero public ClamAV or Inngest exposure:** Both `recruvault-<env>-clamav` (TCP `3310`) and `recruvault-<env>-inngest` (HTTP `8288`, `--no-ui`) use `ingress.external: false` inside the Container Apps Environment.
4. **Deny-by-default Storage firewall:** The Storage Account enforces `allowBlobPublicAccess: false`, `allowSharedKeyAccess: false`, `minimumTlsVersion: 'TLS1_2'`, `supportsHttpsTrafficOnly: true`, and `networkAcls.defaultAction: 'Deny'`, allowing only `apps-subnet` (or Private Endpoint when `enableStoragePrivateEndpoint=true`) and trusted Azure services.
5. **HTTPS-only ingress & proxy fidelity:** Web ingress sets `allowInsecure: false` and `TRUSTED_PROXY_HOPS=1` (or `2` behind Azure Front Door / Application Gateway) so BetterAuth, origin checks, and database-backed rate limits always read the true client IP address.

---

## 3. Identity, Managed Identities & Cryptographic Key Separation

![Recruvault on Microsoft Azure identity, Managed Identities and key separation](diagrams/export/03-identity-access.png)

- **Zero shared storage keys:** `main.bicep` creates a dedicated User-Assigned Managed Identity (`recruvault-<env>-storage-mi`) scoped **strictly to the single `recruvault-documents` container** (not the storage account or resource group) and disables storage account shared keys (`allowSharedKeyAccess: false`). Set `useCustomStorageRole=true` to use a zero-control-plane custom data role.
- **Registry pull without admin credentials:** Passing `acrName` creates a dedicated User-Assigned Managed Identity (`recruvault-<env>-acr-pull`) granted **only** `AcrPull` (`7f951dda-4ed3-4680-a7ca-43fe172d538d`) on that single ACR. ACR admin users stay disabled.
- **Zero-privilege sidecar workloads:** `clamav` receives `identity: None` and zero secrets. `inngest` receives `identity: None` and only the Inngest database/Redis URIs plus signing keys — it cannot read the `recruvault` application database or Blob Storage.
- **Off-server customer vault keys:** Organisation owners and job seekers enrol their own customer encryption keys outside Recruvault. Per-record and per-document AES-256-GCM data encryption keys (DEKs) are wrapped by the owner's customer key. Azure Storage administrators, PostgreSQL DBAs, and backup archives only ever see ciphertext.
- **Fail-closed startup validation:** `src/lib/env.ts` validates seven distinct high-entropy deployment secrets at boot and refuses to start with placeholder values, reused secrets, default credentials, `INNGEST_DEV`, `SCAN_DISABLED`, or non-HTTPS `APP_URL`.

---

## 4. High-Assurance / PROTECTED Target Topology

![Recruvault on Microsoft Azure high-assurance PROTECTED target topology](diagrams/export/04-protected-network.png)

Although Recruvault's maximum handling classification is **OFFICIAL: Sensitive** (candidate-declared clearance metadata and career documents only — never classified material), Australian Government agencies and regulated enterprises frequently host OFFICIAL: Sensitive systems inside a **PROTECTED-grade** Azure landing zone (ISM / IRAP / APRA CPS 234). Activate these controls directly via `--protected` (`deploy.sh`) or `-Protected` (`Deploy-RecruvaultAzure.ps1`):

| Hardening Control | Bicep Parameter / Hub Azure Service |
|---|---|
| Internal-only Container Apps (zero public ingress IP) | `internalIngressOnly = true`, `trustedProxyHops = 2` |
| Edge WAF & TLS 1.2/1.3 termination | Azure Front Door Premium (Private Link origin) or Application Gateway WAF v2 (OWASP DRS 2.1 Prevention) |
| Private Blob Storage (`publicNetworkAccess: Disabled`) | `enableStoragePrivateEndpoint = true` |
| Zone-redundant Container Apps compute | `zoneRedundantContainerApps = true`, `webCpu = '2.0'`, `webMemory = '4Gi'`, `webMinReplicas = 2` |
| High-availability PostgreSQL + geo-backup | `postgresSkuTier = 'GeneralPurpose'`, `postgresSkuName = 'Standard_D2ds_v4'`, `postgresStorageSizeGB = 128`, `postgresHighAvailabilityMode = 'ZoneRedundant'`, `postgresBackupRetentionDays = 35`, `postgresGeoRedundantBackup = 'Enabled'` |
| High-availability Redis for Inngest | `redisSkuName = 'Balanced_B3'`, `redisHighAvailability = 'Enabled'` |
| Private Container Registry | `deploy/azure/acr.bicep` with `sku = 'Premium'`, `publicNetworkAccess = 'Disabled'` + Private Endpoint |
| HSM-backed operator secret escrow | `deploy/azure/keyvault.bicep` (`skuName = 'premium'`, `publicNetworkAccess = 'Disabled'`, purge protection enabled) |
| Controlled outbound egress | UDR `0.0.0.0/0` -> Hub Azure Firewall Premium allowing only ACS/SMTP, ClamAV mirror, ACR, Entra OAuth |
| Operator database maintenance | Hub Azure Bastion + Entra PIM JIT jump host (zero public port 5432 or SSH) |
| Long-term audit retention & SIEM | `logRetentionInDays = 365` (or `730`) + Microsoft Sentinel onboarding + AMPLS |

---

## 5. Build, Bicep IaC & Safe Upgrade Pipeline

![Recruvault on Microsoft Azure BuildKit image build, Bicep IaC and safe upgrade pipeline](diagrams/export/05-deployment-pipeline.png)

- **Native ACR BuildKit builds:** `deploy/azure/acr-build.yaml` builds both `recruvault` (`runner` target) and `recruvault-migrate` (`migrate` target) natively on `linux/amd64` inside ACR with `DOCKER_BUILDKIT=1` — no local Docker daemon or Apple Silicon QEMU emulation is needed.
- **Immutable digest pinning:** `deploy.sh` and `Deploy-RecruvaultAzure.ps1` resolve both `@sha256:...` digests immediately after build and reject `:latest`.
- **Private VNet migration before cutover:** `recruvault-<env>-migrate` runs as a Container Apps Job inside `apps-subnet`, applying Drizzle migrations transactionally and seeding AGSVA clearance vocabularies before new web traffic shifts.
- **Zero-downtime revisions:** Container Apps keeps the active revision serving until the new revision passes Startup (`/api/live`) and Readiness (`/api/health`, proving PostgreSQL + Azure Blob Managed Identity connectivity).

---

## 6. Document Security, Malware Scanning & Crypto-Shredding

![Recruvault on Microsoft Azure document security, envelope encryption and crypto-shredding](diagrams/export/06-security-controls.png)

- **Why ClamAV runs inline *and* Defender runs on Storage:** Recruvault encrypts every uploaded document with a unique per-document AES-256-GCM DEK *before* writing bytes to Azure Blob Storage. Cloud storage malware scanners cannot inspect client-side ciphertext. Therefore, Recruvault buffers uploads in memory, verifies real file signatures via magic-byte sniffing, streams plaintext bytes over internal TCP `3310` (`zINSTREAM`) to `recruvault-<env>-clamav`, and refuses the upload fail-closed if ClamAV reports `FOUND` or is unreachable. Microsoft Defender for Storage provides an additional platform threat-detection layer on the storage account.
- **Opaque keys & watermarked views:** Blob paths use UUIDs (`scope/owner/uuid`) with zero filenames in object storage. Authorised views unwrap the DEK in memory and burn viewer identity + UTC timestamp watermarks into PDFs (`src/lib/watermark.ts`).
- **Atomic crypto-shredding:** Retention purges and job-seeker account deletion nullify wrapped DEKs in a single PostgreSQL transaction, immediately rendering ciphertext unreadable, then enqueue durable deletion of the blob plus all versions and snapshots (`AZURE_STORAGE_DELETE_ALL_VERSIONS=true`) with nightly storage reconciliation.

---

## 7. Sizing Tiers & Estimated Azure Cost Range

Indicative **Australia East** pay-as-you-go monthly estimates (AUD, excluding customer Entra ID licensing, Hub Front Door/Firewall egress, ACS email volume, and Defender per-GB scan volume). Hub services shown in Diagram 04 (Front Door Premium, Azure Firewall, Bastion, Sentinel) typically live in the customer's shared platform landing zone.

| Tier | Compute (ACA) | PostgreSQL v16 | Azure Managed Redis | Storage + ACR + Logs | Estimated Monthly (AUD) |
|---|---|---|---|---|---|
| **Dev / Evaluation** | Web 1× `1.0 vCPU / 2 GiB`, ClamAV 1× `1.0 / 2 GiB`, Inngest 1× `0.5 / 1 GiB` | Burstable `Standard_B1ms` (32 GiB, 7d backup) | `Balanced_B0` (HA Disabled) + PE | `Standard_LRS` + Basic ACR + 30d Logs (`enableDefenderForStorage=false`) | ~$220 – $360 / mo |
| **Small Production** | Web 1–3× `1.0 vCPU / 2 GiB`, ClamAV 1× `1.0 / 2 GiB`, Inngest 1× `0.5 / 1 GiB` | Burstable `Standard_B2s` (64 GiB, 14d backup) | `Balanced_B1` (HA Enabled) + PE | `Standard_ZRS` + Defender + Basic ACR + 90d Logs | ~$540 – $860 / mo |
| **Enterprise / PROTECTED** | Web 2–5× `2.0 vCPU / 4 GiB` (`zoneRedundant`), ClamAV 2× `1.0 / 2 GiB`, Inngest 1× `0.5 / 1 GiB` | GeneralPurpose `Standard_D2ds_v4` `ZoneRedundant` (128 GiB, 35d geo-backup) | `Balanced_B3` (HA Enabled) + PE | `Standard_ZRS` + Blob PE + Defender + Key Vault Premium + ACR Premium + customer hub WAF / Firewall / Bastion + 365d Logs/Sentinel | ~$2,600 – $4,400 / mo |

---

## 8. Backup, Logging & Shared Responsibility

- **Centralised telemetry:** Container stdout/stderr (Pino structured JSON with automatic redaction of passwords, tokens, emails, OTPs, and API keys), HTTP probe logs, PostgreSQL audit/server logs, Blob Storage read/write/delete logs, and Redis metrics stream into Log Analytics (`recruvault-<env>-logs`) and Application Insights (`recruvault-<env>-ai`).
- **Tamper-evident application audit trail:** Recruvault additionally maintains an append-only, per-organisation hash-chained audit table in PostgreSQL with zero PII.
- **Backups & RPO/RTO:** PostgreSQL Flexible Server automated PITR backups (14–35 days, optional geo-redundancy) and Blob 14-day soft delete protect against operational loss. Combine with Recruvault's encrypted `.rvbak` archive workflow (`docs/operations.md`) and practise isolated restore drills quarterly.
- **Shared responsibility:** Microsoft manages physical data centres, hypervisors, and Azure PaaS control planes; the customer manages subscription RBAC, Entra PIM, network landing zones, customer encryption key custody, ClamAV/image patch cadence, and retention policy alignment.
