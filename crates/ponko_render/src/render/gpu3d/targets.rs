//! What the passes draw into and bind: the scene-sized targets, the render
//! targets of target cameras and compute passes, and the sources every
//! frame bind group is made of.
//!
//! - [`Targets`] are the main view's images, all of one size (the window's
//!   times the render scale). They are made by `Renderer3D::prepare` when
//!   the size or an effect's on/off state changes (`targets_stale`) and
//!   replaced whole; the old ones are freed once the commands that used
//!   them have run. Effects' temporal history lives in them, so replacing
//!   them resets the history (see `history.rs`).
//! - [`RenderTargets`] holds the game's render target textures by id and
//!   what target cameras and compute passes need of them, made the first
//!   time one is used and dropped when the texture is freed.
//! - [`FrameSources`] holds the views bound in every frame bind group
//!   (shadow maps, sky, decal images, probe atlas). Whoever swaps one of
//!   them makes the frame bind groups again (`Renderer3D::rebind_frames`).

use super::{FrameUniform, HDR_FORMAT, PostTargets, Renderer3D, taa};
use crate::render::lights::LightTextures;
use crate::render::traffic::{MIRRORED, Mirror, NewBuffer};

/// The game's render targets, and what drawing into them takes.
#[derive(Default)]
pub(super) struct RenderTargets {
    /// Every render target's texture, by texture id.
    #[doc(hidden)]
    pub textures: Vec<(u32, wgpu::Texture)>,
    /// What target cameras need of the render targets they draw into,
    /// made the first time one does, by texture id.
    #[doc(hidden)]
    pub views: Vec<(u32, ViewTarget)>,
    /// What compute passes need of the render targets they run on, made
    /// the first time one does, by texture id.
    #[doc(hidden)]
    pub computes: Vec<(u32, ComputeState)>,
    /// Render targets compute passes can't run on (a format the fragment
    /// path can't draw into), reported once each, by texture id.
    pub(super) unrunnable: Vec<u32>,
    /// Mipmapped render targets' chains, by texture id: `None` until their
    /// levels are first made (see `target_mips.rs`).
    #[doc(hidden)]
    pub mips: Vec<(u32, Option<super::target_mips::MipChain>)>,
    /// What makes the chains, once a mipmapped target needs it.
    pub(super) mip_maker: Option<super::target_mips::MipMaker>,
    /// Mipmapped targets whose levels this frame's target camera stage
    /// makes again (indices into `mips`).
    pub(super) mips_due: Vec<usize>,
    /// Mipmapped targets written after that stage (target effects, UI
    /// panels): due next frame (texture ids).
    pub(super) mips_late: Vec<u32>,
}

impl RenderTargets {
    /// Keeps render target `id` (`texture`, in `HDR_FORMAT`), for target
    /// cameras and compute passes.
    #[doc(hidden)]
    pub fn add(&mut self, id: u32, texture: &wgpu::Texture) {
        self.textures.push((id, texture.clone()));
        if texture.mip_level_count() > 1 {
            self.mips.push((id, None));
        }
    }

    /// Notes that render target `id` was written: a mipmapped one gets its
    /// levels made again in this frame's target camera stage (`late`: in
    /// the next frame's, it was written after that).
    #[doc(hidden)]
    pub fn wrote(&mut self, id: u32, late: bool) {
        let Some(i) = self.mips.iter().position(|&(t, _)| t == id) else {
            return;
        };
        if late {
            if !self.mips_late.contains(&id) {
                self.mips_late.push(id);
            }
        } else if !self.mips_due.contains(&i) {
            self.mips_due.push(i);
        }
    }

    /// Starts a frame's list of mipmapped targets to make: those written
    /// late last frame.
    pub(super) fn begin_mips(&mut self) {
        self.mips_due.clear();
        let late = std::mem::take(&mut self.mips_late);
        for &id in &late {
            self.wrote(id, false);
        }
        self.mips_late = late;
        self.mips_late.clear();
    }

    /// Makes the chains of the targets due this frame that have none yet.
    pub(super) fn prepare_mips(&mut self, device: &wgpu::Device) {
        if self.mips_due.is_empty() {
            return;
        }
        let maker = self
            .mip_maker
            .get_or_insert_with(|| super::target_mips::MipMaker::new(device));
        for &i in &self.mips_due {
            let (id, chain) = &mut self.mips[i];
            if chain.is_none()
                && let Some((_, texture)) = self.textures.iter().find(|(t, _)| t == id)
            {
                *chain = Some(maker.chain(device, texture));
            }
        }
    }

    /// Records the levels of every target due this frame.
    pub(super) fn record_mips(&self, encoder: &mut wgpu::CommandEncoder, time: &super::PassTimer<'_, '_>) {
        let Some(maker) = &self.mip_maker else {
            return;
        };
        for &i in &self.mips_due {
            if let Some(chain) = &self.mips[i].1 {
                maker.record(encoder, chain, time);
            }
        }
    }

    /// Render target `id` was freed: target cameras and compute passes let
    /// go of it and of what they made for it.
    #[doc(hidden)]
    pub fn free(&mut self, id: u32) {
        self.textures.retain(|&(t, _)| t != id);
        self.views.retain(|&(t, _)| t != id);
        self.computes.retain(|&(t, _)| t != id);
        self.unrunnable.retain(|&t| t != id);
        self.mips.retain(|&(t, _)| t != id);
        self.mips_due.clear();
        self.mips_late.retain(|&t| t != id);
    }

    /// The index in `views` of render target `id`, made on first use.
    pub(super) fn view_target(
        &mut self,
        device: &wgpu::Device,
        id: u32,
        samples: u32,
        depth_format: wgpu::TextureFormat,
        sources: &FrameSources,
    ) -> Option<usize> {
        if let Some(i) = self.views.iter().position(|&(t, _)| t == id) {
            return Some(i);
        }
        let texture = &self.textures.iter().find(|&&(t, _)| t == id)?.1;
        let target = |label, format, usage| {
            device.create_texture(&wgpu::TextureDescriptor {
                label: Some(label),
                size: texture.size(),
                mip_level_count: 1,
                sample_count: samples,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT | usage,
                view_formats: &[],
            })
        };
        // Sampled by the camera's screen effects.
        let depth = target(
            "3d target camera depth",
            depth_format,
            wgpu::TextureUsages::TEXTURE_BINDING,
        );
        let frame_buffer = device.new_buffer(&wgpu::BufferDescriptor {
            label: Some("3d target camera frame"),
            size: size_of::<FrameUniform>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST | MIRRORED,
            mapped_at_creation: false,
        });
        let lights = LightTextures::new(device);
        let frame_bind_group = sources.bind_group(device, &frame_buffer, &lights);
        let view = ViewTarget {
            color: target("3d target camera color", HDR_FORMAT, wgpu::TextureUsages::empty())
                .create_view(&Default::default()),
            depth: depth.create_view(&Default::default()),
            depth_read: depth.create_view(&wgpu::TextureViewDescriptor {
                aspect: wgpu::TextureAspect::DepthOnly,
                ..Default::default()
            }),
            resolve: super::target_mips::first_level(texture),
            image: texture.clone(),
            frame_buffer,
            frame_mirror: Mirror::default(),
            frame_bind_group,
            lights,
            clear: None,
            effects: Vec::new(),
            effect_targets: None,
        };
        self.views.push((id, view));
        Some(self.views.len() - 1)
    }

    /// The index in `computes` of render target `id`, made on first use:
    /// for compute shaders with `layout` (a storage-texture scratch), or
    /// as a fragment pass with `fragment`'s (a render-attachment scratch
    /// and the copy back; see `compute_fragment.rs`). `None` for a target
    /// that isn't one, or neither layout; a target whose format the
    /// fragment path can't draw into is reported once and skipped.
    pub(super) fn compute_state(
        &mut self,
        device: &wgpu::Device,
        id: u32,
        layout: Option<&wgpu::BindGroupLayout>,
        fragment: Option<&super::compute_fragment::FragmentCompute>,
    ) -> Option<usize> {
        if let Some(i) = self.computes.iter().position(|&(t, _)| t == id) {
            return Some(i);
        }
        let texture = &self.textures.iter().find(|&&(t, _)| t == id)?.1;
        let as_fragments = layout.is_none();
        let layout = layout.or(fragment.map(|f| &f.state_layout))?;
        if as_fragments && let Err(message) = super::compute_fragment::fragment_target_format(texture.format()) {
            if !self.unrunnable.contains(&id) {
                self.unrunnable.push(id);
                crate::render::traffic::warn(&format!(
                    "ponko: compute passes on render target {id} are skipped: {message}"
                ));
            }
            return None;
        }
        let scratch = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("3d compute scratch"),
            size: texture.size(),
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: HDR_FORMAT,
            usage: if as_fragments {
                wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING
            } else {
                wgpu::TextureUsages::STORAGE_BINDING | wgpu::TextureUsages::COPY_SRC
            },
            view_formats: &[],
        });
        let scratch_view = scratch.create_view(&Default::default());
        let first_level = super::target_mips::first_level(texture);
        let mut entries = vec![wgpu::BindGroupEntry {
            binding: 0,
            resource: wgpu::BindingResource::TextureView(&first_level),
        }];
        if !as_fragments {
            entries.push(wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::TextureView(&scratch_view),
            });
        }
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("3d compute"),
            layout,
            entries: &entries,
        });
        let fragment = as_fragments.then(|| super::compute_fragment::FragmentTargets {
            copy_group: device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("3d compute copy back"),
                layout,
                entries: &[wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&scratch_view),
                }],
            }),
            scratch_view,
            target_view: first_level,
        });
        let state = ComputeState {
            target: texture.clone(),
            scratch,
            group,
            fragment,
        };
        self.computes.push((id, state));
        Some(self.computes.len() - 1)
    }
}

impl Renderer3D {
    /// Binds decal texture array `id` (`None`: the stand-in) in the frame
    /// bind groups' source. True when it changed, so they must be remade.
    pub(super) fn bind_decal_array(&mut self, id: Option<u32>) -> bool {
        let id = id.filter(|&id| (id as usize) < self.resources.arrays.len());
        if !self.frame_sources.decals || id == self.decal_array {
            return false;
        }
        self.decal_array = id;
        if let Some(id) = id {
            self.frame_sources.decal_view = self.resources.arrays[id as usize].clone();
        } else {
            self.frame_sources.decal_view = self.no_decal_view.clone();
        }
        true
    }

    /// Makes every frame bind group again (the main view's and each target
    /// camera's) from `frame_sources`, after a shadow map changed.
    pub(super) fn rebind_frames(&mut self, device: &wgpu::Device) {
        self.frame_bind_group = self.frame_sources.bind_group(device, &self.frame_buffer, &self.lights);
        if let Some(fragment) = &mut self.fragment_compute {
            fragment.frame_group =
                self.frame_sources
                    .texel_bind_group(device, &fragment.frame_layout, &self.frame_buffer, &self.lights);
        }
        for (_, target) in &mut self.render_targets.views {
            target.frame_bind_group = self
                .frame_sources
                .bind_group(device, &target.frame_buffer, &target.lights);
        }
        self.rebind_view_model(device);
        self.rebind_gi(device);
    }

    /// Makes global illumination's probe views' frame bind groups again.
    pub(super) fn rebind_gi(&mut self, device: &wgpu::Device) {
        if let Some(gi) = &mut self.gi {
            gi.set_sky(device, &self.frame_sources.sky_view, &self.frame_sources.sky_sampler);
            let (buffers, lights, sources) = (&gi.face_buffers, &gi.lights, &self.frame_sources);
            for shadow in &mut gi.shadows {
                shadow.face_groups = buffers
                    .iter()
                    .map(|b| sources.bind_group_shadowed(device, b, lights, &shadow.array))
                    .collect();
            }
        }
    }

    /// Whether the targets were made for other settings than these: a
    /// different size (window or render scale), or an effect switched on or
    /// off, or another MSAA count. Pipelines and attachments must agree on
    /// samples; histories must agree on the scene size. A presentation
    /// interruption sets targets to None, forcing this same reset contract.
    /// They are then made again, and the history with them.
    pub(super) fn targets_stale(
        &self,
        size: (u32, u32),
        post: &crate::d3::Post,
        ao_on: bool,
        (upscaled, window): (bool, (u32, u32)),
    ) -> bool {
        self.targets.as_ref().is_none_or(|t| {
            t.size != size
                || t.samples != self.samples
                || t.depth.texture().format() != self.shaders.depth_format()
                || t.ao.is_some() != self.screen.ao_enabled
                || t.ao
                    .as_ref()
                    .is_some_and(|a| a.half != (post.ao_half_resolution && ao_on))
                || t.ao.as_ref().is_some_and(|a| a.temporal != (post.ao_temporal && ao_on))
                || t.ssr.is_some() != self.screen.ssr_on
                || t.ssr
                    .as_ref()
                    .is_some_and(|s| s.coarse_depth().is_some() != self.screen.ssr_thin)
                || t.taa.is_some() != (self.screen.taa_on && !self.screen.upscale_on)
                || t.upscaler.as_ref().map(|u| u.size) != self.screen.upscale_on.then_some(window)
                || t.velocity.is_some() != self.screen.velocity_on
                || t.depth_copy.is_some() != self.depth_copy.is_some()
                || t.shafts.as_ref().map(|s| s.scale) != self.screen.shafts
                || t.post.stale(&self.post, upscaled)
        })
    }

    /// Points the reactive mask at this frame's scene copy and lit frame,
    /// which the refraction copy may have just changed.
    pub(super) fn prepare_reactive_mask(&mut self, device: &wgpu::Device) {
        let taa = self.screen.taa_on;
        if !self.masks_reactive() {
            return;
        }
        let Some(targets) = &mut self.targets else { return };
        let opaque = targets
            .refraction()
            .map_or(&targets.scene_texture, |r| &r.texture)
            .clone();
        let lit = targets.lit_texture(taa).clone();
        if let Some(mask) = &mut targets.reactive {
            mask.prepare(device, &opaque, &lit);
        }
    }

    /// Prepare the refraction image only for a view with a refractive draw.
    pub(super) fn prepare_refraction_copy(&mut self, device: &wgpu::Device) {
        // GL keeps the original one-level copy. Its texture views can't
        // sample one mip while rendering to another on the same image.
        let active = self.needs_refraction();
        let Some(targets) = &mut self.targets else { return };
        targets.refraction_active = active;
        if !active || self.float_depth || targets.refraction.is_some() {
            return;
        }
        let size = targets.scene_texture.size();
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("opaque refraction image"),
            size,
            mip_level_count: crate::render::mips::levels(size.width, size.height).min(7),
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: HDR_FORMAT,
            usage: wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::COPY_DST
                | wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        });
        let scene = scene_bind_group(
            device,
            &self.scene_layout,
            &texture.create_view(&Default::default()),
            // Like the scene's own group: the copy where the pass has one.
            targets.depth_copy.as_ref().map_or(&targets.depth_read, |c| &c.view),
            self.scene_depth_sampler.as_ref(),
            self.no_spread.as_ref(),
            targets.shafts.as_ref().map(|s| &s.view).or(self.no_shafts.as_ref()),
        );
        let maker = self
            .render_targets
            .mip_maker
            .get_or_insert_with(|| super::target_mips::MipMaker::new(device));
        let mips = maker.chain(device, &texture);
        targets.refraction = Some(RefractionCopy { texture, scene, mips });
    }

    /// Makes the scene-sized targets for `size` and the effects that are on
    /// this frame (decided earlier in `prepare`).
    pub(super) fn make_targets(
        &self,
        device: &wgpu::Device,
        size: (u32, u32),
        (upscaled, window): (bool, (u32, u32)),
    ) -> Targets {
        let texture = |label, format, samples, usage| {
            device.create_texture(&wgpu::TextureDescriptor {
                label: Some(label),
                size: wgpu::Extent3d {
                    width: size.0,
                    height: size.1,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: samples,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage,
                view_formats: &[],
            })
        };
        let target = |label, format, samples, usage| {
            texture(label, format, samples, wgpu::TextureUsages::RENDER_ATTACHMENT | usage)
                .create_view(&Default::default())
        };
        let none = wgpu::TextureUsages::empty();
        let hdr_texture = texture(
            "3d hdr",
            HDR_FORMAT,
            1,
            wgpu::TextureUsages::RENDER_ATTACHMENT
                | wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::COPY_SRC,
        );
        let hdr = hdr_texture.create_view(&Default::default());
        let scene_texture = texture(
            "3d scene copy",
            HDR_FORMAT,
            1,
            wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::COPY_DST
                | wgpu::TextureUsages::RENDER_ATTACHMENT,
        );
        let scene_view = scene_texture.create_view(&Default::default());
        // With stencil bits once a material has a stencil (see `stencil.rs`);
        // everything that reads it reads its depth only.
        let depth_texture = texture(
            "3d depth",
            self.shaders.depth_format(),
            self.samples,
            wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
        );
        let depth = depth_texture.create_view(&Default::default());
        let depth_read = depth_texture.create_view(&wgpu::TextureViewDescriptor {
            aspect: wgpu::TextureAspect::DepthOnly,
            ..Default::default()
        });
        // Where the transparent pass can't sample the depth it tests
        // against (the GL backend), it samples a copy.
        let depth_copy = self.depth_copy.as_ref().map(|c| c.target(device, &depth_read, size));
        // The light shafts' own image, while their pass is on: every
        // surface drawn after the prepass reads it.
        let shafts = self
            .shaft_pass
            .as_ref()
            .filter(|p| self.screen.shafts == Some(p.scale))
            .map(|p| p.targets(device, size, &depth_read));
        let shaft_view = shafts.as_ref().map(|s| &s.view).or(self.no_shafts.as_ref());
        let scene = scene_bind_group(
            device,
            &self.scene_layout,
            &scene_view,
            depth_copy.as_ref().map_or(&depth_read, |c| &c.view),
            self.scene_depth_sampler.as_ref(),
            self.no_spread.as_ref(),
            shaft_view,
        );
        let scene_of_hdr = scene_bind_group(
            device,
            &self.scene_layout,
            &hdr,
            &depth_read,
            self.scene_depth_sampler.as_ref(),
            self.no_spread.as_ref(),
            self.no_shafts.as_ref(),
        );
        let velocity = self
            .screen
            .velocity_on
            .then(|| taa::VelocityTargets::new(device, size, self.samples));
        let taa = self
            .screen
            .taa
            .as_ref()
            .filter(|_| self.screen.taa_on && !self.screen.upscale_on)
            .map(|t| t.targets(device, size, velocity.as_ref().unwrap().velocity(), &depth_read));
        let lit = match &taa {
            Some(t) => &t.input_view,
            None => &hdr,
        };
        let ssr = self.screen.ssr.as_ref().filter(|_| self.screen.ssr_on).map(|s| {
            s.targets(
                device,
                size,
                &depth_read,
                lit,
                self.screen.ao_enabled,
                self.no_spread.is_some(),
                self.screen.ssr_thin,
                self.samples,
            )
        });
        // With reflections, GTAO writes the first level of their image.
        let ao = self.screen.ao.as_ref().filter(|_| self.screen.ao_enabled).map(|ao| {
            ao.targets(
                device,
                size,
                &depth_read,
                &self.post.black,
                ssr.as_ref().map(|s| (&s.ao, s.spread().1)),
                velocity.as_ref().map(|v| v.velocity()).unwrap_or(&self.post.black),
            )
        });
        // The opaque pass reads both from its scene color slot (see `ssr.rs`).
        let screen = ssr.as_ref().map(|s| &s.screen).or(ao.as_ref().map(|a| &a.output));
        // With the light shafts' pass, the opaque pass reads its image too
        // (and, without either of those, the black stand-in for them).
        let opaque_scene = (screen.is_some() || shafts.is_some()).then(|| {
            scene_bind_group(
                device,
                &self.scene_layout,
                screen.unwrap_or(&self.no_scene_color),
                &self.dummy_depth,
                self.scene_depth_sampler.as_ref(),
                // The reflections' spread, where the opaque pass reads it.
                self.no_spread
                    .as_ref()
                    .map(|stand_in| ssr.as_ref().map_or(stand_in, |s| s.spread().1)),
                shaft_view,
            )
        });
        let post = self.post.targets(device, size, upscaled, &hdr, &scene_view);
        let reactive = self
            .reactive_pass
            .as_ref()
            .filter(|_| self.screen.upscale_on)
            .map(|p| p.mask(device, size));
        // The temporal upscaler reads the tone mapped frame the scaling
        // pass would have stretched.
        let upscaler = self
            .screen
            .taa
            .as_ref()
            .filter(|_| self.screen.upscale_on)
            .zip(post.upscaled())
            .zip(reactive.as_ref())
            .map(|((t, input), mask)| {
                // The picture so far, where the window's size is the same.
                let kept = self
                    .targets
                    .as_ref()
                    .and_then(|t| t.upscaler.as_ref())
                    .filter(|u| u.size == window)
                    .map(|u| u.histories());
                t.upscale_targets(
                    device,
                    (window, kept),
                    input,
                    velocity.as_ref().unwrap().velocity(),
                    &depth_read,
                    &mask.view,
                )
            });
        Targets {
            samples: self.samples,
            upscaler,
            ao,
            ssr,
            opaque_scene,
            shafts,
            taa,
            velocity,
            reactive,
            post,
            color: target("3d color", HDR_FORMAT, self.samples, none),
            depth,
            depth_read,
            hdr_texture,
            scene_texture,
            refraction: None,
            refraction_active: false,
            scene,
            depth_copy,
            scene_of_hdr,
            scene_view,
            hdr,
            size,
        }
    }
}

/// Scene-sized targets: the window's size times `Post::render_scale`.
#[doc(hidden)]
pub struct Targets {
    #[doc(hidden)]
    pub samples: u32,
    #[doc(hidden)]
    pub ao: Option<crate::render::screen::AoTargets>,
    #[doc(hidden)]
    pub ssr: Option<crate::render::ssr::SsrTargets>,
    /// With GTAO, screen-space reflections or the light shafts' pass: what
    /// the opaque pass reads them by (its scene bind group).
    pub(super) opaque_scene: Option<wgpu::BindGroup>,
    /// With the light shafts' own pass: its image (see `shafts.rs`).
    #[doc(hidden)]
    pub shafts: Option<super::shafts::ShaftTargets>,
    /// With temporal antialiasing: the lit frame's image, history and motion.
    #[doc(hidden)]
    pub taa: Option<crate::render::taa::TaaTargets>,
    #[doc(hidden)]
    pub velocity: Option<crate::render::taa::VelocityTargets>,
    /// With the temporal upscaler: how much see-through surfaces changed
    /// each pixel (`reactive.rs`).
    pub(super) reactive: Option<super::reactive::ReactiveMask>,
    /// With the temporal upscaler: its window-sized histories (instead of
    /// `taa`).
    #[doc(hidden)]
    pub upscaler: Option<crate::render::taa::UpscaleTargets>,
    /// The post chain's images (see `post.rs`).
    #[doc(hidden)]
    pub post: PostTargets,
    /// Multisampled HDR color, resolved into `hdr`.
    #[doc(hidden)]
    pub color: wgpu::TextureView,
    #[doc(hidden)]
    pub hdr: wgpu::TextureView,
    pub(super) hdr_texture: wgpu::Texture,
    /// A copy of the opaque scene, for transparent shaders that read it.
    #[doc(hidden)]
    pub scene_texture: wgpu::Texture,
    /// Lazily allocated per view, retained so a moving camera does not
    /// allocate images each time a refractive model comes into view.
    refraction: Option<RefractionCopy>,
    pub(super) refraction_active: bool,
    /// The scene bind group of the transparent pass: `scene_texture` and
    /// `depth` (or its copy, `depth_copy`).
    #[doc(hidden)]
    pub scene: wgpu::BindGroup,
    /// On the GL backend: the copy of `depth` the transparent pass reads.
    #[doc(hidden)]
    pub depth_copy: Option<super::depth_copy::DepthCopyTarget>,
    /// `scene_texture` as a render target: screen effects swap between it
    /// and `hdr` (ping-pong), each reading one and writing the other.
    pub(super) scene_view: wgpu::TextureView,
    /// The scene bind group reading `hdr` (and `depth`), for effects.
    pub(super) scene_of_hdr: wgpu::BindGroup,
    /// Multisampled depth, written by the prepass: the attachment (with
    /// the stencil, when the scene depth has one).
    #[doc(hidden)]
    pub depth: wgpu::TextureView,
    /// `depth`'s depth alone, as the passes that sample it read it.
    pub(super) depth_read: wgpu::TextureView,
    #[doc(hidden)]
    pub size: (u32, u32),
}

#[doc(hidden)]
pub struct RefractionCopy {
    #[doc(hidden)]
    pub texture: wgpu::Texture,
    #[doc(hidden)]
    pub scene: wgpu::BindGroup,
    #[doc(hidden)]
    pub mips: super::target_mips::MipChain,
}

impl Targets {
    /// The HDR copy with roughness levels for this frame, if needed.
    #[doc(hidden)]
    pub fn refraction(&self) -> Option<&RefractionCopy> {
        self.refraction.as_ref().filter(|_| self.refraction_active)
    }
    /// What the 3D passes resolve the lit frame into: `hdr`, or with
    /// temporal antialiasing its input image (the resolve then writes `hdr`).
    pub(super) fn lit_view(&self, taa: bool) -> &wgpu::TextureView {
        match &self.taa {
            Some(t) if taa => &t.input_view,
            _ => &self.hdr,
        }
    }

    pub(super) fn lit_texture(&self, taa: bool) -> &wgpu::Texture {
        match &self.taa {
            Some(t) if taa => &t.input,
            _ => &self.hdr_texture,
        }
    }
}

/// The shared parts of every frame bind group: the shadow map and the sky.
#[doc(hidden)]
pub struct FrameSources {
    #[doc(hidden)]
    pub layout: wgpu::BindGroupLayout,
    pub(super) shadow_view: wgpu::TextureView,
    /// Point and spot lights' shadow views (a 1x1 stand-in until a light
    /// first casts shadows).
    pub(super) light_shadow_view: wgpu::TextureView,
    pub(super) shadow_sampler: wgpu::Sampler,
    pub(super) sky_view: wgpu::TextureView,
    pub(super) sky_sampler: wgpu::Sampler,
    /// Whether the layout has the decal images (see `supports_decals`).
    #[doc(hidden)]
    pub decals: bool,
    /// The decal images: a stand-in until the game sets some.
    pub(super) decal_view: wgpu::TextureView,
    pub(super) decal_sampler: wgpu::Sampler,
    /// Whether the layout has global illumination's probes (see
    /// `supports_gi`), and their atlas: a stand-in while it's off.
    #[doc(hidden)]
    pub gi: bool,
    pub(super) gi_view: wgpu::TextureView,
    /// Whether the layout has the terrain height map (see
    /// `GpuLimits::terrain_height`), and its image: a stand-in until the
    /// game makes one.
    #[doc(hidden)]
    pub height: bool,
    pub(super) height_view: wgpu::TextureView,
}

impl FrameSources {
    #[doc(hidden)]
    pub fn bind_group(&self, device: &wgpu::Device, frame: &wgpu::Buffer, lights: &LightTextures) -> wgpu::BindGroup {
        self.bind_group_shadowed(device, frame, lights, &self.shadow_view)
    }

    /// [`bind_group`](Self::bind_group) with another sun shadow map (global
    /// illumination's probe views have their own).
    pub(super) fn bind_group_shadowed(
        &self,
        device: &wgpu::Device,
        frame: &wgpu::Buffer,
        lights: &LightTextures,
        shadow: &wgpu::TextureView,
    ) -> wgpu::BindGroup {
        self.entries_in(device, frame, lights, shadow, None)
    }

    /// The frame bind group: in the frame layout, or in `texel_layout`
    /// without the binding texture compute passes leave out.
    fn entries_in(
        &self,
        device: &wgpu::Device,
        frame: &wgpu::Buffer,
        lights: &LightTextures,
        shadow: &wgpu::TextureView,
        texel_layout: Option<&wgpu::BindGroupLayout>,
    ) -> wgpu::BindGroup {
        let mut entries = vec![
            wgpu::BindGroupEntry {
                binding: 0,
                resource: frame.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::TextureView(shadow),
            },
            wgpu::BindGroupEntry {
                binding: 2,
                resource: wgpu::BindingResource::Sampler(&self.shadow_sampler),
            },
            wgpu::BindGroupEntry {
                binding: 3,
                resource: wgpu::BindingResource::TextureView(&self.sky_view),
            },
            wgpu::BindGroupEntry {
                binding: 4,
                resource: wgpu::BindingResource::Sampler(&self.sky_sampler),
            },
            wgpu::BindGroupEntry {
                binding: 5,
                resource: wgpu::BindingResource::TextureView(&lights.records_view),
            },
            wgpu::BindGroupEntry {
                binding: 6,
                resource: wgpu::BindingResource::TextureView(&lights.indices_view),
            },
            wgpu::BindGroupEntry {
                binding: 7,
                resource: wgpu::BindingResource::TextureView(&self.light_shadow_view),
            },
        ];
        if self.decals {
            entries.extend(decal_entries(&self.decal_view, &self.decal_sampler));
        }
        if self.gi {
            entries.push(wgpu::BindGroupEntry {
                binding: 10,
                resource: wgpu::BindingResource::TextureView(&self.gi_view),
            });
        }
        if self.height {
            entries.push(wgpu::BindGroupEntry {
                binding: TERRAIN_HEIGHT_BINDING,
                resource: wgpu::BindingResource::TextureView(&self.height_view),
            });
        }
        if let Some(layout) = texel_layout {
            // Texture compute passes run as fragments: without the light
            // shadow atlas (see `TEXEL_PASSES_LEAVE_OUT`).
            entries.retain(|e| e.binding != TEXEL_PASSES_LEAVE_OUT);
            return device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("3d frame for compute as fragments"),
                layout,
                entries: &entries,
            });
        }
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("3d frame"),
            layout: &self.layout,
            entries: &entries,
        })
    }

    /// The main view's frame bindings for texture compute passes run as
    /// fragment passes, in `layout` (the frame layout without
    /// [`TEXEL_PASSES_LEAVE_OUT`]; see `compute_fragment.rs`).
    pub(super) fn texel_bind_group(
        &self,
        device: &wgpu::Device,
        layout: &wgpu::BindGroupLayout,
        frame: &wgpu::Buffer,
        lights: &LightTextures,
    ) -> wgpu::BindGroup {
        self.entries_in(device, frame, lights, &self.shadow_view, Some(layout))
    }
}

/// Where the terrain height map is in a frame bind group (group 0).
pub(super) const TERRAIN_HEIGHT_BINDING: u32 = 11;

/// The frame binding texture compute passes leave out, compute shaders and
/// fragments alike: the light shadow atlas, which lights nothing there. With
/// it, a pass's own target would be the 17th sampled texture of its stage,
/// one more than WebGPU's and WebGL2's 16.
pub(super) const TEXEL_PASSES_LEAVE_OUT: u32 = 7;

/// The decal images' bindings in a frame bind group.
pub(super) fn decal_entries<'a>(
    view: &'a wgpu::TextureView,
    sampler: &'a wgpu::Sampler,
) -> [wgpu::BindGroupEntry<'a>; 2] {
    [
        wgpu::BindGroupEntry {
            binding: 8,
            resource: wgpu::BindingResource::TextureView(view),
        },
        wgpu::BindGroupEntry {
            binding: 9,
            resource: wgpu::BindingResource::Sampler(sampler),
        },
    ]
}

/// A render target a target camera draws into: multisampled color and
/// depth of its size, resolved into the target's texture, and its own
/// frame uniform.
pub(super) struct ViewTarget {
    #[doc(hidden)]
    pub color: wgpu::TextureView,
    #[doc(hidden)]
    pub depth: wgpu::TextureView,
    /// `depth`'s depth alone, as its screen effects sample it.
    pub(super) depth_read: wgpu::TextureView,
    /// The first level of the render target's texture.
    #[doc(hidden)]
    pub resolve: wgpu::TextureView,
    /// The render target's texture.
    #[doc(hidden)]
    pub image: wgpu::Texture,
    /// This frame's background: `None` for the frame's clear colour and
    /// sky (`TargetCamera::clear`).
    #[doc(hidden)]
    pub clear: Option<wgpu::Color>,
    /// This frame's screen effects, in order: (effect, material slot).
    #[doc(hidden)]
    pub effects: Vec<(u32, u32)>,
    /// What its screen effects read and write, made the first time it has
    /// some.
    pub(super) effect_targets: Option<ViewEffects>,
    pub(super) frame_buffer: wgpu::Buffer,
    /// What `frame_buffer` holds (see `sync_frame`).
    pub(super) frame_mirror: Mirror,
    pub(super) frame_bind_group: wgpu::BindGroup,
    #[doc(hidden)]
    pub lights: LightTextures,
}

/// What a target camera's screen effects swap its picture with: a scratch
/// texture of its size, and the scene bind groups reading the picture or
/// the scratch, each with the camera's depth.
pub(super) struct ViewEffects {
    #[doc(hidden)]
    pub scratch: wgpu::Texture,
    pub(super) scratch_view: wgpu::TextureView,
    #[doc(hidden)]
    pub of_image: wgpu::BindGroup,
    pub(super) of_scratch: wgpu::BindGroup,
}

impl ViewEffects {
    /// What `target`'s screen effects need: a scratch of its size, and the
    /// scene bind groups (of `layout`) reading its picture or the scratch.
    #[doc(hidden)]
    pub fn new(
        device: &wgpu::Device,
        layout: &wgpu::BindGroupLayout,
        target: &ViewTarget,
        depth_sampler: Option<&wgpu::Sampler>,
        spread: Option<&wgpu::TextureView>,
        shafts: Option<&wgpu::TextureView>,
    ) -> Self {
        let scratch = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("3d target camera effect scratch"),
            size: wgpu::Extent3d {
                depth_or_array_layers: 1,
                ..target.image.size()
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: HDR_FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                | wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let scratch_view = scratch.create_view(&Default::default());
        let of = |color| scene_bind_group(device, layout, color, &target.depth_read, depth_sampler, spread, shafts);
        Self {
            of_image: of(&target.resolve),
            of_scratch: of(&scratch_view),
            scratch,
            scratch_view,
        }
    }
}

/// A render target compute passes run on: the scratch texture each pass
/// writes (then copied back into the target) and its bind group.
pub(super) struct ComputeState {
    #[doc(hidden)]
    pub target: wgpu::Texture,
    #[doc(hidden)]
    pub scratch: wgpu::Texture,
    #[doc(hidden)]
    pub group: wgpu::BindGroup,
    /// Where passes run as fragment passes (no compute shaders): the views
    /// they draw into and the copy back's bind group.
    #[doc(hidden)]
    pub fragment: Option<super::compute_fragment::FragmentTargets>,
}

/// The frame's bindings (group 0) as material shaders see them. The
/// shadow and sky-texture passes bind the frame at a dynamic offset (one
/// per cascade) and stand-ins for the shadow map and sky, which they draw
/// into: a material shader that reads them (from `surface`, which runs
/// for cut-outs' alpha) must build there too.
pub(super) fn frame_entries(
    stages: wgpu::ShaderStages,
    per_cascade: bool,
    decals: bool,
    gi: bool,
    height: bool,
) -> Vec<wgpu::BindGroupLayoutEntry> {
    let mut entries = vec![
        wgpu::BindGroupLayoutEntry {
            binding: 0,
            visibility: stages,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Uniform,
                has_dynamic_offset: per_cascade,
                min_binding_size: per_cascade
                    .then(|| wgpu::BufferSize::new(size_of::<FrameUniform>() as u64))
                    .flatten(),
            },
            count: None,
        },
        wgpu::BindGroupLayoutEntry {
            binding: 1,
            visibility: stages,
            ty: wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Depth,
                view_dimension: wgpu::TextureViewDimension::D2Array,
                multisampled: false,
            },
            count: None,
        },
        wgpu::BindGroupLayoutEntry {
            binding: 2,
            visibility: stages,
            ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Comparison),
            count: None,
        },
        wgpu::BindGroupLayoutEntry {
            binding: 3,
            visibility: stages,
            ty: wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Float { filterable: true },
                view_dimension: wgpu::TextureViewDimension::D2,
                multisampled: false,
            },
            count: None,
        },
        wgpu::BindGroupLayoutEntry {
            binding: 4,
            visibility: stages,
            ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
            count: None,
        },
        wgpu::BindGroupLayoutEntry {
            binding: 5,
            visibility: stages,
            ty: wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Float { filterable: false },
                view_dimension: wgpu::TextureViewDimension::D2,
                multisampled: false,
            },
            count: None,
        },
        wgpu::BindGroupLayoutEntry {
            binding: 6,
            visibility: stages,
            ty: wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Uint,
                view_dimension: wgpu::TextureViewDimension::D2,
                multisampled: false,
            },
            count: None,
        },
        // Not in compute passes, which would go over WebGPU's 16 sampled
        // textures per stage; they light nothing.
        wgpu::BindGroupLayoutEntry {
            binding: 7,
            visibility: stages - wgpu::ShaderStages::COMPUTE,
            ty: wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Depth,
                view_dimension: wgpu::TextureViewDimension::D2,
                multisampled: false,
            },
            count: None,
        },
    ];
    if decals {
        // Projected decals' images: the 17th sampled texture of the mesh
        // pipelines, so only where the device has it. Fragment only.
        entries.push(wgpu::BindGroupLayoutEntry {
            binding: 8,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Float { filterable: true },
                view_dimension: wgpu::TextureViewDimension::D2Array,
                multisampled: false,
            },
            count: None,
        });
        entries.push(wgpu::BindGroupLayoutEntry {
            binding: 9,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
            count: None,
        });
    }
    if gi {
        // Global illumination's probes: the 18th sampled texture (see
        // `supports_gi`). Fragment only.
        entries.push(wgpu::BindGroupLayoutEntry {
            binding: 10,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Float { filterable: true },
                view_dimension: wgpu::TextureViewDimension::D2,
                multisampled: false,
            },
            count: None,
        });
    }
    if height {
        // The terrain height map (see `terrain_height.rs`): the last of the
        // mesh pipelines' sampled textures (see `GpuLimits::terrain_height`).
        // Read with `textureLoad`, so not filtered (32-bit floats aren't on
        // every device), and in the vertex stage too, where a custom
        // material places geometry on the ground. Not in compute passes,
        // which would go over WebGPU's 16 sampled textures per stage.
        entries.push(wgpu::BindGroupLayoutEntry {
            binding: TERRAIN_HEIGHT_BINDING,
            visibility: stages - wgpu::ShaderStages::COMPUTE,
            ty: wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Float { filterable: false },
                view_dimension: wgpu::TextureViewDimension::D2,
                multisampled: false,
            },
            count: None,
        });
    }
    entries
}

/// What transparent shaders read of the scene behind them.
pub(in crate::render) fn scene_bind_group(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    color: &wgpu::TextureView,
    depth: &wgpu::TextureView,
    depth_sampler: Option<&wgpu::Sampler>,
    spread: Option<&wgpu::TextureView>,
    shafts: Option<&wgpu::TextureView>,
) -> wgpu::BindGroup {
    let mut entries = vec![
        wgpu::BindGroupEntry {
            binding: 0,
            resource: wgpu::BindingResource::TextureView(color),
        },
        wgpu::BindGroupEntry {
            binding: 1,
            resource: wgpu::BindingResource::TextureView(depth),
        },
    ];
    // The GL backend samples the depth (see `shaders::reads_depth_as_float`).
    if let Some(sampler) = depth_sampler {
        entries.push(wgpu::BindGroupEntry {
            binding: 2,
            resource: wgpu::BindingResource::Sampler(sampler),
        });
    }
    // With a texture slot for it: the reflections' spread image, or its
    // stand-in (see `GpuLimits::reflection_spread`).
    if let Some(spread) = spread {
        entries.push(wgpu::BindGroupEntry {
            binding: 3,
            resource: wgpu::BindingResource::TextureView(spread),
        });
    }
    // With a texture slot for it: the light shafts' image, or its stand-in
    // (see `GpuLimits::light_shaft_pass`).
    if let Some(shafts) = shafts {
        entries.push(wgpu::BindGroupEntry {
            binding: 4,
            resource: wgpu::BindingResource::TextureView(shafts),
        });
    }
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("3d scene"),
        layout,
        entries: &entries,
    })
}

impl RenderTargets {
    /// Counts the game's render targets as textures, and what target
    /// cameras and compute passes made for them as frame targets (their
    /// frame uniforms and light grids as other memory; see `memory.rs`).
    #[doc(hidden)]
    pub fn tally_memory(&self, t: &mut crate::render::memory::MemoryTally) {
        use crate::render::memory::MemoryClass as C;
        for (_, texture) in &self.textures {
            t.texture(C::Textures, "render target", texture);
        }
        for (_, view) in &self.views {
            t.view(C::FrameTargets, "target camera color", &view.color);
            t.view(C::FrameTargets, "target camera depth", &view.depth);
            if let Some(effects) = &view.effect_targets {
                t.texture(C::FrameTargets, "target camera effect scratch", &effects.scratch);
            }
            t.buffer(C::Other, "target camera frame uniforms", &view.frame_buffer);
            view.lights.tally_memory(t, C::Other);
        }
        for (_, compute) in &self.computes {
            t.texture(C::FrameTargets, "3d compute scratch", &compute.scratch);
        }
    }
}

impl Targets {
    /// Counts the scene-sized targets and those of the effects that are on
    /// as frame targets (see `memory.rs`).
    #[doc(hidden)]
    pub fn tally_memory(&self, t: &mut crate::render::memory::MemoryTally) {
        use crate::render::memory::MemoryClass as C;
        for (label, view) in [
            ("3d color", &self.color),
            ("3d hdr", &self.hdr),
            ("3d scene copy", &self.scene_view),
            ("3d depth", &self.depth),
        ] {
            t.view(C::FrameTargets, label, view);
        }
        if let Some(refraction) = &self.refraction {
            t.texture(C::FrameTargets, "opaque refraction image", &refraction.texture);
        }
        if let Some(copy) = &self.depth_copy {
            t.view(C::FrameTargets, "depth copy", &copy.view);
        }
        if let Some(upscaler) = &self.upscaler {
            upscaler.tally_memory(t);
        }
        if let Some(taa) = &self.taa {
            taa.tally_memory(t);
        }
        if let Some(velocity) = &self.velocity {
            velocity.tally_memory(t);
        }
        if let Some(reactive) = &self.reactive {
            t.texture(C::FrameTargets, "reactive mask", &reactive.texture);
        }
        if let Some(ao) = &self.ao {
            ao.tally_memory(t);
        }
        if let Some(ssr) = &self.ssr {
            ssr.tally_memory(t);
        }
        if let Some(shafts) = &self.shafts {
            t.view(C::FrameTargets, "light shafts", &shafts.view);
        }
        self.post.tally_memory(t);
    }
}
