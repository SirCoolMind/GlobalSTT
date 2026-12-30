# TinyASR, copied into GlobalSTT

Source: https://github.com/dkaraush/tinyasr, commit c2e03f26442ab2e4b9e14c3919a85eede2f86d84, Apache License 2.0 (see `LICENSE`).
Only the library source is here. The original README, models, and web demo are not.

Changes:

- `src/file.rs`: `Transcription::logp()` gives the confidence of the last piece. The lines are marked with `GlobalSTT`.
- `Cargo.toml`: only the settings that this copy needs.
