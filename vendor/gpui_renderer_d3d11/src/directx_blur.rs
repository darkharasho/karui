//! KarUI: `backdrop-filter: blur()` and `filter: blur()` (gpui `BackdropBlur` / `BlurLayer`),
//! the same passes as gpui_renderer_wgpu's `blur.rs` (see there): an optional box downsample,
//! a horizontal Gaussian into a small texture, and a vertical Gaussian drawn onto the target,
//! mixed over a copy of the original (backdrop) or blended premultiplied (layer).
//!
//! Nothing here is created until a frame has a blur; the textures are dropped after a frame
//! that used none of them.

use std::slice;

use anyhow::{Context, Result};
use gpui::{BackdropBlur, BlurLayer, Bounds, ScaledPixels, blur_extent};
use windows::Win32::Graphics::{
    Direct3D::D3D_PRIMITIVE_TOPOLOGY_TRIANGLESTRIP,
    Direct3D11::{
        D3D11_BIND_DEPTH_STENCIL, D3D11_BIND_RENDER_TARGET, D3D11_BIND_SHADER_RESOURCE, D3D11_BLEND_DESC,
        D3D11_BLEND_INV_SRC_ALPHA, D3D11_BLEND_ONE, D3D11_BLEND_OP_ADD, D3D11_BLEND_ZERO, D3D11_BOX,
        D3D11_COLOR_WRITE_ENABLE_ALL, D3D11_TEXTURE2D_DESC, D3D11_USAGE_DEFAULT, D3D11_VIEWPORT,
        ID3D11BlendState, ID3D11Buffer, ID3D11DepthStencilView, ID3D11Device, ID3D11DeviceContext, ID3D11PixelShader,
        ID3D11RenderTargetView, ID3D11SamplerState, ID3D11ShaderResourceView, ID3D11Texture2D,
        ID3D11VertexShader,
    },
    Dxgi::Common::{DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_FORMAT_D32_FLOAT, DXGI_SAMPLE_DESC},
};

use crate::directx_renderer::shader_resources::{ShaderModule, ShaderStage, shader_bytes};

/// Above this standard deviation (in texels) a blur first downsamples its region.
const MAX_SIGMA_TEXELS: f32 = 4.0;
/// Pooled textures are rounded up to this size, so moving a blurred box rarely allocates.
const POOL_GRANULE: u32 = 32;

#[repr(C)]
#[derive(Clone, Copy, Default)]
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

const _: () = assert!(std::mem::size_of::<BlurParams>() == 144);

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

    fn as_vec4(&self) -> [f32; 4] {
        [
            self.x as f32,
            self.y as f32,
            self.width as f32,
            self.height as f32,
        ]
    }
}

/// Blurred at 1/`factor` resolution with standard deviation `sigma_texels`, `taps` each side.
#[derive(Clone, Copy, Debug, PartialEq)]
struct BlurPlan {
    factor: u32,
    sigma_texels: f32,
    taps: u32,
}

impl BlurPlan {
    fn new(sigma: f32) -> Self {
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

/// A render target: a texture, its view, and its size; for drawing scenes into it also a
/// depth buffer of the same size and the window pixel at its top-left.
#[derive(Clone)]
pub(crate) struct BlurTarget {
    pub texture: ID3D11Texture2D,
    pub rtv: ID3D11RenderTargetView,
    pub width: u32,
    pub height: u32,
    pub dsv: Option<ID3D11DepthStencilView>,
    pub origin: [u32; 2],
}

impl BlurTarget {
    pub fn viewport(&self) -> D3D11_VIEWPORT {
        D3D11_VIEWPORT {
            TopLeftX: 0.0,
            TopLeftY: 0.0,
            Width: self.width as f32,
            Height: self.height as f32,
            MinDepth: 0.0,
            MaxDepth: 1.0,
        }
    }
}

/// A pooled depth buffer lent for one blur layer.
pub(crate) struct LentDepth {
    index: usize,
    pub dsv: ID3D11DepthStencilView,
}

struct PooledDepth {
    _texture: ID3D11Texture2D,
    dsv: ID3D11DepthStencilView,
    width: u32,
    height: u32,
    in_use: bool,
    used_this_frame: bool,
}

struct PooledTexture {
    target: BlurTarget,
    srv: ID3D11ShaderResourceView,
    exact: bool,
    in_use: bool,
    used_this_frame: bool,
}

/// A pooled texture lent for one blur; give it back with [`DirectXBlur::release`].
pub(crate) struct Lent {
    index: usize,
    pub target: BlurTarget,
    pub srv: ID3D11ShaderResourceView,
}

struct Shaders {
    vertex: ID3D11VertexShader,
    fragment: ID3D11PixelShader,
}

pub(crate) struct DirectXBlur {
    down: Shaders,
    line: Shaders,
    backdrop: Shaders,
    layer: Shaders,
    replace: ID3D11BlendState,
    premultiplied_over: ID3D11BlendState,
    params: ID3D11Buffer,
    pool: Vec<PooledTexture>,
    depth_pool: Vec<PooledDepth>,
}

#[derive(Clone, Copy)]
enum Pass {
    Down,
    Line,
    Backdrop,
    Layer,
}

impl DirectXBlur {
    pub fn new(device: &ID3D11Device) -> Result<Self> {
        let shaders = |module| -> Result<Shaders> {
            let mut vertex = None;
            let mut fragment = None;
            unsafe {
                device.CreateVertexShader(
                    shader_bytes(module, ShaderStage::Vertex)?,
                    None,
                    Some(&mut vertex),
                )?;
                device.CreatePixelShader(
                    shader_bytes(module, ShaderStage::Fragment)?,
                    None,
                    Some(&mut fragment),
                )?;
            }
            Ok(Shaders {
                vertex: vertex.context("blur vertex shader")?,
                fragment: fragment.context("blur pixel shader")?,
            })
        };
        let blend = |enable: bool, source| -> Result<ID3D11BlendState> {
            let mut desc = D3D11_BLEND_DESC::default();
            let target = &mut desc.RenderTarget[0];
            target.BlendEnable = enable.into();
            target.BlendOp = D3D11_BLEND_OP_ADD;
            target.BlendOpAlpha = D3D11_BLEND_OP_ADD;
            target.SrcBlend = source;
            target.SrcBlendAlpha = source;
            target.DestBlend = if enable {
                D3D11_BLEND_INV_SRC_ALPHA
            } else {
                D3D11_BLEND_ZERO
            };
            target.DestBlendAlpha = target.DestBlend;
            target.RenderTargetWriteMask = D3D11_COLOR_WRITE_ENABLE_ALL.0 as u8;
            let mut state = None;
            unsafe { device.CreateBlendState(&desc, Some(&mut state))? };
            state.context("blur blend state")
        };
        Ok(Self {
            down: shaders(ShaderModule::BlurDown)?,
            line: shaders(ShaderModule::BlurLine)?,
            backdrop: shaders(ShaderModule::BlurBackdrop)?,
            layer: shaders(ShaderModule::BlurLayer)?,
            replace: blend(false, D3D11_BLEND_ONE)?,
            premultiplied_over: blend(true, D3D11_BLEND_ONE)?,
            params: crate::directx_renderer::create_constant_buffer::<BlurParams>(device)?
                .context("blur params buffer")?,
            pool: Vec::new(),
            depth_pool: Vec::new(),
        })
    }

    /// Starts a frame: every pooled texture is free and unused.
    pub fn begin_frame(&mut self) {
        for texture in &mut self.pool {
            texture.in_use = false;
            texture.used_this_frame = false;
        }
        for depth in &mut self.depth_pool {
            depth.in_use = false;
            depth.used_this_frame = false;
        }
    }

    /// Drops the textures the frame did not use.
    pub fn end_frame(&mut self) {
        self.pool.retain(|texture| texture.used_this_frame);
        self.depth_pool.retain(|depth| depth.used_this_frame);
    }

    /// Lends a depth buffer of exactly `width` x `height`.
    pub fn lend_depth(&mut self, device: &ID3D11Device, width: u32, height: u32) -> Result<LentDepth> {
        let index = match self
            .depth_pool
            .iter()
            .position(|depth| !depth.in_use && depth.width == width && depth.height == height)
        {
            Some(index) => index,
            None => {
                let desc = D3D11_TEXTURE2D_DESC {
                    Width: width.max(1),
                    Height: height.max(1),
                    MipLevels: 1,
                    ArraySize: 1,
                    Format: DXGI_FORMAT_D32_FLOAT,
                    SampleDesc: DXGI_SAMPLE_DESC {
                        Count: 1,
                        Quality: 0,
                    },
                    Usage: D3D11_USAGE_DEFAULT,
                    BindFlags: D3D11_BIND_DEPTH_STENCIL.0 as u32,
                    CPUAccessFlags: 0,
                    MiscFlags: 0,
                };
                let mut texture = None;
                let mut dsv = None;
                unsafe {
                    device.CreateTexture2D(&desc, None, Some(&mut texture))?;
                    let texture = texture.as_ref().context("blur depth texture")?;
                    device.CreateDepthStencilView(texture, None, Some(&mut dsv))?;
                }
                self.depth_pool.push(PooledDepth {
                    _texture: texture.context("blur depth texture")?,
                    dsv: dsv.context("blur depth view")?,
                    width,
                    height,
                    in_use: false,
                    used_this_frame: false,
                });
                self.depth_pool.len() - 1
            }
        };
        let depth = &mut self.depth_pool[index];
        depth.in_use = true;
        depth.used_this_frame = true;
        Ok(LentDepth {
            index,
            dsv: depth.dsv.clone(),
        })
    }

    pub fn release_depth(&mut self, lent: LentDepth) {
        if let Some(depth) = self.depth_pool.get_mut(lent.index) {
            depth.in_use = false;
        }
    }

    /// Lends a texture of at least (or with `exact`, exactly) `width` x `height`.
    pub fn lend(
        &mut self,
        device: &ID3D11Device,
        width: u32,
        height: u32,
        exact: bool,
    ) -> Result<Lent> {
        let fits = |texture: &PooledTexture| {
            let (w, h) = (texture.target.width, texture.target.height);
            !texture.in_use
                && texture.exact == exact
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
                let desc = D3D11_TEXTURE2D_DESC {
                    Width: w.max(1),
                    Height: h.max(1),
                    MipLevels: 1,
                    ArraySize: 1,
                    Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    SampleDesc: DXGI_SAMPLE_DESC {
                        Count: 1,
                        Quality: 0,
                    },
                    Usage: D3D11_USAGE_DEFAULT,
                    BindFlags: (D3D11_BIND_RENDER_TARGET.0 | D3D11_BIND_SHADER_RESOURCE.0) as u32,
                    CPUAccessFlags: 0,
                    MiscFlags: 0,
                };
                let mut texture = None;
                let mut rtv = None;
                let mut srv = None;
                unsafe {
                    device.CreateTexture2D(&desc, None, Some(&mut texture))?;
                    let texture = texture.as_ref().context("blur texture")?;
                    device.CreateRenderTargetView(texture, None, Some(&mut rtv))?;
                    device.CreateShaderResourceView(texture, None, Some(&mut srv))?;
                }
                self.pool.push(PooledTexture {
                    target: BlurTarget {
                        texture: texture.context("blur texture")?,
                        rtv: rtv.context("blur render target view")?,
                        width: desc.Width,
                        height: desc.Height,
                        dsv: None,
                        origin: [0, 0],
                    },
                    srv: srv.context("blur shader resource view")?,
                    exact,
                    in_use: false,
                    used_this_frame: false,
                });
                self.pool.len() - 1
            }
        };
        let pooled = &mut self.pool[index];
        pooled.in_use = true;
        pooled.used_this_frame = true;
        Ok(Lent {
            index,
            target: pooled.target.clone(),
            srv: pooled.srv.clone(),
        })
    }

    pub fn release(&mut self, lent: Lent) {
        if let Some(texture) = self.pool.get_mut(lent.index) {
            texture.in_use = false;
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn pass(
        &self,
        context: &ID3D11DeviceContext,
        sampler: &Option<ID3D11SamplerState>,
        target: &BlurTarget,
        pass: Pass,
        params: BlurParams,
        source: &ID3D11ShaderResourceView,
        original: &ID3D11ShaderResourceView,
    ) -> Result<()> {
        let params = BlurParams {
            target_size: [target.width as f32, target.height as f32],
            ..params
        };
        crate::directx_renderer::update_buffer(context, &self.params, slice::from_ref(&params))?;
        let (shaders, blend) = match pass {
            Pass::Down => (&self.down, &self.replace),
            Pass::Line => (&self.line, &self.replace),
            Pass::Backdrop => (&self.backdrop, &self.replace),
            Pass::Layer => (&self.layer, &self.premultiplied_over),
        };
        let viewport = D3D11_VIEWPORT {
            TopLeftX: 0.0,
            TopLeftY: 0.0,
            Width: target.width as f32,
            Height: target.height as f32,
            MinDepth: 0.0,
            MaxDepth: 1.0,
        };
        let buffers = [Some(self.params.clone())];
        unsafe {
            context.OMSetRenderTargets(Some(&[Some(target.rtv.clone())]), None);
            context.RSSetViewports(Some(slice::from_ref(&viewport)));
            context.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLESTRIP);
            context.VSSetShader(&shaders.vertex, None);
            context.PSSetShader(&shaders.fragment, None);
            context.OMSetBlendState(blend, None, 0xFFFFFFFF);
            context.OMSetDepthStencilState(None, 0);
            context.VSSetConstantBuffers(2, Some(&buffers));
            context.PSSetConstantBuffers(2, Some(&buffers));
            context.PSSetSamplers(0, Some(slice::from_ref(sampler)));
            context.PSSetShaderResources(0, Some(&[Some(source.clone())]));
            context.PSSetShaderResources(4, Some(&[Some(original.clone())]));
            context.Draw(4, 0);
            // A texture can't be read while it is the next pass's target.
            context.PSSetShaderResources(0, Some(&[None]));
            context.PSSetShaderResources(4, Some(&[None]));
            context.OMSetRenderTargets(None, None);
        }
        Ok(())
    }

    /// The downsample and horizontal passes over `region` of `source` (whose texel (0, 0) is
    /// target pixel `source_origin`). Returns the region's rows, at 1/`plan.factor` size.
    #[allow(clippy::too_many_arguments)]
    fn blur_rows(
        &mut self,
        device: &ID3D11Device,
        context: &ID3D11DeviceContext,
        sampler: &Option<ID3D11SamplerState>,
        source: &ID3D11ShaderResourceView,
        source_origin: [f32; 2],
        region: PixelRect,
        plan: BlurPlan,
        transparent_edges: f32,
    ) -> Result<Lent> {
        let small = (
            region.width.div_ceil(plan.factor),
            region.height.div_ceil(plan.factor),
        );
        let small_rect = [0.0, 0.0, small.0 as f32, small.1 as f32];
        let region_min = [
            region.x as f32 - source_origin[0],
            region.y as f32 - source_origin[1],
        ];
        let region_max = [
            region_min[0] + region.width as f32,
            region_min[1] + region.height as f32,
        ];
        let downsampled = if plan.factor > 1 {
            let down = self.lend(device, small.0, small.1, false)?;
            self.pass(
                context,
                sampler,
                &down.target,
                Pass::Down,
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
            )?;
            Some(down)
        } else {
            None
        };
        let rows = self.lend(device, small.0, small.1, false)?;
        let (line_source, offset, min, max) = match &downsampled {
            Some(down) => (
                down.srv.clone(),
                [0.0, 0.0],
                [0.0, 0.0],
                [small.0 as f32, small.1 as f32],
            ),
            None => (source.clone(), region_min, region_min, region_max),
        };
        self.pass(
            context,
            sampler,
            &rows.target,
            Pass::Line,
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
        )?;
        if let Some(down) = downsampled {
            self.release(down);
        }
        Ok(rows)
    }

    /// The vertical pass's mapping: target pixel -> rows texel.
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

    /// Blurs what is drawn in `target` under `blur`. Leaves no render target bound.
    pub fn backdrop(
        &mut self,
        device: &ID3D11Device,
        context: &ID3D11DeviceContext,
        sampler: &Option<ID3D11SamplerState>,
        target: &BlurTarget,
        blur: &BackdropBlur,
    ) -> Result<()> {
        let local = |bounds| shift(bounds, target.origin);
        let Some(region) =
            PixelRect::covering(local(blur.sample_bounds()), target.width, target.height)
        else {
            return Ok(());
        };
        let drawn_bounds = blur.bounds.intersect(&blur.content_mask.bounds);
        let Some(drawn) = PixelRect::covering(local(drawn_bounds), target.width, target.height)
        else {
            return Ok(());
        };
        let plan = BlurPlan::new(blur.sigma.0);
        let copy = self.lend(device, region.width, region.height, false)?;
        let source_box = D3D11_BOX {
            left: region.x,
            top: region.y,
            front: 0,
            right: region.x + region.width,
            bottom: region.y + region.height,
            back: 1,
        };
        unsafe {
            context.OMSetRenderTargets(None, None);
            context.CopySubresourceRegion(
                &copy.target.texture,
                0,
                0,
                0,
                0,
                &target.texture,
                0,
                Some(&source_box),
            );
        }
        let rows = self.blur_rows(
            device,
            context,
            sampler,
            &copy.srv,
            [region.x as f32, region.y as f32],
            region,
            plan,
            0.0,
        )?;
        let radii = &blur.corner_radii;
        self.pass(
            context,
            sampler,
            target,
            Pass::Backdrop,
            BlurParams {
                dst: drawn.as_vec4(),
                shape: bounds_vec4(local(blur.bounds)),
                radii: [
                    radii.top_left.0,
                    radii.top_right.0,
                    radii.bottom_right.0,
                    radii.bottom_left.0,
                ],
                clip: bounds_vec4(local(blur.content_mask.bounds)),
                orig_offset: [-(region.x as f32), -(region.y as f32)],
                opacity: blur.opacity.clamp(0.0, 1.0),
                ..Self::column_params(region, plan, 0.0)
            },
            &rows.srv,
            &copy.srv,
        )?;
        self.release(rows);
        self.release(copy);
        Ok(())
    }

    /// Blurs `layer_srv` (the layer's scene drawn premultiplied into a texture whose texel
    /// (0, 0) is target pixel (`region.x`, `region.y`); see [`layer_region`]) and blends it over
    /// `target` within the layer's bounds.
    #[allow(clippy::too_many_arguments)]
    pub fn composite_layer(
        &mut self,
        device: &ID3D11Device,
        context: &ID3D11DeviceContext,
        sampler: &Option<ID3D11SamplerState>,
        layer_srv: &ID3D11ShaderResourceView,
        region: PixelRect,
        target: &BlurTarget,
        layer: &BlurLayer,
    ) -> Result<()> {
        let Some(drawn) = PixelRect::covering(
            shift(layer.bounds, target.origin),
            target.width,
            target.height,
        ) else {
            return Ok(());
        };
        let plan = BlurPlan::new(layer.sigma.0);
        let rows = self.blur_rows(
            device,
            context,
            sampler,
            layer_srv,
            [region.x as f32, region.y as f32],
            region,
            plan,
            1.0,
        )?;
        self.pass(
            context,
            sampler,
            target,
            Pass::Layer,
            BlurParams {
                dst: drawn.as_vec4(),
                clip: bounds_vec4(shift(layer.content_mask.bounds, target.origin)),
                ..Self::column_params(region, plan, 1.0)
            },
            &rows.srv,
            &rows.srv,
        )?;
        self.release(rows);
        Ok(())
    }
}

/// The pixels of `target` that a blur layer's texture covers: the layer's bounds and the
/// blur's reach. The layer's scene is drawn into a texture of this size, not the target's.
pub(crate) fn layer_region(layer: &BlurLayer, target: &BlurTarget) -> Option<PixelRect> {
    PixelRect::covering(
        shift(layer.bounds.dilate(blur_extent(layer.sigma)), target.origin),
        target.width,
        target.height,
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

fn bounds_vec4(bounds: Bounds<ScaledPixels>) -> [f32; 4] {
    [
        bounds.origin.x.0,
        bounds.origin.y.0,
        bounds.size.width.0,
        bounds.size.height.0,
    ]
}
