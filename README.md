# cbsync

Sync clipboard images between Macs over SSH.

## The Problem

When SSHing from a laptop to a desktop Mac, pasting images into CLI tools doesn't work. There's no standard protocol for binary clipboard data over SSH - TTY only handles text, and OSC 52 (which terminals like Ghostty support) is limited to text as well.

This means when using tools like Claude Code or other CLI applications that accept images, you have to:
1. Save the screenshot locally
2. `scp` it to the remote machine
3. Reference the path manually

## The Solution

cbsync runs a daemon on both machines:
- **Listener** on the main Mac (SSH host) - receives images and saves them
- **Sender** on the laptop - watches clipboard and sends images automatically

When you copy a screenshot on your laptop, cbsync automatically transfers it through the SSH tunnel and puts the file path in the clipboard on your main Mac, ready to paste.

## Installation

### Build from source

```bash
git clone https://github.com/fcoury/cbsync
cd cbsync
cargo build --release
```

### Install as daemon

On your **main Mac** (the one you SSH into):

```bash
cargo run --release -- install listen
```

On your **laptop** (the one you SSH from):

```bash
cargo run --release -- install serve
```

## Setup

### 1. Configure SSH (on laptop)

Run the setup command to configure SSH port forwarding:

```bash
cbsync setup <ssh-host-alias>
```

For example:
```bash
cbsync setup main-mac
```

This will:
- Save the configuration to `~/.config/cbsync/config.toml`
- Add `LocalForward 2427 localhost:2427` to your `~/.ssh/config`

If the SSH host doesn't exist in your config, you'll need to add it:

```
Host main-mac
  HostName 192.168.1.100  # or your Mac's IP/hostname
  User yourusername
  LocalForward 2427 localhost:2427
```

### 2. Start the listener (on main Mac)

```bash
cbsync listen
```

Or install as a daemon that starts automatically:
```bash
cbsync install listen
```

### 3. SSH to your main Mac (from laptop)

```bash
ssh main-mac
```

The SSH connection must be active for the port forward to work.

### 4. Start the sender (on laptop)

```bash
cbsync serve
```

Or install as a daemon:
```bash
cbsync install serve
```

## Usage

Once both daemons are running and you have an active SSH connection:

1. **Copy a screenshot** on your laptop (Cmd+Shift+4, etc.)
2. The image is **automatically transferred** to your main Mac
3. The **file path** is copied to your main Mac's clipboard
4. **Paste the path** into any CLI tool

Images are saved to `/tmp/clipboard-sync/` with timestamps.

### Manual send

To send the current clipboard image once without running the daemon:

```bash
cbsync send
```

### Check status

```bash
cbsync status        # Check connection to listener
cbsync daemon-status # Check if daemons are installed/running
cbsync config        # Show current configuration
```

## Commands

| Command | Description |
|---------|-------------|
| `cbsync listen` | Start listener (on main Mac) |
| `cbsync serve` | Start sender daemon (on laptop) |
| `cbsync send` | Send current clipboard image once |
| `cbsync status` | Check connection to listener |
| `cbsync setup <host>` | Configure SSH and save settings |
| `cbsync config` | Show current configuration |
| `cbsync install listen` | Install listener as LaunchAgent |
| `cbsync install serve` | Install sender as LaunchAgent |
| `cbsync uninstall` | Remove LaunchAgent daemon |
| `cbsync daemon-status` | Show daemon installation status |

## Architecture

```
┌─────────────────────────────────────────────────────────────────┐
│                         LAPTOP (mba)                            │
│  ┌─────────────────┐      ┌─────────────────────────────────┐  │
│  │   Clipboard     │      │        cbsync serve             │  │
│  │  (screenshot)   │─────▶│   watches clipboard for images  │  │
│  └─────────────────┘      │   sends via TCP to localhost    │  │
│                           └──────────────┬──────────────────┘  │
│                                          │                      │
│                                          ▼                      │
│                           ┌─────────────────────────────────┐  │
│                           │      localhost:2427             │  │
│                           │   (SSH LocalForward tunnel)     │  │
│                           └──────────────┬──────────────────┘  │
└──────────────────────────────────────────┼──────────────────────┘
                                           │
                              SSH Connection with
                              LocalForward 2427
                                           │
┌──────────────────────────────────────────┼──────────────────────┐
│                      MAIN MAC (m3pro)    │                      │
│                           ┌──────────────▼──────────────────┐  │
│                           │      localhost:2427             │  │
│                           │     (forwarded from laptop)     │  │
│                           └──────────────┬──────────────────┘  │
│                                          │                      │
│                                          ▼                      │
│  ┌─────────────────┐      ┌─────────────────────────────────┐  │
│  │   Clipboard     │      │       cbsync listen             │  │
│  │  (file path)    │◀─────│   receives images via TCP       │  │
│  └─────────────────┘      │   saves to /tmp/clipboard-sync  │  │
│                           │   copies path to clipboard      │  │
│                           └─────────────────────────────────┘  │
└─────────────────────────────────────────────────────────────────┘
```

## Protocol

Messages are JSON objects terminated by newlines:

```json
{"type":"image","hash":"abc123...","format":"png","data":"base64..."}
{"type":"ack","hash":"abc123...","path":"/tmp/clipboard-sync/..."}
{"type":"ping"}
{"type":"pong"}
```

Images are verified using SHA256 hashes to detect corruption and duplicates.

## Files

| Path | Description |
|------|-------------|
| `~/.config/cbsync/config.toml` | Configuration file |
| `~/Library/LaunchAgents/com.cbsync.listen.plist` | Listener daemon (main Mac) |
| `~/Library/LaunchAgents/com.cbsync.serve.plist` | Sender daemon (laptop) |
| `/tmp/cbsync-listen.log` | Listener logs |
| `/tmp/cbsync-serve.log` | Sender logs |
| `/tmp/clipboard-sync/` | Saved images |
| `/usr/local/bin/cbsync` | Installed binary |

## Troubleshooting

### "Connection refused" on laptop

1. Make sure `cbsync listen` is running on the main Mac
2. Make sure you have an active SSH connection with port forwarding
3. Check that LocalForward is configured: `grep LocalForward ~/.ssh/config`

### Daemon not starting

Check the logs:
```bash
tail -f /tmp/cbsync-listen.log  # on main Mac
tail -f /tmp/cbsync-serve.log   # on laptop
```

### Images not syncing

1. Verify connection: `cbsync status`
2. Check if clipboard has an image: `cbsync send` (will error if no image)
3. Make sure the SSH tunnel is active (requires active SSH session)

## Requirements

- macOS (uses NSPasteboard for clipboard access)
- Rust 1.70+ (for building)
- SSH access between machines

## License

MIT
