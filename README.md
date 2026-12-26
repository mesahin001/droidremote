# DroidRemote

Desktop app to view and control Android phones, Android TV and TV boxes over the network. Built with Tauri 2 (Rust + TypeScript). It speaks ADB directly, so no `adb` binary is needed and nothing stays installed on the controlled device. For fast video and input it runs the [scrcpy](https://github.com/Genymobile/scrcpy) server there while the viewer is open; the server deletes itself afterwards.

## Features
- Finds devices on the LAN and through Tailscale
- Live screen, screenshots, touch, keys and text input
- App list: start, stop, install and uninstall
- Device info, shell and Wake-on-LAN

## Requirements
- Network debugging (ADB over TCP, usually port 5555) enabled on the device, and this computer approved there
- Fast video needs H.264 support in the system web view (WebView2 on Windows has it). Otherwise the app falls back to the old method, which needs `ffmpeg` in `PATH`, and then to screenshots.

**Security:** ADB gives full shell access and classic TCP ADB is not encrypted. Use it only on a trusted network or through a VPN such as Tailscale. Never forward port 5555 to the internet.

## Development
```
npm ci
npm run tauri dev
npm run tauri build
cd src-tauri && cargo test
```
The live device test is skipped by default: `DROIDREMOTE_TEST_HOST=<ip> cargo test -- --ignored`

## Release
Set the same version in `package.json`, `src-tauri/Cargo.toml` and `src-tauri/tauri.conf.json`, run `npm install` and `cargo check` to refresh the lock files, commit, then push a matching tag (`v0.1.0`). GitHub Actions builds Windows, Linux and macOS packages and publishes the release. Packages are not code-signed yet.

## Third-party
`src-tauri/resources/scrcpy-server-v5.2` is the unmodified server from scrcpy 5.2, Copyright (C) 2018 Genymobile, (C) 2018-2026 Romain Vimont, Apache License 2.0 (`src-tauri/resources/scrcpy-LICENSE.txt`). SHA-256: `24c077cb675b72adfa759e9d46a561585201a999fba172e196de85c71aae7e56`. The protocol changes between versions, so update the file and `VERSION` in `scrcpy.rs` together.
