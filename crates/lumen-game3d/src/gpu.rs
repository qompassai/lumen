//! The production GPU raster path for lumen-game3d (E4 P6):
//! a headless wgpu (Vulkan) rasterizer that renders the same
//! [`DrawItem`] scenes as the CPU proof raster in [`crate::raster`],
//! carrying the same E4 finish mechanisms — band quantization at
//! the binding's thresholds with band tints, banded rim, and a
//! depth-discontinuity line pass whose per-pixel line colour is
//! owned by the winning item. Items without a toon binding take
//! the legacy continuous shading on this path too.
//!
//! Why wgpu: the lumen tree carries no native GPU raster stack
//! (census at P6: `lumen-engine` pins naga for WGSL→SPIR-V
//! validation only, `lumen-gl-oracle` is a standalone non-member
//! GL verification instrument, the editors use Slint's software
//! renderer, and the web kit's WebGPU is JavaScript). wgpu is
//! the ecosystem-standard safe Rust GPU API over the tree's own
//! adopted WebGPU target, it matches the in-tree naga pin
//! (wgpu 30 / naga 30), and it keeps this crate's
//! `#![forbid(unsafe_code)]` intact. One backend only (Vulkan):
//! no multi-API abstraction.
//!
//! Named differences from the CPU oracle (they bound this path,
//! not the layer): triangles are clipped by the hardware instead
//! of dropped whole when a vertex is behind the camera, depth
//! occlusion is the GPU's `Depth32Float` instead of the CPU's
//! f64 NDC buffer (the line pass reconstructs NDC z from it, so
//! the CPU's break formula applies verbatim), and shading math
//! is f32 where the CPU proof uses f64. Frame bytes are
//! therefore not promised byte-identical to the CPU path; the
//! P6 gate measures the agreement. This path's own twin renders
//! are byte-identical.
//!
//! Behind the crate's `gpu` feature so the CPU gate surface and
//! its suite build exactly as before without it.

use std::ops::{Mul, Sub};

use crate::anim::DrawItem;
use crate::math::{Mat4, Vec3};
use crate::raster::{CLEAR, Frame, LIGHT_DIR};
use crate::{Game3dError, Game3dResult, err, limits};

/// Largest frame edge accepted by the GPU path.
pub const MAX_FRAME_EDGE: usize = 8_192;
/// Largest frame area (pixels) accepted by the GPU path.
pub const MAX_FRAME_PIXELS: usize = 16_777_216;

const SCENE_WGSL: &str = r#"
struct Uniforms {
    mvp: mat4x4<f32>,
    eye: vec4<f32>,
    light: vec4<f32>,
}
@group(0) @binding(0) var<uniform> u: Uniforms;

struct VsIn {
    @location(0) pos: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) centroid: vec3<f32>,
    @location(3) color: vec4<f32>,
    @location(4) shadow_tint: vec3<f32>,
    @location(5) highlight_tint: vec3<f32>,
    @location(6) params: vec4<f32>,
}

struct VsOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) @interpolate(flat) normal: vec3<f32>,
    @location(1) @interpolate(flat) centroid: vec3<f32>,
    @location(2) @interpolate(flat) color: vec4<f32>,
    @location(3) @interpolate(flat) shadow_tint: vec3<f32>,
    @location(4) @interpolate(flat) highlight_tint: vec3<f32>,
    @location(5) @interpolate(flat) params: vec4<f32>,
}

@vertex
fn vs_main(in: VsIn) -> VsOut {
    var out: VsOut;
    out.clip = u.mvp * vec4<f32>(in.pos, 1.0);
    out.normal = in.normal;
    out.centroid = in.centroid;
    out.color = in.color;
    out.shadow_tint = in.shadow_tint;
    out.highlight_tint = in.highlight_tint;
    out.params = in.params;
    return out;
}

fn q3(v: vec3<f32>) -> vec3<f32> {
    // Match the CPU raster's byte rule: clamp, scale, truncate.
    return floor(clamp(v, vec3<f32>(0.0), vec3<f32>(1.0)) * 255.0) / 255.0;
}

fn unit(v: vec3<f32>) -> vec3<f32> {
    let len = length(v);
    if len > 0.0 { return v / len; }
    return vec3<f32>(0.0);
}

struct FsOut {
    @location(0) color: vec4<f32>,
    @location(1) line: vec4<f32>,
}

@fragment
fn fs_main(in: VsOut) -> FsOut {
    var out: FsOut;
    let n = unit(in.normal);
    let light = unit(u.light.xyz);
    var line = vec3<f32>(0.0);
    var col: vec3<f32>;
    if in.params.w > 0.5 {
        let lit = dot(n, light);
        var level: f32;
        var tint: vec3<f32>;
        if lit < in.params.x {
            level = in.params.x * 0.5;
            tint = in.shadow_tint;
        } else if lit < in.params.y {
            level = (in.params.x + in.params.y) * 0.5;
            tint = vec3<f32>(1.0);
        } else {
            level = (in.params.y + 1.0) * 0.5;
            tint = in.highlight_tint;
        }
        let view_dir = unit(u.eye.xyz - in.centroid);
        var rim = 0.0;
        if abs(dot(n, view_dir)) < 0.35 { rim = in.params.z; }
        let base = in.color.rgb * tint * level;
        let glow = in.color.rgb * in.highlight_tint * rim;
        col = base + glow;
        line = in.shadow_tint * 0.3;
    } else {
        let shade = 0.3 + 0.7 * max(dot(n, light), 0.0);
        col = in.color.rgb * shade;
    }
    out.color = vec4<f32>(q3(col), 1.0);
    out.line = vec4<f32>(q3(line), 1.0);
    return out;
}
"#;

const LINE_WGSL: &str = r#"
@group(0) @binding(0) var color_tex: texture_2d<f32>;
@group(0) @binding(1) var line_tex: texture_2d<f32>;
@group(0) @binding(2) var depth_tex: texture_depth_2d;

struct VsOut {
    @builtin(position) pos: vec4<f32>,
}

@vertex
fn vs_main(@builtin(vertex_index) vi: u32) -> VsOut {
    var out: VsOut;
    let p = array<vec2<f32>, 3>(vec2<f32>(-1.0, -1.0), vec2<f32>(3.0, -1.0), vec2<f32>(-1.0, 3.0));
    out.pos = vec4<f32>(p[vi], 0.0, 1.0);
    return out;
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    let dims = textureDimensions(color_tex);
    let xy = vec2<i32>(in.pos.xy);
    let color = textureLoad(color_tex, xy, 0);
    let line = textureLoad(line_tex, xy, 0);
    let d = textureLoad(depth_tex, xy, 0);
    if d >= 1.0 || all(line.rgb == vec3<f32>(0.0)) {
        return color;
    }
    // Reconstruct NDC z from the 0..1 GPU depth; the CPU line
    // pass's break formula then applies verbatim.
    let ndc = d * 2.0 - 1.0;
    var breaks = false;
    let neighbours = array<vec2<i32>, 2>(vec2<i32>(xy.x + 1, xy.y), vec2<i32>(xy.x, xy.y + 1));
    for (var i = 0; i < 2; i++) {
        let nb = neighbours[i];
        if nb.x >= i32(dims.x) || nb.y >= i32(dims.y) {
            breaks = true;
            continue;
        }
        let nd = textureLoad(depth_tex, nb, 0);
        if nd >= 1.0 || (nd * 2.0 - 1.0) > ndc * 1.03 + 0.005 {
            breaks = true;
        }
    }
    if breaks { return line; }
    return color;
}
"#;

#[repr(C)]
#[derive(Debug, Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Vertex {
    pos: [f32; 3],
    normal: [f32; 3],
    centroid: [f32; 3],
    color: [f32; 4],
    shadow_tint: [f32; 3],
    highlight_tint: [f32; 3],
    params: [f32; 4],
}

#[repr(C)]
#[derive(Debug, Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Uniforms {
    mvp: [f32; 16],
    eye: [f32; 4],
    light: [f32; 4],
}

fn gpu_err(message: impl Into<String>) -> Game3dError {
    Game3dError::new("LG3-309", message.into())
}

/// A GPU rasterizer bound to one adapter/device. Create once,
/// render many frames; every render is a pure function of its
/// inputs on the bound device.
pub struct GpuRenderer {
    device: wgpu::Device,
    queue: wgpu::Queue,
    scene_pipeline: wgpu::RenderPipeline,
    line_pipeline: wgpu::RenderPipeline,
    line_layout: wgpu::BindGroupLayout,
    adapter_name: String,
}

impl GpuRenderer {
    /// Open the production GPU path: the A6000-class discrete
    /// adapter when one is present (name-matched, so the gate
    /// record can say which device rendered), else the first
    /// Vulkan adapter. Refuses with LG3-309 when no adapter or
    /// device is available — never falls back to the CPU path
    /// silently.
    pub fn new() -> Game3dResult<Self> {
        let mut instance_desc = wgpu::InstanceDescriptor::new_without_display_handle();
        instance_desc.backends = wgpu::Backends::VULKAN;
        let instance = wgpu::Instance::new(instance_desc);
        let adapters = pollster::block_on(instance.enumerate_adapters(wgpu::Backends::VULKAN));
        let adapter = adapters
            .iter()
            .find(|a| a.get_info().name.contains("A6000"))
            .or_else(|| {
                adapters
                    .iter()
                    .find(|a| a.get_info().device_type == wgpu::DeviceType::DiscreteGpu)
            })
            .or_else(|| adapters.first())
            .cloned()
            .ok_or_else(|| gpu_err("no Vulkan adapter available for the GPU raster path"))?;
        let adapter_name = format!(
            "{} ({:?}, {:?})",
            adapter.get_info().name,
            adapter.get_info().device_type,
            adapter.get_info().backend
        );
        let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            label: Some("lumen-game3d gpu raster"),
            ..Default::default()
        }))
        .map_err(|e| gpu_err(format!("GPU device request failed: {e}")))?;

        let scene_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("lumen-game3d scene"),
            source: wgpu::ShaderSource::Wgsl(SCENE_WGSL.into()),
        });
        let uniform_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("lumen-game3d uniforms"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX | wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });
        let scene_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("lumen-game3d scene layout"),
            bind_group_layouts: &[Some(&uniform_layout)],
            immediate_size: 0,
        });
        let vertex_attrs = wgpu::vertex_attr_array![
            0 => Float32x3, 1 => Float32x3, 2 => Float32x3, 3 => Float32x4,
            4 => Float32x3, 5 => Float32x3, 6 => Float32x4
        ];
        let scene_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("lumen-game3d scene pipeline"),
            layout: Some(&scene_layout),
            vertex: wgpu::VertexState {
                module: &scene_shader,
                entry_point: Some("vs_main"),
                compilation_options: Default::default(),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: std::mem::size_of::<Vertex>() as wgpu::BufferAddress,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &vertex_attrs,
                })],
            },
            fragment: Some(wgpu::FragmentState {
                module: &scene_shader,
                entry_point: Some("fs_main"),
                compilation_options: Default::default(),
                targets: &[
                    Some(wgpu::ColorTargetState {
                        format: wgpu::TextureFormat::Rgba8Unorm,
                        blend: None,
                        write_mask: wgpu::ColorWrites::ALL,
                    }),
                    Some(wgpu::ColorTargetState {
                        format: wgpu::TextureFormat::Rgba8Unorm,
                        blend: None,
                        write_mask: wgpu::ColorWrites::ALL,
                    }),
                ],
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                cull_mode: None,
                ..Default::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: wgpu::TextureFormat::Depth32Float,
                depth_write_enabled: Some(true),
                depth_compare: Some(wgpu::CompareFunction::Less),
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });

        let line_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("lumen-game3d line pass"),
            source: wgpu::ShaderSource::Wgsl(LINE_WGSL.into()),
        });
        let tex_entry =
            |binding: u32, sample: wgpu::TextureSampleType| wgpu::BindGroupLayoutEntry {
                binding,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    sample_type: sample,
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
                count: None,
            };
        let line_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("lumen-game3d line layout"),
            entries: &[
                tex_entry(0, wgpu::TextureSampleType::Float { filterable: false }),
                tex_entry(1, wgpu::TextureSampleType::Float { filterable: false }),
                tex_entry(2, wgpu::TextureSampleType::Depth),
            ],
        });
        let line_pl_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("lumen-game3d line pipeline layout"),
            bind_group_layouts: &[Some(&line_layout)],
            immediate_size: 0,
        });
        let line_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("lumen-game3d line pipeline"),
            layout: Some(&line_pl_layout),
            vertex: wgpu::VertexState {
                module: &line_shader,
                entry_point: Some("vs_main"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            fragment: Some(wgpu::FragmentState {
                module: &line_shader,
                entry_point: Some("fs_main"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: wgpu::TextureFormat::Rgba8Unorm,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });

        Ok(GpuRenderer {
            device,
            queue,
            scene_pipeline,
            line_pipeline,
            line_layout,
            adapter_name,
        })
    }

    /// The adapter this renderer is bound to, as reported by
    /// the driver (name, device type, backend).
    pub fn adapter_name(&self) -> &str {
        &self.adapter_name
    }

    /// Render `items` through `view` and `proj` into a
    /// `width` x `height` frame — the GPU twin of
    /// [`crate::raster::render`], same inputs, same [`Frame`].
    pub fn render(
        &self,
        items: &[DrawItem],
        view: Mat4,
        proj: Mat4,
        width: usize,
        height: usize,
    ) -> Game3dResult<Frame> {
        if width == 0 || height == 0 || width > MAX_FRAME_EDGE || height > MAX_FRAME_EDGE {
            return err(
                "LG3-309",
                format!("GPU frame edge {width}x{height} outside 1..={MAX_FRAME_EDGE}"),
            );
        }
        let pixels = width
            .checked_mul(height)
            .ok_or_else(|| gpu_err("GPU frame area overflow"))?;
        if pixels > MAX_FRAME_PIXELS {
            return err(
                "LG3-309",
                format!("GPU frame area {pixels} over {MAX_FRAME_PIXELS}"),
            );
        }
        // Expand triangles to flat-shaded vertices, exactly the
        // CPU raster's per-face data: face normal, centroid, the
        // item's colour and toon binding.
        let eye = view.inverse().map(|inv| inv.translation());
        let mut vertices: Vec<Vertex> = Vec::new();
        let mut total_positions = 0usize;
        for item in items {
            total_positions += item.positions.len();
            if total_positions > limits::MAX_TOTAL_VERTICES {
                return err("LG3-309", "GPU draw items over the crate vertex bound");
            }
            for tri in item.indices.as_chunks::<3>().0 {
                let idx = [tri[0] as usize, tri[1] as usize, tri[2] as usize];
                let (Some(&w0), Some(&w1), Some(&w2)) = (
                    item.positions.get(idx[0]),
                    item.positions.get(idx[1]),
                    item.positions.get(idx[2]),
                ) else {
                    return err("LG3-309", "GPU draw item index out of range");
                };
                let n = w1.sub(w0).cross(w2.sub(w0)).normalize();
                let centroid = Vec3 {
                    x: (w0.x + w1.x + w2.x) / 3.0,
                    y: (w0.y + w1.y + w2.y) / 3.0,
                    z: (w0.z + w1.z + w2.z) / 3.0,
                };
                // The CPU path binds toon only when the eye is
                // known; mirror that here.
                let toon = match (item.toon, eye) {
                    (Some(t), Some(_)) => Some(t),
                    _ => None,
                };
                let (shadow, highlight, params) = match toon {
                    Some(t) => (
                        t.shadow_tint.map(|v| v as f32),
                        t.highlight_tint.map(|v| v as f32),
                        [
                            t.ramp_low as f32,
                            t.ramp_high as f32,
                            t.rim_strength as f32,
                            1.0,
                        ],
                    ),
                    None => ([0.0; 3], [0.0; 3], [0.0; 4]),
                };
                for w in [w0, w1, w2] {
                    vertices.push(Vertex {
                        pos: [w.x as f32, w.y as f32, w.z as f32],
                        normal: [n.x as f32, n.y as f32, n.z as f32],
                        centroid: [centroid.x as f32, centroid.y as f32, centroid.z as f32],
                        color: item.color.map(|v| v as f32),
                        shadow_tint: shadow,
                        highlight_tint: highlight,
                        params,
                    });
                }
            }
        }

        let mvp = proj.mul(view);
        let light = LIGHT_DIR.normalize();
        let uniforms = Uniforms {
            mvp: mvp.m.map(|v| v as f32),
            eye: eye.map_or([0.0; 4], |e| [e.x as f32, e.y as f32, e.z as f32, 1.0]),
            light: [light.x as f32, light.y as f32, light.z as f32, 0.0],
        };
        let uniform_buf = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("lumen-game3d uniforms"),
            size: std::mem::size_of::<Uniforms>() as wgpu::BufferAddress,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        self.queue
            .write_buffer(&uniform_buf, 0, bytemuck::bytes_of(&uniforms));
        let uniform_layout = self.scene_pipeline.get_bind_group_layout(0);
        let uniform_bind = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("lumen-game3d uniform bind"),
            layout: &uniform_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: uniform_buf.as_entire_binding(),
            }],
        });

        let vertex_buf = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("lumen-game3d vertices"),
            size: (std::mem::size_of::<Vertex>() * vertices.len().max(1)) as wgpu::BufferAddress,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        if !vertices.is_empty() {
            self.queue
                .write_buffer(&vertex_buf, 0, bytemuck::cast_slice(&vertices));
        }

        let extent = wgpu::Extent3d {
            width: width as u32,
            height: height as u32,
            depth_or_array_layers: 1,
        };
        let make_tex =
            |label: &'static str, format: wgpu::TextureFormat, usage: wgpu::TextureUsages| {
                self.device.create_texture(&wgpu::TextureDescriptor {
                    label: Some(label),
                    size: extent,
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format,
                    usage,
                    view_formats: &[],
                })
            };
        let color_tex = make_tex(
            "lumen-game3d color",
            wgpu::TextureFormat::Rgba8Unorm,
            wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
        );
        let line_tex = make_tex(
            "lumen-game3d line colour",
            wgpu::TextureFormat::Rgba8Unorm,
            wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
        );
        let depth_tex = make_tex(
            "lumen-game3d depth",
            wgpu::TextureFormat::Depth32Float,
            wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
        );
        let final_tex = make_tex(
            "lumen-game3d final",
            wgpu::TextureFormat::Rgba8Unorm,
            wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        );
        let line_bind = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("lumen-game3d line bind"),
            layout: &self.line_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(
                        &color_tex.create_view(&Default::default()),
                    ),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(
                        &line_tex.create_view(&Default::default()),
                    ),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(
                        &depth_tex.create_view(&Default::default()),
                    ),
                },
            ],
        });

        let clear = wgpu::Color {
            r: CLEAR[0] as f64 / 255.0,
            g: CLEAR[1] as f64 / 255.0,
            b: CLEAR[2] as f64 / 255.0,
            a: 1.0,
        };
        let black = wgpu::Color::BLACK;
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("lumen-game3d frame"),
            });
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("lumen-game3d scene pass"),
                color_attachments: &[
                    Some(wgpu::RenderPassColorAttachment {
                        view: &color_tex.create_view(&Default::default()),
                        resolve_target: None,
                        depth_slice: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Clear(clear),
                            store: wgpu::StoreOp::Store,
                        },
                    }),
                    Some(wgpu::RenderPassColorAttachment {
                        view: &line_tex.create_view(&Default::default()),
                        resolve_target: None,
                        depth_slice: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Clear(black),
                            store: wgpu::StoreOp::Store,
                        },
                    }),
                ],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &depth_tex.create_view(&Default::default()),
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.0),
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_pipeline(&self.scene_pipeline);
            pass.set_bind_group(0, &uniform_bind, &[]);
            pass.set_vertex_buffer(0, vertex_buf.slice(..));
            pass.draw(0..vertices.len() as u32, 0..1);
        }
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("lumen-game3d line pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &final_tex.create_view(&Default::default()),
                    resolve_target: None,
                    depth_slice: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(black),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_pipeline(&self.line_pipeline);
            pass.set_bind_group(0, &line_bind, &[]);
            pass.draw(0..3, 0..1);
        }
        let row_bytes = (width * 4) as u32;
        let padded_row = row_bytes.div_ceil(256) * 256;
        let staging = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("lumen-game3d readback"),
            size: (padded_row as usize * height) as wgpu::BufferAddress,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        encoder.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture: &final_tex,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &staging,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(padded_row),
                    rows_per_image: Some(height as u32),
                },
            },
            extent,
        );
        self.queue.submit([encoder.finish()]);
        let slice = staging.slice(..);
        let (tx, rx) = std::sync::mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |r| {
            let _ = tx.send(r);
        });
        self.device
            .poll(wgpu::PollType::Wait {
                submission_index: None,
                timeout: None,
            })
            .map_err(|e| gpu_err(format!("GPU poll failed: {e}")))?;
        rx.recv()
            .map_err(|_| gpu_err("GPU readback channel closed"))?
            .map_err(|e| gpu_err(format!("GPU readback map failed: {e}")))?;
        let data = slice
            .get_mapped_range()
            .map_err(|e| gpu_err(format!("GPU readback range failed: {e}")))?;
        let mut rgb = vec![0u8; pixels * 3];
        for y in 0..height {
            let row = &data[y * padded_row as usize..y * padded_row as usize + width * 4];
            for (x, px) in row.as_chunks::<4>().0.iter().enumerate() {
                rgb[(y * width + x) * 3..(y * width + x) * 3 + 3].copy_from_slice(&px[..3]);
            }
        }
        drop(data);
        staging.unmap();
        Ok(Frame { width, height, rgb })
    }
}
