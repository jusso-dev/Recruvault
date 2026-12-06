use laravel::model::model;
use laravel::time::Timestamp;

#[model(table = "passkey")]
pub struct Passkey {
    pub id: String,
    pub name: Option<String>,
    pub public_key: String,
    pub user_id: String,
    pub credential_i_d: String,
    pub counter: i32,
    pub device_type: String,
    pub backed_up: bool,
    pub transports: Option<String>,
    pub aaguid: Option<String>,
    pub created_at: Option<Timestamp>,
    pub webauthn: Option<serde_json::Value>,
}
