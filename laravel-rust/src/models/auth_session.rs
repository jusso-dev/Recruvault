use laravel::model::model;
use laravel::time::Timestamp;

#[model(table = "session")]
pub struct AuthSession {
    pub id: String,
    pub expires_at: Timestamp,
    pub token: String,
    pub ip_address: Option<String>,
    pub user_agent: Option<String>,
    pub user_id: String,
    #[default]
    pub created_at: Timestamp,
    #[default]
    pub updated_at: Timestamp,
}
