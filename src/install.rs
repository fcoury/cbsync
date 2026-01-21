//! Daemon installation for macOS using launchd
//!
//! Handles installing cbsync as a LaunchAgent for automatic startup.

use std::path::PathBuf;
use std::process::Command;
use thiserror::Error;

#[derive(Error, Debug)]
pub enum InstallError {
    #[error("IO error: {0}")]
    Io(#[from] std::io::Error),
    #[error("Failed to get current executable path")]
    NoExecutable,
    #[error("Failed to get home directory")]
    NoHomeDir,
    #[error("Command failed: {0}")]
    CommandFailed(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    Listen,
    Serve,
}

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
}

/// Install cbsync as a daemon
pub fn install(role: Role) -> Result<(), InstallError> {
    println!("Installing cbsync as {}...", role.description());

    // Step 1: Copy binary to /usr/local/bin
    let current_exe = std::env::current_exe().map_err(|_| InstallError::NoExecutable)?;
    let install_path = PathBuf::from("/usr/local/bin/cbsync");

    println!("  Copying binary to {}...", install_path.display());

    // Try to copy directly first, fall back to sudo
    if let Err(_) = std::fs::copy(&current_exe, &install_path) {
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

/// Uninstall cbsync daemon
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
            if let Err(_) = std::fs::remove_file(&binary_path) {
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

/// Check if daemon is installed and running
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

/// Generate plist content for a role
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
