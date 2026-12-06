use laravel::model::model;
use laravel::str::Uuid;

#[model]
pub struct ReferenceValue {
    pub id: Uuid,
    pub org_id: Option<Uuid>,
    pub category: String,
    pub code: String,
    pub label: String,
    pub description: Option<String>,
    #[default]
    pub active: bool,
    #[default]
    pub sort_order: i32,
}
