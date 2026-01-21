# cbsync

Sync clipboard images between macOS and Linux machines over SSH.

## The Problem

When SSHing from one machine to another, pasting images into CLI tools doesn't work. There's no standard protocol for binary clipboard data over SSH - TTY only handles text, and OSC 52 (which terminals like Ghostty support) is limited to text as well.

This means when using tools like Claude Code or other CLI applications that accept images, you have to:
1. Save the screenshot locally
2. `scp` it to the remote machine
3. Reference the path manually

## The Solution

cbsync runs a daemon on both machines:
- **Receiver** runs `cbsync listen` - receives images and updates clipboard
- **Sender** runs `cbsync serve` - watches clipboard and sends images automatically

When you copy a screenshot on the **sender**, cbsync automatically transfers it through the SSH tunnel and puts the image directly in the clipboard on the **receiver**, ready to paste with Ctrl+V.

**Supported combinations:**
- macOS → macOS
- macOS → Linux
- Linux → macOS
- Linux → Linux

## Installation

### Build from source

```bash
git clone https://github.com/fcoury/cbsync
cd cbsync
cargo build --release
```

### Linux dependencies

On Linux, you may need clipboard dependencies:

```bash
# Debian/Ubuntu
sudo apt install xclip        # X11
sudo apt install wl-clipboard # Wayland

# Fedora
sudo dnf install xclip        # X11
sudo dnf install wl-clipboard # Wayland
```

### Install as daemon

On the **receiver** (the machine you SSH into):

```bash
cargo run --release -- install listen
```

On the **sender** (the machine you SSH from):

```bash
cargo run --release -- install serve
```

## Setup

### 1. Configure SSH (on sender)

Run the setup command to configure SSH port forwarding:

```bash
cbsync setup <ssh-host-alias>
```

For example:
```bash
cbsync setup my-server
```

This will:
- Save the configuration to `~/.config/cbsync/config.toml`
- Add `LocalForward 2427 localhost:2427` to your `~/.ssh/config`

If the SSH host doesn't exist in your config, you'll need to add it:

```
Host my-server
  HostName 192.168.1.100  # or your machine's IP/hostname
  User yourusername
  LocalForward 2427 localhost:2427
```

### 2. Start the listener (on receiver)

```bash
cbsync listen
```

Or install as a daemon that starts automatically:
```bash
cbsync install listen
```

### 3. SSH to the receiver (from sender)

```bash
ssh my-server
```

The SSH connection must be active for the port forward to work.

### 4. Start the sender daemon (on sender)

```bash
cbsync serve
```

Or install as a daemon:
```bash
cbsync install serve
```

## Usage

Once both daemons are running and you have an active SSH connection:

1. **Copy a screenshot** on the sender (Cmd+Shift+4 on macOS, or your screenshot tool)
2. The image is **automatically transferred** to the receiver
3. The **image is placed in the clipboard** on the receiver
4. **Ctrl+V** to paste the image into CLI tools like Claude Code

Images are also saved to `/tmp/clipboard-sync/` with timestamps.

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
| `cbsync listen` | Start listener (on receiver) |
| `cbsync serve` | Start sender daemon (on sender) |
| `cbsync send` | Send current clipboard image once |
| `cbsync status` | Check connection to listener |
| `cbsync setup <host>` | Configure SSH and save settings |
| `cbsync config` | Show current configuration |
| `cbsync install listen` | Install listener as system daemon |
| `cbsync install serve` | Install sender as system daemon |
| `cbsync uninstall` | Remove daemon |
| `cbsync daemon-status` | Show daemon installation status |

## Architecture

```
┌─────────────────────────────────────────────────────────────────┐
│                           SENDER                                │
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
│                         RECEIVER         │                      │
│                           ┌──────────────▼──────────────────┐  │
│                           │      localhost:2427             │  │
│                           │     (forwarded from sender)     │  │
│                           └──────────────┬──────────────────┘  │
│                                          │                      │
│                                          ▼                      │
│  ┌─────────────────┐      ┌─────────────────────────────────┐  │
│  │   Clipboard     │      │       cbsync listen             │  │
│  │    (image)      │◀─────│   receives images via TCP       │  │
│  └─────────────────┘      │   saves to /tmp/clipboard-sync  │  │
│                           │   copies image to clipboard     │  │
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

### macOS

| Path | Description |
|------|-------------|
| `~/.config/cbsync/config.toml` | Configuration file |
| `~/Library/LaunchAgents/com.cbsync.listen.plist` | Listener daemon |
| `~/Library/LaunchAgents/com.cbsync.serve.plist` | Sender daemon |
| `/tmp/cbsync-listen.log` | Listener logs |
| `/tmp/cbsync-serve.log` | Sender logs |
| `/tmp/clipboard-sync/` | Saved images |
| `/usr/local/bin/cbsync` | Installed binary |

### Linux

| Path | Description |
|------|-------------|
| `~/.config/cbsync/config.toml` | Configuration file |
| `~/.config/systemd/user/cbsync-listen.service` | Listener service |
| `~/.config/systemd/user/cbsync-serve.service` | Sender service |
| `/tmp/cbsync-listen.log` | Listener logs |
| `/tmp/cbsync-serve.log` | Sender logs |
| `/tmp/clipboard-sync/` | Saved images |
| `/usr/local/bin/cbsync` | Installed binary |

## Troubleshooting

### "Connection refused" on sender

1. Make sure `cbsync listen` is running on the receiver
2. Make sure you have an active SSH connection with port forwarding
3. Check that LocalForward is configured: `grep LocalForward ~/.ssh/config`

### Daemon not starting

Check the logs:
```bash
tail -f /tmp/cbsync-listen.log  # on receiver
tail -f /tmp/cbsync-serve.log   # on sender
```

On Linux, also check systemd:
```bash
systemctl --user status cbsync-listen
journalctl --user -u cbsync-listen -f
```

### Images not syncing

1. Verify connection: `cbsync status`
2. Check if clipboard has an image: `cbsync send` (will error if no image)
3. Make sure the SSH tunnel is active (requires active SSH session)

### Linux: "No display server available"

The sender (`cbsync serve`) requires a graphical session to access the clipboard:
- On X11: `DISPLAY` environment variable must be set
- On Wayland: `WAYLAND_DISPLAY` environment variable must be set

If running headless, only `cbsync listen` will work (to receive images).

## Requirements

- **macOS**: Uses NSPasteboard for clipboard access
- **Linux**: Uses arboard with X11 or Wayland support
- **Rust 1.70+**: For building from source
- **SSH access**: Between machines

## Supported Image Formats

- PNG
- JPEG
- TIFF
- GIF

## License

MIT
