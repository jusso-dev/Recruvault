# Recruvault on Microsoft Azure — Architecture Diagrams

Editable draw.io diagram sources and pre-exported SVG / 2x PNG figures for Recruvault on Microsoft Azure Container Apps, styled in the Kelpie documentation brand palette (`#0f172a` deep operational navy, `#1d4ed8` action blue, `#b45309` warm amber accent, `#f1f5f9` cool slate).

All diagrams use **official Microsoft Azure architecture icons** from draw.io's built-in Azure 2 library (`img/lib/azure2/...`). Open `recruvault-azure.drawio` in [draw.io Desktop](https://www.drawio.com/) or [app.diagrams.net](https://app.diagrams.net/) to customise labels or layouts for agency architecture packs.

## Figures

| Page | Diagram | Exported PNG (2x) | Exported SVG |
|---|---|---|---|
| 1 | Logical architecture | [01-logical-architecture.png](export/01-logical-architecture.png) | [01-logical-architecture.svg](export/01-logical-architecture.svg) |
| 2 | Network topology & VNet data flows | [02-network-data-flows.png](export/02-network-data-flows.png) | [02-network-data-flows.svg](export/02-network-data-flows.svg) |
| 3 | Identity, Managed Identities & key separation | [03-identity-access.png](export/03-identity-access.png) | [03-identity-access.svg](export/03-identity-access.svg) |
| 4 | High-assurance / PROTECTED target topology | [04-protected-network.png](export/04-protected-network.png) | [04-protected-network.svg](export/04-protected-network.svg) |
| 5 | BuildKit image build, Bicep IaC & upgrade pipeline | [05-deployment-pipeline.png](export/05-deployment-pipeline.png) | [05-deployment-pipeline.svg](export/05-deployment-pipeline.svg) |
| 6 | Document security, envelope encryption & crypto-shredding | [06-security-controls.png](export/06-security-controls.png) | [06-security-controls.svg](export/06-security-controls.svg) |
| 7 | STRIDE threat model & trust boundaries | [07-threat-model.png](export/07-threat-model.png) | [07-threat-model.svg](export/07-threat-model.svg) |

## Regenerating

```bash
# macOS / Linux
./docs/azure/diagrams/export.sh
```

```powershell
# Windows (PowerShell 7)
pwsh -File docs/azure/diagrams/export.ps1
```
