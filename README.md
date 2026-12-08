# Unbloat

Free up disk space from old `node_modules` and Rust `target` folders. A small Windows app written in Rust.

![Unbloat showing projects sorted by size](assets/screenshot.png)

## What it does

- Finds `node_modules` and `target` folders under the folder you choose.
- Shows them sorted by size, age or name, with the date the project was last touched. Projects untouched for 60+ days are highlighted.
- Moves the ones you select to the Recycle Bin, after asking you to confirm.

## Safety

- A folder is listed only if it can be rebuilt: `node_modules` needs a `package.json` next to it, `target` needs a `Cargo.toml`.
- Symlinks are not followed.
- Very large folders may not fit in the Recycle Bin. Check the confirmation list before you continue.

After cleaning, run `npm install` or `cargo build` to restore a project. Disk space is freed once you empty the Recycle Bin.

## Build

Requires [Rust](https://rustup.rs) and the Visual Studio C++ Build Tools.

```
cargo build --release
```

The app is at `target\release\unbloat.exe`. You can also run `unbloat.exe <folder>` to scan a folder right away.
