# RDiskInfo

[![CI](https://github.com/yurinogueira/RDiskInfo/actions/workflows/ci.yml/badge.svg)](https://github.com/yurinogueira/RDiskInfo/actions/workflows/ci.yml)

A Rust S.M.A.R.T. and hardware disk inspector for **Linux and Windows**, inspired by **CrystalDiskInfo** and **QDiskInfo**.

## Installation

### Linux

#### Arch Linux & Derivatives (AUR)

Install [`rdiskinfo-bin`](https://aur.archlinux.org/packages/rdiskinfo-bin) using your preferred AUR helper:

```sh
yay -S rdiskinfo-bin
# or
paru -S rdiskinfo-bin
```

#### Ubuntu & Derivatives (Launchpad PPA)

Install from [`ppa:yurinogueira/rdiskinfo`](https://launchpad.net/~yurinogueira/+archive/ubuntu/rdiskinfo) (prebuilt `amd64` `.deb` packages for Ubuntu 22.04 LTS `jammy`, 24.04 LTS `noble`, 26.04 LTS `resolute`, 26.10, and 27.04):

```sh
sudo add-apt-repository ppa:yurinogueira/rdiskinfo
sudo apt update
sudo apt install rdiskinfo
```

#### Prebuilt Linux Archive

Download `rdiskinfo-vX.Y.Z-x86_64-linux.tar.gz` from [GitHub Releases](https://github.com/yurinogueira/RDiskInfo/releases), extract it, and run `./rdiskinfo`.

### Windows (x86_64)

Download either package from [GitHub Releases](https://github.com/yurinogueira/RDiskInfo/releases) — both already bundle `smartctl.exe`, so no separate installation is required:

- **Installer (`RDiskInfo-Setup-X.Y.Z-x64.exe`)**: Wizard installer supporting customizable destination folder and *All Users* or *Current User* installation.
- **Portable (`rdiskinfo-vX.Y.Z-x86_64-windows.zip`)**: Extract anywhere and run `rdiskinfo.exe`.

## Features

- **Cross-protocol S.M.A.R.T. & Health Analysis**: Full support for **ATA / SATA** (HDD & SSD), **NVMe** (PCIe SSDs), and **SCSI / SAS / USB** bridges via `smartmontools` (`smartctl`).
- **Complete Technical Telemetry**:
  - Health status, remaining SSD lifespan %, current/min/max/threshold temperatures, and multi-sensor `hwmon` readouts on Linux.
  - Firmware, masked/revealable Serial Number (with copy button), Interface, Transfer Mode (SATA link speed / PCIe Gen + lane width), Standard, WWN, Form Factor, Sector Sizes, and supported Features (`S.M.A.R.T.`, `TRIM`, `VolatileWriteCache`, `NCQ`, `Self-Test`, etc.).
  - Total Host Reads / Writes, Rotation Rate, Power On Count, Power On Hours, Mount Points / Drive Letters, Partitions, Filesystem Usage bars (including RAID/LVM/LUKS children on Linux), plus Linux `sysfs` PCIe BDF & NUMA info, Kernel I/O Scheduler & Queue parameters, Live Block I/O stats, ATA Device Statistics, SATA PHY counters, and NVMe Namespaces & Power States.
- **Diagnostics & Tools**:
  - Trigger & abort S.M.A.R.T. Self-Tests (`Short`, `Conveyance`, `Extended`) and inspect Self-Test & Error logs.
  - **ASCII / Hex Raw View** for **ATA/SCSI** (`SG_IO` on Linux / `SMART_RCV_DRIVE_DATA` on Windows) and **NVMe** (`NVME_IOCTL_ADMIN_CMD` on Linux / `IOCTL_STORAGE_QUERY_PROPERTY` on Windows) with `.bin` export.
  - **Grid View** with instant disk search and SVG status indicators.
  - Export full reports to **JSON**, **TXT**, **Clipboard**, or **PNG Screenshot**.
- **Automatic Privilege Elevation**:
  - Probes unprivileged device/partition information first (`sysfs` / `lsblk` / `hwmon` on Linux, Win32 storage properties on Windows), then prompts once for elevation (`pkexec` on Linux, UAC over Named Pipe on Windows) using an isolated `--privileged-helper` subprocess, never re-prompting on `F5` if declined.
- **Themes & Personalization**:
  - 6 built-in themes: `Native Light`, `Modern Dark`, `Crystal Classic Blue`, `Sakura Aoi (Stylized Light)`, `Sakura Night (Stylized Dark)`, `Cyber Midnight`.
  - Custom background wallpaper loader + overlay opacity slider.
- **Multi-Language UI**:
  - Automatically detects the OS locale with live switching between English, Português (Brasil), Español, Français, Deutsch, Italiano, 日本語, and 简体中文.

## Requirements

- **Linux**: `smartmontools` (`smartctl`), `lsblk` (`util-linux`), and `pkexec` (`polkit`) for automatic privilege elevation.
- **Windows (10/11 x86_64)**: `smartctl.exe` is already bundled inside the official installer and portable `.zip` packages (or discovered from `PATH` / `C:\Program Files\smartmontools\bin\smartctl.exe`).

## Usage

Run from source:

```sh
cargo run --release
```

CLI options:

```sh
rdiskinfo --cli           # Print full text report to stdout
rdiskinfo --json          # Print JSON report to stdout
rdiskinfo --no-elevate    # Skip automatic pkexec / UAC elevation prompt
rdiskinfo --theme sakura  # Launch with a specific theme
rdiskinfo --lang pt-br    # Launch with a specific UI language
```

## Credits & License

- **RDiskInfo** is licensed under **GNU GPL v3.0+**.
- **S.M.A.R.T. Backend**: Powered by [**smartmontools** (`smartctl`)](https://www.smartmontools.org/) (GNU GPL v2.0+). Windows releases bundle `smartctl.exe`.
- **Inspiration**: UI, diagnostics layout, and health heuristics inspired by **CrystalDiskInfo** and **QDiskInfo**.
