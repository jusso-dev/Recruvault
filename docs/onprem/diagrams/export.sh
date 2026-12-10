#!/usr/bin/env bash
# Regenerates docs/onprem/diagrams/recruvault-onprem.drawio from build_drawio.py,
# then exports every page to SVG and 2x PNG using the draw.io desktop CLI.
set -euo pipefail

here="$(cd "$(dirname "$0")" && pwd)"
src="$here/recruvault-onprem.drawio"
out="$here/export"

drawio_bin="${DRAWIO:-}"
if [[ -z "$drawio_bin" ]]; then
  for c in drawio /Applications/draw.io.app/Contents/MacOS/draw.io /opt/drawio/drawio; do
    if command -v "$c" >/dev/null 2>&1; then
      drawio_bin="$c"
      break
    fi
  done
fi
[[ -n "$drawio_bin" ]] || { echo "draw.io desktop not found." >&2; exit 1; }

python3 "$here/build_drawio.py"
mkdir -p "$out"

names=(
  01-rhel-podman-quadlet
  02-vmware-tanzu-topology
)

for i in "${!names[@]}"; do
  page=$((i + 1))
  name="${names[$i]}"
  "$drawio_bin" --export --format svg --page-index "$page" --embed-svg-images --embed-svg-fonts false --output "$out/$name.svg" "$src" 2>/dev/null
  "$drawio_bin" --export --format png --page-index "$page" --scale 2 --border 16 --output "$out/$name.png" "$src" 2>/dev/null
  echo "exported page $page: $name"
done
