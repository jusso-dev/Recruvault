// Companion RBAC, purge-protected Azure Key Vault for Recruvault operator secrets
// (LOCAL_KEK backup, BETTER_AUTH_SECRET, INNGEST_SIGNING_KEY, backup archive keys).
// Premium SKU (FIPS 140-3 Level 3 HSM-backed keys) is recommended for PROTECTED workloads.

targetScope = 'resourceGroup'

@description('Azure region for the Key Vault.')
param location string = resourceGroup().location

@description('Short environment name.')
@minLength(2)
@maxLength(16)
param environmentName string = 'prod'

@description('Optional explicit Key Vault name (3-24 chars). Leave empty for a deterministic name.')
param keyVaultName string = ''

@description('Key Vault SKU (standard or premium for HSM-backed keys).')
@allowed([
  'standard'
  'premium'
])
param skuName string = 'premium'

@description('Soft-delete retention days (7-90).')
@minValue(7)
@maxValue(90)
param softDeleteRetentionInDays int = 90

@description('Optional Log Analytics workspace resource ID for AuditEvent diagnostic logging.')
param logAnalyticsWorkspaceId string = ''

@description('Restrict public network access (set Disabled when paired with a Private Endpoint).')
@allowed([
  'Enabled'
  'Disabled'
])
param publicNetworkAccess string = 'Enabled'

var uniqueSuffix = take(uniqueString(resourceGroup().id), 6)
var derivedName = take('rv-${environmentName}-kv-${uniqueSuffix}', 24)
var effectiveName = !empty(keyVaultName) ? keyVaultName : derivedName

resource keyVault 'Microsoft.KeyVault/vaults@2023-07-01' = {
  name: effectiveName
  location: location
  properties: {
    tenantId: subscription().tenantId
    sku: {
      family: 'A'
      name: skuName
    }
    enableRbacAuthorization: true
    enableSoftDelete: true
    softDeleteRetentionInDays: softDeleteRetentionInDays
    enablePurgeProtection: true
    publicNetworkAccess: publicNetworkAccess
    networkAcls: {
      defaultAction: publicNetworkAccess == 'Disabled' ? 'Deny' : 'Allow'
      bypass: 'AzureServices'
    }
  }
}

resource kvDiagnostics 'Microsoft.Insights/diagnosticSettings@2021-05-01-preview' = if (!empty(logAnalyticsWorkspaceId)) {
  name: '${effectiveName}-diag'
  scope: keyVault
  properties: {
    workspaceId: logAnalyticsWorkspaceId
    logs: [
      {
        category: 'AuditEvent'
        enabled: true
      }
    ]
    metrics: [
      {
        category: 'AllMetrics'
        enabled: true
      }
    ]
  }
}

output keyVaultName string = keyVault.name
output keyVaultUri string = keyVault.properties.vaultUri
output keyVaultId string = keyVault.id
