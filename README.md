# Rokku

A desktop log viewer for ArduPilot and PX4 flight logs. Built with Rust and [iced](https://iced.rs/) for a native, fast UI.

## Features

- **ArduPilot Dataflash** (`.bin`) and **PX4 ULog** (`.ulg`) support
- Drag & drop or file picker to load logs
- Parameter browser with search
- Interactive charts with cursor and tooltip
- Combined chart view when multiple parameters are selected
- Clean, minimal Ferra theme

## Requirements

- [Rust](https://rustup.rs/) (1.89+)

## Build & Run

```bash
cargo build --release
cargo run --release
```

Run `cargo test --no-default-features --lib` to check the shared log reader without the desktop dependencies.

## Release builds

Build both Linux packages and export them directly to `dist/`. Docker Desktop
must be running in Linux containers mode on Windows.

```sh
docker buildx build --platform linux/amd64 --output type=local,dest=dist/linux/amd64 .
```

For Linux ARM64, use `--platform linux/arm64` and `dest=dist/linux/arm64`.
The builder must support the target platform, either natively or via emulation.
Use `--target deb` or `--target rpm` to export a single package format.
The Linux binaries are built on Debian 12 (Bookworm). nFPM gets the version
from Cargo and uses package revision `1` by default. To repackage an existing
version, pass `--build-arg PACKAGE_RELEASE=2`.

On Windows, install the MSVC C++ build tools and Windows SDK. Run the script
from the repository root in PowerShell.

```powershell
.\packaging\build-windows.ps1
```

The default output is a versioned x64 executable in `dist/windows`. For ARM64,
install the `aarch64-pc-windows-msvc` Rust target and ARM64 MSVC build tools,
then pass `-Target aarch64-pc-windows-msvc`. Use `-OutputDirectory` to choose
another destination.

Upload each `.deb`, `.rpm`, or `.exe` with its matching `.sha256` file to the
GitHub release. Each checksum file lists the SHA-256 digest and asset name.
On Linux, verify a downloaded asset by placing both files in the same directory
and running `sha256sum --check <asset-name>.sha256` there. On Windows, use
`Get-FileHash -Algorithm SHA256 -LiteralPath <asset-name>` and compare the digest.

## Usage

1. Launch Rokku
2. Drag a `.bin` or `.ulg` file onto the window, or click to open the file picker
3. Expand parameter groups in the left panel and click **+** to add a chart
4. Move the cursor over charts to see values at any time point
5. Drag a chart by its grip onto another chart to place them side by side. Repeat on either chart to split that space again.
6. Drag the vertical divider between charts to adjust their widths.
7. Click the trash icon to remove a chart
