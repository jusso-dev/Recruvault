# Recruvault Deployment Guide

Recruvault is designed to run cleanly across **on-premises enterprise platforms** (Red Hat Enterprise Linux 9 containers, Red Hat OpenShift, VMware Tanzu Kubernetes Grid / Application Platform, and standalone Docker Compose) and **Microsoft Azure** (VNet-isolated Azure Container Apps with private PostgreSQL, Azure Managed Redis, and Managed Identity Azure Blob Storage).

Every production deployment shares the same runtime services and security invariants:

- **Recruvault Web (`runner`)**: Next.js 16 standalone server serving the recruiter workspace, job-seeker wallet, secure links (`/r/[token]`), REST API v1 (`/api/v1`), MCP integration endpoints, and signed Inngest webhook handler (`/api/inngest`).
- **Database Migration Job (`migrate`)**: One-shot container that applies Drizzle PostgreSQL migrations and seeds the idempotent AGSVA clearance vocabulary before application instances serve traffic.
- **ClamAV Scanner (`clamd`)**: Internal TCP `3310` (`zINSTREAM`) malware daemon that inspects every uploaded document in plaintext *before* per-document envelope encryption.
- **Background Job Runner (`Inngest`)**: Self-hosted signed `inngest start --no-ui` container (recommended for sovereign Azure and air-gapped on-premises deployments) or Inngest Cloud.
- **PostgreSQL 16+**: Stores encrypted PII fields, wrapped data encryption keys (DEKs), transactional outbox rows, consent ledgers, and tamper-evident hash-chained audit logs.
- **Object Storage**: Stores envelope-encrypted ciphertext blobs under opaque UUID object keys — either **Azure Blob Storage** (`STORAGE_PROVIDER=azure-blob`, Managed Identity) or any **S3-compatible store** (`STORAGE_PROVIDER=s3`: MinIO, NetApp StorageGRID, Ceph RGW, Dell ECS, or AWS S3).
- **Transactional Email**: **Azure Communication Services Email** (`EMAIL_PROVIDER=acs`), **enterprise SMTP relay** (`EMAIL_PROVIDER=smtp`), or **Resend** (`EMAIL_PROVIDER=resend`).

---

## Hosting Target Comparison

| Target Platform | Recommended For | IaC / Manifests | Detailed Guide |
|---|---|---|---|
| **Microsoft Azure Container Apps** | Australian Government & enterprise cloud subscriptions (`australiaeast` / `australiacentral`), zero-VM management, Managed Identity Blob Storage, Private Link | `deploy/azure/main.bicep`, `deploy.sh`, `Deploy-RecruvaultAzure.ps1` | [docs/azure/README.md](azure/README.md) · [Azure Deployment Guide](azure/deployment-guide.md) |
| **RHEL 9 Rootless Podman Quadlet** | Single-host or paired-host on-premises Linux deployments, SELinux enforcing, UBI 9 base images, air-gapped / sovereign networks | `deploy/onprem/rhel/Dockerfile.ubi9`, `quadlet/*.container`, `deploy-rhel.sh` | [docs/onprem/rhel-containers.md](onprem/rhel-containers.md) |
| **Red Hat OpenShift (OCP 4.x)** | Regulated enterprise Kubernetes on RHEL with `restricted-v2` SCC arbitrary UIDs and OpenShift Routes | `deploy/onprem/rhel/Dockerfile.ubi9`, `deploy/onprem/tanzu/openshift/` | [docs/onprem/rhel-containers.md](onprem/rhel-containers.md#9-red-hat-openshift-ocp-4x-deployment) |
| **VMware Tanzu (TKG / vSphere with Tanzu / TAP)** | Enterprise vSphere data centres, Project Contour Envoy ingress, Harbor registry, VMware SQL with PostgreSQL, Antrea/NSX NetworkPolicies | `deploy/onprem/tanzu/base/`, `deploy/onprem/tanzu/tanzu-tap/` | [docs/onprem/vmware-tanzu.md](onprem/vmware-tanzu.md) |
| **Standalone Production Docker Compose** | Small self-hosted teams or staging enclaves requiring zero external cloud services | `docker-compose.yml`, `docker-compose.prod.yml`, `deploy/onprem/compose/docker-compose.onprem.yml` | [docs/onprem/README.md](onprem/README.md) · [docs/operations.md](operations.md) |

---

## Branded Documentation Pack (PDF & Editable Word)

Print-ready PDF and editable Microsoft Word (`.docx`) editions — styled in the Kelpie documentation brand palette with embedded official Microsoft Azure and on-premises architecture diagrams — are built into `docs/published/`:

| Document | PDF | Editable DOCX |
|---|---|---|
| Recruvault Azure Deployment & Reference Architecture Guide | `docs/published/Recruvault-Azure-Deployment-and-Architecture-Guide.pdf` | `docs/published/Recruvault-Azure-Deployment-and-Architecture-Guide.docx` |
| Recruvault Azure Threat Model & Operations Runbook | `docs/published/Recruvault-Azure-Threat-Model-and-Operations-Runbook.pdf` | `docs/published/Recruvault-Azure-Threat-Model-and-Operations-Runbook.docx` |
| Recruvault On-Premises Deployment Guide (RHEL & VMware Tanzu) | `docs/published/Recruvault-OnPrem-Deployment-Guide.pdf` | `docs/published/Recruvault-OnPrem-Deployment-Guide.docx` |

Rebuild all published documents from Markdown sources at any time:

```bash
python3 tools/docs/build-deployment-docs.py
```

---

## Runtime Provider Matrix

Recruvault automatically selects storage and email backends from environment variables and validates every required setting fail-closed at startup (`src/lib/env.ts` and `npm run check:deploy-env`).

### Object Storage (`STORAGE_PROVIDER`)

| Provider | Environment Variables | Notes |
|---|---|---|
| **Azure Blob Storage (Managed Identity)** | `STORAGE_PROVIDER=azure-blob`, `AZURE_STORAGE_ACCOUNT_URL`, `AZURE_STORAGE_CONTAINER_NAME`, optional `AZURE_CLIENT_ID`, `AZURE_STORAGE_DELETE_ALL_VERSIONS=true` | **Recommended on Azure.** Works with `allowSharedKeyAccess: false` and container-scoped `Storage Blob Data Contributor` RBAC. |
| **Azure Blob Storage (Connection String)** | `STORAGE_PROVIDER=azure-blob`, `AZURE_STORAGE_CONNECTION_STRING`, `AZURE_STORAGE_CONTAINER_NAME` | Fallback when Managed Identity is unavailable (not recommended for production). |
| **S3-Compatible On-Premises** | `STORAGE_PROVIDER=s3`, `S3_BUCKET`, `S3_ENDPOINT`, `S3_FORCE_PATH_STYLE=true`, `AWS_ACCESS_KEY_ID`, `AWS_SECRET_ACCESS_KEY` | Works with MinIO, NetApp StorageGRID, Ceph RGW, Dell ECS, and Nutanix Objects. |
| **AWS S3 (`ap-southeast-2`)** | `STORAGE_PROVIDER=s3`, `S3_BUCKET`, `AWS_REGION=ap-southeast-2`, `S3_SERVER_SIDE_ENCRYPTION=true`, `S3_DELETE_ALL_VERSIONS=true` | Leave `S3_ENDPOINT` unset for native AWS S3. |

### Transactional Email (`EMAIL_PROVIDER`)

| Provider | Environment Variables | Notes |
|---|---|---|
| **Azure Communication Services** | `EMAIL_PROVIDER=acs`, `ACS_SENDER_ADDRESS` (or `EMAIL_FROM`), `AZURE_COMMUNICATION_ENDPOINT` (Managed Identity) or `AZURE_COMMUNICATION_CONNECTION_STRING` | **Recommended on Azure** for Australian sovereign data residency without third-party US email SaaS. |
| **Enterprise SMTP Relay** | `EMAIL_PROVIDER=smtp`, `SMTP_HOST`, `SMTP_PORT` (`587` STARTTLS / `465` TLS), `EMAIL_FROM`, optional `SMTP_USER` / `SMTP_PASS` | **Recommended on-premises** (Postfix, Exchange, Proofpoint, Mimecast). Production rejects `SMTP_TLS_REJECT_UNAUTHORIZED=false`. |
| **Resend** | `EMAIL_PROVIDER=resend`, `RESEND_API_KEY`, `RESEND_FROM_EMAIL`, `RESEND_WEBHOOK_SECRET` | Supports Svix-verified bounce/complaint webhooks at `/api/webhooks/resend`. |

### PostgreSQL TLS (`DATABASE_URL` & `DATABASE_SSL_CA_FILE`)

- **Azure Database for PostgreSQL Flexible Server**: Append `?sslmode=require` to `DATABASE_URL`. Both the Alpine and UBI 9 container images trust Azure's DigiCert / Microsoft root CAs.
- **On-Premises PostgreSQL with Enterprise PKI**: Mount your internal Root CA bundle read-only (for example `/etc/ssl/certs/enterprise-ca.pem`) and set `DATABASE_SSL_CA_FILE=/etc/ssl/certs/enterprise-ca.pem`. Recruvault enforces `rejectUnauthorized: true`.

---

## Container Hardening & Read-Only Root Filesystem

Both `Dockerfile` (Alpine) and `deploy/onprem/rhel/Dockerfile.ubi9` (Red Hat UBI 9) run as an unprivileged non-root user with zero package managers (`npm`, `yarn`, `corepack`) in the runtime stage, all Linux capabilities dropped, `no-new-privileges`, and a **read-only root filesystem**.

Only two ephemeral paths require write access at runtime:

| Path | Container | Purpose |
|---|---|---|
| `/tmp` | `web`, `migrate`, `inngest` | Runtime scratch space (`tmpfs` / `emptyDir`, `noexec,nosuid`) |
| `/app/.next/cache` | `web` | Next.js ISR and runtime cache (`tmpfs` / `emptyDir`) |

---

## Health Checks & Probe Behaviour

| Endpoint | Probe Type | HTTP Status | Meaning |
|---|---|---|---|
| `GET /api/live` | Startup / Liveness | `200 OK` | Node.js process is alive and accepting HTTP requests. Checks no downstream dependencies so a temporary database or storage blip never causes a crash-restart loop. |
| `GET /api/health` | Readiness | `200 OK` (`status: "ok"`) | PostgreSQL, Object Storage (Blob MI or S3), ClamAV (`zPING`), and the transactional outbox are all healthy. |
| `GET /api/health` | Readiness | `200 OK` (`status: "degraded"`) | PostgreSQL and Object Storage are reachable, but ClamAV is offline (`scanner: "unavailable"`; uploads fail closed) or outbox events are aged/dead (`jobs: "backlog"`). Alert on `degraded`. |
| `GET /api/health` | Readiness | `503 Service Unavailable` | PostgreSQL or Object Storage is unreachable (`status: "unavailable"`). Load balancers and orchestrators remove the replica from rotation. |

---

## Upgrades, Migrations & Rollback Rules

1. **Always pin immutable `@sha256` image digests** for both `recruvault` (`runner`) and `recruvault-migrate` (`migrate`). Every provided deployment script rejects `:latest`.
2. **Back up before upgrading**: Confirm PostgreSQL PITR / snapshot freshness before applying any release with new files in `drizzle/`.
3. **Run `migrate` before traffic cutover**: Migrations are forward-only (`drizzle/` has no down migrations). If `migrate` fails, pending SQL rolls back inside its transaction and the existing application replicas remain untouched.
4. **Never rotate `LOCAL_KEK` in place**: Keep `LOCAL_KEK`, `BETTER_AUTH_SECRET`, and `LINK_SESSION_SECRET` unchanged across upgrades. See [docs/operations.md](operations.md) and [docs/encryption.md](encryption.md) for customer-key rotation and recovery procedures.
