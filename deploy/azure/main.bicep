// Recruvault on Microsoft Azure — Hardened Production Bicep Template
//
// Provisions a complete, VNet-isolated Azure Container Apps stack in a single
// customer-owned resource group:
//   - VNet (10.62.0.0/16) with 3 subnets (apps /23, postgres /24, private-endpoints /24)
//   - Least-privilege NSGs on PostgreSQL (TCP 5432 from apps only) and Private Endpoints
//   - Private Azure Database for PostgreSQL Flexible Server v16 (publicNetworkAccess: Disabled)
//   - Private Azure Managed Redis (Encrypted, NoCluster, NoEviction, TLS 1.2 port 10000) for durable Inngest
//   - Azure Storage Account (private container recruvault-documents, allowSharedKeyAccess: false by default,
//     container-scoped Managed Identity RBAC, optional Private Endpoint, optional Defender for Storage)
//   - Container Apps Environment (Workload Profiles: Consumption, optional internalIngressOnly)
//   - Container App: web (Next.js 16 standalone, Managed Identity Blob + ACR Pull)
//   - Container App: clamav (internal TCP 3310 zINSTREAM virus scanner)
//   - Container App: inngest (optional internal self-hosted Inngest backed by PG + Redis)
//   - Container Apps Job: migrate (private VNet schema migration + AGSVA reference seed)
//   - Log Analytics Workspace + workspace-backed Application Insights + Diagnostic Settings

targetScope = 'resourceGroup'

@description('Azure region for all resources (recommended: australiaeast for AZ support).')
param location string = resourceGroup().location

@description('Short environment name used in resource names (2-16 lowercase alphanumeric characters or hyphens).')
@minLength(2)
@maxLength(16)
param environmentName string = 'prod'

@description('Pinned container image for Recruvault web (runner target), e.g. myacr.azurecr.io/recruvault@sha256:....')
param image string

@description('Pinned container image for Recruvault database migration job (migrate target), e.g. myacr.azurecr.io/recruvault-migrate@sha256:....')
param migrateImage string

@description('Public application URL, e.g. https://recruvault.agency.gov.au. Leave empty to use the Container App HTTPS FQDN.')
param appUrl string = ''

@description('Comma-separated trusted hostnames for CSP and Next.js image allowlist. Defaults to the Container App FQDN or APP_URL host.')
param trustedDomains string = ''

@description('Comma-separated external browser origins allowed to call /api/v1. Empty means same-origin only.')
param apiCorsOrigins string = ''

@description('Number of trusted reverse proxies appending to X-Forwarded-For (1 for Container Apps ingress; 2 behind Front Door or App Gateway).')
@minValue(0)
@maxValue(5)
param trustedProxyHops int = 1

@secure()
@description('PostgreSQL administrator password.')
param postgresAdminPassword string

@secure()
@description('BetterAuth session signing secret (32+ bytes hex, openssl rand -hex 32).')
param betterAuthSecret string

@secure()
@description('Dedicated link-session signing secret (optional; falls back to betterAuthSecret when empty).')
param linkSessionSecret string = ''

@secure()
@description('Deployment master key for legacy envelopes and render delegation (exactly 64 hex chars, openssl rand -hex 32).')
param localKek string

@secure()
@description('One-time first-owner /setup capability (32+ chars). Remove after first-owner bootstrap completes.')
param bootstrapToken string = ''

@secure()
@description('Inngest event key (required in production for both self-hosted and Inngest Cloud).')
param inngestEventKey string

@secure()
@description('Inngest signing key (64 hex chars for self-hosted, or Cloud signing key).')
param inngestSigningKey string

@description('Background job runner mode: self-hosted (internal Container App backed by PG + Redis) or cloud (Inngest Cloud).')
@allowed([
  'self-hosted'
  'cloud'
])
param inngestMode string = 'self-hosted'

@description('Pinned Inngest image when inngestMode is self-hosted.')
param inngestImage string = 'inngest/inngest:v1.46.0@sha256:9c4a2413bdbfa31a94ff54c32ae2dcc6613dbee84bc76db6cf6644d19e357e3e'

@description('Pinned ClamAV daemon image for internal zINSTREAM malware scanning.')
param clamavImage string = 'clamav/clamav:1.5.4@sha256:638d90201ee7ee6a82d249a2fc23b132e578673b5f1f2766852b127676ca1ef6'

@description('Email provider: acs (Azure Communication Services), smtp (enterprise relay), or resend.')
@allowed([
  'acs'
  'smtp'
  'resend'
])
param emailProvider string = 'acs'

@description('Verified sender email address (used as EMAIL_FROM / ACS_SENDER_ADDRESS / RESEND_FROM_EMAIL).')
param emailFrom string

@description('Shared sending domain shown in organisation-branded From headers.')
param sharedSendingDomain string = 'mail.recruvault.example'

@secure()
@description('Azure Communication Services connection string (when emailProvider is acs without Managed Identity).')
param azureCommunicationConnectionString string = ''

@description('Azure Communication Services endpoint URL (when emailProvider is acs with Managed Identity).')
param azureCommunicationEndpoint string = ''

@description('SMTP relay hostname (when emailProvider is smtp).')
param smtpHost string = ''

@description('SMTP relay TCP port (587 STARTTLS or 465 implicit TLS).')
param smtpPort int = 587

@description('Use implicit TLS for SMTP (true for port 465, false for STARTTLS on 587).')
param smtpSecure bool = false

@description('Optional SMTP username.')
param smtpUser string = ''

@secure()
@description('Optional SMTP password.')
param smtpPass string = ''

@secure()
@description('Resend API key (when emailProvider is resend).')
param resendApiKey string = ''

@secure()
@description('Resend webhook signing secret for bounce/complaint suppression.')
param resendWebhookSecret string = ''

@description('Allow recruiter self-signup (keep false in production; onboard via /setup and org invitations).')
param allowRecruiterSignup bool = false

@description('PostgreSQL administrator username.')
param postgresAdminUser string = 'recruvaultadmin'

@description('PostgreSQL application database name.')
param postgresDatabaseName string = 'recruvault'

@description('PostgreSQL database name used by self-hosted Inngest.')
param inngestDatabaseName string = 'inngest'

@description('PostgreSQL Flexible Server SKU name (Standard_B1ms dev, Standard_B2s small prod, Standard_D2ds_v4 HA prod).')
param postgresSkuName string = 'Standard_B2s'

@description('PostgreSQL Flexible Server SKU tier.')
@allowed([
  'Burstable'
  'GeneralPurpose'
  'MemoryOptimized'
])
param postgresSkuTier string = 'Burstable'

@description('PostgreSQL storage size in GiB.')
@minValue(32)
param postgresStorageSizeGB int = 64

@description('PostgreSQL automated backup retention in days (7-35).')
@minValue(7)
@maxValue(35)
param postgresBackupRetentionDays int = 14

@description('PostgreSQL geo-redundant backup setting.')
@allowed([
  'Disabled'
  'Enabled'
])
param postgresGeoRedundantBackup string = 'Disabled'

@description('PostgreSQL high availability mode (ZoneRedundant requires GeneralPurpose/MemoryOptimized in an AZ-capable region).')
@allowed([
  'Disabled'
  'SameZone'
  'ZoneRedundant'
])
param postgresHighAvailabilityMode string = 'Disabled'

@description('Azure Managed Redis SKU name (provisioned when inngestMode is self-hosted).')
@allowed([
  'Balanced_B0'
  'Balanced_B1'
  'Balanced_B3'
  'Balanced_B5'
  'Balanced_B10'
  'MemoryOptimized_M10'
])
param redisSkuName string = 'Balanced_B0'

@description('Azure Managed Redis high availability mode.')
@allowed([
  'Enabled'
  'Disabled'
])
param redisHighAvailability string = 'Disabled'

@description('Storage Account SKU (Standard_LRS dev, Standard_ZRS prod, Standard_GRS geo-redundant).')
@allowed([
  'Standard_LRS'
  'Standard_ZRS'
  'Standard_GRS'
  'Standard_GZRS'
])
param storageSkuName string = 'Standard_ZRS'

@description('Blob Storage authentication mode: ManagedIdentity (allowSharedKeyAccess: false, recommended) or ConnectionString.')
@allowed([
  'ManagedIdentity'
  'ConnectionString'
])
param storageAuth string = 'ManagedIdentity'

@description('Use a custom data-plane-only role definition for Blob Storage (requires roleDefinitions/write at deploy time).')
param useCustomStorageRole bool = false

@description('Deploy a Blob Private Endpoint and disable publicNetworkAccess on the Storage Account (recommended for PROTECTED).')
param enableStoragePrivateEndpoint bool = false

@description('Optional operator IPv4 CIDR allowlist for Storage Account firewall (when enableStoragePrivateEndpoint is false).')
param storageAllowedIpRanges array = []

@description('Soft-delete retention days for blobs and containers (1-365).')
@minValue(1)
@maxValue(365)
param blobSoftDeleteRetentionDays int = 14

@description('Enable Microsoft Defender for Storage on-upload malware scanning as defense-in-depth alongside ClamAV.')
param enableDefenderForStorage bool = true

@description('Monthly Defender for Storage scanning cap in GB.')
@minValue(1)
param defenderScanningCapGBPerMonth int = 5000

@description('Existing Azure Container Registry name in this resource group for Managed Identity AcrPull (recommended).')
param acrName string = ''

@description('Optional private registry server (used only if acrName is empty).')
param registryServer string = ''

@description('Optional private registry username (used only if acrName is empty).')
param registryUsername string = ''

@secure()
@description('Optional private registry password (used only if acrName is empty).')
param registryPassword string = ''

@description('Container Apps CPU for web (0.5, 1.0, 2.0).')
param webCpu string = '1.0'

@description('Container Apps memory for web (1Gi, 2Gi, 4Gi).')
param webMemory string = '2Gi'

@description('Minimum web replicas.')
@minValue(1)
@maxValue(30)
param webMinReplicas int = 1

@description('Maximum web replicas.')
@minValue(1)
@maxValue(30)
param webMaxReplicas int = 5

@description('Container Apps CPU for ClamAV daemon (1.0 recommended for signature DB loading).')
param clamavCpu string = '1.0'

@description('Container Apps memory for ClamAV daemon (2Gi minimum; 3Gi/4Gi for high upload concurrency).')
param clamavMemory string = '2Gi'

@description('Container Apps CPU for self-hosted Inngest.')
param inngestCpu string = '0.5'

@description('Container Apps memory for self-hosted Inngest.')
param inngestMemory string = '1Gi'

@description('Make Container Apps Environment internal-only (no public IP; front with Azure Front Door Premium or App Gateway WAF v2).')
param internalIngressOnly bool = false

@description('Enable zone redundancy on the Container Apps Environment (requires AZ-capable region such as australiaeast).')
param zoneRedundantContainerApps bool = false

@description('VNet CIDR address space.')
param vnetAddressSpace string = '10.62.0.0/16'

@description('Container Apps delegated subnet CIDR (/23 minimum).')
param appsSubnetAddressPrefix string = '10.62.0.0/23'

@description('PostgreSQL delegated subnet CIDR (/24).')
param postgresSubnetAddressPrefix string = '10.62.2.0/24'

@description('Private Endpoints subnet CIDR (/24).')
param privateEndpointSubnetAddressPrefix string = '10.62.3.0/24'

@description('Log Analytics retention in days (30-730; 365+ recommended for government ISM).')
@minValue(30)
@maxValue(730)
param logRetentionInDays int = 90

@description('Enable Azure Monitor diagnostic settings for PostgreSQL, Blob Storage, and Redis.')
param enableDiagnosticSettings bool = true

@description('Optional Sentry DSN for error tracking.')
param sentryDsn string = ''

@description('Application log level.')
@allowed([
  'fatal'
  'error'
  'warn'
  'info'
  'debug'
])
param logLevel string = 'info'

@description('Resource tags applied to all resources.')
param tags object = {
  application: 'recruvault'
  environment: environmentName
  managedBy: 'bicep'
}

// ---------------------------------------------------------------------------
// Deterministic naming (6-char suffix prevents global name collisions)
// ---------------------------------------------------------------------------

var namePrefix = 'recruvault-${environmentName}'
var uniqueSuffix = take(uniqueString(resourceGroup().id), 6)
var postgresServerName = '${namePrefix}-pg-${uniqueSuffix}'
var redisName = '${namePrefix}-redis-${uniqueSuffix}'
var storageName = take(toLower(replace('rv${environmentName}st${uniqueSuffix}', '-', '')), 24)
var safeStorageName = length(storageName) >= 3 ? storageName : 'rvst${uniqueSuffix}'
var documentsContainerName = 'recruvault-documents'

var useStorageManagedIdentity = storageAuth == 'ManagedIdentity'
var useSelfHostedInngest = inngestMode == 'self-hosted'
var useAcrManagedIdentity = !empty(acrName)
var useRegistryPassword = !useAcrManagedIdentity && !empty(registryServer) && !empty(registryUsername) && !empty(registryPassword)

var acrPullRoleDefinitionId = subscriptionResourceId('Microsoft.Authorization/roleDefinitions', '7f951dda-4ed3-4680-a7ca-43fe172d538d')
var storageBlobDataContributorRoleId = subscriptionResourceId('Microsoft.Authorization/roleDefinitions', 'ba92f5b4-2d11-453d-a403-e96b0029c9fe')

var appsSubnetName = '${namePrefix}-apps-subnet'
var postgresSubnetName = '${namePrefix}-postgres-subnet'
var privateEndpointsSubnetName = '${namePrefix}-private-endpoints-subnet'

var postgresPrivateDnsZoneName = 'privatelink.postgres.database.azure.com'
var redisPrivateDnsZoneName = 'privatelink.redis.azure.net'
var blobPrivateDnsZoneName = 'privatelink.blob.${environment().suffixes.storage}'

// ---------------------------------------------------------------------------
// Observability: Log Analytics + Application Insights
// ---------------------------------------------------------------------------

resource logAnalytics 'Microsoft.OperationalInsights/workspaces@2023-09-01' = {
  name: '${namePrefix}-logs'
  location: location
  tags: tags
  properties: {
    sku: {
      name: 'PerGB2018'
    }
    retentionInDays: logRetentionInDays
  }
}

resource appInsights 'Microsoft.Insights/components@2020-02-02' = {
  name: '${namePrefix}-ai'
  location: location
  tags: tags
  kind: 'web'
  properties: {
    Application_Type: 'web'
    WorkspaceResourceId: logAnalytics.id
    RetentionInDays: logRetentionInDays
  }
}

// ---------------------------------------------------------------------------
// Network Security Groups & Virtual Network
// ---------------------------------------------------------------------------

resource postgresNsg 'Microsoft.Network/networkSecurityGroups@2023-11-01' = {
  name: '${namePrefix}-pg-nsg'
  location: location
  tags: tags
  properties: {
    securityRules: [
      {
        name: 'AllowAppsToPostgresTls'
        properties: {
          priority: 100
          direction: 'Inbound'
          access: 'Allow'
          protocol: 'Tcp'
          sourceAddressPrefix: appsSubnetAddressPrefix
          sourcePortRange: '*'
          destinationAddressPrefix: postgresSubnetAddressPrefix
          destinationPortRange: '5432'
        }
      }
      {
        name: 'DenyOtherVnetInbound'
        properties: {
          priority: 4000
          direction: 'Inbound'
          access: 'Deny'
          protocol: '*'
          sourceAddressPrefix: 'VirtualNetwork'
          sourcePortRange: '*'
          destinationAddressPrefix: '*'
          destinationPortRange: '*'
        }
      }
    ]
  }
}

resource privateEndpointsNsg 'Microsoft.Network/networkSecurityGroups@2023-11-01' = {
  name: '${namePrefix}-pe-nsg'
  location: location
  tags: tags
  properties: {
    securityRules: [
      {
        name: 'AllowAppsToRedisTls'
        properties: {
          priority: 100
          direction: 'Inbound'
          access: 'Allow'
          protocol: 'Tcp'
          sourceAddressPrefix: appsSubnetAddressPrefix
          sourcePortRange: '*'
          destinationAddressPrefix: privateEndpointSubnetAddressPrefix
          destinationPortRange: '10000'
        }
      }
      {
        name: 'AllowAppsToStoragePrivateEndpoint'
        properties: {
          priority: 110
          direction: 'Inbound'
          access: 'Allow'
          protocol: 'Tcp'
          sourceAddressPrefix: appsSubnetAddressPrefix
          sourcePortRange: '*'
          destinationAddressPrefix: privateEndpointSubnetAddressPrefix
          destinationPortRange: '443'
        }
      }
      {
        name: 'DenyOtherVnetInbound'
        properties: {
          priority: 4000
          direction: 'Inbound'
          access: 'Deny'
          protocol: '*'
          sourceAddressPrefix: 'VirtualNetwork'
          sourcePortRange: '*'
          destinationAddressPrefix: '*'
          destinationPortRange: '*'
        }
      }
    ]
  }
}

resource vnet 'Microsoft.Network/virtualNetworks@2023-11-01' = {
  name: '${namePrefix}-vnet'
  location: location
  tags: tags
  properties: {
    addressSpace: {
      addressPrefixes: [
        vnetAddressSpace
      ]
    }
    subnets: [
      {
        name: appsSubnetName
        properties: {
          addressPrefix: appsSubnetAddressPrefix
          serviceEndpoints: [
            {
              service: 'Microsoft.Storage'
            }
          ]
          delegations: [
            {
              name: 'container-apps'
              properties: {
                serviceName: 'Microsoft.App/environments'
              }
            }
          ]
        }
      }
      {
        name: postgresSubnetName
        properties: {
          addressPrefix: postgresSubnetAddressPrefix
          networkSecurityGroup: {
            id: postgresNsg.id
          }
          delegations: [
            {
              name: 'postgres-flexible-server'
              properties: {
                serviceName: 'Microsoft.DBforPostgreSQL/flexibleServers'
              }
            }
          ]
        }
      }
      {
        name: privateEndpointsSubnetName
        properties: {
          addressPrefix: privateEndpointSubnetAddressPrefix
          privateEndpointNetworkPolicies: 'Enabled'
          networkSecurityGroup: {
            id: privateEndpointsNsg.id
          }
        }
      }
    ]
  }
}

var appsSubnetId = resourceId('Microsoft.Network/virtualNetworks/subnets', vnet.name, appsSubnetName)
var postgresSubnetId = resourceId('Microsoft.Network/virtualNetworks/subnets', vnet.name, postgresSubnetName)
var privateEndpointsSubnetId = resourceId('Microsoft.Network/virtualNetworks/subnets', vnet.name, privateEndpointsSubnetName)

// ---------------------------------------------------------------------------
// Container Apps Workload Profiles Environment
// ---------------------------------------------------------------------------

resource containerEnvironment 'Microsoft.App/managedEnvironments@2024-03-01' = {
  name: '${namePrefix}-apps'
  location: location
  tags: tags
  properties: {
    zoneRedundant: zoneRedundantContainerApps
    vnetConfiguration: {
      infrastructureSubnetId: appsSubnetId
      internal: internalIngressOnly
    }
    workloadProfiles: [
      {
        name: 'Consumption'
        workloadProfileType: 'Consumption'
      }
    ]
    appLogsConfiguration: {
      destination: 'log-analytics'
      logAnalyticsConfiguration: {
        customerId: logAnalytics.properties.customerId
        sharedKey: logAnalytics.listKeys().primarySharedKey
      }
    }
  }
}

// ---------------------------------------------------------------------------
// Private Azure Database for PostgreSQL Flexible Server v16
// ---------------------------------------------------------------------------

resource postgresPrivateDnsZone 'Microsoft.Network/privateDnsZones@2020-06-01' = {
  name: postgresPrivateDnsZoneName
  location: 'global'
  tags: tags
}

resource postgresPrivateDnsZoneLink 'Microsoft.Network/privateDnsZones/virtualNetworkLinks@2020-06-01' = {
  parent: postgresPrivateDnsZone
  name: '${namePrefix}-pg-vnet-link'
  location: 'global'
  properties: {
    registrationEnabled: false
    virtualNetwork: {
      id: vnet.id
    }
  }
}

resource postgres 'Microsoft.DBforPostgreSQL/flexibleServers@2024-08-01' = {
  name: postgresServerName
  location: location
  tags: tags
  sku: {
    name: postgresSkuName
    tier: postgresSkuTier
  }
  properties: {
    administratorLogin: postgresAdminUser
    administratorLoginPassword: postgresAdminPassword
    version: '16'
    storage: {
      storageSizeGB: postgresStorageSizeGB
    }
    backup: {
      backupRetentionDays: postgresBackupRetentionDays
      geoRedundantBackup: postgresGeoRedundantBackup
    }
    highAvailability: {
      mode: postgresHighAvailabilityMode
    }
    network: {
      delegatedSubnetResourceId: postgresSubnetId
      privateDnsZoneArmResourceId: postgresPrivateDnsZone.id
      publicNetworkAccess: 'Disabled'
    }
  }
  dependsOn: [
    postgresPrivateDnsZoneLink
  ]
}

resource postgresDatabase 'Microsoft.DBforPostgreSQL/flexibleServers/databases@2024-08-01' = {
  parent: postgres
  name: postgresDatabaseName
  properties: {
    charset: 'UTF8'
    collation: 'en_US.utf8'
  }
}

resource inngestPostgresDatabase 'Microsoft.DBforPostgreSQL/flexibleServers/databases@2024-08-01' = if (useSelfHostedInngest) {
  parent: postgres
  name: inngestDatabaseName
  properties: {
    charset: 'UTF8'
    collation: 'en_US.utf8'
  }
}

// ---------------------------------------------------------------------------
// Private Azure Managed Redis (for durable self-hosted Inngest state)
// ---------------------------------------------------------------------------

resource redis 'Microsoft.Cache/redisEnterprise@2025-07-01' = if (useSelfHostedInngest) {
  name: redisName
  location: location
  tags: tags
  sku: {
    name: redisSkuName
  }
  properties: {
    minimumTlsVersion: '1.2'
    highAvailability: redisHighAvailability
    publicNetworkAccess: 'Disabled'
  }
}

resource redisDatabase 'Microsoft.Cache/redisEnterprise/databases@2025-07-01' = if (useSelfHostedInngest) {
  parent: redis
  name: 'default'
  properties: {
    clientProtocol: 'Encrypted'
    clusteringPolicy: 'NoCluster'
    evictionPolicy: 'NoEviction'
    port: 10000
    accessKeysAuthentication: 'Enabled'
  }
}

resource redisPrivateDnsZone 'Microsoft.Network/privateDnsZones@2020-06-01' = if (useSelfHostedInngest) {
  name: redisPrivateDnsZoneName
  location: 'global'
  tags: tags
}

resource redisPrivateDnsZoneLink 'Microsoft.Network/privateDnsZones/virtualNetworkLinks@2020-06-01' = if (useSelfHostedInngest) {
  parent: redisPrivateDnsZone
  name: '${namePrefix}-redis-vnet-link'
  location: 'global'
  properties: {
    registrationEnabled: false
    virtualNetwork: {
      id: vnet.id
    }
  }
}

resource redisPrivateEndpoint 'Microsoft.Network/privateEndpoints@2023-11-01' = if (useSelfHostedInngest) {
  name: '${namePrefix}-redis-pe'
  location: location
  tags: tags
  properties: {
    subnet: {
      id: privateEndpointsSubnetId
    }
    privateLinkServiceConnections: [
      {
        name: '${namePrefix}-redis'
        properties: {
          privateLinkServiceId: redis.id
          groupIds: [
            'redisEnterprise'
          ]
        }
      }
    ]
  }
  dependsOn: [
    redisDatabase
  ]
}

resource redisPrivateDnsZoneGroup 'Microsoft.Network/privateEndpoints/privateDnsZoneGroups@2023-11-01' = if (useSelfHostedInngest) {
  parent: redisPrivateEndpoint
  name: 'default'
  properties: {
    privateDnsZoneConfigs: [
      {
        name: 'redis'
        properties: {
          privateDnsZoneId: redisPrivateDnsZone.id
        }
      }
    ]
  }
  dependsOn: [
    redisPrivateDnsZoneLink
  ]
}

// ---------------------------------------------------------------------------
// Azure Blob Storage (Envelope-encrypted ciphertext documents + Defender)
// ---------------------------------------------------------------------------

resource storage 'Microsoft.Storage/storageAccounts@2023-05-01' = {
  name: safeStorageName
  location: location
  tags: tags
  sku: {
    name: storageSkuName
  }
  kind: 'StorageV2'
  properties: {
    allowBlobPublicAccess: false
    allowSharedKeyAccess: !useStorageManagedIdentity
    allowCrossTenantReplication: false
    defaultToOAuthAuthentication: true
    minimumTlsVersion: 'TLS1_2'
    supportsHttpsTrafficOnly: true
    publicNetworkAccess: enableStoragePrivateEndpoint ? 'Disabled' : 'Enabled'
    networkAcls: {
      defaultAction: 'Deny'
      bypass: 'AzureServices'
      virtualNetworkRules: [
        {
          id: appsSubnetId
          action: 'Allow'
        }
      ]
      ipRules: [
        for range in storageAllowedIpRanges: {
          value: range
          action: 'Allow'
        }
      ]
    }
  }
}

resource blobServices 'Microsoft.Storage/storageAccounts/blobServices@2023-05-01' = {
  parent: storage
  name: 'default'
  properties: {
    deleteRetentionPolicy: {
      enabled: true
      days: blobSoftDeleteRetentionDays
    }
    containerDeleteRetentionPolicy: {
      enabled: true
      days: blobSoftDeleteRetentionDays
    }
  }
}

resource documentsContainer 'Microsoft.Storage/storageAccounts/blobServices/containers@2023-05-01' = {
  parent: blobServices
  name: documentsContainerName
  properties: {
    publicAccess: 'None'
  }
}

resource blobPrivateDnsZone 'Microsoft.Network/privateDnsZones@2020-06-01' = if (enableStoragePrivateEndpoint) {
  name: blobPrivateDnsZoneName
  location: 'global'
  tags: tags
}

resource blobPrivateDnsZoneLink 'Microsoft.Network/privateDnsZones/virtualNetworkLinks@2020-06-01' = if (enableStoragePrivateEndpoint) {
  parent: blobPrivateDnsZone
  name: '${namePrefix}-blob-vnet-link'
  location: 'global'
  properties: {
    registrationEnabled: false
    virtualNetwork: {
      id: vnet.id
    }
  }
}

resource blobPrivateEndpoint 'Microsoft.Network/privateEndpoints@2023-11-01' = if (enableStoragePrivateEndpoint) {
  name: '${namePrefix}-blob-pe'
  location: location
  tags: tags
  properties: {
    subnet: {
      id: privateEndpointsSubnetId
    }
    privateLinkServiceConnections: [
      {
        name: '${namePrefix}-blob'
        properties: {
          privateLinkServiceId: storage.id
          groupIds: [
            'blob'
          ]
        }
      }
    ]
  }
}

resource blobPrivateDnsZoneGroup 'Microsoft.Network/privateEndpoints/privateDnsZoneGroups@2023-11-01' = if (enableStoragePrivateEndpoint) {
  parent: blobPrivateEndpoint
  name: 'default'
  properties: {
    privateDnsZoneConfigs: [
      {
        name: 'blob'
        properties: {
          privateDnsZoneId: blobPrivateDnsZone.id
        }
      }
    ]
  }
  dependsOn: [
    blobPrivateDnsZoneLink
  ]
}

resource defenderForStorage 'Microsoft.Security/defenderForStorageSettings@2025-06-01' = if (enableDefenderForStorage) {
  name: 'current'
  scope: storage
  properties: {
    isEnabled: true
    overrideSubscriptionLevelSettings: true
    malwareScanning: {
      onUpload: {
        isEnabled: true
        capGBPerMonth: defenderScanningCapGBPerMonth
      }
    }
    sensitiveDataDiscovery: {
      isEnabled: false
    }
  }
}

// ---------------------------------------------------------------------------
// Diagnostic Settings
// ---------------------------------------------------------------------------

resource postgresDiagnostics 'Microsoft.Insights/diagnosticSettings@2021-05-01-preview' = if (enableDiagnosticSettings) {
  name: '${namePrefix}-pg-diag'
  scope: postgres
  properties: {
    workspaceId: logAnalytics.id
    logs: [
      {
        categoryGroup: 'allLogs'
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

resource blobDiagnostics 'Microsoft.Insights/diagnosticSettings@2021-05-01-preview' = if (enableDiagnosticSettings) {
  name: '${namePrefix}-blob-diag'
  scope: blobServices
  properties: {
    workspaceId: logAnalytics.id
    logs: [
      {
        category: 'StorageRead'
        enabled: true
      }
      {
        category: 'StorageWrite'
        enabled: true
      }
      {
        category: 'StorageDelete'
        enabled: true
      }
    ]
    metrics: [
      {
        category: 'Transaction'
        enabled: true
      }
    ]
  }
}

resource redisDiagnostics 'Microsoft.Insights/diagnosticSettings@2021-05-01-preview' = if (enableDiagnosticSettings && useSelfHostedInngest) {
  name: '${namePrefix}-redis-diag'
  scope: redis
  properties: {
    workspaceId: logAnalytics.id
    metrics: [
      {
        category: 'AllMetrics'
        enabled: true
      }
    ]
  }
}

// ---------------------------------------------------------------------------
// Least-Privilege Managed Identities (Storage & ACR Pull)
// ---------------------------------------------------------------------------

resource storageIdentity 'Microsoft.ManagedIdentity/userAssignedIdentities@2023-01-31' = if (useStorageManagedIdentity) {
  name: '${namePrefix}-storage-mi'
  location: location
  tags: tags
}

resource storageCustomRole 'Microsoft.Authorization/roleDefinitions@2022-04-01' = if (useStorageManagedIdentity && useCustomStorageRole) {
  name: guid(resourceGroup().id, storageName, documentsContainerName, 'custom-blob-data-role')
  properties: {
    roleName: 'Recruvault Documents Blob Data (${environmentName}-${uniqueSuffix})'
    description: 'Least-privilege data-plane-only role for Recruvault documents container (zero ARM control-plane actions).'
    type: 'CustomRole'
    permissions: [
      {
        actions: []
        notActions: []
        dataActions: [
          'Microsoft.Storage/storageAccounts/blobServices/containers/blobs/read'
          'Microsoft.Storage/storageAccounts/blobServices/containers/blobs/write'
          'Microsoft.Storage/storageAccounts/blobServices/containers/blobs/delete'
          'Microsoft.Storage/storageAccounts/blobServices/containers/blobs/add/action'
        ]
        notDataActions: []
      }
    ]
    assignableScopes: [
      resourceGroup().id
    ]
  }
}

resource storageCustomRoleAssignment 'Microsoft.Authorization/roleAssignments@2022-04-01' = if (useStorageManagedIdentity && useCustomStorageRole) {
  name: guid(resourceGroup().id, storageName, documentsContainerName, 'custom-blob-data-assignment')
  scope: documentsContainer
  properties: {
    principalId: storageIdentity!.properties.principalId
    principalType: 'ServicePrincipal'
    roleDefinitionId: storageCustomRole.id
  }
}

resource storageBlobRoleAssignment 'Microsoft.Authorization/roleAssignments@2022-04-01' = if (useStorageManagedIdentity && !useCustomStorageRole) {
  name: guid(resourceGroup().id, storageName, documentsContainerName, 'blob-contributor')
  scope: documentsContainer
  properties: {
    principalId: storageIdentity!.properties.principalId
    principalType: 'ServicePrincipal'
    roleDefinitionId: storageBlobDataContributorRoleId
  }
}

resource existingAcr 'Microsoft.ContainerRegistry/registries@2023-07-01' existing = if (useAcrManagedIdentity) {
  name: useAcrManagedIdentity ? acrName : 'unused'
}

resource acrPullIdentity 'Microsoft.ManagedIdentity/userAssignedIdentities@2023-01-31' = if (useAcrManagedIdentity) {
  name: '${namePrefix}-acr-pull'
  location: location
  tags: tags
}

resource acrPullAssignment 'Microsoft.Authorization/roleAssignments@2022-04-01' = if (useAcrManagedIdentity) {
  name: guid(resourceGroup().id, acrName, 'recruvault-acr-pull')
  scope: existingAcr
  properties: {
    principalId: acrPullIdentity!.properties.principalId
    principalType: 'ServicePrincipal'
    roleDefinitionId: acrPullRoleDefinitionId
  }
}

// ---------------------------------------------------------------------------
// Connection Strings & Derived App Configuration
// ---------------------------------------------------------------------------

var databaseUrl = 'postgres://${uriComponent(postgresAdminUser)}:${uriComponent(postgresAdminPassword)}@${postgres.properties.fullyQualifiedDomainName}:5432/${postgresDatabaseName}?sslmode=require'
var inngestDatabaseUrl = 'postgres://${uriComponent(postgresAdminUser)}:${uriComponent(postgresAdminPassword)}@${postgres.properties.fullyQualifiedDomainName}:5432/${inngestDatabaseName}?sslmode=require'
var redisUrl = useSelfHostedInngest ? 'rediss://:${uriComponent(redisDatabase!.listKeys().primaryKey)}@${redis!.properties.hostName}:10000' : ''

var storageConnectionString = !useStorageManagedIdentity
  ? 'DefaultEndpointsProtocol=https;AccountName=${storage.name};AccountKey=${storage.listKeys().keys[0].value};EndpointSuffix=${environment().suffixes.storage}'
  : ''

var defaultWebFqdn = '${namePrefix}-web.${containerEnvironment.properties.defaultDomain}'
var effectiveAppUrl = !empty(appUrl) ? appUrl : 'https://${defaultWebFqdn}'
var effectiveTrustedDomains = !empty(trustedDomains) ? trustedDomains : defaultWebFqdn

var registries = useAcrManagedIdentity
  ? [
      {
        server: existingAcr!.properties.loginServer
        identity: acrPullIdentity!.id
      }
    ]
  : useRegistryPassword
    ? [
        {
          server: registryServer
          username: registryUsername
          passwordSecretRef: 'registry-password'
        }
      ]
    : []

var webUserAssignedIdentities = union(
  useStorageManagedIdentity ? { '${storageIdentity!.id}': {} } : {},
  useAcrManagedIdentity ? { '${acrPullIdentity!.id}': {} } : {}
)

var migrateUserAssignedIdentities = useAcrManagedIdentity ? { '${acrPullIdentity!.id}': {} } : {}

// ---------------------------------------------------------------------------
// Container App: ClamAV Daemon (Internal TCP 3310 zINSTREAM)
// ---------------------------------------------------------------------------

resource clamavApp 'Microsoft.App/containerApps@2024-03-01' = {
  name: '${namePrefix}-clamav'
  location: location
  tags: tags
  properties: {
    managedEnvironmentId: containerEnvironment.id
    workloadProfileName: 'Consumption'
    configuration: {
      activeRevisionsMode: 'Single'
      ingress: {
        external: false
        targetPort: 3310
        exposedPort: 3310
        transport: 'tcp'
      }
    }
    template: {
      containers: [
        {
          name: 'clamav'
          image: clamavImage
          resources: {
            cpu: json(clamavCpu)
            memory: clamavMemory
          }
          probes: [
            {
              type: 'Startup'
              tcpSocket: {
                port: 3310
              }
              initialDelaySeconds: 30
              periodSeconds: 15
              failureThreshold: 20
              timeoutSeconds: 5
            }
            {
              type: 'Liveness'
              tcpSocket: {
                port: 3310
              }
              periodSeconds: 30
              failureThreshold: 5
              timeoutSeconds: 5
            }
          ]
        }
      ]
      scale: {
        minReplicas: 1
        maxReplicas: 2
      }
    }
  }
}

// ---------------------------------------------------------------------------
// Container Apps Job: Database Migrations + AGSVA Reference Seed
// ---------------------------------------------------------------------------

resource migrateJob 'Microsoft.App/jobs@2024-03-01' = {
  name: '${namePrefix}-migrate'
  location: location
  tags: tags
  identity: useAcrManagedIdentity
    ? {
        type: 'UserAssigned'
        userAssignedIdentities: migrateUserAssignedIdentities
      }
    : {
        type: 'None'
      }
  properties: {
    environmentId: containerEnvironment.id
    workloadProfileName: 'Consumption'
    configuration: {
      triggerType: 'Manual'
      replicaTimeout: 600
      replicaRetryLimit: 1
      registries: registries
      secrets: concat(
        [
          {
            name: 'database-url'
            value: databaseUrl
          }
        ],
        useRegistryPassword
          ? [
              {
                name: 'registry-password'
                value: registryPassword
              }
            ]
          : []
      )
    }
    template: {
      containers: [
        {
          name: 'migrate'
          image: migrateImage
          resources: {
            cpu: json('0.5')
            memory: '1Gi'
          }
          env: [
            {
              name: 'DATABASE_URL'
              secretRef: 'database-url'
            }
          ]
        }
      ]
    }
  }
  dependsOn: [
    postgresDatabase
    acrPullAssignment
  ]
}

// ---------------------------------------------------------------------------
// Container App: Web (Next.js 16 Standalone + API v1 + MCP + BetterAuth)
// ---------------------------------------------------------------------------

var webSecrets = concat(
  [
    {
      name: 'database-url'
      value: databaseUrl
    }
    {
      name: 'better-auth-secret'
      value: betterAuthSecret
    }
    {
      name: 'local-kek'
      value: localKek
    }
    {
      name: 'inngest-event-key'
      value: inngestEventKey
    }
    {
      name: 'inngest-signing-key'
      value: inngestSigningKey
    }
  ],
  !empty(linkSessionSecret)
    ? [
        {
          name: 'link-session-secret'
          value: linkSessionSecret
        }
      ]
    : [],
  !empty(bootstrapToken)
    ? [
        {
          name: 'bootstrap-token'
          value: bootstrapToken
        }
      ]
    : [],
  !useStorageManagedIdentity
    ? [
        {
          name: 'storage-connection-string'
          value: storageConnectionString
        }
      ]
    : [],
  emailProvider == 'acs' && !empty(azureCommunicationConnectionString)
    ? [
        {
          name: 'acs-connection-string'
          value: azureCommunicationConnectionString
        }
      ]
    : [],
  emailProvider == 'smtp' && !empty(smtpPass)
    ? [
        {
          name: 'smtp-pass'
          value: smtpPass
        }
      ]
    : [],
  emailProvider == 'resend' && !empty(resendApiKey)
    ? [
        {
          name: 'resend-api-key'
          value: resendApiKey
        }
      ]
    : [],
  emailProvider == 'resend' && !empty(resendWebhookSecret)
    ? [
        {
          name: 'resend-webhook-secret'
          value: resendWebhookSecret
        }
      ]
    : [],
  useRegistryPassword
    ? [
        {
          name: 'registry-password'
          value: registryPassword
        }
      ]
    : []
)

var webEnv = concat(
  [
    { name: 'NODE_ENV', value: 'production' }
    { name: 'APP_URL', value: effectiveAppUrl }
    { name: 'TRUSTED_DOMAINS', value: effectiveTrustedDomains }
    { name: 'API_CORS_ORIGINS', value: apiCorsOrigins }
    { name: 'TRUSTED_PROXY_HOPS', value: string(trustedProxyHops) }
    { name: 'ALLOW_RECRUITER_SIGNUP', value: allowRecruiterSignup ? 'true' : 'false' }
    { name: 'DATABASE_URL', secretRef: 'database-url' }
    { name: 'BETTER_AUTH_SECRET', secretRef: 'better-auth-secret' }
    { name: 'LOCAL_KEK', secretRef: 'local-kek' }
    { name: 'STORAGE_PROVIDER', value: 'azure-blob' }
    { name: 'AZURE_STORAGE_CONTAINER_NAME', value: documentsContainerName }
    { name: 'AZURE_STORAGE_DELETE_ALL_VERSIONS', value: 'true' }
    { name: 'CLAMAV_HOST', value: '${namePrefix}-clamav' }
    { name: 'CLAMAV_PORT', value: '3310' }
    { name: 'EMAIL_PROVIDER', value: emailProvider }
    { name: 'EMAIL_FROM', value: emailFrom }
    { name: 'SHARED_SENDING_DOMAIN', value: sharedSendingDomain }
    { name: 'INNGEST_EVENT_KEY', secretRef: 'inngest-event-key' }
    { name: 'INNGEST_SIGNING_KEY', secretRef: 'inngest-signing-key' }
    { name: 'LOG_LEVEL', value: logLevel }
    { name: 'APPLICATIONINSIGHTS_CONNECTION_STRING', value: appInsights.properties.ConnectionString }
  ],
  useStorageManagedIdentity
    ? [
        { name: 'AZURE_STORAGE_ACCOUNT_URL', value: storage.properties.primaryEndpoints.blob }
        { name: 'AZURE_CLIENT_ID', value: storageIdentity!.properties.clientId }
      ]
    : [
        { name: 'AZURE_STORAGE_CONNECTION_STRING', secretRef: 'storage-connection-string' }
      ],
  useSelfHostedInngest
    ? [
        { name: 'INNGEST_BASE_URL', value: 'http://${namePrefix}-inngest:8288' }
      ]
    : [],
  !empty(linkSessionSecret)
    ? [
        { name: 'LINK_SESSION_SECRET', secretRef: 'link-session-secret' }
      ]
    : [],
  !empty(bootstrapToken)
    ? [
        { name: 'BOOTSTRAP_TOKEN', secretRef: 'bootstrap-token' }
      ]
    : [],
  emailProvider == 'acs'
    ? concat(
        [{ name: 'ACS_SENDER_ADDRESS', value: emailFrom }],
        !empty(azureCommunicationConnectionString)
          ? [{ name: 'AZURE_COMMUNICATION_CONNECTION_STRING', secretRef: 'acs-connection-string' }]
          : [{ name: 'AZURE_COMMUNICATION_ENDPOINT', value: azureCommunicationEndpoint }]
      )
    : [],
  emailProvider == 'smtp'
    ? concat(
        [
          { name: 'SMTP_HOST', value: smtpHost }
          { name: 'SMTP_PORT', value: string(smtpPort) }
          { name: 'SMTP_SECURE', value: smtpSecure ? 'true' : 'false' }
        ],
        !empty(smtpUser) ? [{ name: 'SMTP_USER', value: smtpUser }] : [],
        !empty(smtpPass) ? [{ name: 'SMTP_PASS', secretRef: 'smtp-pass' }] : []
      )
    : [],
  emailProvider == 'resend'
    ? concat(
        [
          { name: 'RESEND_FROM_EMAIL', value: emailFrom }
          { name: 'RESEND_API_KEY', secretRef: 'resend-api-key' }
        ],
        !empty(resendWebhookSecret) ? [{ name: 'RESEND_WEBHOOK_SECRET', secretRef: 'resend-webhook-secret' }] : []
      )
    : [],
  !empty(sentryDsn) ? [{ name: 'SENTRY_DSN', value: sentryDsn }] : []
)

resource webApp 'Microsoft.App/containerApps@2024-03-01' = {
  name: '${namePrefix}-web'
  location: location
  tags: tags
  identity: !empty(webUserAssignedIdentities)
    ? {
        type: 'SystemAssigned,UserAssigned'
        userAssignedIdentities: webUserAssignedIdentities
      }
    : {
        type: 'SystemAssigned'
      }
  properties: {
    managedEnvironmentId: containerEnvironment.id
    workloadProfileName: 'Consumption'
    configuration: {
      activeRevisionsMode: 'Single'
      ingress: {
        external: !internalIngressOnly
        targetPort: 3000
        allowInsecure: false
        transport: 'http'
      }
      registries: registries
      secrets: webSecrets
    }
    template: {
      containers: [
        {
          name: 'web'
          image: image
          resources: {
            cpu: json(webCpu)
            memory: webMemory
          }
          env: webEnv
          probes: [
            {
              type: 'Startup'
              httpGet: {
                path: '/api/live'
                port: 3000
              }
              initialDelaySeconds: 5
              periodSeconds: 10
              failureThreshold: 30
              timeoutSeconds: 5
            }
            {
              type: 'Liveness'
              httpGet: {
                path: '/api/live'
                port: 3000
              }
              periodSeconds: 30
              failureThreshold: 3
              timeoutSeconds: 5
            }
            {
              type: 'Readiness'
              httpGet: {
                path: '/api/health'
                port: 3000
              }
              periodSeconds: 15
              failureThreshold: 4
              timeoutSeconds: 5
            }
          ]
        }
      ]
      scale: {
        minReplicas: webMinReplicas
        maxReplicas: webMaxReplicas
        rules: [
          {
            name: 'http-concurrency'
            http: {
              metadata: {
                concurrentRequests: '50'
              }
            }
          }
        ]
      }
    }
  }
  dependsOn: [
    postgresDatabase
    documentsContainer
    storageBlobRoleAssignment
    storageCustomRoleAssignment
    acrPullAssignment
    clamavApp
  ]
}

// ---------------------------------------------------------------------------
// Container App: Self-Hosted Inngest Server (Internal, Durable PG + Redis)
// ---------------------------------------------------------------------------

resource inngestApp 'Microsoft.App/containerApps@2024-03-01' = if (useSelfHostedInngest) {
  name: '${namePrefix}-inngest'
  location: location
  tags: tags
  properties: {
    managedEnvironmentId: containerEnvironment.id
    workloadProfileName: 'Consumption'
    configuration: {
      activeRevisionsMode: 'Single'
      ingress: {
        external: false
        targetPort: 8288
        transport: 'http'
        allowInsecure: true
      }
      secrets: [
        {
          name: 'inngest-event-key'
          value: inngestEventKey
        }
        {
          name: 'inngest-signing-key'
          value: inngestSigningKey
        }
        {
          name: 'inngest-postgres-uri'
          value: inngestDatabaseUrl
        }
        {
          name: 'inngest-redis-uri'
          value: redisUrl
        }
      ]
    }
    template: {
      containers: [
        {
          name: 'inngest'
          image: inngestImage
          command: [
            'inngest'
            'start'
            '--no-ui'
            '--host'
            '0.0.0.0'
            '--port'
            '8288'
            '--sdk-url'
            'https://${webApp.properties.configuration.ingress.fqdn}/api/inngest'
          ]
          resources: {
            cpu: json(inngestCpu)
            memory: inngestMemory
          }
          env: [
            { name: 'INNGEST_EVENT_KEY', secretRef: 'inngest-event-key' }
            { name: 'INNGEST_SIGNING_KEY', secretRef: 'inngest-signing-key' }
            { name: 'INNGEST_POSTGRES_URI', secretRef: 'inngest-postgres-uri' }
            { name: 'INNGEST_REDIS_URI', secretRef: 'inngest-redis-uri' }
          ]
          probes: [
            {
              type: 'Startup'
              tcpSocket: {
                port: 8288
              }
              initialDelaySeconds: 5
              periodSeconds: 10
              failureThreshold: 18
            }
            {
              type: 'Liveness'
              tcpSocket: {
                port: 8288
              }
              periodSeconds: 30
              failureThreshold: 3
            }
          ]
        }
      ]
      scale: {
        minReplicas: 1
        maxReplicas: 1
      }
    }
  }
  dependsOn: [
    inngestPostgresDatabase
    redisPrivateDnsZoneGroup
  ]
}

// ---------------------------------------------------------------------------
// Outputs
// ---------------------------------------------------------------------------

output appUrl string = effectiveAppUrl
output webFqdn string = webApp.properties.configuration.ingress.fqdn
output webAppName string = webApp.name
output webPrincipalId string = webApp.identity.principalId
output migrateJobName string = migrateJob.name
output clamavAppName string = clamavApp.name
output inngestAppName string = useSelfHostedInngest ? inngestApp!.name : ''
output containerEnvironmentName string = containerEnvironment.name
output postgresServerName string = postgres.name
output postgresFqdn string = postgres.properties.fullyQualifiedDomainName
output redisName string = useSelfHostedInngest ? redis!.name : ''
output storageAccountName string = storage.name
output storageBlobEndpoint string = storage.properties.primaryEndpoints.blob
output storageContainerName string = documentsContainerName
output storageManagedIdentityClientId string = useStorageManagedIdentity ? storageIdentity!.properties.clientId : ''
output acrPullIdentityPrincipalId string = useAcrManagedIdentity ? acrPullIdentity!.properties.principalId : ''
output logAnalyticsWorkspaceName string = logAnalytics.name
output logAnalyticsCustomerId string = logAnalytics.properties.customerId
output appInsightsName string = appInsights.name
output vnetName string = vnet.name
