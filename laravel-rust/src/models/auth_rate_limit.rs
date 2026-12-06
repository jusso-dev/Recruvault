use laravel::model::model;

#[model(table = "rate_limit")]
pub struct AuthRateLimit {
    pub id: String,
    #[column("key")]
    pub name: String,
    pub count: i32,
    pub last_request: i64,
}
