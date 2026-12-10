//! Floating windows and colour pickers add no allocations to a frame once
//! they are built. Idle frames allocate nothing. A frame that moves
//! something lays the UI out again, and Taffy's flexbox layout allocates a
//! few scratch vectors for each container it lays out: dragging a window
//! allocates no more than the game resizing a node, and dragging a colour
//! no more than the game setting the same colours from code (the same
//! layouts, and the same text in the fields).

use ponko::prelude::*;
use ponko::ui::{Ui, UiColorPickerOptions, UiId, UiInput, UiLayout, UiWindowOptions};
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

thread_local! {
    /// Allocations made by this thread while it is counting.
    static COUNT: Cell<Option<u64>> = const { Cell::new(None) };
}

struct Counting;

// SAFETY: every call goes to the system allocator unchanged; the counter is
// a thread-local `Cell`, touched only through `try_with` so that a thread
// being torn down still allocates safely.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let _ = COUNT.try_with(|c| c.set(c.get().map(|n| n + 1)));
        unsafe { System.alloc(layout) }
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        unsafe { System.dealloc(ptr, layout) }
    }
    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        let _ = COUNT.try_with(|c| c.set(c.get().map(|n| n + 1)));
        unsafe { System.realloc(ptr, layout, new_size) }
    }
}

#[global_allocator]
static ALLOCATOR: Counting = Counting;

/// How many times this thread allocated while running `work`.
fn allocations(work: impl FnOnce()) -> u64 {
    COUNT.with(|c| c.set(Some(0)));
    work();
    COUNT.with(|c| c.replace(None)).unwrap()
}

const VIEW: Vec2 = Vec2::new(1024.0, 768.0);

struct Scene {
    ui: Ui,
    windows: Vec<UiId>,
    picker: UiId,
    /// A node the baseline resizes every frame.
    spacer: UiId,
}

/// A desk with three windows, the first holding an inline picker with every
/// part (opacity, fields, palette, recent colours), the second a colour
/// button.
fn scene() -> Scene {
    let mut ui = Ui::default();
    let desk = ui.desk();
    let windows: Vec<UiId> = (0..3)
        .map(|i| {
            let options = UiWindowOptions::default()
                .with_position(vec2(20.0 + 300.0 * i as f32, 20.0))
                .with_size(vec2(290.0, 520.0));
            ui.window(desk, format!("Window {i}"), options).id()
        })
        .collect();
    let content = ui.window_content(windows[0]).unwrap();
    let picker = ui
        .color_picker(
            content,
            Color::hex(0x3366cc),
            UiColorPickerOptions::default()
                .with_alpha(true)
                .with_palette([0xff0000, 0x00ff00, 0x0000ff].map(Color::hex)),
        )
        .id();
    let content = ui.window_content(windows[1]).unwrap();
    ui.color_button(content, Color::RED, UiColorPickerOptions::default());
    let content = ui.window_content(windows[2]).unwrap();
    let spacer = ui.panel(content).layout(UiLayout::fixed(10.0, 10.0)).id();
    ui.set_recent_colors([Color::WHITE, Color::BLACK]);
    let mut s = Scene {
        ui,
        windows,
        picker,
        spacer,
    };
    // Settle: every buffer grows to the size it keeps.
    for _ in 0..3 {
        s.ui.frame(VIEW, &UiInput::default());
    }
    s
}

fn held(at: Vec2, pressed: bool) -> UiInput {
    UiInput {
        pointer: at,
        pressed,
        held: true,
        ..Default::default()
    }
}

#[test]
fn idle_frames_with_windows_and_a_picker_allocate_nothing() {
    let mut s = scene();
    let n = allocations(|| {
        for _ in 0..120 {
            s.ui.frame(VIEW, &UiInput::default());
        }
    });
    assert_eq!(n, 0, "{n} allocations in 120 idle frames");
}

/// The pointer's place in frame `i` of a drag along a circle from `from`.
fn circle(from: Vec2, radius: f32, i: usize) -> Vec2 {
    from + vec2((i as f32 * 0.1).cos() - 1.0, (i as f32 * 0.1).sin()) * radius
}

/// A frame with `input`, its events read as a game would.
fn frame(ui: &mut Ui, input: &UiInput) {
    ui.frame(VIEW, input);
    while ui.next_event().is_some() {}
}

/// Allocations in 120 frames of a drag along a circle from `from` (each
/// frame moves the pointer, so each changes the layout), after 60 frames to
/// warm up.
fn drag_allocations(s: &mut Scene, from: Vec2, radius: f32) -> u64 {
    frame(&mut s.ui, &held(from, true));
    for i in 0..60 {
        frame(&mut s.ui, &held(circle(from, radius, i), false));
    }
    allocations(|| {
        for i in 60..180 {
            frame(&mut s.ui, &held(circle(from, radius, i), false));
        }
    })
}

/// Allocations in 120 frames where the game resizes a node each frame.
fn resize_allocations(s: &mut Scene) -> u64 {
    let spacer = s.spacer;
    let size = |ui: &mut Ui, i: usize| {
        let w = 10.0 + (i % 7) as f32;
        ui.set_layout(spacer, UiLayout::fixed(w, 10.0));
    };
    for i in 0..60 {
        size(&mut s.ui, i);
        frame(&mut s.ui, &UiInput::default());
    }
    allocations(|| {
        for i in 60..180 {
            size(&mut s.ui, i);
            frame(&mut s.ui, &UiInput::default());
        }
    })
}

/// Allocations in 120 frames where the game sets the picker to the colours
/// a drag in its square along a circle from `from` gives.
fn set_color_allocations(s: &mut Scene, from: Vec2, radius: f32) -> u64 {
    let area = s.ui.rect(s.ui.color_picker_parts(s.picker).unwrap().area).unwrap();
    let hue = s.ui.color(s.picker).unwrap().to_hsv().0;
    let picker = s.picker;
    let set = |ui: &mut Ui, i: usize| {
        let f = ((circle(from, radius, i) - area.min) / area.size()).clamp(Vec2::ZERO, Vec2::ONE);
        ui.set_color(picker, Color::hsv(hue, f.x, 1.0 - f.y));
    };
    for i in 0..60 {
        set(&mut s.ui, i);
        frame(&mut s.ui, &UiInput::default());
    }
    allocations(|| {
        for i in 60..180 {
            set(&mut s.ui, i);
            frame(&mut s.ui, &UiInput::default());
        }
    })
}

#[test]
fn dragging_a_window_allocates_no_more_than_a_layout() {
    let mut s = scene();
    let baseline = resize_allocations(&mut s);
    let mut s = scene();
    let bar = s.ui.rect(s.ui.window_bar(s.windows[2]).unwrap()).unwrap();
    let window = drag_allocations(&mut s, bar.center(), 40.0);
    eprintln!("120 frames: a resized node {baseline}, a dragged window {window} allocations");
    assert!(
        window <= baseline,
        "120 frames: a resized node {baseline}, a dragged window {window} allocations"
    );
}

#[test]
fn dragging_a_colour_allocates_no_more_than_setting_it() {
    let mut s = scene();
    let area = s.ui.rect(s.ui.color_picker_parts(s.picker).unwrap().area).unwrap();
    let baseline = set_color_allocations(&mut s, area.center(), 30.0);
    let mut s = scene();
    let dragged = drag_allocations(&mut s, area.center(), 30.0);
    eprintln!("120 frames: colours set {baseline}, a dragged colour {dragged} allocations");
    assert!(
        dragged <= baseline,
        "120 frames: colours set from code {baseline}, a dragged colour {dragged} allocations"
    );
}
