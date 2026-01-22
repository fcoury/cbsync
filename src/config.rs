//! Configuration file handling for cbsync
//!
//! Stores settings in ~/.config/cbsync.toml

use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use thiserror::Error;

const CONFIG_DIR: &str = "cbsync";
const CONFIG_FILE: &str = "config.toml";

#[derive(Error, Debug)]
pub enum ConfigError {
    #[error("IO error: {0}")]
    Io(#[from] std::io::Error),
    #[error("TOML parse error: {0}")]
    TomlParse(#[from] toml::de::Error),
    #[error("TOML serialize error: {0}")]
    TomlSerialize(#[from] toml::ser::Error),
    #[error("Could not determine config directory")]
    NoConfigDir,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Config {
    /// Connection host (always 127.0.0.1 - the local SSH tunnel endpoint)
    #[serde(default = "default_host")]
    pub host: String,
    /// Port to use (default: 2427)
    pub port: Option<u16>,
    /// SSH host alias for the tunnel (used for setup reference)
    pub ssh_host: Option<String>,
    /// Skip duplicate images based on content hash (default: false)
    #[serde(default)]
    pub skip_duplicates: bool,
}

fn default_host() -> String {
    "127.0.0.1".to_string()
}

impl Default for Config {
    fn default() -> Self {
        Self {
            host: default_host(),
            port: None,
            ssh_host: None,
            skip_duplicates: false,
        }
    }
}

impl Config {
    /// Load config from file, or return default if not found
    pub fn load() -> Result<Self, ConfigError> {
        let path = config_path()?;
        if !path.exists() {
            return Ok(Self::default());
        }
        let contents = std::fs::read_to_string(&path)?;
        Ok(toml::from_str(&contents)?)
    }

    /// Save config to file
    pub fn save(&self) -> Result<(), ConfigError> {
        let path = config_path()?;
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let contents = toml::to_string_pretty(self)?;
        std::fs::write(&path, contents)?;
        Ok(())
    }

    /// Get the configured port or default
    pub fn port(&self) -> u16 {
        self.port.unwrap_or(2427)
    }

    /// Get the connection host (always localhost for SSH tunnel)
    pub fn host(&self) -> &str {
        &self.host
    }
}

/// Get the path to the config file
pub fn config_path() -> Result<PathBuf, ConfigError> {
    let config_dir = dirs::config_dir().ok_or(ConfigError::NoConfigDir)?;
    Ok(config_dir.join(CONFIG_DIR).join(CONFIG_FILE))
}

/// Module for SSH config manipulation
pub mod ssh {
    use super::dirs;
    use std::path::PathBuf;
    use tracing::info;

    /// Get the SSH config path
    pub fn ssh_config_path() -> PathBuf {
        dirs::home_dir()
            .map(|h| h.join(".ssh").join("config"))
            .unwrap_or_else(|| PathBuf::from("~/.ssh/config"))
    }

    /// Check if SSH config has the LocalForward entry for cbsync
    pub fn has_cbsync_forward(host: &str) -> std::io::Result<bool> {
        let path = ssh_config_path();
        if !path.exists() {
            return Ok(false);
        }
        let contents = std::fs::read_to_string(&path)?;

        // Look for a Host block with our LocalForward
        let mut in_host_block = false;
        let mut found_forward = false;

        for line in contents.lines() {
            let trimmed = line.trim();

            if trimmed.to_lowercase().starts_with("host ") {
                let host_value = trimmed[5..].trim();
                in_host_block = host_value == host || host_value.split_whitespace().any(|h| h == host);
                if !in_host_block {
                    found_forward = false;
                }
            } else if in_host_block && trimmed.to_lowercase().starts_with("localforward") {
                if trimmed.contains("2427") {
                    found_forward = true;
                }
            }
        }

        Ok(found_forward)
    }

    /// Add or update SSH config entry for cbsync
    pub fn setup_ssh_config(host: &str) -> std::io::Result<SetupResult> {
        let path = ssh_config_path();

        // Ensure .ssh directory exists
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }

        // Read existing config or start fresh
        let contents = if path.exists() {
            std::fs::read_to_string(&path)?
        } else {
            String::new()
        };

        // Check if host block exists
        let has_host_block = contents.lines().any(|line| {
            let trimmed = line.trim();
            trimmed.to_lowercase().starts_with("host ") && {
                let host_value = trimmed[5..].trim();
                host_value == host || host_value.split_whitespace().any(|h| h == host)
            }
        });

        if has_host_block {
            // Check if LocalForward already exists
            if has_cbsync_forward(host)? {
                return Ok(SetupResult::AlreadyConfigured);
            }

            // Add LocalForward to existing host block
            let mut new_contents = String::new();
            let mut in_target_block = false;
            let mut added = false;

            for line in contents.lines() {
                let trimmed = line.trim();

                if trimmed.to_lowercase().starts_with("host ") {
                    // If we were in the target block and haven't added yet, add before next Host
                    if in_target_block && !added {
                        new_contents.push_str("  LocalForward 2427 localhost:2427\n");
                        added = true;
                    }

                    let host_value = trimmed[5..].trim();
                    in_target_block = host_value == host || host_value.split_whitespace().any(|h| h == host);
                }

                new_contents.push_str(line);
                new_contents.push('\n');

                // Add LocalForward right after the Host line
                if in_target_block && !added && trimmed.to_lowercase().starts_with("host ") {
                    new_contents.push_str("  LocalForward 2427 localhost:2427\n");
                    added = true;
                }
            }

            // If we reached the end while in target block
            if in_target_block && !added {
                new_contents.push_str("  LocalForward 2427 localhost:2427\n");
            }

            std::fs::write(&path, new_contents)?;
            info!("Added LocalForward to existing Host {} block", host);
            Ok(SetupResult::AddedForward)
        } else {
            // Append new host block
            let mut new_contents = contents;
            if !new_contents.is_empty() && !new_contents.ends_with('\n') {
                new_contents.push('\n');
            }
            if !new_contents.is_empty() {
                new_contents.push('\n');
            }
            new_contents.push_str(&format!(
                "Host {}\n  LocalForward 2427 localhost:2427\n",
                host
            ));

            std::fs::write(&path, new_contents)?;
            info!("Created new Host {} block with LocalForward", host);
            Ok(SetupResult::CreatedHostBlock)
        }
    }

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum SetupResult {
        AlreadyConfigured,
        AddedForward,
        CreatedHostBlock,
    }
}

// Re-export dirs for convenience
mod dirs {
    use std::path::PathBuf;

    pub fn config_dir() -> Option<PathBuf> {
        std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config"))
    }

    pub fn home_dir() -> Option<PathBuf> {
        std::env::var_os("HOME").map(PathBuf::from)
    }
}
