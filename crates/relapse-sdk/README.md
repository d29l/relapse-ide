# relapse-sdk

Relapse's SDK in Rust, ported from the official [relapsesdk](https://github.com/vpu00000/relapse-sdk)
0.2.1 for Node (commit 007c2b7, GPL-3.0). It keeps its parts, names and limits:

| Module | What |
|---|---|
| `transport` | Frames, handshake and limits of Relapse's sockets |
| `main_channel`, `channel`, `client` | `@main` (hello, status, log, execute) and channels opened by scripts |
| `discovery` | Finds the running clients |
| `configuration`, `profiles`, `launcher` | Relapse's config files, accounts, and starting one |

What differs from it:

- Events go to a function given when connecting, instead of listeners. Dropping a connection closes
  it, and dropping a future cancels it, so there are no abort signals, `waitFor` or `watchClients`.
- A launched game gets its own session, so it stays open when the program that started it closes.

Not in the official SDK:

- `manage`: whether an account runs, stopping, renaming and removing it
- `link`: follows all running clients, brings back what scripts print and tells which server a game
  is in, with the scripts in `luau/` from RelapseGtk (GPL-3.0, unchanged)
