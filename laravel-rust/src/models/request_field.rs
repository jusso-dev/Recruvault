use laravel::db::Json;
use laravel::model::model;
use laravel::str::Uuid;

use crate::models::FieldType;

#[model]
pub struct RequestField {
    pub id: Uuid,
    pub request_id: Uuid,
    #[column("key")]
    pub name: String,
    #[column("type")]
    pub kind: FieldType,
    pub label: String,
    pub help_text: Option<String>,
    #[default]
    pub required: bool,
    pub options: Option<Json<Vec<String>>>,
    #[default]
    pub sensitive: bool,
    #[default]
    pub sort_order: i32,
}
