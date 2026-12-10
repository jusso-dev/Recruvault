# Recruvault on VMware Tanzu (TKG, vSphere with Tanzu & TAP)

This guide walks platform engineers through deploying, securing, and operating **Recruvault** on **VMware Tanzu Kubernetes Grid (TKG)**, **vSphere with Tanzu**, and **VMware Tanzu Application Platform (TAP)** using the production Kustomize manifests and TAP CRDs in `deploy/onprem/tanzu/`.

## Contents

1. [Architecture overview](#1-architecture-overview)
2. [Prerequisites & Tanzu platform services](#2-prerequisites--tanzu-platform-services)
3. [Building, scanning & pinning images in VMware Harbor](#3-building-scanning--pinning-images-in-vmware-harbor)
4. [Air-gapped registry bundling with Carvel `imgpkg`](#4-air-gapped-registry-bundling-with-carvel-imgpkg)
5. [Secrets management & VMware SQL with PostgreSQL](#5-secrets-management--vmware-sql-with-postgresql)
6. [Deploying to TKG / vSphere with Tanzu (Kustomize)](#6-deploying-to-tkg--vsphere-with-tanzu-kustomize)
7. [Deploying with Tanzu Application Platform (TAP)](#7-deploying-with-tanzu-application-platform-tap)
8. [Project Contour `HTTPProxy` TLS & Antrea/NSX NetworkPolicies](#8-project-contour-httpproxy-tls--antreansx-networkpolicies)
9. [Day-2 operations, scaling & zero-downtime upgrades](#9-day-2-operations-scaling--zero-downtime-upgrades)
10. [Troubleshooting](#10-troubleshooting)

---

## 1. Architecture overview

![Recruvault on VMware Tanzu TKG and TAP architecture](diagrams/export/02-vmware-tanzu-topology.png)

All manifests in `deploy/onprem/tanzu/base/` enforce **Kubernetes Pod Security Admission (`restricted`)**, `readOnlyRootFilesystem: true`, `runAsNonRoot: true`, `capabilities.drop: ["ALL"]`, `seccompProfile: RuntimeDefault`, `automountServiceAccountToken: false`, topology spread constraints across ESXi hosts, a `PodDisruptionBudget` (`minAvailable: 1`), and default-deny Antrea/NSX `NetworkPolicy` isolation.

| Manifest | Purpose | Sizing Defaults |
|---|---|---|
| `base/namespace.yaml` | Creates `recruvault` namespace with `pod-security.kubernetes.io/enforce: restricted` | — |
| `base/deployment-app.yaml` | Multi-replica Recruvault Next.js 16 web + API v1 + MCP + `/api/inngest` | `2` replicas, `250m–1000m` CPU, `512Mi–2Gi` RAM |
| `base/deployment-clamav.yaml` | Internal ClamAV `clamd` TCP `3310` scanner (`zINSTREAM`) | `1` replica, `500m–1000m` CPU, `1.5Gi–2.5Gi` RAM |
| `base/deployment-inngest.yaml` | Internal self-hosted signed Inngest (`--no-ui`) backed by PostgreSQL + Redis | `1` replica, `100m–500m` CPU, `256Mi–1Gi` RAM |
| `base/job-migrate.yaml` | Pre-rollout Drizzle migration + AGSVA reference vocabulary seed Job | `100m–500m` CPU, `256Mi–512Mi` RAM |
| `base/pdb.yaml` | Prevents voluntary node-drain outages during vSphere/TKG upgrades | `minAvailable: 1` |
| `base/networkpolicy.yaml` | Default-deny ingress; allows only `tanzu-system-ingress` → `app:3000`, `app` ↔ `inngest:8288`, `app` → `clamav:3310` | Antrea / NSX-T CNI |
| `tanzu-tap/httpproxy.yaml` | Project Contour `HTTPProxy` with TLS 1.2+, HSTS, and `/api/live` active health checks | `tanzu-system-ingress` |
| `tanzu-tap/classclaim-postgres.yaml` | Tanzu Services Toolkit `ClassClaim` requesting HA VMware SQL with PostgreSQL | `64 GiB`, `highAvailability: true` |
| `tanzu-tap/workload.yaml` | Optional TAP Cartographer `Workload` CR for Supply Chain governance | `apps.tanzu.vmware.com/workload-type: web` |

---

## 2. Prerequisites & Tanzu platform services

- **Cluster:** VMware Tanzu Kubernetes Grid (TKG 2.x) or vSphere with Tanzu Workload Cluster running Kubernetes 1.28+.
- **Ingress:** Project Contour (`tanzu-system-ingress` namespace) fronted by VMware NSX Advanced Load Balancer (Avi) + `cert-manager` (or enterprise PKI TLS secret `recruvault-tls`).
- **Registry:** VMware Harbor with Trivy vulnerability scanning enabled (and optional Cosign/Notary image signing).
- **Database:** **VMware SQL with PostgreSQL** (via Tanzu Services Toolkit `ClassClaim` or standalone operator) OR an external enterprise HA PostgreSQL 16/17 cluster (two databases: `recruvault` and `inngest`).
- **Redis / Valkey:** Enterprise Redis/Valkey (`NoEviction`, TLS `6379`) for durable self-hosted Inngest job state.
- **Object Storage (`STORAGE_PROVIDER=s3`):** On-premises S3-compatible appliance (NetApp StorageGRID, Dell ECS, Ceph RGW, or MinIO) with a private bucket (`recruvault-documents`) and a bucket-scoped access key.
- **Email (`EMAIL_PROVIDER=smtp`):** Internal enterprise SMTP relay (TLS port `587` or `465`).

---

## 3. Building, scanning & pinning images in VMware Harbor

You can build either the Alpine image (`Dockerfile`) or the Red Hat UBI 9 image (`deploy/onprem/rhel/Dockerfile.ubi9`) and push both `app` and `migrate` targets to Harbor:

```bash
HARBOR="harbor.corp.internal/recruvault"
TAG="$(node -p "require('./package.json').version")-$(git rev-parse --short=7 HEAD)"

# Build web runner and migrate images for linux/amd64
docker buildx build --platform linux/amd64 --target runner \
  --build-arg TRUSTED_DOMAINS=recruvault.corp.internal \
  -t "${HARBOR}/app:${TAG}" --push .

docker buildx build --platform linux/amd64 --target migrate \
  -t "${HARBOR}/migrate:${TAG}" --push .

# Wait for Harbor Trivy scan to pass, then pin immutable @sha256 digests
APP_DIGEST=$(crane digest "${HARBOR}/app:${TAG}")
MIG_DIGEST=$(crane digest "${HARBOR}/migrate:${TAG}")

cd deploy/onprem/tanzu/base
kustomize edit set image \
  "recruvault-app=${HARBOR}/app@${APP_DIGEST}" \
  "recruvault-migrate=${HARBOR}/migrate@${MIG_DIGEST}"
```

> **Never deploy `:latest`:** Configure a Harbor immutability rule on `recruvault/*` tags and enforce digest pinning via Tanzu Mission Control / Kyverno / OPA Gatekeeper policies.

---

## 4. Air-gapped registry bundling with Carvel `imgpkg`

For air-gapped vSphere/Tanzu enclaves, mirror all four pinned container images (web, migrate, ClamAV, Inngest) cleanly using VMware's Carvel `imgpkg`:

```bash
# On connected jump host: bundle pinned digests into a relocatable tar archive
imgpkg copy \
  -i "${HARBOR}/app@${APP_DIGEST}" \
  -i "${HARBOR}/migrate@${MIG_DIGEST}" \
  -i "clamav/clamav:1.5.4@sha256:638d90201ee7ee6a82d249a2fc23b132e578673b5f1f2766852b127676ca1ef6" \
  -i "inngest/inngest:v1.46.0@sha256:9c4a2413bdbfa31a94ff54c32ae2dcc6613dbee84bc76db6cf6644d19e357e3e" \
  --to-tar recruvault-tanzu-bundle.tar

# Inside air-gapped enclave: relocate into internal Harbor
imgpkg copy --tar recruvault-tanzu-bundle.tar --to-repo harbor-airgap.internal/recruvault
```

---

## 5. Secrets management & VMware SQL with PostgreSQL

Never commit `deploy/onprem/tanzu/base/secret.example.yaml` with real values. Provision `recruvault-secrets` using **External Secrets Operator (ESO)** backed by HashiCorp Vault / CyberArk, **Bitnami Sealed Secrets**, or direct `kubectl create secret`:

```bash
kubectl apply -f deploy/onprem/tanzu/base/namespace.yaml

kubectl create secret generic recruvault-secrets \
  --namespace recruvault \
  --from-literal=DATABASE_URL="postgres://recruvault:<STRONG_PASS>@postgres.corp.internal:5432/recruvault?sslmode=require" \
  --from-literal=INNGEST_POSTGRES_URI="postgres://recruvault:<STRONG_PASS>@postgres.corp.internal:5432/inngest?sslmode=require" \
  --from-literal=INNGEST_REDIS_URI="rediss://:<REDIS_PASS>@redis.corp.internal:6379" \
  --from-literal=BETTER_AUTH_SECRET="$(openssl rand -hex 32)" \
  --from-literal=LINK_SESSION_SECRET="$(openssl rand -hex 32)" \
  --from-literal=LOCAL_KEK="$(openssl rand -hex 32)" \
  --from-literal=BOOTSTRAP_TOKEN="$(openssl rand -hex 32)" \
  --from-literal=AWS_ACCESS_KEY_ID="<BUCKET_SCOPED_KEY>" \
  --from-literal=AWS_SECRET_ACCESS_KEY="<BUCKET_SCOPED_SECRET>" \
  --from-literal=INNGEST_EVENT_KEY="$(openssl rand -hex 32)" \
  --from-literal=INNGEST_SIGNING_KEY="$(openssl rand -hex 32)" \
  --from-literal=SMTP_USER="" \
  --from-literal=SMTP_PASS=""
```

If using an internal Enterprise Root CA for PostgreSQL TLS, mount it as a `ConfigMap` (`enterprise-ca`) at `/etc/ssl/certs/enterprise-ca.pem` and add `DATABASE_SSL_CA_FILE: /etc/ssl/certs/enterprise-ca.pem` to `recruvault-config`.

---

## 6. Deploying to TKG / vSphere with Tanzu (Kustomize)

1. Update `deploy/onprem/tanzu/base/configmap.yaml` with your `APP_URL`, `TRUSTED_DOMAINS`, `S3_ENDPOINT`, `S3_BUCKET`, `SMTP_HOST`, and `EMAIL_FROM`.
2. Update `virtualhost.fqdn` in `deploy/onprem/tanzu/tanzu-tap/httpproxy.yaml` and create the `recruvault-tls` TLS secret (via `cert-manager` or `kubectl create secret tls recruvault-tls -n recruvault --cert=... --key=...`).
3. Apply the Kustomize overlay:
   ```bash
   # Preview rendered manifests
   kubectl kustomize deploy/onprem/tanzu/tanzu-tap

   # Apply namespace, ConfigMap, NetworkPolicies, ClamAV, Inngest, Migrate Job, App, PDB, HTTPProxy
   kubectl apply -k deploy/onprem/tanzu/tanzu-tap

   # Wait for database migration + AGSVA vocabulary seed to succeed
   kubectl wait --for=condition=complete job/recruvault-migrate -n recruvault --timeout=300s

   # Confirm multi-replica web rollout
   kubectl rollout status deployment/recruvault-app -n recruvault
   ```
4. Complete first-owner `/setup` using `BOOTSTRAP_TOKEN`, then remove `BOOTSTRAP_TOKEN` from `recruvault-secrets` and roll `deployment/recruvault-app`.

---

## 7. Deploying with Tanzu Application Platform (TAP)

For organisations standardising on **TAP Cartographer Supply Chains** and **Tanzu Services Toolkit**:

```bash
# 1. Provision PostgreSQL via Tanzu Services Toolkit ClassClaim
kubectl apply -f deploy/onprem/tanzu/tanzu-tap/classclaim-postgres.yaml
kubectl wait --for=condition=Ready classclaim/recruvault-postgres -n recruvault --timeout=300s

# 2. Deploy supporting internal services (ClamAV, Inngest, NetworkPolicies)
kubectl apply -f deploy/onprem/tanzu/base/deployment-clamav.yaml
kubectl apply -f deploy/onprem/tanzu/base/deployment-inngest.yaml
kubectl apply -f deploy/onprem/tanzu/base/networkpolicy.yaml

# 3. Apply the TAP Workload CR (triggers Supply Chain scan, signing & Knative/Contour delivery)
tanzu apps workload apply -f deploy/onprem/tanzu/tanzu-tap/workload.yaml -n recruvault
tanzu apps workload get recruvault-app -n recruvault
```

---

## 8. Project Contour `HTTPProxy` TLS & Antrea/NSX NetworkPolicies

- **`HTTPProxy` (`tanzu-tap/httpproxy.yaml`):** Enforces TLS 1.2+, sets `Strict-Transport-Security` and `X-Content-Type-Options: nosniff`, and runs active health checks against `/api/live`. Because Contour Envoy appends a single hop to `X-Forwarded-For`, set `TRUSTED_PROXY_HOPS="1"` (or `"2"` if NSX ALB / Avi operates in L7 HTTP proxy mode in front of Contour).
- **Antrea / NSX-T NetworkPolicies (`base/networkpolicy.yaml`):** Enforces `default-deny-ingress` across the entire `recruvault` namespace, allowing only:
  - `tanzu-system-ingress` pods → `recruvault-app:3000`
  - `recruvault-inngest` → `recruvault-app:3000` (signed `/api/inngest`)
  - `recruvault-app` → `recruvault-clamav:3310`
  - `recruvault-app` → `recruvault-inngest:8288`
  Verify your Contour namespace name (`kubectl get ns | grep contour\|ingress`) and adjust `kubernetes.io/metadata.name` if customised.

---

## 9. Day-2 operations, scaling & zero-downtime upgrades

```bash
# Check pod health, PDB, and Contour HTTPProxy status
kubectl get pods,pdb,httpproxy -n recruvault

# Verify live readiness from inside cluster (or over corporate HTTPS)
curl -fsS https://recruvault.corp.internal/api/health | jq .

# Scale web horizontally (BetterAuth rate limits are PostgreSQL-backed)
kubectl scale deployment/recruvault-app -n recruvault --replicas=3

# Zero-downtime release upgrade
# 1. Back up VMware SQL / PostgreSQL
# 2. Pin new @sha256 digests in base/kustomization.yaml
# 3. Delete previous completed migrate Job so the new digest runs cleanly
kubectl delete job recruvault-migrate -n recruvault --ignore-not-found
kubectl apply -k deploy/onprem/tanzu/tanzu-tap
kubectl wait --for=condition=complete job/recruvault-migrate -n recruvault --timeout=300s
kubectl rollout status deployment/recruvault-app -n recruvault
```

---

## 10. Troubleshooting

| Symptom | Cause | Resolution |
|---|---|---|
| Pods rejected by API server with `violates PodSecurity "restricted:latest"` | Custom patch omitted `runAsNonRoot` or `drop: [ALL]` | Keep `securityContext` from `base/deployment-app.yaml`; verify `kubectl describe rs -n recruvault`. |
| Contour `HTTPProxy` returns `503 Service Unavailable` | `NetworkPolicy` namespace label doesn't match Contour's namespace | Check `kubectl get ns --show-labels` and match `tanzu-system-ingress` in `base/networkpolicy.yaml`. |
| `recruvault-clamav` CrashLoopBackOff (OOMKilled) | Memory limit too small for ClamAV signature DB | Keep `limits.memory` at `2560Mi` (or `3Gi` under high load). |
| `/api/health` shows `jobs: "backlog"` | `recruvault-inngest` cannot connect to `INNGEST_REDIS_URI` or `recruvault-app:3000` | Check `kubectl logs deployment/recruvault-inngest -n recruvault` and verify `allow-ingress-to-app` NetworkPolicy. |
