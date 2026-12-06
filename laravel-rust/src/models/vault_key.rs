use laravel::model::model;
use laravel::str::Uuid;
use laravel::time::Timestamp;

#[model]
pub struct VaultKey {
    pub id: Uuid,
    pub owner_type: String,
    pub owner_id: Uuid,
    pub version: i32,
    #[default]
    pub status: String,
    #[default]
    pub format_version: i32,
    pub verifier: String,
    pub public_key: String,
    pub private_key_wrapped: Option<String>,
    pub kdf: Option<String>,
    pub kdf_salt: Option<String>,
    pub kdf_params: Option<serde_json::Value>,
    #[default]
    pub enrolled_at: Timestamp,
    pub retired_at: Option<Timestamp>,
}
