//! KarUI: `backdrop-filter: blur()` and `filter: blur()` (gpui `BackdropBlur` / `BlurLayer`).
//!
//! A blur is a separable Gaussian over a region of a texture, in up to three passes:
//! an optional box downsample (for sigmas above [`MAX_SIGMA_TEXELS`] texels, so large blurs
//! cost about the same as small ones), a horizontal pass into a small texture, and a vertical
//! pass drawn onto the render target. For a backdrop blur the region is first copied out of
//! the render target and the vertical pass mixes the blur over the original pixels inside the
//! node's rounded box. For a blur layer the region is read from a transparent texture the
//! layer's scene was drawn into, and the vertical pass blends it over the target.
//!
//! Nothing here is created until a frame has a blur, and the textures are dropped again after
//! a frame that used none of them.

use std::num::NonZeroU64;

use bytemuck::{Pod, Zeroable};
use gpui::{BackdropBlur, BlurLayer, Bounds, ScaledPixels, blur_extent};

/// Above this standard deviation (in texels) a blur first downsamples its region.
const MAX_SIGMA_TEXELS: f32 = 4.0;
/// Pooled textures are rounded up to this size, so moving or resizing a blurred box rarely
/// allocates.
const POOL_GRANULE: u32 = 32;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable, Default)]
pub(crate) struct BlurParams {
    dst: [f32; 4],
    target_size: [f32; 2],
    src_scale: f32,
    sigma: f32,
    src_offset: [f32; 2],
    direction: [f32; 2],
    src_min: [f32; 2],
    src_max: [f32; 2],
    shape: [f32; 4],
    radii: [f32; 4],
    clip: [f32; 4],
    orig_offset: [f32; 2],
    opacity: f32,
    taps: f32,
    transparent_edges: f32,
    pad: [f32; 3],
}

/// An integer pixel rectangle in a render target.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct PixelRect {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

impl PixelRect {
    /// The pixels `bounds` touches, within a `width` x `height` target; `None` when empty.
    pub fn covering(bounds: Bounds<ScaledPixels>, width: u32, height: u32) -> Option<Self> {
        let x0 = bounds.origin.x.0.floor().max(0.0);
        let y0 = bounds.origin.y.0.floor().max(0.0);
        let x1 = (bounds.origin.x.0 + bounds.size.width.0).ceil().min(width as f32);
        let y1 = (bounds.origin.y.0 + bounds.size.height.0).ceil().min(height as f32);
        (x1 > x0 && y1 > y0).then(|| Self {
            x: x0 as u32,
            y: y0 as u32,
            width: (x1 - x0) as u32,
            height: (y1 - y0) as u32,
        })
    }

    pub fn origin(&self) -> [f32; 2] {
        [self.x as f32, self.y as f32]
    }

    fn as_vec4(&self) -> [f32; 4] {
        [
            self.x as f32,
            self.y as f32,
            self.width as f32,
            self.height as f32,
        ]
    }
}

/// How a blur of standard deviation `sigma` (target pixels) is done: blurred at 1/`factor`
/// resolution with standard deviation `sigma_texels` and `taps` samples each side.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct BlurPlan {
    pub factor: u32,
    pub sigma_texels: f32,
    pub taps: u32,
}

impl BlurPlan {
    pub fn new(sigma: f32) -> Self {
        let factor = ((sigma / MAX_SIGMA_TEXELS).floor() as u32).clamp(1, 64);
        let sigma_texels = (sigma / factor as f32).max(0.01);
        let taps = (sigma_texels * 3.0).ceil().max(1.0) as u32;
        Self {
            factor,
            sigma_texels,
            taps,
        }
    }
}

struct PooledTexture {
    texture: wgpu::Texture,
    view: wgpu::TextureView,
    usage: wgpu::TextureUsages,
    format: wgpu::TextureFormat,
    in_use: bool,
    used_this_frame: bool,
}

/// A pooled texture lent for one blur; give it back with [`BlurResources::release`].
pub(crate) struct Lent {
    index: usize,
    pub view: wgpu::TextureView,
    pub texture: wgpu::Texture,
}

pub(crate) struct BlurResources {
    layout: wgpu::BindGroupLayout,
    down: wgpu::RenderPipeline,
    line: wgpu::RenderPipeline,
    backdrop: wgpu::RenderPipeline,
    layer: wgpu::RenderPipeline,
    params_buffer: wgpu::Buffer,
    params_stride: u64,
    params_capacity: usize,
    params: Vec<BlurParams>,
    pool: Vec<PooledTexture>,
    format: wgpu::TextureFormat,
}

pub(crate) const TEXTURE_USAGE: wgpu::TextureUsages =
    wgpu::TextureUsages::TEXTURE_BINDING.union(wgpu::TextureUsages::RENDER_ATTACHMENT);
pub(crate) const COPY_USAGE: wgpu::TextureUsages =
    wgpu::TextureUsages::TEXTURE_BINDING.union(wgpu::TextureUsages::COPY_DST);
pub(crate) const LAYER_USAGE: wgpu::TextureUsages = wgpu::TextureUsages::TEXTURE_BINDING
    .union(wgpu::TextureUsages::RENDER_ATTACHMENT)
    .union(wgpu::TextureUsages::COPY_SRC);

impl BlurResources {
    pub fn new(
        device: &wgpu::Device,
        format: wgpu::TextureFormat,
        cache: Option<&wgpu::PipelineCache>,
    ) -> Self {
        let texture_entry = |binding| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Float { filterable: true },
                view_dimension: wgpu::TextureViewDimension::D2,
                multisampled: false,
            },
            count: None,
        };
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("blur_layout"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: true,
                        min_binding_size: NonZeroU64::new(std::mem::size_of::<BlurParams>() as u64),
                    },
                    count: None,
                },
                texture_entry(1),
                texture_entry(2),
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("blur_shaders"),
            source: wgpu::ShaderSource::Wgsl(include_str!("shaders_blur.wgsl").into()),
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("blur_pipeline_layout"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let pipeline = |name: &str, entry: &str, blend: Option<wgpu::BlendState>| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(name),
                layout: Some(&pipeline_layout),
                vertex: wgpu::VertexState {
                    module: &module,
                    entry_point: Some("vs_blur"),
                    buffers: &[],
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                },
                fragment: Some(wgpu::FragmentState {
                    module: &module,
                    entry_point: Some(entry),
                    targets: &[Some(wgpu::ColorTargetState {
                        format,
                        blend,
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                }),
                primitive: wgpu::PrimitiveState {
                    topology: wgpu::PrimitiveTopology::TriangleStrip,
                    ..Default::default()
                },
                depth_stencil: None,
                multisample: wgpu::MultisampleState::default(),
                multiview_mask: None,
                cache,
            })
        };
        let down = pipeline("blur_down", "fs_blur_down", None);
        let line = pipeline("blur_line", "fs_blur_line", None);
        let backdrop = pipeline("blur_backdrop", "fs_blur_backdrop", None);
        let layer = pipeline(
            "blur_layer",
            "fs_blur_layer",
            Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
        );
        let alignment = u64::from(device.limits().min_uniform_buffer_offset_alignment);
        let params_stride = (std::mem::size_of::<BlurParams>() as u64).next_multiple_of(alignment);
        let params_capacity = 16;
        let params_buffer = Self::create_params_buffer(device, params_stride, params_capacity);
        Self {
            layout,
            down,
            line,
            backdrop,
            layer,
            params_buffer,
            params_stride,
            params_capacity,
            params: Vec::new(),
            pool: Vec::new(),
            format,
        }
    }

    fn create_params_buffer(device: &wgpu::Device, stride: u64, capacity: usize) -> wgpu::Buffer {
        device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("blur_params"),
            size: stride * capacity as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        })
    }

    pub fn format(&self) -> wgpu::TextureFormat {
        self.format
    }

    /// Starts a frame that encodes up to `blurs` blurs (each takes at most three passes).
    pub fn begin_frame(&mut self, device: &wgpu::Device, blurs: usize) {
        self.params.clear();
        let needed = blurs * 3;
        if needed > self.params_capacity {
            self.params_capacity = needed.next_power_of_two();
            self.params_buffer =
                Self::create_params_buffer(device, self.params_stride, self.params_capacity);
        }
        for texture in &mut self.pool {
            texture.used_this_frame = false;
            texture.in_use = false;
        }
    }

    /// Uploads the frame's pass parameters (before the frame's commands are submitted) and
    /// drops the textures the frame did not use.
    pub fn end_frame(&mut self, queue: &wgpu::Queue) {
        if !self.params.is_empty() {
            let mut bytes = vec![0u8; self.params.len() * self.params_stride as usize];
            for (index, params) in self.params.iter().enumerate() {
                let start = index * self.params_stride as usize;
                bytes[start..start + std::mem::size_of::<BlurParams>()]
                    .copy_from_slice(bytemuck::bytes_of(params));
            }
            queue.write_buffer(&self.params_buffer, 0, &bytes);
        }
        self.pool.retain(|texture| texture.used_this_frame);
    }

    /// Lends a texture of at least `width` x `height` with `usage`, in the frame's format.
    pub fn lend(
        &mut self,
        device: &wgpu::Device,
        width: u32,
        height: u32,
        usage: wgpu::TextureUsages,
        exact: bool,
    ) -> Lent {
        let format = self.format;
        self.lend_format(device, width, height, usage, format, exact)
    }

    /// Lends a texture of at least (or with `exact`, exactly) `width` x `height`.
    pub fn lend_format(
        &mut self,
        device: &wgpu::Device,
        width: u32,
        height: u32,
        usage: wgpu::TextureUsages,
        format: wgpu::TextureFormat,
        exact: bool,
    ) -> Lent {
        let fits = |texture: &PooledTexture| {
            let (w, h) = (texture.texture.width(), texture.texture.height());
            !texture.in_use
                && texture.usage == usage
                && texture.format == format
                && if exact {
                    w == width && h == height
                } else {
                    w >= width
                        && h >= height
                        && w <= width.next_multiple_of(POOL_GRANULE)
                        && h <= height.next_multiple_of(POOL_GRANULE)
                }
        };
        let index = match self.pool.iter().position(fits) {
            Some(index) => index,
            None => {
                let (w, h) = if exact {
                    (width, height)
                } else {
                    (
                        width.next_multiple_of(POOL_GRANULE),
                        height.next_multiple_of(POOL_GRANULE),
                    )
                };
                let texture = device.create_texture(&wgpu::TextureDescriptor {
                    label: Some("blur_texture"),
                    size: wgpu::Extent3d {
                        width: w.max(1),
                        height: h.max(1),
                        depth_or_array_layers: 1,
                    },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format,
                    usage,
                    view_formats: &[],
                    texture_binding_view_dimension: None,
                });
                let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
                self.pool.push(PooledTexture {
                    texture,
                    view,
                    usage,
                    format,
                    in_use: false,
                    used_this_frame: false,
                });
                self.pool.len() - 1
            }
        };
        let pooled = &mut self.pool[index];
        pooled.in_use = true;
        pooled.used_this_frame = true;
        Lent {
            index,
            view: pooled.view.clone(),
            texture: pooled.texture.clone(),
        }
    }

    pub fn release(&mut self, lent: Lent) {
        if let Some(texture) = self.pool.get_mut(lent.index) {
            texture.in_use = false;
        }
    }

    fn push_params(&mut self, params: BlurParams) -> u32 {
        debug_assert!(self.params.len() < self.params_capacity);
        self.params.push(params);
        ((self.params.len() - 1) as u64 * self.params_stride) as u32
    }

    #[allow(clippy::too_many_arguments)]
    fn pass(
        &mut self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        target: &wgpu::TextureView,
        target_size: (u32, u32),
        pipeline: Pipeline,
        params: BlurParams,
        source: &wgpu::TextureView,
        original: &wgpu::TextureView,
        sampler: &wgpu::Sampler,
    ) {
        let offset = self.push_params(BlurParams {
            target_size: [target_size.0 as f32, target_size.1 as f32],
            ..params
        });
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("blur_bind_group"),
            layout: &self.layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                        buffer: &self.params_buffer,
                        offset: 0,
                        size: NonZeroU64::new(std::mem::size_of::<BlurParams>() as u64),
                    }),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(source),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(original),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::Sampler(sampler),
                },
            ],
        });
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("blur_pass"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: target,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Load,
                    store: wgpu::StoreOp::Store,
                },
                depth_slice: None,
            })],
            ..Default::default()
        });
        pass.set_pipeline(match pipeline {
            Pipeline::Down => &self.down,
            Pipeline::Line => &self.line,
            Pipeline::Backdrop => &self.backdrop,
            Pipeline::Layer => &self.layer,
        });
        pass.set_bind_group(0, &bind_group, &[offset]);
        pass.draw(0..4, 0..1);
    }

    /// Blurs `region` of `source` (whose texel (0, 0) is target pixel `source_origin`) with
    /// `plan`'s downsample and horizontal pass. Returns the horizontally blurred texture,
    /// region-local at 1/`plan.factor` resolution.
    #[allow(clippy::too_many_arguments)]
    fn blur_rows(
        &mut self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        sampler: &wgpu::Sampler,
        source: &wgpu::TextureView,
        source_origin: [f32; 2],
        region: PixelRect,
        plan: BlurPlan,
        transparent_edges: f32,
    ) -> Lent {
        let small = (
            region.width.div_ceil(plan.factor),
            region.height.div_ceil(plan.factor),
        );
        let small_rect = [0.0, 0.0, small.0 as f32, small.1 as f32];
        // Source texels of the region.
        let region_min = [
            region.x as f32 - source_origin[0],
            region.y as f32 - source_origin[1],
        ];
        let region_max = [
            region_min[0] + region.width as f32,
            region_min[1] + region.height as f32,
        ];
        let downsampled = (plan.factor > 1).then(|| {
            let down = self.lend(device, small.0, small.1, TEXTURE_USAGE, false);
            let size = (down.texture.width(), down.texture.height());
            self.pass(
                device,
                encoder,
                &down.view,
                size,
                Pipeline::Down,
                BlurParams {
                    dst: small_rect,
                    src_offset: region_min,
                    src_min: region_min,
                    src_max: region_max,
                    taps: plan.factor as f32,
                    transparent_edges,
                    ..Default::default()
                },
                source,
                source,
                sampler,
            );
            down
        });
        let rows = self.lend(device, small.0, small.1, TEXTURE_USAGE, false);
        let size = (rows.texture.width(), rows.texture.height());
        let (line_source, offset, min, max) = match &downsampled {
            Some(down) => (
                down.view.clone(),
                [0.0, 0.0],
                [0.0, 0.0],
                [small.0 as f32, small.1 as f32],
            ),
            None => (source.clone(), region_min, region_min, region_max),
        };
        self.pass(
            device,
            encoder,
            &rows.view,
            size,
            Pipeline::Line,
            BlurParams {
                dst: small_rect,
                src_scale: 1.0,
                sigma: plan.sigma_texels,
                src_offset: offset,
                direction: [1.0, 0.0],
                src_min: min,
                src_max: max,
                taps: plan.taps as f32,
                transparent_edges,
                ..Default::default()
            },
            &line_source,
            &line_source,
            sampler,
        );
        if let Some(down) = downsampled {
            self.release(down);
        }
        rows
    }

    /// The vertical pass's source mapping: target pixel -> `rows` texel.
    fn column_params(region: PixelRect, plan: BlurPlan, transparent_edges: f32) -> BlurParams {
        let factor = plan.factor as f32;
        BlurParams {
            src_scale: 1.0 / factor,
            sigma: plan.sigma_texels,
            src_offset: [-(region.x as f32) / factor, -(region.y as f32) / factor],
            direction: [0.0, 1.0],
            src_min: [0.0, 0.0],
            src_max: [
                region.width.div_ceil(plan.factor) as f32,
                region.height.div_ceil(plan.factor) as f32,
            ],
            taps: plan.taps as f32,
            transparent_edges,
            ..Default::default()
        }
    }

    /// Blurs what is drawn in `target` under `blur`. `target_texture` must allow `COPY_SRC`.
    #[allow(clippy::too_many_arguments)]
    pub fn backdrop(
        &mut self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        sampler: &wgpu::Sampler,
        target_texture: &wgpu::Texture,
        target_view: &wgpu::TextureView,
        target_size: (u32, u32),
        target_origin: [u32; 2],
        blur: &BackdropBlur,
    ) {
        let (width, height) = target_size;
        let local = |bounds| shift(bounds, target_origin);
        let Some(region) = PixelRect::covering(local(blur.sample_bounds()), width, height) else {
            return;
        };
        let drawn_bounds = blur.bounds.intersect(&blur.content_mask.bounds);
        let Some(drawn) = PixelRect::covering(local(drawn_bounds), width, height) else {
            return;
        };
        let plan = BlurPlan::new(blur.sigma.0);
        let copy = self.lend(device, region.width, region.height, COPY_USAGE, false);
        encoder.copy_texture_to_texture(
            wgpu::TexelCopyTextureInfo {
                texture: target_texture,
                mip_level: 0,
                origin: wgpu::Origin3d {
                    x: region.x,
                    y: region.y,
                    z: 0,
                },
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyTextureInfo {
                texture: &copy.texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::Extent3d {
                width: region.width,
                height: region.height,
                depth_or_array_layers: 1,
            },
        );
        let rows = self.blur_rows(
            device,
            encoder,
            sampler,
            &copy.view,
            region.origin(),
            region,
            plan,
            0.0,
        );
        let mask = &blur.content_mask.bounds;
        let radii = &blur.corner_radii;
        self.pass(
            device,
            encoder,
            target_view,
            target_size,
            Pipeline::Backdrop,
            BlurParams {
                dst: drawn.as_vec4(),
                shape: bounds_vec4(local(blur.bounds)),
                radii: [
                    radii.top_left.0,
                    radii.top_right.0,
                    radii.bottom_right.0,
                    radii.bottom_left.0,
                ],
                clip: bounds_vec4(local(*mask)),
                orig_offset: [-(region.x as f32), -(region.y as f32)],
                opacity: blur.opacity.clamp(0.0, 1.0),
                ..Self::column_params(region, plan, 0.0)
            },
            &rows.view,
            &copy.view,
            sampler,
        );
        self.release(rows);
        self.release(copy);
    }

    /// Blurs `layer_view` (the layer's scene drawn premultiplied into a texture whose texel
    /// (0, 0) is target pixel (`region.x`, `region.y`); see [`layer_region`]) and blends it over
    /// `target` within the layer's bounds.
    #[allow(clippy::too_many_arguments)]
    pub fn composite_layer(
        &mut self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        sampler: &wgpu::Sampler,
        layer_view: &wgpu::TextureView,
        region: PixelRect,
        target_view: &wgpu::TextureView,
        target_size: (u32, u32),
        target_origin: [u32; 2],
        layer: &BlurLayer,
    ) {
        let (width, height) = target_size;
        let Some(drawn) = PixelRect::covering(shift(layer.bounds, target_origin), width, height)
        else {
            return;
        };
        let plan = BlurPlan::new(layer.sigma.0);
        let rows = self.blur_rows(
            device,
            encoder,
            sampler,
            layer_view,
            region.origin(),
            region,
            plan,
            1.0,
        );
        self.pass(
            device,
            encoder,
            target_view,
            target_size,
            Pipeline::Layer,
            BlurParams {
                dst: drawn.as_vec4(),
                clip: bounds_vec4(shift(layer.content_mask.bounds, target_origin)),
                ..Self::column_params(region, plan, 1.0)
            },
            &rows.view,
            &rows.view,
            sampler,
        );
        self.release(rows);
    }
}

/// The pixels of a `target_size` target (whose top-left pixel is window pixel `target_origin`)
/// that a blur layer's texture covers: the layer's bounds and the blur's reach. The layer's
/// scene is drawn into a texture of this size, not the target's.
pub(crate) fn layer_region(
    layer: &BlurLayer,
    target_size: (u32, u32),
    target_origin: [u32; 2],
) -> Option<PixelRect> {
    PixelRect::covering(
        shift(layer.bounds.dilate(blur_extent(layer.sigma)), target_origin),
        target_size.0,
        target_size.1,
    )
}

/// The texture size a layer region is drawn at (rounded up, so the pool can reuse it).
pub(crate) fn layer_texture_size(region: PixelRect) -> (u32, u32) {
    (
        region.width.next_multiple_of(POOL_GRANULE),
        region.height.next_multiple_of(POOL_GRANULE),
    )
}

/// `bounds` in a render target whose top-left pixel is window pixel `origin`.
fn shift(bounds: Bounds<ScaledPixels>, origin: [u32; 2]) -> Bounds<ScaledPixels> {
    Bounds {
        origin: gpui::point(
            bounds.origin.x - ScaledPixels(origin[0] as f32),
            bounds.origin.y - ScaledPixels(origin[1] as f32),
        ),
        size: bounds.size,
    }
}

#[derive(Clone, Copy)]
enum Pipeline {
    Down,
    Line,
    Backdrop,
    Layer,
}

fn bounds_vec4(bounds: Bounds<ScaledPixels>) -> [f32; 4] {
    [
        bounds.origin.x.0,
        bounds.origin.y.0,
        bounds.size.width.0,
        bounds.size.height.0,
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{point, size};

    #[test]
    fn small_sigmas_blur_at_full_resolution() {
        assert_eq!(
            BlurPlan::new(2.0),
            BlurPlan {
                factor: 1,
                sigma_texels: 2.0,
                taps: 6
            }
        );
        assert_eq!(BlurPlan::new(4.0).factor, 1);
    }

    #[test]
    fn large_sigmas_downsample_to_at_most_eight_texels() {
        let plan = BlurPlan::new(40.0);
        assert_eq!(plan.factor, 10);
        assert_eq!(plan.sigma_texels, 4.0);
        assert_eq!(plan.taps, 12);
        for sigma in [5.0, 8.0, 13.0, 64.0, 100.0] {
            let plan = BlurPlan::new(sigma);
            assert!(plan.sigma_texels >= 4.0 && plan.sigma_texels < 8.0, "{sigma}: {plan:?}");
            assert!(plan.taps <= 24);
        }
    }

    #[test]
    fn pixel_rects_cover_fractional_bounds_within_the_target() {
        let bounds = Bounds {
            origin: point(ScaledPixels(-3.5), ScaledPixels(10.2)),
            size: size(ScaledPixels(20.0), ScaledPixels(5.0)),
        };
        assert_eq!(
            PixelRect::covering(bounds, 100, 100),
            Some(PixelRect {
                x: 0,
                y: 10,
                width: 17,
                height: 6
            })
        );
        assert_eq!(PixelRect::covering(bounds, 100, 12).unwrap().height, 2);
        let outside = Bounds {
            origin: point(ScaledPixels(200.0), ScaledPixels(0.0)),
            size: size(ScaledPixels(5.0), ScaledPixels(5.0)),
        };
        assert_eq!(PixelRect::covering(outside, 100, 100), None);
    }

    #[test]
    fn params_match_the_shader_layout() {
        assert_eq!(std::mem::size_of::<BlurParams>(), 144);
    }
}
