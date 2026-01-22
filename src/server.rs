//! TCP server for receiving clipboard images
//!
//! Runs on the main Mac (SSH host), listens for incoming image data,
//! saves to disk, and updates the clipboard with the file path.

use crate::clipboard;
use crate::protocol::Message;
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::RwLock;
use tracing::{debug, error, info, warn};

const DEFAULT_PORT: u16 = 2427;

/// Server state shared across connections
pub struct ServerState {
    /// Number of images received
    pub images_received: AtomicU64,
    /// Timestamp of last image (ISO 8601)
    pub last_image_time: RwLock<Option<String>>,
    /// Hashes of recently received images (dedup)
    recent_hashes: RwLock<HashSet<String>>,
    /// Directory to save images
    save_dir: PathBuf,
    /// Whether to skip duplicate images
    skip_duplicates: bool,
}

impl ServerState {
    pub fn new(save_dir: PathBuf, skip_duplicates: bool) -> Self {
        Self {
            images_received: AtomicU64::new(0),
            last_image_time: RwLock::new(None),
            recent_hashes: RwLock::new(HashSet::new()),
            save_dir,
            skip_duplicates,
        }
    }

    /// Check if we've recently received this hash
    async fn is_duplicate(&self, hash: &str) -> bool {
        self.recent_hashes.read().await.contains(hash)
    }

    /// Record a hash as received
    async fn record_hash(&self, hash: String) {
        let mut hashes = self.recent_hashes.write().await;
        // Keep only last 100 hashes to bound memory
        if hashes.len() >= 100 {
            hashes.clear();
        }
        hashes.insert(hash);
    }
}

/// Run the server on the specified port
pub async fn run(port: Option<u16>, skip_duplicates: bool) -> Result<(), Box<dyn std::error::Error>> {
    let port = port.unwrap_or(DEFAULT_PORT);
    let addr = format!("127.0.0.1:{}", port);

    // Create save directory
    let save_dir = get_save_directory()?;
    std::fs::create_dir_all(&save_dir)?;
    info!("Saving images to: {}", save_dir.display());
    if skip_duplicates {
        info!("Duplicate detection enabled");
    }

    let state = Arc::new(ServerState::new(save_dir, skip_duplicates));
    let listener = TcpListener::bind(&addr).await?;
    info!("Listening on {}", addr);
    info!("Waiting for clipboard images...");

    loop {
        match listener.accept().await {
            Ok((stream, peer)) => {
                debug!("Connection from {}", peer);
                let state = Arc::clone(&state);
                tokio::spawn(async move {
                    if let Err(e) = handle_connection(stream, state).await {
                        error!("Connection error: {}", e);
                    }
                });
            }
            Err(e) => {
                error!("Accept error: {}", e);
            }
        }
    }
}

/// Handle a single client connection
async fn handle_connection(
    stream: TcpStream,
    state: Arc<ServerState>,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let (reader, mut writer) = stream.into_split();
    let mut reader = BufReader::new(reader);
    let mut line = String::new();

    loop {
        line.clear();
        let n = reader.read_line(&mut line).await?;
        if n == 0 {
            debug!("Client disconnected");
            break;
        }

        let response = match Message::deserialize(&line) {
            Ok(msg) => process_message(msg, &state).await,
            Err(e) => {
                warn!("Failed to parse message: {}", e);
                Message::Error {
                    message: format!("Parse error: {}", e),
                }
            }
        };

        let response_bytes = response.serialize()?;
        writer.write_all(response_bytes.as_bytes()).await?;
        writer.flush().await?;
    }

    Ok(())
}

/// Process a single message and return response
async fn process_message(msg: Message, state: &Arc<ServerState>) -> Message {
    match msg {
        Message::Image { hash, format, data } => {
            // Check for duplicate (only if enabled)
            if state.skip_duplicates && state.is_duplicate(&hash).await {
                info!("Ignoring duplicate image: {}", hash);
                return Message::Ack {
                    hash,
                    path: "duplicate".to_string(),
                };
            }

            // Reconstruct for extraction
            let img_msg = Message::Image {
                hash: hash.clone(),
                format,
                data,
            };

            match img_msg.extract_image_data() {
                Ok((bytes, format, hash)) => {
                    let filename = format!(
                        "{}-{}.{}",
                        chrono_timestamp(),
                        &hash[..8],
                        format.extension()
                    );
                    let path = state.save_dir.join(&filename);

                    match std::fs::write(&path, &bytes) {
                        Ok(_) => {
                            let path_str = path.to_string_lossy().to_string();
                            info!("Saved image: {} ({} bytes)", path_str, bytes.len());

                            // Update clipboard with actual image data
                            if let Err(e) = clipboard::write_image(&bytes, &format) {
                                warn!("Failed to update clipboard with image: {}", e);
                                // Fall back to writing path as text
                                if let Err(e2) = clipboard::write_string(&path_str) {
                                    warn!("Failed to update clipboard with path: {}", e2);
                                } else {
                                    info!("Clipboard updated with path (fallback)");
                                }
                            } else {
                                info!("Clipboard updated with image");
                            }

                            // Update state
                            state.images_received.fetch_add(1, Ordering::SeqCst);
                            *state.last_image_time.write().await = Some(iso_timestamp());
                            state.record_hash(hash.clone()).await;

                            Message::Ack {
                                hash,
                                path: path_str,
                            }
                        }
                        Err(e) => {
                            error!("Failed to save image: {}", e);
                            Message::Error {
                                message: format!("Save failed: {}", e),
                            }
                        }
                    }
                }
                Err(e) => {
                    error!("Failed to extract image: {}", e);
                    Message::Error {
                        message: format!("Extraction failed: {}", e),
                    }
                }
            }
        }
        Message::Ping => Message::Pong,
        Message::StatusRequest => Message::StatusResponse {
            connected: true,
            images_received: state.images_received.load(Ordering::SeqCst),
            last_image_time: state.last_image_time.read().await.clone(),
        },
        other => {
            warn!("Unexpected message type: {:?}", other);
            Message::Error {
                message: "Unexpected message type".to_string(),
            }
        }
    }
}

/// Get the directory for saving images
fn get_save_directory() -> Result<PathBuf, Box<dyn std::error::Error>> {
    let dir = PathBuf::from("/tmp/clipboard-sync");
    Ok(dir)
}

/// Generate a timestamp for filenames (YYYYMMDD-HHMMSS)
fn chrono_timestamp() -> String {
    use std::time::{SystemTime, UNIX_EPOCH};
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs();

    // Convert to readable format without chrono dependency
    let secs_per_day = 86400;
    let secs_per_hour = 3600;
    let secs_per_min = 60;

    // Days since epoch
    let days = now / secs_per_day;
    let remaining = now % secs_per_day;

    // Time of day
    let hours = remaining / secs_per_hour;
    let remaining = remaining % secs_per_hour;
    let minutes = remaining / secs_per_min;
    let seconds = remaining % secs_per_min;

    // Approximate date calculation (not accounting for leap years perfectly)
    let mut year = 1970;
    let mut day_count = days;

    loop {
        let days_in_year = if is_leap_year(year) { 366 } else { 365 };
        if day_count < days_in_year {
            break;
        }
        day_count -= days_in_year;
        year += 1;
    }

    let months = [31, 28 + if is_leap_year(year) { 1 } else { 0 }, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31];
    let mut month = 1;
    for &days_in_month in &months {
        if day_count < days_in_month {
            break;
        }
        day_count -= days_in_month;
        month += 1;
    }
    let day = day_count + 1;

    format!(
        "{:04}{:02}{:02}-{:02}{:02}{:02}",
        year, month, day, hours, minutes, seconds
    )
}

fn is_leap_year(year: u64) -> bool {
    (year.is_multiple_of(4) && !year.is_multiple_of(100)) || year.is_multiple_of(400)
}

/// Generate ISO 8601 timestamp
fn iso_timestamp() -> String {
    // Reuse the date calculation logic
    let ts = chrono_timestamp();
    // Convert YYYYMMDD-HHMMSS to ISO format
    format!(
        "{}-{}-{}T{}:{}:{}Z",
        &ts[0..4],
        &ts[4..6],
        &ts[6..8],
        &ts[9..11],
        &ts[11..13],
        &ts[13..15]
    )
}
