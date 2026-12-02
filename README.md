# Rust File Search Tool

A fast Windows desktop file and media search tool built with Rust and egui/eframe.

The app indexes the folder beside its executable (or a remembered folder) in parallel on startup, then filters the index in memory as you type. Duplicate filenames are grouped case-insensitively, with every copy's folder path, file size, modified date, and actions shown in the inspector pane.

## Features

- Parallel background directory indexing at launch with live progress, timing, and cancellation
- Instant multi-word, accent-insensitive, case-insensitive search with matched-term highlighting
- Optional folder-path matching (`Match folder paths`) alongside filename-only search
- Independent Audio and Video filters that reuse the same in-memory index
- Case-insensitive duplicate filename grouping with on-demand size and modified-date details
- Virtualized result list with resizable split inspector pane
- Full keyboard workflow (`Ctrl+F` search, `Up`/`Down` select, `Enter` open, `Esc` clear, `F5` refresh)
- Direct Windows file opening via `ShellExecuteW` (no `cmd.exe`)
- Native Windows Explorer reveal via `SHOpenFolderAndSelectItems` plus one-click `Copy Path`
- Traversal warning summaries instead of silently skipped errors
- Portable per-copy settings stored in `CustomFileSearchTool.settings.txt` beside the executable

The index does not follow symlinks or junctions, keeping scans inside the selected directory tree and preventing cyclic traversal.

## Portable use

Copy `custom_search_tool.exe` to a USB key, external drive, or media folder. On first launch it indexes the directory containing that copy of the executable and writes `CustomFileSearchTool.settings.txt` beside it.

"Remember" is enabled by default. Browse to another folder to make it the next startup default, or uncheck it to always start beside the executable. The filename index is never written to disk; each launch performs a fresh scan so new files appear automatically.

## Build and run

Minimum supported Rust version: **1.95**.

```powershell
cargo run -p custom_search_tool
```

Build the optimized Windows executable:

```powershell
cargo build --release
```

Output path:

```text
target\release\custom_search_tool.exe
```

Release builds use LTO, a single codegen unit, symbol stripping, and abort-on-panic to keep the portable binary small.

## Quality checks

```powershell
cargo fmt --all -- --check
cargo check --workspace --all-targets
cargo test --workspace --all-targets
cargo clippy --workspace --all-targets --all-features -- -D warnings
```

The GitHub Actions workflow runs these checks on Windows, audits dependencies with `cargo audit`, and builds the release executable.

## Source layout

- `app.rs` — GUI state, keyboard navigation, background worker coordination, and rendering
- `search.rs` — parallel directory indexing, multi-word/path matching, match highlighting, and metadata inspection
- `settings.rs` — portable text settings and startup-folder resolution
- `platform.rs` — Windows Shell file opening (`ShellExecuteW`) and Explorer selection (`SHOpenFolderAndSelectItems`)
- `icon_bitmap.rs` / `build.rs` — procedural application icon shared by the runtime window and embedded Windows `.exe` resource
- `lib.rs` — application bootstrap
- `main.rs` — Windows executable entry point

## License

MIT
