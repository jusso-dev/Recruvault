use laravel::model::model;
use laravel::time::Timestamp;

#[model(table = "user")]
pub struct User {
    pub id: String,
    pub name: String,
    pub email: String,
    #[default]
    pub email_verified: bool,
    pub image: Option<String>,
    #[default]
    pub account_type: String,
    #[default]
    pub created_at: Timestamp,
    #[default]
    pub updated_at: Timestamp,
    pub erased_at: Option<Timestamp>,
}
