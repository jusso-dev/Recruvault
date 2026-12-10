#Requires -Version 7.3
<#
.SYNOPSIS
    Post-deployment security and readiness verification for Recruvault on Microsoft Azure.
#>
[CmdletBinding()]
param(
    [Parameter(Mandatory)] [string]$ResourceGroupName,
    [string]$EnvironmentName = "prod"
)

$ErrorActionPreference = "Stop"
$Prefix = "recruvault-$EnvironmentName"
$Pass = 0; $Fail = 0

function Assert-Check([string]$Label, [bool]$Condition) {
    if ($Condition) { Write-Host "  [PASS] $Label" -ForegroundColor Green; $script:Pass++ }
    else { Write-Host "  [FAIL] $Label" -ForegroundColor Red; $script:Fail++ }
}

Write-Host "==> Verifying Recruvault Azure posture in '$ResourceGroupName' ($EnvironmentName)..."

$pgName = az postgres flexible-server list -g $ResourceGroupName --query "[?starts_with(name,'$Prefix-pg-')].name | [0]" -o tsv
$pgPub = az postgres flexible-server show -g $ResourceGroupName -n $pgName --query network.publicNetworkAccess -o tsv
Assert-Check "PostgreSQL publicNetworkAccess is Disabled ($pgName)" ($pgPub -eq "Disabled")

$stName = az storage account list -g $ResourceGroupName --query "[?starts_with(name,'rv')].name | [0]" -o tsv
$st = az storage account show -g $ResourceGroupName -n $stName | ConvertFrom-Json
Assert-Check "Blob Storage blocks public access ($stName)" ($st.allowBlobPublicAccess -eq $false)
Assert-Check "Blob Storage disables shared keys (Managed Identity only)" ($st.allowSharedKeyAccess -eq $false)
Assert-Check "Blob Storage firewall Deny + TLS 1.2" ($st.networkRuleSet.defaultAction -eq "Deny" -and $st.minimumTlsVersion -eq "TLS1_2")

$web = az containerapp show -g $ResourceGroupName -n "$Prefix-web" | ConvertFrom-Json
Assert-Check "Web Container App enforces HTTPS-only ingress" ($web.properties.configuration.ingress.allowInsecure -eq $false)

$clamav = az containerapp show -g $ResourceGroupName -n "$Prefix-clamav" | ConvertFrom-Json
Assert-Check "ClamAV ingress is strictly internal" ($clamav.properties.configuration.ingress.external -eq $false)

if ($web.properties.configuration.ingress.external -eq $true) {
    $fqdn = $web.properties.configuration.ingress.fqdn
    $live = Invoke-WebRequest -Uri "https://$fqdn/api/live" -UseBasicParsing -SkipHttpErrorCheck
    Assert-Check "Live probe /api/live responds 200" ($live.StatusCode -eq 200)

    $health = Invoke-RestMethod -Uri "https://$fqdn/api/health" -Method Get
    Assert-Check "Readiness /api/health confirms DB + Blob Storage ok" ($health.database -eq "ok" -and $health.storage -eq "ok")

    $unauth = Invoke-WebRequest -Uri "https://$fqdn/api/inngest" -Method Put -UseBasicParsing -SkipHttpErrorCheck
    Assert-Check "Unsigned /api/inngest rejected with 401" ($unauth.StatusCode -eq 401)
}

Write-Host "==> Summary: $Pass passed, $Fail failed."
if ($Fail -gt 0) { exit 1 }
