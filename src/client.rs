//! TCP client for sending clipboard images
//!
//! Runs on the small Mac, monitors clipboard for images and sends them
//! to the server running on the main Mac.

use crate::clipboard;
use crate::protocol::Message;
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::TcpStream;
use tracing::{debug, error, info, warn};

const DEFAULT_HOST: &str = "127.0.0.1";
const DEFAULT_PORT: u16 = 2427;
const POLL_INTERVAL: Duration = Duration::from_millis(500);
const RECONNECT_DELAY: Duration = Duration::from_secs(5);

/// Client configuration
pub struct ClientConfig {
    pub host: String,
    pub port: u16,
}

impl Default for ClientConfig {
    fn default() -> Self {
        Self {
            host: DEFAULT_HOST.to_string(),
            port: DEFAULT_PORT,
        }
    }
}

/// Run the client in serve mode (watch and send)
pub async fn serve(config: ClientConfig) -> Result<(), Box<dyn std::error::Error>> {
    info!("Starting clipboard watcher...");
    info!("Will connect to {}:{}", config.host, config.port);

    // Initialize change tracking
    clipboard::reset_change_tracking();

    loop {
        match run_watch_loop(&config).await {
            Ok(_) => {
                info!("Watch loop ended normally");
            }
            Err(e) => {
                error!("Watch loop error: {}", e);
            }
        }

        info!("Reconnecting in {:?}...", RECONNECT_DELAY);
        tokio::time::sleep(RECONNECT_DELAY).await;
    }
}

/// Run the watch loop with a connection
async fn run_watch_loop(config: &ClientConfig) -> Result<(), Box<dyn std::error::Error + Send + Sync>>
{
    let addr = format!("{}:{}", config.host, config.port);
    info!("Connecting to {}...", addr);

    let stream = TcpStream::connect(&addr).await?;
    info!("Connected!");

    let (reader, mut writer) = stream.into_split();
    let mut reader = BufReader::new(reader);
    let mut line = String::new();

    loop {
        // Check for clipboard changes
        if clipboard::has_changed() {
            debug!("Clipboard changed, checking for image...");

            if let Ok((data, format)) = clipboard::read_image() {
                info!("Found image ({} bytes, {:?})", data.len(), format);

                // Send the image
                let msg = Message::image(&data, format);
                let msg_bytes = msg.serialize()?;
                writer.write_all(msg_bytes.as_bytes()).await?;
                writer.flush().await?;

                // Read response
                line.clear();
                reader.read_line(&mut line).await?;

                match Message::deserialize(&line) {
                    Ok(Message::Ack { hash, path }) => {
                        info!("Image sent successfully: {} -> {}", hash, path);
                    }
                    Ok(Message::Error { message }) => {
                        error!("Server error: {}", message);
                    }
                    Ok(other) => {
                        warn!("Unexpected response: {:?}", other);
                    }
                    Err(e) => {
                        error!("Failed to parse response: {}", e);
                    }
                }
            }
        }

        tokio::time::sleep(POLL_INTERVAL).await;
    }
}

/// Send current clipboard image once (manual trigger)
pub async fn send_once(config: ClientConfig) -> Result<(), Box<dyn std::error::Error>> {
    // Check if clipboard has an image
    if !clipboard::has_image() {
        return Err("No image in clipboard".into());
    }

    let (data, format) = clipboard::read_image()?;
    info!("Found image ({} bytes, {:?})", data.len(), format);

    // Connect and send
    let addr = format!("{}:{}", config.host, config.port);
    info!("Connecting to {}...", addr);

    let stream = TcpStream::connect(&addr).await?;
    let (reader, mut writer) = stream.into_split();
    let mut reader = BufReader::new(reader);
    let mut line = String::new();

    let msg = Message::image(&data, format);
    let msg_bytes = msg.serialize()?;
    writer.write_all(msg_bytes.as_bytes()).await?;
    writer.flush().await?;

    // Read response
    reader.read_line(&mut line).await?;

    match Message::deserialize(&line)? {
        Message::Ack { hash, path } => {
            info!("Image sent: {} -> {}", hash, path);
            println!("{}", path);
            Ok(())
        }
        Message::Error { message } => Err(format!("Server error: {}", message).into()),
        other => Err(format!("Unexpected response: {:?}", other).into()),
    }
}

/// Check connection status
pub async fn status(config: ClientConfig) -> Result<(), Box<dyn std::error::Error>> {
    let addr = format!("{}:{}", config.host, config.port);

    match TcpStream::connect(&addr).await {
        Ok(stream) => {
            let (reader, mut writer) = stream.into_split();
            let mut reader = BufReader::new(reader);
            let mut line = String::new();

            // Send status request
            let msg = Message::StatusRequest;
            let msg_bytes = msg.serialize()?;
            writer.write_all(msg_bytes.as_bytes()).await?;
            writer.flush().await?;

            // Read response
            reader.read_line(&mut line).await?;

            match Message::deserialize(&line)? {
                Message::StatusResponse {
                    connected,
                    images_received,
                    last_image_time,
                } => {
                    println!("Connected: {}", connected);
                    println!("Images received: {}", images_received);
                    if let Some(time) = last_image_time {
                        println!("Last image: {}", time);
                    }
                    Ok(())
                }
                other => {
                    println!("Unexpected response: {:?}", other);
                    Ok(())
                }
            }
        }
        Err(e) => {
            println!("Not connected: {}", e);
            println!("Server may not be running at {}", addr);
            Ok(())
        }
    }
}
