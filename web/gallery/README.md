# Web gallery

The examples that run in a browser, as one static site: an index page with a
picture of each, and a page per example with the demo, what it shows, its
controls, whether it needs WebGPU, and a link to its source at the release. The release steps publish
the gallery of the release's version at <https://examples.ponko.dev/> (see
[Publishing](#publishing)). To build and serve it locally:

```sh
node web/gallery/build.mjs                  # every example -> target/web/gallery/
node web/gallery/build.mjs --only battle,3d # some of them
python3 -m http.server -d target/web/gallery 8000
```

It needs what [`web/build.sh`](../build.sh) needs (the `wasm32-unknown-unknown`
target and `wasm-bindgen-cli` at the version in `Cargo.lock`, see the guide's
[web chapter](../../book/src/web.md)) and Node. Options:

| Option | Meaning |
|---|---|
| `--out <dir>` | Where the site goes (default `target/web/gallery`). |
| `--ref <tag or branch>` | What the source links point at, and the version the pages name (`v0.2.0` reads "Ponko 0.2.0"). Default `main`. |
| `--only <a,b>` | Build only these examples. |
| `--pages-only` | Rewrite the pages without building (after editing `examples.json` or the page code). |

The site is about 20 MB per example uncompressed (the game's `.wasm` and a
copy of `assets/`); the 49 examples come to about 1.1 GB in 4,855 files, the
largest a 23.2 MiB `.wasm` (`shard_grove`), on `main` in November 2026.

## Adding an example: one line

Add a line to [`examples.json`](examples.json), where the index should show it:

```json
  {"example": "my_example", "title": "My example", "kind": "2d", "webgpu": "optional", "shows": "What it demonstrates, in a sentence.", "controls": "Keys and mouse."},
```

| Field | Meaning |
|---|---|
| `example` | The Cargo example: `examples/<name>.rs` or `examples/<name>/main.rs`. |
| `title` | The name on the index and the page. |
| `kind` | `2d` or `3d`: the index groups by it. |
| `features` | The Cargo features it is built with (optional). At least its `required-features` from `Cargo.toml`; the build and the tests refuse fewer. |
| `webgpu` | `optional`: runs with WebGPU, or WebGL2 where the browser has no WebGPU. `required`: needs WebGPU; without it the page says so and what to try, instead of starting the game. |
| `shows` | What it demonstrates, one or two sentences. |
| `controls` | How to play with it. |
| `moves` | What moves by itself, with no input (optional). The browser check then requires the picture to change over two seconds: a page that draws but whose simulation doesn't run fails. |
| `keys` | The documented keys, as `KeyboardEvent.code` values (`Space`, `KeyW`, `ArrowLeft`, `Digit1`; optional). The browser check presses each in turn on the canvas, then requires the page to keep drawing a picture: Escape on a UI demo's only screen once left it empty. Leave out a key that quits. `scripts/examples-native.py` presses the same keys in a native window. |

Then build it (`--only my_example`) and check it in a headless browser (below).
`node --test web/gallery` checks the manifest: every example exists, asks for
its required features, and sits on one line.

### Which examples are in, and why the rest aren't

Every example with a window that shows something on its own or with a
mouse and keyboard is listed. Left out: those without a picture (`headless`,
`ecs`, `action_map`, `net_messages`, `net_replication`, `net_prediction`,
`navmesh3d`, `ffi_bench`, `validation_bundle`; `navmesh3d_bake` prints how
long a bake took and reads and writes a `.nav` file with `std::fs`, which a
browser doesn't have; `audio3d` and `audio_mixer` are sounds with an empty
scene; `window` draws nothing), those that need
something a gallery page doesn't give them (`lockstep`: a second player over
the network; `net_arena`: a server; `net_webrtc`: a peer; `hotpatch`: a
running `dx`; `scene_viewer`: a scene file named in the environment;
`video_player`: a video file named on the command line; `bake_lighting`: a
file of baked light it writes first; `gamepad`: a controller, which the
headless check can't plug in; `joystick`: a steering wheel or flight stick,
for the same reason; `hdr_display`: an HDR display and an HDR surface, which
a browser page doesn't get, so there it would show the SDR picture only;
`large_terrain`: a 256 km world streamed on worker threads, which has not
been run in a browser yet; `phone`: a phone's insets and keyboard;
`dlss_probe`: NVIDIA's DLSS, which exists on Windows with Direct3D 12 only,
so in a browser it builds but only prints "not available" to a console the
page doesn't show; `light_shafts`: the scene the shafts' cost is measured
on, seen through three glass panes fixed to the camera, a worst case for a
benchmark and not a demonstration: `3d` shows the shafts), the
smoke-test fixtures (`web_smoke`, `web_smoke_3d`, `web_editor_save`,
`web_editor_unloaded`, `web_threads`, `web_threads_warning`, `web_spectrum`,
`web_video`) and `bunnymark` (the same picture as `bunnymark_ecs`, which is
listed). `lockstep`, `net_arena` and the fixtures still run in a browser:
`web/smoke` checks each (its [README](../smoke/README.md)).

`webgpu: required` is for a demo WebGL2 can't show; none is marked so now.
`compute` and `scene_compute` run their texture compute passes on WebGL2 as
fragment passes (see the book's compute section), and `compute` says what
`moves`, so the WebGL2 check sees its ripples simulate. The demos that read the scene depth (`terrain`, `shaders`, `target_effect`)
run on WebGL2 through the renderer's GL path for it (see the book's shader
section), and the gallery check runs them there.

## The pages

[`lib.mjs`](lib.mjs) writes the pages, [`gallery.css`](gallery.css) styles
them and [`play.js`](play.js) starts the demo on each. The demo draws into the
page's `<canvas id="ponko">` (the engine uses it, as in `web/index.html`),
16:10 in the page, or the whole window with "Fill window" or `?full` in the
address. Before loading the game, `play.js` asks the browser for a WebGPU
adapter: a `required` demo without one shows the reason and stops there; an
`optional` one says it draws with WebGL2. While the game downloads, a bar
over its picture shows how much has arrived: the build writes the size of
the example's `game_bg.wasm` into its page (`<html data-bytes>`), and
`play.js` fetches that file itself and hands it to the game. The page reports
how it went in `<html data-gallery>` (`loading`, `running`, `unsupported`,
`error`) for the check below.

The pages look like the project's site: paper by default, and ink with the
button in the header ([`theme.js`](theme.js) remembers the choice in the
browser). The pages name the stylesheet and the scripts with a stamp of
their contents (`gallery.css?v=...`), because browsers keep those files for
hours and a page must not meet an old copy. The fonts are in [`fonts/`](fonts), with their licences; the logo
comes from `assets/branding/`.

### Pictures

[`thumbs/<example>.jpg`](thumbs) is an example's picture, 640 by 400: the
index shows it, and the example's page shows it dimmed behind the loading
bar. An example without one gets its name on a dark tile. To add or replace
one, save a frame of the running example at that size and name it after the
example; `node --test web/gallery` refuses a picture that names no example.

## Checking it in a browser

[`web/smoke/gallery.mjs`](../smoke/gallery.mjs) opens the built gallery in a
headless browser (no window): the index must link every example, and each
page must start its game, keep drawing (draw calls or WebGPU submissions go
on), survive a click and show a canvas that isn't blank (and, for a demo
that says what `moves`, a picture that changes by itself), with no panic, page
error, WebGL error the browser logged (a refused call: the draw drew nothing,
even where the canvas isn't quite blank) or failed request; a `required` demo
without WebGPU must show its message instead. With the runner set up as in
[`web/smoke/README.md`](../smoke/README.md):

```sh
node web/smoke/gallery.mjs --backend webgl2                    # WebGPU hidden: the fallback path
node web/smoke/gallery.mjs --backend webgpu --chromium-mode new  # WebGPU (a Mac's Metal adapter)
node web/smoke/gallery.mjs --only battle,3d --browser webkit
```

Each page leaves `report.json`, `canvas.png` and `console.log` in
`target/web-smoke/gallery-<browser>-<backend>/<example>/`, and
`node web/smoke/summary.mjs target/web-smoke` tables them. Exit codes as for
`smoke.mjs`: 0 passed, 1 a page failed, 2 the browser lacks the backend asked
for, 3 bad arguments or no build. The headless browser can't lock the
pointer, so the check makes `requestPointerLock` succeed without locking.

## Publishing

**Decision: the gallery lives on Cloudflare Pages, in a project of its own
named `ponko-examples`, at <https://examples.ponko.dev/>, and a maintainer
publishes it by hand with `wrangler pages deploy`.** It replaces the earlier
decision (#481) to serve it from a `gh-pages` branch on GitHub Pages: a built
gallery is hundreds of megabytes, and the project keeps its traffic to GitHub
low. There is no CI to publish it (see RELEASING.md). The address is the one
line in [`GALLERY_URL`](../../GALLERY_URL): `web/gallery/lib.mjs` and
`scripts/release-check.py` (the release notes' link) read it, and
`scripts/project-url.py check` checks its form and fails on a doc that still
names the old GitHub Pages address.

The maintainer who makes a release builds the gallery for the tag
(`--ref vX.Y.Z`) and checks every page in headless Chromium (the commands are
in RELEASING.md, step 5.7). After the release is published, they deploy the
built folder, for a release (not a candidate) that is the newest version, so
a patch release of an older minor doesn't replace the newer gallery.

It needs a maintainer logged in to the Cloudflare account that holds the
project (`npx wrangler login`, once per machine) and Node; nothing is
installed in the repository. From the repository root, with the site built
into `target/web/gallery`:

```sh
npx --yes wrangler@4 pages deploy target/web/gallery \
  --project-name ponko-examples --branch main --commit-message "Web gallery of vX.Y.Z"
```

A deployment to `main`, the project's production branch, replaces what the
address serves; Cloudflare keeps the earlier deployments, so one can be rolled
back in the dashboard. Each deployment uploads only the files Cloudflare
hasn't seen yet. Cloudflare Pages refuses a file over 25 MiB and a site of more
than 20,000 files on the free plan
([limits](https://developers.cloudflare.com/pages/platform/limits/)); the
gallery is far from both (`find target/web/gallery -type f | wc -l` and
`find target/web/gallery -type f -size +20M`), and an example whose `.wasm`
grows past the limit can't be published until it shrinks.

The project was created once with
`npx --yes wrangler@4 pages project create ponko-examples --production-branch main --force`
(`--force`: without it, wrangler 4.169 makes a new project on Cloudflare
Workers instead of Pages; a deploy to the existing project needs no flag);
the domain `examples.ponko.dev` is added to it in the Cloudflare dashboard
(Workers & Pages, `ponko-examples`, Custom domains). Open the address after a
deployment and play one example.
