# Rewrite backend pipeline in Rust while keeping static HTML template

We rewrote the upstream sync, OpenWrt source parsing, catalog merge, and HTML injection pipeline in Rust as a single CLI binary, while keeping `template.html` (HTML, CSS, and vanilla JavaScript) unchanged. This gives fast, typed, parallel data processing in CI and locally without introducing a WASM build chain or re-implementing a 3,300-line Material 3 interface.

## Considered Options

- **Rust + WASM frontend (Leptos / Yew)**: Unnecessary complexity and larger bundle size for a static catalog that already works offline in a single HTML file.
- **Keep Python scripts**: Slower single-threaded parsing and weaker schema guarantees across Makefile, DTS, and ToH merging.
