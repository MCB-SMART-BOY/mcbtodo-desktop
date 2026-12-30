# Linux window and rendering backend for mcbtodo Desktop

The base is the Apache-2.0 release of [gpui_renderer_wgpu 0.3.0](https://crates.io/crates/gpui_renderer_wgpu/0.3.0).
The crates.io tarball has SHA-256 `4e18c61ed6fc8c58788a14d847138a601f80e35298c7a51c03e5063624ab1a60`.
The upstream revision recorded in that release is `531fd5df2f7fb9c6f8406f885c5254dfa5755ba9`.
The upstream license is preserved in [LICENSE-APACHE](LICENSE-APACHE).

This package pairs the patched renderer with a modified Linux backend
[gpui_platform_linux 0.3.0](https://crates.io/crates/gpui_platform_linux/0.3.0)
from the same upstream revision and license. The SHA-256 of that archive is
`661f1ddbc3dd778f083f4bdffc931dfc13ad02c6d4c1b6b434c4b85dbcf12f51`.
The Linux sources are based on that archive with the Wayland changes below.
The Wayland and X11 windows instantiate a concrete renderer internally.
The public platform factory accepts no renderer argument. A root Cargo
patch would disappear when publishing Desktop. Keeping the window backend
and renderer here gives registry and source builds one renderer and one
GPUI type graph without requiring any user configuration.

## Local changes

* In 0.14.1 the Wayland backend can combine adjacent plain-text insertions
  within one dispatch when the focused editor opts in. The backend handles
  shortcuts separately and drains queued text before focus changes, IME
  edits or other input. Each window owns its own pending text.

* The manifest combines Linux and renderer dependencies, retaining the original platform's SmallVec and parking_lot types. Renderer imports alias its own versions. The feature set covers both desktop window systems without enabling screen capture. Standalone benchmarks are omitted.
* The library entry point connects the original backend to its renderer with a crate alias. It exposes GPUI, the GPUI Kit component, base and bundled asset crates, and the application constructor used by Desktop. The application depends on this package only on Linux.
* The renderer now uses parking_lot 0.13, itertools 0.16, smallvec 2 and etagere 0.3. Local SmallVec buffers use the const-generic capacity parameter. GPUI 0.3 still implements the tile conversions for etagere 0.2. In src/wgpu_atlas.rs the renderer stores the allocator’s complete serialized ID in GPUI’s TileId and restores it with the same allocator API on removal. Check texture reuse and invalidation when updating either package.
* src/gpui_renderer_wgpu.rs exports the boundary helper from the new src/modal.rs. GPUI has no public live backdrop filter. A viewport-sized fill orders everything behind the modal before its controls. The unpainted border carries a private marker and the actual scale. Both render passes omit the marker. Keep the marker and decoder together when GPUI changes quad packing or batching.
* src/wgpu_renderer.rs splits the ordered stream at the first marker. The opaque prepass uses reversed instance indices, as required by vs_opaque_quad. Each pass owns its depth clear and profiling queries. Both halves share the original path tile cursor. Without a marker the original single pass is used.
* src/modal.wgsl applies a separable Gaussian with a standard deviation of two logical pixels. Scratch storage consists of two color textures per open window, about 34.5 MiB at 2700 × 1676 in BGRA8. Textures are replaced on resize and released on the first frame without a modal. No screen capture, pixel readback, server round trip or on-disk snapshot is involved.

## Updating

First check whether upstream supports a native backdrop API. If it does, move the call in src/components/backdrop.rs to that API, switch back to the original platform and remove the dedicated package and its source check. Otherwise start from the new upstream release, review both batch order and quad IDs, and update the pin, source identity and tests. Recheck the Linux and non-Linux dependency graphs with cargo xtask check-sdk and cargo metadata. Verify a live modal over text, paths and opaque rectangles in both themes, resize it, close it and reopen it. Check that the page is fully restored on close and that modal text and controls remain sharp throughout.

## Backend tests

Run the backend unit tests on Linux with Vulkan, XKB data and a recent
Rust stable toolchain. The upstream text tests read four fonts from the
[GPUI test tree](https://github.com/zed-industries/gpui/tree/531fd5df2f7fb9c6f8406f885c5254dfa5755ba9).
These fixtures stay outside the published package. Installing and running
Desktop does not read the test fonts.

From this directory, set `GPUI_REPO` to a local GPUI Git checkout containing
the revision above. Test a copy with the original relative paths.

```sh
(
  set -eu
  source=531fd5df2f7fb9c6f8406f885c5254dfa5755ba9
  work=$(mktemp -d)
  git -C "$GPUI_REPO" archive -o "$work/fonts.tar" "$source" \
    assets/fonts/ibm-plex-sans/IBMPlexSans-Regular.ttf \
    assets/fonts/lilex/Lilex-Bold.ttf assets/fonts/lilex/Lilex-Regular.ttf \
    crates/gpui/test_fonts/GpuiTestColor.ttf
  tar -xf "$work/fonts.tar" -C "$work"
  mkdir "$work/crates/backend"
  cp -R Cargo.toml README.md LICENSE-APACHE src "$work/crates/backend/"
  cargo test --lib --manifest-path "$work/crates/backend/Cargo.toml"
)
```

The cached-font test holds one read guard and checks that a queued writer
blocks a second read before trying the warm cache. With parking_lot 0.13,
`is_locked_exclusive` only becomes true after the original reader exits.
