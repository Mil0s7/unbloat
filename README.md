<div align="center">

<img src="assets/icon.png" width="96" alt="Unbloat icon">

# Unbloat

**Get your disk space back from old `node_modules` and Rust `target` folders.**

A tiny, fast, native Windows app. One click, nothing of your code is touched.

[![Download](https://img.shields.io/github/v/release/Mil0s7/unbloat?label=download&color=8b5cf6)](https://github.com/Mil0s7/unbloat/releases/latest)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)
![Built with Rust](https://img.shields.io/badge/built%20with-Rust-orange)
![Windows](https://img.shields.io/badge/platform-Windows-0078d4)

<img src="assets/screenshot.png" width="720" alt="Unbloat showing projects sorted by size">

</div>

## Why

Every JavaScript project drags a few hundred MB of `node_modules` along, and every Rust project a few GB of `target`. After a year of side projects that is tens of gigabytes of stuff you can regenerate with one command. Unbloat finds it and removes it safely.

## Features

- **Fast.** Scans in parallel and streams results, so projects show up while it is still looking (about 2 seconds for a large dev folder).
- **Safe by design.** Only `node_modules` (next to a `package.json`) and `target` (next to a `Cargo.toml`) are ever listed. Symlinks are not followed, and the app itself is never deleted.
- **Recycle Bin, not delete.** Everything goes to the Recycle Bin, so a mistake is one restore away.
- **Smart list.** Sort by size, age or name. Projects untouched for 60+ days are highlighted. Filter by All / Old / Node / Rust, or search by name.
- **Recognizes your projects.** Shows each project's own icon when it has one.
- **Single `.exe`.** No installer, no runtime, no telemetry, no network access.

## Install

Download `unbloat-windows.zip` from the [latest release](https://github.com/Mil0s7/unbloat/releases/latest), unzip and run `unbloat.exe`.

> Windows SmartScreen may warn about an unrecognized app because the exe is not code-signed. Choose **More info → Run anyway**, or build it yourself (below).

## Usage

1. Pick the folder that holds your projects (it is remembered next time).
2. Click rows to select them, or use **Select shown**.
3. Press **Move to Recycle Bin** and confirm.

Then run `npm install` or `cargo build` in any project you want to work on again. Disk space is freed once you empty the Recycle Bin.

You can also start it on a folder directly: `unbloat.exe C:\path\to\projects`

## Build from source

Requires [Rust](https://rustup.rs) and the Visual Studio C++ Build Tools.

```
git clone https://github.com/Mil0s7/unbloat
cd unbloat
cargo build --release
```

The binary is at `target\release\unbloat.exe`.

## Contributing

Issues and pull requests are welcome. Ideas: more rebuildable folders (`.venv`, `build`, `dist`, `.gradle`), macOS and Linux support, a dry-run mode.

## License

[MIT](LICENSE)
