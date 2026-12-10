import { z } from "zod";

/**
 * Environment validation. Parsed once at server boot (src/instrumentation.ts)
 * so misconfiguration fails fast with a readable error instead of surfacing as
 * runtime 500s. Never `.parse()` at module import time in files reachable from
 * `next build` — the build runs without runtime env.
 */

const boolish = z
  .enum(["true", "false"])
  .optional()
  .transform((v) => v === "true");

const optionalNonEmpty = z
  .string()
  .optional()
  .transform((v) => (v === "" ? undefined : v));

const schema = z
  .object({
    NODE_ENV: z.enum(["development", "test", "production"]).default("development"),
    DATABASE_URL: z.string().min(1, "DATABASE_URL is required"),
    DATABASE_SSL_CA_FILE: optionalNonEmpty,
    APP_URL: z.string().url().default("http://localhost:3000"),
    BETTER_AUTH_SECRET: z.string().min(32, "BETTER_AUTH_SECRET must be at least 32 chars"),
    LINK_SESSION_SECRET: z.string().min(32).optional(),
    ALLOW_RECRUITER_SIGNUP: boolish,

    // Encryption. Self-managed master key (KEK); no external KMS. Keep it
    // secret and backed up — losing it makes all ciphertext unrecoverable.
    LOCAL_KEK: z
      .string()
      .regex(/^[0-9a-f]{64}$/i, "LOCAL_KEK must be 32 bytes of hex (openssl rand -hex 32)"),
    AWS_REGION: z.string().default("ap-southeast-2"),

    // Storage: s3 (AWS S3 / MinIO / Ceph / StorageGRID) or azure-blob (Azure Blob Storage)
    STORAGE_PROVIDER: z.enum(["s3", "azure-blob"]).optional(),
    S3_BUCKET: optionalNonEmpty,
    S3_ENDPOINT: z.string().url().optional(),
    S3_FORCE_PATH_STYLE: boolish,
    S3_SERVER_SIDE_ENCRYPTION: boolish,
    // Versioned buckets: delete every version and marker, not just the latest.
    S3_DELETE_ALL_VERSIONS: boolish,
    AWS_ACCESS_KEY_ID: optionalNonEmpty,
    AWS_SECRET_ACCESS_KEY: optionalNonEmpty,

    // Azure Blob Storage (Managed Identity via AZURE_STORAGE_ACCOUNT_URL or connection string)
    AZURE_STORAGE_ACCOUNT_URL: z.string().url().optional(),
    AZURE_STORAGE_CONNECTION_STRING: optionalNonEmpty,
    AZURE_STORAGE_CONTAINER_NAME: optionalNonEmpty,
    AZURE_STORAGE_DELETE_ALL_VERSIONS: boolish,
    AZURE_CLIENT_ID: optionalNonEmpty,

    // Scanning
    CLAMAV_HOST: z.string().default("localhost"),
    CLAMAV_PORT: z.coerce.number().int().positive().default(3310),
    SCAN_DISABLED: z.enum(["true", "false"]).optional(),

    // Email: resend | smtp (on-prem relay) | acs (Azure Communication Services)
    EMAIL_PROVIDER: z.enum(["resend", "smtp", "acs"]).optional(),
    EMAIL_FROM: z.string().email().optional(),
    RESEND_API_KEY: optionalNonEmpty,
    RESEND_FROM_EMAIL: z.string().email().optional(),
    RESEND_WEBHOOK_SECRET: optionalNonEmpty,
    SHARED_SENDING_DOMAIN: z.string().default("mail.recruvault.example"),

    // On-prem / enterprise SMTP relay
    SMTP_HOST: optionalNonEmpty,
    SMTP_PORT: z.coerce.number().int().positive().optional(),
    SMTP_SECURE: boolish,
    SMTP_USER: optionalNonEmpty,
    SMTP_PASS: optionalNonEmpty,
    SMTP_TLS_REJECT_UNAUTHORIZED: z.enum(["true", "false"]).optional(),

    // Azure Communication Services Email
    AZURE_COMMUNICATION_CONNECTION_STRING: optionalNonEmpty,
    AZURE_COMMUNICATION_ENDPOINT: z.string().url().optional(),
    ACS_SENDER_ADDRESS: z.string().email().optional(),

    // SMS (optional)
    SMS_ENABLED: boolish,

    // Background jobs. Production uses signed Inngest (Cloud or self-hosted), never the dev server.
    INNGEST_DEV: optionalNonEmpty,
    INNGEST_BASE_URL: z.string().url().optional(),
    INNGEST_EVENT_KEY: optionalNonEmpty,
    INNGEST_SIGNING_KEY: optionalNonEmpty,

    // First-owner bootstrap. Required in production. Never a shared default.
    BOOTSTRAP_TOKEN: optionalNonEmpty,
    BOOTSTRAP_RECOVERY_TOKEN: optionalNonEmpty,
    // Comma-separated browser origins allowed to call /api/v1. Empty means same-origin only.
    API_CORS_ORIGINS: z.string().optional(),
    // Reverse proxies in front of the app that append to X-Forwarded-For.
    // The client address is read that many hops from the right.
    TRUSTED_PROXY_HOPS: z.coerce.number().int().min(0).max(5).default(1),
    PLAYWRIGHT_TEST: z.string().optional(),

    // Observability
    SENTRY_DSN: z.string().url().optional(),
    LOG_LEVEL: z.enum(["fatal", "error", "warn", "info", "debug", "trace"]).optional(),
  })
  .superRefine((val, ctx) => {
    const fail = (path: string, message: string) =>
      ctx.addIssue({ code: z.ZodIssueCode.custom, message, path: [path] });

    const effectiveStorage =
      val.STORAGE_PROVIDER ??
      (!val.S3_BUCKET && (val.AZURE_STORAGE_ACCOUNT_URL || val.AZURE_STORAGE_CONNECTION_STRING)
        ? "azure-blob"
        : "s3");

    if (effectiveStorage === "azure-blob") {
      if (!val.AZURE_STORAGE_CONTAINER_NAME) {
        fail("AZURE_STORAGE_CONTAINER_NAME", "AZURE_STORAGE_CONTAINER_NAME is required for azure-blob storage.");
      }
      if (!val.AZURE_STORAGE_ACCOUNT_URL && !val.AZURE_STORAGE_CONNECTION_STRING) {
        fail(
          "AZURE_STORAGE_ACCOUNT_URL",
          "Set AZURE_STORAGE_ACCOUNT_URL (Managed Identity) or AZURE_STORAGE_CONNECTION_STRING for azure-blob storage.",
        );
      }
    } else if (!val.S3_BUCKET) {
      fail("S3_BUCKET", "S3_BUCKET is required when using S3-compatible storage.");
    }

    if (val.NODE_ENV !== "production") return;

    if (val.SCAN_DISABLED === "true") fail("SCAN_DISABLED", "SCAN_DISABLED must not be true in production.");
    if (val.PLAYWRIGHT_TEST === "1") fail("PLAYWRIGHT_TEST", "PLAYWRIGHT_TEST must not be enabled in production.");
    // Optional: without it /setup refuses every claim. Remove it once setup is done.
    if (val.BOOTSTRAP_TOKEN && val.BOOTSTRAP_TOKEN.length < 32) {
      fail("BOOTSTRAP_TOKEN", "BOOTSTRAP_TOKEN must be at least 32 characters in production.");
    }
    if (val.INNGEST_DEV) fail("INNGEST_DEV", "INNGEST_DEV must not be set in production.");
    if (!val.INNGEST_SIGNING_KEY) fail("INNGEST_SIGNING_KEY", "INNGEST_SIGNING_KEY is required in production.");
    if (!val.INNGEST_EVENT_KEY) fail("INNGEST_EVENT_KEY", "INNGEST_EVENT_KEY is required in production.");

    // Verification, reset, and invitation mail is required for setup and sign-in.
    const effectiveEmail =
      val.EMAIL_PROVIDER ??
      (val.RESEND_API_KEY
        ? "resend"
        : val.SMTP_HOST
          ? "smtp"
          : val.AZURE_COMMUNICATION_CONNECTION_STRING || val.AZURE_COMMUNICATION_ENDPOINT
            ? "acs"
            : "resend");

    const fromAddressConfigured = Boolean(
      val.EMAIL_FROM || val.RESEND_FROM_EMAIL || val.ACS_SENDER_ADDRESS,
    );

    if (effectiveEmail === "smtp") {
      if (!val.SMTP_HOST) fail("SMTP_HOST", "SMTP_HOST is required when EMAIL_PROVIDER=smtp in production.");
      if (!fromAddressConfigured) {
        fail("EMAIL_FROM", "EMAIL_FROM (or RESEND_FROM_EMAIL) is required for SMTP delivery in production.");
      }
      if (val.SMTP_TLS_REJECT_UNAUTHORIZED === "false") {
        fail("SMTP_TLS_REJECT_UNAUTHORIZED", "Disabling SMTP TLS certificate verification is not allowed in production.");
      }
    } else if (effectiveEmail === "acs") {
      if (!val.AZURE_COMMUNICATION_CONNECTION_STRING && !val.AZURE_COMMUNICATION_ENDPOINT) {
        fail(
          "AZURE_COMMUNICATION_ENDPOINT",
          "AZURE_COMMUNICATION_ENDPOINT or AZURE_COMMUNICATION_CONNECTION_STRING is required when EMAIL_PROVIDER=acs.",
        );
      }
      if (!fromAddressConfigured) {
        fail("ACS_SENDER_ADDRESS", "ACS_SENDER_ADDRESS (or EMAIL_FROM) is required for Azure Communication Services email.");
      }
    } else {
      if (!val.RESEND_API_KEY) fail("RESEND_API_KEY", "RESEND_API_KEY is required in production.");
      if (!val.RESEND_FROM_EMAIL && !val.EMAIL_FROM) {
        fail("RESEND_FROM_EMAIL", "RESEND_FROM_EMAIL is required in production.");
      }
    }

    if (!val.APP_URL.startsWith("https://")) fail("APP_URL", "APP_URL must use https in production.");
    const secrets = {
      BETTER_AUTH_SECRET: val.BETTER_AUTH_SECRET,
      LOCAL_KEK: val.LOCAL_KEK,
      BOOTSTRAP_TOKEN: val.BOOTSTRAP_TOKEN,
    };
    for (const [name, value] of Object.entries(secrets)) {
      if (value && lowEntropy(value)) fail(name, `${name} looks like a placeholder. Generate it with openssl rand -hex 32.`);
    }
    const values = Object.values(secrets).filter(Boolean);
    if (new Set(values).size !== values.length) {
      fail("BETTER_AUTH_SECRET", "BETTER_AUTH_SECRET, LOCAL_KEK, and BOOTSTRAP_TOKEN must be different values.");
    }
    const defaults = new Set(["recruvault", "recruvault-secret", "password", "postgres", "changeme"]);
    if (effectiveStorage === "s3") {
      if (val.AWS_ACCESS_KEY_ID && defaults.has(val.AWS_ACCESS_KEY_ID)) {
        fail("AWS_ACCESS_KEY_ID", "Refusing a default object-storage access key in production.");
      }
      if (val.AWS_SECRET_ACCESS_KEY && defaults.has(val.AWS_SECRET_ACCESS_KEY)) {
        fail("AWS_SECRET_ACCESS_KEY", "Refusing a default object-storage secret in production.");
      }
    }
    if (/\/\/recruvault:recruvault@/.test(val.DATABASE_URL) || /:password@/.test(val.DATABASE_URL)) {
      fail("DATABASE_URL", "Refusing a default database password in production.");
    }
  });

/** Repeated or placeholder values, e.g. "00…", "abab…", or a documented example. */
function lowEntropy(value: string): boolean {
  if (/placeholder|changeme|example|test-/i.test(value)) return true;
  return new Set(value.toLowerCase()).size < 10;
}

export type Env = z.infer<typeof schema>;

export function parseEnv(input: Record<string, unknown>) {
  return schema.safeParse(input);
}

let cached: Env | undefined;

/** Parse and memoize the environment. Throws a readable aggregated error. */
export function validateEnv(): Env {
  if (cached) return cached;
  const parsed = parseEnv(process.env);
  if (!parsed.success) {
    const detail = parsed.error.issues
      .map((i) => `  - ${i.path.join(".") || "(root)"}: ${i.message}`)
      .join("\n");
    throw new Error(`Invalid environment configuration:\n${detail}`);
  }
  cached = parsed.data;
  return cached;
}

/** Lazy accessor — validates on first use, never at import time. */
export function getEnv(): Env {
  return validateEnv();
}
