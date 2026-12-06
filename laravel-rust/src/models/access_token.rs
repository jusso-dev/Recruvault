use laravel::model::model;
use laravel::str::Uuid;
use laravel::time::Timestamp;

use crate::models::TokenPurpose;

#[model]
pub struct AccessToken {
    pub id: Uuid,
    pub request_id: Uuid,
    pub token_hash: String,
    #[default]
    pub purpose: TokenPurpose,
    pub recipient_email: String,
    pub recipient_phone: Option<String>,
    pub expires_at: Timestamp,
    pub otp_hash: Option<String>,
    pub otp_expires_at: Option<Timestamp>,
    #[default]
    pub otp_attempts: i32,
    pub verified_at: Option<Timestamp>,
    pub consumed_at: Option<Timestamp>,
    #[default]
    pub created_at: Timestamp,
    #[default]
    pub otp_resends: i32,
    pub otp_window_start: Option<Timestamp>,
    pub otp_last_sent_at: Option<Timestamp>,
    pub revoked_at: Option<Timestamp>,
    pub reminder_sent_at: Option<Timestamp>,
}
