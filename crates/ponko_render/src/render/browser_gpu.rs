//! Opening the GPU in a browser: WebGPU first, WebGL2 where WebGPU is
//! missing or doesn't work.
//!
//! wgpu decides between the two when its instance is made (an instance is
//! either the browser's WebGPU or wgpu's own WebGL2 backend), and a canvas
//! keeps the first kind of context it hands out. So the WebGPU path asks
//! for an adapter and a device, presents one test frame on a small canvas
//! of its own (never in the page), and checks that the device survived
//! that frame's round trip to the GPU, before it touches the game's canvas.
//! Anything that goes wrong before then leaves the canvas free for WebGL2,
//! logs one line (`ponko: falling back to WebGL2: <why>`) and starts over
//! on WebGL2.

/// Why a browser build draws with WebGL2 instead of WebGPU.
#[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum WebGpuFallback {
    /// The page has no `navigator.gpu`.
    Missing,
    /// `navigator.gpu.requestAdapter()` gave no adapter.
    NoAdapter,
    /// The adapter refused to open a device (the browser's words).
    DeviceFailed(String),
    /// The device was lost before its first submission finished (the
    /// browser's words).
    LostAtStart(String),
    /// A canvas can't show WebGPU frames: the game's canvas gave no WebGPU
    /// context, or the test frame on a canvas of its own failed (some
    /// browsers offer an adapter, such as a software fallback one, that
    /// opens devices but can't present). The browser's words.
    Surface(String),
}

#[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
impl WebGpuFallback {
    /// The one line logged in the browser's console when the game falls back.
    pub(super) fn log_line(&self) -> String {
        let why = match self {
            WebGpuFallback::Missing => "this browser has no WebGPU (navigator.gpu is missing)".to_owned(),
            WebGpuFallback::NoAdapter => "navigator.gpu.requestAdapter() found no adapter".to_owned(),
            WebGpuFallback::DeviceFailed(e) => format!("the WebGPU adapter could not open a device: {}", words(e)),
            WebGpuFallback::LostAtStart(e) => format!("the WebGPU device was lost as it opened: {}", words(e)),
            WebGpuFallback::Surface(e) => format!("a canvas can't show WebGPU frames: {}", words(e)),
        };
        format!("ponko: falling back to WebGL2: {why}")
    }
}

/// How many times the WebGL2 path asks the game's canvas for a context
/// before it gives up, and how long it waits before each new ask (ms):
/// right after a WebGPU device is lost, a browser may refuse WebGL2 for a
/// moment too (its GPU process is starting over), about a second in all.
#[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
pub(super) const WEBGL2_RETRY_MS: [i32; 3] = [100, 300, 600];

/// Why the game's canvas gave no WebGL2 context, from what the browser
/// said meanwhile (`webglcontextcreationerror` events, their
/// `statusMessage`). wgpu reports both causes with one message ("webgl2
/// not available or canvas already in use"); the browser's words tell
/// them apart.
#[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Webgl2Refusal {
    /// The canvas already has a context of another kind: something else
    /// on the page called `getContext()` on it first. Asking again can't
    /// help. (The engine itself asks the game's canvas for a WebGPU
    /// context only once WebGPU is known to work, so never before it
    /// falls back.)
    Taken(String),
    /// The browser refused, in these words: WebGL is off or blocked, or
    /// its GPU process is gone or starting over.
    Refused(String),
    /// The browser gave no reason (WebKit, also for a taken canvas).
    Silent,
}

#[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
impl Webgl2Refusal {
    /// What the browser said while the canvas was asked for WebGL2.
    pub(super) fn from_browser(messages: &[String]) -> Self {
        let said: Vec<String> = messages
            .iter()
            .map(|m| m.trim())
            .filter(|m| !m.is_empty())
            .map(words)
            .collect();
        // Chromium: "Canvas has an existing context of a different type".
        if let Some(taken) = said.iter().find(|m| {
            let m = m.to_ascii_lowercase();
            m.contains("existing context") || m.contains("different type")
        }) {
            return Self::Taken(taken.clone());
        }
        match said.last() {
            Some(last) => Self::Refused(last.clone()),
            None => Self::Silent,
        }
    }

    /// Whether asking the same canvas again may still work.
    pub(super) fn may_pass_later(&self) -> bool {
        !matches!(self, Self::Taken(_))
    }

    /// The startup error's text: what went wrong, in the browser's words
    /// where it gave some, and what to do. It begins as every web build's
    /// surface error does ("could not create a GPU surface (...)"), and
    /// never repeats wgpu's guess ("webgl2 not available or canvas already
    /// in use").
    #[doc(hidden)]
    pub fn message(&self) -> String {
        match self {
            Self::Taken(said) => format!(
                "could not create a GPU surface (the browser says: {said}): the game's canvas \
                 (<canvas id=\"ponko\">) already has a context of another kind, so it can't draw with WebGL2: \
                 something on the page called getContext() on it before the game started; leave that canvas \
                 to the game"
            ),
            Self::Refused(said) => format!(
                "could not create a GPU surface (the browser says: {said}): the browser refused a WebGL2 \
                 context, also when asked again; use a current browser with hardware acceleration turned on, \
                 and reload the page"
            ),
            Self::Silent => "could not create a GPU surface (the browser gave no WebGL2 context, and no reason): \
                 WebGL2 is off or unavailable in this browser, or something on the page already called \
                 getContext() on the game's canvas (<canvas id=\"ponko\">); use a current browser with hardware \
                 acceleration turned on, and leave that canvas to the game"
                .to_owned(),
        }
    }
}

/// The browser's message on one line, or a stand-in when it gave none. A
/// JavaScript error reaches here as wgpu prints it,
/// `JsValue(OperationError: <message>\n<stack>)`: the message's first line
/// is kept, without the wrapper and the stack.
fn words(message: &str) -> String {
    let message = message.trim();
    let message = message
        .strip_prefix("JsValue(")
        .map_or(message, |inner| inner.strip_suffix(')').unwrap_or(inner));
    let line = message.lines().next().unwrap_or_default().trim().to_owned();
    if line.is_empty() {
        "the browser gave no reason".to_owned()
    } else {
        line
    }
}

#[cfg(target_arch = "wasm32")]
#[doc(hidden)]
pub use web::{Opened, open, round_trip};

#[cfg(target_arch = "wasm32")]
mod web {
    use super::{WebGpuFallback, Webgl2Refusal};
    use crate::error::Error;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Mutex};
    use wasm_bindgen::JsValue;
    use winit::window::Window;

    /// A GPU opened for the game's window.
    #[doc(hidden)]
    pub struct Opened {
        #[doc(hidden)]
        pub instance: wgpu::Instance,
        #[doc(hidden)]
        pub surface: wgpu::Surface<'static>,
        #[doc(hidden)]
        pub adapter: wgpu::Adapter,
        #[doc(hidden)]
        pub device: wgpu::Device,
        #[doc(hidden)]
        pub queue: wgpu::Queue,
    }

    /// Opens WebGPU where the browser has a working one, else WebGL2, and
    /// logs which (one line). `device_descriptor` gives the device to ask
    /// an adapter for.
    #[doc(hidden)]
    pub async fn open(
        window: Arc<Window>,
        display: winit::event_loop::OwnedDisplayHandle,
        device_descriptor: &dyn Fn(&wgpu::Adapter) -> wgpu::DeviceDescriptor<'static>,
    ) -> Result<Opened, Error> {
        match webgpu(&window, display.clone(), device_descriptor).await {
            Ok(opened) => {
                web_sys::console::info_1(&JsValue::from_str("ponko: drawing with WebGPU"));
                return Ok(opened);
            }
            Err(why) => web_sys::console::warn_1(&JsValue::from_str(&why.log_line())),
        }
        webgl2(window, display, device_descriptor).await
    }

    fn instance(display: winit::event_loop::OwnedDisplayHandle, backends: wgpu::Backends) -> wgpu::Instance {
        let mut descriptor = wgpu::InstanceDescriptor::new_with_display_handle_from_env(Box::new(display));
        descriptor.backends = backends;
        wgpu::Instance::new(descriptor)
    }

    async fn webgpu(
        window: &Arc<Window>,
        display: winit::event_loop::OwnedDisplayHandle,
        device_descriptor: &dyn Fn(&wgpu::Adapter) -> wgpu::DeviceDescriptor<'static>,
    ) -> Result<Opened, WebGpuFallback> {
        if !has_navigator_gpu() {
            return Err(WebGpuFallback::Missing);
        }
        let instance = instance(display, wgpu::Backends::BROWSER_WEBGPU);
        // A WebGPU adapter draws to any canvas: no surface yet, so the
        // canvas stays free for WebGL2 until the device is known to work.
        let adapter = instance
            .request_adapter(&wgpu::RequestAdapterOptions {
                power_preference: wgpu::PowerPreference::HighPerformance,
                compatible_surface: None,
                ..Default::default()
            })
            .await
            .map_err(|_| WebGpuFallback::NoAdapter)?;
        let (device, queue) = adapter
            .request_device(&device_descriptor(&adapter))
            .await
            .map_err(|e| WebGpuFallback::DeviceFailed(e.to_string()))?;
        // A device the browser loses right away (its GPU process is gone,
        // the driver refused) can't draw: wait for one round trip to the
        // GPU, the test frame's, and see whether it is still there.
        let lost = Arc::new(Mutex::new(None::<String>));
        let lost_in_callback = lost.clone();
        let lost_signal = Signal::default();
        let lost_signal_in_callback = lost_signal.clone();
        device.set_device_lost_callback(move |_, message| {
            if let Ok(mut lost) = lost_in_callback.lock() {
                lost.get_or_insert(message);
            }
            lost_signal_in_callback.set();
        });
        let test_frame = present_test_frame(&instance, &adapter, &device, &queue);
        let done = Signal::default();
        let done_in_callback = done.clone();
        queue.on_submitted_work_done(move || done_in_callback.set());
        let lost_message = || lost.lock().ok().and_then(|lost| lost.clone());
        // At most about a second: the round trip itself takes a frame or less.
        first_of(&[&done, &lost_signal], ROUND_TRIP_CAP_MS).await;
        // The lost promise may settle right after the work-done one.
        next_task().await;
        if let Some(message) = lost_message() {
            return Err(WebGpuFallback::LostAtStart(message));
        }
        test_frame.await.map_err(WebGpuFallback::Surface)?;
        let surface = instance
            .create_surface(window.clone())
            .map_err(|e| WebGpuFallback::Surface(e.to_string()))?;
        // From here on, new buffers are filled through the queue rather
        // than made mapped (see `traffic::init_unmapped`). Only once the
        // surface exists: a failed one falls back to WebGL2, which must not
        // write its buffers through this WebGPU queue.
        crate::render::traffic::fill_new_buffers_with(&queue);
        Ok(Opened {
            instance,
            surface,
            adapter,
            device,
            queue,
        })
    }

    async fn webgl2(
        window: Arc<Window>,
        display: winit::event_loop::OwnedDisplayHandle,
        device_descriptor: &dyn Fn(&wgpu::Adapter) -> wgpu::DeviceDescriptor<'static>,
    ) -> Result<Opened, Error> {
        use super::super::startup;
        let instance = instance(display, wgpu::Backends::GL);
        let surface = webgl2_surface(&instance, window).await?;
        let adapter = startup::result(
            instance
                .request_adapter(&wgpu::RequestAdapterOptions {
                    power_preference: wgpu::PowerPreference::HighPerformance,
                    compatible_surface: Some(&surface),
                    ..Default::default()
                })
                .await,
            startup::Step::Adapter,
        )?;
        let (device, queue) = startup::result(
            adapter.request_device(&device_descriptor(&adapter)).await,
            startup::Step::Device,
        )?;
        Ok(Opened {
            instance,
            surface,
            adapter,
            device,
            queue,
        })
    }

    /// The game's canvas as a WebGL2 surface. A refused context is asked
    /// for again a few times ([`super::WEBGL2_RETRY_MS`]), unless the
    /// canvas already has a context of another kind; the error then says
    /// which, in the browser's words ([`Webgl2Refusal`]).
    async fn webgl2_surface(instance: &wgpu::Instance, window: Arc<Window>) -> Result<wgpu::Surface<'static>, Error> {
        use wasm_bindgen::JsCast;
        use wasm_bindgen::closure::Closure;
        use winit::platform::web::WindowExtWebSys;
        let canvas = window.canvas();
        let said = std::rc::Rc::new(std::cell::RefCell::new(Vec::<String>::new()));
        let said_in_listener = said.clone();
        let listener = Closure::<dyn FnMut(web_sys::Event)>::new(move |event: web_sys::Event| {
            let message = js_sys::Reflect::get(&event, &JsValue::from_str("statusMessage"))
                .ok()
                .and_then(|m| m.as_string())
                .unwrap_or_default();
            said_in_listener.borrow_mut().push(message);
        });
        let listen = |on: bool| {
            if let Some(canvas) = &canvas {
                let callback = listener.as_ref().unchecked_ref();
                let _ = if on {
                    canvas.add_event_listener_with_callback("webglcontextcreationerror", callback)
                } else {
                    canvas.remove_event_listener_with_callback("webglcontextcreationerror", callback)
                };
            }
        };
        listen(true);
        let mut waits = super::WEBGL2_RETRY_MS.iter();
        let result = loop {
            match instance.create_surface(window.clone()) {
                Ok(surface) => break Ok(surface),
                Err(error) => {
                    let refusal = Webgl2Refusal::from_browser(&said.borrow());
                    match waits.next() {
                        Some(&ms) if refusal.may_pass_later() => after_ms(ms).await,
                        _ => break Err((error, refusal)),
                    }
                }
            }
        };
        listen(false);
        result.map_err(|(_, refusal)| Error::new(crate::error::ErrorKind::Unsupported, refusal.message()))
    }

    /// Clears and presents one frame on a small canvas of its own (an
    /// `OffscreenCanvas`, so the game's canvas stays free for WebGL2),
    /// inside error scopes; the returned future gives the first error.
    /// Chromium's headless shell on macOS, for one, offers a fallback
    /// adapter whose devices open but whose canvases never present: the
    /// frame's texture is invalid, and drawing to it is a validation error.
    /// The frame is submitted before this returns, so the caller's round
    /// trip covers it.
    fn present_test_frame(
        instance: &wgpu::Instance,
        adapter: &wgpu::Adapter,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
    ) -> impl std::future::Future<Output = Result<(), String>> + use<> {
        let validation = device.push_error_scope(wgpu::ErrorFilter::Validation);
        let internal = device.push_error_scope(wgpu::ErrorFilter::Internal);
        let drawn = draw_test_frame(instance, adapter, device, queue);
        // Popped innermost first, before anything else is sent to the GPU.
        let internal = internal.pop();
        let validation = validation.pop();
        async move {
            let internal = internal.await;
            let validation = validation.await;
            drawn?;
            match validation.or(internal) {
                Some(error) => Err(format!("a test frame failed: {error}")),
                None => Ok(()),
            }
        }
    }

    fn draw_test_frame(
        instance: &wgpu::Instance,
        adapter: &wgpu::Adapter,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
    ) -> Result<(), String> {
        const SIZE: u32 = 4;
        let canvas = web_sys::OffscreenCanvas::new(SIZE, SIZE)
            .map_err(|e| format!("no OffscreenCanvas to draw a test frame on: {e:?}"))?;
        let surface = instance
            .create_surface(wgpu::SurfaceTarget::OffscreenCanvas(canvas))
            .map_err(|e| format!("a test canvas gave no WebGPU context: {e}"))?;
        let config = surface
            .get_default_config(adapter, SIZE, SIZE)
            .ok_or("a test canvas offers no format")?;
        surface.configure(device, &config);
        let frame = match surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(frame) | wgpu::CurrentSurfaceTexture::Suboptimal(frame) => frame,
            other => return Err(format!("a test canvas gave no frame ({other:?})")),
        };
        let view = frame.texture.create_view(&wgpu::TextureViewDescriptor::default());
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("WebGPU test frame"),
        });
        encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("WebGPU test frame"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::RED),
                    store: wgpu::StoreOp::Store,
                },
            })],
            ..Default::default()
        });
        queue.submit([encoder.finish()]);
        queue.present(frame);
        Ok(())
    }

    /// Whether the page has `navigator.gpu` (wgpu's own check isn't public).
    fn has_navigator_gpu() -> bool {
        web_sys::window()
            .and_then(|window| js_sys::Reflect::get(&window.navigator(), &JsValue::from_str("gpu")).ok())
            .is_some_and(|gpu| !gpu.is_undefined() && !gpu.is_null())
    }

    /// Waits for the work sent to `queue` so far to finish on the GPU (at
    /// most about a second), then for one more task: a device lost
    /// meanwhile has had its `lost` promise settle, and its device-lost
    /// callback run, by then.
    #[doc(hidden)]
    pub async fn round_trip(queue: &wgpu::Queue) {
        let done = Signal::default();
        let done_in_callback = done.clone();
        queue.on_submitted_work_done(move || done_in_callback.set());
        first_of(&[&done], ROUND_TRIP_CAP_MS).await;
        next_task().await;
    }

    /// The longest a start waits for one round trip to the GPU (ms): it
    /// takes a frame or less where the GPU works.
    const ROUND_TRIP_CAP_MS: i32 = 1000;

    /// A flag a callback sets (wgpu's callbacks must be `Send`), which
    /// wakes the task waiting on it ([`first_of`]).
    #[derive(Clone, Default)]
    struct Signal(Arc<(AtomicBool, Mutex<Option<std::task::Waker>>)>);

    impl Signal {
        fn set(&self) {
            self.0.0.store(true, Ordering::Release);
            if let Some(waker) = self.0.1.lock().ok().and_then(|mut waker| waker.take()) {
                waker.wake();
            }
        }

        /// Whether it is set; else `waker` is woken when it is.
        fn is_set_or_wake(&self, waker: &std::task::Waker) -> bool {
            if let Ok(mut slot) = self.0.1.lock() {
                *slot = Some(waker.clone());
            }
            self.0.0.load(Ordering::Acquire)
        }
    }

    /// Waits until one of `signals` is set, or `cap_ms` passed. Only the
    /// cap is a timer: a page in a background tab, whose timers fire at
    /// most once a second, doesn't wait a second for each look.
    async fn first_of(signals: &[&Signal], cap_ms: i32) {
        let mut cap = std::pin::pin!(after_ms(cap_ms));
        std::future::poll_fn(|cx| {
            let set = signals.iter().any(|signal| signal.is_set_or_wake(cx.waker()));
            if set || cap.as_mut().poll(cx).is_ready() {
                std::task::Poll::Ready(())
            } else {
                std::task::Poll::Pending
            }
        })
        .await;
    }

    /// Waits for the browser's next task, so promises settled meanwhile
    /// have run their callbacks: a message on a `MessageChannel`, which a
    /// background tab doesn't hold back as it does timers (at most one a
    /// second there); a zero-delay timer where the page has no
    /// `MessageChannel`.
    async fn next_task() {
        let promise = js_sys::Promise::new(&mut |resolve, _reject| {
            if !post_to_self(&resolve) {
                let scheduled =
                    web_sys::window().is_some_and(|window| window.set_timeout_with_callback(&resolve).is_ok());
                if !scheduled {
                    let _ = resolve.call0(&JsValue::NULL);
                }
            }
        });
        let _ = wasm_bindgen_futures::JsFuture::from(promise).await;
    }

    /// Calls `then` from a message posted through a new `MessageChannel`.
    fn post_to_self(then: &js_sys::Function) -> bool {
        use js_sys::Reflect;
        use wasm_bindgen::JsCast;
        let posted = || -> Option<()> {
            let channel_class = Reflect::get(&js_sys::global(), &JsValue::from_str("MessageChannel"))
                .ok()?
                .dyn_into::<js_sys::Function>()
                .ok()?;
            let channel = Reflect::construct(&channel_class, &js_sys::Array::new()).ok()?;
            let receiver = Reflect::get(&channel, &JsValue::from_str("port1")).ok()?;
            let sender = Reflect::get(&channel, &JsValue::from_str("port2")).ok()?;
            Reflect::set(&receiver, &JsValue::from_str("onmessage"), then).ok()?;
            let post = Reflect::get(&sender, &JsValue::from_str("postMessage"))
                .ok()?
                .dyn_into::<js_sys::Function>()
                .ok()?;
            post.call1(&sender, &JsValue::NULL).ok()?;
            Some(())
        };
        posted().is_some()
    }

    /// Waits about `ms` milliseconds (a timer).
    async fn after_ms(ms: i32) {
        let promise = js_sys::Promise::new(&mut |resolve, _reject| {
            let scheduled = web_sys::window().is_some_and(|window| {
                window
                    .set_timeout_with_callback_and_timeout_and_arguments_0(&resolve, ms)
                    .is_ok()
            });
            if !scheduled {
                let _ = resolve.call0(&JsValue::NULL);
            }
        });
        let _ = wasm_bindgen_futures::JsFuture::from(promise).await;
    }
}

#[cfg(test)]
mod tests {
    use super::{WEBGL2_RETRY_MS, WebGpuFallback, Webgl2Refusal};

    #[test]
    fn a_canvas_taken_by_another_context_is_named_and_not_asked_again() {
        // Chromium's words when the canvas has a context of another kind.
        let taken = Webgl2Refusal::from_browser(&["Canvas has an existing context of a different type".into()]);
        assert_eq!(
            taken,
            Webgl2Refusal::Taken("Canvas has an existing context of a different type".into())
        );
        assert!(!taken.may_pass_later());
        let message = taken.message();
        assert!(
            message.starts_with("could not create a GPU surface (the browser says: Canvas has an existing context"),
            "{message}"
        );
        assert!(
            message.contains("<canvas id=\"ponko\">") && message.contains("getContext()"),
            "{message}"
        );
        assert!(
            !message.contains("webgl2 not available or canvas already in use"),
            "{message}"
        );
    }

    fn taken_message() -> String {
        Webgl2Refusal::Taken("Canvas has an existing context of a different type".into()).message()
    }

    #[test]
    fn a_refused_webgl2_context_is_asked_again_and_reported_in_the_browsers_words() {
        // A refusal (a GPU process starting over, WebGL blocked) may pass
        // on a later ask; the last words are the ones reported, on one line.
        let refused = Webgl2Refusal::from_browser(&[
            String::new(),
            "Could not create a WebGL context, VENDOR = 0xffff".into(),
            "Web page caused context loss and was blocked\n  at getContext".into(),
        ]);
        assert_eq!(
            refused,
            Webgl2Refusal::Refused("Web page caused context loss and was blocked".into())
        );
        assert!(refused.may_pass_later());
        let message = refused.message();
        assert!(
            message.contains("(the browser says: Web page caused context loss and was blocked)"),
            "{message}"
        );
        assert!(message.contains("hardware acceleration"), "{message}");
        // Without words (WebKit says nothing, also for a taken canvas), it
        // is asked again, and the error names both causes, not wgpu's guess.
        assert_eq!(Webgl2Refusal::from_browser(&["  ".into()]), Webgl2Refusal::Silent);
        assert!(Webgl2Refusal::Silent.may_pass_later());
        let silent = Webgl2Refusal::Silent.message();
        assert!(
            silent.starts_with("could not create a GPU surface (the browser gave no WebGL2 context"),
            "{silent}"
        );
        assert!(
            silent.contains("<canvas id=\"ponko\">") && silent.contains("hardware acceleration"),
            "{silent}"
        );
        for message in [silent, taken_message(), message] {
            assert!(!message.contains("canvas already in use"), "{message}");
        }
        // About a second of asking in all, not a hang.
        let total: i32 = WEBGL2_RETRY_MS.iter().sum();
        assert!((500..=2000).contains(&total), "{total} ms");
    }

    #[test]
    fn every_fallback_logs_one_line_that_names_webgl2_and_the_reason() {
        let cases = [
            (WebGpuFallback::Missing, "navigator.gpu is missing"),
            (WebGpuFallback::NoAdapter, "requestAdapter() found no adapter"),
            (
                WebGpuFallback::DeviceFailed("JsValue(OperationError: Not enough memory\nundefined)".into()),
                "could not open a device: OperationError: Not enough memory",
            ),
            (
                WebGpuFallback::DeviceFailed("Not enough memory\n    at requestDevice (game.js:1:2)".into()),
                "could not open a device: Not enough memory",
            ),
            (
                WebGpuFallback::LostAtStart("Device was destroyed.".into()),
                "lost as it opened: Device was destroyed.",
            ),
            (WebGpuFallback::Surface(String::new()), "the browser gave no reason"),
            // Chromium's words when a canvas can't present (its headless
            // shell on macOS): the first line only.
            (
                WebGpuFallback::Surface(
                    "a test frame failed: [Invalid Texture] is invalid due to a previous error.\n - While calling [Invalid Texture].CreateView([TextureViewDescriptor]).\n".into(),
                ),
                "a canvas can't show WebGPU frames: a test frame failed: [Invalid Texture] is invalid due to a previous error.",
            ),
        ];
        for (fallback, reason) in cases {
            let line = fallback.log_line();
            assert!(line.starts_with("ponko: falling back to WebGL2: "), "{line}");
            assert!(line.contains(reason), "{line} should say {reason:?}");
            assert!(
                !line.contains('\n') && !line.contains("JsValue") && !line.contains(" at "),
                "{line:?}"
            );
        }
    }

    /// The lines of `shaders` (path, text) that call a sampling function
    /// after `||` or `&&`. Browsers' WGSL compilers (Chrome's Tint) reject
    /// `textureSample` in non-uniform control flow, and `a || f()` calls `f`
    /// only where `a` is false: such a line makes every pipeline of its
    /// module invalid on WebGPU, so a 3D scene draws black. naga accepts it,
    /// so no native test sees it.
    fn samples_after_a_short_circuit(shaders: &[(String, String)]) -> Vec<String> {
        // Each function's body: from `fn name(` at the start of a line to
        // the brace that closes it.
        let mut bodies = Vec::new();
        for (_, text) in shaders {
            let mut current: Option<(String, String, i32)> = None;
            for line in text.lines() {
                let code = line.split("//").next().unwrap();
                // `fn name(` or `@fragment fn name(`, at the start of a line.
                let declared = if code.starts_with('@') {
                    code.find(" fn ").map(|at| &code[at + 1..])
                } else {
                    Some(code)
                };
                if current.is_none()
                    && let Some(rest) = declared.and_then(|d| d.strip_prefix("fn "))
                {
                    let name = rest.split('(').next().unwrap().trim().to_owned();
                    current = Some((name, String::new(), 0));
                }
                if let Some((_, body, depth)) = &mut current {
                    body.push_str(code);
                    body.push('\n');
                    *depth += code.matches('{').count() as i32 - code.matches('}').count() as i32;
                    if *depth <= 0 && code.contains('}') {
                        let (name, body, _) = current.take().unwrap();
                        bodies.push((name, body));
                    }
                }
            }
        }
        let samples = |body: &str| {
            ["textureSample(", "textureSampleBias(", "textureSampleCompare("]
                .iter()
                .any(|call| body.contains(call))
        };
        let calls = |line: &str, name: &str| {
            line.match_indices(&format!("{name}("))
                .any(|(at, _)| at == 0 || !line[..at].ends_with(|c: char| c.is_alphanumeric() || c == '_'))
        };
        // The functions that sample, directly or through another.
        let mut sampling: Vec<&str> = bodies
            .iter()
            .filter(|(_, b)| samples(b))
            .map(|(n, _)| n.as_str())
            .collect();
        loop {
            let more: Vec<&str> = bodies
                .iter()
                .filter(|(n, b)| !sampling.contains(&n.as_str()) && sampling.iter().any(|s| calls(b, s)))
                .map(|(n, _)| n.as_str())
                .collect();
            if more.is_empty() {
                break;
            }
            sampling.extend(more);
        }
        let mut found = Vec::new();
        for (path, text) in shaders {
            for (n, line) in text.lines().enumerate() {
                let code = line.split("//").next().unwrap();
                let Some(at) = code.find("||").into_iter().chain(code.find("&&")).min() else {
                    continue;
                };
                let after = &code[at..];
                if samples(after) || sampling.iter().any(|s| calls(after, s)) {
                    found.push(format!("{path}:{}: {}", n + 1, line.trim()));
                }
            }
        }
        found
    }

    #[test]
    fn no_shader_samples_a_texture_after_a_short_circuit() {
        let mut shaders = Vec::new();
        let mut dirs = vec![std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/render")];
        while let Some(dir) = dirs.pop() {
            for entry in std::fs::read_dir(dir).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    dirs.push(path);
                } else if path.extension().is_some_and(|e| e == "wgsl") {
                    shaders.push((path.display().to_string(), std::fs::read_to_string(path).unwrap()));
                }
            }
        }
        assert!(shaders.len() > 10, "found the renderer's shaders");
        let found = samples_after_a_short_circuit(&shaders);
        assert!(
            found.is_empty(),
            "sample before the condition instead (let x = ...; if a || x ...): {found:#?}"
        );
        // The line Chrome rejected, against the real shaders: the mesh
        // shaders' `surface_at` samples (through the material's textures).
        let mut with_rejected = shaders.clone();
        with_rejected.push((
            "rejected.wgsl".into(),
            "fn probe(in: VertexOut, front: bool) {\n    if !fade_keeps(in.fade, in.clip.xy) || surface_at(in, front).alpha < 0.5 {\n        discard;\n    }\n}\n".into(),
        ));
        let flagged = samples_after_a_short_circuit(&with_rejected);
        assert!(
            flagged.len() == 1 && flagged[0].starts_with("rejected.wgsl:2:"),
            "{flagged:?}"
        );
        // The same through a helper of its own.
        let rejected = "fn surface_at(uv: vec2<f32>) -> vec4<f32> {\n    return textureSample(t, s, uv);\n}\n\
                        fn fs(in: In) {\n    if !keeps(in) || surface_at(in.uv).a < 0.5 {\n        discard;\n    }\n}\n";
        let flagged = samples_after_a_short_circuit(&[("rejected.wgsl".into(), rejected.into())]);
        assert_eq!(flagged.len(), 1, "{flagged:?}");
        assert!(flagged[0].starts_with("rejected.wgsl:5:"), "{flagged:?}");
        // Sampled before the branch, as the shaders do: fine.
        let fixed = rejected.replace(
            "    if !keeps(in) || surface_at(in.uv).a < 0.5 {",
            "    let a = surface_at(in.uv).a;\n    if !keeps(in) || a < 0.5 {",
        );
        assert!(samples_after_a_short_circuit(&[("fixed.wgsl".into(), fixed)]).is_empty());
    }
}
