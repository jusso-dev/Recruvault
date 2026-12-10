// Companion Azure Container Registry for self-hosted Recruvault Azure deployments.
// Admin user is disabled by default; Container Apps pulls pinned @sha256 digests
// via a dedicated Managed Identity granted only AcrPull.

targetScope = 'resourceGroup'

@description('Azure region for the registry.')
param location string = resourceGroup().location

@description('Short environment name used in the registry name.')
@minLength(2)
@maxLength(16)
param environmentName string = 'prod'

@description('Optional explicit ACR name (5-50 lowercase alphanumeric chars). Leave empty for a deterministic name.')
param acrName string = ''

@description('ACR SKU (Basic for dev/small prod; Premium for Private Link / PROTECTED).')
@allowed([
  'Basic'
  'Standard'
  'Premium'
])
param sku string = 'Basic'

@description('Keep false in production; use Managed Identity AcrPull instead.')
param adminUserEnabled bool = false

@description('Restrict public network access (requires Premium SKU + Private Endpoint).')
@allowed([
  'Enabled'
  'Disabled'
])
param publicNetworkAccess string = 'Enabled'

var uniqueSuffix = take(uniqueString(resourceGroup().id), 6)
var derivedName = toLower(replace('rv${environmentName}acr${uniqueSuffix}', '-', ''))
var effectiveName = !empty(acrName) ? acrName : take(derivedName, 50)

resource acr 'Microsoft.ContainerRegistry/registries@2023-07-01' = {
  name: effectiveName
  location: location
  sku: {
    name: sku
  }
  properties: {
    adminUserEnabled: adminUserEnabled
    publicNetworkAccess: publicNetworkAccess
    policies: sku == 'Premium' && publicNetworkAccess == 'Disabled'
      ? {
          exportPolicy: {
            status: 'disabled'
          }
        }
      : null
  }
}

output acrName string = acr.name
output acrLoginServer string = acr.properties.loginServer
output acrId string = acr.id
