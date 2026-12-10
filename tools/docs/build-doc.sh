#!/usr/bin/env bash
# Builds a Recruvault branded document (PDF and editable Word .docx) styled in the
# Kelpie house documentation palette (#0f172a navy, #1d4ed8 action blue, #b45309 amber).
#
# Usage: tools/docs/build-doc.sh <source-folder> <output-name>
#   Writes docs/published/<output-name>.pdf and docs/published/<output-name>.docx
set -euo pipefail

repo="$(cd "$(dirname "$0")/../.." && pwd)"
src="$(cd "$1" && pwd)"
name="$2"
design="$repo/docs/design"
outdir="$repo/docs/published"
mkdir -p "$outdir"

pdf="$outdir/$name.pdf"
docx="$outdir/$name.docx"
meta="$src/metadata.yaml"
export SOURCE_DATE_EPOCH="${SOURCE_DATE_EPOCH:-1796860800}"

command -v pandoc >/dev/null || { echo "pandoc is required." >&2; exit 1; }
command -v weasyprint >/dev/null || { echo "WeasyPrint is required." >&2; exit 1; }

sources=("$src"/[0-9][0-9]-*.md)
value() { sed -n "s/^$1: *\"\{0,1\}\([^\"]*\)\"\{0,1\} *$/\1/p" "$meta" | head -1; }

html="$design/.build-$name.html"
pandoc "${sources[@]}" \
  --from markdown+pipe_tables+raw_html+fenced_divs+bracketed_spans \
  --to html5 --standalone \
  --template "$design/template.html" \
  --metadata-file "$meta" \
  --number-sections --columns=10000 --toc --toc-depth 2 --section-divs=false --syntax-highlighting=none \
  --resource-path "$src:$design:$repo/docs:$repo/docs/azure:$repo/docs/onprem" \
  --output "$html"

weasyprint --base-url "$design/" "$html" "$pdf"
rm -f "$html"
echo "Wrote $pdf"

reference="$(mktemp -d)/reference.docx"
RV_REFERENCE_OUT="$reference" \
  RV_DOC_TITLE="$(value running-title)" \
  RV_DOC_VERSION="$(value version)" \
  RV_DOC_DATE="$(value date)" \
  python3 "$design/make_reference_docx.py" >/dev/null

(cd "$design" && pandoc "${sources[@]}" \
  --from markdown+pipe_tables+fenced_divs+bracketed_spans \
  --to docx \
  --reference-doc "$reference" \
  --metadata-file "$meta" \
  --lua-filter "$design/docx.lua" \
  --number-sections \
  --resource-path "$design:$src:$repo/docs:$repo/docs/azure:$repo/docs/onprem" \
  --output "$docx")

rm -rf "$(dirname "$reference")"
echo "Wrote $docx"
