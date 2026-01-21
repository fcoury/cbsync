//! Daemon installation for macOS (launchd) and Linux (systemd)
//!
//! Handles installing cbsync as a system daemon for automatic startup.

use std::path::PathBuf;
use std::process::Command;
use thiserror::Error;

#[derive(Error, Debug)]
#[allow(dead_code)]
pub enum InstallError {
    #[error("IO error: {0}")]
    Io(#[from] std::io::Error),
    #[error("Failed to get current executable path")]
    NoExecutable,
    #[error("Failed to get home directory")]
    NoHomeDir,
    #[error("Command failed: {0}")]
    CommandFailed(String),
    #[error("Platform not supported")]
    UnsupportedPlatform,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    Listen,
    Serve,
}

#[allow(dead_code)]
impl Role {
    pub fn label(&self) -> &'static str {
        match self {
            Role::Listen => "com.cbsync.listen",
            Role::Serve => "com.cbsync.serve",
        }
    }

    pub fn command(&self) -> &'static str {
        match self {
            Role::Listen => "listen",
            Role::Serve => "serve",
        }
    }

    pub fn log_file(&self) -> &'static str {
        match self {
            Role::Listen => "/tmp/cbsync-listen.log",
            Role::Serve => "/tmp/cbsync-serve.log",
        }
    }

    pub fn description(&self) -> &'static str {
        match self {
            Role::Listen => "listener (receives images)",
            Role::Serve => "sender (watches clipboard)",
        }
    }

    /// Service name for systemd
    pub fn systemd_name(&self) -> &'static str {
        match self {
            Role::Listen => "cbsync-listen",
            Role::Serve => "cbsync-serve",
        }
    }
}

// ============================================================================
// macOS implementation using launchd
// ============================================================================

#[cfg(target_os = "macos")]
mod platform {
    use super::*;

    pub fn install(role: Role) -> Result<(), InstallError> {
        println!("Installing cbsync as {}...", role.description());

        // Step 1: Copy binary to /usr/local/bin
        let current_exe = std::env::current_exe().map_err(|_| InstallError::NoExecutable)?;
        let install_path = PathBuf::from("/usr/local/bin/cbsync");

        println!("  Copying binary to {}...", install_path.display());

        // Try to copy directly first, fall back to sudo
        if std::fs::copy(&current_exe, &install_path).is_err() {
            // Need sudo
            println!("  Need elevated permissions, using sudo...");
            let status = Command::new("sudo")
                .args(["cp", current_exe.to_str().unwrap(), "/usr/local/bin/cbsync"])
                .status()?;

            if !status.success() {
                return Err(InstallError::CommandFailed(
                    "Failed to copy binary".to_string(),
                ));
            }

            // Make executable
            let status = Command::new("sudo")
                .args(["chmod", "+x", "/usr/local/bin/cbsync"])
                .status()?;

            if !status.success() {
                return Err(InstallError::CommandFailed(
                    "Failed to set executable permission".to_string(),
                ));
            }
        }

        // Step 2: Create LaunchAgent plist
        let home = std::env::var("HOME").map_err(|_| InstallError::NoHomeDir)?;
        let launch_agents_dir = PathBuf::from(&home).join("Library/LaunchAgents");
        std::fs::create_dir_all(&launch_agents_dir)?;

        let plist_path = launch_agents_dir.join(format!("{}.plist", role.label()));
        let plist_content = generate_plist(role);

        println!("  Creating {}...", plist_path.display());
        std::fs::write(&plist_path, plist_content)?;

        // Step 3: Unload if already loaded (ignore errors)
        let _ = Command::new("launchctl")
            .args(["unload", plist_path.to_str().unwrap()])
            .output();

        // Step 4: Load the LaunchAgent
        println!("  Loading LaunchAgent...");
        let status = Command::new("launchctl")
            .args(["load", plist_path.to_str().unwrap()])
            .status()?;

        if !status.success() {
            return Err(InstallError::CommandFailed(
                "Failed to load LaunchAgent".to_string(),
            ));
        }

        println!();
        println!("Installation complete!");
        println!();
        println!("The cbsync {} daemon is now running.", role.command());
        println!("  Logs: {}", role.log_file());
        println!("  Status: launchctl list | grep cbsync");
        println!("  Stop: cbsync uninstall");

        Ok(())
    }

    pub fn uninstall(remove_binary: bool) -> Result<(), InstallError> {
        println!("Uninstalling cbsync daemon...");

        let home = std::env::var("HOME").map_err(|_| InstallError::NoHomeDir)?;
        let launch_agents_dir = PathBuf::from(&home).join("Library/LaunchAgents");

        // Try to unload and remove both possible plists
        for role in [Role::Listen, Role::Serve] {
            let plist_path = launch_agents_dir.join(format!("{}.plist", role.label()));

            if plist_path.exists() {
                println!("  Unloading {}...", role.label());
                let _ = Command::new("launchctl")
                    .args(["unload", plist_path.to_str().unwrap()])
                    .output();

                println!("  Removing {}...", plist_path.display());
                std::fs::remove_file(&plist_path)?;
            }
        }

        // Optionally remove binary
        if remove_binary {
            let binary_path = PathBuf::from("/usr/local/bin/cbsync");
            if binary_path.exists() {
                println!("  Removing binary...");
                if std::fs::remove_file(&binary_path).is_err() {
                    println!("  Need elevated permissions, using sudo...");
                    let status = Command::new("sudo")
                        .args(["rm", "/usr/local/bin/cbsync"])
                        .status()?;

                    if !status.success() {
                        return Err(InstallError::CommandFailed(
                            "Failed to remove binary".to_string(),
                        ));
                    }
                }
            }
        }

        println!();
        println!("Uninstall complete!");

        Ok(())
    }

    pub fn status() -> Result<(), InstallError> {
        let home = std::env::var("HOME").map_err(|_| InstallError::NoHomeDir)?;
        let launch_agents_dir = PathBuf::from(&home).join("Library/LaunchAgents");
        let binary_path = PathBuf::from("/usr/local/bin/cbsync");

        println!("Binary: {}", binary_path.display());
        if binary_path.exists() {
            println!("  Status: installed");
        } else {
            println!("  Status: not installed");
        }

        println!();

        for role in [Role::Listen, Role::Serve] {
            let plist_path = launch_agents_dir.join(format!("{}.plist", role.label()));

            println!("Daemon: {} ({})", role.label(), role.description());
            if plist_path.exists() {
                // Check if running
                let output = Command::new("launchctl")
                    .args(["list", role.label()])
                    .output()?;

                if output.status.success() {
                    let stdout = String::from_utf8_lossy(&output.stdout);
                    if stdout.contains("PID") || !stdout.trim().is_empty() {
                        println!("  Status: running");
                    } else {
                        println!("  Status: loaded but not running");
                    }
                } else {
                    println!("  Status: installed but not loaded");
                }
                println!("  Plist: {}", plist_path.display());
                println!("  Logs: {}", role.log_file());
            } else {
                println!("  Status: not installed");
            }
            println!();
        }

        Ok(())
    }

    fn generate_plist(role: Role) -> String {
        format!(
            r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>Label</key>
    <string>{label}</string>

    <key>ProgramArguments</key>
    <array>
        <string>/usr/local/bin/cbsync</string>
        <string>{command}</string>
    </array>

    <key>RunAtLoad</key>
    <true/>

    <key>KeepAlive</key>
    <true/>

    <key>StandardOutPath</key>
    <string>{log}</string>

    <key>StandardErrorPath</key>
    <string>{log}</string>

    <key>ProcessType</key>
    <string>Background</string>
</dict>
</plist>
"#,
            label = role.label(),
            command = role.command(),
            log = role.log_file()
        )
    }
}

// ============================================================================
// Linux implementation using systemd user services
// ============================================================================

#[cfg(target_os = "linux")]
mod platform {
    use super::*;

    fn systemd_user_dir() -> Result<PathBuf, InstallError> {
        let home = std::env::var("HOME").map_err(|_| InstallError::NoHomeDir)?;
        Ok(PathBuf::from(home).join(".config/systemd/user"))
    }

    fn generate_service(role: Role) -> String {
        format!(
            r#"[Unit]
Description=cbsync {description}
After=graphical-session.target
Wants=graphical-session.target

[Service]
Type=simple
ExecStart=/usr/local/bin/cbsync {command}
Restart=always
RestartSec=5
StandardOutput=append:{log}
StandardErrorOutput=append:{log}

# Environment for clipboard access
# These are inherited from the user session when started via graphical-session.target

[Install]
WantedBy=graphical-session.target
"#,
            description = role.description(),
            command = role.command(),
            log = role.log_file()
        )
    }

    pub fn install(role: Role) -> Result<(), InstallError> {
        println!("Installing cbsync as {}...", role.description());

        // Step 1: Copy binary to /usr/local/bin
        let current_exe = std::env::current_exe().map_err(|_| InstallError::NoExecutable)?;
        let install_path = PathBuf::from("/usr/local/bin/cbsync");

        println!("  Copying binary to {}...", install_path.display());

        // Try to copy directly first, fall back to sudo
        if std::fs::copy(&current_exe, &install_path).is_err() {
            println!("  Need elevated permissions, using sudo...");
            let status = Command::new("sudo")
                .args(["cp", current_exe.to_str().unwrap(), "/usr/local/bin/cbsync"])
                .status()?;

            if !status.success() {
                return Err(InstallError::CommandFailed(
                    "Failed to copy binary".to_string(),
                ));
            }

            let status = Command::new("sudo")
                .args(["chmod", "+x", "/usr/local/bin/cbsync"])
                .status()?;

            if !status.success() {
                return Err(InstallError::CommandFailed(
                    "Failed to set executable permission".to_string(),
                ));
            }
        }

        // Step 2: Create systemd user service directory
        let service_dir = systemd_user_dir()?;
        std::fs::create_dir_all(&service_dir)?;

        // Step 3: Write service file
        let service_file = service_dir.join(format!("{}.service", role.systemd_name()));
        let service_content = generate_service(role);

        println!("  Creating {}...", service_file.display());
        std::fs::write(&service_file, service_content)?;

        // Step 4: Reload systemd daemon
        println!("  Reloading systemd...");
        let status = Command::new("systemctl")
            .args(["--user", "daemon-reload"])
            .status()?;

        if !status.success() {
            return Err(InstallError::CommandFailed(
                "Failed to reload systemd".to_string(),
            ));
        }

        // Step 5: Enable and start the service
        println!("  Enabling and starting service...");
        let status = Command::new("systemctl")
            .args(["--user", "enable", "--now", role.systemd_name()])
            .status()?;

        if !status.success() {
            return Err(InstallError::CommandFailed(
                "Failed to enable/start service".to_string(),
            ));
        }

        println!();
        println!("Installation complete!");
        println!();
        println!("The cbsync {} daemon is now running.", role.command());
        println!("  Logs: {}", role.log_file());
        println!("  Status: systemctl --user status {}", role.systemd_name());
        println!("  Journal: journalctl --user -u {} -f", role.systemd_name());
        println!("  Stop: cbsync uninstall");
        println!();
        println!("Note: The service requires a graphical session for clipboard access.");
        println!("If running headless, only 'listen' mode will work.");

        Ok(())
    }

    pub fn uninstall(remove_binary: bool) -> Result<(), InstallError> {
        println!("Uninstalling cbsync daemon...");

        let service_dir = systemd_user_dir()?;

        // Stop and disable both services
        for role in [Role::Listen, Role::Serve] {
            let service_file = service_dir.join(format!("{}.service", role.systemd_name()));

            if service_file.exists() {
                println!("  Stopping {}...", role.systemd_name());
                let _ = Command::new("systemctl")
                    .args(["--user", "stop", role.systemd_name()])
                    .output();

                println!("  Disabling {}...", role.systemd_name());
                let _ = Command::new("systemctl")
                    .args(["--user", "disable", role.systemd_name()])
                    .output();

                println!("  Removing {}...", service_file.display());
                std::fs::remove_file(&service_file)?;
            }
        }

        // Reload systemd
        let _ = Command::new("systemctl")
            .args(["--user", "daemon-reload"])
            .output();

        // Optionally remove binary
        if remove_binary {
            let binary_path = PathBuf::from("/usr/local/bin/cbsync");
            if binary_path.exists() {
                println!("  Removing binary...");
                if std::fs::remove_file(&binary_path).is_err() {
                    println!("  Need elevated permissions, using sudo...");
                    let status = Command::new("sudo")
                        .args(["rm", "/usr/local/bin/cbsync"])
                        .status()?;

                    if !status.success() {
                        return Err(InstallError::CommandFailed(
                            "Failed to remove binary".to_string(),
                        ));
                    }
                }
            }
        }

        println!();
        println!("Uninstall complete!");

        Ok(())
    }

    pub fn status() -> Result<(), InstallError> {
        let service_dir = systemd_user_dir()?;
        let binary_path = PathBuf::from("/usr/local/bin/cbsync");

        // Check display server
        let display_server = if std::env::var("WAYLAND_DISPLAY").is_ok() {
            "Wayland"
        } else if std::env::var("DISPLAY").is_ok() {
            "X11"
        } else {
            "None (headless)"
        };

        println!("Display server: {}", display_server);
        println!();

        println!("Binary: {}", binary_path.display());
        if binary_path.exists() {
            println!("  Status: installed");
        } else {
            println!("  Status: not installed");
        }

        println!();

        for role in [Role::Listen, Role::Serve] {
            let service_file = service_dir.join(format!("{}.service", role.systemd_name()));

            println!(
                "Service: {} ({})",
                role.systemd_name(),
                role.description()
            );

            if service_file.exists() {
                // Check if running
                let output = Command::new("systemctl")
                    .args(["--user", "is-active", role.systemd_name()])
                    .output()?;

                let status_str = String::from_utf8_lossy(&output.stdout).trim().to_string();
                println!("  Status: {}", status_str);
                println!("  Service: {}", service_file.display());
                println!("  Logs: {}", role.log_file());
            } else {
                println!("  Status: not installed");
            }
            println!();
        }

        Ok(())
    }
}

// ============================================================================
// Unsupported platforms
// ============================================================================

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
mod platform {
    use super::*;

    pub fn install(_role: Role) -> Result<(), InstallError> {
        Err(InstallError::UnsupportedPlatform)
    }

    pub fn uninstall(_remove_binary: bool) -> Result<(), InstallError> {
        Err(InstallError::UnsupportedPlatform)
    }

    pub fn status() -> Result<(), InstallError> {
        Err(InstallError::UnsupportedPlatform)
    }
}

// ============================================================================
// Public API
// ============================================================================

/// Install cbsync as a daemon
pub fn install(role: Role) -> Result<(), InstallError> {
    platform::install(role)
}

/// Uninstall cbsync daemon
pub fn uninstall(remove_binary: bool) -> Result<(), InstallError> {
    platform::uninstall(remove_binary)
}

/// Check if daemon is installed and running
pub fn status() -> Result<(), InstallError> {
    platform::status()
}
