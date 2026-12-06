use laravel::model::model;
use laravel::time::Timestamp;

#[model(table = "platform_bootstrap")]
pub struct PlatformBootstrap {
    #[default]
    pub id: String,
    pub token_hash: String,
    pub consumed_at: Option<Timestamp>,
    pub consumed_by_user_id: Option<String>,
}
