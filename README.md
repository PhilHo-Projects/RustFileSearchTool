# Rust File Search Tool

A small Windows desktop file search tool built with Rust and egui/eframe.

The app searches a selected folder for file names matching a typed search term,
groups duplicate file names by location, and lets you open a match or reveal it
in Windows Explorer.

## Build

```powershell
cargo build
```

## Run

```powershell
cargo run -p custom_search_tool
```

## Release Build

```powershell
cargo build --release
```

The compiled binary will be created under:

```text
target\release\custom_search_tool.exe
```

Build output and locally packaged binaries are intentionally not committed.
