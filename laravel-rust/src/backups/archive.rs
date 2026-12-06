//! The encrypted backup archive. R2 only ever receives this ciphertext, and the 256-bit backup
//! key is never in the archive. Format, unchanged from the TypeScript app so old archives restore:
//! `RVBAK1`, version byte `1`, 12-byte IV, 16-byte GCM tag, ciphertext. The plaintext is a run of
//! frames: type byte, big-endian u32 length, payload. Type 1 is the manifest, 2 a table, 3 an
//! object (u16 key length, key, bytes).

use aes_gcm::aead::{AeadInOut, KeyInit};
use aes_gcm::{Aes256Gcm, Nonce, Tag};
use base64::Engine;
use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD_INDIFFERENT};
use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};

use crate::crypto::vault::{b64url, random_bytes};

pub const MAGIC: &[u8] = b"RVBAK1";
pub const MAX_BYTES: usize = 200 * 1024 * 1024;

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
#[error("{0}")]
pub struct FormatError(pub &'static str);

pub fn generate_key() -> [u8; 32] {
    random_bytes::<32>()
}

pub fn encode_key(key: &[u8]) -> String {
    b64url(key)
}

pub fn decode_key(value: &str) -> Result<[u8; 32], FormatError> {
    URL_SAFE_NO_PAD_INDIFFERENT
        .decode(value.trim())
        .ok()
        .and_then(|bytes| bytes.try_into().ok())
        .ok_or(FormatError("Backup key must be 256 bits."))
}

pub fn seal(key: &[u8; 32], plaintext: &[u8]) -> Result<Vec<u8>, FormatError> {
    if plaintext.len() > MAX_BYTES {
        return Err(FormatError("Backup is larger than 200 MB and was not uploaded."));
    }
    let iv = random_bytes::<12>();
    let mut buffer = plaintext.to_vec();
    let tag = Aes256Gcm::new_from_slice(key)
        .expect("32-byte key")
        .encrypt_inout_detached(&Nonce::from(iv), b"", buffer.as_mut_slice().into())
        .map_err(|_| FormatError("Backup encryption failed."))?;

    let mut archive = Vec::with_capacity(MAGIC.len() + 1 + 12 + 16 + buffer.len());
    archive.extend_from_slice(MAGIC);
    archive.push(1);
    archive.extend_from_slice(&iv);
    archive.extend_from_slice(&tag);
    archive.extend_from_slice(&buffer);
    Ok(archive)
}

pub fn open(key: &[u8; 32], archive: &[u8]) -> Result<Vec<u8>, FormatError> {
    if archive.len() < MAGIC.len() + 1 + 12 + 16 {
        return Err(FormatError("Backup archive is truncated."));
    }
    if &archive[..MAGIC.len()] != MAGIC {
        return Err(FormatError("Backup archive header is not recognised."));
    }
    if archive[MAGIC.len()] != 1 {
        return Err(FormatError("Unsupported backup version."));
    }

    let start = MAGIC.len() + 1;
    let iv: [u8; 12] = archive[start..start + 12].try_into().expect("12 bytes");
    let tag: [u8; 16] = archive[start + 12..start + 28].try_into().expect("16 bytes");
    let mut buffer = archive[start + 28..].to_vec();

    Aes256Gcm::new_from_slice(key)
        .expect("32-byte key")
        .decrypt_inout_detached(&Nonce::from(iv), b"", buffer.as_mut_slice().into(), &Tag::from(tag))
        .map_err(|_| FormatError("Unsupported state or unable to authenticate data"))?;
    Ok(buffer)
}

pub struct Frame {
    pub kind: u8,
    pub payload: Vec<u8>,
}

pub fn encode_frames(frames: &[Frame]) -> Vec<u8> {
    let mut out = Vec::new();
    for frame in frames {
        out.push(frame.kind);
        out.extend_from_slice(&(frame.payload.len() as u32).to_be_bytes());
        out.extend_from_slice(&frame.payload);
    }
    out
}

pub fn decode_frames(plaintext: &[u8]) -> Result<Vec<Frame>, FormatError> {
    let (mut frames, mut offset) = (Vec::new(), 0);
    while offset < plaintext.len() {
        if plaintext.len() - offset < 5 {
            return Err(FormatError("Truncated backup frame."));
        }
        let kind = plaintext[offset];
        let length = u32::from_be_bytes(plaintext[offset + 1..offset + 5].try_into().expect("4 bytes")) as usize;
        offset += 5;
        if offset + length > plaintext.len() {
            return Err(FormatError("Truncated backup frame."));
        }
        frames.push(Frame {
            kind,
            payload: plaintext[offset..offset + length].to_vec(),
        });
        offset += length;
    }
    Ok(frames)
}

pub fn checksum(archive: &[u8]) -> String {
    hex::encode(Sha256::digest(archive))
}

pub struct Contents {
    pub manifest: Value,
    pub tables: Vec<(String, Vec<Map<String, Value>>)>,
    pub objects: Vec<(String, Vec<u8>)>,
}

pub fn build(
    created_at: &str,
    tables: &[(String, Vec<Map<String, Value>>)],
    objects: &[(String, Vec<u8>)],
) -> Result<Vec<u8>, FormatError> {
    let manifest = json!({
        "version": 1,
        "createdAt": created_at,
        "tableCount": tables.len(),
        "objectCount": objects.len(),
        "note": "Customer encryption keys are not included. Shredded records stay unreadable.",
    });
    let mut frames = vec![Frame {
        kind: 1,
        payload: manifest.to_string().into_bytes(),
    }];
    for (table, rows) in tables {
        frames.push(Frame {
            kind: 2,
            payload: json!({ "table": table, "rows": rows }).to_string().into_bytes(),
        });
    }
    for (key, body) in objects {
        let key = key.as_bytes();
        if key.len() > 1024 {
            return Err(FormatError("Object key is too long to back up."));
        }
        let mut payload = (key.len() as u16).to_be_bytes().to_vec();
        payload.extend_from_slice(key);
        payload.extend_from_slice(body);
        frames.push(Frame { kind: 3, payload });
    }
    Ok(encode_frames(&frames))
}

pub fn read(plaintext: &[u8]) -> Result<Contents, FormatError> {
    let frames = decode_frames(plaintext)?;
    let bad = || FormatError("Backup frame is not valid JSON.");
    let manifest = frames
        .iter()
        .find(|f| f.kind == 1)
        .ok_or(FormatError("Backup manifest is missing."))?;
    let manifest: Value = serde_json::from_slice(&manifest.payload).map_err(|_| bad())?;

    let mut tables = Vec::new();
    for frame in frames.iter().filter(|f| f.kind == 2) {
        let value: Value = serde_json::from_slice(&frame.payload).map_err(|_| bad())?;
        let table = value["table"].as_str().ok_or_else(bad)?.to_owned();
        let rows = value["rows"]
            .as_array()
            .ok_or_else(bad)?
            .iter()
            .filter_map(|r| r.as_object().cloned())
            .collect();
        tables.push((table, rows));
    }

    let mut objects = Vec::new();
    for frame in frames.iter().filter(|f| f.kind == 3) {
        if frame.payload.len() < 2 {
            return Err(FormatError("Truncated backup frame."));
        }
        let length = u16::from_be_bytes([frame.payload[0], frame.payload[1]]) as usize;
        let key = String::from_utf8(frame.payload[2..2 + length].to_vec()).map_err(|_| bad())?;
        objects.push((key, frame.payload[2 + length..].to_vec()));
    }

    Ok(Contents {
        manifest,
        tables,
        objects,
    })
}

/// The tagged JSON encoding the TypeScript app wrote for values JSON can't carry.
pub fn tag_bytes(bytes: &[u8]) -> Value {
    json!({ "$bytea": STANDARD.encode(bytes) })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_and_rejects_tampering() {
        let key = generate_key();
        let plaintext = build(
            "2026-12-06T00:00:00.000Z",
            &[("user".into(), vec![Map::new()])],
            &[("org/a/b".into(), b"cipher".to_vec())],
        )
        .unwrap();
        let mut archive = seal(&key, &plaintext).unwrap();

        let contents = read(&open(&key, &archive).unwrap()).unwrap();
        assert_eq!(contents.manifest["objectCount"], 1);
        assert_eq!(contents.objects[0], ("org/a/b".to_owned(), b"cipher".to_vec()));

        let last = archive.len() - 1;
        archive[last] ^= 1;
        assert!(open(&key, &archive).is_err());
        assert!(open(&generate_key(), &seal(&key, b"x").unwrap()).is_err());
        assert_eq!(decode_key(&encode_key(&key)).unwrap(), key);
    }
}
