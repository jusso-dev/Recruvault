#!/usr/bin/env bash
# Runs inside the Playwright container: trust the stack's private TLS root, install, test.
set -euo pipefail

root=/caddy/caddy/pki/authorities/local/root.crt
until [ -f "$root" ]; do sleep 1; done

# Node (the matrix's API calls and the MCP client) and Chromium (NSS) both verify the test
# origin against this root. Verification stays on.
export NODE_EXTRA_CA_CERTS="$root"
apt-get update -qq >/dev/null
apt-get install -y -qq libnss3-tools >/dev/null
mkdir -p "$HOME/.pki/nssdb"
certutil -d "sql:$HOME/.pki/nssdb" -N --empty-password 2>/dev/null || true
certutil -d "sql:$HOME/.pki/nssdb" -A -t 'C,,' -n recruvault-e2e -i "$root"

npm ci --no-audit --no-fund >/dev/null
(cd ../mcp && npm ci --no-audit --no-fund >/dev/null)
exec npx playwright test --config e2e/homelab/playwright.config.ts
