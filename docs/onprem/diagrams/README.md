# Recruvault On-Premises — Architecture Diagrams

Editable draw.io sources and pre-exported SVG / 2x PNG diagrams for on-premises enterprise deployments, styled in the Kelpie documentation brand palette (`#0f172a` deep operational navy, `#1d4ed8` action blue, `#b45309` warm amber accent, `#f1f5f9` cool slate).

## Figures

| Page | Diagram | Exported PNG (2x) | Exported SVG |
|---|---|---|---|
| 1 | Red Hat Enterprise Linux 9 (Rootless Podman Quadlet + UBI 9) | [01-rhel-podman-quadlet.png](export/01-rhel-podman-quadlet.png) | [01-rhel-podman-quadlet.svg](export/01-rhel-podman-quadlet.svg) |
| 2 | VMware Tanzu (TKG / vSphere with Tanzu / TAP + Project Contour) | [02-vmware-tanzu-topology.png](export/02-vmware-tanzu-topology.png) | [02-vmware-tanzu-topology.svg](export/02-vmware-tanzu-topology.svg) |

## Regenerating

```bash
./docs/onprem/diagrams/export.sh
```
