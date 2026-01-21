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
}

#[cfg(target_os = "macos")]
pub use macos::*;

#[cfg(not(target_os = "macos"))]
mod stub {
    use super::*;

    pub fn has_changed() -> bool {
        false
    }

    pub fn reset_change_tracking() {}

    pub fn read_image() -> Result<(Vec<u8>, ImageFormat), ClipboardError> {
        Err(ClipboardError::ReadError(
            "Clipboard access only supported on macOS".to_string(),
        ))
    }

    pub fn write_string(_s: &str) -> Result<(), ClipboardError> {
        Err(ClipboardError::WriteError(
            "Clipboard access only supported on macOS".to_string(),
        ))
    }

    pub fn has_image() -> bool {
        false
    }
}

#[cfg(not(target_os = "macos"))]
pub use stub::*;
