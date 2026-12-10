# Recruvault on Red Hat Enterprise Linux 9 Containers & OpenShift

This guide covers building, hardening, deploying, and operating **Recruvault** on **Red Hat Enterprise Linux 9** using **Red Hat Universal Base Image (UBI 9)** containers and **rootless Podman Quadlet (`systemd`)**, plus deploying the same UBI 9 image on **Red Hat OpenShift Container Platform (OCP 4.x)**.

## Contents

1. [Architecture overview](#1-architecture-overview)
2. [RHEL 9 host prerequisites & hardening](#2-rhel-9-host-prerequisites--hardening)
3. [Building & pinning Red Hat UBI 9 images](#3-building--pinning-red-hat-ubi-9-images)
4. [Environment configuration & enterprise PKI trust](#4-environment-configuration--enterprise-pki-trust)
5. [Deploying with rootless Podman Quadlet](#5-deploying-with-rootless-podman-quadlet)
6. [TLS reverse proxy (Caddy / NGINX / HAProxy)](#6-tls-reverse-proxy-caddy--nginx--haproxy)
7. [Air-gapped ClamAV signature mirror](#7-air-gapped-clamav-signature-mirror)
8. [Verification, upgrades & backup drills](#8-verification-upgrades--backup-drills)
9. [Red Hat OpenShift (OCP 4.x) deployment](#9-red-hat-openshift-ocp-4x-deployment)
10. [Troubleshooting](#10-troubleshooting)

---

## 1. Architecture overview

![Recruvault on Red Hat Enterprise Linux 9 with rootless Podman Quadlet and UBI 9](diagrams/export/01-rhel-podman-quadlet.png)

All workload containers run under a dedicated unprivileged Linux service account (`recruvault`) managed natively by `systemd --user` via Podman Quadlet units in `deploy/onprem/rhel/quadlet/`.

| Unit | Image | Security Posture | Network Exposure |
|---|---|---|---|
| `recruvault-app.service` | `Dockerfile.ubi9` (`runner`) | Non-root UID `1001`, `ReadOnly=true`, `DropCapability=ALL`, `NoNewPrivileges=true`, `tmpfs` `/tmp` + `/app/.next/cache` | Published ONLY on `127.0.0.1:3000` for host reverse proxy |
| `recruvault-migrate.service` | `Dockerfile.ubi9` (`migrate`) | `Type=oneshot`, `ReadOnly=true`, `DropCapability=ALL`, runs before `app` | Internal `recruvault-net` only |
| `recruvault-inngest.service` | `inngest/inngest:v1.46.0@sha256:...` | Signed `inngest start --no-ui`, `DropCapability=ALL`, persistent SQLite volume `:Z` | Internal `recruvault-net` (`8288`) only |
| `recruvault-clamav.service` | `clamav/clamav:1.5.4@sha256:...` | `clamd` `zINSTREAM` scanner, persistent signature volume `:Z` | Internal `recruvault-net` (`3310`) only |
| `recruvault-db.service` | `postgres:17.12-alpine@sha256:...` *(or external enterprise PG)* | Persistent volume `:Z`, zero host port published | Internal `recruvault-net` (`5432`) only |
| `recruvault-minio.service` | `pgsty/minio@sha256:...` *(or NetApp StorageGRID / Ceph RGW)* | Private bucket, bucket-scoped app IAM user, zero host port published | Internal `recruvault-net` (`9000`) only |

---

## 2. RHEL 9 host prerequisites & hardening

### Sizing minimums

| Profile | vCPU | RAM | Storage (`/var/lib/recruvault`) |
|---|---|---|---|
| **Evaluation / Small Team** | 4 vCPU | 8 GiB RAM (ClamAV requires ~1.5–2 GiB) | 100 GiB XFS/ext4 (SELinux enabled) |
| **Production** | 8 vCPU | 16 GiB RAM | 250+ GiB encrypted LUKS/SAN volume + external backups |

### Host preparation (run as `root` / `sudo`)

```bash
# 1. Install Podman 4.6+ (Quadlet support), Skopeo, OpenSSL, and jq
dnf update -y
dnf install -y podman skopeo jq openssl firewalld

# 2. Confirm SELinux is Enforcing (never disable SELinux)
getenforce   # must return Enforcing

# 3. Create dedicated unprivileged service account with user-systemd lingering
useradd -m -s /bin/bash recruvault
loginctl enable-linger recruvault

# 4. Prepare secret config directory and persistent storage root
install -d -m 0750 -o recruvault -g recruvault /etc/recruvault
install -d -m 0750 -o recruvault -g recruvault /var/lib/recruvault/{postgres,clamav,minio,inngest}

# 5. Lock host firewall to HTTPS (443) and management SSH only
firewall-cmd --permanent --add-service=https
firewall-cmd --permanent --add-service=http   # optional redirect-only to HTTPS
firewall-cmd --reload

# 6. Install enterprise Root CA into RHEL system trust store (if using internal PKI)
cp enterprise-root-ca.crt /etc/pki/ca-trust/source/anchors/
update-ca-trust extract
```

> **RHEL FIPS 140-3 note:** Recruvault uses standard Node.js `crypto` primitives (`AES-256-GCM`, `SHA-256`, `HKDF`, `PBKDF2`/`scrypt`) exposed through OpenSSL 3 on RHEL 9. Verify FIPS provider compatibility in staging before enabling kernel `fips=1` if your agency mandates FIPS mode.

---

## 3. Building & pinning Red Hat UBI 9 images

`deploy/onprem/rhel/Dockerfile.ubi9` builds from `registry.access.redhat.com/ubi9/nodejs-22` and produces minimal `ubi9/nodejs-22-minimal` runtime images for both `runner` and `migrate`:

```bash
REGISTRY="quay.corp.internal/recruvault"
TAG="$(node -p "require('./package.json').version")-$(git rev-parse --short=7 HEAD)"

# Build web runner image
podman build --platform linux/amd64 \
  -f deploy/onprem/rhel/Dockerfile.ubi9 \
  --target runner \
  --build-arg TRUSTED_DOMAINS=recruvault.corp.internal \
  -t "${REGISTRY}/app:${TAG}" .

# Build database migration + AGSVA seed image
podman build --platform linux/amd64 \
  -f deploy/onprem/rhel/Dockerfile.ubi9 \
  --target migrate \
  -t "${REGISTRY}/migrate:${TAG}" .

# Push to Red Hat Quay / Harbor / Satellite and capture immutable @sha256 digests
podman push "${REGISTRY}/app:${TAG}"
podman push "${REGISTRY}/migrate:${TAG}"

APP_DIGEST=$(skopeo inspect "docker://${REGISTRY}/app:${TAG}" | jq -r '.Digest')
MIG_DIGEST=$(skopeo inspect "docker://${REGISTRY}/migrate:${TAG}" | jq -r '.Digest')

echo "APP_IMAGE=${REGISTRY}/app@${APP_DIGEST}"
echo "MIGRATE_IMAGE=${REGISTRY}/migrate@${MIG_DIGEST}"
```

### Air-gapped image transfer (`skopeo` / OCI archive)

For disconnected networks without internet access, export the pinned Recruvault, PostgreSQL, ClamAV, MinIO, and Inngest images into an OCI archive on a staging host, transfer via approved media diode, and import into your internal Red Hat Quay or Harbor registry:

```bash
skopeo copy "docker://${REGISTRY}/app@${APP_DIGEST}" "oci-archive:recruvault-app-${TAG}.tar"
skopeo copy "docker://${REGISTRY}/migrate@${MIG_DIGEST}" "oci-archive:recruvault-migrate-${TAG}.tar"
# Inside air-gapped enclave:
skopeo copy "oci-archive:recruvault-app-${TAG}.tar" "docker://airgap-quay.internal/recruvault/app:${TAG}"
```

---

## 4. Environment configuration & enterprise PKI trust

Copy `deploy/onprem/rhel/env.rhel.example` to `/etc/recruvault/recruvault.env` with strict `0600` permissions:

```bash
install -m 0600 -o recruvault -g recruvault deploy/onprem/rhel/env.rhel.example /etc/recruvault/recruvault.env
```

Generate unique 32-byte hex values for every cryptographic secret (never reuse values across secrets):

```bash
for key in BETTER_AUTH_SECRET LINK_SESSION_SECRET LOCAL_KEK BOOTSTRAP_TOKEN INNGEST_EVENT_KEY INNGEST_SIGNING_KEY; do
  echo "${key}=$(openssl rand -hex 32)"
done
```

Key on-premises settings in `/etc/recruvault/recruvault.env`:

- **Email (`EMAIL_PROVIDER=smtp`):** Set `SMTP_HOST`, `SMTP_PORT=587` (STARTTLS) or `465` (`SMTP_SECURE=true`), `EMAIL_FROM`, and optional `SMTP_USER`/`SMTP_PASS`. Production enforces TLS certificate verification (`SMTP_TLS_REJECT_UNAUTHORIZED=false` is rejected by `src/lib/env.ts`).
- **External PostgreSQL TLS:** If connecting to an enterprise PostgreSQL cluster signed by your internal CA rather than `recruvault-db.service`, set:
  ```dotenv
  DATABASE_URL=postgres://recruvault:<password>@pg.corp.internal:5432/recruvault?sslmode=verify-full
  DATABASE_SSL_CA_FILE=/etc/ssl/certs/enterprise-ca.pem
  ```
  `recruvault-app.container` automatically bind-mounts RHEL's extracted trust bundle (`/etc/pki/ca-trust/extracted/pem/tls-ca-bundle.pem`) read-only to `/etc/ssl/certs/enterprise-ca.pem:ro,Z`.
- **Enterprise S3 appliance:** To use **NetApp StorageGRID**, **Red Hat Ceph RGW**, or **Dell ECS** instead of the bundled MinIO container, set `S3_ENDPOINT=https://s3.corp.internal`, `S3_BUCKET`, `S3_FORCE_PATH_STYLE=true`, and bucket-scoped `AWS_ACCESS_KEY_ID`/`AWS_SECRET_ACCESS_KEY`, then omit `recruvault-minio.container`.

---

## 5. Deploying with rootless Podman Quadlet

Switch to the `recruvault` service account (`sudo -iu recruvault`) and run `deploy-rhel.sh` with the immutable `@sha256` digests:

```bash
./deploy/onprem/rhel/deploy-rhel.sh \
  "quay.corp.internal/recruvault/app@${APP_DIGEST}" \
  "quay.corp.internal/recruvault/migrate@${MIG_DIGEST}"
```

If using the bundled MinIO container on first install, create the private documents bucket and bucket-scoped app user once (matching `docker-compose.yml`'s least-privilege policy):

```bash
podman run --rm --network recruvault-net \
  --env-file /etc/recruvault/recruvault.env \
  docker.io/pgsty/mc:RELEASE.2026-09-16T00-00-00Z@sha256:cfc83108c3abb371f8fb84d99c1fdc88f8c237e022409b0081fb7c0a3be634dd \
  /bin/sh -ec '
    mc alias set local http://recruvault-minio:9000 "$MINIO_ROOT_USER" "$MINIO_ROOT_PASSWORD"
    mc mb --ignore-existing local/"$S3_BUCKET"
    mc anonymous set none local/"$S3_BUCKET"
    printf "{\"Version\":\"2012-10-17\",\"Statement\":[{\"Effect\":\"Allow\",\"Action\":[\"s3:GetObject\",\"s3:PutObject\",\"s3:DeleteObject\"],\"Resource\":[\"arn:aws:s3:::%s/*\"]},{\"Effect\":\"Allow\",\"Action\":[\"s3:ListBucket\",\"s3:GetBucketLocation\"],\"Resource\":[\"arn:aws:s3:::%s\"]}]}" "$S3_BUCKET" "$S3_BUCKET" > /tmp/policy.json
    mc admin policy create local recruvault-app /tmp/policy.json
    mc admin user add local "$AWS_ACCESS_KEY_ID" "$AWS_SECRET_ACCESS_KEY"
    mc admin policy attach local recruvault-app --user "$AWS_ACCESS_KEY_ID"
  '
```

---

## 6. TLS reverse proxy (Caddy / NGINX / HAProxy)

Recruvault publishes only on `127.0.0.1:3000`. Terminate HTTPS 443 on the RHEL host (or an upstream F5 BIG-IP / HAProxy) using your enterprise PKI certificate.

- **Caddy:** Copy `deploy/onprem/rhel/Caddyfile` to `/etc/caddy/Caddyfile`, uncomment the `tls /etc/pki/tls/certs/recruvault.crt /etc/pki/tls/private/recruvault.key` directive, and enable `caddy.service`.
- **NGINX on RHEL 9 (`dnf install nginx`):**
  ```nginx
  server {
      listen 443 ssl http2;
      server_name recruvault.corp.internal;

      ssl_certificate     /etc/pki/tls/certs/recruvault.crt;
      ssl_certificate_key /etc/pki/tls/private/recruvault.key;
      ssl_protocols       TLSv1.2 TLSv1.3;
      client_max_body_size 25m;

      location / {
          proxy_pass http://127.0.0.1:3000;
          proxy_http_version 1.1;
          proxy_set_header Host $host;
          proxy_set_header X-Forwarded-For $proxy_add_x_forwarded_for;
          proxy_set_header X-Forwarded-Proto https;
      }
  }
  ```
  Allow NGINX to connect to localhost under SELinux: `setsebool -P httpd_can_network_connect 1`.

---

## 7. Air-gapped ClamAV signature mirror

In disconnected networks where `recruvault-clamav` cannot reach `database.clamav.net`:

1. Mirror ClamAV `.cvd` / `.cdiff` databases onto an internal HTTP server using official `cvdupdate` (`pip install cvdupdate && cvd update`).
2. Mount a custom `freshclam.conf` containing `PrivateMirror http://clamav-mirror.corp.internal` and `ScriptedUpdates no` into `/etc/clamav/freshclam.conf:ro,Z` inside `recruvault-clamav.container`.
3. Verify ClamAV signature loading via `podman exec recruvault-clamav clamdcheck.sh` and confirm `/api/health` returns `"scanner": "ok"`.

---

## 8. Verification, upgrades & backup drills

### Verification
```bash
# Confirm all Quadlet units are active
systemctl --user status recruvault-app recruvault-inngest recruvault-clamav

# Verify live & readiness endpoints + HSTS + unsigned /api/inngest 401
curl -fsS https://recruvault.corp.internal/api/live
curl -fsS https://recruvault.corp.internal/api/health | jq .
curl -sSI https://recruvault.corp.internal/api/live | grep -i strict-transport-security
curl -sS -o /dev/null -w "%{http_code}\n" -X PUT https://recruvault.corp.internal/api/inngest  # expect 401
```

### Safe upgrades

1. Back up PostgreSQL: `podman exec recruvault-db pg_dump -Fc -U recruvault recruvault > /var/backups/recruvault-$(date +%F).dump`.
2. Build and push new `@sha256` UBI 9 images for `app` and `migrate`.
3. Re-run `./deploy/onprem/rhel/deploy-rhel.sh <new-app-digest> <new-migrate-digest>` — Quadlet reloads, executes `recruvault-migrate.service`, and restarts `recruvault-app.service`.

---

## 9. Red Hat OpenShift (OCP 4.x) deployment

`deploy/onprem/rhel/Dockerfile.ubi9` explicitly sets `chgrp -R 0 /app` and `chmod -R g=u /app/.next/cache` so the container runs cleanly under OpenShift's default **`restricted-v2` Security Context Constraint (SCC)** with random arbitrary UIDs (no `anyuid` SCC required!).

```bash
# 1. Create namespace & populate secrets (never commit secret.example.yaml)
oc apply -f deploy/onprem/tanzu/base/namespace.yaml
oc create secret generic recruvault-secrets -n recruvault \
  --from-env-file=/secure/recruvault.secrets.env

# 2. Pin UBI 9 digests in Kustomize
cd deploy/onprem/tanzu/base
kustomize edit set image \
  recruvault-app="quay.corp.internal/recruvault/app@${APP_DIGEST}" \
  recruvault-migrate="quay.corp.internal/recruvault/migrate@${MIG_DIGEST}"

# 3. Apply the OpenShift overlay (adds OpenShift TLS Edge Route with HSTS)
oc apply -k ../openshift

# 4. Watch migration Job and app rollout
oc wait --for=condition=complete job/recruvault-migrate -n recruvault --timeout=300s
oc rollout status deployment/recruvault-app -n recruvault
```

> **OpenShift NetworkPolicy note:** In `deploy/onprem/tanzu/base/networkpolicy.yaml`, update the ingress controller namespace selector from `tanzu-system-ingress` to `openshift-ingress` (or `policy-group.network.openshift.io/ingress: ""`).

---

## 10. Troubleshooting

| Symptom | Cause | Fix |
|---|---|---|
| `Permission denied` on mounted `/var/lib/recruvault/*` | Missing SELinux `:Z` relabel or wrong directory owner | Ensure `:Z` suffix is present in Quadlet `Volume=` entries and `chown -R recruvault:recruvault /var/lib/recruvault`. |
| Quadlet services stop when operator logs out | User systemd lingering not enabled | Run `sudo loginctl enable-linger recruvault`. |
| `recruvault-app` fails boot with `Invalid environment configuration` | Missing or placeholder secret in `/etc/recruvault/recruvault.env` | Inspect `journalctl --user -u recruvault-app.service -n 40` for exact Zod field messages. |
| ClamAV stuck unhealthy on first start | Initial signature download or <2 GiB RAM | Check `journalctl --user -u recruvault-clamav.service`; allow up to 5 minutes on first boot. |
