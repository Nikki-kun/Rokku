# Rokku

Rokku is a desktop viewer for ArduPilot, PX4, and ROS 2 logs. Plot telemetry, compare signals with a shared cursor, and view recorded camera frames on the same timeline. Built with Rust and [iced](https://iced.rs/).

## Features

- Open **ArduPilot Dataflash** (`.bin`), **PX4 ULog** (`.ulg`), and split **ROS 2 bags** stored in MCAP (`.mcap`) or SQLite (`.db3`).
- Find signals in a searchable parameter list and inspect values across charts with a synchronized cursor.
- Arrange charts and video cards side by side with drag and drop, then resize them with their dividers.
- Browse ROS 2 image topics frame by frame or play the recording at its original speed using the shared timeline.

## Screenshots

### ROS 2 bag with synchronized video

![Rokku displaying a ROS 2 signal above the image and modified_image video cards, with playback controls at the bottom](docs/images/ros2-bag-dashboard.png)

### PX4 ULog charts

![Rokku displaying three PX4 telemetry charts with a shared time cursor across different zoom levels](docs/images/px4-ulog-dashboard.png)

## Requirements

- [Rust](https://rustup.rs/) (1.95+)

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

1. Open a `.bin`, `.ulg`, or ROS 2 `metadata.yaml` / `metadata.yml` file from the file picker, or drop it onto the window.
2. Expand a parameter group and click **+** to plot a signal. For a ROS 2 image topic, click its video icon to open a video card.
3. Move the cursor over a chart to inspect values and update any open video cards at the same time.
4. Drag a card by its grip onto another card to place them side by side. Drag the divider to resize them or click the trash icon to close a card.

### ROS 2 bags

Keep all storage files referenced by the bag metadata in place. Rokku reads the listed parts and combines their samples by recording time. The parameter browser exposes numeric and boolean fields from little-endian CDR1 messages, including up to 128 entries per array outside image payloads. Open the log information view for topic counts and decoding errors.

Use the bottom timeline to seek, or press **Play** to advance the shared cursor at recording speed. Each open video card displays the latest frame at or before the cursor. Rokku supports raw `rgb8`, `bgr8`, `rgba8`, `bgra8`, `mono8` (`8UC1`), and `mono16` images, along with JPEG and PNG `CompressedImage` messages.

Rokku reads embedded `ros2msg` and `ros2idl` definitions. For older recordings without embedded definitions, common ROS 2 types are built in. For other types, source the ROS 2 workspace before starting Rokku, or put the `.msg` files next to the metadata using their package paths, such as `my_package/msg/MyMessage.msg`. Include definitions for any nested custom types.
