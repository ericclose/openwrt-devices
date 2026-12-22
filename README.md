# OpenWrt Hardware Catalog

**English** | [简体中文](README.zh-CN.md)

A Rust CLI that builds an active OpenWrt hardware catalog from OpenWrt's official Table of Hardware (`toh.json`), release manifest (`.versions.json`), and source repositories, then embeds the data into `template.html` for GitHub Pages.

Live site: https://ericclose.github.io/openwrt-devices (rebuilt every Monday at 00:00 UTC via GitHub Actions).

## Pipeline

- **`openwrt-devices sync`**: Downloads `downloads.openwrt.org/.versions.json` and `openwrt.org/toh.json` via `ureq`, determines the oldest maintained release, and shallow-clones `openwrt/openwrt` (active release branches + `main`) and `openwrt/firmware_qca-wireless` via `git`.
- **`openwrt-devices build`**: Uses the 74 standard `toh.json` columns as the primary schema and parses OpenWrt `Makefile`, `DTS`, `02_network`, and Qualcomm BDF files in parallel with `rayon` to produce `openwrt_devices.json`. Drops end-of-life devices below the active release cutoff and appends active source-only devices not yet in ToH.
- **`openwrt-devices export`**: Injects `openwrt_devices.json` into `template.html` to generate a standalone `openwrt_devices.html` (defaults to English and dark mode, with light/dark theme toggle, English/Chinese switch, and mobile layout).

## Web Features

- Filter by Wi-Fi generation, SoC platform, Ethernet speed, OpenWrt release, RAM size, vendor, and full-text search.
- Export the current filtered view to CSV or JSON.
- Inspect any device for hardware overview, firmware download links, searchable 74-column ToH specifications, and raw JSON.

## Project Layout

```text
openwrt-devices/
├── .github/workflows/deploy-pages.yml  # Weekly Monday 00:00 UTC build & Pages deploy
├── Cargo.toml                          # Rust package manifest
├── src/
│   ├── main.rs                         # CLI entrypoint (sync / build / export / all)
│   ├── sync.rs                         # Upstream repo, versions.json, and toh.json sync
│   ├── catalog.rs                      # Parallel source parser and ToH-first catalog merge
│   └── export.rs                       # Standalone HTML generator
├── template.html                       # Static UI template (English & dark mode default)
├── tests/properties.rs                 # Property tests and catalog invariant checks
├── GLOSSARY.md                         # Domain glossary
└── docs/adr/                           # Architecture Decision Records
```

## Local Build & Test

```bash
# Sync upstream sources and build the catalog + HTML
cargo run --release -- all

# Rebuild using local cache
cargo run --release -- all --skip-sync

# Check upstream repo and cache status without modifying files
cargo run --release -- sync --check-only

# Run property and invariant tests
cargo test --release
```
