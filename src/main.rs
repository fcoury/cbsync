//! cbsync - Clipboard Exchange
//!
//! Sync clipboard images over SSH between machines.
//!
//! ## Setup
//!
//! First, configure cbsync with your SSH host:
//! ```
//! cbsync setup main-mac
//! ```
//!
//! ## Usage
//!
//! On the SSH host (main Mac) - run the listener:
//! ```
//! cbsync listen
//! ```
//!
//! On the client (small Mac) - run the watcher:
//! ```
//! cbsync serve
//! ```
//!
//! Or send a single image:
//! ```
//! cbsync send
//! ```

mod client;
mod clipboard;
mod config;
mod install;
mod protocol;
mod server;

use clap::{Parser, Subcommand, ValueEnum};
use config::{ssh, Config};
use tracing::info;
use tracing_subscriber::EnvFilter;

#[derive(Parser)]
#[command(name = "cbsync")]
#[command(about = "Clipboard Exchange - Sync clipboard images over SSH")]
#[command(version)]
struct Cli {
    #[command(subcommand)]
    command: Commands,

    /// Enable verbose logging
    #[arg(short, long, global = true)]
    verbose: bool,
}

#[derive(Subcommand)]
enum Commands {
    /// Configure cbsync with SSH host and update ~/.ssh/config
    Setup {
        /// SSH host alias or hostname (e.g., main-mac, 192.168.1.100)
        host: String,

        /// Port to use
        #[arg(short, long, default_value = "2427")]
        port: u16,
    },

    /// Run on SSH host: listen for incoming images and save them
    Listen {
        /// Port to listen on
        #[arg(short, long, default_value = "2427")]
        port: u16,
    },

    /// Run on client: watch clipboard and send images automatically
    Serve {
        /// Host to connect to (uses configured host if not specified)
        #[arg(short = 'H', long)]
        host: Option<String>,

        /// Port to connect to
        #[arg(short, long)]
        port: Option<u16>,
    },

    /// Send current clipboard image once
    Send {
        /// Host to connect to (uses configured host if not specified)
        #[arg(short = 'H', long)]
        host: Option<String>,

        /// Port to connect to
        #[arg(short, long)]
        port: Option<u16>,
    },

    /// Check connection status
    Status {
        /// Host to check (uses configured host if not specified)
        #[arg(short = 'H', long)]
        host: Option<String>,

        /// Port to check
        #[arg(short, long)]
        port: Option<u16>,
    },

    /// Show current configuration
    Config,

    /// Install cbsync as a daemon (LaunchAgent)
    Install {
        /// Role to install
        #[arg(value_enum)]
        role: InstallRole,
    },

    /// Uninstall cbsync daemon
    Uninstall {
        /// Also remove the binary from /usr/local/bin
        #[arg(long)]
        remove_binary: bool,
    },

    /// Show daemon installation status
    DaemonStatus,
}

#[derive(Debug, Clone, Copy, ValueEnum)]
enum InstallRole {
    /// Install as listener (on main Mac - receives images)
    Listen,
    /// Install as sender (on small Mac - watches clipboard)
    Serve,
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let cli = Cli::parse();

    // Initialize logging
    let filter = if cli.verbose {
        EnvFilter::new("debug")
    } else {
        EnvFilter::new("info")
    };

    tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_target(false)
        .init();

    // Load config
    let cfg = Config::load().unwrap_or_default();

    match cli.command {
        Commands::Setup { host, port } => {
            run_setup(&host, port)?;
        }

        Commands::Config => {
            show_config(&cfg)?;
        }

        Commands::Listen { port } => {
            info!("Starting cbsync listener on port {}", port);
            server::run(Some(port), cfg.skip_duplicates).await?;
        }

        Commands::Serve { host, port } => {
            let host = resolve_host(host, &cfg);
            let port = port.unwrap_or_else(|| cfg.port());
            info!("Starting cbsync watcher, connecting to {}:{}", host, port);
            let config = client::ClientConfig { host, port };
            client::serve(config).await?;
        }

        Commands::Send { host, port } => {
            let host = resolve_host(host, &cfg);
            let port = port.unwrap_or_else(|| cfg.port());
            let config = client::ClientConfig { host, port };
            client::send_once(config).await?;
        }

        Commands::Status { host, port } => {
            let host = resolve_host(host, &cfg);
            let port = port.unwrap_or_else(|| cfg.port());
            let config = client::ClientConfig { host, port };
            client::status(config).await?;
        }

        Commands::Install { role } => {
            let role = match role {
                InstallRole::Listen => install::Role::Listen,
                InstallRole::Serve => install::Role::Serve,
            };
            install::install(role)?;
        }

        Commands::Uninstall { remove_binary } => {
            install::uninstall(remove_binary)?;
        }

        Commands::DaemonStatus => {
            install::status()?;
        }
    }

    Ok(())
}

fn resolve_host(host: Option<String>, cfg: &Config) -> String {
    host.unwrap_or_else(|| cfg.host().to_string())
}

fn run_setup(ssh_host: &str, port: u16) -> Result<(), Box<dyn std::error::Error>> {
    println!("Setting up cbsync for SSH host: {}", ssh_host);

    // Save config - host is always localhost (tunnel endpoint), ssh_host is the SSH alias
    let mut cfg = Config::load().unwrap_or_default();
    cfg.host = "127.0.0.1".to_string();
    cfg.ssh_host = Some(ssh_host.to_string());
    cfg.port = Some(port);
    cfg.save()?;
    println!("  Saved configuration to {}", config::config_path()?.display());

    // Update SSH config
    match ssh::setup_ssh_config(ssh_host)? {
        ssh::SetupResult::AlreadyConfigured => {
            println!("  SSH config already has LocalForward for {}", ssh_host);
        }
        ssh::SetupResult::AddedForward => {
            println!("  Added LocalForward 2427 to existing Host {} block", ssh_host);
        }
        ssh::SetupResult::CreatedHostBlock => {
            println!("  Created new Host {} block with LocalForward 2427", ssh_host);
            println!();
            println!("  Note: You may need to add HostName and User to ~/.ssh/config:");
            println!("    Host {}", ssh_host);
            println!("      HostName <ip-or-hostname>");
            println!("      User <username>");
            println!("      LocalForward 2427 localhost:2427");
        }
    }

    println!();
    println!("Setup complete! Usage:");
    println!("  1. On main Mac:  cbsync listen");
    println!("  2. SSH to main:  ssh {}", ssh_host);
    println!("  3. On this Mac:  cbsync serve");

    Ok(())
}

fn show_config(cfg: &Config) -> Result<(), Box<dyn std::error::Error>> {
    println!("Configuration file: {}", config::config_path()?.display());
    println!();

    println!("Connection host: {}", cfg.host());
    println!("Port: {}", cfg.port());
    println!("Skip duplicates: {}", cfg.skip_duplicates);

    if let Some(ref ssh_host) = cfg.ssh_host {
        println!("SSH host: {}", ssh_host);

        // Check SSH config
        let has_forward = ssh::has_cbsync_forward(ssh_host).unwrap_or(false);
        println!();
        println!("SSH config ({}):", ssh::ssh_config_path().display());
        if has_forward {
            println!("  LocalForward 2427: configured");
        } else {
            println!("  LocalForward 2427: NOT configured (run 'cbsync setup {}' to fix)", ssh_host);
        }
    } else {
        println!("SSH host: (not configured - run 'cbsync setup <host>')");
    }

    Ok(())
}
