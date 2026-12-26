# DroidRemote

Desktop app to view and control Android phones, Android TV and TV boxes over the network. Built with Tauri 2 (Rust + TypeScript). It speaks ADB directly, so nothing is installed on the controlled device and no `adb` binary is needed.

## Features
- Finds devices on the LAN and through Tailscale
- Live screen, screenshots, touch, keys and text input
- App list: start, stop, install and uninstall
- Device info, shell and Wake-on-LAN

## Requirements
- Network debugging (ADB over TCP, usually port 5555) enabled on the device, and this computer approved there
- `ffmpeg` in `PATH` for live video. Without it the app falls back to slower screenshots.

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
