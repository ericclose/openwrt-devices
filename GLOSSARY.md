# OpenWrt Hardware Catalog

This context collects, merges, and publishes hardware specifications for actively supported OpenWrt devices.

## Language

**ToH Entry**:
A single hardware record from the official OpenWrt Table of Hardware carrying up to 74 canonical attributes.
_Avoid_: raw device, wiki row

**Source Profile**:
A single device build definition extracted from OpenWrt target build definitions, device trees, board network mappings, and wireless calibration data.
_Avoid_: makefile profile, target entry

**Catalog Device**:
A deduplicated hardware record produced by merging a **ToH Entry** with matching **Source Profile** data, or promoted from an active **Source Profile** not yet listed in the Table of Hardware.
_Avoid_: item, record

**Active Release**:
A currently supported OpenWrt release series from the oldest maintained stable series onward, plus the rolling development snapshot.
_Avoid_: branch, version
