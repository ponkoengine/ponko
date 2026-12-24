# HDR displays

> **Maturity: [experimental](maturity.md).** Game: none. Tests: format
> selection, reference math and offscreen GPU rendering. Platforms: live
> compositor capture on macOS, Windows and Linux type-checked and
> unit-tested, other backends reviewed in wgpu's source. Graphics: Metal
> scRGB, extended sRGB and PQ on Liquid Retina XDR. Missing: a person checking
> the image on the panel and live display checks on other systems.

On an HDR display a game can show highlights (the sun on metal, a fire, a
lamp) several times brighter than white, while its UI stays at a comfortable
brightness. HDR output is **off by default**, and then nothing changes: the
frame is drawn exactly as on an SDR display, with no extra pass.

Turn it on before the window opens, or at any time while the game runs
(a settings menu): no restart is needed.

<div class="lang-pair">
<div>

```rust
# use ponko::prelude::*;
use ponko::render::{HdrOffReason, HdrOutput};

let mut hdr = HdrOutput::on();
hdr.paper_white_nits = 200.0; // UI and sprites
Game::new("Bright", 1280, 720)
    .hdr_output(hdr)
    .run_headless_with(1, |ctx| {
        let status = ctx.gfx.hdr_status();
        if !status.available {
            // the settings menu greys out its HDR switch
        }
        if status.reason == Some(HdrOffReason::Off) {
            // HDR is available but switched off
        }
        let mut now = ctx.gfx.hdr_output();
        now.peak_nits = 600.0; // the player's slider
        now.max_frame_average_nits = 300.0; // HDR10 metadata
        ctx.gfx.set_hdr_output(now); // takes effect next frame
    });
```

</div>
<div>

```cpp
{{#include ../../examples/cpp/guide.cpp:hdr_output}}
```

</div>
</div>

## What the settings mean

- **`enabled`** selects HDR where the window's display system exposes it.
  A live switch reconfigures the surface and rebuilds the pipelines that
  target it. Textures and meshes stay loaded. Switching off releases the
  HDR frame image and output pass and returns to the original SDR drawing
  path. When the setting is off on an HDR-capable backend,
  `hdr_status().reason` is `Off`.
- **`paper_white_nits`** (default 200): how bright SDR white is: the UI,
  sprites, text, and the 3D frame up to near white. 80 to 400 is usual;
  players in bright rooms want more. On macOS and in browsers the system
  sets SDR white from its brightness slider, so there it only scales the
  peak.
- **`peak_nits`** (default 0): the brightest highlight. 0 asks the display:
  Windows reports the panel's peak in nits and macOS its headroom over SDR
  white right now (it changes with brightness and battery); with neither,
  1000 nits. A game's calibration screen sets it from the player's choice.
- **`max_content_light_nits`** and **`max_frame_average_nits`** (default
  0): HDR10 metadata, see [below](#hdr10-metadata). 0 means the peak and
  paper white.

`ctx.gfx.hdr_status()` says what the window does: whether HDR is
`available` (the display system offers an HDR color space) and `active`,
the `encoding`, the paper white, peak and `headroom` (peak over paper white)
in use, what the display reported, and the `reason` when HDR is off.
`available` says nothing of the panel: Windows and macOS offer HDR on an SDR
display too and tone map it down.

## How the frame is made

With HDR on, everything is drawn into one floating-point image in which 1.0
is paper white, and one full-screen pass encodes it for the display:

| Encoding | Image | Where | 1.0 is |
|---|---|---|---|
| scRGB (linear, BT.709) | 16-bit float | Windows (DX12, Vulkan), macOS (Metal EDR) | 80 nits on Windows, so paper white is written as `paper / 80`; the system's SDR white on macOS |
| PQ (HDR10, BT.2020) | 10-bit, or float on Vulkan where offered | Windows and Vulkan without scRGB, macOS as a fallback | absolute nits: paper white is written as `paper_white_nits`; on macOS at 100 nits, where the system puts its SDR white |
| Extended sRGB | 16-bit float | Browsers with an HDR canvas (WebGPU, `toneMapping: "extended"`), Metal and Vulkan fallback | system SDR white on macOS and the web, 80 nits on the Vulkan path |

The renderer picks the first the surface offers, in that order per backend
(`hdr_output.rs`). wgpu 30 does the platform work from the configured color
space: Metal's `wantsExtendedDynamicRangeContent` and the layer's color
space, DXGI's `SetColorSpace1`, Vulkan's `VkColorSpaceKHR`, the canvas's
`toneMapping`.

- Metal exposes linear and nonlinear extended sRGB on `Rgba16Float`,
  and PQ or HLG on `Rgba16Float` and `Rgb10a2Unorm` on current systems.
  Ponko prefers linear, then nonlinear extended sRGB, then 10-bit PQ.
- DX12 exposes scRGB on `Rgba16Float` and PQ on `Rgb10a2Unorm`.
  Both can be configured independently of the current Windows HDR toggle.
- Vulkan uses the format/color-space pairs returned by the driver.
  Ponko tries float scRGB, 10-bit PQ, float PQ, then float extended sRGB.
  A driver or compositor with SDR-only pairs yields the SDR path.
- WebGPU exposes extended sRGB on browsers that provide an HDR canvas.
  GLES and WebGL2 expose only SDR in wgpu.

- **The 3D frame** keeps its tone mapper's look: below 80% of white the SDR
  curve, bit for bit; above it the highlights open up to the headroom,
  meeting the curve smoothly and keeping the SDR picture's hue. This holds
  for ACES, AgX and Khronos PBR Neutral alike; with `Tonemap::None`, light
  is kept as it is up to the peak. Split toning and lookup tables grade the
  SDR-range picture as before.
- **Sprites and UI** are not tone mapped: their white is paper white.
- **Debug drawing** (`ctx.debug`) keeps its colours: 2D shapes are drawn
  like sprites, and 3D lines go through the tone mapper below its knee,
  where HDR and SDR are the same curve.
- **The inspector** (egui) is drawn as into an SDR window, into an image
  of the window's SDR format, and laid over the frame by the output pass
  at paper white: its colours and blending are those of SDR. An offscreen
  test compares the UI, debug lines (2D and 3D) and an inspector panel
  with HDR on against the SDR frame (`hdr_render_test.rs`); the largest
  difference is under a fifth of the tolerance (0.004 + 3%).
- **Clipping**: the frame image is floating point and doesn't clip to
  white as an SDR target does, so the tone mapping pass clamps to the
  headroom (at a headroom of 1, as macOS reports before it grants any, the
  frame is exactly the SDR one). An antialiased edge against the
  background is graded as the rest of the picture (only the share the
  model covers is tone mapped, the clear color is mixed back in as it
  is), so it lies between the model's highlight and the background. When
  the edge's background was mixed in ungraded, the edges of a bright
  emissive model reached 33 times SDR white on the display next to a
  highlight at 1.0 (`an_hdr_frame_at_no_headroom_clips_to_white_like_sdr`,
  `a_bright_models_edges_stay_within_the_peak_in_an_hdr_frame`,
  `aa_edge_grading_render_test.rs`).
- **Screenshots** of an HDR frame are SDR: what is brighter than white clips.
- **Cost** while HDR is active is one full-screen pass and one
  8-byte-per-pixel image (16 MB at 1920×1080). Opening the inspector adds a
  4-byte-per-pixel image (8 MB). Switching back to SDR releases these HDR
  resources.

## HDR10 metadata

A display tone maps a PQ signal with the content's static metadata: the
mastering display's peak and black (SMPTE ST 2086), the brightest pixel
(MaxCLL) and the brightest frame average (MaxFALL, CTA-861.3). The engine
sends the peak in use as the mastering peak, black 0,
`max_content_light_nits` (or the peak) and `max_frame_average_nits` (or
paper white), each at most the peak, again whenever they change:

| Platform | How | Sent for |
|---|---|---|
| Windows (DX12) | `IDXGISwapChain4::SetHDRMetaData` | PQ and scRGB |
| macOS, iOS (Metal) | `CAMetalLayer.EDRMetadata` (HDR10) | PQ only |
| Vulkan (Windows, Linux) | not sent: `vkSetHdrMetadataEXT` needs the `VK_EXT_hdr_metadata` device extension, which wgpu 30 doesn't enable | — |
| Browsers | not sent: canvases have no metadata API | — |

On macOS scRGB, the engine's first choice there, is relative to the
system's SDR white and the system tone maps it to the display itself, so it
takes no metadata. macOS PQ is written with paper white at 100 nits (the
metadata's optical output scale, where macOS puts SDR white), so its
metadata is in those nits: the peak is 100 nits times the headroom. `hdr_status().metadata` says what was sent; on Vulkan,
in browsers, on macOS scRGB and in SDR it is `None`.

## Platform matrix

What was checked for this feature, and how. "Offscreen" means the engine's
GPU tests (`src/render/hdr_render_test.rs`), which draw into float images on
the test machine's GPU and compare against reference math; they need no HDR
display and cannot show what a display does with the signal. "Source" means
reading the locked [wgpu 30.0.1 surface API] and wgpu-hal 30.0.2
backends for what they report and set. The [upstream HDR surface change]
describes the backend mappings.

[wgpu 30.0.1 surface API]: https://docs.rs/wgpu/30.0.1/wgpu/struct.SurfaceCapabilities.html
[upstream HDR surface change]: https://github.com/gfx-rs/wgpu/pull/9658

| Platform | Choice logic | Encoding math | Live display evidence |
|---|---|---|---|
| macOS (Metal EDR: scRGB, extended sRGB, PQ) | unit test with the Metal capabilities from wgpu-hal; a bare `CAMetalLayer` takes EDR for each pair and drops it for SDR (headless) | offscreen, on Apple M-series (Metal) | window compositor capture on XDR for every encoding and the fallback, human panel check pending |
| Windows (DX12, scRGB or PQ) | unit test with the DX12 backend's report (source); lib and tests pass clippy for `x86_64-pc-windows-msvc` | offscreen (same shader; run on Metal) | no: needs a person |
| Vulkan (Windows, Linux) | unit tests: scRGB, then PQ, then extended sRGB, or SDR when the driver exposes none; lib and tests pass clippy for `x86_64-unknown-linux-gnu` | offscreen (same shader) | no: needs a person |
| Web, WebGPU (extended sRGB canvas) | unit test with what wgpu's WebGPU backend reports (source) | offscreen (same shader) | no: needs a person; wasm not built for this |
| Web, WebGL2; OpenGL | unit test: no HDR (wgpu reports sRGB only), status `Unsupported` | — | — |
| iOS, Android | not checked | — | — |

On macOS 27.2.1 (26B131), an Apple M4 Max drove a 1600×900 Metal drawable
on the built-in 3456×2234 Liquid Retina XDR. The example switched from SDR
to scRGB and back in the same window. After HDR settled, wgpu reported a
display headroom of 16.0. ScreenCaptureKit's HDR window captures were
sampled in extended linear sRGB, where 1.0 is SDR white. At the measured
patches, values were:

| Mode | UI white | 3D mid-tone (green) | 3D highlight |
|---|---:|---:|---:|
| Initial SDR | 1.000 | 0.02625 | 1.000 |
| HDR, automatic | 1.000 | 0.02647 | 16.000 |
| SDR after switching back | 1.000 | 0.02625 | 1.000 |

The highlight also measured about 2.0 and 5.0 at manual peaks of 400
and 1000 with reference white set to 200. Both engine PNGs clipped the
highlight to white.

A second session on the same machine checked each encoding on its own
with `PONKO_HDR_ENCODING`. The session had been idle for hours, and macOS
kept the current EDR headroom at 1.0 with EDR content on screen
(`NSScreen` reported 1.0 current and 16.0 potential; `display_headroom`
was `Some(1.0)`). That run showed two engine bugs, both fixed and covered
by tests: at a headroom of 1 the highlight cube's edge pixels reached
33.3 (scRGB and extended sRGB), and PQ put UI white at 1.98. Afterwards:

| Path | UI white | 3D mid-tone (green) | 3D highlight | Brightest pixel |
|---|---:|---:|---:|---:|
| SDR | 1.000 | 0.0263 | 1.000 | 1.011 (title bar) |
| scRGB | 1.000 | 0.0258 | 1.000 | 1.011 (title bar) |
| Extended sRGB | 0.999 | 0.0258 | 0.999 | 1.011 (title bar) |
| PQ, HDR10 metadata at 100 nits | 0.998 | 0.0296 | 0.998 | 1.011 (title bar) |
| `sdr` (fallback, `Unsupported`) | 1.000 | 0.0263 | 1.000 | 1.011 (title bar) | The compositor capture gives signal ratios, while
the panel's perceived brightness and the appearance of the transition
still need an in-person check.

Known gaps, from wgpu rather than the engine:

- **HDR10 metadata on Vulkan and the web**: none (see above); a PQ display
  tone maps with its defaults there.
- **wgpu-hal 30.0.1** crashed configuring a Metal surface for PQ (it read
  the color space name one pointer too shallow); the engine needs 30.0.2,
  which a test configuring a bare `CAMetalLayer` for PQ covers.
- **Peak on Linux/Vulkan and the web**: wgpu reports no nits there; the peak
  is 1000 nits unless the game sets one.
- **iOS** reports no headroom in wgpu 30 (`UIScreen.currentEDRHeadroom` is a
  wgpu TODO).

## Needs a person with an HDR display

Run the fixed comparison scene on the display you want to check, with HDR
enabled in system settings where applicable.

```sh
cargo run -p ponko --features 3d --example hdr_display
```

The example starts in SDR. Add `-- --hdr` to test startup in HDR. The
window shows a paper-white UI swatch at the top left, a 3D mid-tone on
the left and a bright 3D highlight on the right. It periodically prints
`HdrStatus` to the terminal.

1. Press **H** to switch on HDR. On a Liquid Retina XDR, expect `ScRgb`
   and `display_headroom` above 1. On Windows with HDR enabled and DX12,
   expect `ScRgb` and check `display_peak_nits` against the display's
   rating. On Linux, check what the Vulkan driver and compositor offer.
   On an SDR-only surface, expect SDR with `Unsupported`.
2. Compare the mid-tone and white swatch between modes. The highlight
   should be clearly brighter than the UI with HDR active. Check that
   the UI and the inspector (backtick) remain comfortable and consistent
   with other SDR windows. Watch for flicker during the switch.
3. Press **1** for 400 nits, **2** for 1000 nits and **0** for automatic
   peak. Compare highlight brightness and check whether the UI holds its
   brightness. The panel and compositor may cap the available range.
4. Move the window to an SDR monitor and back, or change system HDR and
   brightness settings while it runs. Check that the image stays correct
   and that the reported headroom follows on platforms that report it.
5. Press **S** to save `hdr-display-sdr.png`. The engine's PNG is SDR and
   clips HDR highlights. Use a person looking at the panel to judge
   brightness, color, and how the switches feel.

The example takes the renderer's preferred format. To check one path
on its own, pin the encoding with `PONKO_HDR_ENCODING` (any game reads it
when its window opens):

```sh
# HDR10: PQ on Rgb10a2Unorm, with HDR10 metadata on DX12 and Metal
PONKO_HDR_ENCODING=pq cargo run -p ponko --features 3d --example hdr_display -- --hdr
```

It takes `scrgb`, `pq` (or `hdr10`), `extended-srgb`, or `sdr`, which
behaves like a display system without HDR (status `Unsupported`, the
automatic fallback). An encoding the surface doesn't offer also leaves the
window in SDR. With PQ, check `metadata` in the printed status and the
monitor's HDR info, including the MaxCLL and MaxFALL where the monitor
shows them. Report the OS, display, backend, status, and what you saw.

## C and C++

`PonkoHdrOutput` (a [versioned descriptor](c-cpp.md): set `struct_size` and
`version`, then `ponko_hdr_output_defaults`) goes to `ponko_game_hdr_output`
before the window opens and to `ponko_ctx_set_hdr_output` while the game runs
(switching HDR on and off, version 2 adds the HDR10 metadata fields);
`ponko_ctx_hdr_output` reads it back. `ponko_ctx_hdr_status` fills a versioned
`PonkoHdrStatus` (`PonkoHdrEncoding`, `PonkoHdrOffReason`; unknown display
values are 0; version 2 adds `metadata_sent` and the metadata sent). C++ wraps them as `ponko::hdr_output_defaults()`,
`game::hdr_output`, `ctx::hdr_output`, `ctx::set_hdr_output` and
`ctx::hdr_status`, as in the example above.
