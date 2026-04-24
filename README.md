# pdfwrangler

`pdfwrangler` is a pure-Rust PDF engine experiment for page-structured workflows.

Current capabilities:

- inspect PDF pages and content streams
- trace normalized page operations
- extract page text through a reusable scene pipeline
- render pages to SVG and PNG
- export per-page artifacts for downstream ingestion

The project is designed to serve both as:

- a Rust library consumed by other applications
- a CLI for debugging, benchmarking, and artifact generation

## CLI examples

```bash
cargo run -- inspect input.pdf
cargo run -- extract-text input.pdf --page 1
cargo run -- render-page input.pdf --page 1 --dpi 144 --output out/page-1
```

## Status

The crate is currently suitable for internal experimentation and pilot workflows.
It is not yet a general-purpose production PDF engine for arbitrary documents.
