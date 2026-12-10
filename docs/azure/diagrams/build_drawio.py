#!/usr/bin/env python3
"""Generates docs/azure/diagrams/recruvault-azure.drawio: the Recruvault on Microsoft Azure
reference architecture, network, identity, PROTECTED, pipeline, document security, and STRIDE
threat model diagrams — one page each.

Styled in the Kelpie documentation brand palette:
  - Ink / deep operational navy: #0f172a
  - Brand action blue:           #1d4ed8
  - Deep navy blue:              #1e3a8a
  - Warm amber accent:           #b45309
  - Cool slate paper:            #f1f5f9
  - Hairline rule:               #cbd5e1

Icons: official Microsoft Azure architecture icons from draw.io's built-in Azure 2 library
(img/lib/azure2/...). Product names sit next to every icon per Microsoft's icon usage terms.

Python 3 standard library only. Output is deterministic (sequential ids, no timestamps).
Export to SVG and 2x PNG with ./docs/azure/diagrams/export.sh or export.ps1.
"""
import os
from html import escape
from xml.sax.saxutils import quoteattr

HERE = os.path.dirname(os.path.abspath(__file__))
OUT = os.path.join(HERE, "recruvault-azure.drawio")

# Kelpie brand palette and semantic flow colours
INK, MUTED, BRAND, BRAND_DEEP = "#0f172a", "#475569", "#1d4ed8", "#1e3a8a"
AMBER, PAPER, TINT, TINT_AMBER, RULE = "#b45309", "#f1f5f9", "#eff6ff", "#fffbeb", "#cbd5e1"
SYNC, ASYNC, DATA, TELE, OK, SEC, WARN = BRAND, AMBER, "#0f766e", "#475569", "#15803d", "#6d28d9", "#b91c1c"
FONT = "Helvetica"

# Zone fills (trust boundaries and platforms) in Kelpie slate/navy/blue/amber tones
Z_USERS = ("#ffffff", "#94a3b8")
Z_AZ = ("#eff6ff", "#60a5fa")
Z_VNET = ("#f8fafc", "#1d4ed8")
Z_SUBNET = ("#ffffff", "#93c5fd")
Z_SEC = ("#f5f3ff", "#8b5cf6")
Z_OPT = ("#fffbeb", "#d97706")
Z_NET = ("#f1f5f9", "#94a3b8")
Z_WARN = ("#fef2f2", "#ef4444")
Z_HUB = ("#f0f9ff", "#0284c7")

AZ = "img/lib/azure2/"
ICON = {
    "users": AZ + "identity/Users.svg",
    "entra": AZ + "identity/Azure_Active_Directory.svg",
    "appreg": AZ + "identity/App_Registrations.svg",
    "mi": AZ + "identity/Managed_Identities.svg",
    "ca": AZ + "security/Conditional_Access.svg",
    "mfa": AZ + "security/Multifactor_Authentication.svg",
    "aca_env": AZ + "other/Container_App_Environments.svg",
    "worker": AZ + "other/Worker_Container_App.svg",
    "acr": AZ + "containers/Container_Registries.svg",
    "postgres": AZ + "databases/Azure_Database_PostgreSQL_Server.svg",
    "redis": AZ + "databases/Azure_Managed_Redis.svg",
    "storage": AZ + "storage/Storage_Accounts.svg",
    "container": AZ + "general/Storage_Container.svg",
    "keyvault": AZ + "security/Key_Vaults.svg",
    "keys": AZ + "security/Keys.svg",
    "defender": AZ + "security/Azure_Defender.svg",
    "sentinel": AZ + "security/Azure_Sentinel.svg",
    "appinsights": AZ + "devops/Application_Insights.svg",
    "loganalytics": AZ + "analytics/Log_Analytics_Workspaces.svg",
    "monitor": AZ + "management_governance/Monitor.svg",
    "acs": AZ + "other/Azure_Communication_Services.svg",
    "vnet": AZ + "networking/Virtual_Networks.svg",
    "subnet": AZ + "networking/Subnet.svg",
    "pe": AZ + "networking/Private_Endpoint.svg",
    "dns": AZ + "networking/DNS_Zones.svg",
    "frontdoor": AZ + "networking/Front_Doors.svg",
    "waf": AZ + "networking/Web_Application_Firewall_Policies_WAF.svg",
    "appgw": AZ + "networking/Application_Gateways.svg",
    "firewall": AZ + "networking/Firewalls.svg",
    "bastion": AZ + "networking/Bastions.svg",
    "browser": AZ + "general/Browser.svg",
    "devops": AZ + "devops/Azure_DevOps.svg",
    "backup": AZ + "management_governance/Recovery_Services_Vaults.svg",
    "policy": AZ + "management_governance/Policy.svg",
    "nsg": AZ + "networking/Network_Security_Groups.svg",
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
        # Kelpie top accent stripe
        self.vertex(0, 0, self.w, 6, "", f"shape=rectangle;fillColor={INK};strokeColor=none;")
        self.vertex(int(self.w * 0.65), 0, int(self.w * 0.25), 6, "", f"shape=rectangle;fillColor={BRAND};strokeColor=none;")
        self.vertex(int(self.w * 0.90), 0, self.w - int(self.w * 0.90), 6, "", f"shape=rectangle;fillColor={AMBER};strokeColor=none;")
        self.vertex(
            20, 14, self.w - 40, 28, f"<b>{esc(text)}</b>",
            f"text;html=1;align=left;verticalAlign=middle;fontFamily={FONT};fontSize=21;fontColor={INK};",
        )
        self.vertex(
            20, 42, self.w - 40, 20, esc(sub),
            f"text;html=1;align=left;verticalAlign=middle;fontFamily={FONT};fontSize=12.5;fontColor={MUTED};",
        )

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

    def card(
        self, x, y, w, h, icon, title, lines=(), fill="#ffffff", stroke=RULE,
        dashed=False, isz=38, fs=12.5, title_colour=INK
    ):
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

    def box(self, x, y, w, h, value, fill=PAPER, stroke=RULE, fs=12, dashed=False):
        return self.vertex(
            x, y, w, h, value,
            f"rounded=1;absoluteArcSize=1;arcSize=10;html=1;whiteSpace=wrap;fillColor={fill};"
            f"strokeColor={stroke};strokeWidth=1.2;align=left;verticalAlign=top;spacing=8;fontFamily={FONT};"
            f"fontSize={fs};fontColor={INK};" + ("dashed=1;dashPattern=6 4;" if dashed else ""),
        )

    def badge(self, x, y, label, colour=BRAND, d=22, fs=11):
        return self.vertex(
            x, y, d, d, f"<b>{esc(label)}</b>",
            f"ellipse;html=1;fillColor={colour};strokeColor=#ffffff;strokeWidth=1.5;fontColor=#ffffff;"
            f"fontFamily={FONT};fontSize={fs};align=center;verticalAlign=middle;",
        )

    def pill(self, x, y, w, h, label, fill=INK, fg="#ffffff", fs=11):
        return self.vertex(
            x, y, w, h, f"<b>{esc(label)}</b>",
            f"rounded=1;arcSize=50;html=1;fillColor={fill};strokeColor=none;fontColor={fg};"
            f"fontFamily={FONT};fontSize={fs};align=center;verticalAlign=middle;",
        )

    def flow(
        self, src, tgt, label="", colour=SYNC, kind="solid", exit=None, entry=None,
        points=(), pos=0.0, off=(0, 0), width=2, fs=11, straight=False, both=False
    ):
        style = (
            f"html=1;rounded=1;strokeColor={colour};strokeWidth={width};endArrow=block;endFill=1;endSize=7;"
            f"fontFamily={FONT};fontSize={fs};fontColor={INK};labelBackgroundColor=#ffffff;align=center;"
            f"verticalAlign=middle;"
        )
        if both:
            style += "startArrow=block;startFill=1;startSize=7;"
        if not straight:
            style += "edgeStyle=orthogonalEdgeStyle;"
        if kind == "dashed":
            style += "dashed=1;dashPattern=8 5;"
        elif kind == "dotted":
            style += "dashed=1;dashPattern=2 4;"
        if exit:
            style += f"exitX={exit[0]:g};exitY={exit[1]:g};exitDx=0;exitDy=0;exitPerimeter=0;"
        if entry:
            style += f"entryX={entry[0]:g};entryY={entry[1]:g};entryDx=0;entryDy=0;entryPerimeter=0;"
        return self.edge(src, tgt, label, style, points=points, pos=pos, off=off)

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


# ==============================================================================
# Page 1: Logical Architecture
# ==============================================================================
def page_logical():
    p = Page("logical", "1 Logical architecture", 1440, 980)
    p.title(
        "Recruvault on Microsoft Azure: logical architecture",
        "Self-hosted on Azure Container Apps (deploy/azure/main.bicep). All recruitment records, ciphertext documents, and audit logs remain inside the customer's Australian Azure subscription.",
    )

    # Left column: Users & Identity
    p.zone(20, 78, 265, 710, "Users & Access Plane", "Recruiters, job seekers & operators", colours=Z_USERS)
    recruiters = p.card(34, 138, 237, 78, "users", "Recruiters & Reviewers", ("Owner, Admin, Recruiter, Reviewer,", "Compliance (HTTPS + BetterAuth)"))
    seekers = p.card(34, 232, 237, 78, "browser", "Job Seekers & Candidates", ("Wallet, applications, secure links", "OTP step-up + passkey / magic link"))
    op = p.card(34, 326, 237, 78, "devops", "Platform Deployer / CI", ("deploy.sh / Deploy-RecruvaultAzure.ps1", "Bicep IaC + az acr run BuildKit"))
    p.box(
        34, 422, 237, 178,
        f'<font color="{BRAND_DEEP}"><b>Application RBAC & Vault</b></font><br>'
        f'<font style="font-size:11.5px" color="{MUTED}">'
        '• Tenant + role guards in data layer<br>'
        '• Customer encryption keys enrolled<br>&nbsp;&nbsp;outside the server (org & seeker)<br>'
        '• Append-only hash-chained audit<br>'
        '• REST API v1 (/api/v1) & MCP<br>'
        '• OFFICIAL: Sensitive handling max'
        '</font>',
        fill=TINT, stroke="#93c5fd",
    )
    p.box(
        34, 616, 237, 156,
        f'<font color="{INK}"><b>Deployment boundary</b></font><br>'
        f'<font style="font-size:11.5px" color="{MUTED}">'
        'One resource group per environment<br>(dev / test / prod) in <b>australiaeast</b>.<br><br>'
        'Deterministic 6-char suffix via<br>uniqueString(resourceGroup().id).<br>'
        'Pinned @sha256 image digests only.'
        '</font>',
    )

    # Centre column: Azure Subscription & Container Apps
    p.zone(312, 78, 768, 710, "Azure Subscription · Resource Group rg-recruvault-<env>", "Region: Australia East · VNet 10.62.0.0/16 · Workload Profiles Environment", colours=Z_AZ)

    p.zone(328, 134, 736, 212, "Azure Container Apps Environment (recruvault-<env>-apps)", "Consumption Workload Profile · Delegated subnet 10.62.0.0/23 · Log Analytics sink", colours=Z_VNET, icon="aca_env")
    web = p.card(342, 196, 344, 134, "aca_env", "recruvault-<env>-web (Next.js 16)", (
        "1-5 replicas · 1.0 vCPU / 2 GiB · non-root",
        "HTTPS-only ingress (3000) · /api/live & /api/health",
        "BetterAuth, Vault envelope crypto, API v1, MCP",
        "User-Assigned MIs: Storage Blob MI + ACR Pull MI",
    ), stroke=BRAND)
    inngest = p.card(704, 196, 344, 62, "worker", "recruvault-<env>-inngest (Internal)", (
        "Self-hosted signed Inngest (HTTP 8288, --no-ui)",
        "Outbox drain, reminders, purge, backups",
    ))
    clamav = p.card(704, 268, 344, 62, "defender", "recruvault-<env>-clamav (Internal)", (
        "ClamAV clamd (TCP 3310 zINSTREAM)",
        "1.0 vCPU / 2 GiB · scans every upload",
    ))

    # Data & Storage tier
    pg = p.card(328, 370, 358, 106, "postgres", "Azure Database for PostgreSQL v16", (
        "Private delegated subnet 10.62.2.0/24 (no public IP)",
        "pg-nsg: TCP 5432 from apps-subnet only · sslmode=require",
        "DBs: recruvault + inngest · 14-35d PITR backups",
    ))
    redis = p.card(704, 370, 360, 106, "redis", "Azure Managed Redis", (
        "Private Endpoint in 10.62.3.0/24 (no public IP)",
        "TLS 1.2 port 10000 · NoCluster · NoEviction",
        "Durable queue & state store for self-hosted Inngest",
    ))

    storage = p.card(328, 496, 358, 106, "storage", "Azure Blob Storage (recruvault-documents)", (
        "allowSharedKeyAccess=false · Managed Identity RBAC",
        "Private container · Firewall Deny · TLS 1.2 · 14d soft delete",
        "Stores envelope-encrypted ciphertext under opaque keys",
    ))
    defender = p.card(704, 496, 360, 106, "defender", "Microsoft Defender for Storage", (
        "Defense-in-depth on-upload storage threat detection",
        "Complements inline ClamAV plaintext scanning",
        "Configurable monthly GB scan cap",
    ))

    acr = p.card(328, 622, 358, 78, "acr", "Azure Container Registry (ACR)", (
        "Pinned linux/amd64 images: web + migrate (@sha256)",
        "adminUserEnabled=false · Managed Identity AcrPull",
    ))
    obs = p.card(704, 622, 360, 78, "loganalytics", "Log Analytics & Application Insights", (
        "90-365d retention · Workspace-backed App Insights",
        "Container logs + PG / Blob / Redis diagnostics",
    ))

    p.box(
        328, 714, 736, 58,
        f'<font color="{BRAND_DEEP}"><b>Private VNet Schema Migration Job (recruvault-&lt;env&gt;-migrate)</b></font><br>'
        f'<font style="font-size:11.5px" color="{MUTED}">'
        'Manual Container Apps Job executed inside the VNet before traffic cutover: runs drizzle-kit migrate + idempotent AGSVA clearance vocabulary seed, then exits.'
        '</font>',
        fill=TINT_AMBER, stroke="#f59e0b",
    )

    # Right column: Email, Vault & Sovereign Extensions
    p.zone(1106, 78, 314, 710, "Email & Sovereign Extensions", "Australian residency & governance", colours=Z_OPT)
    acs = p.card(1122, 144, 282, 102, "acs", "Azure Communication Services", (
        "EMAIL_PROVIDER=acs (default on Azure)",
        "Australian data residency · MI or conn string",
        "Alternative: SMTP relay or Resend",
    ))
    kv = p.card(1122, 266, 282, 102, "keyvault", "Azure Key Vault (Premium HSM)", (
        "Companion deploy/azure/keyvault.bicep",
        "Purge-protected RBAC vault for operator",
        "escrow of LOCAL_KEK & backup keys",
    ), dashed=True)
    sent = p.card(1122, 388, 282, 94, "sentinel", "Microsoft Sentinel (SIEM)", (
        "Optional Log Analytics SIEM onboarding",
        "Audit alerts, outbox backlog & Defender",
    ), dashed=True)
    waf = p.card(1122, 502, 282, 94, "frontdoor", "Front Door Premium / WAF", (
        "PROTECTED mode: internalIngressOnly=true",
        "Private Link origin + OWASP DRS 2.1",
    ), dashed=True)
    p.box(
        1122, 616, 282, 156,
        f'<font color="{AMBER}"><b>Zero-Trust Data Invariants</b></font><br>'
        f'<font style="font-size:11.5px" color="{MUTED}">'
        '• No public DB, Redis, or Blob access<br>'
        '• No shared storage keys (MI RBAC)<br>'
        '• ClamAV scans plaintext BEFORE<br>&nbsp;&nbsp;envelope encryption to Blob<br>'
        '• Signed Inngest (unsigned -> 401)<br>'
        '• First-owner /setup closes forever'
        '</font>',
        fill="#ffffff", stroke="#f59e0b",
    )

    # Flows
    p.flow(recruiters, web, colour=SYNC, exit=(1, 0.5), entry=(0, 0.35), points=[(296, 177), (296, 243)])
    p.badge(285, 200, "1", colour=SYNC)
    p.flow(seekers, web, colour=SYNC, exit=(1, 0.5), entry=(0, 0.68), points=[(296, 271), (296, 287)])
    p.flow(op, acr, colour=MUTED, kind="dashed", exit=(0.5, 1), entry=(0, 0.5), points=[(152, 412), (298, 412), (298, 661)])
    p.badge(287, 540, "8", colour=MUTED)

    p.flow(web, inngest, colour=ASYNC, exit=(1, 0.25), entry=(0, 0.5), both=True)
    p.badge(684, 215, "2", colour=ASYNC)
    p.flow(web, clamav, colour=SEC, exit=(1, 0.78), entry=(0, 0.5))
    p.badge(684, 287, "3", colour=SEC)

    p.flow(web, pg, colour=DATA, exit=(0.42, 1), entry=(0.35, 0))
    p.badge(475, 344, "4", colour=DATA)
    p.flow(inngest, redis, colour=ASYNC, exit=(1, 0.72), entry=(0.92, 0), points=[(1056, 240), (1056, 358), (1035, 358)])
    p.badge(1045, 344, "5", colour=ASYNC)

    p.flow(web, storage, colour=OK, exit=(0.06, 1), entry=(0, 0.5), points=[(363, 356), (318, 356), (318, 549)])
    p.badge(308, 456, "6", colour=OK)
    p.flow(storage, defender, colour=SEC, kind="dashed", exit=(1, 0.5), entry=(0, 0.5))

    p.flow(web, acs, colour=ASYNC, exit=(0.65, 0), entry=(0, 0.5), points=[(566, 184), (1088, 184), (1088, 195)])
    p.badge(1077, 174, "7", colour=ASYNC)
    p.flow(obs, sent, colour=TELE, kind="dotted", exit=(1, 0.5), entry=(0, 0.5), points=[(1090, 661), (1090, 435)])

    p.legend_flows(806, 154, [
        (1, SYNC, "Recruiters & job seekers connect over HTTPS (TLS 1.2+) to recruvault-<env>-web; BetterAuth + passkeys/OTP enforce session security."),
        (2, ASYNC, "Web publishes outbox events to internal self-hosted Inngest (HTTP 8288); Inngest invokes signed callbacks to /api/inngest."),
        (3, SEC, "Web streams uploaded plaintext bytes over internal TCP 3310 (zINSTREAM) to ClamAV clamd before encrypting and storing."),
        (4, DATA, "Web, Migrate Job, and Inngest connect over private VNet DNS to PostgreSQL Flexible Server v16 (TCP 5432, sslmode=require)."),
        (5, ASYNC, "Self-hosted Inngest persists durable queues and locks in private Azure Managed Redis (TLS 1.2 port 10000 via Private Endpoint)."),
        (6, OK, "Web writes envelope-encrypted ciphertext blobs to recruvault-documents via User-Assigned Managed Identity (zero shared keys)."),
        (7, ASYNC, "Transactional verification, invite, OTP, and alert emails send via Azure Communication Services (or SMTP relay / Resend)."),
        (8, MUTED, "Platform deployer builds linux/amd64 web + migrate images via az acr run (BuildKit) and deploys pinned @sha256 digests with Bicep."),
    ])
    return p


# ==============================================================================
# Page 2: Network Topology & Data Flows
# ==============================================================================
def page_network():
    p = Page("network", "2 Network & data flows", 1440, 960)
    p.title(
        "Recruvault on Microsoft Azure: VNet isolation & network data flows",
        "Zero public exposure for PostgreSQL, Azure Managed Redis, ClamAV, and Inngest. Deny-by-default NSGs and Storage firewall.",
    )

    p.zone(20, 78, 220, 690, "External Edge", "HTTPS 443 only", colours=Z_USERS)
    browser = p.card(34, 150, 192, 84, "browser", "Users & API Clients", ("HTTPS 443 · TLS 1.2+", "HSTS max-age=63072000"))
    email_ext = p.card(34, 290, 192, 84, "acs", "ACS / SMTP / Resend", ("Outbound TLS 443 / 587", "SPF / DKIM / DMARC"))
    clam_sig = p.card(34, 430, 192, 84, "defender", "ClamAV Signature CDN", ("Outbound HTTPS 443", "freshclam updates (or mirror)"))
    p.box(
        34, 540, 192, 210,
        f'<font color="{INK}"><b>Ingress Invariants</b></font><br>'
        f'<font style="font-size:11.5px" color="{MUTED}">'
        '• allowInsecure: false<br>'
        '• TRUSTED_PROXY_HOPS=1<br>&nbsp;&nbsp;(2 behind Front Door)<br>'
        '• Strict CSP + nonces<br>'
        '• X-Frame-Options: DENY<br>'
        '• Unsigned /api/inngest<br>&nbsp;&nbsp;rejected with 401<br>'
        '• No direct browser-to-<br>&nbsp;&nbsp;Blob access ever'
        '</font>',
    )

    # VNet container
    p.zone(266, 78, 860, 690, "Virtual Network: recruvault-<env>-vnet (10.62.0.0/16)", "All workload compute, database, and private endpoints isolated inside one spoke VNet", colours=Z_VNET, icon="vnet")

    # Subnet 1: Apps Subnet
    p.zone(284, 140, 824, 210, "Subnet 1: recruvault-<env>-apps-subnet (10.62.0.0/23)", "Delegated: Microsoft.App/environments · Service Endpoint: Microsoft.Storage", colours=Z_SUBNET, icon="subnet")
    web = p.card(300, 206, 248, 126, "aca_env", "recruvault-<env>-web", ("Ingress: HTTPS 443 -> 3000", "Probes: /api/live, /api/health", "Replicas: 1-5 (Consumption)", "Egress: PG, Blob, ClamAV, ACS"), stroke=BRAND)
    inngest = p.card(568, 206, 250, 126, "worker", "recruvault-<env>-inngest", ("Internal HTTP 8288 (--no-ui)", "Calls /api/inngest (signed)", "Persists to PG + Redis PE", "No public IP or external route"))
    clamav = p.card(838, 206, 254, 126, "defender", "recruvault-<env>-clamav", ("Internal TCP 3310 (clamd)", "zINSTREAM from web only", "No public IP or external route", "1.0 vCPU / 2 GiB min"))

    # Subnet 2: PostgreSQL Subnet
    p.zone(284, 376, 400, 232, "Subnet 2: recruvault-<env>-postgres-subnet (10.62.2.0/24)", "Delegated: Microsoft.DBforPostgreSQL/flexibleServers", colours=Z_SUBNET, icon="subnet")
    pg_nsg = p.card(300, 438, 368, 62, "nsg", "NSG: recruvault-<env>-pg-nsg", ("Allow TCP 5432 from 10.62.0.0/23 ONLY", "Priority 4000: Deny all other VirtualNetwork inbound"), fill=TINT, stroke=BRAND)
    pg = p.card(300, 512, 368, 82, "postgres", "PostgreSQL Flexible Server v16", ("publicNetworkAccess: Disabled (zero firewall rules)", "TLS required (sslmode=require) · Private IP only"))

    # Subnet 3: Private Endpoints Subnet
    p.zone(706, 376, 402, 232, "Subnet 3: recruvault-<env>-private-endpoints-subnet (10.62.3.0/24)", "privateEndpointNetworkPolicies: Enabled", colours=Z_SUBNET, icon="subnet")
    pe_nsg = p.card(722, 438, 370, 62, "nsg", "NSG: recruvault-<env>-pe-nsg", ("Allow TCP 10000 (Redis) & 443 (Blob PE) from apps", "Priority 4000: Deny all other VirtualNetwork inbound"), fill=TINT, stroke=BRAND)
    pe_redis = p.card(722, 512, 178, 82, "pe", "Redis Private EP", ("TCP 10000 TLS 1.2", "No public IP"))
    pe_blob = p.card(914, 512, 178, 82, "pe", "Blob Private EP", ("Optional PROTECTED", "TCP 443 TLS 1.2"), dashed=True)

    # Private DNS Strip
    p.zone(284, 626, 824, 126, "Azure Private DNS Zones (VNet-linked, registrationEnabled: false)", "Deterministic private resolution inside 10.62.0.0/16", colours=Z_NET, icon="dns")
    p.card(300, 682, 254, 56, "dns", "privatelink.postgres...", ("database.azure.com",), isz=28, fs=11.5)
    p.card(570, 682, 254, 56, "dns", "privatelink.redis.azure.net", ("Azure Managed Redis PE",), isz=28, fs=11.5)
    p.card(840, 682, 252, 56, "dns", "privatelink.blob.core...", ("windows.net (PROTECTED)",), isz=28, fs=11.5, dashed=True)

    # Right column: Azure PaaS Backends
    p.zone(1152, 78, 268, 690, "Azure PaaS Services", "Private-link & firewall-locked", colours=Z_AZ)
    st_paas = p.card(1166, 150, 240, 120, "storage", "Azure Blob Storage", ("networkAcls: Default Deny", "Allow: apps-subnet SE or PE", "bypass: AzureServices (Defender)", "allowBlobPublicAccess: false"))
    rd_paas = p.card(1166, 300, 240, 108, "redis", "Azure Managed Redis", ("publicNetworkAccess: Disabled", "NoCluster · NoEviction", "TLS 1.2 port 10000"))
    acr_paas = p.card(1166, 438, 240, 100, "acr", "Azure Container Registry", ("Pull over HTTPS 443 via MI", "Optional Premium Private Link"))
    la_paas = p.card(1166, 568, 240, 100, "loganalytics", "Log Analytics & Monitor", ("Diagnostic logs from PG,", "Blob, Redis, Container Apps"))

    # Flows
    p.flow(browser, web, colour=SYNC, exit=(1, 0.5), entry=(0, 0.35), points=[(252, 192), (252, 250)])
    p.badge(241, 212, "1", colour=SYNC)
    p.flow(web, inngest, colour=ASYNC, exit=(1, 0.5), entry=(0, 0.5), both=True)
    p.badge(548, 258, "2", colour=ASYNC)
    p.flow(web, clamav, colour=SEC, exit=(0.8, 0), entry=(0.2, 0), points=[(498, 192), (888, 192)])
    p.badge(686, 181, "3", colour=SEC)
    p.flow(web, pg_nsg, colour=DATA, exit=(0.4, 1), entry=(0.35, 0))
    p.flow(inngest, pg_nsg, colour=DATA, exit=(0.25, 1), entry=(0.78, 0), points=[(630, 360), (588, 360)])
    p.badge(390, 355, "4", colour=DATA)
    p.flow(inngest, pe_nsg, colour=ASYNC, exit=(0.75, 1), entry=(0.25, 0), points=[(755, 360), (814, 360)])
    p.badge(784, 355, "5", colour=ASYNC)
    p.flow(pe_redis, rd_paas, colour=ASYNC, exit=(1, 0.5), entry=(0, 0.5), points=[(1130, 553), (1130, 354)])
    p.flow(pe_blob, st_paas, colour=OK, kind="dashed", exit=(1, 0.5), entry=(0, 0.7), points=[(1138, 553), (1138, 234)])
    p.badge(1126, 282, "6", colour=OK)
    p.flow(web, email_ext, colour=ASYNC, kind="dashed", exit=(0, 0.75), entry=(1, 0.5), points=[(252, 300), (252, 332)])
    p.badge(241, 315, "7", colour=ASYNC)

    p.legend_flows(788, 152, [
        (1, SYNC, "HTTPS 443 (TLS 1.2+) ingress to Container Apps web; HTTP is automatically redirected (allowInsecure: false)."),
        (2, ASYNC, "Internal Container Apps mesh: web sends outbox events to Inngest (8288) and receives HMAC-signed callbacks on /api/inngest."),
        (3, SEC, "Internal TCP 3310: web streams plaintext uploads via ClamAV zINSTREAM; ClamAV has zero external exposure."),
        (4, DATA, "Private VNet TCP 5432 (sslmode=require): filtered by pg-nsg to allow ONLY 10.62.0.0/23 -> 10.62.2.0/24."),
        (5, ASYNC, "Private Endpoint TCP 10000 (TLS 1.2): filtered by pe-nsg to allow ONLY apps-subnet -> Redis Private Endpoint."),
        (6, OK, "Blob Storage access via Microsoft.Storage Service Endpoint (standard) or Blob Private Endpoint TCP 443 (PROTECTED)."),
        (7, ASYNC, "Outbound TLS 443/587 to Azure Communication Services Email, enterprise SMTP relay, or Resend API."),
    ])
    return p


# ==============================================================================
# Page 3: Identity, Managed Identities & Cryptographic Key Separation
# ==============================================================================
def page_identity():
    p = Page("identity", "3 Identity & key separation", 1440, 950)
    p.title(
        "Recruvault on Microsoft Azure: identity, RBAC & cryptographic key separation",
        "Strict separation between Azure Managed Identities (zero shared keys), deployment secrets, and off-server customer encryption keys.",
    )

    # Column 1: Human & API Authentication
    p.zone(20, 78, 330, 670, "1. Human & API Auth Plane", "BetterAuth + Scoped API/MCP Keys", colours=Z_USERS)
    auth_u = p.card(36, 144, 298, 92, "users", "Recruiter / Reviewer / Compliance", ("Email+Password, Passkey, Magic Link", "First owner gated by BOOTSTRAP_TOKEN", "ALLOW_RECRUITER_SIGNUP=false"))
    auth_s = p.card(36, 254, 298, 92, "mfa", "Job Seeker & Secure-Link Flow", ("Email+Password, Passkey, Magic Link", "Opaque expiring link + email/SMS OTP", "Separate LINK_SESSION_SECRET cookie"))
    auth_k = p.card(36, 364, 298, 92, "appreg", "REST API v1 & MCP Keys", ("Hashed prefix-scoped keys (rv_...)", "Role-aware least-privilege scopes", "Revocable; requires recent sign-in"))
    p.box(
        36, 476, 298, 252,
        f'<font color="{AMBER}"><b>Off-Server Customer Vault Keys</b></font><br>'
        f'<font style="font-size:11.5px" color="{MUTED}">'
        '• Organisation owners and job seekers<br>&nbsp;&nbsp;each enrol their own customer key.<br>'
        '• Recruvault stores ONLY a verifier<br>&nbsp;&nbsp;and wrapped key material in Postgres.<br>'
        '• Per-record & per-document DEKs are<br>&nbsp;&nbsp;wrapped by the customer key.<br>'
        '• Azure Storage, DBAs, and backups<br>&nbsp;&nbsp;hold ciphertext only.<br>'
        '• Rotation rewraps DEKs in-place;<br>&nbsp;&nbsp;shredding nullifies wrapped DEKs.'
        '</font>',
        fill=TINT_AMBER, stroke="#f59e0b",
    )

    # Column 2: Azure Runtime Managed Identities
    p.zone(376, 78, 524, 670, "2. Azure Runtime Managed Identities (Zero Shared Keys)", "Scoped to exact data-plane targets; zero subscription or RG control-plane roles", colours=Z_SEC)
    mi_st = p.card(394, 144, 488, 128, "mi", "recruvault-<env>-storage-mi (User-Assigned MI)", (
        "Attached ONLY to recruvault-<env>-web (AZURE_CLIENT_ID)",
        "Scope: single container recruvault-documents (NOT storage account)",
        "Role: Storage Blob Data Contributor (or custom data-plane-only role)",
        "Storage Account enforces allowSharedKeyAccess: false",
    ), stroke=SEC)
    mi_acr = p.card(394, 292, 488, 114, "mi", "recruvault-<env>-acr-pull (User-Assigned MI)", (
        "Attached to recruvault-<env>-web & recruvault-<env>-migrate",
        "Scope: single private Azure Container Registry",
        "Role: AcrPull (7f951dda-...) ONLY — zero push/delete/admin rights",
    ), stroke=BRAND)
    mi_sys = p.card(394, 426, 488, 114, "mi", "recruvault-<env>-web (System-Assigned MI)", (
        "Optional Azure Communication Services Email authentication",
        "Optional Key Vault Secrets User if Key Vault secret refs enabled",
        "Zero RBAC on PostgreSQL ARM, VNet, or Key Vault purge",
    ))
    p.box(
        394, 560, 488, 168,
        f'<font color="{INK}"><b>Isolated Workload Identities</b></font><br>'
        f'<font style="font-size:11.5px" color="{MUTED}">'
        '• <b>recruvault-&lt;env&gt;-clamav</b>: Identity = <b>None</b>. Zero Azure RBAC, zero secrets.<br>'
        '• <b>recruvault-&lt;env&gt;-inngest</b>: Identity = <b>None</b>. Holds only Inngest keys + inngest DB/Redis URIs (cannot read recruvault PII or Blob Storage).<br>'
        '• <b>recruvault-&lt;env&gt;-migrate</b>: Pulls image via acr-pull MI; receives DATABASE_URL only for schema migrations + AGSVA vocabulary seed.'
        '</font>',
    )

    # Column 3: Deployment Secret Isolation & Escrow
    p.zone(926, 78, 494, 670, "3. Cryptographic Secret Separation & Escrow", "Fail-closed startup validation in src/lib/env.ts", colours=Z_AZ)
    kv = p.card(944, 144, 458, 108, "keyvault", "Azure Key Vault Premium (Operator Escrow)", (
        "deploy/azure/keyvault.bicep (RBAC + purge protection + 90d soft delete)",
        "Stores operator copies of LOCAL_KEK, backup archive keys, and",
        "emergency recovery material with AuditEvent logging to Log Analytics",
    ))
    s_box = p.box(
        944, 272, 458, 286,
        f'<font color="{BRAND_DEEP}"><b>Seven Independent Runtime Secrets (Distinct Entropy Checked)</b></font><br>'
        f'<font style="font-size:11.5px" color="{MUTED}">'
        '1. <b>BETTER_AUTH_SECRET</b> — Session & CSRF signing (32B hex).<br>'
        '2. <b>LINK_SESSION_SECRET</b> — Isolates candidate secure-link cookies.<br>'
        '3. <b>LOCAL_KEK</b> — Legacy envelopes & JD/NDA render delegation ONLY.<br>'
        '4. <b>BOOTSTRAP_TOKEN</b> — One-time /setup claim; removed after bootstrap.<br>'
        '5. <b>INNGEST_EVENT_KEY</b> — Authenticates outbox event publication.<br>'
        '6. <b>INNGEST_SIGNING_KEY</b> — Verifies HMAC signatures on /api/inngest.<br>'
        '7. <b>DATABASE_URL / Email secret</b> — Scoped DB & mail provider creds.<br><br>'
        '<b>Fail-closed rule:</b> src/lib/env.ts rejects reused values, low entropy,<br>'
        'default passwords, INNGEST_DEV, SCAN_DISABLED, or http:// APP_URL.'
        '</font>',
        fill="#ffffff", stroke=BRAND,
    )
    p.card(944, 578, 458, 148, "keys", "Separate Access Domains (Backup & Recovery)", (
        "• Archives (.rvbak) -> Separate backup store",
        "• Backup encryption key -> Operator vault (never in archive store)",
        "• LOCAL_KEK -> Key Vault / Container Apps secret store",
        "• Customer keys -> Held by org owners & job seekers only",
    ), fill=TINT, stroke="#93c5fd")

    p.flow(auth_u, mi_st, colour=SYNC, exit=(1, 0.5), entry=(0, 0.3))
    p.badge(355, 180, "1", colour=SYNC)
    p.flow(mi_st, kv, colour=SEC, kind="dashed", exit=(1, 0.5), entry=(0, 0.5))
    p.badge(902, 192, "2", colour=SEC)
    p.flow(mi_sys, s_box, colour=BRAND, kind="dashed", exit=(1, 0.3), entry=(0, 0.6))
    p.badge(902, 446, "3", colour=BRAND)

    p.legend_flows(770, 160, [
        (1, SYNC, "Authenticated users trigger server-side RBAC + tenant checks; customer key unlocked in memory decrypts only authorised rows/documents."),
        (2, SEC, "Storage Managed Identity acquires short-lived Entra OAuth2 tokens for recruvault-documents; zero storage account keys exist on disk."),
        (3, BRAND, "Startup validation verifies 7 distinct high-entropy secrets; Key Vault Premium provides HSM-backed operator escrow and audit trails."),
        (4, AMBER, "Customer keys remain off-server: compromising Azure Storage or a PostgreSQL backup alone cannot decrypt customer-keyed PII or resumes."),
    ])
    return p


# ==============================================================================
# Page 4: High-Assurance / PROTECTED Hub-Spoke Topology
# ==============================================================================
def page_protected():
    p = Page("protected", "4 PROTECTED target topology", 1440, 980)
    p.title(
        "Recruvault on Microsoft Azure: high-assurance / PROTECTED target topology",
        "Hub-and-spoke landing zone with internalIngressOnly=true, Front Door Premium WAF, Azure Firewall egress control, Blob PE, Zone-Redundant PG, and Bastion.",
    )

    # Top Edge: Front Door + WAF
    p.zone(20, 76, 1400, 134, "Global / Sovereign Edge & Customer Hub Ingress", "No public IP on Container Apps Environment (internalIngressOnly=true, trustedProxyHops=2)", colours=Z_HUB)
    users = p.card(36, 134, 240, 62, "users", "External Recruiters & Seekers", ("HTTPS 443 · TLS 1.2/1.3",), isz=32, fs=12)
    afd = p.card(330, 134, 340, 62, "frontdoor", "Azure Front Door Premium (or App GW v2)", ("Private Link origin to internal ACA Env",), isz=32, fs=12, stroke=BRAND)
    waf = p.card(720, 134, 310, 62, "waf", "Azure WAF (OWASP DRS 2.1)", ("Prevention mode · Bot & rate rules",), isz=32, fs=12, stroke=WARN)
    entra = p.card(1080, 134, 320, 62, "entra", "Microsoft Entra ID + PIM", ("JIT operator access & Conditional Access",), isz=32, fs=12)

    # Hub VNet (Left)
    p.zone(20, 232, 370, 540, "Customer Hub VNet (10.60.0.0/16)", "Central security, egress & admin plane", colours=Z_HUB, icon="vnet")
    fw = p.card(36, 298, 338, 108, "firewall", "Azure Firewall Premium", (
        "UDR 0.0.0.0/0 from spoke apps-subnet",
        "Allowlist: ACS/SMTP, ClamAV mirror,",
        "ACR/MCR, Entra OAuth, Sentry (if used)",
    ), stroke=WARN)
    bastion = p.card(36, 424, 338, 98, "bastion", "Azure Bastion + PIM Jump Host", (
        "Operator psql maintenance & restore drills",
        "Zero public port 5432 or SSH exposed",
    ))
    sentinel = p.card(36, 540, 338, 102, "sentinel", "Microsoft Sentinel + 365d Logs", (
        "Central SIEM ingestion from Log Analytics",
        "Alerts: Defender, PG auth, outbox backlog",
    ))
    policy = p.card(36, 658, 338, 98, "policy", "Azure Policy (ISM PROTECTED)", (
        "Enforce australiaeast/australiacentral,",
        "TLS 1.2, no public IPs, MI-only storage",
    ))

    # Spoke VNet (Right)
    p.zone(416, 232, 1004, 540, "Recruvault Workload Spoke VNet (10.62.0.0/16) · --protected Profile", "VNet-peered to Hub · Zone-Redundant Compute, Database, Redis & Storage in Australia East", colours=Z_AZ, icon="vnet")

    # Apps Subnet
    p.zone(434, 294, 968, 166, "apps-subnet (10.62.0.0/23) · Zone-Redundant Container Apps Environment (internal: true)", "UDR 0.0.0.0/0 -> Azure Firewall · Private Link Service from Front Door Premium", colours=Z_SUBNET, icon="subnet")
    web = p.card(450, 356, 314, 90, "aca_env", "recruvault-prod-web (Internal)", ("2-5 replicas · 2.0 vCPU / 4 GiB", "Zone-redundant · trustedProxyHops=2", "Storage MI + ACR Pull MI"), stroke=BRAND)
    inngest = p.card(780, 356, 296, 90, "worker", "recruvault-prod-inngest", ("Internal HTTP 8288 (--no-ui)", "Durable PG + HA Redis state"))
    clamav = p.card(1092, 356, 294, 90, "defender", "recruvault-prod-clamav", ("Internal TCP 3310 (clamd)", "Private signature mirror via FW"))

    # Data & Private Endpoints
    pg = p.card(434, 480, 314, 134, "postgres", "PostgreSQL v16 ZoneRedundant HA", (
        "GeneralPurpose Standard_D2ds_v4 (128 GiB)",
        "Standby across AZs · 35d PITR + Geo-Backup",
        "Delegated subnet 10.62.2.0/24 + pg-nsg",
        "publicNetworkAccess: Disabled",
    ), stroke=DATA)
    redis = p.card(766, 480, 306, 134, "redis", "Azure Managed Redis HA", (
        "Balanced_B3 · HA Enabled (AZ replication)",
        "Private Endpoint in 10.62.3.0/24 + pe-nsg",
        "TLS 1.2 port 10000 · NoCluster · NoEviction",
    ))
    storage = p.card(1090, 480, 312, 134, "storage", "Blob Storage ZRS + Private EP", (
        "enableStoragePrivateEndpoint=true",
        "publicNetworkAccess: Disabled",
        "allowSharedKeyAccess: false · Defender ON",
        "14d soft delete + version purge",
    ), stroke=OK)

    # Bottom row inside spoke: ACR Premium + Key Vault Premium + Migrate Job
    acr = p.card(434, 636, 314, 118, "acr", "ACR Premium + Private Link", (
        "publicNetworkAccess: Disabled",
        "Export policy disabled · Pinned @sha256",
        "Managed Identity AcrPull only",
    ))
    kv = p.card(766, 636, 306, 118, "keyvault", "Key Vault Premium (HSM) + PE", (
        "FIPS 140-3 L3 HSM · Purge protection",
        "RBAC-only · AuditEvent -> Log Analytics",
        "Operator escrow for LOCAL_KEK / backup key",
    ), stroke=SEC)
    mig = p.card(1090, 636, 312, 118, "worker", "Migrate Job + Private Diagnostics", (
        "Runs inside spoke VNet before rollout",
        "Logs stream via Private Link (AMPLS)",
        "Zero internet-facing management ports",
    ))

    # Flows
    p.flow(users, afd, colour=SYNC, exit=(1, 0.5), entry=(0, 0.5))
    p.badge(292, 154, "1", colour=SYNC)
    p.flow(afd, waf, colour=WARN, exit=(1, 0.5), entry=(0, 0.5), both=True)
    p.flow(afd, web, colour=SYNC, exit=(0.5, 1), entry=(0, 0.3), points=[(500, 222), (425, 222), (425, 383)])
    p.badge(445, 212, "2", colour=SYNC)
    p.flow(web, fw, colour=WARN, kind="dashed", exit=(0, 0.5), entry=(1, 0.5), points=[(404, 401), (404, 352)])
    p.badge(393, 366, "3", colour=WARN)
    p.flow(bastion, pg, colour=TELE, kind="dashed", exit=(1, 0.5), entry=(0, 0.4), points=[(404, 473), (404, 534)])
    p.badge(393, 495, "4", colour=TELE)
    p.flow(web, pg, colour=DATA, exit=(0.35, 1), entry=(0.45, 0))
    p.flow(inngest, redis, colour=ASYNC, exit=(0.5, 1), entry=(0.5, 0))
    p.flow(web, storage, colour=OK, exit=(0.85, 1), entry=(0.2, 0), points=[(717, 466), (1152, 466)])
    p.badge(915, 456, "5", colour=OK)

    p.legend_flows(794, 166, [
        (1, SYNC, "External HTTPS traffic terminates at Azure Front Door Premium (or App Gateway WAF v2) enforcing OWASP DRS 2.1 Prevention."),
        (2, SYNC, "Front Door connects over Azure Private Link to the internal-only Container Apps Environment (zero public ingress IPs)."),
        (3, WARN, "All spoke egress routes via UDR 0.0.0.0/0 through Azure Firewall Premium to explicitly allowlisted FQDN targets only."),
        (4, TELE, "Operators use Entra PIM + Azure Bastion jump host for private PostgreSQL maintenance and quarterly PITR restore drills."),
        (5, OK, "All data-plane traffic (PostgreSQL, Redis, Blob PE, ACR PE, Key Vault PE) stays strictly on private RFC 1918 addresses."),
        (6, SEC, "365-day Log Analytics retention + Microsoft Sentinel SIEM + Azure Policy guardrails align with ISM OFFICIAL: Sensitive / PROTECTED."),
    ])
    return p


# ==============================================================================
# Page 5: Build, Bicep IaC & Safe Upgrade Pipeline
# ==============================================================================
def page_pipeline():
    p = Page("pipeline", "5 Build & upgrade pipeline", 1440, 860)
    p.title(
        "Recruvault on Microsoft Azure: BuildKit image build, Bicep IaC & safe upgrade pipeline",
        "Immutable @sha256 digest pinning, idempotent Bicep convergence, private VNet migrations, and zero-downtime Container Apps cutover.",
    )

    # Row 1: Build & Pin
    p.zone(20, 80, 1400, 210, "Stage 1 · Build, Vulnerability Scan & Immutable Digest Pinning", "No local Docker required — az acr run executes BuildKit natively on linux/amd64 inside customer ACR", colours=Z_USERS)
    s1 = p.card(40, 148, 280, 118, "devops", "1. Source & Quality Gates", ("Git tag / commit SHA", "npm run typecheck + npm test", "Trivy image scan (no .env)"))
    s2 = p.card(368, 148, 310, 118, "acr", "2. ACR BuildKit (acr-build.yaml)", ("az acr run --platform linux/amd64", "Builds target: runner (web)", "Builds target: migrate (drizzle + seed)"), stroke=BRAND)
    s3 = p.card(726, 148, 310, 118, "acr", "3. Private ACR + @sha256 Pin", ("recruvault@sha256:<digest>", "recruvault-migrate@sha256:<digest>", "deploy.sh rejects floating :latest"))
    s4 = p.card(1084, 148, 316, 118, "keyvault", "4. Secrets & What-If Preview", ("chmod 600 .secrets.<env>.env", "Escrow LOCAL_KEK in Key Vault", "az deployment group what-if"))

    # Row 2: Deploy, Migrate, Cutover & Verify
    p.zone(20, 316, 1400, 314, "Stage 2 · Idempotent Bicep Convergence, Private Migration & Zero-Downtime Cutover", "Migrations execute inside the private VNet before new web replicas serve traffic", colours=Z_AZ)
    d1 = p.card(40, 384, 300, 128, "policy", "5. Bicep Deployment (main.bicep)", ("Converges VNet, NSGs, PG, Redis,", "Blob MI RBAC, Container Apps & Job", "Zero drift; repeat runs take 1-2 min"), stroke=BRAND)
    d2 = p.card(384, 384, 310, 128, "worker", "6. Private VNet Migrate Job", ("az containerapp job start", "drizzle-kit migrate (transactional)", "Idempotent AGSVA reference seed"), stroke=AMBER)
    d3 = p.card(738, 384, 310, 128, "aca_env", "7. Container Apps Revision Cutover", ("New revision pulls @sha256 via MI", "Passes Startup /api/live &", "Readiness /api/health before shift"), stroke=OK)
    d4 = p.card(1092, 384, 308, 128, "monitor", "8. 12-Point Verify & Rollback Guard", ("deploy/azure/verify.sh", "Verifies PG/Blob/NSG/HSTS/401", "Log Analytics + App Insights live"))

    p.box(
        40, 534, 1360, 76,
        f'<font color="{AMBER}"><b>Forward-Only Migration & Pre-Upgrade Backup Rule</b></font><br>'
        f'<font style="font-size:11.5px" color="{MUTED}">'
        'Drizzle migrations in drizzle/ are forward-only. Before any schema-changing release: (1) record the running @sha256 digests, '
        '(2) confirm PostgreSQL PITR backup freshness or trigger an on-demand backup, and (3) keep LOCAL_KEK, BETTER_AUTH_SECRET, and customer keys unchanged. '
        'If the migrate job fails, pending SQL rolls back in its transaction and the previous web revision continues serving unaffected.'
        '</font>',
        fill=TINT_AMBER, stroke="#f59e0b",
    )

    p.flow(s1, s2, colour=SYNC, exit=(1, 0.5), entry=(0, 0.5))
    p.flow(s2, s3, colour=SYNC, exit=(1, 0.5), entry=(0, 0.5))
    p.flow(s3, s4, colour=SYNC, exit=(1, 0.5), entry=(0, 0.5))
    p.flow(s4, d1, colour=BRAND, exit=(0.5, 1), entry=(0.5, 0), points=[(1242, 302), (190, 302)])
    p.flow(d1, d2, colour=AMBER, exit=(1, 0.5), entry=(0, 0.5))
    p.flow(d2, d3, colour=OK, exit=(1, 0.5), entry=(0, 0.5))
    p.flow(d3, d4, colour=OK, exit=(1, 0.5), entry=(0, 0.5))

    p.legend_flows(652, 184, [
        (1, SYNC, "BuildKit compiles both the minimal Next.js standalone runner and the isolated migrate image natively on linux/amd64 inside ACR."),
        (2, BRAND, "Immutable @sha256 digests are passed to deploy/azure/main.bicep; deploy.sh aborts if :latest is supplied."),
        (3, AMBER, "recruvault-<env>-migrate executes inside the private VNet subnet (zero public PostgreSQL exposure) and seeds AGSVA levels."),
        (4, OK, "Container Apps shifts traffic only after /api/live (process up) and /api/health (PostgreSQL + Azure Blob MI ready) return 200."),
        (5, TELE, "deploy/azure/verify.sh (and Test-RecruvaultAzure.ps1) validates 12 Azure network, storage, TLS, header, and Inngest controls."),
    ])
    return p


# ==============================================================================
# Page 6: Document Security, Envelope Encryption, Malware Scanning & Shredding
# ==============================================================================
def page_security():
    p = Page("security", "6 Document security & shredding", 1440, 920)
    p.title(
        "Recruvault on Microsoft Azure: document security, envelope encryption & crypto-shredding",
        "Plaintext is sniffed and virus-scanned by ClamAV BEFORE per-document envelope encryption; Azure Blob Storage stores ciphertext only.",
    )

    # Top Lane: Upload -> Scan -> Encrypt -> Store
    p.zone(20, 78, 1400, 290, "Upload, Malware Inspection & Envelope Encryption Pipeline", "No direct browser-to-Blob upload; every byte passes through authenticated server-side inspection", colours=Z_AZ)
    u1 = p.card(38, 144, 240, 118, "browser", "1. Authenticated Upload", ("Resume, cover letter, JD/NDA", "Type/size limits enforced", "Magic-byte content sniffing"))
    u2 = p.card(312, 144, 250, 118, "defender", "2. ClamAV clamd Scan", ("Internal TCP 3310 zINSTREAM", "Scans plaintext bytes inline", "Infected -> rejected & audited", "Outage -> fail-closed refusal"), stroke=WARN)
    u3 = p.card(596, 144, 256, 118, "keys", "3. Envelope Encryption", ("Fresh 256-bit DEK per document", "AES-256-GCM ciphertext", "DEK wrapped by customer key", "(or LOCAL_KEK for JD/NDA links)"), stroke=SEC)
    u4 = p.card(886, 144, 248, 118, "storage", "4. Azure Blob Storage", ("Managed Identity upload", "Opaque key: scope/owner/uuid", "Zero filenames in blob path", "Ciphertext + Azure SSE-256"), stroke=OK)
    u5 = p.card(1168, 144, 234, 118, "defender", "5. Defender for Storage", ("Defense-in-depth alert tier", "StorageWrite/Read/Delete", "logged to Log Analytics"), dashed=True)

    p.box(
        38, 280, 1364, 70,
        f'<font color="{BRAND_DEEP}"><b>Authorised Viewing & Watermarking (src/lib/watermark.ts)</b></font><br>'
        f'<font style="font-size:11.5px" color="{MUTED}">'
        'Authorized reads stream ciphertext from Azure Blob via Managed Identity, unwrap the document DEK in memory using the unlocked customer key, '
        'burn viewer identity + UTC timestamp watermarks into view-only PDFs, and record an append-only hash-chained audit entry in PostgreSQL. No public Blob SAS URLs are ever generated.'
        '</font>',
        fill="#ffffff", stroke=RULE,
    )

    # Bottom Lane: Retention Purge, Account Deletion & Crypto-Shredding
    p.zone(20, 392, 1400, 286, "Retention Purge, Account Deletion & Crypto-Shredding Pipeline", "Single-transaction key destruction + durable storage deletion queue + nightly storage reconciler", colours=Z_SEC)
    r1 = p.card(38, 458, 290, 120, "worker", "6. Retention / Erasure Trigger", ("Scheduled Inngest purge cron", "OR Job-seeker account deletion", "Revokes sessions, passkeys,", "and scoped API/MCP keys"))
    r2 = p.card(368, 458, 300, 120, "postgres", "7. Atomic Crypto-Shredding", ("Single PostgreSQL transaction:", "nullifies wrapped DEKs in data_keys", "Ciphertext becomes immediately", "unrecoverable everywhere"), stroke=WARN)
    r3 = p.card(708, 458, 310, 120, "storage", "8. Durable Blob Deletion Queue", ("Inngest deletes current blob +", "all versions & snapshots", "(AZURE_STORAGE_DELETE_ALL_VERSIONS)", "Retried until verified gone"), stroke=OK)
    r4 = p.card(1058, 458, 344, 120, "loganalytics", "9. Reconciler & Audit Proof", ("storage-reconciler catches orphans", "Progress states tracked cleanly", "Metadata-only hash-chained audit", "survives purge (zero PII)"), stroke=BRAND)

    p.box(
        38, 596, 1364, 66,
        f'<font color="{AMBER}"><b>Important Note on Pre-Deletion Backups</b></font><br>'
        f'<font style="font-size:11.5px" color="{MUTED}">'
        'Automated PostgreSQL PITR backups (14-35 days) and Azure Blob soft-delete (14 days) retain pre-shred copies until their configured retention window expires. '
        'Align postgresBackupRetentionDays and blobSoftDeleteRetentionDays with your agency retention and erasure policy.'
        '</font>',
        fill=TINT_AMBER, stroke="#f59e0b",
    )

    p.flow(u1, u2, colour=SYNC, exit=(1, 0.5), entry=(0, 0.5))
    p.flow(u2, u3, colour=SEC, exit=(1, 0.5), entry=(0, 0.5))
    p.flow(u3, u4, colour=OK, exit=(1, 0.5), entry=(0, 0.5))
    p.flow(u4, u5, colour=TELE, kind="dashed", exit=(1, 0.5), entry=(0, 0.5))

    p.flow(r1, r2, colour=WARN, exit=(1, 0.5), entry=(0, 0.5))
    p.flow(r2, r3, colour=OK, exit=(1, 0.5), entry=(0, 0.5))
    p.flow(r3, r4, colour=BRAND, exit=(1, 0.5), entry=(0, 0.5))

    p.legend_flows(702, 196, [
        (1, SYNC, "Magic-byte sniffing verifies real PDF/DOCX/image content regardless of client-declared MIME type or filename extension."),
        (2, WARN, "ClamAV clamd inspects plaintext bytes BEFORE encryption — because cloud storage scanners cannot inspect client-side ciphertext."),
        (3, SEC, "Each uploaded file gets a unique 256-bit AES-GCM DEK wrapped by the owner's customer key; filenames remain in PostgreSQL only."),
        (4, OK, "Azure Blob Storage receives only ciphertext under opaque UUID paths via container-scoped Managed Identity (zero shared keys)."),
        (5, WARN, "Crypto-shredding destroys wrapped DEKs in one atomic DB transaction; durable deletion + reconciler remove all blob versions."),
        (6, BRAND, "Hash-chained per-organisation audit trail records every view, export, key rotation, and erasure with zero PII stored in logs."),
    ])
    return p


# ==============================================================================
# Page 7: STRIDE Threat Model & Trust Boundaries
# ==============================================================================
def page_threat_model():
    p = Page("threat", "7 STRIDE threat model", 1440, 960)
    p.title(
        "Recruvault on Microsoft Azure: STRIDE threat model & trust boundaries",
        "Eight explicit trust boundaries (TB-1 through TB-8) mapped to architectural mitigations in docs/azure/threat-model.md.",
    )

    # TB-1 External Internet
    p.zone(20, 78, 240, 666, "TB-1 · Untrusted Internet", "External browsers, API clients, bots", colours=Z_WARN, dashed=True, title_colour=WARN)
    t_ext = p.card(34, 146, 212, 92, "users", "External Actors", ("Recruiters, job seekers,", "forwarded-link attackers,", "credential stuffers"))
    t_mcp = p.card(34, 260, 212, 92, "browser", "API / MCP Clients", ("Bearer API keys (rv_...)", "CORS allowlist enforced"))
    p.box(
        34, 376, 212, 348,
        f'<font color="{WARN}"><b>Primary Threats (TB-1)</b></font><br>'
        f'<font style="font-size:11.5px" color="{MUTED}">'
        '• <b>S</b>: Stolen link / brute force<br>&nbsp;&nbsp;-> OTP step-up + DB rate limits<br>'
        '• <b>T</b>: Forged headers / CSRF<br>&nbsp;&nbsp;-> Origin check + TRUSTED_PROXY_HOPS<br>'
        '• <b>I</b>: Malicious PDF/DOCX upload<br>&nbsp;&nbsp;-> Sniffing + ClamAV fail-closed<br>'
        '• <b>D</b>: Request flood<br>&nbsp;&nbsp;-> Front Door WAF + ACA scale<br>'
        '• <b>E</b>: /setup hijack<br>&nbsp;&nbsp;-> 32B BOOTSTRAP_TOKEN + lock'
        '</font>',
        fill="#ffffff", stroke="#fca5a5",
    )

    # TB-2 Edge & Ingress
    p.zone(282, 78, 224, 666, "TB-2 · Edge TLS / WAF", "HTTPS 443 · HSTS · CSP", colours=Z_HUB, dashed=True)
    t_edge = p.card(296, 146, 196, 108, "waf", "ACA HTTPS / Front Door", ("allowInsecure: false", "OWASP DRS 2.1 (PROTECTED)", "X-Forwarded-For stripping"))
    p.box(
        296, 276, 196, 448,
        f'<font color="{BRAND_DEEP}"><b>TB-2 Controls</b></font><br>'
        f'<font style="font-size:11.5px" color="{MUTED}">'
        '• Strict CSP with per-request<br>&nbsp;&nbsp;nonces (no unsafe-inline)<br>'
        '• HSTS 2 years + nosniff<br>'
        '• X-Frame-Options: DENY<br>&nbsp;&nbsp;(SAMEORIGIN on JD view)<br>'
        '• /api/inngest enforces<br>&nbsp;&nbsp;HMAC signing (401 fail)<br>'
        '• /api/webhooks/resend<br>&nbsp;&nbsp;verifies Svix signatures'
        '</font>',
        fill="#ffffff", stroke="#93c5fd",
    )

    # TB-3 Compute Plane
    p.zone(528, 78, 300, 666, "TB-3 · ACA Spoke Compute", "apps-subnet 10.62.0.0/23", colours=Z_VNET, dashed=True)
    t_web = p.card(544, 146, 268, 106, "aca_env", "Web App (Next.js 16)", ("Non-root · read-only compatible", "Data-layer RBAC + tenant checks", "Telemetry PII redaction"))
    t_inn = p.card(544, 272, 268, 92, "worker", "TB-6 · Internal Inngest", ("No public ingress (--no-ui)", "Id-only event payloads (no PII)"))
    t_clm = p.card(544, 384, 268, 92, "defender", "TB-6 · Internal ClamAV", ("TCP 3310 only · Identity=None", "Zero Azure RBAC or secrets"))
    t_key = p.card(544, 496, 268, 114, "keys", "TB-7 · Customer Key Boundary", ("Customer keys never persisted", "in plaintext on server", "Session-unlocked DEK unwrap"), fill=TINT_AMBER, stroke="#f59e0b")
    p.box(
        544, 628, 268, 98,
        f'<font color="{INK}"><b>In-App Tamper Evidence</b></font><br>'
        f'<font style="font-size:11.5px" color="{MUTED}">'
        'Append-only hash-chained audit<br>per org; verifiable on /audit.<br>'
        'No secrets or PII logged.'
        '</font>',
    )

    # TB-4 & TB-5 Data & Storage Plane
    p.zone(850, 78, 286, 666, "TB-4 & TB-5 · Private Data", "Zero public IPs · NSGs", colours=Z_AZ, dashed=True)
    t_pg = p.card(866, 146, 254, 120, "postgres", "TB-4 · Private PostgreSQL", ("10.62.2.0/24 + pg-nsg", "TCP 5432 apps-subnet only", "sslmode=require · PITR", "Field-level encrypted PII"))
    t_rd = p.card(866, 286, 254, 108, "redis", "TB-4 · Private Redis PE", ("10.62.3.0/24 + pe-nsg", "TLS 1.2 port 10000", "Inngest job locks only"))
    t_bl = p.card(866, 414, 254, 130, "storage", "TB-5 · Private Blob Storage", ("allowSharedKeyAccess: false", "Container-scoped MI RBAC", "Ciphertext blobs only", "Firewall Deny / Blob PE"))
    t_obs = p.card(866, 564, 254, 158, "sentinel", "Observability & SIEM", ("Log Analytics + App Insights", "PG / Blob / Redis diagnostics", "Pino redacts tokens, emails,", "OTPs, and API keys"))

    # TB-8 Operator & Supply Chain Plane
    p.zone(1158, 78, 262, 666, "TB-8 · Operator Plane", "Bicep, ACR, Key Vault, Bastion", colours=Z_SEC, dashed=True)
    t_op = p.card(1174, 146, 230, 112, "devops", "Deployer & ACR Supply Chain", ("Pinned @sha256 digests", "Trivy scan · AcrPull MI", "Zero runtime RG roles"))
    t_kv = p.card(1174, 278, 230, 112, "keyvault", "Key Vault Premium Escrow", ("RBAC + purge protection", "AuditEvent -> Log Analytics", "Separate access domain"))
    t_bs = p.card(1174, 410, 230, 112, "bastion", "Entra PIM + Bastion", ("JIT admin DB maintenance", "No standing Contributor", "No public SSH / 5432"))
    t_em = p.card(1174, 542, 230, 112, "acs", "Outbound Email Boundary", ("ACS AU / SMTP / Resend", "No sensitive docs in email", "OTP anti-phishing footer"))

    p.flow(t_ext, t_edge, colour=WARN, exit=(1, 0.5), entry=(0, 0.5))
    p.badge(262, 184, "1", colour=WARN)
    p.flow(t_edge, t_web, colour=SYNC, exit=(1, 0.5), entry=(0, 0.5))
    p.badge(506, 184, "2", colour=SYNC)
    p.flow(t_web, t_pg, colour=DATA, exit=(1, 0.35), entry=(0, 0.45))
    p.badge(830, 184, "3", colour=DATA)
    p.flow(t_web, t_bl, colour=OK, exit=(1, 0.78), entry=(0, 0.35), points=[(840, 228), (840, 460)])
    p.badge(830, 442, "4", colour=OK)
    p.flow(t_inn, t_rd, colour=ASYNC, exit=(1, 0.5), entry=(0, 0.5))
    p.flow(t_op, t_web, colour=SEC, kind="dashed", exit=(0, 0.2), entry=(0.5, 0), points=[(1146, 168), (1146, 68), (678, 68)])
    p.badge(1136, 158, "5", colour=SEC)
    p.flow(t_bs, t_pg, colour=TELE, kind="dashed", exit=(0, 0.5), entry=(1, 0.75), points=[(1146, 466), (1146, 236)])
    p.badge(1136, 230, "6", colour=TELE)

    p.legend_flows(764, 174, [
        (1, WARN, "TB-1 -> TB-2: Untrusted external HTTPS traffic filtered by WAF/TLS, DB-backed auth rate limits, and strict origin checks."),
        (2, SYNC, "TB-2 -> TB-3: Validated HTTPS forwarded to web replicas; RBAC and tenant ownership enforced in src/lib/guards.ts."),
        (3, DATA, "TB-3 -> TB-4: Private VNet SQL & Redis calls enforced by pg-nsg / pe-nsg; PII stored as envelope-encrypted ciphertext."),
        (4, OK, "TB-3 -> TB-5: Container-scoped Managed Identity writes only ClamAV-scanned, envelope-encrypted blobs to private storage."),
        (5, SEC, "TB-8 -> TB-3: Immutable @sha256 images built in ACR and deployed via Bicep; zero runtime control-plane permissions."),
        (6, TELE, "TB-8 -> TB-4: Operator DB access restricted to Entra PIM + Azure Bastion; every access audited in Log Analytics / Sentinel."),
    ])
    return p


def main():
    pages = [
        page_logical(),
        page_network(),
        page_identity(),
        page_protected(),
        page_pipeline(),
        page_security(),
        page_threat_model(),
    ]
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
