# Development

## What you need

- Git.
- Visual Studio Build Tools with "Desktop development with C++" and the Windows SDK.
- Rust 1.95 or newer from https://rustup.rs.

## Build and run

```powershell
git clone https://github.com/shaik2501/Brian.git
cd Brian
cargo build --release
.\target\release\brian.exe
```

`.cargo/config.toml` links the C runtime statically.

The `remote` feature (phone control) is off and is not part of the download.

## Tests

```powershell
cargo test
```

- The test `recall_time_with_5000_edges_and_5000_vectors` measures speed. It can fail when the PC is busy. Run it alone to check.
- Some tests are ignored by default. They need real files, a real key or a real microphone, or they draw pictures. Read a test's comment before you run it.

## Package

```powershell
powershell -ExecutionPolicy Bypass -File scripts\package.ps1
```

This builds into `target-dev` and writes `bench\exe\Brian-<version>-windows-x64.zip`. It stops if the exe holds a path into the user folder or text that looks like a key.

## Pictures in the README

The pictures are drawn by the app's own code from made-up data. No window opens and the screen is not captured.

```powershell
$env:BRIAN_DOCS_DIR = "$env:TEMP\brian-pictures"
cargo test docs_pictures -- --ignored
python scripts\readme_pictures.py $env:BRIAN_DOCS_DIR
```

The script needs Python with Pillow, and the Segoe UI fonts of Windows. `docs/images/banner.png` is for link previews.

## Folders

| Folder | What |
|---|---|
| `src` | The program. |
| `assets` | Icon and pictures. |
| `bench` | Test scripts and test pages. |
| `memory-dev` | Separate workspace where the memory feature was first built. |
| `scripts` | Packaging and pictures. |
| `docs` | This file, design rules for the windows (`UI-SKILL.md`) and the pictures. |

## How the loop works

Hold the talk key, record, turn speech into text, take a screenshot, ask the model, run its actions, take a new screenshot, and repeat until the job is done. Typed commands skip the recording.

- Only the latest screenshot is kept in the conversation with the model.
- Risky actions are detected in `src/safety.rs`. Permissions are in `src/perms.rs`. Rules are in `src/rules.rs`. These run in code, not in the model.
- Screens are captured with `xcap`.
- Settings, memory and logs are kept next to the exe.

The window style is described in [UI-SKILL.md](UI-SKILL.md). A test keeps colour and size literals out of the page files.

## Benchmarks

The scripts in `bench` run Brian on the real desktop against local practice pages. They move the mouse and type. Read `bench/run.ps1` before you run it, and pass `-Exe` with your own build.

## Ideas not built yet

- A service that finds screen elements from pictures.
- A second text reader for tables.
- Reading Office documents through their own interfaces.
