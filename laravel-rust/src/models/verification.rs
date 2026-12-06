use laravel::model::model;
use laravel::time::Timestamp;

#[model(table = "verification")]
pub struct Verification {
    pub id: String,
    pub identifier: String,
    #[column("value")]
    pub token_value: String,
    pub expires_at: Timestamp,
    #[default]
    pub created_at: Timestamp,
    #[default]
    pub updated_at: Timestamp,
}
