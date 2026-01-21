//! Protocol definitions for clipboard image transfer
//!
//! Wire format: JSON messages terminated by newline
//! Each message is a JSON object with a "type" field

use base64::{engine::general_purpose::STANDARD as BASE64, Engine};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use thiserror::Error;

#[derive(Error, Debug)]
pub enum ProtocolError {
    #[error("JSON serialization error: {0}")]
    Json(#[from] serde_json::Error),
    #[error("Base64 decode error: {0}")]
    Base64(#[from] base64::DecodeError),
    #[error("IO error: {0}")]
    Io(#[from] std::io::Error),
    #[error("Invalid message type: {0}")]
    InvalidMessageType(String),
    #[error("Hash mismatch: expected {expected}, got {actual}")]
    HashMismatch { expected: String, actual: String },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Message {
    /// Image data being sent from client to server
    Image {
        hash: String,
        format: ImageFormat,
        data: String, // base64 encoded
    },
    /// Acknowledgment that image was received and saved
    Ack { hash: String, path: String },
    /// Error response
    Error { message: String },
    /// Ping to check connection
    Ping,
    /// Pong response to ping
    Pong,
    /// Status request
    StatusRequest,
    /// Status response
    StatusResponse {
        connected: bool,
        images_received: u64,
        last_image_time: Option<String>,
    },
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum ImageFormat {
    Png,
    Jpeg,
    Tiff,
    Gif,
}

impl ImageFormat {
    pub fn extension(&self) -> &'static str {
        match self {
            ImageFormat::Png => "png",
            ImageFormat::Jpeg => "jpg",
            ImageFormat::Tiff => "tiff",
            ImageFormat::Gif => "gif",
        }
    }

    #[allow(dead_code)]
    pub fn from_extension(ext: &str) -> Option<Self> {
        match ext.to_lowercase().as_str() {
            "png" => Some(ImageFormat::Png),
            "jpg" | "jpeg" => Some(ImageFormat::Jpeg),
            "tiff" | "tif" => Some(ImageFormat::Tiff),
            "gif" => Some(ImageFormat::Gif),
            _ => None,
        }
    }
}

impl Message {
    /// Create an image message from raw bytes
    pub fn image(data: &[u8], format: ImageFormat) -> Self {
        let hash = compute_hash(data);
        let encoded = BASE64.encode(data);
        Message::Image {
            hash,
            format,
            data: encoded,
        }
    }

    /// Serialize message to JSON with newline terminator
    pub fn serialize(&self) -> Result<String, ProtocolError> {
        let mut json = serde_json::to_string(self)?;
        json.push('\n');
        Ok(json)
    }

    /// Deserialize message from JSON (with or without newline)
    pub fn deserialize(s: &str) -> Result<Self, ProtocolError> {
        Ok(serde_json::from_str(s.trim())?)
    }

    /// Extract image data from an Image message, verifying hash
    pub fn extract_image_data(&self) -> Result<(Vec<u8>, ImageFormat, String), ProtocolError> {
        match self {
            Message::Image { hash, format, data } => {
                let decoded = BASE64.decode(data)?;
                let actual_hash = compute_hash(&decoded);
                if &actual_hash != hash {
                    return Err(ProtocolError::HashMismatch {
                        expected: hash.clone(),
                        actual: actual_hash,
                    });
                }
                Ok((decoded, *format, hash.clone()))
            }
            _ => Err(ProtocolError::InvalidMessageType(
                "Expected Image message".to_string(),
            )),
        }
    }
}

/// Compute SHA256 hash of data, returning first 16 hex characters
pub fn compute_hash(data: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(data);
    let result = hasher.finalize();
    hex::encode(&result[..8]) // 16 hex chars from first 8 bytes
}

// Simple hex encoding since we don't need the full hex crate
mod hex {
    pub fn encode(bytes: &[u8]) -> String {
        bytes.iter().map(|b| format!("{:02x}", b)).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_roundtrip() {
        let data = b"test image data";
        let msg = Message::image(data, ImageFormat::Png);
        let serialized = msg.serialize().unwrap();
        let deserialized = Message::deserialize(&serialized).unwrap();

        if let Message::Image { ref hash, format, .. } = deserialized {
            assert_eq!(format, ImageFormat::Png);
            let (extracted, _, extracted_hash) = deserialized.extract_image_data().unwrap();
            assert_eq!(extracted, data);
            assert_eq!(extracted_hash, *hash);
        } else {
            panic!("Expected Image message");
        }
    }

    #[test]
    fn test_hash_mismatch() {
        let msg = Message::Image {
            hash: "badhash".to_string(),
            format: ImageFormat::Png,
            data: BASE64.encode(b"test"),
        };
        assert!(matches!(
            msg.extract_image_data(),
            Err(ProtocolError::HashMismatch { .. })
        ));
    }
}
