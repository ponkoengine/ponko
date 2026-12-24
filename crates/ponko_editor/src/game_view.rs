//! The running game inside the editor's window. The game is a process of
//! its own as ever; it draws into pictures that both programs see
//! (`ponko::shown`), and hears of the person what is meant for it. Who the
//! keyboard and the mouse are for is decided here, before egui gets to know
//! of them ([`Router`]). How it looks is in `panels/game.rs`.

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use eframe::egui::{self, Context, Pos2, Rect, Vec2};
use egui_wgpu::wgpu;
use ponko::shown::{Pads, Placed, Screen, Shown};
use ponko::window::SafeInsets;
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::editor::{Editor, Request};
use crate::log::Level as Weight;
use crate::playing::From;
use crate::router::{Router, Seat};

/// The variable with where a game is shown.
pub use ponko::shown::BY;

/// A game that says nothing for this long hangs, or is busy with something
/// very long.
pub const SILENT: Duration = Duration::from_secs(2);
/// How long a new size of the tab has to stay until the game gets it: each
/// makes new pictures.
const STILL: Duration = Duration::from_millis(120);
/// How long a game that runs may take to come here.
const COMES: Duration = Duration::from_secs(4);

/// The size of the picture.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Size {
    /// As large as the tab.
    #[default]
    Free,
    FullHd,
    Hd,
    Deck,
    PhoneUpright,
    PhoneAcross,
    FourToThree,
    UltraWide,
}

impl Size {
    pub const ALL: [Self; 8] = [
        Self::Free,
        Self::FullHd,
        Self::Hd,
        Self::Deck,
        Self::PhoneUpright,
        Self::PhoneAcross,
        Self::FourToThree,
        Self::UltraWide,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::Free => "As the tab",
            Self::FullHd => "1080p",
            Self::Hd => "720p",
            Self::Deck => "Steam Deck",
            Self::PhoneUpright => "Phone, upright",
            Self::PhoneAcross => "Phone, across",
            Self::FourToThree => "4:3",
            Self::UltraWide => "Ultra wide",
        }
    }

    pub fn is_phone(self) -> bool {
        matches!(self, Self::PhoneUpright | Self::PhoneAcross)
    }

    /// The screen a game has at this size, in room for `free` pixels with
    /// `scale` of them to a point.
    pub fn screen(self, free: [u32; 2], scale: f32) -> Screen {
        let fixed = |width, height| Screen::new(width, height, 1.0);
        // As a phone with a notch and a bar to swipe.
        let phone = |width, height, [left, top, right, bottom]: [f32; 4]| {
            let mut screen = Screen::new(width, height, 3.0);
            screen.insets = SafeInsets {
                left,
                top,
                right,
                bottom,
            };
            screen
        };
        match self {
            Self::Free => Screen::new(free[0].max(16), free[1].max(16), scale),
            Self::FullHd => fixed(1920, 1080),
            Self::Hd => fixed(1280, 720),
            Self::Deck => fixed(1280, 800),
            Self::PhoneUpright => phone(1170, 2532, [0.0, 47.0, 0.0, 34.0]),
            Self::PhoneAcross => phone(2532, 1170, [47.0, 0.0, 47.0, 21.0]),
            Self::FourToThree => fixed(1024, 768),
            Self::UltraWide => fixed(2560, 1080),
        }
    }
}

/// How a game that went wrong ended.
#[derive(Debug, Clone)]
pub struct Crashed {
    pub player: usize,
    pub text: String,
}

/// What is known of the games in the window.
pub struct GameView {
    pub router: Rc<RefCell<Router>>,
    /// Each player's game; nothing of those in windows of their own. They
    /// stay after the end, for the last picture.
    pub games: Vec<Arc<Shown>>,
    /// Those of the next Play.
    coming: Vec<Arc<Shown>>,
    /// Those that were asked to end, until they have.
    leaving: Vec<Arc<Shown>>,
    pads: Option<Pads>,
    /// Whether there is something to show.
    pub open: bool,
    /// The game has the whole window, since then.
    pub full: Option<Instant>,
    pub crashed: Option<Crashed>,
    began: Instant,
    /// The sizes the tab has room for, and since when.
    wanted: Vec<(Screen, Instant)>,
    /// How many pixels a game had last, for the next.
    room: [u32; 2],
    /// The frame in which the games were drawn last.
    drawn: Option<u64>,
    seats: Vec<Seat>,
    /// Why games can't be shown here, once one couldn't.
    cant: Option<String>,
    pub last_shot: Option<PathBuf>,
}

impl GameView {
    pub fn new(ctx: &Context) -> Self {
        Self {
            router: Rc::new(RefCell::new(Router::new(ctx))),
            games: Vec::new(),
            coming: Vec::new(),
            leaving: Vec::new(),
            pads: None,
            open: false,
            full: None,
            crashed: None,
            began: Instant::now(),
            wanted: Vec::new(),
            room: [1280, 720],
            drawn: None,
            seats: Vec::new(),
            cant: None,
            last_shot: None,
        }
    }

    /// How many pictures a second come from `player`'s game, if any do.
    pub fn rate(&self, player: usize) -> Option<f64> {
        let shown = self.games.get(player).filter(|shown| shown.connected())?;
        Some(f64::from(shown.timing().fps)).filter(|fps| *fps >= 1.0)
    }

    /// The player whose game has the keys.
    pub fn focus(&self) -> Option<usize> {
        self.router.borrow().focus()
    }

    /// Takes the keyboard and the mouse back.
    pub fn give_back(&self) {
        self.router.borrow_mut().give(None);
    }

    /// Whether a game here takes what the person does.
    pub fn is_live(&self) -> bool {
        self.games.iter().any(|shown| shown.connected())
    }

    /// Tells the game of `player` which screen there is, once that stays.
    pub fn fit(&mut self, ctx: &Context, player: usize, screen: Screen) {
        let now = Instant::now();
        if self.wanted.len() <= player {
            self.wanted.resize(player + 1, (screen, now - STILL));
        }
        let (last, since) = &mut self.wanted[player];
        if *last != screen {
            (*last, *since) = (screen, now);
        }
        let Some(shown) = self.games.get(player) else { return };
        // Before it is there it doesn't cost anything.
        if since.elapsed() >= STILL || !shown.connected() {
            shown.set_screen(screen);
        } else {
            ctx.request_repaint_after(STILL);
        }
    }

    /// The games are drawn in this frame, `seat` is one of them.
    pub fn seat(&mut self, ctx: &Context, seat: Seat) {
        let now = ctx.cumulative_frame_nr();
        if self.drawn != Some(now) {
            self.drawn = Some(now);
            self.seats.clear();
        }
        self.seats.push(seat);
    }

    /// Notes how many pixels there are for a game.
    pub fn has_room(&mut self, room: [u32; 2]) {
        self.room = room;
    }

    /// Whether they are seen: in this frame, or in the one before.
    fn is_seen(&self, ctx: &Context) -> bool {
        self.drawn.is_some_and(|at| at + 1 >= ctx.cumulative_frame_nr())
    }

    fn shut(&mut self) {
        self.router.borrow_mut().sit(Vec::new());
        self.leaving.append(&mut self.games);
        self.seats.clear();
        self.wanted.clear();
        self.open = false;
        self.full = None;
        self.crashed = None;
    }

    /// Another project is opened: what was found out about the last is over.
    pub fn forget(&mut self) {
        self.leaving.clear();
        self.cant = None;
        self.last_shot = None;
    }

    /// For frames that nobody draws: what drawing them would have shown.
    pub fn looked_at(&self) {
        for seat in &self.seats {
            seat.shown.picture();
        }
    }
}

impl Editor {
    /// Makes room for the games of `players`; where each finds it, or nothing
    /// if they get windows of their own.
    pub fn await_games(&mut self, players: usize) -> Vec<String> {
        self.game.coming.clear();
        let play = &self.workspace.play;
        let Some(gpu) = self
            .gpu
            .as_ref()
            .filter(|_| !play.own_window && self.game.cant.is_none())
        else {
            return Vec::new();
        };
        for _ in 0..players {
            let ctx = self.ctx.clone();
            match Shown::listen(gpu.engine(), move || ctx.request_repaint()) {
                Ok(shown) => {
                    let scale = self.ctx.native_pixels_per_point().unwrap_or(1.0);
                    shown.set_screen(play.size.screen(self.game.room, scale));
                    shown.set_quiet(play.quiet);
                    self.game.coming.push(Arc::new(shown));
                }
                Err(e) => {
                    self.game.coming.clear();
                    self.cant_show(&e.to_string());
                    return Vec::new();
                }
            }
        }
        self.game.coming.iter().map(|s| s.address().to_string()).collect()
    }

    fn cant_show(&mut self, why: &str) {
        self.game.cant = Some(why.to_string());
        let text = format!("The game has a window of its own: it can't be shown in here ({why}).");
        self.log.say(Weight::Warn, &text);
        self.toast(Weight::Warn, text);
    }

    /// New games were started.
    pub fn game_view_began(&mut self) {
        let view = &mut self.game;
        let full = view.full.filter(|_| !view.coming.is_empty());
        view.shut();
        view.leaving.clear();
        view.games = std::mem::take(&mut view.coming);
        view.began = Instant::now();
        view.open = !view.games.is_empty();
        view.full = full;
        if !view.open {
            return;
        }
        // Who just typed into something goes on there.
        let quiet = !self.ctx.text_edit_focused() && !self.is_covered();
        let view = &self.game;
        view.router.borrow_mut().give_next(quiet.then_some(0));
        self.request(Request::Panel("game"));
    }

    /// A game has ended, by a crash or well.
    pub fn game_view_ended(&mut self, crash: Option<Crashed>) {
        if crash.is_some() && self.game.crashed.is_none() {
            self.game.crashed = crash;
        }
        if self.runner.games().next().is_none() {
            self.game.leaving.clear();
        }
        // The next is about to start, or one of several goes on.
        if self.runner.is_playing() {
            return;
        }
        if self.game.crashed.is_none() {
            self.game.shut();
            self.game.leaving.clear();
        } else {
            self.game.full = None;
            self.game.give_back();
        }
    }

    /// Ends the games, and shows what was there before them.
    pub fn stop_playing(&mut self) {
        if self.runner.attached().is_some() {
            // It goes on, and what is known of it here soon isn't true.
            self.running.shown = false;
        }
        self.runner.stop();
        self.game.coming.clear();
        self.game.shut();
    }

    /// Has the game play in here or in a window of its own. One that runs
    /// starts again there.
    pub fn play_where(&mut self, own_window: bool) {
        self.workspace.play.own_window = own_window;
        self.game.cant = None;
        if self.runner.is_playing() {
            self.play(From::Level);
        }
    }

    /// At the start of each frame.
    pub fn update_game(&mut self) {
        if self.game.games.is_empty() {
            return;
        }
        let ctx = self.ctx.clone();
        let picked = self.game.router.borrow_mut().picked();
        for (player, at) in picked {
            self.running.player = player;
            self.running.picking = false;
            self.runner
                .call(player, "live.look", json!({ "pick_at": [at.x, at.y] }));
        }
        if self.game.is_seen(&ctx) && self.game.is_live() {
            for shown in &self.game.games {
                shown.next();
            }
            // Each frame has a new picture, and none waits for the mouse.
            ctx.request_repaint();
        }
        let quiet = self.workspace.play.quiet;
        for shown in &self.game.games {
            shown.set_quiet(quiet);
        }
        self.give_pads();
        if let Some(why) = self.game.games.iter().find_map(|shown| shown.problem()) {
            self.cant_show(&why);
            self.play(From::Level);
            return;
        }
        // The engine of the project may be one that doesn't know how.
        let late = self.game.began.elapsed() > COMES;
        let opened = |shown: &Arc<Shown>| shown.connected() || shown.ended();
        if late && self.runner.game().is_some_and(|g| g.connected) && !self.game.games.iter().any(opened) {
            self.cant_show("the engine it is built with is too old");
            self.game.shut();
        }
    }

    /// The controllers, which the system gives to the window in front: this
    /// one.
    fn give_pads(&mut self) {
        if !self.opens_programs || !self.game.is_live() {
            return;
        }
        let focus = self.game.focus();
        let pads = self.game.pads.get_or_insert_with(Pads::open);
        pads.update();
        for (player, shown) in self.game.games.iter().enumerate() {
            shown.pads(pads, focus == Some(player));
        }
    }

    /// At the end of each frame, once it is known where the games are.
    pub fn after_game(&mut self) {
        let ctx = self.ctx.clone();
        let now = ctx.cumulative_frame_nr();
        let seen = self.game.drawn == Some(now);
        let seats = if seen { self.game.seats.clone() } else { Vec::new() };
        let mut router = self.game.router.borrow_mut();
        router.picks = self.running.picking;
        router.ours = OURS.iter().filter_map(|id| crate::keys::of(id)).collect();
        router.leave = crate::keys::of("play.leave");
        router.sit(seats);
        router.dress(&ctx);
    }

    /// Writes the picture there is now into the project.
    pub fn shoot_game(&mut self) {
        let player = self.game.focus().unwrap_or(0);
        let (Some(gpu), Some(project)) = (&self.gpu, &self.project) else {
            return;
        };
        let Some(picture) = self.game.games.get(player).and_then(|shown| shown.picture()) else {
            return;
        };
        let folder = project.root.join("screenshots");
        let free = (1..).map(|n| folder.join(format!("{}-{n}.png", project.name)));
        let Some(file) = free.into_iter().find(|file| !file.exists()) else {
            return;
        };
        let written = std::fs::create_dir_all(&folder)
            .map_err(|e| e.to_string())
            .and_then(|()| pixels(&gpu.device, &gpu.queue, &picture))
            .and_then(|image| image.save(&file).map_err(|e| e.to_string()));
        match written {
            Ok(()) => {
                let name = file.file_name().unwrap_or_default().to_string_lossy().to_string();
                self.game.last_shot = Some(file);
                let text = format!("Kept as screenshots/{name}");
                self.toast_with(Weight::Info, text, Some(("Show", "play.show_shot")));
            }
            Err(why) => self.toast(Weight::Error, format!("The picture can't be kept: {why}")),
        }
    }
}

/// What works although the game has the keys: the only ones the editor
/// keeps for itself.
const OURS: [&str; 4] = ["play.stop", "play.pause", "play.step", "play.full"];

/// The pixels of `picture`.
fn pixels(device: &wgpu::Device, queue: &wgpu::Queue, picture: &wgpu::Texture) -> Result<image::RgbaImage, String> {
    let (width, height) = (picture.width(), picture.height());
    let row = (width * 4).next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
    let buffer = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("picture of the game"),
        size: u64::from(row) * u64::from(height),
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
    encoder.copy_texture_to_buffer(
        picture.as_image_copy(),
        wgpu::TexelCopyBufferInfo {
            buffer: &buffer,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(row),
                rows_per_image: None,
            },
        },
        picture.size(),
    );
    queue.submit([encoder.finish()]);
    buffer.slice(..).map_async(wgpu::MapMode::Read, |_| {});
    device
        .poll(wgpu::PollType::wait_indefinitely())
        .map_err(|e| e.to_string())?;
    let bytes = buffer.slice(..).get_mapped_range().map_err(|e| e.to_string())?;
    let blue_first = matches!(
        picture.format(),
        wgpu::TextureFormat::Bgra8Unorm | wgpu::TextureFormat::Bgra8UnormSrgb
    );
    Ok(image::RgbaImage::from_fn(width, height, |x, y| {
        let at = (y * row + x * 4) as usize;
        let [a, b, c] = [bytes[at], bytes[at + 1], bytes[at + 2]];
        image::Rgba(if blue_first { [c, b, a, 255] } else { [a, b, c, 255] })
    }))
}

// Drawing ----------------------------------------------------------------

/// How a picture is drawn.
#[derive(Debug, Clone, Copy)]
pub struct Look {
    /// Where, in points.
    pub rect: Rect,
    /// How bright, from 0 to 1.
    pub light: f32,
    /// How round its corners are, in points.
    pub round: f32,
}

/// Has the newest picture of `shown` drawn when the window is: what comes
/// until then is still in it.
pub fn paint(ui: &egui::Ui, gpu: &crate::stage::Gpu, shown: &Arc<Shown>, look: Look) {
    let painting = Painting {
        shown: shown.clone(),
        device: gpu.device.clone(),
        pipeline: gpu.pictures(),
        look,
    };
    let sight = ui.clip_rect().intersect(look.rect);
    let callback = egui_wgpu::Callback::new_paint_callback(look.rect, painting);
    ui.painter().with_clip_rect(sight).add(callback);
}

struct Painting {
    shown: Arc<Shown>,
    device: wgpu::Device,
    pipeline: Arc<wgpu::RenderPipeline>,
    look: Look,
}

impl egui_wgpu::CallbackTrait for Painting {
    fn paint(
        &self,
        info: egui::PaintCallbackInfo,
        pass: &mut wgpu::RenderPass<'static>,
        _: &egui_wgpu::CallbackResources,
    ) {
        let Some(picture) = self.shown.picture() else { return };
        let corner = self.look.rect.min.to_vec2() * info.pixels_per_point;
        let size = self.look.rect.size() * info.pixels_per_point;
        // More pixels than there is room for: each is the mean of several.
        let shrink = (picture.width() as f32 / size.x.max(1.0)).max(picture.height() as f32 / size.y.max(1.0));
        let taps = shrink.ceil().clamp(1.0, 4.0);
        let numbers = [
            corner.x,
            corner.y,
            size.x,
            size.y,
            self.look.light,
            self.look.round * info.pixels_per_point,
            taps,
            0.0,
        ];
        let buffer = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("picture of the game"),
            size: 32,
            usage: wgpu::BufferUsages::UNIFORM,
            mapped_at_creation: true,
        });
        if let Ok(mut mapped) = buffer.slice(..).get_mapped_range_mut() {
            let bytes: Vec<u8> = numbers.iter().flat_map(|n: &f32| n.to_le_bytes()).collect();
            mapped.copy_from_slice(&bytes);
        }
        buffer.unmap();
        let sampler = self.device.create_sampler(&wgpu::SamplerDescriptor {
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let view = picture.create_view(&wgpu::TextureViewDescriptor::default());
        let group = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("picture of the game"),
            layout: &self.pipeline.get_bind_group_layout(0),
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: buffer.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&view),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::Sampler(&sampler),
                },
            ],
        });
        let [width, height] = info.screen_size_px;
        pass.set_viewport(0.0, 0.0, width as f32, height as f32, 0.0, 1.0);
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &group, &[]);
        pass.draw(0..3, 0..1);
    }
}

/// What draws the pictures, in a window of `format`.
pub fn pipeline(device: &wgpu::Device, format: wgpu::TextureFormat) -> wgpu::RenderPipeline {
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("picture of the game"),
        source: wgpu::ShaderSource::Wgsl(include_str!("game_view.wgsl").into()),
    });
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("picture of the game"),
        layout: None,
        vertex: wgpu::VertexState {
            module: &shader,
            entry_point: Some("corner"),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            buffers: &[],
        },
        primitive: wgpu::PrimitiveState::default(),
        depth_stencil: None,
        multisample: wgpu::MultisampleState::default(),
        fragment: Some(wgpu::FragmentState {
            module: &shader,
            entry_point: Some("pixel"),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            targets: &[Some(wgpu::ColorTargetState {
                format,
                blend: Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
                write_mask: wgpu::ColorWrites::ALL,
            })],
        }),
        multiview_mask: None,
        cache: None,
    })
}

// Where it goes ----------------------------------------------------------

/// The columns and rows for `n` pictures of `shape` (width by height) that
/// makes them largest in `room`; beside each other if that is as good.
pub fn grid(n: usize, shape: Vec2, room: Vec2) -> (usize, usize) {
    let scale = |columns: usize| {
        let rows = n.div_ceil(columns);
        let cell = Vec2::new(room.x / columns as f32, room.y / rows as f32);
        (cell.x / shape.x.max(1.0)).min(cell.y / shape.y.max(1.0))
    };
    let largest = (1..=n.max(1)).map(scale).fold(0.0, f32::max);
    let columns = (1..=n.max(1)).rev().find(|columns| scale(*columns) > largest * 0.9);
    let columns = columns.unwrap_or(1);
    (columns, n.div_ceil(columns).max(1))
}

/// The place of a picture of `pixels` in `cell`, on whole pixels of the
/// window: as large as it goes, or with a pixel for each of its own.
pub fn place(pixels: Vec2, cell: Rect, per_point: f32, true_pixels: bool) -> Rect {
    let size = pixels / per_point;
    let size = if true_pixels {
        size
    } else {
        let scale = (cell.width() / size.x.max(1.0)).min(cell.height() / size.y.max(1.0));
        // A tab that is a hair off is no reason to blur it.
        size * if (scale - 1.0).abs() < 0.002 { 1.0 } else { scale }
    };
    let whole = |at: Pos2| Pos2::new((at.x * per_point).round(), (at.y * per_point).round()) / per_point;
    Rect::from_min_size(whole(cell.center() - size / 2.0), size)
}

/// Where in the window's pixels a picture of `screen` at `rect` is.
pub fn placed(ctx: &Context, rect: Rect, screen: &Screen) -> Placed {
    let per_point = ctx.pixels_per_point();
    Placed {
        corner: ponko::prelude::vec2(rect.min.x, rect.min.y) * per_point,
        per_point: rect.width() * per_point / screen.points().x.max(1.0),
        scale: ctx.native_pixels_per_point().unwrap_or(per_point),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_keeps_its_shape_and_lies_on_whole_pixels() {
        let cell = Rect::from_min_size(Pos2::new(10.3, 20.1), Vec2::new(700.0, 500.0));
        let rect = place(Vec2::new(1920.0, 1080.0), cell, 2.0, false);
        assert!((rect.width() - 700.0).abs() < 0.01 && (rect.height() - 393.75).abs() < 0.01);
        assert_eq!((rect.min.x * 2.0).fract(), 0.0);
        let rect = place(Vec2::new(1400.0, 1000.0), cell, 2.0, false);
        assert_eq!(rect.size(), Vec2::new(700.0, 500.0), "one that fits is not scaled");
        let rect = place(Vec2::new(1920.0, 1080.0), cell, 2.0, true);
        assert_eq!(rect.size(), Vec2::new(960.0, 540.0));
    }

    #[test]
    fn players_are_side_by_side_as_large_as_it_goes() {
        let wide = Vec2::new(16.0, 9.0);
        assert_eq!(grid(1, wide, Vec2::new(800.0, 600.0)), (1, 1));
        assert_eq!(grid(2, wide, Vec2::new(1600.0, 500.0)), (2, 1));
        assert_eq!(grid(2, wide, Vec2::new(700.0, 900.0)), (1, 2));
        assert_eq!(grid(2, wide, Vec2::new(1014.0, 572.0)), (2, 1), "either is as good");
        assert_eq!(grid(4, wide, Vec2::new(1600.0, 900.0)), (2, 2));
        let phone = Vec2::new(9.0, 19.0);
        assert_eq!(grid(3, phone, Vec2::new(1000.0, 700.0)), (3, 1));
    }

    #[test]
    fn a_phone_has_a_notch_and_a_free_size_the_room_there_is() {
        let phone = Size::PhoneUpright.screen([800, 600], 2.0);
        assert_eq!(phone.points(), ponko::prelude::vec2(390.0, 844.0));
        assert!(phone.insets.top > 0.0 && phone.insets.left == 0.0);
        let free = Size::Free.screen([800, 600], 2.0);
        assert_eq!((free.width, free.height, free.scale), (800, 600, 2.0));
    }
}
