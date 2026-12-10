#Requires -Version 7.0
$ErrorActionPreference = "Stop"
$here = Split-Path -Parent $MyInvocation.MyCommand.Path
$src = Join-Path $here "recruvault-azure.drawio"
$out = Join-Path $here "export"

$drawio = $env:DRAWIO
if (-not $drawio) {
    $candidates = @(
        "drawio",
        "C:\Program Files\draw.io\draw.io.exe",
        "/Applications/draw.io.app/Contents/MacOS/draw.io"
    )
    foreach ($c in $candidates) {
        if (Get-Command $c -ErrorAction SilentlyContinue) { $drawio = $c; break }
    }
}
if (-not $drawio) { throw "draw.io desktop CLI not found. Set DRAWIO or install draw.io." }

python3 (Join-Path $here "build_drawio.py")
New-Item -ItemType Directory -Force -Path $out | Out-Null

$names = @(
    "01-logical-architecture",
    "02-network-data-flows",
    "03-identity-access",
    "04-protected-network",
    "05-deployment-pipeline",
    "06-security-controls",
    "07-threat-model"
)

for ($i = 0; $i -lt $names.Count; $i++) {
    $page = $i + 1
    $name = $names[$i]
    & $drawio --export --format svg --page-index $page --embed-svg-images --embed-svg-fonts false --output (Join-Path $out "$name.svg") $src 2>$null
    & $drawio --export --format png --page-index $page --scale 2 --border 16 --output (Join-Path $out "$name.png") $src 2>$null
    Write-Host "exported page ${page}: ${name}"
}
