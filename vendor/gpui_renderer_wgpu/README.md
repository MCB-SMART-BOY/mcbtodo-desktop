# GPUI renderer used by mcbtodo Desktop

The base is the Apache-2.0 release of [gpui_renderer_wgpu 0.3.0](https://crates.io/crates/gpui_renderer_wgpu/0.3.0).
The crates.io tarball has SHA-256 `4e18c61ed6fc8c58788a14d847138a601f80e35298c7a51c03e5063624ab1a60`.
The upstream revision recorded in that release is `531fd5df2f7fb9c6f8406f885c5254dfa5755ba9`.
The upstream license is preserved in [LICENSE-APACHE](LICENSE-APACHE).

## Local changes

* Cargo.toml keeps the library and features. Standalone benches and development dependencies are omitted. The root workspace selects this source via Cargo's patch table. Linux links the same renderer as GPUI. The SDK resolution check permits only this exact package, version and manifest on Linux.
* The renderer now uses parking_lot 0.13, itertools 0.16, smallvec 2 and etagere 0.3. Local SmallVec buffers use the const-generic capacity parameter. GPUI 0.3 still implements the tile conversions for etagere 0.2. In src/wgpu_atlas.rs the renderer stores the allocator’s complete serialized ID in GPUI’s TileId and restores it with the same allocator API on removal. Check texture reuse and invalidation when updating either package.
* src/gpui_renderer_wgpu.rs exports the boundary helper from the new src/modal.rs. GPUI has no public live backdrop filter. A viewport-sized fill orders everything behind the modal before its controls. The unpainted border carries a private marker and the actual scale. Both render passes omit the marker. Keep the marker and decoder together when GPUI changes quad packing or batching.
* src/wgpu_renderer.rs splits the ordered stream at the first marker. The opaque prepass uses reversed instance indices, as required by vs_opaque_quad. Each pass owns its depth clear and profiling queries. Both halves share the original path tile cursor. Without a marker the original single pass is used.
* src/modal.wgsl applies a separable Gaussian with a standard deviation of two logical pixels. Scratch storage consists of two color textures per open window, about 34.5 MiB at 2700 × 1676 in BGRA8. Textures are replaced on resize and released on the first frame without a modal. No screen capture, pixel readback, server round trip or on-disk snapshot is involved.

## Updating

First check whether upstream supports a native backdrop API. If it does, move the call in src/components/backdrop.rs to that API, remove the patch and remove its SDK check exception. Otherwise start from the new upstream release, review both batch order and quad IDs, and update the pin, source identity and tests. Recheck the Linux and non-Linux dependency graphs with cargo xtask check-sdk and cargo metadata. Verify a live modal over text, paths and opaque rectangles in both themes, resize it, close it and reopen it. Check that the page is fully restored on close and that modal text and controls remain sharp throughout.
