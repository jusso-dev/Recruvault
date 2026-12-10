# Recruvault on Microsoft Azure — Operations Runbook

Day-2 operational procedures for monitoring, scaling, maintaining, rotating secrets, drilling backups, upgrading, and decommissioning self-hosted **Recruvault** on Microsoft Azure Container Apps.

---

## 1. Quick Health & Status Check

```bash
# macOS / Linux
./deploy/azure/verify.sh -g rg-recruvault-prod -e prod

# Inspect live Container App revisions and replica health
az containerapp revision list -g rg-recruvault-prod -n recruvault-prod-web \
  --query "[].{name:name, active:properties.active, health:properties.healthState, replicas:properties.replicas, image:properties.template.containers[0].image}" -o table

# Check recent migration job executions
az containerapp job execution list -g rg-recruvault-prod -n recruvault-prod-migrate \
  --query "[0:5].{name:name, status:properties.status, start:properties.startTime, end:properties.endTime}" -o table
```

```powershell
# Windows / PowerShell 7
./deploy/azure/Test-RecruvaultAzure.ps1 -ResourceGroupName rg-recruvault-prod -EnvironmentName prod
```

---

## 2. Live Logs & Log Analytics KQL Queries

### Tail live container console logs

```bash
# Web process logs (Next.js, BetterAuth, API v1, Vault audit, Pino JSON)
az containerapp logs show -g rg-recruvault-prod -n recruvault-prod-web --follow

# Self-hosted Inngest logs (outbox publication, cron schedules, retries)
az containerapp logs show -g rg-recruvault-prod -n recruvault-prod-inngest --follow

# ClamAV daemon logs (signature updates, zINSTREAM scan results)
az containerapp logs show -g rg-recruvault-prod -n recruvault-prod-clamav --follow

# Platform system logs (image pulls, probe failures, scaling events)
az containerapp logs show -g rg-recruvault-prod -n recruvault-prod-web --type system --follow
```

### Log Analytics KQL queries

Run these in Azure Portal → Log Analytics Workspace `recruvault-<env>-logs` → **Logs**:

**Application errors and startup validation failures:**
```kusto
ContainerAppConsoleLogs_CL
| where TimeGenerated > ago(24h)
| where ContainerAppName_s startswith "recruvault-"
| where Log_s has_any ("\"level\":50", "\"level\":60", "Invalid environment configuration", "ERROR")
| project TimeGenerated, ContainerAppName_s, RevisionName_s, Log_s
| order by TimeGenerated desc
```

**Outbox backlog, dead-letter, and email delivery failures:**
```kusto
ContainerAppConsoleLogs_CL
| where TimeGenerated > ago(24h)
| where ContainerAppName_s == "recruvault-prod-web"
| where Log_s has_any ("outbox needs attention", "outbox event dead-lettered", "delivery permanently failed", "Email delivery")
| project TimeGenerated, Log_s
| order by TimeGenerated desc
```

**ClamAV malware detections and scanner outages:**
```kusto
ContainerAppConsoleLogs_CL
| where TimeGenerated > ago(7d)
| where ContainerAppName_s in ("recruvault-prod-clamav", "recruvault-prod-web")
| where Log_s has_any ("FOUND", "infected", "scanner", "clamd")
| project TimeGenerated, ContainerAppName_s, Log_s
| order by TimeGenerated desc
```

**Blob Storage data-plane access & deletes (diagnostic logs):**
```kusto
StorageBlobLogs
| where TimeGenerated > ago(24h)
| where OperationName in ("PutBlob", "GetBlob", "DeleteBlob")
| summarize Calls=count(), Failures=countif(StatusCode >= 400) by OperationName, AuthenticationType, bin(TimeGenerated, 1h)
| order by TimeGenerated desc
```

**PostgreSQL authentication failures and slow queries:**
```kusto
AzureDiagnostics
| where ResourceProvider == "MICROSOFT.DBFORPOSTGRESQL"
| where TimeGenerated > ago(24h)
| where Message has_any ("authentication failed", "FATAL", "duration:")
| project TimeGenerated, LogicalServerName_s, Message
| order by TimeGenerated desc
```

---

## 3. Scaling Guidance

| Workload Signal | Component | Action |
|---|---|---|
| HTTP p95 latency > 500 ms or high concurrent uploads | `recruvault-<env>-web` | Raise `webCpu`/`webMemory` (`2.0`/`4Gi`) and `webMinReplicas=2`, `webMaxReplicas=10`. BetterAuth rate limits are DB-backed so horizontal scaling is safe. |
| Concurrent PDF/DOCX uploads stalling on scan | `recruvault-<env>-clamav` | Increase `clamavMemory` to `3Gi` or `4Gi` and set `minReplicas: 2` (ACA internal TCP load-balances across replicas). |
| PostgreSQL CPU > 70% sustained or connection exhaustion | `recruvault-<env>-pg-<hash>` | Upgrade from `Burstable` (`Standard_B2s`) to `GeneralPurpose` (`Standard_D2ds_v4` or `Standard_D4ds_v4`) with `ZoneRedundant` HA. |
| Large Inngest job queue depth during bulk matched-role alerts | `recruvault-<env>-redis-<hash>` | Upgrade Redis from `Balanced_B0` to `Balanced_B1`/`Balanced_B3` with `redisHighAvailability=Enabled`. |

> **Important:** Keep `recruvault-<env>-inngest` at `maxReplicas: 1` unless explicitly clustered behind shared Redis + PostgreSQL with documented Inngest multi-node flags.

---

## 4. Connecting to Private PostgreSQL (`psql` & Maintenance)

PostgreSQL Flexible Server has `publicNetworkAccess: Disabled`. Never enable public access for ad-hoc maintenance.

1. Activate an Entra PIM JIT session and connect via **Azure Bastion** to a management jump host peered with `recruvault-<env>-vnet` (ensure a temporary or dedicated NSG rule allows TCP `5432` from the Bastion/jump subnet if required, or run an ephemeral troubleshooting container inside `apps-subnet`).
2. Connect with mandatory TLS:
   ```bash
   PGSSLMODE=require psql "postgres://recruvaultadmin@recruvault-prod-pg-<hash>.postgres.database.azure.com:5432/recruvault"
   ```
3. Useful read-only operational checks:
   ```sql
   -- Check transactional outbox health
   SELECT state, count(*), min(created_at) AS oldest
   FROM outbox_events GROUP BY state;

   -- Check pending storage deletion queue
   SELECT count(*) AS pending_deletes FROM storage_deletion_tasks WHERE completed_at IS NULL;

   -- Check vault key rotation status (counts and versions only — zero key material)
   SELECT owner_type, from_version, to_version, state, rotated_count, completed_at
   FROM vault_rotations ORDER BY created_at DESC LIMIT 10;
   ```

---

## 5. Secret Rotation & Customer Encryption Key Policy

| Secret / Key | Rotation Cadence | Procedure |
|---|---|---|
| **`BOOTSTRAP_TOKEN`** | Retire immediately after `/setup` | Clear from secret store and re-run Bicep with `bootstrapToken=''`. |
| **`BETTER_AUTH_SECRET`** | Annually or on incident | Generate new `openssl rand -hex 32`, update secret, redeploy. Existing user sessions invalidate cleanly and re-sign in. |
| **`LINK_SESSION_SECRET`** | Annually or on incident | Generate new `openssl rand -hex 32`, update secret, redeploy. Active candidate OTP sessions re-verify on next step. |
| **`INNGEST_EVENT_KEY` / `INNGEST_SIGNING_KEY`** | Annually or on incident | Update both `web` and `inngest` simultaneously via Bicep deployment so signatures stay matched. |
| **PostgreSQL Admin Password** | 90–180 days | Rotate password in Azure PostgreSQL + secret store and redeploy Bicep to update `web`, `migrate`, and `inngest`. |
| **`LOCAL_KEK`** | **DO NOT rotate in place** | `LOCAL_KEK` wraps legacy envelopes and JD/NDA render delegation. Migrate legacy records under customer keys first (see `docs/operations.md#suspected-key-compromise`). |
| **Customer Encryption Keys** | Owner/seeker driven | Performed in-app at `/vault/rotate` after an isolated dry-run restore test (see `docs/operations.md#key-rotation`). |

---

## 6. ClamAV & Microsoft Defender for Storage Malware Operations

- **ClamAV signature freshness:** The pinned `clamav/clamav` container runs `freshclam` automatically when outbound HTTPS to `database.clamav.net` is permitted. In restricted Hub Firewall / air-gapped topologies, point ClamAV at an internal private CVD mirror (see [RHEL Containers Guide](../onprem/rhel-containers.md#7-air-gapped-clamav-signature-mirror)).
- **ClamAV outage response:** If `/api/health` reports `scanner: "unavailable"`, uploads fail closed (existing reads continue normally). Restart the ClamAV revision (`az containerapp revision restart`) and verify memory limits (`>= 2Gi`).
- **Defender for Storage alerts:** Because Recruvault uploads ciphertext blobs to Azure Storage, Microsoft Defender for Storage acts as a platform anomaly & defense-in-depth signal. Investigate any Defender Security Alert in Microsoft Defender for Cloud / Sentinel, correlate the opaque blob UUID against PostgreSQL `documents.storage_key`, and confirm the corresponding ClamAV scan audit record.

---

## 7. Backup & Point-in-Time Restore (PITR) Drill

Practise an isolated restore drill **at least quarterly**:

1. **Azure PostgreSQL PITR restore** into an isolated recovery server (never overwrite production):
   ```bash
   az postgres flexible-server restore \
     --resource-group rg-recruvault-drill \
     --name recruvault-drill-pg \
     --source-server "/subscriptions/<sub>/resourceGroups/rg-recruvault-prod/providers/Microsoft.DBforPostgreSQL/flexibleServers/recruvault-prod-pg-<hash>" \
     --restore-time "$(date -u -v-1H +%Y-%m-%dT%H:%M:%SZ)"
   ```
2. **Recruvault `.rvbak` encrypted archive drill** (when nightly `.rvbak` backups are enabled): follow `docs/operations.md#restore-procedure` using `npm run backup:restore` into an empty isolated database with the escrowed backup key file (`chmod 600`).
3. Verify an isolated `web` instance boots with `/api/health` = `ok`, an owner can unlock with their customer key, and previously crypto-shredded records remain unreadable (null wrapped DEK).
4. Record date, RTO achieved, row/object counts, and pass/fail (zero PII or key material), then destroy `rg-recruvault-drill`.

---

## 8. Upgrading Recruvault Safely

```bash
# 1. Confirm current pinned digests and clean git state
git fetch origin && git checkout v<release>

# 2. Preview Bicep changes before applying
./deploy/azure/deploy.sh \
  -g rg-recruvault-prod -e prod \
  --email-provider acs --email-from DoNotReply@recruvault.agency.gov.au \
  --build-image --what-if

# 3. Apply upgrade, execute private migrate Job, and run 12-point verification
./deploy/azure/deploy.sh \
  -g rg-recruvault-prod -e prod \
  --email-provider acs --email-from DoNotReply@recruvault.agency.gov.au \
  --build-image
```

---

## 9. Clean Teardown

Preview every resource that will be deleted before destroying a non-production or decommissioned environment:

```bash
# Preview only
./deploy/azure/destroy.sh -g rg-recruvault-dev --what-if

# Interactive teardown (requires typing the resource group name)
./deploy/azure/destroy.sh -g rg-recruvault-dev
```

> **Note:** Key Vaults created with `deploy/azure/keyvault.bicep` have purge protection enabled (`enablePurgeProtection: true`). After deleting the resource group, the vault enters soft-delete for 90 days before its name can be reused.
