//! Web builds (wasm32 with the `window` feature): the game draws into a
//! canvas on the page, panics and other failures show in the browser
//! console and reach the page ([`on_failure`], `onPonkoFailure`), and asset files
//! are fetched over HTTP before setup runs: the page's asset pack (named by
//! the canvas's `data-pack`, fetched with range requests), or the loose
//! files listed in `assets/index.json`.
//!
//! See [Web builds](https://ponko.dev/guide/web.html) in the guide.
//!
//! **Maturity: tested**, from the guide chapter `web.md`. Game: Coin Dash in headless Chromium and
//! WebKit; Ember Hop builds for the web. Tests: the browser smoke runs (`web/smoke`). Platforms:
//! the web, through headless Chromium and WebKit. Graphics: WebGL2 in both browsers; WebGPU and
//! WebGL2 on a real GPU in the local check run's `web-gpu` job (headless Chromium on macOS, Metal).
//! Missing: WebGPU on Windows and Linux GPUs in a recorded run, and Firefox beyond the 2D and 3D
//! smoke builds on a Mac's GPU (headless Firefox on a machine without a GPU has no WebGL2).

mod ended;
mod failure;
pub(crate) mod ime;
mod progress;

pub(crate) use ended::game_ended;
#[cfg(target_feature = "atomics")]
pub(crate) use failure::thread_stopped;
pub use failure::{DeviceLostReason, Failure, FailureKind, on_failure};
pub(crate) use failure::{context_lost as context_lost_while_playing, report as report_failure};

use std::cell::RefCell;

use js_sys::Function;
use wasm_bindgen::prelude::{Closure, wasm_bindgen};
use wasm_bindgen::{JsCast, JsValue};
use wasm_bindgen_futures::{JsFuture, future_to_promise};
use winit::platform::web::WindowAttributesExtWebSys;
use winit::window::{Window, WindowAttributes};

use ponko_base::log;

use crate::error::{Error, ErrorKind};

type StartupCallback = Box<dyn FnOnce(Result<(), Error>)>;

#[derive(Default)]
struct Startup {
    result: Option<Result<(), Error>>,
    callbacks: Vec<StartupCallback>,
}

thread_local! {
    static STARTUP: RefCell<Startup> = RefCell::default();
    /// A WebGPU device lost before startup finished: the startup error.
    static LOST_AT_START: RefCell<Option<Error>> = const { RefCell::new(None) };
}

/// The WebGPU device was lost (`GPUDevice.lost`). Before startup finished
/// (setup hasn't run) it is kept as the startup's error
/// ([`take_device_lost_at_start`]), as a WebGL2 context lost then is; after
/// it, the game stops with [`FailureKind::DeviceLost`].
pub(crate) fn device_lost(reason: DeviceLostReason, browser_message: &str) {
    let started = STARTUP.with_borrow(|startup| startup.result.is_some());
    if started {
        failure::report(failure::device_lost(reason, browser_message));
    } else {
        LOST_AT_START.with_borrow_mut(|lost| {
            lost.get_or_insert_with(|| failure::device_lost_at_start(reason, browser_message));
        });
    }
}

/// The startup error of a WebGPU device lost before startup finished, once.
pub(crate) fn take_device_lost_at_start() -> Option<Error> {
    LOST_AT_START.with_borrow_mut(Option::take)
}

/// Registers a callback for the result of starting the browser game.
///
/// The callback runs once, after window and graphics initialization and setup,
/// or immediately if startup already finished. A callback registered in setup
/// runs after setup returns. This hook covers recoverable startup failures.
/// Panics and failures while playing are reported separately, through
/// [`on_failure`] (and `onPonkoFailure` in JavaScript).
pub fn on_startup(callback: impl FnOnce(Result<(), Error>) + 'static) {
    let mut callback = Some(Box::new(callback) as StartupCallback);
    let result = STARTUP.with_borrow_mut(|startup| {
        if startup.result.is_none() {
            startup.callbacks.extend(callback.take());
        }
        startup.result.clone()
    });
    if let (Some(callback), Some(result)) = (callback, result) {
        callback(result);
    }
}

/// JavaScript's `game.js` export. Call after initializing the Wasm module.
#[wasm_bindgen(js_name = onPonkoStartup)]
#[doc(hidden)]
pub fn on_ponko_startup(callback: Function) {
    on_startup(move |result| {
        let value = result.err().map_or(JsValue::NULL, |error| {
            let value = js_sys::Error::new(error.message());
            let _ = js_sys::Reflect::set(
                value.as_ref(),
                &JsValue::from_str("kind"),
                &JsValue::from_str(&format!("{:?}", error.kind())),
            );
            value.into()
        });
        if let Err(exception) = callback.call1(&JsValue::UNDEFINED, &value) {
            web_sys::console::error_1(&exception);
        }
    });
}

/// Completes startup exactly once, including for callbacks added after it.
/// Take the callbacks out before calling them so they can subscribe again.
pub(crate) fn finish_startup(result: Result<(), Error>) {
    let callbacks = STARTUP.with_borrow_mut(|startup| {
        if startup.result.is_some() {
            return Vec::new();
        }
        startup.result = Some(result.clone());
        std::mem::take(&mut startup.callbacks)
    });
    if let Err(error) = &result {
        log::error(&error.to_string());
        crate::crash::report_error(error);
    }
    for callback in callbacks {
        callback(result.clone());
    }
}

/// Watches the actual game canvas for a lost WebGL2 context: during
/// startup, including while the renderer is pending, and then while the
/// game runs. Dropping it stops listening.
pub(crate) struct ContextLostListener {
    canvas: web_sys::HtmlCanvasElement,
    lost: Closure<dyn FnMut(web_sys::Event)>,
}

impl ContextLostListener {
    pub(crate) fn new(window: &Window, on_lost: impl Fn() + 'static) -> Option<Self> {
        use winit::platform::web::WindowExtWebSys;
        let canvas = window.canvas()?;
        let lost = Closure::wrap(Box::new(move |_: web_sys::Event| on_lost()) as Box<dyn FnMut(_)>);
        canvas
            .add_event_listener_with_callback("webglcontextlost", lost.as_ref().unchecked_ref())
            .ok()?;
        Some(Self { canvas, lost })
    }
}

impl Drop for ContextLostListener {
    fn drop(&mut self) {
        let _ = self
            .canvas
            .remove_event_listener_with_callback("webglcontextlost", self.lost.as_ref().unchecked_ref());
    }
}

/// Watches whether the player can see the page: `on_change(false)` when it
/// is hidden (another tab, a minimized window, a locked phone) or left,
/// `on_change(true)` when it is shown again, also from the browser's
/// back-forward cache. Repeats are possible. Listens as long as the page
/// lives; call it before the event loop runs, whose own `pagehide` listener
/// ends the game when the page is left for good.
pub(crate) fn watch_page_visibility(on_change: impl Fn(bool) + 'static) {
    let Some(window) = web_sys::window() else { return };
    let Some(document) = window.document() else { return };
    let page = document.clone();
    let changed = Closure::wrap(Box::new(move |event: web_sys::Event| {
        let visible = page.visibility_state() == web_sys::VisibilityState::Visible;
        on_change(visible && event.type_() != "pagehide");
    }) as Box<dyn FnMut(_)>);
    let listener = changed.as_ref().unchecked_ref();
    let _ = document.add_event_listener_with_callback("visibilitychange", listener);
    let _ = window.add_event_listener_with_callback("pagehide", listener);
    let _ = window.add_event_listener_with_callback("pageshow", listener);
    changed.forget();
}

pub(crate) fn context_lost() -> Error {
    Error::new(
        ErrorKind::Unsupported,
        "The WebGL2 context was lost during startup. Reload the page to try again.",
    )
}

/// How many worker threads run the game's parallel work (parallel queries
/// and the parallel scheduler's batches; jobs have their own, half as
/// many): 0 for a build without threads (the default web build), on a
/// page that isn't cross-origin isolated, and before startup is done. See
/// the guide's "Threads on the web" and [`Game::web_threads`](crate::game::Game::web_threads).
pub fn threads() -> usize {
    #[cfg(target_feature = "atomics")]
    return crate::web_threads::frame_threads();
    #[cfg(not(target_feature = "atomics"))]
    return 0;
}

/// The id of the `<canvas>` the game draws into, when the page has one.
/// Without it, the engine adds a canvas at the end of the page.
pub(crate) const CANVAS_ID: &str = "ponko";

/// The list of asset files to fetch, relative to the page: a JSON array of
/// names under `assets/`, such as `["crab.png", "fonts/Title.ttf"]`.
const INDEX: &str = "assets/index.json";

/// The value of `name` in the page's query string (`?name=value&...`):
/// `Some("")` when it's there without a value, `None` when it isn't there.
pub(crate) fn query_param(name: &str) -> Option<String> {
    let search = web_sys::window()?.location().search().ok()?;
    crate::query::value(&search, name)
}

/// Sends panic messages to the browser console (they're lost otherwise),
/// and to the game's and the page's failure callbacks.
pub(crate) fn show_panics_in_console() {
    failure::install_panic_hook();
}

/// Draw into `<canvas id="ponko">`, else a new canvas added to the page.
pub(crate) fn canvas_attributes(attributes: WindowAttributes) -> WindowAttributes {
    let canvas = web_sys::window()
        .and_then(|w| w.document())
        .and_then(|d| d.get_element_by_id(CANVAS_ID))
        .and_then(|e| e.dyn_into::<web_sys::HtmlCanvasElement>().ok());
    match canvas {
        Some(canvas) => attributes.with_canvas(Some(canvas)),
        None => attributes.with_append(true),
    }
}

/// The bytes asked for first from an asset pack: the header and the index
/// of most packs (an entry takes about 30 bytes and its name), and all of
/// a small pack.
const FIRST_RANGE: u64 = 64 * 1024;

/// The asset pack the page ships, from the canvas's `data-pack` attribute
/// (`<canvas id="ponko" data-pack="assets.pack">`, as `ponko package --web`
/// writes it), relative to the page.
fn page_pack() -> Option<String> {
    web_sys::window()?
        .document()?
        .get_element_by_id(CANVAS_ID)?
        .get_attribute("data-pack")
        .filter(|url| !url.is_empty())
}

/// Fetches the game's assets before setup, so that `load_texture` and
/// friends find them: the page's asset pack when the canvas names one,
/// else every file listed in `assets/index.json`, all at once. A page
/// with neither has no assets, which is fine for games that make their
/// textures in code. With the editor, the files it saved in this browser
/// then replace the fetched ones (`editor::web`).
pub(crate) async fn fetch_assets() {
    fetch_files().await;
}

/// Whether the page gives the game assets that change while it runs: the
/// canvas says so (`data-hot-reload`), on the page of `ponko run --web`.
pub(crate) fn assets_change() -> bool {
    web_sys::window()
        .and_then(|w| w.document())
        .and_then(|d| d.get_element_by_id(CANVAS_ID))
        .is_some_and(|canvas| canvas.has_attribute("data-hot-reload"))
}

/// An asset was saved while the game runs: later loads read the new `bytes`,
/// and hot reload applies them where the game shows it. `name` is the one
/// inside `assets/`. What the page of `ponko run --web` calls.
#[wasm_bindgen(js_name = ponkoAssetSaved)]
#[doc(hidden)]
pub fn ponko_asset_saved(name: String, bytes: Vec<u8>) {
    crate::assets::insert_web_file(name, bytes);
}

/// [`fetch_assets`]' downloads: the pack, else the files in the index.
async fn fetch_files() {
    let Some(window) = web_sys::window() else {
        return;
    };
    if let Some(url) = page_pack() {
        match fetch_pack(&window, &url).await {
            Ok(pack) => {
                crate::assets::set_web_pack(pack);
                return;
            }
            Err(e) => log::error(&format!(
                "ponko: could not load the asset pack {url}: {e}; trying assets/index.json"
            )),
        }
    }
    let names: Vec<String> = match bytes(fetch_loose(&window, INDEX)).await {
        Ok(json) => serde_json::from_slice(&json).unwrap_or_else(|e| {
            log::error(&format!("ponko: {INDEX} isn't a JSON list of file names: {e}"));
            Vec::new()
        }),
        Err(_) => return,
    };
    // Handle all fetch promises as soon as they start. Waiting on requests
    // in order can leave a later network rejection unhandled in the browser.
    let requests = js_sys::Array::new();
    for name in names {
        let window = window.clone();
        let request = future_to_promise(async move {
            match bytes(fetch_loose(&window, &format!("assets/{name}"))).await {
                Ok(data) => crate::assets::insert_web_file(name, data),
                Err(e) => log::error(&format!("ponko: could not fetch assets/{name}: {e}")),
            }
            Ok(JsValue::UNDEFINED)
        });
        requests.push(&request);
    }
    let _ = JsFuture::from(js_sys::Promise::all(&requests)).await;
}

/// Fetches an asset pack with at most two range requests: its first
/// [`FIRST_RANGE`] bytes, whose header says how long it is (and which hold
/// all of a small pack), then the rest. The header is checked before the
/// rest is asked for. A server that ignores ranges sends the whole pack in
/// answer to the first. A pack that was replaced between the two, by an
/// update of the game, is fetched again, whole.
async fn fetch_pack(window: &web_sys::Window, url: &str) -> Result<crate::assets::PackSource, String> {
    let (status, first) = ranged(window, url, 0, FIRST_RANGE - 1).await?;
    let mut bytes = Vec::new();
    if status == 206 {
        read_into(&first, &mut bytes, |_| {}).await?;
        let header = crate::assets::parse_pack_header(&bytes)?.ok_or("it is not an asset pack")?;
        let total = header.total_len();
        progress::arrived(total.min(bytes.len() as u64), total);
        if (bytes.len() as u64) < total {
            let (mut status, mut rest) = ranged(window, url, bytes.len() as u64, total - 1).await?;
            if status == 206 && file_version(&first) != file_version(&rest) {
                rest = response(window.fetch_with_str(url)).await?;
                status = rest.status();
            }
            if status != 206 {
                bytes.clear();
            }
            // As much as the header says, unless it is damaged.
            let _ = bytes.try_reserve_exact((total as usize).saturating_sub(bytes.len()));
            read_into(&rest, &mut bytes, |so_far| progress::arrived(total.min(so_far), total)).await?;
        }
    } else {
        read_into(&first, &mut bytes, |_| {}).await?;
    }
    crate::assets::PackSource::from_bytes(url, bytes).map_err(|e| e.message().to_string())
}

/// What the server says about which version of a file it answered with.
fn file_version(response: &web_sys::Response) -> [Option<String>; 2] {
    ["ETag", "Last-Modified"].map(|name| response.headers().get(name).ok().flatten())
}

/// A file of `assets/` that a page without a pack loads: its address stays
/// the same when it changes, so the browser asks whether it did.
fn fetch_loose(window: &web_sys::Window, url: &str) -> js_sys::Promise {
    let init = web_sys::RequestInit::new();
    init.set_cache(web_sys::RequestCache::NoCache);
    window.fetch_with_str_and_init(url, &init)
}

/// A `fetch` of bytes `from..=to` of `url`: the status (206 for the range,
/// 200 for the whole file) and the response.
async fn ranged(window: &web_sys::Window, url: &str, from: u64, to: u64) -> Result<(u16, web_sys::Response), String> {
    let headers = web_sys::Headers::new().map_err(describe)?;
    headers.set("Range", &format!("bytes={from}-{to}")).map_err(describe)?;
    let init = web_sys::RequestInit::new();
    init.set_headers(&headers);
    let response = response(window.fetch_with_str_and_init(url, &init)).await?;
    Ok((response.status(), response))
}

/// Reads a response's body to the end of `bytes`, telling `arrived` how many
/// there are each time more come in.
async fn read_into(response: &web_sys::Response, bytes: &mut Vec<u8>, arrived: impl Fn(u64)) -> Result<(), String> {
    let Some(body) = response.body() else { return Ok(()) };
    let reader: web_sys::ReadableStreamDefaultReader = body.get_reader().unchecked_into();
    loop {
        let part = JsFuture::from(reader.read()).await.map_err(describe)?;
        let field = |name: &str| js_sys::Reflect::get(&part, &JsValue::from_str(name)).map_err(describe);
        if field("done")?.is_truthy() {
            return Ok(());
        }
        let part: js_sys::Uint8Array = field("value")?.dyn_into().map_err(describe)?;
        let at = bytes.len();
        bytes.resize(at + part.length() as usize, 0);
        part.copy_to(&mut bytes[at..]);
        arrived(bytes.len() as u64);
    }
}

/// Waits for a `fetch` and returns the body.
async fn bytes(request: js_sys::Promise) -> Result<Vec<u8>, String> {
    body(response(request).await?).await
}

/// Waits for a `fetch`'s response; an HTTP error status is an error.
async fn response(request: js_sys::Promise) -> Result<web_sys::Response, String> {
    let response: web_sys::Response = JsFuture::from(request)
        .await
        .map_err(describe)?
        .dyn_into()
        .map_err(describe)?;
    if !response.ok() {
        return Err(format!("HTTP {}", response.status()));
    }
    Ok(response)
}

/// Waits for a response's whole body.
async fn body(response: web_sys::Response) -> Result<Vec<u8>, String> {
    let body = JsFuture::from(response.array_buffer().map_err(describe)?)
        .await
        .map_err(describe)?;
    Ok(js_sys::Uint8Array::new(&body).to_vec())
}

fn describe(value: JsValue) -> String {
    value.as_string().unwrap_or_else(|| format!("{value:?}"))
}

/// Whether the browser holds the mouse for the page.
pub(crate) fn has_pointer_lock() -> bool {
    let document = web_sys::window().and_then(|w| w.document());
    document.is_some_and(|d| {
        js_sys::Reflect::get(&d, &"pointerLockElement".into()).is_ok_and(|e| !e.is_null() && !e.is_undefined())
    })
}

/// Says once that a browser gives the mouse only for a click.
pub(crate) fn say_click_captures() {
    static SAID: std::sync::Once = std::sync::Once::new();
    SAID.call_once(|| {
        web_sys::console::log_1(
            &"ponko: click the game to catch the mouse (a browser gives it only for a click)".into(),
        )
    });
}
