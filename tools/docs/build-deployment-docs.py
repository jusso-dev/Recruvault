#!/usr/bin/env python3
"""Builds the Recruvault Azure and On-Premises branded documentation pack (PDF + editable DOCX)
styled in the Kelpie documentation brand palette (#0f172a, #1d4ed8, #b45309, #f1f5f9).

Outputs to docs/published/:
  - Recruvault-Azure-Deployment-and-Architecture-Guide.{pdf,docx}
  - Recruvault-Azure-Threat-Model-and-Operations-Runbook.{pdf,docx}
  - Recruvault-OnPrem-Deployment-Guide.{pdf,docx}

Usage: python3 tools/docs/build-deployment-docs.py
"""
import os
import re
import shutil
import subprocess
import sys
import tempfile

REPO = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
BUILD = os.path.join(REPO, "tools", "docs", "build-doc.sh")
DESIGN = os.path.join(REPO, "docs", "design")

BOOKS = [
    {
        "output": "Recruvault-Azure-Deployment-and-Architecture-Guide",
        "title": "Recruvault on Microsoft Azure — Deployment & Reference Architecture Guide",
        "running_title": "Recruvault Azure Deployment and Architecture Guide",
        "kicker": "Microsoft Azure Hosting Guide",
        "subtitle": "Azure Container Apps, Private VNet, Managed Identity Blob & PROTECTED Topology",
        "note": "End-to-end Bicep Infrastructure as Code, official Azure architecture diagrams, sizing tiers, verification, and upgrade procedures.",
        "sources": [
            ("docs/azure/reference-architecture.md", "Reference Architecture"),
            ("docs/azure/deployment-guide.md", "Deployment Guide"),
        ],
    },
    {
        "output": "Recruvault-Azure-Threat-Model-and-Operations-Runbook",
        "title": "Recruvault on Microsoft Azure — Threat Model & Operations Runbook",
        "running_title": "Recruvault Azure Threat Model and Operations Runbook",
        "kicker": "Security Architecture & Day-2 Operations",
        "subtitle": "STRIDE Analysis, Least-Privilege RBAC, KQL Telemetry & PITR Recovery Drills",
        "note": "Trust boundaries TB-1 through TB-8, IRAP/PROTECTED hardening checklist, Log Analytics KQL queries, secret rotation, and disaster recovery.",
        "sources": [
            ("docs/azure/threat-model.md", "Threat Model & Least-Privilege Analysis"),
            ("docs/azure/operations-runbook.md", "Operations Runbook"),
        ],
    },
    {
        "output": "Recruvault-OnPrem-Deployment-Guide",
        "title": "Recruvault On-Premises Deployment Guide (RHEL 9 & VMware Tanzu)",
        "running_title": "Recruvault On-Premises Deployment Guide",
        "kicker": "On-Premises Enterprise Hosting Guide",
        "subtitle": "Red Hat Enterprise Linux 9 Containers, OpenShift 4.x & VMware Tanzu (TKG / TAP)",
        "note": "Zero-SaaS self-hosting with Red Hat UBI 9, rootless Podman Quadlet, SELinux, VMware Harbor, Project Contour HTTPProxy, and internal SMTP.",
        "sources": [
            ("docs/onprem/README.md", "On-Premises Overview & Standalone Compose"),
            ("docs/onprem/rhel-containers.md", "Red Hat Enterprise Linux 9 Containers & OpenShift"),
            ("docs/onprem/vmware-tanzu.md", "VMware Tanzu (TKG, vSphere with Tanzu & TAP)"),
        ],
    },
]


def prepare_markdown(rel_path: str, part_heading: str) -> str:
    abs_path = os.path.join(REPO, rel_path)
    src_dir = os.path.dirname(abs_path)
    with open(abs_path, encoding="utf-8") as f:
        lines = f.read().splitlines()

    # Drop the top H1 (replaced by part_heading) and any hand-written Contents list
    body = []
    skip_contents = False
    for line in lines[1:]:
        if line.strip() == "## Contents":
            skip_contents = True
            continue
        if skip_contents and line.startswith("## "):
            skip_contents = False
        if skip_contents:
            continue
        body.append(line)

    out = [f"# {part_heading}", ""]
    fenced = False
    for line in body:
        if line.lstrip().startswith("```"):
            fenced = not fenced
        if not fenced:
            # Strip hand-typed leading section numbers (pandoc numbers sections automatically)
            m = re.match(r"^(#{2,6})\s+(?:\d+(?:\.\d+)*\.?\s+)?(.*)$", line)
            if m:
                line = m.group(1) + " " + m.group(2)

            # Resolve relative image paths cleanly relative to docs/design/ so both WeasyPrint and pandoc DOCX find them
            def fix_img(match):
                alt, target = match.group(1), match.group(2)
                if target.startswith(("http://", "https://", "/")):
                    return match.group(0)
                resolved = os.path.normpath(os.path.join(src_dir, target))
                rel_from_design = os.path.relpath(resolved, DESIGN).replace(os.sep, "/")
                return f"![{alt}]({rel_from_design})"

            line = re.sub(r"!\[([^\]]*)\]\(([^)]+)\)", fix_img, line)
            # Keep link label text for internal relative markdown links that don't resolve inside PDF/Word
            line = re.sub(r"(?<!\!)\[([^\]]+)\]\((?!https?://)[^)]*\)", r"\1", line)
        out.append(line)

    return "\n".join(out) + "\n"


def make_metadata(book: dict) -> str:
    sources_list = ", ".join(f"`{s}`" for s, _ in book["sources"])
    return f'''title: "{book["title"]}"
running-title: "{book["running_title"]}"
kicker: "{book["kicker"]}"
subtitle: "{book["subtitle"]}"
note: "{book["note"]}"
version: "1.0"
date: "10-12-2026"
status: "Published"
lang: en-AU
toc-title: Contents
control: |
  ## Document control

  | Item | Value |
  |---|---|
  | Product | Recruvault (Open-Source Secure Hiring Workspace) |
  | Version | 1.0 |
  | Date | 10-12-2026 |
  | Status | Published |
  | Classification | OFFICIAL: Sensitive (Maximum Handling) |
  | Design System | Kelpie House Brand Palette (`#0F172A` Navy · `#1D4ED8` Action Blue · `#B45309` Amber) |
  | Markdown Sources | {sources_list} |
  | Rebuild Command | `python3 tools/docs/build-deployment-docs.py` |

  All Bicep templates, Kubernetes manifests, Podman Quadlet units, environment variables, and official Microsoft Azure architecture diagrams match the Recruvault repository at this version.
'''


def main():
    for book in BOOKS:
        work = tempfile.mkdtemp(prefix="recruvault-doc-")
        try:
            for idx, (rel_path, heading) in enumerate(book["sources"], start=1):
                md = prepare_markdown(rel_path, heading)
                with open(os.path.join(work, f"{idx:02d}-part.md"), "w", encoding="utf-8") as f:
                    f.write(md)
            with open(os.path.join(work, "metadata.yaml"), "w", encoding="utf-8") as f:
                f.write(make_metadata(book))
            res = subprocess.run([BUILD, work, book["output"]], cwd=REPO, capture_output=True, text=True)
            if res.returncode != 0:
                sys.stderr.write(res.stdout + "\n" + res.stderr + "\n")
                sys.exit(res.returncode)
            print(res.stdout.strip())
        finally:
            shutil.rmtree(work, ignore_errors=True)


if __name__ == "__main__":
    main()
