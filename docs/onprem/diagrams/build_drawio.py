#!/usr/bin/env python3
"""Generates docs/onprem/diagrams/recruvault-onprem.drawio: the Recruvault on-premises
deployment diagrams for Red Hat Enterprise Linux (RHEL 9 Podman Quadlet + UBI 9) and
VMware Tanzu (TKG / vSphere with Tanzu / TAP + Project Contour + Harbor).

Styled in the Kelpie documentation brand palette (#0f172a, #1d4ed8, #b45309, #f1f5f9).
Uses draw.io built-in icon libraries (Kubernetes, Docker/Containers, and Azure2 generic icons).
"""
import os
from html import escape
from xml.sax.saxutils import quoteattr

HERE = os.path.dirname(os.path.abspath(__file__))
OUT = os.path.join(HERE, "recruvault-onprem.drawio")

INK, MUTED, BRAND, BRAND_DEEP = "#0f172a", "#475569", "#1d4ed8", "#1e3a8a"
AMBER, PAPER, TINT, TINT_AMBER, RULE = "#b45309", "#f1f5f9", "#eff6ff", "#fffbeb", "#cbd5e1"
SYNC, ASYNC, DATA, TELE, OK, SEC, WARN = BRAND, AMBER, "#0f766e", "#475569", "#15803d", "#6d28d9", "#b91c1c"
FONT = "Helvetica"

Z_EDGE = ("#ffffff", "#94a3b8")
Z_RHEL = ("#fef2f2", "#dc2626")
Z_TANZU = ("#eff6ff", "#1d4ed8")
Z_NET = ("#f8fafc", "#64748b")
Z_SVC = ("#fffbeb", "#d97706")
Z_NS = ("#ffffff", "#60a5fa")

AZ = "img/lib/azure2/"
ICON = {
    "users": AZ + "identity/Users.svg",
    "browser": AZ + "general/Browser.svg",
    "container": AZ + "containers/Container_Instances.svg",
    "k8s": AZ + "containers/Kubernetes_Services.svg",
    "acr": AZ + "containers/Container_Registries.svg",
    "postgres": AZ + "databases/Azure_Database_PostgreSQL_Server.svg",
    "redis": AZ + "databases/Azure_Managed_Redis.svg",
    "storage": AZ + "storage/Storage_Accounts.svg",
    "defender": AZ + "security/Azure_Defender.svg",
    "keys": AZ + "security/Keys.svg",
    "firewall": AZ + "networking/Firewalls.svg",
    "waf": AZ + "networking/Web_Application_Firewall_Policies_WAF.svg",
    "acs": AZ + "other/Azure_Communication_Services.svg",
    "sentinel": AZ + "security/Azure_Sentinel.svg",
    "worker": AZ + "other/Worker_Container_App.svg",
    "server": AZ + "compute/Virtual_Machine.svg",
    "nsg": AZ + "networking/Network_Security_Groups.svg",
    "devops": AZ + "devops/Azure_DevOps.svg",
}


def icon_style(key):
    return f"image;aspect=fixed;html=1;image={ICON[key]};"


def esc(s):
    return escape(s, quote=False)


class Page:
    def __init__(self, pid, name, w, h):
        self.pid, self.name, self.w, self.h = pid, name, w, h
        self.cells, self.n = [], 0

    def _id(self):
        self.n += 1
        return f"{self.pid}-{self.n:03d}"

    def vertex(self, x, y, w, h, value, style, parent="1"):
        cid = self._id()
        self.cells.append(
            f'<mxCell id="{cid}" value={quoteattr(value)} style={quoteattr(style)} vertex="1" parent="{parent}">'
            f'<mxGeometry x="{x:g}" y="{y:g}" width="{w:g}" height="{h:g}" as="geometry"/></mxCell>'
        )
        return cid

    def edge(self, src, tgt, value="", style="", points=(), pos=0.0, off=(0, 0), parent="1"):
        cid = self._id()
        pts = "".join(f'<mxPoint x="{x:g}" y="{y:g}"/>' for x, y in points)
        arr = f'<Array as="points">{pts}</Array>' if points else ""
        offset = f'<mxPoint x="{off[0]:g}" y="{off[1]:g}" as="offset"/>' if off != (0, 0) else ""
        self.cells.append(
            f'<mxCell id="{cid}" value={quoteattr(value)} style={quoteattr(style)} edge="1" parent="{parent}" '
            f'source="{src}" target="{tgt}"><mxGeometry x="{pos:g}" relative="1" as="geometry">{arr}{offset}'
            f"</mxGeometry></mxCell>"
        )
        return cid

    def xml(self):
        return (
            f'<diagram id="{self.pid}" name={quoteattr(self.name)}>'
            f'<mxGraphModel dx="0" dy="0" grid="1" gridSize="10" guides="1" tooltips="1" connect="1" arrows="1" '
            f'fold="1" page="1" pageScale="1" pageWidth="{self.w}" pageHeight="{self.h}" background="#ffffff" '
            f'math="0" shadow="0"><root><mxCell id="0"/><mxCell id="1" parent="0"/>'
            + "".join(self.cells)
            + "</root></mxGraphModel></diagram>"
        )

    def title(self, text, sub):
        self.vertex(0, 0, self.w, 6, "", f"shape=rectangle;fillColor={INK};strokeColor=none;")
        self.vertex(int(self.w * 0.65), 0, int(self.w * 0.25), 6, "", f"shape=rectangle;fillColor={BRAND};strokeColor=none;")
        self.vertex(int(self.w * 0.90), 0, self.w - int(self.w * 0.90), 6, "", f"shape=rectangle;fillColor={AMBER};strokeColor=none;")
        self.vertex(20, 14, self.w - 40, 28, f"<b>{esc(text)}</b>",
                    f"text;html=1;align=left;verticalAlign=middle;fontFamily={FONT};fontSize=21;fontColor={INK};")
        self.vertex(20, 42, self.w - 40, 20, esc(sub),
                    f"text;html=1;align=left;verticalAlign=middle;fontFamily={FONT};fontSize=12.5;fontColor={MUTED};")

    def zone(self, x, y, w, h, title, sub="", colours=Z_NET, dashed=False, title_colour=INK, fs=13.5, icon=None):
        fill, stroke = colours
        pad_left = 44 if icon else 12
        value = f"<b>{esc(title)}</b>" + (
            f'<br><font style="font-size:{fs - 2.5:g}px" color="{MUTED}">{esc(sub)}</font>' if sub else ""
        )
        style = (
            f"rounded=1;absoluteArcSize=1;arcSize=14;html=1;whiteSpace=wrap;fillColor={fill};strokeColor={stroke};"
            f"strokeWidth=1.5;align=left;verticalAlign=top;spacingLeft={pad_left};spacingTop=6;fontFamily={FONT};"
            f"fontSize={fs};fontColor={title_colour};" + ("dashed=1;dashPattern=8 4;" if dashed else "")
        )
        cid = self.vertex(x, y, w, h, value, style)
        if icon:
            self.vertex(x + 10, y + 8, 28, 28, "", icon_style(icon))
        return cid

    def card(self, x, y, w, h, icon, title, lines=(), fill="#ffffff", stroke=RULE, dashed=False, isz=38, fs=12.5, title_colour=INK):
        value = f'<font color="{title_colour}"><b>{esc(title)}</b></font>' + "".join(
            f'<br><font color="{MUTED}" style="font-size:{fs - 1.5:g}px">{esc(line)}</font>' for line in lines
        )
        style = (
            f"rounded=1;absoluteArcSize=1;arcSize=10;html=1;whiteSpace=wrap;fillColor={fill};strokeColor={stroke};"
            f"strokeWidth=1.25;align=left;verticalAlign=middle;spacingLeft={(isz + 16) if icon else 10};spacingRight=8;"
            f"fontFamily={FONT};fontSize={fs};fontColor={INK};" + ("dashed=1;dashPattern=6 4;" if dashed else "")
        )
        cid = self.vertex(x, y, w, h, value, style)
        if icon:
            self.vertex(x + 10, y + (h - isz) / 2, isz, isz, "", icon_style(icon))
        return cid

    def box(self, x, y, w, h, value, fill=PAPER, stroke=RULE, fs=12):
        return self.vertex(
            x, y, w, h, value,
            f"rounded=1;absoluteArcSize=1;arcSize=10;html=1;whiteSpace=wrap;fillColor={fill};"
            f"strokeColor={stroke};strokeWidth=1.2;align=left;verticalAlign=top;spacing=8;fontFamily={FONT};"
            f"fontSize={fs};fontColor={INK};",
        )

    def badge(self, x, y, label, colour=BRAND, d=22, fs=11):
        return self.vertex(
            x, y, d, d, f"<b>{esc(label)}</b>",
            f"ellipse;html=1;fillColor={colour};strokeColor=#ffffff;strokeWidth=1.5;fontColor=#ffffff;"
            f"fontFamily={FONT};fontSize={fs};align=center;verticalAlign=middle;",
        )

    def flow(self, src, tgt, colour=SYNC, kind="solid", exit=None, entry=None, points=(), width=2, both=False):
        style = (
            f"html=1;rounded=1;edgeStyle=orthogonalEdgeStyle;strokeColor={colour};strokeWidth={width};"
            f"endArrow=block;endFill=1;endSize=7;"
        )
        if both:
            style += "startArrow=block;startFill=1;startSize=7;"
        if kind == "dashed":
            style += "dashed=1;dashPattern=8 5;"
        if exit:
            style += f"exitX={exit[0]:g};exitY={exit[1]:g};exitDx=0;exitDy=0;exitPerimeter=0;"
        if entry:
            style += f"entryX={entry[0]:g};entryY={entry[1]:g};entryDx=0;entryDy=0;entryPerimeter=0;"
        return self.edge(src, tgt, "", style, points=points)

    def legend_flows(self, y, h, items):
        self.box(20, y, self.w - 40, h, f'<font color="{INK}"><b>Numbered flows</b></font>', fill="#ffffff", stroke=RULE, fs=12.5)
        half = (len(items) + 1) // 2
        col_w = (self.w - 80) // 2
        row_step = max(26, int((h - 40) / max(half, 1)))
        for idx, (num, colour, text) in enumerate(items):
            col = 0 if idx < half else 1
            row = idx if idx < half else idx - half
            bx = 34 + col * (col_w + 16)
            by = y + 32 + row * row_step
            badge_y = by + max(0, (row_step - 22) // 2)
            self.badge(bx, badge_y, str(num), colour=colour, d=22, fs=10.5)
            self.vertex(
                bx + 30, by, col_w - 36, row_step, esc(text),
                f"text;html=1;whiteSpace=wrap;align=left;verticalAlign=middle;fontFamily={FONT};fontSize=11.5;fontColor={INK};",
            )


def page_rhel():
    p = Page("rhel", "1 RHEL 9 Podman Quadlet", 1440, 940)
    p.title(
        "Recruvault on-premises: Red Hat Enterprise Linux 9 (Rootless Podman Quadlet + UBI 9)",
        "Zero cloud SaaS dependencies · SELinux enforcing (:Z) · Read-only rootfs · Enterprise PKI TLS · Internal SMTP relay.",
    )

    p.zone(20, 78, 255, 672, "Corporate Network Edge", "TLS 1.2+ & Load Balancer", colours=Z_EDGE)
    users = p.card(34, 146, 227, 86, "users", "Recruiters & Candidates", ("Corporate LAN / VPN / DMZ", "HTTPS 443 -> Reverse Proxy"))
    proxy = p.card(34, 260, 227, 114, "waf", "Caddy / NGINX / HAProxy", ("Enterprise PKI cert & key", "HSTS + X-Forwarded-Proto", "Proxies to 127.0.0.1:3000", "TRUSTED_PROXY_HOPS=1"), stroke=BRAND)
    reg = p.card(34, 404, 227, 102, "acr", "Private OCI Registry", ("Red Hat Quay / Harbor /", "Satellite · Pinned @sha256", "UBI 9 images (air-gap OK)"))
    p.box(
        34, 530, 227, 200,
        f'<font color="{WARN}"><b>RHEL 9 Host Controls</b></font><br>'
        f'<font style="font-size:11.5px" color="{MUTED}">'
        '• SELinux: <b>Enforcing</b> (:Z)<br>'
        '• Rootless user: <b>recruvault</b><br>&nbsp;&nbsp;(loginctl enable-linger)<br>'
        '• firewalld: allow 443 only<br>'
        '• /etc/recruvault/recruvault.env<br>&nbsp;&nbsp;(chmod 600, root/app only)<br>'
        '• systemd journal -> rsyslog'
        '</font>',
        fill="#ffffff", stroke="#fca5a5",
    )

    # Centre: RHEL 9 Host + Rootless Podman Quadlet
    p.zone(300, 78, 792, 672, "RHEL 9 Host · Rootless Podman Quadlet (systemd --user)", "Internal bridge network recruvault-net (10.89.42.0/24) · Only 127.0.0.1:3000 published to localhost", colours=Z_RHEL, icon="server")

    app = p.card(320, 148, 360, 148, "container", "recruvault-app.service (UBI 9)", (
        "Dockerfile.ubi9 (ubi9/nodejs-22-minimal, UID 1001)",
        "ReadOnly=true · DropCapability=ALL · NoNewPrivileges",
        "Tmpfs: /tmp + /app/.next/cache · Enterprise CA mounted",
        "Probes: /api/live (health) & /api/health (readiness)",
    ), stroke=BRAND)
    inngest = p.card(704, 148, 368, 148, "worker", "recruvault-inngest.service", (
        "Self-hosted signed Inngest (inngest start --no-ui)",
        "Internal HTTP 8288 on recruvault-net (not published)",
        "Callbacks to http://recruvault-app:3000/api/inngest",
        "Persistent state in /var/lib/recruvault/inngest:Z",
    ))

    clamav = p.card(320, 326, 360, 126, "defender", "recruvault-clamav.service", (
        "ClamAV clamd (internal TCP 3310 zINSTREAM)",
        "Volume: /var/lib/recruvault/clamav:Z",
        "Supports private CVD mirror for air-gapped sites",
    ), stroke=SEC)
    mig = p.card(704, 326, 368, 126, "devops", "recruvault-migrate.service (Oneshot)", (
        "Type=oneshot · Runs BEFORE recruvault-app starts",
        "Applies drizzle migrations + AGSVA clearance seed",
        "ReadOnly=true · DropCapability=ALL · Exits 0",
    ), stroke=AMBER)

    pg = p.card(320, 482, 360, 134, "postgres", "recruvault-db.service (or Enterprise PG)", (
        "PostgreSQL 17 on /var/lib/recruvault/postgres:Z",
        "Zero host ports published (internal network only)",
        "OR external HA PostgreSQL + DATABASE_SSL_CA_FILE",
    ), stroke=DATA)
    minio = p.card(704, 482, 368, 134, "storage", "recruvault-minio.service (or S3 Appliance)", (
        "MinIO on /var/lib/recruvault/minio:Z (private bucket)",
        "Bucket-scoped app user (never root creds)",
        "OR NetApp StorageGRID / Ceph RGW / Dell ECS",
    ), stroke=OK)

    p.box(
        320, 636, 752, 94,
        f'<font color="{BRAND_DEEP}"><b>OpenShift Container Platform (OCP 4.x) Variant</b></font><br>'
        f'<font style="font-size:11.5px" color="{MUTED}">'
        'The same <b>deploy/onprem/rhel/Dockerfile.ubi9</b> image sets group-0 permissions on /app/.next/cache so it runs unmodified under '
        'OpenShift <b>restricted-v2</b> SCC with arbitrary UIDs. Deploy via <b>kubectl apply -k deploy/onprem/tanzu/openshift</b> (adds OpenShift TLS Route with HSTS).'
        '</font>',
        fill=TINT, stroke="#93c5fd",
    )

    # Right: Enterprise Supporting Services
    p.zone(1116, 78, 304, 672, "Enterprise Data Centre", "Internal on-prem services", colours=Z_SVC)
    smtp = p.card(1132, 148, 272, 118, "acs", "Enterprise SMTP Relay", ("EMAIL_PROVIDER=smtp", "Postfix / Exchange / Proofpoint", "TLS 587 STARTTLS or 465"))
    cvd = p.card(1132, 290, 272, 112, "defender", "Internal ClamAV CVD Mirror", ("Optional air-gap signature server", "cvdupdate / internal HTTP repo"), dashed=True)
    siem = p.card(1132, 426, 272, 112, "sentinel", "Enterprise SIEM & Backup", ("journald -> Splunk / QRadar / Elastic", "pg_dump + .rvbak to off-host vault"))
    vault = p.card(1132, 562, 272, 168, "keys", "Secrets & Key Escrow", (
        "HashiCorp Vault / CyberArk / HSM",
        "Escrow LOCAL_KEK & backup keys",
        "Customer keys held by org owners",
        "Remove BOOTSTRAP_TOKEN post-setup",
    ))

    p.flow(users, proxy, colour=SYNC, exit=(0.5, 1), entry=(0.5, 0))
    p.badge(136, 236, "1", colour=SYNC)
    p.flow(proxy, app, colour=SYNC, exit=(1, 0.5), entry=(0, 0.5), points=[(286, 317), (286, 222)])
    p.badge(275, 258, "2", colour=SYNC)
    p.flow(app, inngest, colour=ASYNC, exit=(1, 0.5), entry=(0, 0.5), both=True)
    p.badge(682, 211, "3", colour=ASYNC)
    p.flow(app, clamav, colour=SEC, exit=(0.5, 1), entry=(0.5, 0))
    p.badge(489, 300, "4", colour=SEC)
    p.flow(app, pg, colour=DATA, exit=(0.15, 1), entry=(0.15, 0))
    p.badge(362, 458, "5", colour=DATA)
    p.flow(app, minio, colour=OK, exit=(0.85, 1), entry=(0.15, 0), points=[(626, 466), (759, 466)])
    p.badge(672, 456, "6", colour=OK)
    p.flow(app, smtp, colour=ASYNC, kind="dashed", exit=(1, 0.2), entry=(0, 0.5), points=[(1098, 178), (1098, 207)])
    p.badge(1090, 195, "7", colour=ASYNC)

    p.legend_flows(770, 150, [
        (1, SYNC, "Users connect over HTTPS 443 to Caddy/NGINX/HAProxy using an enterprise PKI certificate (TLS 1.2+, HSTS)."),
        (2, SYNC, "Reverse proxy forwards to localhost 127.0.0.1:3000 with Host, X-Forwarded-For, and X-Forwarded-Proto headers."),
        (3, ASYNC, "App publishes outbox events to internal Inngest (8288); Inngest executes signed callbacks against /api/inngest."),
        (4, SEC, "App streams plaintext uploads over internal TCP 3310 (zINSTREAM) to ClamAV clamd before envelope encryption."),
        (5, DATA, "App and oneshot migrate unit connect to PostgreSQL (local container or external enterprise cluster with internal CA TLS)."),
        (6, OK, "App stores ciphertext blobs under opaque keys in MinIO or an enterprise S3 appliance (StorageGRID / Ceph / ECS)."),
        (7, ASYNC, "Transactional verification, invite, and OTP emails dispatch via internal enterprise SMTP relay (zero SaaS calls)."),
    ])
    return p


def page_tanzu():
    p = Page("tanzu", "2 VMware Tanzu (TKG / TAP)", 1440, 960)
    p.title(
        "Recruvault on-premises: VMware Tanzu (TKG / vSphere with Tanzu / TAP)",
        "Project Contour HTTPProxy TLS · PodSecurity restricted · Antrea/NSX NetworkPolicies · Harbor digest pinning · VMware SQL.",
    )

    p.zone(20, 78, 250, 680, "Ingress & Supply Chain", "NSX / Avi LB + Harbor", colours=Z_EDGE)
    users = p.card(34, 146, 222, 86, "users", "Recruiters & Job Seekers", ("Enterprise DNS / NSX ALB (Avi)", "HTTPS 443 -> Contour Envoy"))
    contour = p.card(34, 260, 222, 120, "waf", "Project Contour HTTPProxy", ("Namespace: tanzu-system-ingress", "TLS 1.2+ (cert-manager / PKI)", "HSTS + /api/live healthCheck", "deploy/onprem/tanzu/tanzu-tap"), stroke=BRAND)
    harbor = p.card(34, 408, 222, 118, "acr", "VMware Harbor Registry", ("Trivy CVE gate + Cosign/Notary", "Air-gap bundle sync via imgpkg", "Pinned @sha256 digests only"))
    tap = p.card(34, 552, 222, 186, "devops", "Tanzu App Platform (TAP)", ("Optional Cartographer Supply Chain", "workload.yaml + ClassClaim", "GitOps -> Kustomize / Carvel kapp", "Audit-ready SBOM & provenance"), dashed=True)

    # Centre: Tanzu Kubernetes Grid Cluster
    p.zone(294, 78, 804, 680, "VMware Tanzu Kubernetes Grid (TKG / vSphere with Tanzu) · Namespace: recruvault", "PodSecurity Admission: restricted · Default-deny Antrea / NSX NetworkPolicies · Non-root read-only containers", colours=Z_TANZU, icon="k8s")

    p.zone(312, 144, 768, 240, "Workload Pods (readOnlyRootFilesystem: true · drop: [ALL] · seccomp: RuntimeDefault)", "Topology spread across vSphere ESXi hosts / Availability Zones · PodDisruptionBudget minAvailable: 1", colours=Z_NS)
    app1 = p.card(328, 208, 232, 156, "container", "recruvault-app (Replica 1..N)", (
        "Deployment · 2+ replicas + PDB",
        "250m-1000m CPU / 512Mi-2Gi",
        "emptyDir: /tmp, /app/.next/cache",
        "Probes: /api/live & /api/health",
    ), stroke=BRAND)
    inngest = p.card(578, 208, 236, 156, "worker", "recruvault-inngest (ClusterIP)", (
        "Internal Service :8288 (--no-ui)",
        "Calls recruvault-app:3000/api/inngest",
        "Durable state in VMware SQL +",
        "Enterprise Redis/Valkey",
    ))
    clamav = p.card(832, 208, 232, 156, "defender", "recruvault-clamav (ClusterIP)", (
        "Internal Service :3310 (clamd)",
        "1.5-2.5 GiB memory",
        "NetworkPolicy: ingress from",
        "recruvault-app pods ONLY",
    ), stroke=SEC)

    mig = p.card(312, 408, 372, 118, "devops", "Job: recruvault-migrate (Pre-Rollout)", (
        "Runs pinned recruvault-migrate@sha256 image",
        "Applies drizzle migrations + AGSVA vocabulary seed",
        "backoffLimit: 1 · readOnlyRootFilesystem: true",
    ), stroke=AMBER)
    netpol = p.card(704, 408, 376, 118, "nsg", "Antrea / NSX NetworkPolicies", (
        "default-deny-ingress across recruvault namespace",
        "Allow :3000 from tanzu-system-ingress + inngest only",
        "Allow :3310 (ClamAV) & :8288 (Inngest) from app only",
    ), fill=TINT, stroke=BRAND)

    p.box(
        312, 548, 768, 188,
        f'<font color="{INK}"><b>Secrets Management & Zero-Downtime Upgrades on Tanzu</b></font><br>'
        f'<font style="font-size:11.5px" color="{MUTED}">'
        '• <b>Secrets</b>: Populate <code>recruvault-secrets</code> via External Secrets Operator (HashiCorp Vault / CyberArk), Bitnami Sealed Secrets, or Tanzu Services Toolkit bindings — never commit <code>secret.example.yaml</code>.<br>'
        '• <b>ConfigMap</b>: Non-secret settings (<code>STORAGE_PROVIDER=s3</code>, <code>EMAIL_PROVIDER=smtp</code>, <code>TRUSTED_PROXY_HOPS</code>) live in <code>recruvault-config</code>.<br>'
        '• <b>Upgrades</b>: Pin new <code>@sha256</code> digests in <code>kustomization.yaml</code> -> run <code>recruvault-migrate</code> Job -> RollingUpdate (<code>maxUnavailable: 0</code>) shifts traffic only after <code>/api/health</code> passes.<br>'
        '• <b>Container image</b>: Works with either Alpine (<code>Dockerfile</code>) or Red Hat UBI 9 (<code>deploy/onprem/rhel/Dockerfile.ubi9</code>).'
        '</font>',
        fill="#ffffff", stroke=RULE,
    )

    # Right: On-Prem Data & Enterprise Services
    p.zone(1120, 78, 300, 680, "Enterprise Data Services", "Outside cluster or Tanzu Services", colours=Z_SVC)
    vsql = p.card(1136, 148, 268, 122, "postgres", "VMware SQL with PostgreSQL", ("ClassClaim (classclaim-postgres.yaml)", "OR external HA PostgreSQL 16/17", "TLS verify-full + enterprise CA", "DBs: recruvault + inngest"), stroke=DATA)
    vredis = p.card(1136, 290, 268, 102, "redis", "Enterprise Redis / Valkey", ("TLS 6379 · NoEviction", "Durable Inngest queue state"))
    s3 = p.card(1136, 412, 268, 118, "storage", "On-Prem S3 Object Store", ("NetApp StorageGRID / MinIO /", "Dell ECS / Ceph RGW", "Ciphertext blobs · Bucket-scoped IAM"), stroke=OK)
    smtp = p.card(1136, 550, 268, 92, "acs", "Enterprise SMTP Relay", ("EMAIL_PROVIDER=smtp (TLS 587)", "SPF / DKIM / DMARC signed"))
    logs = p.card(1136, 658, 268, 82, "sentinel", "Aria Operations / Splunk", ("Fluent Bit -> SIEM + alerts", "Audit trail + /api/health"))

    p.flow(users, contour, colour=SYNC, exit=(0.5, 1), entry=(0.5, 0))
    p.badge(134, 236, "1", colour=SYNC)
    p.flow(contour, app1, colour=SYNC, exit=(1, 0.5), entry=(0, 0.5), points=[(282, 320), (282, 286)])
    p.badge(271, 294, "2", colour=SYNC)
    p.flow(app1, inngest, colour=ASYNC, exit=(1, 0.5), entry=(0, 0.5), both=True)
    p.flow(app1, clamav, colour=SEC, kind="dashed", exit=(0.8, 0), entry=(0.2, 0), points=[(514, 196), (878, 196)])
    p.flow(app1, vsql, colour=DATA, exit=(0.4, 0), entry=(0, 0.35), points=[(421, 130), (1106, 130), (1106, 190)])
    p.badge(775, 118, "3", colour=DATA)
    p.flow(inngest, vredis, colour=ASYNC, exit=(0.5, 1), entry=(0, 0.5), points=[(696, 376), (1094, 376), (1094, 341)])
    p.badge(1084, 326, "4", colour=ASYNC)
    p.flow(app1, s3, colour=OK, exit=(0.55, 1), entry=(0, 0.5), points=[(456, 392), (1106, 392), (1106, 471)])
    p.badge(775, 382, "5", colour=OK)
    p.flow(app1, smtp, colour=ASYNC, kind="dashed", exit=(0.15, 1), entry=(0, 0.5), points=[(363, 394), (303, 394), (303, 536), (1106, 536), (1106, 596)])
    p.badge(1095, 558, "6", colour=ASYNC)

    p.legend_flows(780, 160, [
        (1, SYNC, "NSX Advanced Load Balancer (Avi) routes HTTPS 443 traffic to Project Contour Envoy with enterprise PKI TLS 1.2+."),
        (2, SYNC, "Contour HTTPProxy enforces HSTS, probes /api/live, and forwards verified traffic to recruvault-app pods (port 3000)."),
        (3, DATA, "App pods and pre-rollout migrate Job connect over TLS to VMware SQL with PostgreSQL (or external HA PostgreSQL)."),
        (4, ASYNC, "Self-hosted Inngest persists queues in enterprise Redis/Valkey and PostgreSQL and calls /api/inngest with HMAC signatures."),
        (5, OK, "ClamAV inspects plaintext uploads on internal TCP 3310; encrypted ciphertext blobs write to NetApp StorageGRID / MinIO / ECS."),
        (6, ASYNC, "Transactional auth, invite, OTP, and matched-alert emails relay through internal SMTP; Fluent Bit ships logs to Aria/Splunk."),
    ])
    return p


def main():
    pages = [page_rhel(), page_tanzu()]
    xml = (
        '<?xml version="1.0" encoding="UTF-8"?>\n'
        '<mxfile host="app.diagrams.net" type="device">\n'
        + "\n".join(p.xml() for p in pages)
        + "\n</mxfile>\n"
    )
    with open(OUT, "w", encoding="utf-8") as f:
        f.write(xml)
    print(f"Wrote {OUT} ({len(pages)} pages)")


if __name__ == "__main__":
    main()
