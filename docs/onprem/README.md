# Recruvault On-Premises Deployment

Complete reference architectures, hardened Red Hat UBI 9 container images, rootless Podman Quadlet systemd units, VMware Tanzu (TKG / vSphere with Tanzu / TAP) and OpenShift Kubernetes manifests, standalone Docker Compose overlays, and day-2 operational guides for hosting **Recruvault** inside customer-owned data centres or air-gapped networks with **zero external SaaS dependencies**.

## Documentation Index

| Document | Platform | Purpose |
|---|---|---|
| [RHEL 9 Containers & OpenShift Guide](rhel-containers.md) | Red Hat Enterprise Linux 9 (Podman Quadlet) & OpenShift 4.x | UBI 9 image builds (`Dockerfile.ubi9`), rootless Podman + systemd Quadlet, SELinux enforcing (`:Z`), enterprise PKI TLS, internal SMTP relay, air-gapped ClamAV CVD mirror, OpenShift `restricted-v2` SCC & Routes |
| [VMware Tanzu Guide](vmware-tanzu.md) | VMware Tanzu Kubernetes Grid (TKG), vSphere with Tanzu & TAP | Harbor digest pinning & `imgpkg` air-gap bundles, PodSecurity `restricted`, Project Contour `HTTPProxy` TLS/HSTS, Tanzu Application Platform `Workload` + `ClassClaim` (VMware SQL), Antrea/NSX NetworkPolicies |
| [Architecture Diagrams](diagrams/README.md) | RHEL 9 & VMware Tanzu | Editable `.drawio` source (`recruvault-onprem.drawio`) and pre-exported SVG / 2x PNG diagrams styled in the Kelpie palette |
| [Master Deployment Guide](../deployment.md) | All platforms | Provider matrix (`STORAGE_PROVIDER`, `EMAIL_PROVIDER`, `DATABASE_SSL_CA_FILE`), health probes, and upgrade/rollback rules |

## Platform Selection Matrix

| Requirement | RHEL 9 Rootless Podman Quadlet | Red Hat OpenShift (OCP 4.x) | VMware Tanzu (TKG / TAP) | Production Docker Compose |
|---|---|---|---|---|
| **Multi-replica HA compute** | Active/standby host pair | Native (`Deployment` + `PDB`) | Native (`Deployment` + `PDB`) | Single host |
| **Base container OS** | Red Hat UBI 9 (`Dockerfile.ubi9`) | Red Hat UBI 9 (`Dockerfile.ubi9`) | Alpine (`Dockerfile`) or UBI 9 | Alpine (`Dockerfile`) or UBI 9 |
| **Ingress / TLS termination** | Caddy / NGINX / HAProxy / F5 | OpenShift `Route` (HAProxy) | Project Contour `HTTPProxy` (Envoy) + NSX ALB | Caddy / NGINX |
| **Object Storage (`STORAGE_PROVIDER=s3`)** | MinIO container or NetApp StorageGRID / Ceph RGW | OpenShift Data Foundation (NooBaa/Ceph RGW) / MinIO | NetApp StorageGRID / Dell ECS / MinIO | Bundled MinIO or external S3 |
| **Database** | Bundled PostgreSQL 17 or Enterprise HA PG | Crunchy Postgres / Enterprise HA PG | VMware SQL with PostgreSQL (`ClassClaim`) or Enterprise HA PG | Bundled PostgreSQL 17 or external PG |
| **Email (`EMAIL_PROVIDER=smtp`)** | Internal SMTP relay (Postfix / Exchange / Proofpoint) | Internal SMTP relay | Internal SMTP relay | Internal SMTP relay |
| **Background Jobs** | Self-hosted `inngest start --no-ui` | Self-hosted `inngest start --no-ui` | Self-hosted `inngest start --no-ui` | Self-hosted `inngest start --no-ui` |
| **Air-gapped capable** | Yes (Quay/Harbor + private CVD mirror) | Yes (Quay + private CVD mirror) | Yes (`imgpkg`/Harbor + private CVD mirror) | Yes |

## Quick Start — Standalone On-Premises Docker Compose (Zero Cloud Services)

For a fast, completely self-contained on-premises deployment using internal SMTP and self-hosted signed Inngest:

```bash
# 1. Create a production .env file outside the repository (chmod 600)
#    Set POSTGRES_*, MINIO_ROOT_*, AWS_ACCESS_KEY_ID/SECRET (app user),
#    BETTER_AUTH_SECRET, LOCAL_KEK, BOOTSTRAP_TOKEN, INNGEST_EVENT_KEY,
#    INNGEST_SIGNING_KEY, EMAIL_PROVIDER=smtp, EMAIL_FROM, SMTP_HOST, APP_URL=https://...

# 2. Validate environment fail-closed before booting
set -a && source /etc/recruvault/recruvault.env && set +a
npm run check:deploy-env

# 3. Start the hardened production stack with self-hosted Inngest (add --profile tls for bundled Caddy)
docker compose \
  -f docker-compose.yml \
  -f docker-compose.prod.yml \
  -f deploy/onprem/compose/docker-compose.onprem.yml \
  --env-file /etc/recruvault/recruvault.env \
  up -d
```

For enterprise Linux hosts with SELinux and systemd, proceed directly to the [RHEL 9 Containers & OpenShift Guide](rhel-containers.md). For VMware vSphere clusters, proceed to the [VMware Tanzu Guide](vmware-tanzu.md).
