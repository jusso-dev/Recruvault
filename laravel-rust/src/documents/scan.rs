//! Virus scanning through clamd's INSTREAM protocol, and content sniffing. Files stay pending
//! until scanned clean, and nobody sees an unscanned document. `SCAN_DISABLED` is dev-only.

use std::time::Duration;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;

use crate::config::recruvault::Recruvault;

const CHUNK: usize = 64 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    Clean,
    Infected,
    Error,
}

pub async fn scan(bytes: &[u8]) -> laravel::Result<Verdict> {
    let config = Recruvault::current();
    if config.scan_disabled {
        if laravel::config().app.env.is_production() {
            return Err(laravel::Error::msg("SCAN_DISABLED must not be set in production."));
        }
        tracing::warn!("SCAN_DISABLED=true: marking clean without scanning (dev only)");
        return Ok(Verdict::Clean);
    }

    let exchange = async {
        let mut socket = TcpStream::connect((config.clamav_host.as_str(), config.clamav_port)).await?;
        socket.write_all(b"zINSTREAM\0").await?;
        for chunk in bytes.chunks(CHUNK) {
            socket.write_all(&(chunk.len() as u32).to_be_bytes()).await?;
            socket.write_all(chunk).await?;
        }
        socket.write_all(&0u32.to_be_bytes()).await?;

        let mut response = String::new();
        socket.read_to_string(&mut response).await?;
        std::io::Result::Ok(response)
    };

    Ok(match tokio::time::timeout(Duration::from_secs(60), exchange).await {
        Ok(Ok(response)) if response.contains("FOUND") => Verdict::Infected,
        Ok(Ok(response)) if response.contains("OK") => Verdict::Clean,
        _ => Verdict::Error,
    })
}

/// clamd answers PING with PONG. True when scanning is disabled outside production.
pub async fn ready() -> bool {
    let config = Recruvault::current();
    if config.scan_disabled && !laravel::config().app.env.is_production() {
        return true;
    }

    let ping = async {
        let mut socket = TcpStream::connect((config.clamav_host.as_str(), config.clamav_port)).await?;
        socket.write_all(b"zPING\0").await?;
        let mut response = String::new();
        socket.read_to_string(&mut response).await?;
        std::io::Result::Ok(response)
    };

    matches!(tokio::time::timeout(Duration::from_secs(2), ping).await, Ok(Ok(response)) if response.contains("PONG"))
}

pub const DOCX_TYPE: &str = "application/vnd.openxmlformats-officedocument.wordprocessingml.document";

/// The type the bytes actually are, regardless of the declared type or extension.
pub fn sniff(bytes: &[u8]) -> Option<&'static str> {
    if bytes.len() < 12 {
        return None;
    }
    if bytes.starts_with(b"%PDF-") {
        return Some("application/pdf");
    }
    if bytes.starts_with(&[0xff, 0xd8, 0xff]) {
        return Some("image/jpeg");
    }
    if bytes.starts_with(&[0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]) {
        return Some("image/png");
    }
    if bytes.starts_with(b"RIFF") && &bytes[8..12] == b"WEBP" {
        return Some("image/webp");
    }
    // DOCX is a ZIP whose archive holds word/document.xml; "word/" tells it from other zips...
    if bytes.starts_with(b"PK\x03\x04") && bytes.windows(5).any(|w| w == b"word/") {
        return Some(DOCX_TYPE);
    }

    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sniffs_by_content_not_name() {
        assert_eq!(sniff(b"%PDF-1.7 rest of file"), Some("application/pdf"));
        assert_eq!(sniff(b"PK\x03\x04....word/document.xml"), Some(DOCX_TYPE));
        assert_eq!(sniff(b"PK\x03\x04....xl/workbook.xml"), None);
        assert_eq!(sniff(b"<html><script>"), None);
        assert_eq!(sniff(b"short"), None);
    }
}
