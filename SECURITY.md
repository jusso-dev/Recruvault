# Security maintenance

Recruvault handles candidate career documents and self-declared clearance
information. It must not collect classified material, identity documents,
right-to-work evidence, or police-check documents. The
[release checklist](https://github.com/jusso-dev/Recruvault/issues/37) records
security requirements that are still open. Customer keys are enrolled per organisation and job seeker. The server can unwrap a key while that session or API credential is unlocked. A database copy without the unlock secret does not reveal new envelopes. Legacy rows and secure-link render delegation still depend on `LOCAL_KEK`. Details and the restore procedure are in [docs/encryption.md](docs/encryption.md) and [docs/operations.md](docs/operations.md).

## Browser security policy

The nonce-based Content Security Policy is enforced in production from the
start. There was no report-only phase and there is no violation-report
endpoint: the production browser tests (`playwright.prod.config.ts`, run in
CI's production smoke job) load the pages with the enforced policy and fail on
any violation, so there are no reports to collect or sanitise. The policy,
caching, document framing, and CORS rules are described in
[docs/operations.md](docs/operations.md#browser-security-policy).

Remaining allowances, owned by the maintainer (@jusso-dev):

| Allowance | Why it is needed | Remove when |
| --- | --- | --- |
| `script-src 'strict-dynamic'` | Next.js loads route chunks from its nonced runtime. Trust passes to scripts those scripts insert; parser-inserted scripts without the nonce, including same-origin ones, stay blocked. | Next.js can load every chunk under a hash or SRI policy without dynamic insertion. |
| `img-src data: blob:` | Kept from the Next.js reference policy for image sources that stylesheets or libraries may inline. No application code creates them today, and images cannot run script. | The production browser test covers every page (seeker pages are not yet covered) and shows none are needed. |
| `frame-ancestors 'self'` and `X-Frame-Options: SAMEORIGIN` on `/api/documents/<id>/view` only | The secure-link response page shows the job description PDF in a same-origin iframe. All other responses deny framing. | The job description is rendered without a frame (for example, a page-image viewer). |
| Development only: `'unsafe-eval'` and `ws:` | React debugging and hot reload in `next dev`. Never sent when `NODE_ENV=production`. | Not applicable to production. |

`style-src` has no `unsafe-inline` allowance. Inline style attributes are
avoided; styles come from stylesheets or nonced style elements.

## Dependency updates

Use the committed npm lockfiles for both the application and `mcp/`. Docker
builds use `npm ci` and must fail on installation errors. Environment files
are excluded from the Docker context; supply deployment secrets at runtime.
The runtime and migrate images patch Alpine packages and omit npm, Yarn, and
Corepack. Scan both final images as well as the development lockfile.

Run the following after dependency changes:

```sh
npm ci
npm run lint
npm run typecheck
npm test
npm run build
npm run test:integration
npm audit
npm audit --omit=dev
npm --prefix mcp ci
npm --prefix mcp audit
node --check mcp/index.mjs
npm --prefix mcp test
```

Integration tests use a disposable PostgreSQL database: set
`INTEGRATION_DATABASE_URL` to an admin connection on a throwaway server, or let
them start a Testcontainers PostgreSQL (requires Docker). A suite that cannot
reach its database fails rather than skipping.

CI runs lint, typecheck, unit tests, the migration drift check, a production
build, the PostgreSQL/object-store integration suites, the browser suite, a
production-mode smoke test (`scripts/smoke-production.mjs`: security headers,
secure session cookies, and refusal to start with test switches), and the MCP
audit. CI audits runtime dependencies and reports the full development audit.
Trivy scans both lockfiles including development dependencies and the
`runner` and `migrate` images. It uploads every high/critical
finding, including unfixed ones, to code scanning and fails only on findings
that have a fixed version. The image job also fails if any layer contains an
`.env` file. Base images and Compose services are pinned by digest.
Dependabot covers both npm projects, GitHub Actions, Dockerfiles, and Compose.
Repository-level alert settings are separate from this configuration.

[docs/dependency-alerts.md](docs/dependency-alerts.md) maps every code-scanning
alert to the version that fixed it or to its unresolved status.

## Temporary dependency overrides

- esbuild is pinned to 0.28.2 to avoid the legacy version pulled by
  `@esbuild-kit/core-utils` and
  [GHSA-67mh-4wv8-2f99](https://github.com/advisories/GHSA-67mh-4wv8-2f99).
  Drizzle Kit still declares the legacy loader dependency. Check TypeScript
  configuration loading, migration generation, and migration execution when
  changing this override. The same version also satisfies the current Vite
  optional peer dependency; validate the test runner and build tools together.
- `laravel-rust` overrides vgpu's exact `@modelcontextprotocol/server` 2.0.0
  pin to ^2.4.0 (GHSA-f897-62hf-6gxq and related MCP server advisories). vgpu
  imports only `McpServer` and `serveStdio`. Remove once vgpu ships a patched
  range.

The `inngest-cli` npm package is not a dependency. Its installer needs tar 7,
and every tar 7 release has advisories fixed only in tar 8, which changed the
streaming `extract()` API the installer uses. The browser suite runs the
digest-pinned `inngest/inngest` image from `docker-compose.yml` instead.

`laravel-rust/Cargo.toml` turns off the AWS SDK `rustls` feature, which pulled
the legacy hyper 0.14 / rustls 0.21 client and rustls-webpki 0.101
(GHSA-82j2-j2ch-gfr8). The SDK's `default-https-client` stays on.

Remove the esbuild override once Drizzle's legacy loader dependency is removed
or updated. Do not apply `npm audit fix --force` without reviewing the
proposed changes; it can suggest incompatible downgrades of Next.js lint
configuration and database tooling.

## Unresolved upstream findings

The braces 3.0.3 advisory (GHSA-vfj7-8cjw-p6xm) was withdrawn by GitHub on
23 October 2026. braces 3.0.3 is still the latest release and is still in the
Next.js ESLint tooling chain; it is no longer reported by audits.

As assessed on 3 November 2026, the full development audit reports minimatch
3.1.5 ([GHSA-g3hv-75wg-m249](https://github.com/advisories/GHSA-g3hv-75wg-m249),
moderate). ESLint and its React/import/a11y plugins call the minimatch 3 API,
and the patched 11.x line is not a drop-in replacement. Lint only trusted
repository inputs; this restriction is a mitigation, not a fix. Other
glob/minimatch consumers are overridden to patched releases:
`@sentry/bundler-plugins`, `rimraf` (runtime, via Inngest telemetry), and
`archiver-utils`, `readdir-glob`, `@typescript-eslint/typescript-estree`
(development). Remove each override once its upstream range includes a patched
version.

Track this and other scan findings in
[the dependency-remediation issue](https://github.com/jusso-dev/Recruvault/issues/36).
Do not dismiss GitHub alerts or suppress audit output to represent an unfixed
dependency as secure. Re-check official Next.js security announcements and
the npm stable tag immediately before deployment, including security releases
announced but not yet published at the time of an earlier upgrade.

GitHub alert status reflects scans of committed branches. A successful local
audit does not close default-branch alerts until the fixes are merged and
scanned.
