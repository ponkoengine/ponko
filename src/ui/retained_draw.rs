use super::retained::{Drag, Node, Ui, UiId, UiWidget, intersect, wrap_end};
use crate::actions::ButtonBinding;
use crate::input::{Gamepad, GamepadButton, GamepadStick, InputDevice, KeyboardHalf, MouseButton};
use crate::render::batch::{SpriteInstance, uv_region};
use crate::{camera::Rect, color::Color, ctx::Ctx, gfx::TextPart, input::Key, text::TextAlign, text::TextParams};
use glam::Vec2;

/// A click an input scenario asked for: where, and the text typed after it.
#[derive(Debug, Clone, Default)]
pub(crate) struct ScriptedClick {
    pub(crate) at: Vec2,
    pub(crate) text: String,
}

impl Ctx {
    pub(crate) fn update_retained_ui(&mut self) {
        self.localize_ui();
        self.follow_typing_device();
        let text = std::mem::take(&mut self.ui_state.retained_input_text);
        let mut input = self.retained_input(&self.ui, text);
        if let Some(click) = self.ui_state.scripted.take() {
            // Pressed and released in one frame: the UI clicks what is under
            // the pointer, as a quick tap of the mouse does.
            input.pointer = click.at;
            input.pressed = true;
            input.held = false;
            input.released = true;
            if !click.text.is_empty() {
                // Typed at the end of what the field holds.
                input.end = true;
                input.text.push_str(&click.text);
            }
        }
        let shortcut = self.input.key_down(Key::LeftCtrl)
            || self.input.key_down(Key::RightCtrl)
            || self.input.key_down(Key::LeftSuper)
            || self.input.key_down(Key::RightSuper);
        if shortcut && !self.input.composing() {
            if [Key::A, Key::C, Key::X, Key::V]
                .iter()
                .any(|k| self.input.key_pressed(*k))
            {
                input.text.clear();
            }
            if (self.input.key_pressed(Key::C) || self.input.key_pressed(Key::X))
                && let Some(text) = self.ui.selected_text().filter(|s| !s.is_empty())
                && self.window.clipboard_write(text).is_ok()
                && self.input.key_pressed(Key::X)
            {
                input.backspace = true;
            }
            if self.input.key_pressed(Key::V) && self.ui.selected_text().is_some() {
                self.window.paste_target = self.ui.focus();
            }
        }
        if let Some(target) = self.window.paste_target {
            if self.input.composing() || self.ui.focus() != Some(target) {
                self.window.paste_target = None;
            } else {
                match self.window.clipboard_read() {
                    Ok(Some(text)) => {
                        input.text.push_str(&text);
                        self.window.paste_target = None;
                    }
                    Err(_) => self.window.paste_target = None,
                    Ok(None) => {}
                }
            }
        }
        // The IME composition goes to the screen's UI only: world panels
        // don't place the candidate window.
        let mut preedit = std::mem::take(&mut self.ui_state.retained_preedit);
        preedit.clear();
        preedit.push_str(self.input.preedit());
        input.preedit = preedit;
        input.preedit_cursor = self.input.preedit_cursor();
        input.composing = self.input.composing();
        self.console_overlay
            .prepare(&self.console, &mut self.ui, &self.input, &mut input);
        // F6 and Shift+F6, or the shoulder buttons, move between floating
        // windows.
        let pad = |b| self.input.gamepads().iter().any(|&p| self.input.gamepad_pressed(p, b));
        if (self.input.key_pressed(Key::F6) && !input.shift) || pad(GamepadButton::RightBumper) {
            self.ui.focus_next_window();
        } else if (self.input.key_pressed(Key::F6) && input.shift) || pad(GamepadButton::LeftBumper) {
            self.ui.focus_previous_window();
        }
        self.ui.pixels = self.gfx.scale_factor;
        self.ui.events.clock = Some(self.events.clock());
        self.ui.safe_area = Some(self.window.safe_area());
        self.ui.picture = self.camera.picture();
        self.ui.touch_screen = self.input.touch_device();
        let device = match self.input.last_device() {
            crate::input::InputDevice::Gamepad(_) => super::UiDevice::Controller,
            _ if self.ui.touch_screen => super::UiDevice::Touch,
            _ => super::UiDevice::Pointer,
        };
        self.ui.device_used(device, input.dt);
        self.ui.frame_with_text(self.window_size(), &input, &mut self.gfx.text);
        let scrolled = self.ui.wheel_consumed();
        self.input.take_used(self.ui.used(), scrolled);
        if let Some(sound) = self.ui.sounds.now.take() {
            super::play_sound(sound, &mut self.audio);
        }
        if self.console.enabled() {
            let mut submitted = false;
            self.ui.events.rewrite(|event| {
                let console = self.console_overlay.event(event);
                submitted |= console;
                (!console).then_some(event)
            });
            if let Some(line) = self.console_overlay.finish(&self.console, &mut self.ui, submitted) {
                let result = crate::console::Console::run(self, &line);
                self.console_overlay.reply(&mut self.ui, result);
            }
        }
        self.ui_state.retained_input_text = input.text;
        self.ui_state.retained_preedit = input.preedit;
        self.follow_ui_ime();
        #[cfg(feature = "3d")]
        self.update_ui_panels();
    }

    /// The screen's UI, and those of the panels in the world.
    pub(crate) fn each_ui(&mut self, mut f: impl FnMut(&mut Ui)) {
        f(&mut self.ui);
        #[cfg(feature = "3d")]
        self.world
            .query::<&mut super::panel3d::UiPanel3D>()
            .for_each(|panel| f(&mut panel.ui));
    }

    /// Reads a UI file that changed again, for every screen made from it.
    pub(crate) fn reload_ui_file(&mut self, name: &str) -> Result<(), String> {
        let mut read = Ok(());
        self.each_ui(|ui| {
            if let Err(why) = ui.reload_file(name) {
                read = Err(why);
            }
        });
        read
    }

    /// Key-binding fields show what the player's devices call their keys.
    fn name_bindings(&mut self) {
        let strings = self.world.get_resource::<crate::locale::Strings>();
        if let Some(names) = self.ui_state.names.follow(&self.input, strings) {
            self.ui_state.names = std::sync::Arc::new(names);
        }
        let names = self.ui_state.names.clone();
        self.ui.set_binding_names(&names);
    }

    /// Keyed UI text follows the string tables (`Ui::localize`): the fonts
    /// tables name are loaded first, falling back to the built-in font.
    /// What open UI files name is loaded, too.
    pub(crate) fn localize_ui(&mut self) {
        self.localize_texts();
        self.ui.show_actions(&self.input, &mut self.gfx);
    }

    fn localize_texts(&mut self) {
        super::load_ui_files(&mut self.gfx, &mut self.audio, &mut self.ui);
        self.name_bindings();
        let Some(strings) = self.world.get_resource_mut::<crate::locale::Strings>() else {
            return;
        };
        // Nodes given a key since the last frame are filled in even when the
        // tables didn't change (`Ui::localize` knows).
        if strings.revision() == self.ui_state.localized {
            self.ui.localize(strings);
            return;
        }
        #[cfg(feature = "text-shaping")]
        self.gfx.text.set_language(strings.language());
        for (language, path) in strings.fonts_to_load() {
            strings.fonts_tried.push((language.clone(), path.clone()));
            match self.gfx.try_load_font(&path) {
                Ok(font) => {
                    if self.gfx.font_fallbacks(font).is_empty() {
                        self.gfx.set_font_fallbacks(font, &[crate::text::Font::DEFAULT]);
                    }
                    // Text of the language that has no key (a player's name, the
                    // engine's own menus) is drawn with the built-in font.
                    let mut others = self.gfx.font_fallbacks(crate::text::Font::DEFAULT).to_vec();
                    if font != crate::text::Font::DEFAULT && !others.contains(&font) {
                        others.push(font);
                        self.gfx.set_font_fallbacks(crate::text::Font::DEFAULT, &others);
                    }
                    strings.set_font(&language, font);
                }
                Err(e) => ponko_base::say!(Warn, "the {language} string table's font: {e}"),
            }
        }
        self.ui.localize(strings);
        self.ui_state.localized = strings.revision();
    }

    /// After the UI's frame: IME is allowed while its focus is on a text
    /// input that takes it, with the candidate window at the caret; a
    /// composition the focus left is dropped. When no text input wants IME,
    /// the game's own setting stands, except that turning it off once
    /// follows the UI's text input losing the focus.
    fn follow_ui_ime(&mut self) {
        if self.ui.composition_interrupted() {
            self.input.cancel_composition();
        }
        if self.ui.wants_ime() {
            self.input.set_ime_allowed(true);
            if let Some(area) = self.ui.ime_area() {
                self.input.set_ime_cursor_area(area);
            }
            self.ui_state.ime_owned = true;
        } else if std::mem::take(&mut self.ui_state.ime_owned) {
            self.input.set_ime_allowed(false);
        }
    }

    /// This frame's input for `ui`, as the window's mouse, keyboard and
    /// gamepads give it; `text` (emptied) receives the typed text.
    pub(super) fn retained_input(&self, ui: &crate::ui::Ui, mut text: String) -> crate::ui::UiInput {
        // A screen for one player listens to their device.
        let player = ui.top_screen().and_then(|root| ui.screen_player(root));
        let device = player.and_then(|p| self.input.player_device(p));
        let typing = !matches!(device, Some(InputDevice::Gamepad(_)));
        text.clear();
        if typing {
            text.push_str(self.input.typed_text());
        }
        let has = |key| match device {
            Some(InputDevice::KeyboardHalf(half)) => half.has(key) || key == Key::Escape,
            Some(InputDevice::Gamepad(_)) => false,
            _ => true,
        };
        let left = device == Some(InputDevice::KeyboardHalf(KeyboardHalf::Left));
        // The left half's players walk through a menu as they walk.
        let own = |key| match key {
            Key::Up if left => Key::W,
            Key::Down if left => Key::S,
            Key::Left if left => Key::A,
            Key::Right if left => Key::D,
            key => key,
        };
        let pressed = |key| has(own(key)) && self.input.key_pressed(own(key));
        let pads = || {
            let mine = |p: &&Gamepad| device.is_none_or(|d| d == InputDevice::Gamepad(**p));
            self.input.gamepads().iter().filter(mine)
        };
        let pad = |b| pads().any(|&p| self.input.gamepad_pressed(p, b));
        // A tap within one frame counts as held in it.
        let key_held = |key| has(own(key)) && self.input.key_down(own(key)) || pressed(key);
        let pad_held = |b| pads().any(|&p| self.input.gamepad_down(p, b)) || pad(b);
        let axis = |back: bool, on: bool| f32::from(i8::from(on) - i8::from(back));
        // The stick pushed furthest, of all pads.
        let stick = |which| {
            pads()
                .map(|&p| self.input.gamepad_stick(p, which))
                .max_by(|a, b| a.length_squared().total_cmp(&b.length_squared()))
                .unwrap_or_default()
        };
        // World panels take the screen's buttons.
        let buttons = self.ui.navigation();
        let shift = self.input.key_down(Key::LeftShift) || self.input.key_down(Key::RightShift);
        let ctrl = self.input.key_down(Key::LeftCtrl)
            || self.input.key_down(Key::RightCtrl)
            || self.input.key_down(Key::LeftSuper)
            || self.input.key_down(Key::RightSuper);
        // The mouse's left button, or the first finger when one was used last.
        // Not the mouse of someone else.
        let (pointer, pointer_pressed, held, released) = match self.input.player_of(InputDevice::KeyboardMouse) {
            Some(other) if device.is_some() && Some(other) != player => (Vec2::NAN, false, false, false),
            _ => self.input.ui_pointer(),
        };
        crate::ui::UiInput {
            pointer,
            finger: self.input.pointer_is_finger(),
            pressed: pointer_pressed,
            held,
            released,
            wheel: -self.input.mouse_wheel() * 40.0,
            next: pressed(Key::Tab) && !shift,
            previous: pressed(Key::Tab) && shift,
            direction: Vec2::new(
                (pressed(Key::Right) || pad(GamepadButton::DPadRight)) as u8 as f32
                    - (pressed(Key::Left) || pad(GamepadButton::DPadLeft)) as u8 as f32,
                (pressed(Key::Down) || pad(GamepadButton::DPadDown)) as u8 as f32
                    - (pressed(Key::Up) || pad(GamepadButton::DPadUp)) as u8 as f32,
            ),
            confirm: pressed(Key::Enter)
                || pad(buttons.confirm)
                || (pressed(Key::Space)
                    && !ui
                        .focus()
                        .is_some_and(|id| ui.node(id).is_some_and(|n| n.widget == crate::ui::UiWidget::TextInput))),
            cancel: pressed(Key::Escape) || pad(buttons.cancel),
            shift,
            select_all: ctrl && pressed(Key::A),
            backspace: pressed(Key::Backspace),
            delete: pressed(Key::Delete),
            home: pressed(Key::Home),
            end: pressed(Key::End),
            text,
            dt: self.time.frame_dt(),
            secondary: self.input.mouse_pressed(MouseButton::Right),
            menu: (shift && pressed(Key::F10)) || pad(buttons.menu),
            // Only a listening key-binding field reads it.
            captured: ui
                .capturing()
                .then(|| {
                    let mut buttons = self.input.pressed_this_frame().filter_map(|p| p.button().cloned());
                    buttons.find(|b| match (device, b) {
                        (Some(InputDevice::Gamepad(pad)), ButtonBinding::Gamepad { pad: from, .. }) => {
                            *from == pad.into()
                        }
                        (Some(device), b) => device.gamepad().is_none() && !matches!(b, ButtonBinding::Gamepad { .. }),
                        (None, _) => true,
                    })
                })
                .flatten(),
            keys_held: crate::ui::UiHeldInput::default()
                .with_direction(Vec2::new(
                    axis(
                        key_held(Key::Left) || pad_held(GamepadButton::DPadLeft),
                        key_held(Key::Right) || pad_held(GamepadButton::DPadRight),
                    ),
                    axis(
                        key_held(Key::Up) || pad_held(GamepadButton::DPadUp),
                        key_held(Key::Down) || pad_held(GamepadButton::DPadDown),
                    ),
                ))
                .with_stick(stick(GamepadStick::Left))
                .with_right_stick(stick(GamepadStick::Right))
                .with_page(axis(key_held(Key::PageUp), key_held(Key::PageDown)))
                .with_backspace(key_held(Key::Backspace))
                .with_delete(key_held(Key::Delete)),
            ..Default::default()
        }
    }

    /// An input scenario's click on the node named `name` (and, with
    /// `text`, typing into it): queued for the retained UI's next frame, at
    /// the centre of the node as the UI lays it out now. Refused, with a
    /// sentence for the report, when no node has that name, it is not shown,
    /// something else is under its centre (a modal, a disabled node, an
    /// overlapping one), or `text` is for a node that is not a text input.
    pub(crate) fn script_ui_click(&mut self, name: &str, text: Option<&str>) -> Result<(), String> {
        let size = self.window_size();
        self.ui.layout(size);
        let ui = &self.ui;
        let id = ui.find(name).ok_or_else(|| format!("no UI node is named `{name}`"))?;
        if !ui.is_shown(id) {
            return Err(format!("UI node `{name}` is not on a shown screen"));
        }
        if text.is_some() && ui.node(id).is_some_and(|n| n.widget != UiWidget::TextInput) {
            return Err(format!("UI node `{name}` is not a text input"));
        }
        let rect = ui.rect(id).unwrap_or_default();
        let at = (rect.min + rect.max) / 2.0;
        let hit = ui.hit_test(at);
        let mut over = hit;
        while let Some(node) = over
            && node != id
        {
            over = ui.parent(node);
        }
        if over != Some(id) {
            let what = match hit {
                Some(other) => match ui.name(other) {
                    Some(other) => format!("`{other}`"),
                    None => "another node".to_string(),
                },
                None => "nothing that takes clicks (disabled, under a modal, or not on the top screen)".to_string(),
            };
            return Err(format!(
                "UI node `{name}` can't be clicked: at its centre ({:.0}, {:.0}) the pointer is over {what}",
                at.x, at.y
            ));
        }
        self.ui_state.scripted = Some(ScriptedClick {
            at,
            text: text.unwrap_or_default().to_string(),
        });
        Ok(())
    }

    /// `ponko_bench`: the retained UI's work before a frame's systems, as a
    /// window's frame does it (this frame's input, layout, events).
    /// Unstable (`bench-internals`).
    #[doc(hidden)]
    #[cfg(feature = "bench-internals")]
    pub fn bench_ui_update(&mut self) {
        self.update_retained_ui();
    }

    /// `ponko_bench`: the retained UI's frame with this frame's input, its
    /// clock moved `dt` seconds (frames of a headless run take no time):
    /// its animations play, it is laid out and sends its events.
    /// Unstable (`bench-internals`).
    #[doc(hidden)]
    #[cfg(feature = "bench-internals")]
    pub fn bench_ui_frame(&mut self, dt: f32) {
        let text = std::mem::take(&mut self.ui_state.retained_input_text);
        let mut input = self.retained_input(&self.ui, text);
        input.dt = dt;
        self.ui.pixels = self.gfx.scale_factor;
        self.ui.safe_area = Some(self.window.safe_area());
        self.ui.picture = self.camera.picture();
        self.ui.frame_with_text(self.window_size(), &input, &mut self.gfx.text);
        self.ui_state.retained_input_text = input.text;
    }

    /// `ponko_bench`: text pushes its glyphs as with a GPU (a headless run
    /// skips them), into stand-in textures. Unstable (`bench-internals`).
    #[doc(hidden)]
    #[cfg(feature = "bench-internals")]
    pub fn bench_ui_glyphs(&mut self) {
        self.gfx.stand_in_textures();
        self.gfx.headless = false;
    }

    /// `ponko_bench`: the retained UI's work after a frame's systems, as a
    /// window's frame does it (layout of what the systems changed, the draw
    /// list), then forgets the draw list. Returns the sprites drawn.
    /// Unstable (`bench-internals`).
    #[doc(hidden)]
    #[cfg(feature = "bench-internals")]
    pub fn bench_ui_draw(&mut self) -> usize {
        self.draw_retained_ui();
        let drawn = self.gfx.ui_list.len();
        self.gfx.ui_list.clear();
        drawn
    }

    /// `ponko_bench`: the retained UI's work after a frame's systems, up to
    /// its draw list (not ordered nor batched). Unstable (`bench-internals`).
    #[doc(hidden)]
    #[cfg(feature = "bench-internals")]
    pub fn bench_ui_draw_list(&mut self) -> usize {
        self.gfx.ui_list.clear();
        self.draw_retained_ui();
        self.gfx.ui_list.len()
    }

    /// `ponko_bench`: orders and batches the draw list
    /// [`bench_ui_draw_list`](Self::bench_ui_draw_list) made, as the
    /// renderer does: the sprites' bytes and the batches (draw calls).
    /// Unstable (`bench-internals`).
    #[doc(hidden)]
    #[cfg(feature = "bench-internals")]
    pub fn bench_ui_finish(&mut self) -> (&[u8], usize) {
        let (sprites, batches) = self.gfx.ui_list.finish();
        (bytemuck::cast_slice(sprites), batches.len())
    }

    /// `ponko_bench`: how many times the screen's UI was laid out, and how
    /// many of its nodes were drawn again rather than replayed, so far.
    /// Unstable (`bench-internals`).
    #[doc(hidden)]
    #[cfg(feature = "bench-internals")]
    pub fn bench_ui_counts(&self) -> (u64, u64) {
        (self.ui.layout_passes(), node_redraws(&self.ui))
    }

    /// `ponko_bench` and tests: how often a layout, a frame or a drawing went
    /// through the screen's UI so far, instead of being left out because
    /// nothing had changed. Unstable (`bench-internals`).
    #[doc(hidden)]
    #[cfg(feature = "bench-internals")]
    pub fn bench_ui_walks(&self) -> u64 {
        self.ui.still.walks
    }

    pub(crate) fn draw_retained_ui(&mut self) {
        // The language may have changed in this frame's systems.
        self.localize_ui();
        // Move the tree out while issuing draw calls; no callback borrowing the
        // game, context and node tree simultaneously is required.
        let spare = self.ui_state.retained_spare.take().unwrap_or_default();
        let mut ui = std::mem::replace(&mut self.ui, spare);
        // The screen's fading groups take the first layers; world-space
        // panels' come after them.
        self.ui_state.fade.next_slot = 0;
        self.draw_ui_tree(&mut ui, self.window_size());
        self.ui_state.fade.screen_slots = self.ui_state.fade.next_slot;
        std::mem::swap(&mut self.ui, &mut ui);
        self.ui_state.retained_spare = Some(ui);
    }

    /// Draws `ui`, laid out in `viewport`, into `ui_list`. A node whose
    /// drawing depends on nothing that changed since its last frame
    /// ([`DrawKey`]) pushes the sprites it pushed then, moved to its depth
    /// now (nodes added or removed before it in drawing order don't draw it
    /// again); the others are drawn again, and kept. When nothing changed
    /// at all, what the whole tree pushed is pushed again.
    pub(crate) fn draw_ui_tree(&mut self, ui: &mut crate::ui::Ui, viewport: Vec2) {
        // Mutations made by game systems (including screen pushes) show now.
        ui.pixels = self.gfx.scale_factor;
        ui.follow_images(self.gfx.resized.changes(), |image| self.gfx.resized.now(image));
        ui.layout_with_text(viewport, &mut self.gfx.text);
        let frame = FrameKey {
            viewport,
            scale: ui.scale(),
            pixels: self.gfx.scale_factor,
            theme: *ui.theme(),
            fonts: self.gfx.text.revision(),
            atlas: self.gfx.text.atlas_resets(),
            headless: self.gfx.headless,
            images: self.gfx.resized.changes(),
        };
        let mut cache = DrawCache::lent_by(ui);
        if cache.frame != Some(frame) {
            cache.frame = Some(frame);
            cache.epoch += 1;
        }
        let (epoch, keep) = (cache.epoch, !cache.off);
        // While neither the tree nor what it is drawn with changes, the
        // whole of it is as it was: copied from the second time on, for a
        // tree that changes in every frame isn't worth the copy.
        let now = (ui.stamp(), epoch, self.gfx.ui_list.layers());
        let again = keep && !ui.fading() && cache.whole_for == Some(now);
        if again && cache.copied {
            cache.check(ui);
            self.gfx.ui_list.append(&cache.whole);
            self.draw_over_tree(ui, &mut cache, keep.then_some(epoch));
            ui.drawing = Some(cache);
            return;
        }
        ui.still.walks += 1;
        let whole_from = self.gfx.ui_list.len();
        // A spinner's dots go round with the clock.
        let mut turning = false;
        let mut text = std::mem::take(&mut cache.text);
        // Groups fading as one image draw into layers of their own.
        let layered = self.begin_fade_layers(ui, viewport);
        let mut masked = false;
        for order in 0..ui.visible.len() {
            // A layer's own quad: what is drawn into it is masked already.
            self.gfx.ui_list.set_mask(0);
            if layered {
                self.enter_fade_layer(order);
            }
            let id = ui.visible[order];
            let Some(n) = ui.node(id) else { continue };
            // What it is masked by, once a node has a mask: its parents come
            // before it.
            masked |= n.paint.mask.is_some();
            if masked {
                let chain = masks_of(ui, id, &self.gfx.resized);
                let chain = self.gfx.masks.add(chain);
                self.gfx.ui_list.set_mask(chain);
            }
            // Scrolled out of its scroll area or its window, or inside a
            // collapsed one: every sprite it draws is clipped away (a modal
            // root's backdrop aside), so it pushes none. It keeps what it
            // drew for when it comes back into view.
            if clipped_away(ui, id, n) {
                continue;
            }
            let key = DrawKey::of(ui, n);
            shown_text(ui, n, &mut text);
            turning |= n.widget == UiWidget::Spinner;
            let drawn = cache.of(id);
            let kept = drawn.filter(|d| keep && n.widget != UiWidget::Spinner && d.is_for(epoch, &key, &text));
            let z = node_z(order);
            if let Some(drawn) = kept {
                self.gfx.ui_list.replay(&drawn.sprites, z - drawn.z);
                continue;
            }
            let start = self.gfx.ui_list.len();
            self.draw_ui_node(ui, &cache, id, order, viewport);
            // Its text and parts are clipped to it inside its clip: what
            // fits in it needs only the clip, and then batches with the
            // nodes around it.
            if let Some(n) = ui.node(id).filter(|n| !n.motion.xf.is_turned()) {
                let reach = edge_reach(ui, id, n) * n.motion.xf.scale();
                let inner = intersect(n.motion.shown_clip, n.motion.xf.map_rect(n.rect).expand(reach));
                self.gfx
                    .ui_list
                    .widen_clips_from(start, inner, Some(n.motion.shown_clip));
            }
            cache.redraws += 1;
            let glyphs = &mut self.ui_state.glyphs;
            if keep {
                let drawn = cache.of_mut(id);
                self.gfx.ui_list.record_from(start, &mut drawn.sprites);
                drawn.keep(epoch, key, &text, z);
                if glyphs.fresh {
                    // Its text was laid out again: kept for its next drawing.
                    drawn.keep_glyphs(glyphs);
                }
            }
            glyphs.fresh = false;
        }
        if layered {
            self.end_fade_layers(ui);
        }
        self.gfx.ui_list.set_mask(0);
        cache.text = text;
        let still = !layered && !turning && !ui.fading();
        cache.whole_for = still.then_some(now);
        cache.copied = still && again;
        if cache.copied {
            cache.whole.copy_from(&self.gfx.ui_list, whole_from);
        }
        self.draw_over_tree(ui, &mut cache, keep.then_some(epoch));
        ui.drawing = Some(cache);
    }

    /// Draws what goes over the whole tree: a tooltip, what is dragged.
    fn draw_over_tree(&mut self, ui: &mut crate::ui::Ui, cache: &mut DrawCache, epoch: Option<u64>) {
        self.gfx.ui_list.set_clip(None);
        let top = 100.0 + ui.visible.len() as f32 * 4.0 + 8.0;
        self.draw_widget_overlays(ui, top, &mut cache.overlays, epoch);
        self.draw_dragged(ui, cache, epoch.is_some());
    }

    /// Draws the item being dragged at the pointer, a little see-through: as
    /// it is in its place, with all that is in it. What the frame drew of it
    /// is pushed again if drawings are kept (`keep`).
    fn draw_dragged(&mut self, ui: &crate::ui::Ui, cache: &DrawCache, keep: bool) {
        let (Some(item), Some(Drag::Item(_, start))) = (ui.widgets.dragging, ui.drag) else {
            return;
        };
        let Some(n) = ui.node(item) else { return };
        // Over the whole tree, and what else goes over it.
        let above = ui.visible.len() + 3;
        let from = self.gfx.ui_list.len();
        if n.paint.background.a < 0.1 && ui.backdrop(n).is_none() {
            // Words alone would be lost over what is under them.
            let rect = n.motion.xf.map_rect(n.rect);
            let fill = ui.theme().control;
            self.gfx
                .ui_fill_rounded(rect, fill, node_z(above) - 1.0, ui.corners(item));
        }
        let parts = ui.visible.iter().filter(|&&id| ui.is_inside(id, item));
        for (order, &id) in (above..).zip(parts) {
            let Some(n) = ui.node(id) else { continue };
            let kept = cache.of(id).filter(|_| keep && !clipped_away(ui, id, n));
            if let Some(drawn) = kept {
                self.gfx.ui_list.replay(&drawn.sprites, node_z(order) - drawn.z);
            } else {
                self.draw_ui_node(ui, cache, id, order, ui.viewport);
                self.ui_state.glyphs.fresh = false;
            }
        }
        let by = ui.pointer - start;
        self.gfx
            .ui_list
            .map_from(from, [[1.0, 0.0], [0.0, 1.0]], by.into(), 0.8);
        // It leaves the list it was picked up in.
        self.gfx.ui_list.unclip_from(from);
        self.gfx.ui_list.set_clip(None);
    }

    /// Draws node `id`, the `order`th visible one, into `ui_list`.
    fn draw_ui_node(&mut self, ui: &crate::ui::Ui, cache: &DrawCache, id: UiId, order: usize, viewport: Vec2) {
        let scale = ui.scale();
        let Some(n) = ui.node(id) else { return };
        let z = node_z(order);
        // Where its animation draws it: everything below is drawn in
        // its place, then moved, scaled and faded together.
        let xf = n.motion.xf;
        if xf.opacity <= 0.0 {
            return;
        }
        if ui.modal_root(id) || ui.exiting_modal(id) {
            self.gfx.ui_list.set_clip(None);
            self.gfx.ui_fill(
                Rect::new(0.0, 0.0, viewport.x, viewport.y),
                Color::rgba(0.0, 0.0, 0.0, 0.55 * xf.opacity),
                z - 1.0,
            );
        }
        let sprites = self.gfx.ui_list.len();
        self.gfx.ui_list.set_clip(Some(n.motion.shown_clip));
        let look = ui.shown_look(id).unwrap_or(super::anim::StateLook::plain(&n.paint));
        let (fill, ink) = (look.fill, look.ink);
        let (width, line) = ui.edge(n);
        let width = width * scale;
        let radius = ui.corners(id);
        let backdrop = ui.backdrop(n);
        // The fill tints the picture then: a box of it would show where the
        // picture is see-through, at its cut corners.
        let tints = backdrop.is_some() && (n.texture_state_tint || ui.styles.look(n.look).tint);
        if width > 0.0 && fill.a >= 0.999 && !tints {
            self.gfx.ui_fill_rounded(n.rect, line, z, radius);
        } else if width > 0.0 {
            // A see-through fill would show a solid border under it.
            self.gfx.ui_ring(n.rect, line, z, radius, width);
        }
        let rect = n.rect.expand(-width);
        if !tints {
            self.gfx
                .ui_fill_rounded(rect, fill, z + 0.1, radius.map(|r| (r - width).max(0.0)));
        }
        if let Some(image) = backdrop {
            let mut tint = ui.picture_tint(n);
            if tints {
                tint = Color::rgba(tint.r * fill.r, tint.g * fill.g, tint.b * fill.b, tint.a * fill.a);
            }
            // The corners it is given, else what its image says of them.
            let slice = match n.paint.slice {
                0.0 => self.gfx.resized.look(image.texture).corners,
                slice => slice,
            };
            let straight = match xf.is_identity() {
                true => self.gfx.ui_list.clip(),
                // Its clip is where it is drawn, not where it is laid out.
                false => None,
            };
            self.retained_image(image, (rect, straight), slice, (scale, n.paint.tiled), tint, z + 0.2);
        }
        // Turned, it reaches past its own box.
        if !xf.is_turned() {
            let inner = xf.map_rect(n.rect).expand(edge_reach(ui, id, n) * xf.scale());
            self.gfx.ui_list.set_clip(Some(intersect(n.motion.shown_clip, inner)));
        }
        // Every node in the tree has a Taffy node.
        let Ok(layout) = ui.tree.layout(n.layout) else { return };
        // A control keeps what it draws at least three quarters of the theme's
        // spacing from its left and right edges.
        let framed = super::widget_look::framed(n.widget);
        let side = |padding: f32| {
            if framed {
                padding.max(ui.theme().spacing * super::widget_look::FRAMED_SIDE)
            } else {
                padding
            }
        };
        let inset = Vec2::new(
            side(layout.padding.left) + layout.border.left,
            layout.padding.top + layout.border.top,
        ) * scale;
        let content = Rect {
            min: n.rect.min + inset,
            max: n.rect.max
                - Vec2::new(
                    side(layout.padding.right) + layout.border.right,
                    layout.padding.bottom + layout.border.bottom,
                ) * scale,
        };
        let mut text_rect = content;
        self.draw_widget_parts(ui, id, content, &mut text_rect, ink, z);
        let font_size = n.paint.font_size * scale;
        // A text input shows an IME composition at its caret.
        let is_input = n.widget == crate::ui::UiWidget::TextInput;
        let mut shown = std::mem::take(&mut self.ui_state.shown_scratch);
        let at = is_input.then(|| n.shown_text(&mut shown));
        let placeholder = n.shown_placeholder();
        let ink = match placeholder {
            Some(_) => ink.with_alpha(ink.a * PLACEHOLDER_INK),
            None => ink,
        };
        let text: &str = if let Some(words) = placeholder {
            words
        } else if is_input {
            &shown
        } else if let Some(words) = ui.listening_text(id) {
            // A key-binding field listening for a key.
            words
        } else {
            &n.text
        };
        let mut params = TextParams {
            font: n.paint.font,
            size: font_size,
            color: ink,
            z: z + 0.7,
            italic: n.italic && n.rich().is_none(),
            ..text_edges(ui, id, n)
        };
        // A text field keeps its text at its left edge, where its caret
        // and selection are measured from; labels and buttons align
        // right-to-left paragraphs from the right.
        let directional = !is_input;
        let flags = (n.paint.wrap, directional);
        let plain_label = n.widget == UiWidget::Label && n.rich().is_none();
        let center_label = plain_label && n.label_vertical_center;
        // A control's text sits in the middle of its height, plain or rich;
        // so does a label's that asks for it.
        let centred = framed || (n.widget == UiWidget::Label && n.label_vertical_center);
        // Slanted plain text leaves room at the end of each line for the
        // lean of its last letter, as it was measured (rich text adds it
        // run by run).
        let slanted = n.italic && n.rich().is_none();
        let lean = if slanted {
            super::rich::italic_lean(font_size, self.gfx.text.italic_slant())
        } else {
            0.0
        };
        let fit = n.label_fit.filter(|_| plain_label).map(|min_size| LabelFit {
            min_size: min_size * scale,
            room: (text_rect.size() - Vec2::new(lean, 0.0)).max(Vec2::ZERO),
        });
        // The text keeps its glyphs from its last drawing while what they
        // are laid out from holds: only where they go (snapped to physical
        // pixels again), their depth, clip and color change. A node that
        // moves (scrolled, or a sibling resized), animates or changes
        // colors pushes them again without laying its text out. A focused
        // text field measures its caret and selection each time it is
        // drawn.
        let focused = at.is_some() && ui.typed_into() == Some(id);
        let width = text_rect.size().x - lean;
        // Text is aligned in its width as it is placed, and wrapped text
        // keeps the range of widths that break its lines the same way: a
        // node that moves (its width changing in its last bits) or whose
        // width changes a little keeps its layout.
        let glyph_key = (!cache.off && !focused).then(|| GlyphKey {
            font: n.paint.font,
            size: font_size,
            wrap: n.paint.wrap,
            directional,
            align: n.paint.align,
            centred,
            fit,
            italic: n.italic,
            rich: n.rich.as_deref().map(|r| r.parsed),
            // Which shapes its letters have under them, and how wide.
            edges: [
                params.outline.width,
                params.shadow.blur,
                f32::from(u8::from(params.shadow.color.a > 0.0)),
                f32::from(u8::from(params.halo)),
            ],
        });
        // The width as its wrapping compares widths: rich text's in window
        // pixels, plain text's in physical pixels.
        let room = if n.rich().is_some() {
            width.max(0.0)
        } else {
            width * self.gfx.scale_factor
        };
        let kept = glyph_key
            .as_ref()
            .and_then(|key| cache.of(id)?.glyphs_for(cache.epoch, key, text, room));
        let mut fresh = std::mem::take(&mut self.ui_state.glyphs);
        if kept.is_none() {
            fresh.clear();
            match n.rich() {
                Some(rich) => self.lay_out_rich(rich, (&n.paint, n.italic), params, width, scale, &mut fresh),
                None => {
                    if let Some(fit) = fit {
                        params.size = self.fitted_label_size(text, params, fit, n.paint.wrap);
                        fresh.fitted_size = Some(params.size);
                    }
                    self.lay_out_plain(text, width, params, flags, &mut fresh);
                }
            }
        }
        let glyphs = kept.unwrap_or(&fresh);
        // Text too wide for a grid's narrow cell gets the room back that is
        // kept free at its sides: "10" is read whole beside "9".
        let mut width = width;
        if !n.paint.wrap && n.rich().is_none() && ui.is_grid_cell(n) {
            let widest = glyphs.lines.iter().fold(0.0f32, |w, line| w.max(line.size.x));
            let kept_free = (side(layout.padding.left) - layout.padding.left)
                .min(side(layout.padding.right) - layout.padding.right);
            let more = ((widest - width) * 0.5).clamp(0.0, kept_free.max(0.0) * scale);
            text_rect.min.x -= more;
            text_rect.max.x += more;
            width += 2.0 * more;
        }
        if let Some(rich) = n.rich() {
            let rect = glyphs.rich_rect(text_rect, centred, n.label_vertical_center);
            let paint = crate::ui::UiPaint { color: ink, ..n.paint };
            self.push_rich(rich, (&paint, n.italic), glyphs, rect, scale, params);
        } else {
            params.size = glyphs.fitted_size.unwrap_or(font_size);
            let mut origin = glyphs.origin(text_rect, centred, center_label);
            origin.x -= n.text_scroll * scale;
            if let Some(at) = at.filter(|_| focused) {
                self.draw_text_field_marks(n, &shown, at, origin, (scale, z));
            }
            self.push_plain(glyphs, origin, width, params, n.paint.align);
        }
        if kept.is_none()
            && let Some(key) = glyph_key
        {
            fresh.epoch = cache.epoch;
            fresh.key = Some(key);
            fresh.text.clear();
            fresh.text.push_str(text);
            fresh.fresh = true;
        }
        self.ui_state.glyphs = fresh;
        self.ui_state.shown_scratch = shown;
        self.draw_scroll_thumb(n, scale, z);
        if !xf.is_identity() {
            self.gfx
                .ui_list
                .map_from(sprites, xf.axes.to_cols_array_2d(), xf.shift.into(), xf.opacity);
        }
    }

    /// A focused text field's selection, IME underlines and caret, with
    /// its text scrolled (`origin` moved left) to keep the caret in view.
    fn draw_text_field_marks(
        &mut self,
        n: &Node,
        text: &str,
        at: super::retained_ime::Shown,
        origin: Vec2,
        (scale, z): (f32, f32),
    ) {
        let font_size = n.paint.font_size * scale;
        // The selection, or the preedit's underline: one span or
        // several where it crosses a change of direction.
        let mut spans = std::mem::take(&mut self.gfx.selection_scratch);
        if at.preedit.is_empty() {
            self.gfx.selection_spans(
                text,
                n.paint.font,
                font_size,
                n.anchor.min(n.caret),
                n.anchor.max(n.caret),
                &mut spans,
            );
            for &[a, b] in &spans {
                if a != b {
                    self.gfx.ui_fill(
                        Rect::new(origin.x + a, origin.y, b - a, font_size),
                        n.paint.hover,
                        z + 0.6,
                    );
                }
            }
        } else {
            let thin = scale.max(1.0);
            let mut underline = |gfx: &mut crate::gfx::Graphics, lo: usize, hi: usize, thick: f32| {
                gfx.selection_spans(text, n.paint.font, font_size, lo, hi, &mut spans);
                for &[a, b] in &spans {
                    if a != b {
                        gfx.ui_fill(
                            Rect::new(origin.x + a, origin.y + font_size - thick, b - a, thick),
                            n.paint.color,
                            z + 0.75,
                        );
                    }
                }
            };
            underline(&mut self.gfx, at.preedit.start, at.preedit.end, thin);
            // The part the IME is converting, underlined thicker.
            if let Some((a, b)) = n.preedit_cursor.filter(|(a, b)| a != b) {
                let start = at.preedit.start;
                underline(&mut self.gfx, start + a, start + b, 2.0 * thin);
            }
        }
        self.gfx.selection_scratch = spans;
        if let Some(caret_at) = at.caret {
            let caret = self.gfx.text_caret(text, n.paint.font, font_size, caret_at);
            self.gfx.ui_fill(
                Rect::new(origin.x + caret, origin.y, scale, font_size),
                n.paint.color,
                z + 0.8,
            );
        }
    }

    /// The thumb of a scroll area or a long pop-up, when it has something to
    /// scroll.
    fn draw_scroll_thumb(&mut self, n: &Node, scale: f32, z: f32) {
        if super::widgets::scrolls(n.widget) && n.max_scroll.y > 0.0 {
            let h = n.rect.size().y;
            let thumb = (h * h / (h + n.max_scroll.y * scale)).max(20.0 * scale).min(h);
            let y = n.rect.min.y + (h - thumb) * n.scroll.y / n.max_scroll.y;
            let ink = n.paint.color;
            self.gfx.ui_fill_rounded(
                Rect::new(
                    n.rect.max.x - 8.0 * scale,
                    y + 2.0 * scale,
                    5.0 * scale,
                    thumb - 4.0 * scale,
                ),
                ink.with_alpha(ink.a * 0.4),
                z + 0.9,
                2.5 * scale,
            );
        }
    }

    fn fitted_label_size(&mut self, text: &str, params: TextParams, fit: LabelFit, wrap: bool) -> f32 {
        let pixels = self.gfx.scale_factor;
        let mut fits = |size| {
            let mut room = crate::text::WrapRoom::new(fit.room.x * pixels);
            let mut height = 0.0;
            for paragraph in text.split('\n') {
                let mut rest = paragraph;
                loop {
                    let end = if wrap {
                        wrap_end(&mut self.gfx.text, rest, params.font, size * pixels, &mut room)
                    } else {
                        rest.len()
                    };
                    let bounds = self.gfx.measure_text_ex(&rest[..end], params.font, size);
                    height += bounds.y;
                    if bounds.x > fit.room.x || height > fit.room.y {
                        return false;
                    }
                    if end == rest.len() {
                        break;
                    }
                    rest = rest[end..].trim_start();
                }
            }
            true
        };
        let mut upper = params.size;
        let mut lower = fit.min_size.min(upper);
        if upper <= lower || fits(upper) {
            return upper;
        }
        if !fits(lower) {
            return lower;
        }
        // Subpixel precision is enough because glyphs snap to physical pixels.
        for _ in 0..10 {
            let middle = lower + (upper - lower) * 0.5;
            if fits(middle) {
                lower = middle;
            } else {
                upper = middle;
            }
        }
        lower
    }

    /// Lays plain `text` out into `out` (emptied) in lines `width` wide:
    /// each line's size, direction and glyphs, for
    /// [`push_plain`](Self::push_plain) to draw from wherever it goes, and
    /// the widths that wrap it the same way.
    fn lay_out_plain(
        &mut self,
        text: &str,
        width: f32,
        params: TextParams,
        (wrap, directional): (bool, bool),
        out: &mut Glyphs,
    ) {
        // Measured at the drawn size, in physical pixels.
        let pixels = self.gfx.scale_factor;
        let mut room = crate::text::WrapRoom::new(width * pixels);
        for paragraph in text.split('\n') {
            let reads_rtl = crate::text::Text::is_rtl(paragraph);
            let rtl = directional && reads_rtl;
            let mut rest = paragraph;
            loop {
                let end = if wrap {
                    wrap_end(&mut self.gfx.text, rest, params.font, params.size * pixels, &mut room)
                } else {
                    rest.len()
                };
                let line = &rest[..end];
                let start = out.quads.len() as u32;
                self.gfx.text.set_direction(line, reads_rtl);
                let size = self.gfx.lay_out_glyphs(line, params, &mut out.quads);
                self.gfx.text.any_direction();
                out.lines.push(Line {
                    size,
                    rtl,
                    glyphs: [start, out.quads.len() as u32],
                });
                if end == rest.len() {
                    break;
                }
                rest = rest[end..].trim_start();
            }
        }
        out.room = room;
    }

    /// Draws plain text laid out in `glyphs`, its first line's top at
    /// `origin`, its lines aligned in `width`.
    fn push_plain(&mut self, glyphs: &Glyphs, origin: Vec2, width: f32, params: TextParams, align: TextAlign) {
        for part in TextPart::BOTH {
            let mut y = origin.y;
            for line in &glyphs.lines {
                let w = line.size.x;
                // Start and End follow the paragraph's direction: a
                // right-to-left paragraph starts at the right.
                let x = origin.x
                    + match (align, line.rtl) {
                        (TextAlign::Start, false) | (TextAlign::End, true) => 0.0,
                        (TextAlign::Center, _) => (width - w) * 0.5,
                        (TextAlign::End, false) | (TextAlign::Start, true) => width - w,
                    };
                self.gfx
                    .push_glyphs(glyphs.run(line.glyphs), Vec2::new(x, y), params, part);
                y += line.size.y;
            }
        }
    }

    /// Lays a rich node's text ([`crate::ui::Ui::set_rich`]) out into
    /// `out` (emptied), wrapped (if it wraps) in a box `width` wide: its
    /// runs and images, each run's glyphs, for [`push_rich`](Self::push_rich)
    /// to draw. Its lines start at the box's left edge: they are aligned
    /// where they are placed.
    fn lay_out_rich(
        &mut self,
        rich: &super::rich::RichText,
        (paint, italic): (&crate::ui::UiPaint, bool),
        params: TextParams,
        width: f32,
        scale: f32,
        out: &mut Glyphs,
    ) {
        let base = rich_base(paint, italic, scale, self.gfx.scale_factor);
        let align = super::rich::Align {
            align: paint.align,
            width: None,
            directional: true,
        };
        let wrap = paint.wrap.then_some(width);
        let mut layout = std::mem::take(&mut self.ui_state.rich_layout);
        out.rich_height = rich.layout(base, wrap, align, &mut self.gfx.text, &mut layout).y;
        for item in &layout.items {
            let span = &rich.spans[item.span as usize];
            let start = out.quads.len() as u32;
            let run = &rich.text[item.start as usize..item.end as usize];
            if span.image.is_none() && !run.is_empty() && !self.gfx.headless {
                let (font, size) = rich.font_size(span, base);
                let run_params = TextParams {
                    font,
                    size,
                    italic: rich.slanted(span, base),
                    ..params
                };
                self.gfx.text.set_direction(run, span.level % 2 == 1);
                self.gfx.lay_out_glyphs(run, run_params, &mut out.quads);
                self.gfx.text.any_direction();
            }
            out.items.push((*item, [start, out.quads.len() as u32]));
        }
        out.room = layout.room;
        self.ui_state.rich_layout = layout;
    }

    /// Draws a rich node's text laid out in `glyphs` in `rect`, its lines
    /// aligned in its width: each run in its color (`paint`'s where it has
    /// none), its images, underlines.
    fn push_rich(
        &mut self,
        rich: &super::rich::RichText,
        (paint, italic): (&crate::ui::UiPaint, bool),
        glyphs: &Glyphs,
        rect: Rect,
        scale: f32,
        text: TextParams,
    ) {
        use super::rich::bold_offset;
        let z = text.z;
        let base = rich_base(paint, italic, scale, self.gfx.scale_factor);
        for (part, &(item, run)) in TextPart::BOTH
            .into_iter()
            .flat_map(|p| glyphs.items.iter().map(move |i| (p, i)))
        {
            let span = &rich.spans[item.span as usize];
            let (font, size) = rich.font_size(span, base);
            let color = span.style.color.unwrap_or(paint.color);
            let at = rect.min + Vec2::new(item.at.x + item.line_x(rect.size().x), item.at.y);
            if part == TextPart::Under && (span.image.is_some() || !text.has_edges()) {
                continue;
            }
            if let Some(image) = span.image {
                // Images keep their own colors, and their edges go on
                // physical pixels like the text around them.
                let size = Vec2::new(item.width, item.image_height);
                let on_pixels = Rect {
                    min: self.gfx.snap_to_pixels(at),
                    max: self.gfx.snap_to_pixels(at + size),
                };
                self.retained_image(image.into(), (on_pixels, None), 0.0, (scale, false), Color::WHITE, z);
            } else {
                let params = TextParams {
                    font,
                    size,
                    color,
                    ..text
                };
                let at = Vec2::new(
                    at.x,
                    self.rich_run_top(rect.min.y + item.baseline, item.baseline - item.at.y),
                );
                let quads = glyphs.run(run);
                self.gfx.push_glyphs(quads, at, params, part);
                if span.style.bold {
                    self.gfx
                        .push_glyphs(quads, at + Vec2::new(bold_offset(size), 0.0), params, part);
                }
            }
            if span.style.underline && part == TextPart::Letters {
                let thick = (size / 16.0).max(1.0);
                let y = rect.min.y + item.baseline + thick;
                self.gfx.ui_fill(Rect::new(at.x, y, item.width, thick), color, z);
            }
        }
    }
    /// The top, in window pixels, to draw a rich text run from so that its
    /// glyphs sit on `baseline` rounded to a physical pixel. `ascent` is
    /// the run's, in window pixels. Glyphs are placed `ascent` rounded to
    /// whole physical pixels below their run's top, which
    /// [`draw_text_ex`](crate::gfx::Graphics::draw_text_ex) snaps; snapping
    /// each run's top on its own would round runs of different fonts and
    /// sizes onto baselines a pixel apart.
    fn rich_run_top(&self, baseline: f32, ascent: f32) -> f32 {
        let pixels = self.gfx.scale_factor;
        ((baseline * pixels).round() - (ascent * pixels).round()) / pixels
    }
    /// Draws `image` over `rect` (of which only `seen` can be seen), cut by a border of `slice` of its pixels
    /// that is drawn `scale` times as wide; `tiled`: what is between the
    /// borders repeats instead of being stretched.
    fn retained_image(
        &mut self,
        image: crate::ui::UiImage,
        (rect, seen): (Rect, Option<Rect>),
        slice: f32,
        (scale, tiled): (f32, bool),
        color: Color,
        z: f32,
    ) {
        use crate::sprite_slice::{may_repeat, pieces};
        let texture = image.texture;
        let whole = self.gfx.texture_size(texture);
        let part = image.region.unwrap_or(Rect {
            min: Vec2::ZERO,
            max: whole,
        });
        let source = part.size();
        let size = rect.size();
        // Between the pixels of a part and those around it there is a mix of
        // both: it is drawn from half a pixel inside, unless each of its
        // pixels is one of the screen.
        let exact = seen.is_some() && (size * self.gfx.scale_factor - source).abs().max_element() < 0.01;
        let inset = if image.region.is_some() && !exact {
            source.min(Vec2::ONE) * 0.5
        } else {
            Vec2::ZERO
        };
        let (from, to) = (part.min + inset, part.max - inset);
        // Repeats outside the clip aren't drawn.
        let seen = intersect(seen.unwrap_or(rect), rect);
        let (lo, hi) = (seen.min - rect.min, seen.max - rect.min);
        let tiled = tiled && may_repeat((source - Vec2::splat(2.0 * slice)) * scale, size, lo, hi);
        let color = color.to_rgba8();
        let list = &mut self.gfx.ui_list;
        pieces(size.y, source.y, [slice; 2], scale, tiled, [lo.y, hi.y], |y| {
            pieces(size.x, source.x, [slice; 2], scale, tiled, [lo.x, hi.x], |x| {
                let at = rect.min + Vec2::new(x.from, y.from);
                let end = rect.min + Vec2::new(x.to, y.to);
                let first = (part.min + Vec2::new(x.at, y.at)).max(from);
                let last = (part.min + Vec2::new(x.at + x.len, y.at + y.len)).min(to);
                let uv = uv_region((first / whole).into(), ((last - first).max(Vec2::ZERO) / whole).into());
                let quad = SpriteInstance::new(at.into(), (end - at).into(), [0.0, 0.0], 0.0, color);
                list.push(texture.id, z, quad.with_uv(uv));
            });
        });
    }
}

/// How a rich node's text is measured: in its paint's font and size
/// (`italic`: the whole node is), at the UI's `scale`, in physical pixels
/// (`pixels` per window pixel).
fn rich_base(paint: &crate::ui::UiPaint, italic: bool, scale: f32, pixels: f32) -> super::rich::Base {
    super::rich::Base {
        font: paint.font,
        size: paint.font_size,
        scale,
        fonts: true,
        pixels,
        italic,
    }
}

/// The outline, shadow and halo of node `id`'s text, in window pixels. The
/// halo is for text straight on the game's picture: a node drawn on its own
/// fill or on a panel has none.
fn text_edges(ui: &crate::ui::Ui, id: UiId, n: &Node) -> TextParams {
    let (scale, paint) = (ui.scale(), &n.paint);
    TextParams {
        outline: crate::text::TextOutline {
            width: paint.text_outline.width * scale,
            ..paint.text_outline
        },
        shadow: crate::text::TextShadow {
            offset: paint.text_shadow.offset * scale,
            blur: paint.text_shadow.blur * scale,
            ..paint.text_shadow
        },
        halo: paint.text_halo && !n.text.is_empty() && !on_fill(ui, id),
        size: paint.font_size * scale,
        ..Default::default()
    }
}

/// Whether node `id` or one it is in covers the game's picture behind it.
fn on_fill(ui: &crate::ui::Ui, id: UiId) -> bool {
    let mut at = Some(id);
    while let Some(id) = at {
        if let Some(n) = ui.node(id)
            && ((n.paint.background.a >= 0.5 && !ui.clear_hud_backdrop(n))
                || (ui.backdrop(n).is_some() && ui.picture_tint(n).a >= 0.5))
        {
            return true;
        }
        at = ui.parent(id);
    }
    false
}

/// How far node `id`'s text may draw past its box: its letters' edges. A
/// text field's scrolled text stays inside.
fn edge_reach(ui: &crate::ui::Ui, id: UiId, n: &Node) -> f32 {
    if n.text.is_empty() || n.widget == UiWidget::TextInput {
        return 0.0;
    }
    text_edges(ui, id, n).edge_reach()
}

/// The depth of the `order`th visible node: each one 4 above the last, room
/// for its parts in between.
pub(super) fn node_z(order: usize) -> f32 {
    100.0 + order as f32 * 4.0
}

/// What every node's drawing depends on: when it changes, every node is
/// drawn again.
#[derive(Clone, Copy, PartialEq)]
struct FrameKey {
    /// The size of what it is drawn into (a modal's dim overlay covers it).
    viewport: Vec2,
    scale: f32,
    /// Physical pixels per window pixel: text and edges snap to them.
    pixels: f32,
    /// Corner radii, spacing, the accent of chosen items.
    theme: crate::ui::UiTheme,
    /// The fonts and how text is shaped ([`crate::text::Text::revision`]).
    fonts: u64,
    /// Glyphs move in the atlas when it is emptied.
    atlas: u64,
    /// Headless, text draws no glyphs.
    headless: bool,
    /// The sizes of the images ([`crate::texture::Resized::changes`]).
    images: u64,
}

/// What one node's drawing depends on besides its text and the
/// [`FrameKey`]: when any of it changes, the node is drawn again.
///
/// Its place among the visible nodes is not part of it: kept sprites move
/// to the depth it has now.
#[derive(Clone, Copy, PartialEq)]
pub(super) struct DrawKey {
    rect: Rect,
    clip: Rect,
    /// Where its animation draws it, and how opaque.
    xf: super::anim::Xf,
    /// A modal screen's root draws the dim overlay under it.
    modal: bool,
    /// The fill its state (and a state transition) gives it now.
    look: Option<super::anim::StateLook>,
    /// What it marks is fainter when it can't be used, at once.
    enabled: bool,
    /// Its edge and its picture, as its style has them in its state.
    edge: (f32, Color),
    backdrop: Option<crate::ui::UiImage>,
    focused: bool,
    capturing: bool,
    paint: crate::ui::UiPaint,
    picture_tint: Color,
    /// Its text gets a halo: it stands straight on the game's picture.
    halo: bool,
    texture_state_tint: bool,
    label_fit: Option<f32>,
    label_vertical_center: bool,
    italic: bool,
    widget: UiWidget,
    /// Its padding and border, from the layout: where its content sits.
    edges: [f32; 8],
    value: f32,
    scroll: Vec2,
    max_scroll: Vec2,
    /// A text field's caret, selection and composition.
    caret: usize,
    anchor: usize,
    text_scroll: f32,
    preedit_cursor: Option<(usize, usize)>,
    /// The revision a rich node's markup was parsed with.
    rich: Option<u64>,
    /// What a chart or a column header draws besides its text and paint
    /// ([`crate::ui::Ui::drawn_content`]).
    content: u64,
    /// It shows its placeholder, not its text.
    placeholder: bool,
}

impl DrawKey {
    fn of(ui: &crate::ui::Ui, n: &Node) -> Self {
        let id = n.id;
        let edges = ui.tree.layout(n.layout).map_or([0.0; 8], |l| {
            let (p, b) = (l.padding, l.border);
            [p.left, p.right, p.top, p.bottom, b.left, b.right, b.top, b.bottom]
        });
        Self {
            rect: n.rect,
            clip: n.motion.shown_clip,
            xf: n.motion.xf,
            modal: ui.modal_root(id) || ui.exiting_modal(id),
            look: ui.shown_look(id),
            enabled: ui.looks_enabled(n),
            edge: ui.edge(n),
            backdrop: ui.backdrop(n),
            focused: ui.looks_focused(id),
            capturing: ui.is_capturing(id),
            paint: n.paint,
            picture_tint: ui.picture_tint(n),
            halo: text_edges(ui, id, n).halo,
            texture_state_tint: n.texture_state_tint || ui.styles.look(n.look).tint,
            label_fit: n.label_fit,
            label_vertical_center: n.label_vertical_center,
            italic: n.italic,
            widget: n.widget,
            edges,
            value: n.value,
            scroll: n.scroll,
            max_scroll: n.max_scroll,
            caret: n.caret,
            anchor: n.anchor,
            text_scroll: n.text_scroll,
            preedit_cursor: n.preedit_cursor,
            rich: n.rich.as_deref().map(|r| r.parsed),
            content: ui.drawn_content(n),
            placeholder: n.shown_placeholder().is_some(),
        }
    }
}

/// How much of its text's color a text field's placeholder has.
const PLACEHOLDER_INK: f32 = 0.55;

/// The text node `n` shows now, into `out`: a text field's with its IME
/// composition, a listening key-binding field's prompt, or its own.
fn shown_text(ui: &crate::ui::Ui, n: &Node, out: &mut String) {
    if let Some(words) = n.shown_placeholder() {
        out.clear();
        out.push_str(words);
    } else if n.widget == UiWidget::TextInput {
        n.shown_text(out);
    } else {
        out.clear();
        out.push_str(ui.listening_text(n.id).unwrap_or(&n.text));
    }
}

/// The sprites a node pushed the last time it was drawn, and what it was
/// drawn from.
#[derive(Default)]
pub(super) struct Drawn {
    /// The [`DrawCache`] epoch it was drawn in; 0: never drawn.
    epoch: u64,
    key: Option<DrawKey>,
    text: String,
    /// The depth it was drawn at ([`node_z`]).
    z: f32,
    sprites: Vec<crate::render::batch::Recorded>,
    /// Its text as laid out then, for drawing it again around it.
    glyphs: Glyphs,
    /// Its wrapped text as laid out before at other widths, the oldest
    /// first: a label whose width goes back and forth keeps a layout for
    /// each of a few widths.
    older: Vec<Glyphs>,
}

impl Drawn {
    /// Whether its sprites are what drawing it from `key` and `text` would
    /// push (at the depth it was drawn at).
    fn is_for(&self, epoch: u64, key: &DrawKey, text: &str) -> bool {
        self.epoch == epoch && self.key.as_ref() == Some(key) && self.text == text
    }

    /// Its text laid out from `key` and `text`, wrapped in `room`, if it
    /// keeps that layout.
    fn glyphs_for(&self, epoch: u64, key: &GlyphKey, text: &str, room: f32) -> Option<&Glyphs> {
        std::iter::once(&self.glyphs)
            .chain(&self.older)
            .find(|g| g.is_for(epoch, key, text, room))
    }

    /// Keeps `fresh`, its text just laid out, for its next drawings. The
    /// layout it had stays among a few older ones if it is the same text
    /// wrapped at another width; `fresh` gets memory to reuse.
    fn keep_glyphs(&mut self, fresh: &mut Glyphs) {
        std::mem::swap(&mut self.glyphs, fresh);
        self.glyphs.fresh = false;
        let new = &self.glyphs;
        self.older.retain(|g| g.wraps_like(new));
        if fresh.wraps_like(new) {
            let spare = if self.older.len() + 1 >= GLYPH_LAYOUTS {
                self.older.remove(0)
            } else {
                Glyphs::default()
            };
            self.older.push(std::mem::replace(fresh, spare));
        }
    }

    /// Remembers what the sprites just recorded were drawn from.
    fn keep(&mut self, epoch: u64, key: DrawKey, text: &str, z: f32) {
        self.epoch = epoch;
        self.key = Some(key);
        self.z = z;
        if self.text != text {
            self.text.clear();
            self.text.push_str(text);
        }
    }
}

/// How many layouts of a node's wrapped text at different widths it
/// keeps: the last one and two before it.
const GLYPH_LAYOUTS: usize = 3;

#[derive(Clone, Copy, PartialEq)]
struct LabelFit {
    min_size: f32,
    room: Vec2,
}

/// What a node's text is laid out from, besides the text itself, the
/// [`FrameKey`] and the width wrapped text wraps in ([`Glyphs::room`]).
/// Where the node is is not part of it, nor its color or where its
/// animation draws it: the glyphs kept are placed, aligned in its width,
/// snapped to physical pixels and tinted again each time the node is
/// drawn.
#[derive(Clone, Copy, PartialEq)]
struct GlyphKey {
    font: crate::text::Font,
    /// The font size times the UI's scale.
    size: f32,
    wrap: bool,
    /// Right-to-left paragraphs start at the right.
    directional: bool,
    align: TextAlign,
    /// Centred in the height of a control.
    centred: bool,
    fit: Option<LabelFit>,
    /// Drawn slanted ([`crate::ui::Ui::set_italic`]).
    italic: bool,
    /// The revision a rich node's markup was parsed with.
    rich: Option<u64>,
    /// The outline's width, the shadow's blur, and whether it has a shadow
    /// and a halo.
    edges: [f32; 4],
}

/// One line of a node's plain text, laid out.
#[derive(Clone, Copy)]
struct Line {
    /// Its size in window pixels, as [`crate::gfx::Graphics::measure_text_ex`]
    /// gives it.
    size: Vec2,
    /// It is in a right-to-left paragraph of a directional node.
    rtl: bool,
    /// Its glyphs in [`Glyphs::quads`].
    glyphs: [u32; 2],
}

/// A node's text as last laid out: its glyphs, with plain text's lines or
/// rich text's runs and images, kept until what they are laid out from
/// changes ([`GlyphKey`]). A node drawn again for anything else (it moved,
/// its fill, its colors, its opacity, scale or offset, its depth) places
/// these again instead of laying its text out.
#[derive(Default)]
pub(crate) struct Glyphs {
    /// The [`DrawCache`] epoch they were laid out in; 0: never.
    epoch: u64,
    key: Option<GlyphKey>,
    text: String,
    /// Every glyph of every line or run.
    quads: Vec<crate::gfx::GlyphQuad>,
    /// Plain text: its lines, top to bottom.
    lines: Vec<Line>,
    fitted_size: Option<f32>,
    /// Rich text: its runs and images as placed in its box, and each one's
    /// glyphs in `quads`.
    items: Vec<(super::rich::Item, [u32; 2])>,
    /// Rich text: the height of its lines.
    rich_height: f32,
    /// The width wrapped text was wrapped in, and the range of widths
    /// that wrap it the same way: rich text's in window pixels, plain
    /// text's in physical pixels. Text that doesn't wrap holds for any.
    room: crate::text::WrapRoom,
    /// The engine's scratch copy was just laid out, for the node drawn now.
    fresh: bool,
}

impl Glyphs {
    /// Whether they are what laying out `text` from `key`, wrapped in
    /// `room` (in [`room`](Self::room)'s units), would give.
    fn is_for(&self, epoch: u64, key: &GlyphKey, text: &str, room: f32) -> bool {
        self.epoch == epoch && self.key.as_ref() == Some(key) && self.room.holds(room) && self.text == text
    }

    /// Whether `other` is a layout of the same wrapped text from the same
    /// key, at another width.
    fn wraps_like(&self, other: &Glyphs) -> bool {
        self.key.is_some_and(|key| key.wrap)
            && self.epoch == other.epoch
            && self.key == other.key
            && self.text == other.text
    }

    /// Empties them for a new layout, keeping their memory.
    fn clear(&mut self) {
        self.epoch = 0;
        self.key = None;
        self.quads.clear();
        self.lines.clear();
        self.fitted_size = None;
        self.items.clear();
        self.rich_height = 0.0;
        self.room = crate::text::WrapRoom::default();
        self.fresh = false;
    }

    /// The glyphs of one line or run.
    fn run(&self, [start, end]: [u32; 2]) -> &[crate::gfx::GlyphQuad] {
        &self.quads[start as usize..end as usize]
    }

    /// Where plain text laid out for `rect` starts: its top left corner,
    /// or for `centred` text (a control's) lower, to sit in the middle of
    /// its height.
    fn origin(&self, rect: Rect, centred: bool, center_overflow: bool) -> Vec2 {
        let mut origin = rect.min;
        if centred {
            let mut y = origin.y;
            for line in &self.lines {
                y += line.size.y;
            }
            let height = y - origin.y;
            if center_overflow || height < rect.size().y {
                origin.y = rect.center().y - height * 0.5;
            }
        }
        origin
    }
}

impl Glyphs {
    /// The box rich text laid out for `rect` is placed in: `rect`, or for
    /// `centred` text (a control's) moved down to sit in the middle of its
    /// height, as [`origin`](Self::origin) places plain text.
    fn rich_rect(&self, rect: Rect, centred: bool, center_overflow: bool) -> Rect {
        let height = self.rich_height;
        if centred && (center_overflow || height < rect.size().y) {
            let top = rect.center().y - height * 0.5;
            Rect {
                min: Vec2::new(rect.min.x, top),
                max: Vec2::new(rect.max.x, top + height),
            }
        } else {
            rect
        }
    }
}

/// What the kept drawings were drawn for, and how many nodes were drawn.
#[derive(Default)]
pub(super) struct DrawCache {
    frame: Option<FrameKey>,
    /// Moves on when `frame` changes: drawings of an older epoch are stale.
    epoch: u64,
    /// Nodes drawn, not taken from what they drew before.
    redraws: u64,
    /// What the whole tree was last drawn from, when nothing in it moves by
    /// itself: its stamp, the epoch and the render layers.
    whole_for: Option<(super::still::Stamp, u64, u32)>,
    /// What it pushed then, once it was drawn from the same twice.
    whole: crate::render::batch::DrawList,
    copied: bool,
    /// Scratch for a node's shown text.
    text: String,
    /// Tests: every node is drawn again and nothing is kept.
    off: bool,
    /// The tooltip's text, laid out.
    overlays: super::widgets_draw::OverlayText,
    /// What the nodes drew last, each kept until what it is drawn from
    /// changes, by their slots: a new node in a slot starts anew.
    nodes: Vec<(UiId, Drawn)>,
}

impl DrawCache {
    /// The cache `ui` keeps between its drawings: put it back into
    /// [`Ui::drawing`](crate::ui::Ui) after them.
    fn lent_by(ui: &mut crate::ui::Ui) -> Box<Self> {
        let kept = ui.drawing.take().and_then(|kept| kept.downcast().ok());
        kept.unwrap_or_default()
    }

    /// What node `id` drew last.
    fn of(&self, id: UiId) -> Option<&Drawn> {
        let (of, drawn) = self.nodes.get(id.slot())?;
        (*of == id).then_some(drawn)
    }

    fn of_mut(&mut self, id: UiId) -> &mut Drawn {
        let slot = id.slot();
        if slot >= self.nodes.len() {
            self.nodes.resize_with(slot + 1, || (id, Drawn::default()));
        }
        let (of, drawn) = &mut self.nodes[slot];
        if *of != id {
            (*of, *drawn) = (id, Drawn::default());
        }
        drawn
    }

    /// Tests: every node on screen would be drawn from what its kept drawing
    /// was drawn from.
    fn check(&mut self, ui: &crate::ui::Ui) {
        if !super::still::CHECKED {
            return;
        }
        let mut text = std::mem::take(&mut self.text);
        for &id in &ui.visible {
            let Some(n) = ui.node(id).filter(|n| !clipped_away(ui, id, n)) else {
                continue;
            };
            shown_text(ui, n, &mut text);
            let key = DrawKey::of(ui, n);
            let kept = self.of(id).is_some_and(|d| d.is_for(self.epoch, &key, &text));
            assert!(kept, "ponko: a node of a still UI is to be drawn again");
        }
        self.text = text;
    }
}

/// How many times a node of `ui` was drawn rather than repeated from its last
/// frame: a still screen adds none.
#[cfg(any(test, feature = "bench-internals"))]
pub(super) fn node_redraws(ui: &crate::ui::Ui) -> u64 {
    let cache = ui.drawing.as_ref().and_then(|kept| kept.downcast_ref::<DrawCache>());
    cache.map_or(0, |cache| cache.redraws)
}

/// The cache of `ui`, to look into and to turn off.
#[cfg(test)]
fn draw_cache(ui: &mut crate::ui::Ui) -> &mut DrawCache {
    let kept = ui.drawing.get_or_insert_with(|| Box::<DrawCache>::default());
    kept.downcast_mut().expect("nothing else is kept there")
}

/// The masks over node `id`: its own and its parents'.
fn masks_of(ui: &crate::ui::Ui, id: UiId, resized: &crate::texture::Resized) -> crate::render::masks::Chain {
    let mut chain = crate::render::masks::Chain::default();
    let mut at = Some(id);
    while let Some(n) = at.and_then(|id| ui.node(id)) {
        if let Some(mask) = n.paint.mask {
            let pose = n.motion.xf.pose(n.rect);
            let size = pose.size.unwrap_or_default();
            let over = Rect {
                min: pose.center - size * 0.5,
                max: pose.center + size * 0.5,
            };
            let (texture, shape) = crate::sprite_mask::ui_mask(resized.now(mask), over, pose.angle);
            chain = chain.with(texture, shape);
        }
        at = n.parent;
    }
    chain
}

/// Whether everything node `n` (`id`) draws is clipped away: its sprites
/// are cut by its clip on the screen (its fill and image) and by that clip
/// cut by its rectangle where its animation shows it (its parts and text),
/// so when those two don't overlap it shows nothing. A modal root also
/// darkens the whole window under it, unclipped.
fn clipped_away(ui: &crate::ui::Ui, id: UiId, n: &Node) -> bool {
    let shown = intersect(n.motion.shown_clip, n.motion.xf.map_rect(n.rect));
    let empty = shown.max.x <= shown.min.x || shown.max.y <= shown.min.y;
    empty && !ui.modal_root(id) && !ui.exiting_modal(id)
}

#[cfg(test)]
mod tests {
    use super::{Drawn, draw_cache, node_redraws};
    use crate::ctx::Ctx;
    use crate::prelude::*;
    use crate::render::batch::{Batch, SpriteInstance};
    use crate::texture::Texture;
    use crate::ui::{UiAxis, UiId, UiInput, UiLayout, UiScreenTransition, UiTheme, UiTransition, UiTween};

    const VIEW: Vec2 = Vec2::new(800.0, 600.0);
    /// A named change to the UI, giving the input of the frame that shows it.
    type Step = (&'static str, Box<dyn Fn(&mut Ctx) -> UiInput>);
    /// The glyph atlas's texture id (`stand_in_textures`).
    const GLYPHS: u32 = 1;

    fn ctx() -> Ctx {
        let mut ctx = Ctx::new(1.0 / 60.0, VIEW);
        // Texture ids for the glyph atlas and rectangles, as with a GPU, so
        // text pushes its glyphs.
        ctx.gfx.stand_in_textures();
        ctx
    }

    /// What the last drawing kept of node `id`.
    fn last_drawn(ctx: &Ctx, id: UiId) -> &Drawn {
        let cache = ctx
            .ui
            .drawing
            .as_ref()
            .and_then(|kept| kept.downcast_ref::<super::DrawCache>());
        cache.and_then(|cache| cache.of(id)).unwrap()
    }

    /// The UI's frame with `input`, then its drawing as a window draws it.
    /// Returns the nodes drawn rather than repeated, and what was drawn.
    fn frame(ctx: &mut Ctx, input: &UiInput) -> (u64, Vec<SpriteInstance>, Vec<Batch>) {
        ctx.ui.frame_with_text(VIEW, input, &mut ctx.gfx.text);
        let before = node_redraws(&ctx.ui);
        ctx.draw_retained_ui();
        let redrawn = node_redraws(&ctx.ui) - before;
        let (sprites, batches) = ctx.gfx.ui_list.finish();
        let drawn = (sprites.to_vec(), batches.to_vec());
        ctx.gfx.ui_list.clear();
        (redrawn, drawn.0, drawn.1)
    }

    /// [`frame`], then the same frame drawn again with every node drawn
    /// anew: what was kept must be exactly what drawing gives. Returns the
    /// nodes the first drawing drew rather than repeated.
    fn same_as_drawn_anew(ctx: &mut Ctx, input: &UiInput, what: &str) -> u64 {
        let (redrawn, kept, kept_batches) = frame(ctx, input);
        draw_cache(&mut ctx.ui).off = true;
        ctx.draw_retained_ui();
        draw_cache(&mut ctx.ui).off = false;
        let (fresh, fresh_batches) = ctx.gfx.ui_list.finish();
        assert_eq!(kept.len(), fresh.len(), "{what}: as many sprites");
        for (i, (a, b)) in kept.iter().zip(fresh).enumerate() {
            assert_eq!(a, b, "{what}: sprite {i}");
        }
        assert_eq!(kept_batches, fresh_batches, "{what}: the batches");
        ctx.gfx.ui_list.clear();
        redrawn
    }

    struct Hud {
        score: UiId,
        coins: UiId,
        play: UiId,
        menu: UiId,
    }

    /// A HUD of labels and a menu of buttons, drawn once.
    fn hud(ctx: &mut Ctx) -> Hud {
        let ui = &mut ctx.ui;
        let hud = ui.root().layout(UiLayout::fill().padding(8.0)).id();
        let bar = ui.panel(hud).layout(UiLayout::row(30.0).gap(8.0)).id();
        let score = ui.label(bar, "Score: 0").id();
        let coins = ui.label(bar, "Coins: 3").id();
        ui.show_hud(hud);
        let menu = ui.root().layout(UiLayout::centered(300.0, 200.0).gap(8.0)).id();
        let play = ui.button(menu, "Play").layout(UiLayout::row(40.0)).id();
        ui.button(menu, "Quit").layout(UiLayout::row(40.0));
        ui.push_modeless(menu);
        let (redrawn, ..) = frame(ctx, &UiInput::default());
        assert!(redrawn >= 6, "the first frame draws every node: {redrawn}");
        Hud {
            score,
            coins,
            play,
            menu,
        }
    }

    #[test]
    fn still_frames_draw_no_node_again() {
        let mut ctx = ctx();
        let h = hud(&mut ctx);
        let (_, first, batches) = frame(&mut ctx, &UiInput::default());
        assert!(
            batches.iter().any(|b| b.texture == GLYPHS),
            "text is drawn and kept too"
        );
        for _ in 0..10 {
            // A HUD system writing the text the label already shows.
            ctx.ui.set_text(h.score, "Score: 0");
            let (redrawn, drawn, _) = frame(&mut ctx, &UiInput::default());
            assert_eq!(redrawn, 0, "nothing changed");
            assert_eq!(drawn, first, "and the same is drawn");
        }
    }

    #[test]
    fn an_emptied_glyph_atlas_draws_every_node_again() {
        let mut ctx = ctx();
        hud(&mut ctx);
        assert_eq!(frame(&mut ctx, &UiInput::default()).0, 0);
        // Huge glyphs fill a page of an atlas in use for a while; the next
        // frame starts it over, and the glyphs kept would point at what is no
        // longer there.
        ctx.gfx.text.settle_atlas();
        let many: String = ('A'..='Z').chain('a'..='z').collect();
        ctx.gfx.text.layout(&many, crate::text::Font::DEFAULT, 400.0, true);
        assert!(ctx.gfx.text.begin_frame());
        let nodes = ctx.ui.visible.len() as u64;
        assert_eq!(
            same_as_drawn_anew(&mut ctx, &UiInput::default(), "atlas emptied"),
            nodes
        );
        assert_eq!(frame(&mut ctx, &UiInput::default()).0, 0);
    }

    #[test]
    fn a_changed_node_alone_is_drawn_again() {
        let mut ctx = ctx();
        // One frame a change: the next state's colour is there at once.
        ctx.ui.set_theme(UiTheme {
            transition: UiTransition::NONE,
            ..Default::default()
        });
        let h = hud(&mut ctx);
        frame(&mut ctx, &UiInput::default());
        // A fixed-size label: its text changes, nothing moves.
        ctx.ui.set_layout(h.coins, UiLayout::fixed(120.0, 30.0));
        frame(&mut ctx, &UiInput::default());
        ctx.ui.set_text(h.coins, "Coins: 4");
        assert_eq!(same_as_drawn_anew(&mut ctx, &UiInput::default(), "text"), 1);
        assert_eq!(frame(&mut ctx, &UiInput::default()).0, 0, "and kept again");
        let mut paint = ctx.ui.paint(h.coins).unwrap();
        paint.color = Color::YELLOW;
        ctx.ui.set_paint(h.coins, paint);
        assert_eq!(same_as_drawn_anew(&mut ctx, &UiInput::default(), "paint"), 1);
        // The pointer onto a button: that button's fill changes.
        let over = UiInput {
            pointer: ctx.ui.rect(h.play).unwrap().center(),
            ..Default::default()
        };
        assert_eq!(same_as_drawn_anew(&mut ctx, &over, "hover"), 1);
        assert_eq!(frame(&mut ctx, &over).0, 0, "resting on it");
        // A label that grows moves the ones after it in its row.
        ctx.ui.set_text(h.score, "Score: 1,000,000");
        assert_eq!(same_as_drawn_anew(&mut ctx, &over, "a wider label"), 2);
        // An animation draws its node and those under it each frame it plays.
        ctx.ui.animate(h.menu, UiTween::opacity(0.5).seconds(0.1));
        let step = UiInput {
            dt: 0.05,
            ..over.clone()
        };
        assert_eq!(
            same_as_drawn_anew(&mut ctx, &step, "fading"),
            3,
            "the menu and its two buttons"
        );
        same_as_drawn_anew(&mut ctx, &step, "faded");
        assert_eq!(frame(&mut ctx, &step).0, 0, "the animation ended");
    }

    #[test]
    fn a_changed_subtree_alone_is_drawn_again() {
        let mut ctx = ctx();
        let h = hud(&mut ctx);
        // More of the menu, drawn after the HUD.
        for i in 0..6 {
            let row = ctx.ui.panel(h.menu).layout(UiLayout::row(20.0)).id();
            ctx.ui.label(row, format!("Option {i}"));
        }
        frame(&mut ctx, &UiInput::default());
        assert_eq!(frame(&mut ctx, &UiInput::default()).0, 0);
        let bar = ctx.ui.parent(h.score).unwrap();
        let menu_nodes = ctx.ui.visible.len() - ctx.ui.visible.iter().position(|&n| n == h.menu).unwrap();
        assert!(menu_nodes > 10, "{menu_nodes}");
        // A slot added to the HUD: every node of the menu comes later in
        // drawing order, but none of them changed.
        let slot = ctx.ui.panel(bar).layout(UiLayout::fixed(30.0, 30.0)).id();
        ctx.ui.label(slot, "9");
        assert_eq!(
            same_as_drawn_anew(&mut ctx, &UiInput::default(), "a slot added"),
            2,
            "the slot and its label"
        );
        assert_eq!(frame(&mut ctx, &UiInput::default()).0, 0, "and kept");
        // Removed again: the menu comes back to its depth, still kept.
        ctx.ui.remove(slot);
        assert_eq!(same_as_drawn_anew(&mut ctx, &UiInput::default(), "a slot removed"), 0);
        // The HUD's row moves: it and what is in it, nothing else.
        ctx.ui.set_layout(bar, UiLayout::row(30.0).gap(8.0).padding(4.0));
        assert_eq!(
            same_as_drawn_anew(&mut ctx, &UiInput::default(), "the HUD's row moved"),
            3,
            "the row and its two labels"
        );
        // A dialog over it all, and gone again: drawn alone.
        let dialog = ctx.ui.root().layout(UiLayout::centered(200.0, 100.0)).id();
        ctx.ui.button(dialog, "OK").layout(UiLayout::fill());
        ctx.ui.push_modal(dialog);
        assert_eq!(same_as_drawn_anew(&mut ctx, &UiInput::default(), "a dialog"), 2);
        ctx.ui.pop_screen();
        assert_eq!(same_as_drawn_anew(&mut ctx, &UiInput::default(), "no dialog"), 0);
    }

    /// The strings laid out so far.
    fn layouts(ctx: &Ctx) -> u64 {
        ctx.gfx.text.layouts()
    }

    #[test]
    fn animated_nodes_keep_their_text_laid_out() {
        let mut ctx = ctx();
        ctx.ui.set_theme(UiTheme {
            transition: UiTransition::new(0.2),
            ..UiTheme::default()
        });
        let image = Texture::new(10, 32, 32);
        ctx.ui.set_inline_image("coin", image);
        let ui = &mut ctx.ui;
        let menu = ui.root().layout(UiLayout::centered(400.0, 400.0).gap(4.0)).id();
        let title = ui.label(menu, "Settings").id();
        let play = ui.button(menu, "Play").layout(UiLayout::row(28.0)).id();
        let rich = ui
            .label(menu, "[color=#ff0]Gold[/color] [img=coin] [u]x3[/u]")
            .rich()
            .id();
        ui.label(menu, "A paragraph long enough to wrap onto a second line in its row.")
            .wrap();
        ui.toggle(menu, "Music").layout(UiLayout::row(28.0));
        ui.dropdown(menu, ["Low", "High"]).layout(UiLayout::row(28.0));
        ui.text_input(menu).text("Ada").layout(UiLayout::row(28.0));
        ui.push_modeless(menu);
        same_as_drawn_anew(&mut ctx, &UiInput::default(), "first frame");
        let step = UiInput {
            dt: 0.05,
            ..Default::default()
        };
        let animations: [(&str, UiId, UiTween); 6] = [
            ("opacity", menu, UiTween::opacity(0.4)),
            ("scale", menu, UiTween::scale(1.2)),
            ("offset", play, UiTween::offset(vec2(30.0, -10.0))),
            ("text color", title, UiTween::text_color(Color::RED)),
            ("rich text color", rich, UiTween::text_color(Color::GREEN)),
            ("background", play, UiTween::background(Color::BLUE)),
        ];
        for (what, id, tween) in animations {
            ctx.ui.animate(id, tween.seconds(1.0));
            for _ in 0..5 {
                let before = layouts(&ctx);
                let (redrawn, ..) = frame(&mut ctx, &step);
                assert!(redrawn > 0, "{what}: the node is drawn again");
                assert_eq!(layouts(&ctx), before, "{what}: no text laid out");
                // What it draws is what drawing anew gives.
                same_as_drawn_anew(&mut ctx, &step, what);
            }
        }
        // The pointer onto the button: its fill fades to the hovered one.
        let over = UiInput {
            pointer: ctx.ui.rect(play).unwrap().center(),
            dt: 0.05,
            ..Default::default()
        };
        for _ in 0..5 {
            let before = layouts(&ctx);
            frame(&mut ctx, &over);
            assert_eq!(layouts(&ctx), before, "hover: no text laid out");
            same_as_drawn_anew(&mut ctx, &over, "hover");
        }
        // The control: new text is laid out.
        ctx.ui.set_text(title, "Options");
        let before = layouts(&ctx);
        same_as_drawn_anew(&mut ctx, &UiInput::default(), "new text");
        assert!(layouts(&ctx) > before, "the new text is laid out");
    }

    #[test]
    fn what_is_kept_is_what_drawing_again_gives() {
        let mut ctx = ctx();
        let image = Texture::new(10, 32, 32);
        ctx.ui.set_inline_image("coin", image);
        ctx.ui.set_theme(UiTheme {
            transition: UiTransition::new(0.2),
            ..UiTheme::default()
        });
        let ui = &mut ctx.ui;
        let hud = ui.root().layout(UiLayout::fill().padding(8.0).gap(4.0)).id();
        let score = ui.label(hud, "Score: 0").id();
        let rich = ui.label(hud, "[color=#ff0]Gold[/color] [img=coin] x3").rich().id();
        ui.image(hud, image)
            .layout(UiLayout::fixed(48.0, 48.0))
            .texture(image, 8.0);
        let progress = ui.progress_bar(hud).layout(UiLayout::fixed(160.0, 16.0)).id();
        ui.spinner(hud).layout(UiLayout::fixed(24.0, 24.0));
        ui.show_hud(hud);
        let menu = ui.root().layout(UiLayout::centered(420.0, 560.0).gap(4.0)).id();
        let button = ui.button(menu, "Play").layout(UiLayout::row(28.0)).id();
        ui.set_tooltip(button, "Starts a new game");
        let name = ui.text_input(menu).text("Ada").layout(UiLayout::row(28.0)).id();
        let toggle = ui.toggle(menu, "Music").layout(UiLayout::row(28.0)).id();
        let slider = ui.slider(menu).layout(UiLayout::row(20.0)).id();
        let dropdown = ui.dropdown(menu, ["Low", "High"]).layout(UiLayout::row(28.0)).id();
        let group = ui.radio_group(menu).id();
        ui.radio(group, "Off").layout(UiLayout::fixed(90.0, 24.0));
        ui.radio(group, "On").layout(UiLayout::fixed(90.0, 24.0));
        ui.number_field(menu, 5.0).layout(UiLayout::fixed(120.0, 28.0));
        let binding = ui.key_binding(menu, None).layout(UiLayout::fixed(160.0, 28.0)).id();
        let tabs = ui.tabs(menu).layout(UiLayout::row(60.0)).id();
        for title in ["One", "Two"] {
            let page = ui.tab(tabs, title).id();
            ui.label(page, "Page");
        }
        let list = ui.list(menu, 20.0).layout(UiLayout::fixed(160.0, 60.0)).id();
        ui.set_items(list, ["A", "B", "C", "D", "E"]);
        ui.split(menu, UiAxis::Horizontal).layout(UiLayout::row(24.0));
        let scroll = ui.scroll_area(menu).layout(UiLayout::fill().gap(2.0)).id();
        for i in 0..12 {
            ui.label(scroll, format!("Row {i}")).layout(UiLayout::row(20.0));
        }
        ui.push_modeless(menu);

        let still = UiInput::default();
        same_as_drawn_anew(&mut ctx, &still, "first frame");
        assert_eq!(
            same_as_drawn_anew(&mut ctx, &still, "still"),
            1,
            "only the spinner, whose dots go round"
        );
        let mut steps: Vec<Step> = vec![
            (
                "text",
                Box::new(move |c| {
                    c.ui.set_text(score, "Score: 10");
                    UiInput::default()
                }),
            ),
            (
                "markup",
                Box::new(move |c| {
                    c.ui.set_text(rich, "[b]Gold[/b] [u][img=coin][/u] x4");
                    UiInput::default()
                }),
            ),
            (
                "value",
                Box::new(move |c| {
                    c.ui.set_value(progress, 0.6);
                    c.ui.set_value(slider, 0.3);
                    UiInput::default()
                }),
            ),
            (
                "hover",
                Box::new(move |c| UiInput {
                    pointer: c.ui.rect(button).unwrap().center(),
                    dt: 0.05,
                    ..Default::default()
                }),
            ),
            (
                "hover transition",
                Box::new(move |c| UiInput {
                    pointer: c.ui.rect(button).unwrap().center(),
                    dt: 0.05,
                    ..Default::default()
                }),
            ),
            (
                "tooltip",
                Box::new(move |c| UiInput {
                    pointer: c.ui.rect(button).unwrap().center(),
                    dt: 2.0,
                    ..Default::default()
                }),
            ),
            (
                "press",
                Box::new(move |c| UiInput {
                    pointer: c.ui.rect(toggle).unwrap().center(),
                    pressed: true,
                    held: true,
                    ..Default::default()
                }),
            ),
            (
                "release",
                Box::new(move |c| UiInput {
                    pointer: c.ui.rect(toggle).unwrap().center(),
                    released: true,
                    ..Default::default()
                }),
            ),
            (
                "focus",
                Box::new(move |c| {
                    c.ui.set_focus(name);
                    UiInput::default()
                }),
            ),
            (
                "typing",
                Box::new(|_| UiInput {
                    text: " Lovelace".into(),
                    ..Default::default()
                }),
            ),
            (
                "caret",
                Box::new(|_| UiInput {
                    home: true,
                    ..Default::default()
                }),
            ),
            (
                "selection",
                Box::new(|_| UiInput {
                    select_all: true,
                    ..Default::default()
                }),
            ),
            (
                "composition",
                Box::new(|_| UiInput {
                    preedit: "かな".into(),
                    preedit_cursor: Some((0, 3)),
                    composing: true,
                    ..Default::default()
                }),
            ),
            ("composition ends", Box::new(|_| UiInput::default())),
            (
                "listening",
                Box::new(move |c| {
                    c.ui.set_focus(binding);
                    UiInput {
                        confirm: true,
                        ..Default::default()
                    }
                }),
            ),
            (
                "stops listening",
                Box::new(|_| UiInput {
                    cancel: true,
                    ..Default::default()
                }),
            ),
            (
                "dropdown",
                Box::new(move |c| {
                    c.ui.set_focus(dropdown);
                    UiInput {
                        confirm: true,
                        ..Default::default()
                    }
                }),
            ),
            (
                "dropdown closes",
                Box::new(|_| UiInput {
                    cancel: true,
                    ..Default::default()
                }),
            ),
            (
                "chosen",
                Box::new(move |c| {
                    c.ui.set_selected(group, Some(1));
                    c.ui.set_selected(tabs, Some(1));
                    c.ui.set_selected(list, Some(2));
                    UiInput::default()
                }),
            ),
            (
                "scroll",
                Box::new(move |c| {
                    c.ui.set_scroll(scroll, vec2(0.0, 30.0));
                    UiInput::default()
                }),
            ),
            (
                "paint",
                Box::new(move |c| {
                    let mut paint = c.ui.paint(button).unwrap();
                    paint.border_width = 3.0;
                    paint.font_size = 22.0;
                    c.ui.set_paint(button, paint);
                    UiInput::default()
                }),
            ),
            (
                "disabled",
                Box::new(move |c| {
                    c.ui.set_enabled(toggle, false);
                    UiInput::default()
                }),
            ),
            (
                "theme",
                Box::new(|c| {
                    c.ui.set_theme(UiTheme::dark());
                    UiInput::default()
                }),
            ),
            (
                "scale",
                Box::new(|c| {
                    c.ui.set_scale(1.25);
                    UiInput::default()
                }),
            ),
            (
                "window scale factor",
                Box::new(|c| {
                    c.set_scale_factor(2.0);
                    UiInput::default()
                }),
            ),
        ];
        // A modal screen sliding in, and off again.
        let dialog_steps = |steps: &mut Vec<Step>| {
            steps.push((
                "modal",
                Box::new(|c| {
                    let dialog = c.ui.root().layout(UiLayout::centered(200.0, 100.0)).id();
                    c.ui.button(dialog, "OK").layout(UiLayout::fill());
                    c.ui.set_screen_transition(
                        dialog,
                        UiScreenTransition::slide(vec2(0.0, 40.0), 0.2),
                        UiScreenTransition::fade(0.2),
                    );
                    c.ui.push_modal(dialog);
                    UiInput::default()
                }),
            ));
            for _ in 0..5 {
                steps.push((
                    "modal sliding in",
                    Box::new(|_| UiInput {
                        dt: 0.05,
                        ..Default::default()
                    }),
                ));
            }
            steps.push((
                "modal closes",
                Box::new(|c| {
                    c.ui.pop_screen();
                    UiInput::default()
                }),
            ));
            for _ in 0..5 {
                steps.push((
                    "modal fading out",
                    Box::new(|_| UiInput {
                        dt: 0.05,
                        ..Default::default()
                    }),
                ));
            }
        };
        dialog_steps(&mut steps);
        let mut redrawn = 0;
        for (what, step) in &steps {
            let input = step(&mut ctx);
            redrawn += same_as_drawn_anew(&mut ctx, &input, what);
            // A still frame after each: what changed is kept again.
            same_as_drawn_anew(&mut ctx, &UiInput::default(), what);
        }
        let nodes = ctx.ui.visible.len() as u64;
        assert!(
            redrawn < nodes * steps.len() as u64 / 2,
            "most nodes were kept: {redrawn} drawn of {}",
            nodes * steps.len() as u64
        );
    }

    /// The parts of a screen that move without changing.
    struct Moving {
        /// A scroll area of rows of a label and a button, a rich label
        /// and a wrapped paragraph.
        scroll: UiId,
        /// A list of 50 items, 20 units a row.
        list: UiId,
        /// A panel at the start of a row of a label and a button: resized,
        /// it moves them.
        grow: UiId,
        /// That label.
        moved: UiId,
    }

    fn moving(ctx: &mut Ctx) -> Moving {
        ctx.ui.set_inline_image("coin", Texture::new(10, 32, 32));
        let ui = &mut ctx.ui;
        // Inside the window at every scale tried: a node outside it is
        // clipped away and not drawn.
        let menu = ui.root().layout(UiLayout::centered(420.0, 460.0).gap(4.0)).id();
        let row = ui.panel(menu).layout(UiLayout::row(28.0).gap(6.0)).id();
        let grow = ui.panel(row).layout(UiLayout::fixed(40.0, 20.0)).id();
        let moved = ui.label(row, "Moves along").id();
        ui.button(row, "And me").layout(UiLayout::fixed(90.0, 24.0));
        let scroll = ui.scroll_area(menu).layout(UiLayout::fixed(400.0, 200.0).gap(2.0)).id();
        ui.label(scroll, "[color=#ff0]Gold[/color] [img=coin] [b]x3[/b] [u]each[/u]")
            .rich();
        ui.label(
            scroll,
            "A paragraph long enough to wrap onto a second line in the scroll area, and a third one too.",
        )
        .wrap();
        for i in 0..20 {
            let r = ui.panel(scroll).layout(UiLayout::row(22.0).gap(6.0)).id();
            ui.label(r, format!("Row {i}")).layout(UiLayout::auto().width(120.0));
            ui.button(r, "Rebind").layout(UiLayout::fixed(80.0, 20.0));
        }
        let list = ui.list(menu, 20.0).layout(UiLayout::fixed(200.0, 100.0)).id();
        ui.set_items(list, (0..50).map(|i| format!("Item {i}")));
        ui.push_modeless(menu);
        Moving {
            scroll,
            list,
            grow,
            moved,
        }
    }

    /// The window scale factors and UI scales the moving screen is tried
    /// at: text snaps to physical pixels, which are fractions of a unit.
    const SCALES: [(f32, f32); 4] = [(1.0, 1.0), (1.5, 1.0), (1.25, 1.25), (2.0, 0.9)];

    /// A scroll area 100 units tall over `rows` labelled buttons, at the
    /// top of the window; returns it and the rows.
    fn tall_list(ctx: &mut Ctx, rows: usize, height: f32) -> (UiId, Vec<UiId>) {
        let ui = &mut ctx.ui;
        let root = ui.root().layout(UiLayout::fill()).id();
        let list = ui.scroll_area(root).layout(UiLayout::fixed(300.0, height)).id();
        let rows = (0..rows)
            .map(|i| ui.button(list, format!("Row {i}")).layout(UiLayout::row(25.0)).id())
            .collect();
        ui.push_modeless(root);
        (list, rows)
    }

    #[test]
    fn nodes_scrolled_out_of_view_push_no_sprites() {
        let mut ctx = ctx();
        let (list, rows) = tall_list(&mut ctx, 200, 100.0);
        let (_, sprites, batches) = frame(&mut ctx, &UiInput::default());
        // Four rows in view, and one more on its edge: their fills and
        // glyphs, the list's scroll bar.
        let shown = sprites.len();
        assert!(shown < 120, "{shown} sprites for 5 rows in view");
        assert!(batches.len() < 20, "{} batches", batches.len());
        // Ten times the rows push the same sprites; the control: a list
        // that shows four times the rows pushes several times as many.
        let sprites_for = |rows: usize, height: f32| {
            let mut other = super::tests::ctx();
            tall_list(&mut other, rows, height);
            frame(&mut other, &UiInput::default()).1.len()
        };
        assert_eq!(sprites_for(2000, 100.0), shown, "the rows out of view cost nothing");
        let taller = sprites_for(200, 500.0);
        assert!(taller > 3 * shown, "{taller} sprites for 21 rows in view");
        // Scrolled, a row out of view comes in: drawn where it is now.
        let last = *rows.last().unwrap();
        ctx.ui.set_scroll(list, vec2(0.0, 200.0 * 25.0));
        same_as_drawn_anew(&mut ctx, &UiInput::default(), "scrolled to the end");
        let (_, sprites, _) = frame(&mut ctx, &UiInput::default());
        let r = ctx.ui.rect(last).unwrap();
        assert!(r.max.y <= 100.5, "the last row is in view: {r:?}");
        let on_it = sprites
            .iter()
            .filter(|s| (s.pos[1] - r.min.y).abs() < 1.0 && s.size[1] > 10.0)
            .count();
        assert!(on_it >= 1, "the last row's fill is drawn");
    }

    #[test]
    fn scrolled_nodes_keep_their_text_laid_out() {
        for (pixels, scale) in SCALES {
            let mut ctx = ctx();
            ctx.set_scale_factor(pixels);
            ctx.ui.set_scale(scale);
            let m = moving(&mut ctx);
            let what = format!("scale factor {pixels}, UI scale {scale}");
            let still = UiInput::default();
            same_as_drawn_anew(&mut ctx, &still, &what);
            assert_eq!(frame(&mut ctx, &still).0, 0, "{what}: still");
            // Rows out of view are not drawn until they come into it: shown
            // once, as far as the scrolling below goes, they keep their text.
            ctx.ui.set_scroll(m.scroll, vec2(0.0, 12.0 * 0.37 * 3.0));
            ctx.ui.set_scroll(m.list, vec2(0.0, 12.0 * 0.37));
            frame(&mut ctx, &still);
            ctx.ui.set_scroll(m.scroll, Vec2::ZERO);
            ctx.ui.set_scroll(m.list, Vec2::ZERO);
            frame(&mut ctx, &still);
            // Scrolled by fractions of a pixel, the list within its first
            // row: every row moves, and its glyphs land on other physical
            // pixels, but no text is laid out.
            for step in 1..=12 {
                let y = step as f32 * 0.37;
                ctx.ui.set_scroll(m.scroll, vec2(0.0, y * 3.0));
                ctx.ui.set_scroll(m.list, vec2(0.0, y));
                let before = layouts(&ctx);
                let (redrawn, ..) = frame(&mut ctx, &still);
                // The rows in view of the scroll area and the list; those
                // scrolled out of them are clipped away and not drawn.
                assert!(redrawn > 20, "{what}: the rows moved, {redrawn} drawn");
                assert_eq!(layouts(&ctx), before, "{what}: scrolled to {y}: no text laid out");
                same_as_drawn_anew(&mut ctx, &still, &what);
            }
            // The list scrolled a row further: one row shows a new item,
            // and only its text is laid out.
            ctx.ui.set_scroll(m.list, vec2(0.0, 24.5));
            let before = layouts(&ctx);
            frame(&mut ctx, &still);
            let new_item = layouts(&ctx) - before;
            assert!((1..=3).contains(&new_item), "{what}: a new item, {new_item} layouts");
            same_as_drawn_anew(&mut ctx, &still, &what);
            // The negative control: drawn with nothing kept, the same
            // scrolling lays out every row's text.
            draw_cache(&mut ctx.ui).off = true;
            ctx.ui.set_scroll(m.scroll, vec2(0.0, 1.1));
            let before = layouts(&ctx);
            frame(&mut ctx, &still);
            assert!(layouts(&ctx) - before > 40, "{what}: drawn anew, text is laid out");
            draw_cache(&mut ctx.ui).off = false;
        }
    }

    #[test]
    fn nodes_moved_by_a_resized_sibling_keep_their_text_laid_out() {
        for (pixels, scale) in SCALES {
            let mut ctx = ctx();
            ctx.set_scale_factor(pixels);
            ctx.ui.set_scale(scale);
            let m = moving(&mut ctx);
            let what = format!("scale factor {pixels}, UI scale {scale}");
            let still = UiInput::default();
            same_as_drawn_anew(&mut ctx, &still, &what);
            for width in [41.3, 55.7, 40.0] {
                ctx.ui.set_layout(m.grow, UiLayout::fixed(width, 20.0));
                let before = layouts(&ctx);
                let (redrawn, ..) = frame(&mut ctx, &still);
                assert!(redrawn >= 3, "{what}: the panel, the label and the button: {redrawn}");
                assert_eq!(layouts(&ctx), before, "{what}: {width} wide: no text laid out");
                same_as_drawn_anew(&mut ctx, &still, &what);
            }
            // The control: the label's own text changes, and is laid out.
            ctx.ui.set_text(m.moved, "Moved along");
            let before = layouts(&ctx);
            same_as_drawn_anew(&mut ctx, &still, &what);
            assert!(layouts(&ctx) > before, "{what}: new text is laid out");
        }
    }

    #[test]
    fn rich_text_moved_sideways_keeps_its_glyphs() {
        use crate::text::TextAlign;
        const MARKUP: &str = "[color=#ff0]Gold[/color] [img=coin] [b]x3[/b] [u]each[/u]";
        for (pixels, scale) in SCALES {
            let mut ctx = ctx();
            ctx.set_scale_factor(pixels);
            ctx.ui.set_scale(scale);
            ctx.ui.set_inline_image("coin", Texture::new(10, 32, 32));
            let ui = &mut ctx.ui;
            let menu = ui.root().layout(UiLayout::centered(460.0, 300.0).gap(4.0)).id();
            // Rows of a panel that is resized and a rich label it pushes
            // along: in a box wider than its text, aligned each way, a
            // right-to-left one, and one as wide as its text.
            let mut grows = Vec::new();
            let mut labels = Vec::new();
            let boxes = [
                (MARKUP, TextAlign::Start, Some(260.3)),
                (MARKUP, TextAlign::Center, Some(260.3)),
                (MARKUP, TextAlign::End, Some(260.3)),
                (
                    "[color=#ff0]\u{5e9}\u{5dc}\u{5d5}\u{5dd}[/color] [img=coin]",
                    TextAlign::Start,
                    Some(260.3),
                ),
                (MARKUP, TextAlign::Start, None),
            ];
            for (markup, align, width) in boxes {
                let row = ui.panel(menu).layout(UiLayout::row(28.0).gap(6.0)).id();
                grows.push(ui.panel(row).layout(UiLayout::fixed(40.0, 20.0)).id());
                let layout = width.map_or(UiLayout::auto(), |w| UiLayout::fixed(w, 24.0));
                labels.push(ui.label(row, markup).rich().align(align).layout(layout).id());
            }
            ui.push_modeless(menu);
            let what = format!("scale factor {pixels}, UI scale {scale}");
            let still = UiInput::default();
            same_as_drawn_anew(&mut ctx, &still, &what);
            let at = |ctx: &Ctx| labels.iter().map(|&l| ctx.ui.rect(l).unwrap()).collect::<Vec<_>>();
            for width in [41.3, 55.7, 40.0, 63.15, 47.9] {
                let before_rects = at(&ctx);
                for &grow in &grows {
                    ctx.ui.set_layout(grow, UiLayout::fixed(width, 20.0));
                }
                let before = layouts(&ctx);
                let (redrawn, ..) = frame(&mut ctx, &still);
                assert!(redrawn >= 10, "{what}: the panels and the labels: {redrawn}");
                assert_eq!(layouts(&ctx), before, "{what}: pushed by {width}: no text laid out");
                for (was, now) in before_rects.iter().zip(at(&ctx)) {
                    assert_ne!(was.min.x, now.min.x, "{what}: every label moved sideways");
                }
                same_as_drawn_anew(&mut ctx, &still, &what);
            }
            // The control: drawn with nothing kept, the same move lays
            // every label's text out.
            draw_cache(&mut ctx.ui).off = true;
            for &grow in &grows {
                ctx.ui.set_layout(grow, UiLayout::fixed(52.4, 20.0));
            }
            let before = layouts(&ctx);
            frame(&mut ctx, &still);
            assert!(
                layouts(&ctx) - before >= labels.len() as u64,
                "{what}: drawn anew, the labels are laid out"
            );
            draw_cache(&mut ctx.ui).off = false;
            // Another alignment is laid out again.
            let mut paint = ctx.ui.paint(labels[0]).unwrap();
            paint.align = TextAlign::End;
            ctx.ui.set_paint(labels[0], paint);
            let before = layouts(&ctx);
            same_as_drawn_anew(&mut ctx, &still, &what);
            assert!(layouts(&ctx) > before, "{what}: a new alignment is laid out");
        }
    }

    #[test]
    fn a_row_resized_back_and_forth_draws_what_drawing_anew_gives() {
        for (pixels, scale) in SCALES {
            let mut ctx = ctx();
            ctx.set_scale_factor(pixels);
            ctx.ui.set_scale(scale);
            let ui = &mut ctx.ui;
            let menu = ui.root().layout(UiLayout::centered(420.0, 300.0)).id();
            let row = ui.panel(menu).layout(UiLayout::row(160.0).gap(6.0)).id();
            let panel = ui.panel(row).layout(UiLayout::fixed(40.0, 20.0)).id();
            ui.label(row, "[color=#ff0]Gold[/color] [b]x3[/b]")
                .rich()
                .align(crate::text::TextAlign::Center)
                .layout(UiLayout::fixed(90.0, 24.0));
            ui.label(row, "A paragraph long enough to wrap onto a few lines in the row.")
                .wrap()
                .layout(UiLayout::auto().grow(1.0));
            ui.label(row, "[u]Rich[/u] text long enough to wrap onto lines too.")
                .rich()
                .wrap()
                .layout(UiLayout::auto().grow(1.0));
            ui.push_modeless(menu);
            let what = format!("scale factor {pixels}, UI scale {scale}");
            let still = UiInput::default();
            same_as_drawn_anew(&mut ctx, &still, &what);
            for round in 0..6 {
                let width = [40.0, 64.3][round % 2];
                ctx.ui.set_layout(panel, UiLayout::fixed(width, 20.0));
                same_as_drawn_anew(&mut ctx, &still, &format!("{what}, {width} wide"));
            }
        }
    }

    /// The node of `id`'s text as last laid out.
    fn glyphs(ctx: &Ctx, id: crate::ui::UiId) -> &super::Glyphs {
        &last_drawn(ctx, id).glyphs
    }

    /// Where the lines of the node of `id`'s text as last laid out start:
    /// at which glyph, or for rich text at which byte.
    fn line_starts(ctx: &Ctx, id: crate::ui::UiId) -> Vec<u32> {
        let g = glyphs(ctx, id);
        if g.items.is_empty() {
            g.lines.iter().map(|line| line.glyphs[0]).collect()
        } else {
            g.items
                .iter()
                .enumerate()
                .filter(|(i, (item, _))| *i == 0 || g.items[i - 1].0.top != item.top)
                .map(|(_, (item, _))| item.start)
                .collect()
        }
    }

    #[test]
    fn wrapped_text_moved_sideways_keeps_its_glyphs() {
        use crate::text::TextAlign;
        const PLAIN: &str = "A paragraph long enough to wrap onto a few lines in its box.";
        const RICH: &str = "[color=#ff0]Gold[/color] and [b]a few more words[/b] [u]to wrap[/u] too.";
        for (pixels, scale) in SCALES {
            let mut ctx = ctx();
            ctx.set_scale_factor(pixels);
            ctx.ui.set_scale(scale);
            let ui = &mut ctx.ui;
            let menu = ui.root().layout(UiLayout::centered(460.0, 560.0).gap(4.0)).id();
            // Rows of a panel that is resized and a wrapped label it pushes
            // along, plain and rich, aligned each way.
            let mut grows = Vec::new();
            let mut labels = Vec::new();
            for rich in [false, true] {
                for align in [TextAlign::Start, TextAlign::Center, TextAlign::End] {
                    let row = ui.panel(menu).layout(UiLayout::row(80.0).gap(6.0)).id();
                    grows.push(ui.panel(row).layout(UiLayout::fixed(40.0, 20.0)).id());
                    let text = if rich { RICH } else { PLAIN };
                    let mut label = ui
                        .label(row, text)
                        .wrap()
                        .align(align)
                        .layout(UiLayout::fixed(170.3, 76.0));
                    if rich {
                        label = label.rich();
                    }
                    labels.push((label.id(), rich));
                }
            }
            ui.push_modeless(menu);
            let what = format!("scale factor {pixels}, UI scale {scale}");
            let still = UiInput::default();
            same_as_drawn_anew(&mut ctx, &still, &what);
            for &(label, _) in &labels {
                let lines = line_starts(&ctx, label).len();
                assert!(lines >= 2, "{what}: the text wraps onto lines: {lines}");
            }
            let at = |ctx: &Ctx| labels.iter().map(|&(l, _)| ctx.ui.rect(l).unwrap()).collect::<Vec<_>>();
            for width in [41.3, 55.7, 40.0, 63.15, 47.9] {
                let before_rects = at(&ctx);
                for &grow in &grows {
                    ctx.ui.set_layout(grow, UiLayout::fixed(width, 20.0));
                }
                let before = layouts(&ctx);
                let (redrawn, ..) = frame(&mut ctx, &still);
                // The rows inside the window (the menu is taller than it at
                // the larger scales): each one's panel and label.
                let in_window = |id: UiId| {
                    let r = ctx.ui.rect(id).unwrap();
                    r.min.y < VIEW.y && r.max.y > 0.0
                };
                let shown = labels.iter().filter(|&&(l, _)| in_window(l)).count();
                let panels = grows.iter().filter(|&&g| in_window(g)).count();
                assert!(shown >= 4, "{what}: rows in the window: {shown}");
                assert!(
                    redrawn >= (shown + panels) as u64,
                    "{what}: the panels and the labels: {redrawn}"
                );
                assert_eq!(layouts(&ctx), before, "{what}: pushed by {width}: no text laid out");
                for (was, now) in before_rects.iter().zip(at(&ctx)) {
                    assert_ne!(was.min.x, now.min.x, "{what}: every label moved sideways");
                }
                same_as_drawn_anew(&mut ctx, &still, &what);
            }
            // Each label keeps the range of widths that break its lines the
            // same way: a little wider, inside it, it isn't laid out again;
            // past it, it is. The range is in physical pixels for plain
            // text, window pixels for rich text.
            let room = |ctx: &Ctx, label, rich| {
                let room = glyphs(ctx, label).room;
                let per_unit = if rich { scale } else { scale * pixels };
                (room, per_unit)
            };
            let wider = |ctx: &mut Ctx, past: bool| {
                for &(label, rich) in &labels {
                    let (room, per_unit) = room(ctx, label, rich);
                    assert!(room.hi.is_finite(), "{what}: a wider box breaks its lines elsewhere");
                    let slack = (room.hi - room.width) / per_unit;
                    let more = if past { slack + 0.5 } else { slack * 0.5 };
                    let width = ctx.ui.rect(label).unwrap().size().x / scale + more;
                    ctx.ui.set_layout(label, UiLayout::fixed(width, 76.0));
                }
            };
            wider(&mut ctx, false);
            let before = layouts(&ctx);
            frame(&mut ctx, &still);
            assert_eq!(layouts(&ctx), before, "{what}: widened inside its range: not laid out");
            same_as_drawn_anew(&mut ctx, &still, &what);
            wider(&mut ctx, true);
            let before = layouts(&ctx);
            same_as_drawn_anew(&mut ctx, &still, &what);
            assert!(
                layouts(&ctx) - before >= labels.len() as u64,
                "{what}: widened past its range: laid out"
            );
            // The control: drawn with nothing kept, a move lays every
            // label's text out.
            draw_cache(&mut ctx.ui).off = true;
            for &grow in &grows {
                ctx.ui.set_layout(grow, UiLayout::fixed(52.4, 20.0));
            }
            let before = layouts(&ctx);
            frame(&mut ctx, &still);
            assert!(
                layouts(&ctx) - before >= labels.len() as u64,
                "{what}: drawn anew, the labels are laid out"
            );
            draw_cache(&mut ctx.ui).off = false;
        }
    }

    /// The font file of the fixtures `name`.
    #[cfg(feature = "text-shaping")]
    fn fixture_font(name: &str) -> Vec<u8> {
        std::fs::read(format!("{}/assets/fonts/{name}", env!("CARGO_MANIFEST_DIR"))).unwrap()
    }

    #[cfg(feature = "text-shaping")]
    #[test]
    fn a_wrapped_line_keeps_its_paragraphs_direction() {
        for (text, rich) in [("مرحبا مرحبا Ponko!", false), ("[b]مرحبا مرحبا Ponko![/b]", true)] {
            let mut ctx = ctx();
            let arabic = ctx.gfx.text.add_font(&fixture_font("NotoSansArabic-Subset.ttf"));
            ctx.gfx.text.set_fallbacks(Font::DEFAULT, &[arabic.unwrap()]);
            let menu = ctx.ui.root().layout(UiLayout::centered(300.0, 300.0)).id();
            // As wide as one of its words: the name has a line of its own.
            let mut label = ctx.ui.label(menu, text).wrap().layout(UiLayout::fixed(80.0, 100.0));
            if rich {
                label = label.rich();
            }
            let label = label.id();
            ctx.ui.push_modeless(menu);
            frame(&mut ctx, &UiInput::default());
            let drawn = glyphs(&ctx, label);
            let mut line: Vec<_> = if rich {
                let top = drawn.items.iter().map(|(item, _)| item.top).fold(0.0, f32::max);
                let last = drawn.items.iter().filter(|(item, _)| item.top == top);
                last.flat_map(|(item, run)| drawn.run(*run).iter().map(|q| (item.at.x + q.pos.x, q.size[0])))
                    .collect()
            } else {
                let last = drawn.lines.last().unwrap().glyphs;
                drawn.run(last).iter().map(|q| (q.pos.x, q.size[0])).collect()
            };
            line.sort_by(|a, b| a.0.total_cmp(&b.0));
            assert_eq!(line.len(), 6, "Ponko! {line:?}");
            // The sentence ends on the left: the thin mark, then the P.
            assert!(line[0].1 < line[1].1 * 0.6, "rich {rich}: {line:?}");
        }
    }

    #[cfg(feature = "text-shaping")]
    #[test]
    fn wrapped_shaped_text_moved_sideways_keeps_its_glyphs() {
        use crate::text::TextAlign;
        // Japanese has no spaces and breaks between characters; Arabic runs
        // right to left and breaks at spaces.
        const JAPANESE: &str = "日本語のテキスト日本語のテキスト日本語のテキスト日本語のテキスト日本語のテキスト";
        const ARABIC: &str = "مرحبا مرحبا مرحبا مرحبا مرحبا مرحبا مرحبا مرحبا مرحبا مرحبا";
        for (pixels, scale) in SCALES {
            let mut ctx = ctx();
            ctx.set_scale_factor(pixels);
            ctx.ui.set_scale(scale);
            // The fixture fonts, loaded into the UI's text: the default font
            // has neither script, so its fallback chain shapes them.
            let jp = ctx.gfx.text.add_font(&fixture_font("NotoSansJP-Subset.otf")).unwrap();
            let arabic = ctx
                .gfx
                .text
                .add_font(&fixture_font("NotoSansArabic-Subset.ttf"))
                .unwrap();
            ctx.gfx.text.set_fallbacks(Font::DEFAULT, &[jp, arabic]);
            let ui = &mut ctx.ui;
            let menu = ui.root().layout(UiLayout::centered(460.0, 640.0).gap(4.0)).id();
            // Rows of a panel that is resized and a wrapped label it pushes
            // along: Japanese and Arabic, plain and rich, aligned each way.
            let mut grows = Vec::new();
            let mut labels = Vec::new();
            for (text, rtl) in [(JAPANESE, false), (ARABIC, true)] {
                for rich in [false, true] {
                    for align in [TextAlign::Start, TextAlign::End] {
                        let row = ui.panel(menu).layout(UiLayout::row(80.0).gap(6.0)).id();
                        grows.push(ui.panel(row).layout(UiLayout::fixed(40.0, 20.0)).id());
                        let markup = format!("[b]{text}[/b]");
                        let mut label = ui
                            .label(row, if rich { &markup } else { text })
                            .wrap()
                            .align(align)
                            .layout(UiLayout::fixed(170.3, 76.0));
                        if rich {
                            label = label.rich();
                        }
                        labels.push((label.id(), rich, rtl));
                    }
                }
            }
            ui.push_modeless(menu);
            let what = format!("scale factor {pixels}, UI scale {scale}");
            let still = UiInput::default();
            same_as_drawn_anew(&mut ctx, &still, &what);
            // The rows in the window: at the larger scales the menu is taller
            // than it, and a row out of view is clipped away, its glyphs
            // never laid out.
            let in_window = |ctx: &Ctx, id: UiId| {
                let r = ctx.ui.rect(id).unwrap();
                r.min.y < VIEW.y && r.max.y > 0.0
            };
            labels.retain(|&(label, ..)| in_window(&ctx, label));
            assert!(labels.len() >= 4, "{what}: rows in the window: {}", labels.len());
            assert!(
                labels.iter().any(|l| l.2) && labels.iter().any(|l| !l.2),
                "{what}: both scripts in the window"
            );
            // The range of widths that break a label's lines the same way is
            // in physical pixels for plain text, window pixels for rich text.
            let per_unit = |rich: bool| if rich { scale } else { scale * pixels };
            for &(label, rich, rtl) in &labels {
                let lines = line_starts(&ctx, label).len();
                assert!(lines >= 2, "{what}: the text wraps onto lines: {lines}");
                if !rich {
                    assert!(
                        glyphs(&ctx, label).lines.iter().all(|line| line.rtl == rtl),
                        "{what}: lines run the way their script does"
                    );
                }
            }
            // A box is snapped to whole pixels, so moving it can make it a
            // pixel wider or narrower, and Japanese advances are whole
            // pixels: a box at the edge of its range would break its lines
            // differently. Put each label in the middle of its range, so
            // that moving it only moves the text.
            for &(label, rich, _) in &labels {
                let room = glyphs(&ctx, label).room;
                assert!(room.hi.is_finite(), "{what}: a wider box breaks its lines elsewhere");
                let lo = if room.lo.is_finite() { room.lo } else { room.width };
                let width = (lo + room.hi) * 0.5 / per_unit(rich);
                ctx.ui.set_layout(label, UiLayout::fixed(width, 76.0));
            }
            same_as_drawn_anew(&mut ctx, &still, &what);
            let rooms: Vec<_> = labels.iter().map(|&(l, ..)| glyphs(&ctx, l).room).collect();
            let at = |ctx: &Ctx| {
                labels
                    .iter()
                    .map(|&(l, ..)| ctx.ui.rect(l).unwrap())
                    .collect::<Vec<_>>()
            };
            for width in [41.3, 55.7, 40.0, 63.15, 47.9] {
                let before_rects = at(&ctx);
                for &grow in &grows {
                    ctx.ui.set_layout(grow, UiLayout::fixed(width, 20.0));
                }
                let before = layouts(&ctx);
                let (redrawn, ..) = frame(&mut ctx, &still);
                let panels = grows.iter().filter(|&&g| in_window(&ctx, g)).count();
                let shown = (labels.len() + panels) as u64;
                assert!(redrawn >= shown, "{what}: the panels and the labels: {redrawn}");
                assert_eq!(layouts(&ctx), before, "{what}: pushed by {width}: no text laid out");
                for (i, (was, now)) in before_rects.iter().zip(at(&ctx)).enumerate() {
                    assert_ne!(was.min.x, now.min.x, "{what}: every label moved sideways");
                    assert_eq!(glyphs(&ctx, labels[i].0).room, rooms[i], "{what}: its layout is kept");
                }
                same_as_drawn_anew(&mut ctx, &still, &what);
            }
            // A little wider, inside its range, a label isn't laid out
            // again; past it, it is.
            let wider = |ctx: &mut Ctx, past: bool| {
                for (&(label, rich, _), room) in labels.iter().zip(&rooms) {
                    let now = ctx.ui.rect(label).unwrap().size().x;
                    let slack = (room.hi - now * if rich { 1.0 } else { pixels }) / per_unit(rich);
                    let more = if past { slack + 1.5 } else { slack * 0.5 };
                    let width = now / scale + more;
                    ctx.ui.set_layout(label, UiLayout::fixed(width, 76.0));
                }
            };
            wider(&mut ctx, false);
            let before = layouts(&ctx);
            frame(&mut ctx, &still);
            assert_eq!(layouts(&ctx), before, "{what}: widened inside its range: not laid out");
            same_as_drawn_anew(&mut ctx, &still, &what);
            wider(&mut ctx, true);
            let before = layouts(&ctx);
            same_as_drawn_anew(&mut ctx, &still, &what);
            assert!(
                layouts(&ctx) - before >= labels.len() as u64,
                "{what}: widened past its range: laid out"
            );
            // The control: drawn with nothing kept, a move lays every
            // label's text out.
            draw_cache(&mut ctx.ui).off = true;
            for &grow in &grows {
                ctx.ui.set_layout(grow, UiLayout::fixed(52.4, 20.0));
            }
            let before = layouts(&ctx);
            frame(&mut ctx, &still);
            assert!(
                layouts(&ctx) - before >= labels.len() as u64,
                "{what}: drawn anew, the labels are laid out"
            );
            draw_cache(&mut ctx.ui).off = false;
        }
    }

    #[test]
    fn a_wrapped_label_whose_width_alternates_keeps_a_layout_for_each() {
        for (pixels, scale) in SCALES {
            let mut ctx = ctx();
            ctx.set_scale_factor(pixels);
            ctx.ui.set_scale(scale);
            let ui = &mut ctx.ui;
            let menu = ui.root().layout(UiLayout::centered(300.0, 300.0).gap(4.0)).id();
            // Rows of a panel resized back and forth and a wrapped label
            // that takes the rest, plain and rich.
            let mut panels = Vec::new();
            let mut row = |ui: &mut crate::ui::Ui| {
                let row = ui.panel(menu).layout(UiLayout::row(140.0).gap(6.0)).id();
                panels.push(ui.panel(row).layout(UiLayout::fixed(40.0, 20.0)).id());
                row
            };
            let in_row = row(ui);
            let plain = ui
                .label(in_row, "A paragraph long enough to wrap onto a few lines in the row.")
                .wrap()
                .layout(UiLayout::auto().grow(1.0))
                .id();
            let in_row = row(ui);
            let rich = ui
                .label(in_row, "[u]Rich[/u] text long enough to wrap onto [b]lines[/b] too.")
                .rich()
                .wrap()
                .layout(UiLayout::auto().grow(1.0))
                .id();
            ui.push_modeless(menu);
            let what = format!("scale factor {pixels}, UI scale {scale}");
            let still = UiInput::default();
            let widths = [40.0, 104.3];
            let mut breaks = Vec::new();
            let mut drawn = Vec::new();
            for width in widths {
                for &panel in &panels {
                    ctx.ui.set_layout(panel, UiLayout::fixed(width, 20.0));
                }
                same_as_drawn_anew(&mut ctx, &still, &what);
                breaks.push([plain, rich].map(|l| line_starts(&ctx, l)));
                drawn.push(frame(&mut ctx, &still).1);
            }
            for (a, b) in breaks[0].iter().zip(&breaks[1]) {
                assert_ne!(a, b, "{what}: each label breaks its lines elsewhere at each width");
            }
            // Back and forth: each width's layout is kept, nothing is laid
            // out again, and what is drawn is what drawing anew gives.
            for round in 0..6 {
                let width = widths[round % 2];
                for &panel in &panels {
                    ctx.ui.set_layout(panel, UiLayout::fixed(width, 20.0));
                }
                let before = layouts(&ctx);
                let (redrawn, sprites, _) = frame(&mut ctx, &still);
                assert!(redrawn >= 4, "{what}: the panels and the labels: {redrawn}");
                assert_eq!(layouts(&ctx), before, "{what}: {width} wide again: no text laid out");
                assert!(sprites == drawn[round % 2], "{what}: {width} wide: drawn as before");
                same_as_drawn_anew(&mut ctx, &still, &format!("{what}, {width} wide"));
            }
            // The control: other widths are laid out, and a label keeps a
            // few layouts, not one for every width it had.
            for width in [10.0, 70.0, 130.0, 160.0, 25.0] {
                for &panel in &panels {
                    ctx.ui.set_layout(panel, UiLayout::fixed(width, 20.0));
                }
                let before = layouts(&ctx);
                same_as_drawn_anew(&mut ctx, &still, &format!("{what}, {width} wide"));
                assert!(layouts(&ctx) > before, "{what}: {width} wide: laid out");
                for label in [plain, rich] {
                    let kept = 1 + last_drawn(&ctx, label).older.len();
                    assert!(kept <= super::GLYPH_LAYOUTS, "{what}: {kept} layouts kept");
                }
            }
            // New text drops the layouts of the old.
            ctx.ui
                .set_text(plain, "Other words, wrapped onto lines of their own here.");
            same_as_drawn_anew(&mut ctx, &still, &what);
            assert!(last_drawn(&ctx, plain).older.is_empty(), "{what}: no stale layouts");
        }
    }

    #[test]
    fn tooltips_and_dragged_items_keep_their_text_laid_out() {
        for pixels in [1.0, 1.5] {
            let mut ctx = ctx();
            ctx.set_scale_factor(pixels);
            let ui = &mut ctx.ui;
            let menu = ui.root().layout(UiLayout::fill().padding(20.0).gap(8.0)).id();
            let button = ui.button(menu, "Play").layout(UiLayout::fixed(200.0, 40.0)).id();
            ui.set_tooltip(button, "Starts a new game");
            let gem = ui
                .label(menu, "Gem")
                .layout(UiLayout::fixed(80.0, 30.0))
                .draggable()
                .id();
            ui.push_modeless(menu);
            same_as_drawn_anew(&mut ctx, &UiInput::default(), "first frame");
            let center = ctx.ui.rect(button).unwrap().center();
            let over = |at: Vec2| UiInput {
                pointer: at,
                dt: 0.05,
                ..Default::default()
            };
            frame(&mut ctx, &over(center));
            frame(
                &mut ctx,
                &UiInput {
                    dt: 2.0,
                    ..over(center)
                },
            );
            assert!(ctx.ui.shown_tooltip().is_some(), "the tooltip shows");
            // It follows the pointer, a fraction of a pixel at a time.
            for i in 0..10 {
                let at = center + vec2(i as f32 * 1.37, i as f32 * 0.61);
                let before = layouts(&ctx);
                let (_, sprites, _) = frame(&mut ctx, &over(at));
                assert!(ctx.ui.shown_tooltip().is_some(), "still shown");
                assert!(sprites.len() > 20, "its glyphs are drawn");
                assert_eq!(layouts(&ctx), before, "the tooltip at {at}: no text laid out");
                same_as_drawn_anew(&mut ctx, &over(at), "the tooltip");
            }
            // The control: a new tooltip is measured and laid out.
            ctx.ui.set_tooltip(button, "Starts a new game at once");
            let before = layouts(&ctx);
            same_as_drawn_anew(&mut ctx, &over(center), "a new tooltip");
            assert!(layouts(&ctx) > before, "the new tooltip is laid out");

            // The gem picked up and dragged about.
            let from = ctx.ui.rect(gem).unwrap().center();
            frame(
                &mut ctx,
                &UiInput {
                    pressed: true,
                    held: true,
                    ..over(from)
                },
            );
            let held = |at: Vec2| UiInput { held: true, ..over(at) };
            frame(&mut ctx, &held(from + vec2(20.0, 5.0)));
            assert_eq!(ctx.ui.dragging(), Some(gem), "dragged");
            for i in 0..10 {
                let at = from + vec2(20.0 + i as f32 * 3.3, 5.0 + i as f32 * 1.7);
                let before = layouts(&ctx);
                frame(&mut ctx, &held(at));
                assert_eq!(layouts(&ctx), before, "the gem at {at}: no text laid out");
                same_as_drawn_anew(&mut ctx, &held(at), "the dragged gem");
            }
            // The negative control: drawn with nothing kept, the dragged
            // gem's text is laid out each frame.
            draw_cache(&mut ctx.ui).off = true;
            let before = layouts(&ctx);
            frame(&mut ctx, &held(from + vec2(60.0, 30.0)));
            assert!(layouts(&ctx) > before, "drawn anew, the gem's text is laid out");
            draw_cache(&mut ctx.ui).off = false;
        }
    }

    #[test]
    fn a_dragged_slot_takes_the_picture_in_it_along() {
        let mut ctx = ctx();
        let ui = &mut ctx.ui;
        let menu = ui.root().layout(UiLayout::fill().padding(20.0)).id();
        let list = ui.panel(menu).layout(UiLayout::fixed(80.0, 80.0)).id();
        ui.set_clip_children(list, true);
        let fixed = |side: f32| UiLayout::fixed(side, side);
        let slot = ui.button(list, "").layout(fixed(64.0).padding(0.0)).draggable().id();
        let turnip = crate::texture::Texture::new(77, 16, 16);
        ui.image(slot, turnip).layout(fixed(48.0));
        ui.push_modeless(menu);
        let pictures = |ctx: &mut Ctx, input: &UiInput| {
            let (_, sprites, batches) = frame(ctx, input);
            let of = batches.iter().filter(|b| b.texture == turnip.id);
            let all = of.map(|b| (sprites[b.start as usize], b.clip));
            all.collect::<Vec<_>>()
        };
        let at = |pointer: Vec2, pressed: bool| UiInput {
            pointer,
            pressed,
            held: true,
            ..Default::default()
        };
        assert_eq!(pictures(&mut ctx, &UiInput::default()).len(), 1, "in its place");
        let from = ctx.ui.rect(slot).unwrap().center();
        pictures(&mut ctx, &at(from, true));
        let by = vec2(200.0, 40.0);
        for off in [false, true] {
            draw_cache(&mut ctx.ui).off = off;
            let shown = pictures(&mut ctx, &at(from + by, false));
            assert_eq!(ctx.ui.dragging(), Some(slot));
            let [(there, _), (held, clip)] = shown[..] else {
                panic!("in its place and at the pointer, not {}", shown.len());
            };
            let moved = Vec2::from(held.pos) - Vec2::from(there.pos);
            assert!(moved.abs_diff_eq(by, 0.01), "{moved}");
            assert_eq!((held.size, held.color[..3].to_vec()), (there.size, vec![255; 3]));
            assert!(held.color[3] < there.color[3], "a little see-through");
            assert_eq!(clip, None, "not cut by the list it came from");
        }
    }

    /// The engine's frame loop with the simulation paused: the frame clock
    /// goes on, no ticks run, and the UI's animations play on.
    #[test]
    fn ui_animations_play_on_while_the_simulation_is_paused() {
        let mut ctx = Ctx::new(1.0 / 60.0, Vec2::new(640.0, 480.0));
        let root = ctx.ui.root().id();
        ctx.ui.push_modeless(root);
        ctx.ui
            .animate(root, UiTween::opacity(0.0).seconds(0.5).ease(Ease::LINEAR));
        ctx.time.pause();
        let mut clock = crate::time::Clock::new(60);
        for _ in 0..15 {
            let timing = clock.advance(1.0 / 60.0, ctx.time.effective_sim_speed());
            assert_eq!(timing.fixed_steps, 0, "paused: no ticks");
            ctx.time.begin_frame(timing);
            ctx.update_retained_ui();
        }
        assert_eq!(ctx.time.sim_tick(), 0);
        let opacity = ctx.ui.drawn(root).unwrap().opacity;
        assert!((opacity - 0.5).abs() < 1e-3, "a quarter second of frames: {opacity}");
        // A slowed simulation doesn't slow the UI either.
        ctx.time.resume();
        ctx.time.set_speed(0.1);
        for _ in 0..15 {
            let timing = clock.advance(1.0 / 60.0, ctx.time.effective_sim_speed());
            ctx.time.begin_frame(timing);
            ctx.update_retained_ui();
        }
        assert_eq!(ctx.ui.drawn(root).unwrap().opacity, 0.0);
        assert!((ctx.ui.clock() - 0.5).abs() < 1e-6);
    }
}
