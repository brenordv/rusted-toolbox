# Whisper
## What it does
Whisper is a bare-bones, secure, and private peer-to-peer chat application that enables encrypted real-time 
communication between two parties over TCP.

It creates a secure channel using RSA 4096-bit encryption with automatic key exchange. Every message is encrypted
end-to-end, with no external servers or third-party services involved.

**Key Features:**
- End-to-end RSA 4096-bit encryption with automatic key exchange
- Direct peer-to-peer communication (no central server required)
- Terminal-based user interface with real-time messaging
- Host/client architecture with flexible connection options
- Message integrity and privacy protection
- Cross-platform networking support
- Message content is never logged; no message history is stored
- Fully private/anonymous

## Demo

![whisper in two tmux panes: a host waits, a client connects, and each side sends a message](.demo/whisper.gif)

Both sides run on one machine, in two tmux panes. Each side generates its RSA 4096 key pair
first, which takes a few seconds.

## Command-Line Options
- `-w, --wait [PORT]`: Host mode - Listen for connections on specified port (default: 2428)
- `-c, --connect <HOST:PORT>`: Client mode - Connect to specified host and port
- `-b, --bind-to-all-interfaces`: Bind to all network interfaces instead of localhost only

**Note**: You must specify either `--wait` or `--connect`. The default port 2428 corresponds to "CHAT" in T9 keypad notation.

Shared flags from the common CLI are also accepted: `--app-header` (print the runtime header
block), `--verbose`, `--log-level <level>` (case insensitive; default `warn`), `--log-to-console`,
`--log-to-file`, `--rotate-log-file-by-day`. Debug logging records message sizes and counts only,
never content.

## Examples

The startup lines in the examples below are log events: they print to stderr and only appear when
the log level is `info` or more detailed (the default is `warn`), so the commands here pass
`--log-level info`. A plain run shows none of them and goes straight to the chat UI once the peer
connects.

### Host Mode - Wait for Connection
**Command:**
```bash
whisper --wait --log-level info
```

**Input:** Start server on default port 2428, listening on localhost
**Output:** 
```
Generating Keypair...
Generated keypair with fingerprint: A1B2C3D4E5F6
Initializing listener on: 127.0.0.1:2428
Waiting for someone to talk to...
```

### Host Mode - Custom Port and All Interfaces
**Command:**
```bash
whisper --wait 3000 --bind-to-all-interfaces --log-level info
```

**Input:** Listen on port 3000, accessible from any network interface
**Output:**
```
Generating Keypair...
Generated keypair with fingerprint: A1B2C3D4E5F6
Initializing listener on: 0.0.0.0:3000
Waiting for someone to talk to...
```

### Client Mode - Connect to Host
**Command:**
```bash
whisper --connect 192.168.1.100:2428 --log-level info
```

**Input:** Connect to a Whisper host running on 192.168.1.100:2428
**Output:**
```
Generating Keypair...
Generated keypair with fingerprint: F6E5D4C3B2A1
Connecting to: 192.168.1.100:2428
Connected! Creating connection manager...
Starting handshake...
Handshake completed!
```

### Complete Chat Session Example
**Host Side:**
```bash
$ whisper --wait --log-level info
Generating Keypair...
Generated keypair with fingerprint: HOST123456
Initializing listener on: 127.0.0.1:2428
Waiting for someone to talk to...
Client connected! Client address: 127.0.0.1:54321
Starting handshake...
Handshake completed!

whisper | v2.0.1
> Hello! This is the host speaking
< Hi! Client here, connection works great
> Great! How's the encryption?
< Perfect - all messages are secure
┌What's on your mind?───────────────────────┐
│[cursor here]                              │
└───────────────────────────────────────────┘
Press Esc to stop editing, Enter to send
```

The banner shows the crate version at build time. Only the input box is bordered; the message
history above it has no borders.

**Client Side:**
```bash
$ whisper --connect 127.0.0.1:2428 --log-level info
Generating Keypair...
Generated keypair with fingerprint: CLIENT789ABC
Connecting to: 127.0.0.1:2428
Connected! Creating connection manager...
Starting handshake...
Handshake completed!

whisper | v2.0.1
< Hello! This is the host speaking
> Hi! Client here, connection works great
< Great! How's the encryption?
> Perfect - all messages are secure
┌What's on your mind?───────────────────────┐
│[cursor here]                              │
└───────────────────────────────────────────┘
Press Esc to stop editing, Enter to send
```

## User Interface Controls

**In Normal Mode:**
- `e`: Enter editing mode to type messages
- `q`: Quit the application

**In Editing Mode:**
- `Enter`: Send the typed message
- `Esc`: Return to normal mode
- `←/→`: Move cursor left/right within message
- `Backspace`: Delete character before cursor
- Type normally to enter text

### System messages
Local status lines appear in the message pane prefixed with `[system]`:
- `message not sent: exceeds N bytes`: the typed message is longer than the encryption limit and was not transmitted.
- `incoming message dropped: ...`: a frame arrived but could not be decrypted; the message is skipped and the session keeps running. A corrupted frame can also show up as a line of garbled text instead, because decryption answers bad padding with synthetic bytes rather than an error.
- `receiving stopped: ...`: a frame could not be read (for example, its header announced a size over the 64 KiB cap). The stream is desynchronized at that point, so the receive side shuts down and no further messages arrive; sending still works.
- `peer disconnected`: the other side closed the connection.

## Technical Details

### Encryption
- **Algorithm**: RSA with PKCS#1 v1.5 padding
- **Key Size**: 4096 bits for maximum security
- **Key Exchange**: Automatic public key exchange during handshake
- **Fingerprint**: SHA-256 hash of a public key (first 12 characters displayed)

### Network Protocol
- **Transport**: TCP for reliable message delivery
- **Message Format**: Length-prefixed binary protocol
- **Header**: 4-byte big-endian message length
- **Frame Cap**: Frames larger than 64 KiB are rejected without being read
- **Payload**: Base64-encoded encrypted message content
- **Connection**: Direct peer-to-peer, no intermediary servers

### Security Considerations
- Each session generates a new RSA keypair
- All messages are encrypted with the peer's public key
- Private keys never leave the local machine
- No message history is stored after the session ends

## Known Issues

1. **Message Size Limitation**: RSA PKCS#1 v1.5 caps a single message at the key size in bytes minus 11, which is about 501 bytes for the 4096-bit keys the tool generates. Oversized messages are not sent; the UI shows a `[system]` line with the limit. I'll probably improve this later.
2. **No File Transfer**: Only text messages are supported; no file sharing capabilities.
3. **Network Dependency**: Requires direct network connectivity between peers; doesn't work through NAT without port forwarding.


