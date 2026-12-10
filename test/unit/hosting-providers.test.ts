import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { parseEnv } from "@/lib/env";
import { isMissingObjectError, resolveStorageProvider } from "@/lib/storage";
import { resolveEmailProvider } from "@/lib/email";

const prodBase = {
  NODE_ENV: "production",
  APP_URL: "https://recruvault.agency.gov.au",
  DATABASE_URL: "postgres://rvadmin:S3cur3Uniqu3Pass!@pg.private.postgres.database.azure.com:5432/recruvault?sslmode=require",
  BETTER_AUTH_SECRET: "3f9c1a7e5b2d8046c9e1f3a5b7d90c2e4f6a8b0c1d3e5f7091a2b3c4d5e6f708",
  LOCAL_KEK: "9a8b7c6d5e4f30211f2e3d4c5b6a79880a1b2c3d4e5f60718293a4b5c6d7e8f9",
  INNGEST_BASE_URL: "http://recruvault-prod-inngest:8288",
  INNGEST_SIGNING_KEY: "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef",
  INNGEST_EVENT_KEY: "fedcba9876543210fedcba9876543210fedcba9876543210fedcba9876543210",
};

describe("Azure and On-Prem hosting configuration", () => {
  beforeEach(() => vi.unstubAllEnvs());
  afterEach(() => vi.unstubAllEnvs());

  it("validates Azure Managed Identity Blob + ACS Email production configuration", () => {
    const res = parseEnv({
      ...prodBase,
      STORAGE_PROVIDER: "azure-blob",
      AZURE_STORAGE_ACCOUNT_URL: "https://recruvaultprodstabc123.blob.core.windows.net",
      AZURE_STORAGE_CONTAINER_NAME: "recruvault-documents",
      EMAIL_PROVIDER: "acs",
      AZURE_COMMUNICATION_ENDPOINT: "https://recruvault-prod-acs.australia.communication.azure.com",
      ACS_SENDER_ADDRESS: "DoNotReply@recruvault.agency.gov.au",
    });
    expect(res.success).toBe(true);
  });

  it("validates on-prem RHEL/Tanzu MinIO S3 + SMTP relay production configuration", () => {
    const res = parseEnv({
      ...prodBase,
      STORAGE_PROVIDER: "s3",
      S3_BUCKET: "recruvault-documents",
      S3_ENDPOINT: "https://storage.corp.internal:9000",
      S3_FORCE_PATH_STYLE: "true",
      AWS_ACCESS_KEY_ID: "rv-onprem-app-key",
      AWS_SECRET_ACCESS_KEY: "rv-onprem-app-secret-value",
      EMAIL_PROVIDER: "smtp",
      SMTP_HOST: "smtp-relay.corp.internal",
      SMTP_PORT: "587",
      EMAIL_FROM: "no-reply@recruvault.corp.internal",
      DATABASE_SSL_CA_FILE: "/etc/ssl/certs/enterprise-ca.pem",
    });
    expect(res.success).toBe(true);
  });

  it("rejects incomplete Azure Blob or insecure SMTP TLS in production", () => {
    expect(
      parseEnv({
        ...prodBase,
        STORAGE_PROVIDER: "azure-blob",
        AZURE_STORAGE_CONTAINER_NAME: "recruvault-documents",
        EMAIL_PROVIDER: "smtp",
        SMTP_HOST: "smtp.corp.internal",
        EMAIL_FROM: "no-reply@corp.internal",
      }).success,
    ).toBe(false);

    expect(
      parseEnv({
        ...prodBase,
        STORAGE_PROVIDER: "s3",
        S3_BUCKET: "recruvault-documents",
        EMAIL_PROVIDER: "smtp",
        SMTP_HOST: "smtp.corp.internal",
        SMTP_TLS_REJECT_UNAUTHORIZED: "false",
        EMAIL_FROM: "no-reply@corp.internal",
      }).success,
    ).toBe(false);
  });

  it("resolves storage and email providers deterministically", () => {
    expect(resolveStorageProvider({ NODE_ENV: "test", AZURE_STORAGE_ACCOUNT_URL: "https://x.blob.core.windows.net" })).toBe("azure-blob");
    expect(resolveStorageProvider({ NODE_ENV: "test", S3_BUCKET: "docs" })).toBe("s3");
    expect(resolveStorageProvider({ NODE_ENV: "test", STORAGE_PROVIDER: "azure-blob", S3_BUCKET: "docs" })).toBe("azure-blob");

    expect(resolveEmailProvider({ NODE_ENV: "test", SMTP_HOST: "mail.internal" })).toBe("smtp");
    expect(resolveEmailProvider({ NODE_ENV: "test", AZURE_COMMUNICATION_ENDPOINT: "https://acs.example" })).toBe("acs");
    expect(resolveEmailProvider({ NODE_ENV: "test", RESEND_API_KEY: "re_123" })).toBe("resend");
    expect(resolveEmailProvider({ NODE_ENV: "test", EMAIL_PROVIDER: "smtp", RESEND_API_KEY: "re_123" })).toBe("smtp");
  });

  it("identifies both S3 and Azure Blob missing-object errors without masking missing buckets/containers", () => {
    expect(isMissingObjectError({ name: "NoSuchKey" })).toBe(true);
    expect(isMissingObjectError({ code: "BlobNotFound", statusCode: 404 })).toBe(true);
    expect(isMissingObjectError({ code: "ContainerNotFound", statusCode: 404 })).toBe(false);
    expect(isMissingObjectError({ name: "NoSuchBucket", $metadata: { httpStatusCode: 404 } })).toBe(false);
  });
});
