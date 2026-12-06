use laravel::model::model;
use laravel::time::Timestamp;

#[model]
pub struct LinkRateLimit {
    #[key]
    #[column("key")]
    pub name: String,
    #[default]
    pub count: i32,
    #[default]
    pub window_start: Timestamp,
}
