#!/usr/bin/env bash
# Deploy or upgrade Recruvault using rootless Podman Quadlet on RHEL 9.
# Run as the dedicated unprivileged service account (e.g. 'recruvault') with lingering enabled:
#   sudo loginctl enable-linger recruvault
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "$0")" && pwd)"
QUADLET_DIR="${XDG_CONFIG_HOME:-$HOME/.config}/containers/systemd"
ENV_FILE="${RECRUVAULT_ENV_FILE:-/etc/recruvault/recruvault.env}"
DATA_ROOT="${RECRUVAULT_DATA_ROOT:-/var/lib/recruvault}"

APP_IMAGE="${1:-}"
MIGRATE_IMAGE="${2:-}"

if [[ -z "$APP_IMAGE" || -z "$MIGRATE_IMAGE" ]]; then
  echo "Usage: $0 <registry/recruvault@sha256:...> <registry/recruvault-migrate@sha256:...>" >&2
  exit 1
fi

if [[ "$APP_IMAGE" == *":latest" || "$MIGRATE_IMAGE" == *":latest" ]]; then
  echo "Error: pin immutable @sha256 image digests; :latest is rejected." >&2
  exit 1
fi

[[ -f "$ENV_FILE" ]] || { echo "Error: missing environment file $ENV_FILE (copy from env.rhel.example and chmod 600)." >&2; exit 1; }
command -v podman >/dev/null 2>&1 || { echo "Error: podman is required (dnf install -y podman)." >&2; exit 1; }

echo "==> Preparing Quadlet directory ($QUADLET_DIR) and persistent data directories ($DATA_ROOT)..."
mkdir -p "$QUADLET_DIR" "$DATA_ROOT"/{postgres,clamav,minio,inngest}

cp "$SCRIPT_DIR"/quadlet/*.network "$SCRIPT_DIR"/quadlet/*.container "$QUADLET_DIR/"
sed -i "s|Image=registry.corp.internal/recruvault/app@sha256:REPLACE_WITH_DIGEST|Image=${APP_IMAGE}|g" "$QUADLET_DIR/recruvault-app.container"
sed -i "s|Image=registry.corp.internal/recruvault/migrate@sha256:REPLACE_WITH_DIGEST|Image=${MIGRATE_IMAGE}|g" "$QUADLET_DIR/recruvault-migrate.container"

echo "==> Pulling pinned container images..."
podman pull "$MIGRATE_IMAGE"
podman pull "$APP_IMAGE"

echo "==> Reloading user systemd daemon and starting infrastructure..."
systemctl --user daemon-reload
systemctl --user enable --now recruvault-db.service recruvault-clamav.service recruvault-minio.service

echo "==> Running database migrations and AGSVA reference seed..."
systemctl --user restart recruvault-migrate.service

echo "==> Starting Recruvault application and self-hosted Inngest..."
systemctl --user enable --now recruvault-app.service recruvault-inngest.service

echo "==> Waiting for local liveness and readiness probes..."
for _ in $(seq 1 30); do
  if curl -sf http://127.0.0.1:3000/api/live >/dev/null; then
    echo "    /api/live is 200 OK"
    curl -sS http://127.0.0.1:3000/api/health
    echo ""
    exit 0
  fi
  sleep 2
done

echo "Error: Recruvault did not pass /api/live within 60s. Check: journalctl --user -u recruvault-app.service -n 50" >&2
exit 1
