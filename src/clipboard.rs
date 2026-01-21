//! macOS clipboard access using objc2 bindings
//!
//! Provides functionality to:
//! - Read image data from the clipboard
//! - Detect clipboard changes
//! - Write text (file paths) to clipboard

use crate::protocol::ImageFormat;
use std::sync::atomic::{AtomicIsize, Ordering};
use thiserror::Error;

#[derive(Error, Debug)]
#[allow(dead_code)]
pub enum ClipboardError {
    #[error("No image data in clipboard")]
    NoImageData,
    #[error("Unsupported image format")]
    UnsupportedFormat,
    #[error("Failed to read clipboard: {0}")]
    ReadError(String),
    #[error("Failed to write clipboard: {0}")]
    WriteError(String),
}

/// Tracks the last known clipboard change count
static LAST_CHANGE_COUNT: AtomicIsize = AtomicIsize::new(-1);

#[cfg(target_os = "macos")]
mod macos {
    use super::*;
    use objc2::rc::Retained;
    use objc2_app_kit::NSPasteboard;
    use objc2_foundation::{NSData, NSString};

    // UTI types for images
    const PNG_UTI: &str = "public.png";
    const JPEG_UTI: &str = "public.jpeg";
    const TIFF_UTI: &str = "public.tiff";
    const GIF_UTI: &str = "com.compuserve.gif";

    /// Get the general pasteboard
    fn get_pasteboard() -> Retained<NSPasteboard> {
        unsafe { NSPasteboard::generalPasteboard() }
    }

    /// Check if clipboard has changed since last check
    pub fn has_changed() -> bool {
        let pb = get_pasteboard();
        let current = unsafe { pb.changeCount() };
        let last = LAST_CHANGE_COUNT.load(Ordering::SeqCst);

        if current != last {
            LAST_CHANGE_COUNT.store(current, Ordering::SeqCst);
            last >= 0 // Don't report change on first check
        } else {
            false
        }
    }

    /// Reset the change tracking (useful for initialization)
    pub fn reset_change_tracking() {
        let pb = get_pasteboard();
        LAST_CHANGE_COUNT.store(unsafe { pb.changeCount() }, Ordering::SeqCst);
    }

    /// Try to read image data from clipboard
    /// Returns the image bytes and detected format
    pub fn read_image() -> Result<(Vec<u8>, ImageFormat), ClipboardError> {
        let pb = get_pasteboard();

        // Try formats in order of preference
        let formats = [
            (PNG_UTI, ImageFormat::Png),
            (JPEG_UTI, ImageFormat::Jpeg),
            (TIFF_UTI, ImageFormat::Tiff),
            (GIF_UTI, ImageFormat::Gif),
        ];

        for (uti, format) in formats {
            if let Some(data) = try_read_type(&pb, uti) {
                return Ok((data, format));
            }
        }

        Err(ClipboardError::NoImageData)
    }

    /// Try to read a specific UTI type from pasteboard
    fn try_read_type(pb: &NSPasteboard, uti: &str) -> Option<Vec<u8>> {
        unsafe {
            let ns_type = NSString::from_str(uti);
            let data: Option<Retained<NSData>> = pb.dataForType(&ns_type);
            data.map(|d| d.bytes().to_vec())
        }
    }

    /// Write a string (file path) to clipboard
    pub fn write_string(s: &str) -> Result<(), ClipboardError> {
        let pb = get_pasteboard();
        unsafe {
            pb.clearContents();
            let ns_string = NSString::from_str(s);
            let success = pb.setString_forType(&ns_string, objc2_app_kit::NSPasteboardTypeString);
            if success {
                Ok(())
            } else {
                Err(ClipboardError::WriteError(
                    "Failed to write string to pasteboard".to_string(),
                ))
            }
        }
    }

    /// Check if clipboard contains image data
    pub fn has_image() -> bool {
        let pb = get_pasteboard();
        let types = [PNG_UTI, JPEG_UTI, TIFF_UTI, GIF_UTI];

        for uti in types {
            unsafe {
                let ns_type = NSString::from_str(uti);
                let data: Option<Retained<NSData>> = pb.dataForType(&ns_type);
                if data.is_some() {
                    return true;
                }
            }
        }
        false
    }

    /// Write image data to clipboard
    pub fn write_image(data: &[u8], format: &ImageFormat) -> Result<(), ClipboardError> {
        let pb = get_pasteboard();
        let uti = match format {
            ImageFormat::Png => PNG_UTI,
            ImageFormat::Jpeg => JPEG_UTI,
            ImageFormat::Tiff => TIFF_UTI,
            ImageFormat::Gif => GIF_UTI,
        };

        unsafe {
            pb.clearContents();
            let ns_data = NSData::with_bytes(data);
            let ns_type = NSString::from_str(uti);
            let success = pb.setData_forType(Some(&ns_data), &ns_type);
            if success {
                Ok(())
            } else {
                Err(ClipboardError::WriteError(
                    "Failed to write image to pasteboard".to_string(),
                ))
            }
        }
    }
}

#[cfg(target_os = "macos")]
pub use macos::*;

#[cfg(target_os = "linux")]
mod linux {
    use super::*;
    use arboard::Clipboard;
    use image::{ImageBuffer, ImageFormat as ImgFormat, Rgba};
    use sha2::{Digest, Sha256};
    use std::io::Cursor;
    use std::sync::atomic::{AtomicU64, Ordering};

    /// Tracks the last known clipboard image hash
    static LAST_IMAGE_HASH: AtomicU64 = AtomicU64::new(0);

    /// Check what display server is available
    pub fn display_server_available() -> bool {
        std::env::var("WAYLAND_DISPLAY").is_ok() || std::env::var("DISPLAY").is_ok()
    }

    /// Check if clipboard has changed since last check
    pub fn has_changed() -> bool {
        if !display_server_available() {
            return false;
        }

        let Ok(mut clipboard) = Clipboard::new() else {
            return false;
        };

        let Ok(img) = clipboard.get_image() else {
            return false;
        };

        // Hash the image data to detect changes
        let mut hasher = Sha256::new();
        hasher.update(&img.bytes);
        let hash_bytes = hasher.finalize();
        let hash = u64::from_le_bytes(hash_bytes[..8].try_into().unwrap());

        let last = LAST_IMAGE_HASH.load(Ordering::SeqCst);
        if hash != last && last != 0 {
            LAST_IMAGE_HASH.store(hash, Ordering::SeqCst);
            true
        } else {
            if last == 0 {
                LAST_IMAGE_HASH.store(hash, Ordering::SeqCst);
            }
            false
        }
    }

    /// Reset the change tracking (useful for initialization)
    pub fn reset_change_tracking() {
        if !display_server_available() {
            return;
        }

        let Ok(mut clipboard) = Clipboard::new() else {
            return;
        };

        if let Ok(img) = clipboard.get_image() {
            let mut hasher = Sha256::new();
            hasher.update(&img.bytes);
            let hash_bytes = hasher.finalize();
            let hash = u64::from_le_bytes(hash_bytes[..8].try_into().unwrap());
            LAST_IMAGE_HASH.store(hash, Ordering::SeqCst);
        }
    }

    /// Try to read image data from clipboard
    /// Returns the image bytes and detected format (always PNG after conversion)
    pub fn read_image() -> Result<(Vec<u8>, ImageFormat), ClipboardError> {
        if !display_server_available() {
            return Err(ClipboardError::ReadError(
                "No display server available (DISPLAY or WAYLAND_DISPLAY not set)".to_string(),
            ));
        }

        let mut clipboard =
            Clipboard::new().map_err(|e| ClipboardError::ReadError(e.to_string()))?;

        let img = clipboard
            .get_image()
            .map_err(|_| ClipboardError::NoImageData)?;

        // arboard returns RGBA pixels, convert to PNG
        let image_buffer: ImageBuffer<Rgba<u8>, Vec<u8>> = ImageBuffer::from_raw(
            img.width as u32,
            img.height as u32,
            img.bytes.into_owned(),
        )
        .ok_or_else(|| ClipboardError::ReadError("Failed to create image buffer".to_string()))?;

        let mut png_data = Cursor::new(Vec::new());
        image_buffer
            .write_to(&mut png_data, ImgFormat::Png)
            .map_err(|e| ClipboardError::ReadError(format!("Failed to encode PNG: {}", e)))?;

        Ok((png_data.into_inner(), ImageFormat::Png))
    }

    /// Write a string (file path) to clipboard
    pub fn write_string(s: &str) -> Result<(), ClipboardError> {
        if !display_server_available() {
            return Err(ClipboardError::WriteError(
                "No display server available (DISPLAY or WAYLAND_DISPLAY not set)".to_string(),
            ));
        }

        let mut clipboard =
            Clipboard::new().map_err(|e| ClipboardError::WriteError(e.to_string()))?;

        clipboard
            .set_text(s.to_string())
            .map_err(|e| ClipboardError::WriteError(e.to_string()))
    }

    /// Check if clipboard contains image data
    pub fn has_image() -> bool {
        if !display_server_available() {
            return false;
        }

        Clipboard::new()
            .and_then(|mut cb| cb.get_image())
            .is_ok()
    }

    /// Write image data to clipboard
    pub fn write_image(data: &[u8], format: &ImageFormat) -> Result<(), ClipboardError> {
        use arboard::ImageData;
        use image::io::Reader as ImageReader;

        if !display_server_available() {
            return Err(ClipboardError::WriteError(
                "No display server available (DISPLAY or WAYLAND_DISPLAY not set)".to_string(),
            ));
        }

        // Decode the image to get RGBA pixels (arboard requires this format)
        let img = ImageReader::new(Cursor::new(data))
            .with_guessed_format()
            .map_err(|e| ClipboardError::WriteError(format!("Failed to read image format: {}", e)))?
            .decode()
            .map_err(|e| ClipboardError::WriteError(format!("Failed to decode image: {}", e)))?;

        let rgba = img.to_rgba8();
        let (width, height) = rgba.dimensions();

        let image_data = ImageData {
            width: width as usize,
            height: height as usize,
            bytes: rgba.into_raw().into(),
        };

        let mut clipboard =
            Clipboard::new().map_err(|e| ClipboardError::WriteError(e.to_string()))?;

        clipboard
            .set_image(image_data)
            .map_err(|e| ClipboardError::WriteError(format!("Failed to set clipboard image: {}", e)))?;

        // Suppress unused warning for format parameter on Linux
        let _ = format;

        Ok(())
    }
}

#[cfg(target_os = "linux")]
pub use linux::*;

// Stub for unsupported platforms (Windows, etc.)
#[cfg(not(any(target_os = "macos", target_os = "linux")))]
mod stub {
    use super::*;

    pub fn has_changed() -> bool {
        false
    }

    pub fn reset_change_tracking() {}

    pub fn read_image() -> Result<(Vec<u8>, ImageFormat), ClipboardError> {
        Err(ClipboardError::ReadError(
            "Clipboard access only supported on macOS and Linux".to_string(),
        ))
    }

    pub fn write_string(_s: &str) -> Result<(), ClipboardError> {
        Err(ClipboardError::WriteError(
            "Clipboard access only supported on macOS and Linux".to_string(),
        ))
    }

    pub fn has_image() -> bool {
        false
    }

    pub fn write_image(_data: &[u8], _format: &ImageFormat) -> Result<(), ClipboardError> {
        Err(ClipboardError::WriteError(
            "Clipboard access only supported on macOS and Linux".to_string(),
        ))
    }
}

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
pub use stub::*;
