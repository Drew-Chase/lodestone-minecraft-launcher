# Vendored crates

Two patched copies of crates the launcher's windowing stack builds on. The root `Cargo.toml` points `[patch.crates-io]` at them and lists `vendor` under `exclude`, so `cargo fmt` and clippy leave them alone.

## winit 0.30.13 with PR #4729

- Base: crates.io `winit` 0.30.13. It is identical to the `v0.30.x` branch at the PR's base commit `e9809ef`.
- Applied: every source hunk of [rust-windowing/winit#4729](https://github.com/rust-windowing/winit/pull/4729), head `7a962fd`. Its two commits are `a4d60d8` (file drops) and `7a962fd` (clipboard on the same data device). The PR's `Cargo.toml` hunk went in by hand: `percent-encoding` joins the `wayland` feature.
- What it adds on Wayland: `HoveredFile`, `HoveredFileCancelled` and `DroppedFile` for files dragged onto a window, and `platform::wayland::Clipboard`.
- Why both commits: winit binds one `wl_data_device` per seat for drops. Hyprland's `dataDeviceForClient` returns the first device a client created (checked in the 0.57.2 source), so a second device, such as the one `clipboard_wayland` binds for iced, would never receive a paste. Sharing winit's device avoids that.
- Local change, not from PR #4729: the two `create_window` spans no longer record `window_attributes`. Their Debug form holds the 512px window icon's pixels, which wrote about 7 MB to `debug.log` per launch. It goes with the rest of this section.

## window_clipboard 0.5.1

- Changes `src/platform/linux.rs` and `Cargo.toml` only. On Wayland, `connect` uses winit's clipboard for that display when winit runs there, and falls back to `clipboard_wayland` otherwise. The `wayland` feature now enables winit.
- Winit's clipboard has no primary selection, so `read_primary` and `write_primary` return `None`. The launcher does not use the primary selection.

## Upstream status and removal

- PR #4729 was still open when this was vendored, on 2026-11-28. Once a winit 0.30.x release includes it, delete `vendor/winit` and take that release.
- The `window_clipboard` change is local. Drop it together with winit's, or when iced moves to winit 0.31, which has file drops on master.
- To remove both: delete `vendor/`, delete the `exclude` and `[patch.crates-io]` lines in the root `Cargo.toml`, and rebuild.

To compare the copies with crates.io, run `diff -r` against the registry sources, for example `~/.cargo/registry/src/index.crates.io-*/winit-0.30.13`. The registry path differs by machine.
