import "server-only";
import { randomUUID } from "crypto";
import {
  S3Client,
  PutObjectCommand,
  GetObjectCommand,
  DeleteObjectCommand,
  DeleteObjectsCommand,
  HeadBucketCommand,
  ListObjectsV2Command,
  ListObjectVersionsCommand,
} from "@aws-sdk/client-s3";
import { BlobServiceClient, type ContainerClient } from "@azure/storage-blob";
import { DefaultAzureCredential } from "@azure/identity";
import type { Readable } from "stream";

/**
 * Document storage: supports S3-compatible object stores (AWS S3, MinIO,
 * Ceph RGW, NetApp StorageGRID) and Microsoft Azure Blob Storage (Managed
 * Identity via DefaultAzureCredential or connection-string fallback).
 *
 * Uploads buffer through the app server so every file is content-sniffed and
 * virus-scanned before it becomes visible; reads stream through an authorised
 * route. Originals are never exposed through a public path, and there is no
 * direct browser-to-storage access.
 *
 * New objects hold application ciphertext (see document-protect.ts); storage-
 * side encryption is an additional layer, not the document envelope.
 */

export type StorageProvider = "s3" | "azure-blob";

export function resolveStorageProvider(env: NodeJS.ProcessEnv = process.env): StorageProvider {
  if (env.STORAGE_PROVIDER === "azure-blob") return "azure-blob";
  if (env.STORAGE_PROVIDER === "s3") return "s3";
  if (
    !env.S3_BUCKET &&
    (env.AZURE_STORAGE_ACCOUNT_URL || env.AZURE_STORAGE_CONNECTION_STRING)
  ) {
    return "azure-blob";
  }
  return "s3";
}

function s3Bucket(): string {
  return process.env.S3_BUCKET ?? "recruvault-documents";
}

function shouldUseS3ServerSideEncryption(): boolean {
  return process.env.S3_SERVER_SIDE_ENCRYPTION
    ? process.env.S3_SERVER_SIDE_ENCRYPTION === "true"
    : !process.env.S3_ENDPOINT;
}

function deleteAllVersions(): boolean {
  return (
    process.env.S3_DELETE_ALL_VERSIONS === "true" ||
    process.env.AZURE_STORAGE_DELETE_ALL_VERSIONS === "true"
  );
}

let s3: S3Client | undefined;
function s3Client(): S3Client {
  s3 ??= new S3Client({
    region: process.env.AWS_REGION ?? "ap-southeast-2",
    ...(process.env.S3_ENDPOINT
      ? {
          endpoint: process.env.S3_ENDPOINT,
          forcePathStyle: process.env.S3_FORCE_PATH_STYLE === "true",
        }
      : {}),
  });
  return s3;
}

let azureContainer: ContainerClient | undefined;
function azureContainerClient(): ContainerClient {
  if (azureContainer) return azureContainer;
  const containerName = process.env.AZURE_STORAGE_CONTAINER_NAME ?? "recruvault-documents";
  const connectionString = process.env.AZURE_STORAGE_CONNECTION_STRING;
  const accountUrl = process.env.AZURE_STORAGE_ACCOUNT_URL;

  let serviceClient: BlobServiceClient;
  if (connectionString) {
    serviceClient = BlobServiceClient.fromConnectionString(connectionString);
  } else if (accountUrl) {
    const credential = new DefaultAzureCredential(
      process.env.AZURE_CLIENT_ID
        ? { managedIdentityClientId: process.env.AZURE_CLIENT_ID }
        : undefined,
    );
    serviceClient = new BlobServiceClient(accountUrl, credential);
  } else {
    throw new Error(
      "Azure Blob Storage requires AZURE_STORAGE_ACCOUNT_URL (Managed Identity) or AZURE_STORAGE_CONNECTION_STRING.",
    );
  }

  azureContainer = serviceClient.getContainerClient(containerName);
  return azureContainer;
}

/** Reset memoised clients (used by unit tests). */
export function _resetStorageClientsForTest(): void {
  s3 = undefined;
  azureContainer = undefined;
}

export function newStorageKey(scope: "org" | "wallet", ownerId: string, fileName: string) {
  const safe = fileName.replace(/[^\w.-]+/g, "_").slice(-80);
  return `${scope}/${ownerId}/${randomUUID()}/${safe}`;
}

/** Opaque object name. The original filename stays in the database, not the object key. */
export function opaqueStorageKey(scope: "org" | "wallet", ownerId: string) {
  return `${scope}/${ownerId}/${randomUUID()}`;
}

/** Server-side upload (small files pass through the app server). */
export async function putObjectBytes(
  storageKey: string,
  bytes: Buffer,
  contentType: string,
): Promise<void> {
  if (resolveStorageProvider() === "azure-blob") {
    const blob = azureContainerClient().getBlockBlobClient(storageKey);
    await blob.uploadData(bytes, {
      blobHTTPHeaders: { blobContentType: contentType },
    });
    return;
  }

  await s3Client().send(
    new PutObjectCommand({
      Bucket: s3Bucket(),
      Key: storageKey,
      Body: bytes,
      ContentType: contentType,
      // AWS S3 supports SSE-S3 without further configuration. Local MinIO does
      // not unless a KMS is configured, so compatible endpoints can opt in via
      // S3_SERVER_SIDE_ENCRYPTION=true.
      ...(shouldUseS3ServerSideEncryption() ? { ServerSideEncryption: "AES256" as const } : {}),
    }),
  );
}

/** Server-side stream for in-browser rendering through an authorised route. */
export async function getObjectStream(storageKey: string): Promise<{
  body: Readable;
  contentType?: string;
  contentLength?: number;
}> {
  if (resolveStorageProvider() === "azure-blob") {
    const blob = azureContainerClient().getBlobClient(storageKey);
    const out = await blob.download(0);
    if (!out.readableStreamBody) {
      throw new Error(`Azure Blob download returned empty stream for key ${storageKey}`);
    }
    return {
      body: out.readableStreamBody as Readable,
      contentType: out.contentType,
      contentLength: out.contentLength,
    };
  }

  const out = await s3Client().send(
    new GetObjectCommand({ Bucket: s3Bucket(), Key: storageKey }),
  );
  return {
    body: out.Body as Readable,
    contentType: out.ContentType,
    contentLength: out.ContentLength,
  };
}

export async function getObjectBytes(storageKey: string): Promise<Buffer> {
  if (resolveStorageProvider() === "azure-blob") {
    const blob = azureContainerClient().getBlobClient(storageKey);
    return blob.downloadToBuffer(0);
  }

  const out = await s3Client().send(
    new GetObjectCommand({ Bucket: s3Bucket(), Key: storageKey }),
  );
  return Buffer.from(await out.Body!.transformToByteArray());
}

export async function listObjects(prefix?: string): Promise<{ key: string; lastModified?: Date }[]> {
  if (resolveStorageProvider() === "azure-blob") {
    const objects: { key: string; lastModified?: Date }[] = [];
    for await (const item of azureContainerClient().listBlobsFlat({ prefix })) {
      objects.push({ key: item.name, lastModified: item.properties.lastModified });
    }
    return objects;
  }

  const objects: { key: string; lastModified?: Date }[] = [];
  let token: string | undefined;
  do {
    const out = await s3Client().send(
      new ListObjectsV2Command({
        Bucket: s3Bucket(),
        Prefix: prefix,
        ContinuationToken: token,
      }),
    );
    for (const item of out.Contents ?? []) {
      if (item.Key) objects.push({ key: item.Key, lastModified: item.LastModified });
    }
    token = out.IsTruncated ? out.NextContinuationToken : undefined;
  } while (token);
  return objects;
}

export async function listObjectKeys(): Promise<string[]> {
  return (await listObjects()).map((o) => o.key);
}

/** Readiness probe: the bucket/container is reachable with the configured credentials. Never throws. */
export async function storageReady(): Promise<boolean> {
  try {
    if (resolveStorageProvider() === "azure-blob") {
      // Bounded so a hung endpoint fails the probe instead of stalling it.
      return await azureContainerClient().exists({
        abortSignal: AbortSignal.timeout(3000),
      });
    }
    await s3Client().send(new HeadBucketCommand({ Bucket: s3Bucket() }), {
      abortSignal: AbortSignal.timeout(3000),
    });
    return true;
  } catch {
    return false;
  }
}

/** True when the object store reports the key (not the bucket/container) as absent. */
export function isMissingObjectError(error: unknown): boolean {
  const e = error as {
    name?: string;
    Code?: string;
    code?: string;
    statusCode?: number;
    $metadata?: { httpStatusCode?: number };
  };
  return (
    e?.name === "NoSuchKey" ||
    e?.name === "NotFound" ||
    e?.Code === "NoSuchKey" ||
    e?.code === "BlobNotFound" ||
    (e?.statusCode === 404 && e?.code !== "ContainerNotFound") ||
    (e?.$metadata?.httpStatusCode === 404 && e?.name !== "NoSuchBucket")
  );
}

export async function deleteObject(storageKey: string): Promise<void> {
  if (resolveStorageProvider() === "azure-blob") {
    const container = azureContainerClient();
    const blob = container.getBlobClient(storageKey);
    if (deleteAllVersions()) {
      for await (const item of container.listBlobsFlat({
        prefix: storageKey,
        includeVersions: true,
        includeSnapshots: true,
      })) {
        if (item.name !== storageKey) continue;
        if (item.versionId && !item.isCurrentVersion) {
          await blob.withVersion(item.versionId).deleteIfExists();
        }
      }
    }
    await blob.deleteIfExists({ deleteSnapshots: "include" });
    return;
  }

  if (!deleteAllVersions()) {
    await s3Client().send(new DeleteObjectCommand({ Bucket: s3Bucket(), Key: storageKey }));
    return;
  }
  let keyMarker: string | undefined;
  let versionMarker: string | undefined;
  do {
    const out = await s3Client().send(
      new ListObjectVersionsCommand({
        Bucket: s3Bucket(),
        Prefix: storageKey,
        KeyMarker: keyMarker,
        VersionIdMarker: versionMarker,
      }),
    );
    const versions = [...(out.Versions ?? []), ...(out.DeleteMarkers ?? [])]
      .filter((v) => v.Key === storageKey && v.VersionId)
      .map((v) => ({ Key: storageKey, VersionId: v.VersionId }));
    if (versions.length > 0) {
      const res = await s3Client().send(
        new DeleteObjectsCommand({ Bucket: s3Bucket(), Delete: { Objects: versions, Quiet: true } }),
      );
      if (res.Errors?.length) throw new Error(`Version delete failed: ${res.Errors[0].Code ?? "unknown"}`);
    }
    keyMarker = out.IsTruncated ? out.NextKeyMarker : undefined;
    versionMarker = out.IsTruncated ? out.NextVersionIdMarker : undefined;
  } while (keyMarker);
}
