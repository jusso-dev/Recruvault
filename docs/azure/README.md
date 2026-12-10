# Recruvault on Microsoft Azure

Complete reference architecture, Bicep Infrastructure as Code, Bash and PowerShell 7 deployment automation, editable official-icon architecture diagrams, STRIDE threat model, and day-2 operations documentation for self-hosting **Recruvault** in a customer-owned Microsoft Azure subscription.

## Documentation Index

| Document | Purpose |
|---|---|
| [Deployment Guide](deployment-guide.md) | End-to-end administrator guide: prerequisites, Azure RBAC roles, ACR BuildKit `linux/amd64` image builds, Bicep deployment, Azure Blob Managed Identity, ACS Email / SMTP / Resend, ClamAV + Defender, first-owner `/setup` bootstrap, 12-point verification, upgrades, parameter reference, and troubleshooting |
| [Reference Architecture](reference-architecture.md) | Logical, network, identity, PROTECTED target-state, build/upgrade pipeline, and document security architectures with official Microsoft Azure icon diagrams, sizing tiers, and indicative AUD cost estimates |
| [Threat Model & Least Privilege](threat-model.md) | STRIDE threat register, trust boundaries (`TB-1`–`TB-8`), threat model diagram, least-privilege Azure RBAC matrix, network matrix, and OFFICIAL: Sensitive / PROTECTED / IRAP hardening checklist |
| [Operations Runbook](operations-runbook.md) | Day-2 operations: health checks, Log Analytics KQL queries, scaling, private PostgreSQL maintenance via Azure Bastion, secret & customer-key rotation, ClamAV & Defender operations, backup/PITR restore drills, upgrades, and teardown |
| [Architecture Diagrams](diagrams/README.md) | Editable multi-page `.drawio` source (`recruvault-azure.drawio`), deterministic Python generator (`build_drawio.py`), and exported SVG / 2x PNG figures styled in the Kelpie palette |

## Infrastructure as Code & Automation

| Path | Purpose |
|---|---|
| `deploy/azure/main.bicep` | **Primary hardened Bicep template:** VNet (`10.62.0.0/16`), Container Apps Workload Profiles (`web`, internal `clamav`, internal self-hosted `inngest`, private VNet `migrate` Job), private PostgreSQL v16 + `pg-nsg`, private Azure Managed Redis (`NoCluster`, `NoEviction`, TLS `10000`) + `pe-nsg`, least-privilege Managed Identity Azure Blob Storage (`allowSharedKeyAccess: false`, container-scoped RBAC, optional Blob Private Endpoint, optional Defender for Storage), Log Analytics + Application Insights + Diagnostic Settings |
| `deploy/azure/acr.bicep` | Companion Bicep module for a private Azure Container Registry (`adminUserEnabled: false` by default) |
| `deploy/azure/acr-build.yaml` | ACR Tasks BuildKit definition for building `linux/amd64` `recruvault` (`runner`) and `recruvault-migrate` (`migrate`) images natively in Azure without local Docker |
| `deploy/azure/keyvault.bicep` | Companion Bicep module for an RBAC, purge-protected Azure Key Vault (Premium HSM recommended) with `AuditEvent` diagnostics for operator key escrow |
| `deploy/azure/main.bicepparam` | Modern Bicep parameter file driven by environment variables |
| `deploy/azure/main.parameters.json` | ARM/Bicep JSON parameter template |
| `deploy/azure/deploy.sh` | Idempotent Bash deployment script (preflight, provider registration, ACR BuildKit build, `chmod 600` secret generation, `--what-if`, `--protected` profile, Bicep deploy, private migrate job execution, 12-point verify) |
| `deploy/azure/verify.sh` | 12-point post-deployment verification script (PostgreSQL isolation, PG/PE NSGs, Blob public/shared-key/ACL posture, HTTPS-only ingress, internal ClamAV/Inngest, live `/api/live`, `/api/health`, HSTS, and unsigned `/api/inngest` `401` check) |
| `deploy/azure/destroy.sh` | Safe resource group teardown script with `--what-if` preview, Key Vault purge-protection warning, and explicit name confirmation |
| `deploy/azure/Deploy-RecruvaultAzure.ps1` | PowerShell 7.3+ equivalent of `deploy.sh` (Windows, macOS, Linux) |
| `deploy/azure/Test-RecruvaultAzure.ps1` | PowerShell 7.3+ equivalent of `verify.sh` |

## Quick Start

```bash
# 1. Sign in to your Azure tenant and select the target subscription
az login --tenant <tenant-guid>
az account set --subscription <subscription-guid>

# 2. Build pinned linux/amd64 images in ACR, deploy the private VNet stack, migrate, and verify
./deploy/azure/deploy.sh \
  --resource-group rg-recruvault-prod \
  --location australiaeast \
  --environment prod \
  --email-provider acs \
  --email-from DoNotReply@recruvault.agency.gov.au \
  --acs-endpoint https://recruvault-prod-acs.australia.communication.azure.com \
  --build-image
```

For Windows PowerShell 7:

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

For a **PROTECTED / high-assurance** deployment (internal-only Container Apps, Blob Private Endpoint, Zone-Redundant PostgreSQL + Geo-Backup, HA Redis, 365-day Log Analytics retention), add `--protected` (Bash) or `-Protected` (PowerShell).
