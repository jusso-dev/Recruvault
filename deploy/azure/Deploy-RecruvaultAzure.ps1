#Requires -Version 7.3
<#
.SYNOPSIS
    Idempotent PowerShell 7 deployment script for Recruvault on Microsoft Azure Container Apps.
.EXAMPLE
    ./deploy/azure/Deploy-RecruvaultAzure.ps1 -ResourceGroupName rg-recruvault-prod -Location australiaeast -EnvironmentName prod -EmailFrom DoNotReply@recruvault.agency.gov.au -BuildImage
#>
[CmdletBinding()]
param(
    [Parameter(Mandatory)] [string]$ResourceGroupName,
    [string]$Location = "australiaeast",
    [ValidatePattern("^[a-z0-9-]{2,16}$")] [string]$EnvironmentName = "prod",
    [Parameter(Mandatory)] [string]$EmailFrom,
    [ValidateSet("acs", "smtp", "resend")] [string]$EmailProvider = "acs",
    [string]$AcrName = "",
    [string]$Image = "",
    [string]$MigrateImage = "",
    [string]$AppUrl = "",
    [string]$TrustedDomains = "",
    [string]$AcsEndpoint = "",
    [string]$SmtpHost = "",
    [switch]$BuildImage,
    [switch]$Protected,
    [switch]$WhatIfDeploy,
    [switch]$SkipVerify
)

$ErrorActionPreference = "Stop"
$ScriptDir = Split-Path -Parent $MyInvocation.MyCommand.Path
$RepoRoot = Resolve-Path (Join-Path $ScriptDir "../..")

function New-RandomHex([int]$Bytes = 32) {
    $buf = [byte[]]::new($Bytes)
    [System.Security.Cryptography.RandomNumberGenerator]::Fill($buf)
    return ([BitConverter]::ToString($buf) -replace '-', '').ToLowerInvariant()
}

function New-RandomPassword([int]$Length = 28) {
    $chars = "ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz23456789"
    $buf = [byte[]]::new($Length)
    [System.Security.Cryptography.RandomNumberGenerator]::Fill($buf)
    $raw = -join ($buf | ForEach-Object { $chars[$_ % $chars.Length] })
    return "${raw}Aa1!"
}

az account show | Out-Null
Write-Host "==> Ensuring resource group '$ResourceGroupName' in '$Location'..."
az group create -n $ResourceGroupName -l $Location -o none

if ($BuildImage) {
    if (-not $AcrName) {
        Write-Host "==> Provisioning private Azure Container Registry..."
        $AcrName = az deployment group create -g $ResourceGroupName -n "recruvault-$EnvironmentName-acr" `
            -f (Join-Path $ScriptDir "acr.bicep") `
            -p "environmentName=$EnvironmentName" "location=$Location" `
            --query properties.outputs.acrName.value -o tsv
    }
    $pkg = Get-Content (Join-Path $RepoRoot "package.json") -Raw | ConvertFrom-Json
    $sha = (git -C $RepoRoot rev-parse --short=7 HEAD 2>$null) ?? "local"
    $tag = "$($pkg.version)-$sha"
    $domains = if ($TrustedDomains) { $TrustedDomains } else { "localhost" }

    Write-Host "==> Building linux/amd64 web + migrate images in ACR '$AcrName' ($tag)..."
    az acr run --registry $AcrName --resource-group $ResourceGroupName `
        --file (Join-Path $ScriptDir "acr-build.yaml") --platform linux/amd64 `
        --set "TAG=$tag" --set "TRUSTED_DOMAINS=$domains" $RepoRoot

    $acrServer = az acr show -g $ResourceGroupName -n $AcrName --query loginServer -o tsv
    $webDigest = az acr repository show --name $AcrName --image "recruvault:$tag" --query digest -o tsv
    $migDigest = az acr repository show --name $AcrName --image "recruvault-migrate:$tag" --query digest -o tsv
    $Image = "$acrServer/recruvault@$webDigest"
    $MigrateImage = "$acrServer/recruvault-migrate@$migDigest"
}

if (-not $Image -or -not $MigrateImage) {
    throw "Supply -BuildImage or both -Image and -MigrateImage (pinned @sha256 digests)."
}
if ($Image.EndsWith(":latest") -or $MigrateImage.EndsWith(":latest")) {
    throw "Floating :latest tags are rejected. Pin an immutable @sha256 digest."
}

$secretsPath = Join-Path $ScriptDir ".secrets.$EnvironmentName.json"
if (-not (Test-Path $secretsPath)) {
    Write-Host "==> Generating deployment secrets into $secretsPath..."
    $secrets = @{
        postgresAdminPassword = New-RandomPassword
        betterAuthSecret      = New-RandomHex 32
        linkSessionSecret     = New-RandomHex 32
        localKek              = New-RandomHex 32
        bootstrapToken        = New-RandomHex 32
        inngestEventKey       = New-RandomHex 32
        inngestSigningKey     = New-RandomHex 32
    }
    $secrets | ConvertTo-Json | Set-Content -Path $secretsPath -Encoding utf8
    if (-not $IsWindows) { chmod 600 $secretsPath }
} else {
    $secrets = Get-Content $secretsPath -Raw | ConvertFrom-Json -AsHashtable
}

$params = @(
    "environmentName=$EnvironmentName"
    "location=$Location"
    "image=$Image"
    "migrateImage=$MigrateImage"
    "emailProvider=$EmailProvider"
    "emailFrom=$EmailFrom"
    "postgresAdminPassword=$($secrets.postgresAdminPassword)"
    "betterAuthSecret=$($secrets.betterAuthSecret)"
    "linkSessionSecret=$($secrets.linkSessionSecret)"
    "localKek=$($secrets.localKek)"
    "bootstrapToken=$($secrets.bootstrapToken)"
    "inngestEventKey=$($secrets.inngestEventKey)"
    "inngestSigningKey=$($secrets.inngestSigningKey)"
)
if ($AcrName) { $params += "acrName=$AcrName" }
if ($AppUrl) { $params += "appUrl=$AppUrl" }
if ($TrustedDomains) { $params += "trustedDomains=$TrustedDomains" }
if ($AcsEndpoint) { $params += "azureCommunicationEndpoint=$AcsEndpoint" }
if ($SmtpHost) { $params += "smtpHost=$SmtpHost" }
if ($Protected) {
    $params += @(
        "internalIngressOnly=true"
        "enableStoragePrivateEndpoint=true"
        "postgresSkuTier=GeneralPurpose"
        "postgresSkuName=Standard_D2ds_v4"
        "postgresStorageSizeGB=128"
        "postgresHighAvailabilityMode=ZoneRedundant"
        "postgresBackupRetentionDays=35"
        "postgresGeoRedundantBackup=Enabled"
        "redisSkuName=Balanced_B3"
        "redisHighAvailability=Enabled"
        "zoneRedundantContainerApps=true"
        "webCpu=2.0"
        "webMemory=4Gi"
        "webMinReplicas=2"
        "trustedProxyHops=2"
        "logRetentionInDays=365"
    )
}

if ($WhatIfDeploy) {
    az deployment group what-if -g $ResourceGroupName -f (Join-Path $ScriptDir "main.bicep") -p @params
    return
}

Write-Host "==> Deploying Recruvault Bicep template to '$ResourceGroupName'..."
$deployName = "recruvault-$EnvironmentName-$(Get-Date -Format 'yyyyMMddHHmmss')"
az deployment group create -g $ResourceGroupName -n $deployName -f (Join-Path $ScriptDir "main.bicep") -p @params -o none

$migrateJob = "recruvault-$EnvironmentName-migrate"
Write-Host "==> Starting private VNet migration job '$migrateJob'..."
$execName = az containerapp job start -g $ResourceGroupName -n $migrateJob --query name -o tsv
for ($i = 0; $i -lt 60; $i++) {
    $status = az containerapp job execution show -g $ResourceGroupName -n $migrateJob --job-execution-name $execName --query properties.status -o tsv
    if ($status -eq "Succeeded") { Write-Host "    Migration job succeeded."; break }
    if ($status -eq "Failed") { throw "Migration job '$execName' failed." }
    Start-Sleep -Seconds 5
}

if (-not $SkipVerify) {
    & (Join-Path $ScriptDir "Test-RecruvaultAzure.ps1") -ResourceGroupName $ResourceGroupName -EnvironmentName $EnvironmentName
}
