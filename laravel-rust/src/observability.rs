//! Redaction for operational logs and error reports, matching the TypeScript app's rules. The
//! audit trail is a separate store and also stays free of ciphertext and keys.

use std::sync::LazyLock;

use regex::Regex;

static RULES: LazyLock<Vec<(Regex, &'static str)>> = LazyLock::new(|| {
    [
        (r"-----BEGIN [A-Z ]*KEY-----[\s\S]*?(?:-----END [A-Z ]*KEY-----|$)", "[redacted-key]"),
        (r"(?i)\b(Bearer|Basic)\s+[A-Za-z0-9._~+/-]+=*", "$1 [redacted]"),
        (r"\brv_[A-Za-z0-9_-]{8,}\b", "rv_[redacted]"),
        (r"(//)[^/@\s:]+:[^/@\s]+@", "$1[redacted]@"),
        (
            r"(?i)([?&#;](?:token|code|otp|key|email|password|secret|signature|sig|access_token|refresh_token|id_token|callbackurl|phone|nonce|expires)=)[^&#\s]+",
            "$1[redacted]",
        ),
        (
            r"(?i)(/(?:r|invite|invitation|invitations|reset-password|reset|verify|verify-email|magic-link|magic|callback)/)[A-Za-z0-9._~%-]{8,}",
            "$1[redacted]",
        ),
        (r"(?i)(params:)[^\n]*", "$1 [redacted]"),
        (r"(?i)\b(otp|passcode|one-time code|verification code|code)(\s*(?:is|:|=)?\s*)\d{4,8}\b", "$1$2[redacted]"),
        (r"(?i)[A-Z0-9._%+-]+@[A-Z0-9.-]+\.[A-Z]{2,}", "[redacted-email]"),
        (r"\+\d[\d\s-]{7,15}\d", "[redacted-phone]"),
        (r"\b0[45]\d{2}[\s-]?\d{3}[\s-]?\d{3}\b", "[redacted-phone]"),
        (r"\b[A-Za-z0-9_-]{40,}\b", "[redacted]"),
    ]
    .into_iter()
    .map(|(pattern, replacement)| (Regex::new(pattern).expect("valid redaction pattern"), replacement))
    .collect()
});

pub fn redact(value: &str) -> String {
    RULES.iter().fold(value.to_owned(), |text, (pattern, replacement)| {
        pattern.replace_all(&text, *replacement).into_owned()
    })
}

#[cfg(test)]
mod tests {
    use super::redact;

    #[test]
    fn strips_secrets_and_contact_details() {
        let line =
            "sent to ada@example.com via https://app.test/r/AbCdEf12345678?token=xyz Bearer abc.def code: 123456";
        let clean = redact(line);

        assert!(!clean.contains("ada@example.com"));
        assert!(!clean.contains("AbCdEf12345678"));
        assert!(!clean.contains("xyz"));
        assert!(!clean.contains("abc.def"));
        assert!(!clean.contains("123456"));
        assert!(clean.contains("/r/[redacted]"));
    }
}
