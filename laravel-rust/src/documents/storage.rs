//! Document storage: a private S3 bucket with no public access. Uploads buffer through the app so
//! every file is sniffed and scanned before it's stored, and reads stream through an authorised
//! route. Objects hold application ciphertext; server-side encryption is an extra layer.
//!
//! Laravel's `s3` disk can't set server-side encryption or delete every version of a key, so
//! this talks to the AWS SDK directly with the TypeScript app's `S3_*` settings.

use aws_sdk_s3::Client;
use aws_sdk_s3::primitives::ByteStream;
use aws_sdk_s3::types::{Delete, ObjectIdentifier, ServerSideEncryption};
use laravel::config::Section;
use laravel::str::Uuid;
use tokio::sync::OnceCell;

#[derive(Clone, Section)]
pub struct StorageConfig {
    #[env("S3_BUCKET", default = "recruvault-documents")]
    pub bucket: String,
    #[env("AWS_REGION", default = "ap-southeast-2")]
    pub region: String,
    #[env("S3_ENDPOINT")]
    pub endpoint: Option<String>,
    #[env("S3_FORCE_PATH_STYLE", default = false)]
    pub force_path_style: bool,
    /// Defaults on for AWS and off for custom endpoints such as MinIO without a KMS.
    #[env("S3_SERVER_SIDE_ENCRYPTION")]
    pub server_side_encryption: Option<bool>,
    /// On a versioned bucket a plain delete only adds a marker; this removes every version.
    #[env("S3_DELETE_ALL_VERSIONS", default = false)]
    pub delete_all_versions: bool,
    /// Static keys from the app's own environment. When unset, the SDK's default chain (an
    /// instance or task role) applies.
    #[env("AWS_ACCESS_KEY_ID")]
    pub access_key_id: Option<String>,
    #[env("AWS_SECRET_ACCESS_KEY")]
    pub secret_access_key: Option<String>,
}

impl StorageConfig {
    fn current() -> Self {
        laravel::config().section::<Self>().clone()
    }

    fn sse(&self) -> bool {
        self.server_side_encryption.unwrap_or(self.endpoint.is_none())
    }
}

static CLIENT: OnceCell<Client> = OnceCell::const_new();

async fn client() -> &'static Client {
    CLIENT
        .get_or_init(|| async {
            let config = StorageConfig::current();
            let shared = aws_config::from_env()
                .region(aws_config::Region::new(config.region.clone()))
                .load()
                .await;
            let mut builder = aws_sdk_s3::config::Builder::from(&shared).force_path_style(config.force_path_style);
            if let (Some(id), Some(secret)) = (
                config.access_key_id.as_deref().filter(|v| !v.is_empty()),
                config.secret_access_key.as_deref().filter(|v| !v.is_empty()),
            ) {
                builder = builder.credentials_provider(aws_sdk_s3::config::Credentials::new(
                    id,
                    secret,
                    None,
                    None,
                    "recruvault-env",
                ));
            }
            if let Some(endpoint) = &config.endpoint {
                builder = builder.endpoint_url(endpoint);
            }
            Client::from_conf(builder.build())
        })
        .await
}

fn storage_error(error: impl std::fmt::Display) -> laravel::Error {
    laravel::Error::msg(format!("Object storage failed: {error}"))
}

/// A missing object, as opposed to a missing bucket or an access failure.
#[derive(Debug, thiserror::Error)]
#[error("The stored object is missing.")]
pub struct MissingObject;

#[derive(Clone, Copy)]
pub enum Scope {
    Org,
    Wallet,
}

impl Scope {
    fn prefix(self) -> &'static str {
        match self {
            Scope::Org => "org",
            Scope::Wallet => "wallet",
        }
    }
}

/// Opaque object name: the original filename stays in the database, not the key.
pub fn opaque_key(scope: Scope, owner_id: Uuid) -> String {
    format!("{}/{owner_id}/{}", scope.prefix(), laravel::str::uuid())
}

pub async fn put(key: &str, bytes: Vec<u8>, content_type: &str) -> laravel::Result<()> {
    let config = StorageConfig::current();
    let mut request = client()
        .await
        .put_object()
        .bucket(&config.bucket)
        .key(key)
        .body(ByteStream::from(bytes))
        .content_type(content_type);
    if config.sse() {
        request = request.server_side_encryption(ServerSideEncryption::Aes256);
    }

    request.send().await.map_err(storage_error)?;
    Ok(())
}

pub async fn get(key: &str) -> laravel::Result<Vec<u8>> {
    let config = StorageConfig::current();
    let output = match client().await.get_object().bucket(&config.bucket).key(key).send().await {
        Ok(output) => output,
        Err(error) if error.as_service_error().is_some_and(|e| e.is_no_such_key()) => return Err(MissingObject.into()),
        Err(error) => return Err(storage_error(error)),
    };

    Ok(output
        .body
        .collect()
        .await
        .map_err(storage_error)?
        .into_bytes()
        .to_vec())
}

pub async fn list(prefix: Option<&str>) -> laravel::Result<Vec<(String, Option<i64>)>> {
    let config = StorageConfig::current();
    let mut objects = Vec::new();
    let mut token = None;

    loop {
        let output = client()
            .await
            .list_objects_v2()
            .bucket(&config.bucket)
            .set_prefix(prefix.map(str::to_owned))
            .set_continuation_token(token)
            .send()
            .await
            .map_err(storage_error)?;
        for item in output.contents() {
            if let Some(key) = item.key() {
                objects.push((key.to_owned(), item.last_modified().map(|at| at.secs())));
            }
        }
        token = output
            .next_continuation_token()
            .map(str::to_owned)
            .filter(|_| output.is_truncated() == Some(true));
        if token.is_none() {
            return Ok(objects);
        }
    }
}

/// Readiness probe, bounded so a hung endpoint fails rather than stalls. Never errors.
pub async fn ready() -> bool {
    let config = StorageConfig::current();
    let probe = client().await.head_bucket().bucket(&config.bucket).send();
    matches!(
        tokio::time::timeout(std::time::Duration::from_secs(3), probe).await,
        Ok(Ok(_))
    )
}

pub async fn delete(key: &str) -> laravel::Result<()> {
    let config = StorageConfig::current();
    let client = client().await;

    if !config.delete_all_versions {
        client
            .delete_object()
            .bucket(&config.bucket)
            .key(key)
            .send()
            .await
            .map_err(storage_error)?;
        return Ok(());
    }

    let (mut key_marker, mut version_marker) = (None, None);
    loop {
        let output = client
            .list_object_versions()
            .bucket(&config.bucket)
            .prefix(key)
            .set_key_marker(key_marker)
            .set_version_id_marker(version_marker)
            .send()
            .await
            .map_err(storage_error)?;

        let versions: Vec<ObjectIdentifier> = output
            .versions()
            .iter()
            .filter(|v| v.key() == Some(key))
            .filter_map(|v| v.version_id())
            .chain(
                output
                    .delete_markers()
                    .iter()
                    .filter(|m| m.key() == Some(key))
                    .filter_map(|m| m.version_id()),
            )
            .filter_map(|version| ObjectIdentifier::builder().key(key).version_id(version).build().ok())
            .collect();

        if !versions.is_empty() {
            let delete = Delete::builder()
                .set_objects(Some(versions))
                .quiet(true)
                .build()
                .map_err(storage_error)?;
            let result = client
                .delete_objects()
                .bucket(&config.bucket)
                .delete(delete)
                .send()
                .await
                .map_err(storage_error)?;
            if let Some(error) = result.errors().first() {
                return Err(laravel::Error::msg(format!(
                    "Version delete failed: {}",
                    error.code().unwrap_or("unknown")
                )));
            }
        }

        if output.is_truncated() != Some(true) {
            return Ok(());
        }
        key_marker = output.next_key_marker().map(str::to_owned);
        version_marker = output.next_version_id_marker().map(str::to_owned);
    }
}

pub fn is_missing(error: &laravel::Error) -> bool {
    error.is::<MissingObject>()
}
