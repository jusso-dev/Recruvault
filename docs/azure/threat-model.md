# Recruvault on Microsoft Azure — Threat Model & Least-Privilege Analysis

This document defines the trust boundaries, STRIDE threat register, least-privilege Azure RBAC assignments, network flow matrix, and IRAP / ISM hardening checklist for self-hosted **Recruvault** on Microsoft Azure (`deploy/azure/main.bicep`).

> **Classification scope:** Recruvault is designed for **OFFICIAL: Sensitive** at most (candidate-declared clearance metadata, resumes, cover letters, job descriptions, and NDAs). Identity documents, right-to-work evidence, and police-check documents are intentionally excluded by product design. Never store classified material in Recruvault.

---

## 1. Threat Model Diagram & Trust Boundaries

![Recruvault on Microsoft Azure STRIDE threat model and trust boundaries](diagrams/export/07-threat-model.png)

### Trust Boundaries

| Boundary | Scope | Controls Enforced |
|---|---|---|
| **TB-1** | Untrusted Internet (browsers, API/MCP clients, attackers) | Zero trust. All inputs validated with Zod; auth endpoints DB-rate-limited; secure links require OTP step-up; API keys hashed & scope-limited. |
| **TB-2** | Edge TLS & Ingress (ACA HTTPS Ingress or Hub Front Door Premium + WAF) | TLS 1.2+ only (`allowInsecure: false`), HSTS 2 years, nonce-based strict CSP, `X-Frame-Options: DENY`, `TRUSTED_PROXY_HOPS`, OWASP DRS 2.1 WAF (PROTECTED). |
| **TB-3** | Container Apps Spoke Compute (`10.62.0.0/23`) | Non-root Alpine container, zero package managers, server-side RBAC + tenant ownership guards (`src/lib/guards.ts`), fail-closed env validation (`src/lib/env.ts`). |
| **TB-4** | Private Data Plane (PostgreSQL `10.62.2.0/24` & Redis PE `10.62.3.0/24`) | `publicNetworkAccess: Disabled`, `pg-nsg` (TCP `5432` from `apps-subnet` only), `pe-nsg` (TCP `10000` from `apps-subnet` only), mandatory TLS (`sslmode=require`), field-level encrypted PII. |
| **TB-5** | Private Object Storage (`recruvault-documents` Blob container) | `allowBlobPublicAccess: false`, `allowSharedKeyAccess: false`, container-scoped Managed Identity RBAC, firewall `defaultAction: Deny` (or Blob Private Endpoint), ciphertext blobs under opaque UUID keys only. |
| **TB-6** | Internal Mesh Services (`clamav` TCP `3310`, `inngest` HTTP `8288`) | `ingress.external: false`, `identity: None`, Inngest `--no-ui`, HMAC-signed callbacks to `/api/inngest` (unsigned requests return `401`), id-only event payloads (zero PII in job queues). |
| **TB-7** | Customer Encryption Key Boundary | Organisation owners and job seekers hold customer keys off-server. Recruvault stores only verifiers and wrapped key material. Compromise of Azure Storage or DB snapshots alone does not expose customer-keyed plaintext. |
| **TB-8** | Operator, CI/CD & Supply Chain Plane | Immutable `@sha256` image digests, Trivy vulnerability/secret scans, ACR `AcrPull`-only Managed Identity, Entra PIM + Azure Bastion for private DB maintenance, Key Vault Premium operator escrow. |

---

## 2. STRIDE Threat Register

| ID | Category | Threat Scenario | Boundary | Architectural Mitigation | Residual Risk / Operational Action |
|---|---|---|---|---|---|
| **T-01** | **Spoofing** | Attacker forwards or intercepts a candidate's secure application link (`/r/[token]`) | TB-1 → TB-3 | Single-purpose expiring opaque tokens paired with mandatory email/SMS OTP step-up and isolated `LINK_SESSION_SECRET` cookies. | Enforce SPF/DKIM/DMARC on sending domain; keep link expiry short. |
| **T-02** | **Spoofing** | Unauthorised caller invokes `/api/inngest` or `/api/webhooks/resend` to trigger purges, deliveries, or suppressions | TB-2 → TB-3 | Production enforces `INNGEST_SIGNING_KEY` HMAC verification (unsigned -> `401`) and `RESEND_WEBHOOK_SECRET` Svix signature validation (fail-closed). | Rotate signing keys on suspected exposure; monitor 401 spikes in Log Analytics. |
| **T-03** | **Spoofing** | Unauthorised actor claims `/setup` during initial deployment to hijack the first organisation | TB-1 → TB-3 | `/setup` requires verified email + operator-held 32+ char `BOOTSTRAP_TOKEN`, rate-limited globally and per-IP, audited as `platform.setup_rejected`, and closes permanently once claimed. | Deliver `BOOTSTRAP_TOKEN` out-of-band; remove it from deployment secrets immediately after setup. |
| **T-04** | **Tampering** | Insider or compromised app attempts to alter historical compliance or access audit records | TB-3 → TB-4 | Append-only per-organisation hash-chained audit table (`src/lib/audit.ts`); integrity verified on `/dashboard/audit`; metadata streamed continuously to Log Analytics / Sentinel. | Enable immutable Log Analytics retention (365d+) for government ISM workloads. |
| **T-05** | **Tampering** | Compromised container or supply-chain attack injects malicious image via floating `:latest` tag | TB-8 → TB-3 | `deploy.sh` and `Deploy-RecruvaultAzure.ps1` reject `:latest`; ACR admin user disabled; `acr-pull` MI holds `AcrPull` only; Trivy scans images in CI. | Require signed commits/PR reviews before running `az acr run`. |
| **T-06** | **Repudiation** | Recruiter or reviewer denies viewing/exporting a candidate's clearance details or leaking a JD/NDA PDF | TB-3 | Every document view, download, and CSV/JSON export writes an audited hash-chained record; view-only PDFs burn viewer identity + UTC timestamp watermarks into every page (`src/lib/watermark.ts`). | Watermarks provide forensic traceability (not DRM); educate staff on handling rules. |
| **T-07** | **Information Disclosure** | Storage account exfiltration or leaked Blob URL exposes candidate resumes | TB-5 / TB-7 | `allowBlobPublicAccess: false`, `allowSharedKeyAccess: false`, no SAS URLs ever generated, opaque UUID keys, and per-document AES-256-GCM envelope encryption wrapped by off-server customer keys. | Enable `enableStoragePrivateEndpoint=true` for PROTECTED environments. |
| **T-08** | **Information Disclosure** | Application logs, Sentry events, or Inngest job payloads leak PII, OTPs, passwords, or API keys | TB-3 → TB-6 | Pino redacts sensitive paths (`src/lib/redact.ts`); Inngest payloads carry UUIDs only (`src/inngest/client.ts`); production never logs emails/codes. | Review custom log queries; keep `LOG_LEVEL=info` in production. |
| **T-09** | **Information Disclosure** | Malicious candidate uploads trojanised PDF/DOCX or polyglot file disguised with fake MIME header | TB-1 → TB-6 | Server-side magic-byte content sniffing (`sniffContentType`) + inline plaintext ClamAV `zINSTREAM` scan before encryption and storage; fail-closed if ClamAV is unavailable. | Keep ClamAV container updated and monitor `scanner: "unavailable"` alerts. |
| **T-10** | **Denial of Service** | Credential stuffing, link enumeration, or upload flooding exhausts web replicas or database | TB-1 → TB-2 | Database-backed BetterAuth rate limits across replicas, strict `TRUSTED_PROXY_HOPS` client-IP parsing, Container Apps HTTP concurrency autoscaling (1–5 replicas), Front Door WAF (PROTECTED). | Configure Azure Monitor alerts on HTTP 429/5xx and PostgreSQL CPU/connections. |
| **T-11** | **Elevation of Privilege** | Cross-tenant read or reviewer attempting recruiter write actions via direct API/MCP calls | TB-3 | Tenant + ownership + RBAC role checks enforced in the data layer (`src/lib/rbac.ts`, `src/lib/guards.ts`), never only in UI; API keys enforce granular scopes (`src/lib/api-scopes.ts`). | Review organisation members and active API keys quarterly. |
| **T-12** | **Elevation of Privilege** | Compromised `web` container attempts lateral movement to Azure control plane, PostgreSQL ARM, or other containers | TB-3 → TB-8 | `web` holds zero subscription/RG control-plane roles; Storage MI scoped to single container `recruvault-documents`; ACR MI scoped to `AcrPull`; `clamav` and `inngest` hold `identity: None`. | Enable `useCustomStorageRole=true` for strict zero-management-action Blob RBAC. |

---

## 3. Least-Privilege Azure RBAC Matrix

### Runtime Managed Identities (Created by `deploy/azure/main.bicep`)

| Identity | Attached To | Scope | Role Assigned | Explicitly Denied / Absent |
|---|---|---|---|---|
| `recruvault-<env>-storage-mi` (User-Assigned) | `recruvault-<env>-web` | Single Blob container `recruvault-documents` | `Storage Blob Data Contributor` (or custom data-plane-only role when `useCustomStorageRole=true`) | No Storage Account key access (`allowSharedKeyAccess: false`), no access to other containers, no ARM control-plane write |
| `recruvault-<env>-acr-pull` (User-Assigned) | `recruvault-<env>-web`, `recruvault-<env>-migrate` | Single private ACR (`acrName`) | `AcrPull` (`7f951dda-4ed3-4680-a7ca-43fe172d538d`) | No `AcrPush`, no `AcrDelete`, no ACR admin credentials |
| `recruvault-<env>-web` (System-Assigned) | `recruvault-<env>-web` | Optional ACS resource (operator-assigned) | Optional ACS email send role | Zero PostgreSQL, VNet, Key Vault purge, or Subscription roles |
| *(None)* | `recruvault-<env>-clamav` | N/A | None | Zero Azure RBAC; zero secrets |
| *(None)* | `recruvault-<env>-inngest` | N/A | None | Zero Azure RBAC; isolated to `inngest` DB & Redis |

### Deployment-Time Operator Roles (Never Held at Runtime)

| Persona | Scope | Recommended Entra PIM Role | Notes |
|---|---|---|---|
| **Platform Deployer / CI** | Target Resource Group | `Contributor` + `Role Based Access Control Administrator` (JIT via PIM) | Creates Bicep resources and container-scoped MI assignments |
| **Security / Key Custodian** | Key Vault Premium | `Key Vault Secrets Officer` (JIT via PIM) | Escrows `LOCAL_KEK` and backup keys; separate from backup archive storage admins |
| **Database Operator** | Hub Bastion + Spoke RG | `Reader` + Bastion JIT access | Performs PITR restore drills and PostgreSQL maintenance; cannot read customer-keyed plaintext |

---

## 4. Network Least-Privilege Matrix

| Source | Destination | Port / Protocol | Direction | Enforcement |
|---|---|---|---|---|
| Internet / Hub Front Door Premium | `recruvault-<env>-web` | TCP `443` (HTTPS TLS 1.2+) | Inbound | ACA HTTPS ingress (`allowInsecure: false`) / Front Door Private Link |
| `recruvault-<env>-web` | `recruvault-<env>-inngest` | TCP `8288` (HTTP internal) | East-West | ACA internal mesh (`external: false`) |
| `recruvault-<env>-inngest` | `recruvault-<env>-web` | TCP `443` / `3000` (`/api/inngest`) | East-West | HMAC signed (`INNGEST_SIGNING_KEY`) |
| `recruvault-<env>-web` | `recruvault-<env>-clamav` | TCP `3310` (`zINSTREAM`) | East-West | ACA internal TCP (`external: false`) |
| `apps-subnet` (`10.62.0.0/23`) | `postgres-subnet` (`10.62.2.0/24`) | TCP `5432` (TLS `sslmode=require`) | East-West | `recruvault-<env>-pg-nsg` + `publicNetworkAccess: Disabled` |
| `apps-subnet` (`10.62.0.0/23`) | `private-endpoints-subnet` (`10.62.3.0/24`) | TCP `10000` (Redis TLS 1.2) | East-West | `recruvault-<env>-pe-nsg` + Redis `publicNetworkAccess: Disabled` |
| `apps-subnet` (`10.62.0.0/23`) | `rv<env>st<hash>` (Blob) | TCP `443` (TLS 1.2) | Outbound / Private | Storage firewall (`defaultAction: Deny`) or Blob PE (`pe-nsg`) |
| `recruvault-<env>-web` | ACS / SMTP / Resend | TCP `443` or `587` (TLS) | Outbound | Hub Azure Firewall FQDN allowlist (PROTECTED) |
| `recruvault-<env>-clamav` | ClamAV signature CDN / internal mirror | TCP `443` (HTTPS) | Outbound | Hub Azure Firewall allowlist (or internal private CVD mirror) |

---

## 5. Hardening Checklist for OFFICIAL: Sensitive / PROTECTED / IRAP Assessments

- [ ] Deploy in **`australiaeast`** or **`australiacentral`** with `--protected` (`deploy.sh`) or `-Protected` (`Deploy-RecruvaultAzure.ps1`).
- [ ] Front internal-only Container Apps (`internalIngressOnly=true`, `trustedProxyHops=2`) with **Azure Front Door Premium** (Private Link origin) or **Application Gateway WAF v2** in OWASP DRS 2.1 **Prevention** mode.
- [ ] Enable **`enableStoragePrivateEndpoint=true`** so the Storage Account sets `publicNetworkAccess: Disabled`.
- [ ] Confirm **`storageAuth='ManagedIdentity'`** (`allowSharedKeyAccess: false`) and optionally enable `useCustomStorageRole=true`.
- [ ] Deploy **`deploy/azure/acr.bicep`** with `sku='Premium'` and `publicNetworkAccess='Disabled'` + Private Endpoint.
- [ ] Deploy **`deploy/azure/keyvault.bicep`** with `skuName='premium'`, `publicNetworkAccess='Disabled'`, purge protection enabled, and `AuditEvent` logging.
- [ ] Route spoke egress (`0.0.0.0/0`) through **Hub Azure Firewall Premium** with an explicit FQDN allowlist.
- [ ] Set **`logRetentionInDays=365`** (or `730`) and onboard Log Analytics to **Microsoft Sentinel**.
- [ ] Retire **`BOOTSTRAP_TOKEN`** immediately after first-owner `/setup` completes and keep `allowRecruiterSignup=false`.
- [ ] Align `postgresBackupRetentionDays` and `blobSoftDeleteRetentionDays` with your agency's data erasure policy (`docs/data-map.md`).
- [ ] Confirm quarterly isolated PITR / `.rvbak` restore drills and customer-key rotation dry runs are scheduled and documented.
