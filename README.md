# Relapse IDE

A fast script editor for Relapse on Linux. The editing core is copied from
[Zed](https://github.com/zed-industries/zed); scripts reach Relapse through its SDK, ported to Rust.

**State: early, but usable for editing.** Files, tabs, split view, find and replace, suggestions,
errors and warnings work, scripts run in the game, and accounts can be managed.

**The button next to Execute** shows where scripts go. In its list, a click ticks or unticks an
account, and Execute runs the script on all that are ticked. The list also starts and stops
accounts, one by one or all together, and sends them into the same game or the same server. New ones
sign in on Roblox's own screen; the editor never asks for a login or keeps one.

**Suggestions** know Roblox, Relapse's own functions and your script. They come from
[luau-lsp](https://github.com/JohnnyMorganz/luau-lsp), which is downloaded once at the first start
(5 MB from its GitHub releases, a fixed version whose checksum is compared). While a game runs, they
also list the real objects in it, for example after `workspace.`. For that a small script runs in the
game; it only reads names and classes (`crates/relapse-sdk/luau/datamodel.luau`). Settings has a
switch for each.

Each suggestion shows what it is and its type or class, and the help beside it says which class it
comes from (`BasePart.Anchored: boolean`). The same shows up under the mouse.

**The function list** opens from the line above the code, which shows the function you are in.
**Output** can show only warnings or errors, and has a filter box.

Open tabs and unsaved text survive a restart and a crash. A file that another program changed is
never replaced without asking. The light or dark look follows the desktop, or is picked in Settings.

| Keys | |
| --- | --- |
| Ctrl+Enter, F5 | Execute |
| Ctrl+Shift+P, F1 | All commands; `>` and a name opens a file |
| Ctrl+K Ctrl+O | Open another folder in the sidebar |
| Ctrl+P | Find a file |
| Ctrl+F, Ctrl+H | Find, replace |
| Ctrl+G | Go to a line |
| Ctrl+Shift+O | Go to a function |
| Ctrl+; | Jump hints: type the two letters on a word to go there |
| Ctrl+\ | Split view |
| Ctrl+T, Ctrl+W, Ctrl+Shift+T | New tab, close, reopen |
| Ctrl+, | Settings |

The rest is as in Zed.

## Build

You need Rust (rustup picks the right version by itself), and:

- Arch: `sudo pacman -S --needed base-devel clang cmake fontconfig wayland libxkbcommon-x11 vulkan-icd-loader`
- Debian/Ubuntu: `sudo apt install build-essential clang cmake pkg-config libfontconfig-dev libwayland-dev libxkbcommon-x11-dev libvulkan1`

```sh
cargo build --release
./target/release/relapse-ide [files or folders...]
```

The first build compiles over 800 crates and needs several GB of disk space. Later ones only
rebuild what changed. On a small machine, `cargo build --release -j3` keeps it usable meanwhile.

`dev/desktop_entry.sh` adds "Relapse IDE" to your app launcher. It opens this build, so building
again also updates it; `dev/desktop_entry.sh remove` takes it out.

The app needs a graphics card with Vulkan. It lists the scripts in `~/.config/relapse/scripts`
(Settings can pick another folder). To work somewhere else for a while, click the folder's name above
the list, or open a folder from Home; your scripts stay one click away.

## Layout

| Folder | What it is |
| --- | --- |
| `app/` | The program: window, theme, fonts, icons, Luau rules |
| `crates/relapse-sdk` | Relapse's SDK in Rust: finds games, runs scripts, manages accounts |
| `crates/`, `assets/`, `tooling/` | Copied from Zed 1.33.0, with its names and folders changed |
| `dev/` | Tests in a hidden session against a fake Relapse |

It keeps its data in its own folders, apart from an installed Zed, and has no telemetry, sign-in
or updates. The only thing it downloads is luau-lsp, unless Suggestions are switched off.

## Licences

GPL-3.0-or-later (`LICENSE-GPL`). Included work by others:

- Zed: GPL-3.0-or-later, some crates Apache-2.0 (`LICENSE-APACHE`)
- Luau rules from 4teapo/zed-luau and the grammar 4teapo/tree-sitter-luau: MIT
- Luau's own parser (`crates/luau-syntax`): MIT
- Roblox types from luau-lsp: MIT. Help texts from Roblox's creator documentation: CC BY 4.0 (`app/languages/roblox`)
- Open Sans and Liberation Mono: OFL 1.1. The minimap's font is made from Inconsolata (`dev/font`): OFL 1.1
- The Relapse logo belongs to Relapse
- Material Design Icons by Pictogrammers, some with thicker lines: Apache-2.0.
- `crates/relapse-sdk`, ported from vpu00000/relapse-sdk, and its `luau/` from RelapseGtk: GPL-3.0
