//! wgpu rendering for the NextLayer-Rust viewport.
//!
//! The renderer owns pipelines, buffers and a depth texture. It does **not** own a
//! surface or a window: GPUI-CE owns the device, and the caller hands in an
//! offscreen texture view to draw into. That keeps this crate free of GUI code and
//! makes the GPU work testable in isolation.

#![forbid(unsafe_code)]

pub mod scene;

use bytemuck::{Pod, Zeroable};
use glam::Mat4;
use wgpu::util::DeviceExt;

pub use scene::{LineVertex, MeshVertex, Scene};

const DEPTH_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;

/// Samples per pixel for the offscreen target.
///
/// A toolpath is tens of thousands of beads a fraction of a millimetre wide, and a bead
/// is a box whose faces meet at edges far finer than a pixel. At one sample per pixel
/// those edges alias into speckles that read as holes in the part. Four samples is the
/// cheapest setting every Vulkan driver on this class of hardware supports.
const SAMPLE_COUNT: u32 = 4;

/// Uniform block shared by both pipelines. 16-byte aligned as WGSL requires.
#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
struct Globals {
    view_proj: [[f32; 4]; 4],
    light_dir: [f32; 4],
}

/// Direction the light comes from, normalised in the shader.
const LIGHT_DIR: [f32; 3] = [0.45, -0.35, 0.82];

/// GPU resources for the viewport.
pub struct Renderer {
    mesh_pipeline: wgpu::RenderPipeline,
    line_pipeline: wgpu::RenderPipeline,
    overlay_pipeline: wgpu::RenderPipeline,
    globals_buffer: wgpu::Buffer,
    bind_group: wgpu::BindGroup,
    mesh_buffer: wgpu::Buffer,
    mesh_vertices: u32,
    line_buffer: wgpu::Buffer,
    line_vertices: u32,
    overlay_buffer: wgpu::Buffer,
    overlay_vertices: u32,
    depth: Option<DepthTarget>,
    colour: Option<MsaaTarget>,
    color_format: wgpu::TextureFormat,
}

struct DepthTarget {
    _texture: wgpu::Texture,
    view: wgpu::TextureView,
    size: (u32, u32),
}

/// The multisampled colour target the scene is drawn into, resolved into the
/// caller's texture at the end of the pass.
struct MsaaTarget {
    _texture: wgpu::Texture,
    view: wgpu::TextureView,
    size: (u32, u32),
}

impl Renderer {
    /// Builds the pipelines and uploads the scene. `color_format` must be the format
    /// of the texture the caller renders into (`WgpuContextHandle::texture_format`).
    pub fn new(device: &wgpu::Device, color_format: wgpu::TextureFormat, scene: &Scene) -> Self {
        let globals = Globals {
            view_proj: Mat4::IDENTITY.to_cols_array_2d(),
            light_dir: [LIGHT_DIR[0], LIGHT_DIR[1], LIGHT_DIR[2], 0.0],
        };
        let globals_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("nextlayer globals"),
            contents: bytemuck::bytes_of(&globals),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });

        let bind_group_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("nextlayer globals layout"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });

        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("nextlayer globals"),
            layout: &bind_group_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: globals_buffer.as_entire_binding(),
            }],
        });

        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("nextlayer pipeline layout"),
            bind_group_layouts: &[Some(&bind_group_layout)],
            immediate_size: 0,
        });

        let mesh_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("nextlayer mesh shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("shaders/mesh.wgsl").into()),
        });
        let line_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("nextlayer line shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("shaders/lines.wgsl").into()),
        });

        let mesh_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("nextlayer mesh pipeline"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &mesh_shader,
                entry_point: Some("vs_main"),
                compilation_options: Default::default(),
                buffers: &[wgpu::VertexBufferLayout {
                    array_stride: std::mem::size_of::<MeshVertex>() as u64,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &[
                        wgpu::VertexAttribute {
                            format: wgpu::VertexFormat::Float32x3,
                            offset: 0,
                            shader_location: 0,
                        },
                        wgpu::VertexAttribute {
                            format: wgpu::VertexFormat::Float32x3,
                            offset: 12,
                            shader_location: 1,
                        },
                        wgpu::VertexAttribute {
                            format: wgpu::VertexFormat::Float32x3,
                            offset: 24,
                            shader_location: 2,
                        },
                    ],
                }],
            },
            fragment: Some(wgpu::FragmentState {
                module: &mesh_shader,
                entry_point: Some("fs_main"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: color_format,
                    blend: Some(wgpu::BlendState::REPLACE),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                // Stage 2 has no backface culling: a wrong winding order would make
                // faces vanish, and that is a hard bug to see. Revisit with real
                // imported meshes, where two-sided rendering doubles fill cost.
                cull_mode: None,
                ..Default::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: DEPTH_FORMAT,
                depth_write_enabled: Some(true),
                depth_compare: Some(wgpu::CompareFunction::Less),
                stencil: wgpu::StencilState::default(),
                bias: wgpu::DepthBiasState::default(),
            }),
            multisample: wgpu::MultisampleState {
                count: SAMPLE_COUNT,
                ..Default::default()
            },
            multiview_mask: None,
            cache: None,
        });

        let line_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("nextlayer line pipeline"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &line_shader,
                entry_point: Some("vs_main"),
                compilation_options: Default::default(),
                buffers: &[wgpu::VertexBufferLayout {
                    array_stride: std::mem::size_of::<LineVertex>() as u64,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &[
                        wgpu::VertexAttribute {
                            format: wgpu::VertexFormat::Float32x3,
                            offset: 0,
                            shader_location: 0,
                        },
                        wgpu::VertexAttribute {
                            format: wgpu::VertexFormat::Float32x3,
                            offset: 12,
                            shader_location: 1,
                        },
                    ],
                }],
            },
            fragment: Some(wgpu::FragmentState {
                module: &line_shader,
                entry_point: Some("fs_main"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: color_format,
                    blend: Some(wgpu::BlendState::REPLACE),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::LineList,
                ..Default::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: DEPTH_FORMAT,
                depth_write_enabled: Some(true),
                depth_compare: Some(wgpu::CompareFunction::Less),
                stencil: wgpu::StencilState::default(),
                bias: wgpu::DepthBiasState::default(),
            }),
            multisample: wgpu::MultisampleState {
                count: SAMPLE_COUNT,
                ..Default::default()
            },
            multiview_mask: None,
            cache: None,
        });

        // Same vertices as the line pipeline, but always drawn on top: the translate
        // gizmo sits inside the model it moves, and a depth-tested gizmo would be
        // invisible exactly when it is needed.
        let overlay_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("nextlayer overlay pipeline"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &line_shader,
                entry_point: Some("vs_main"),
                compilation_options: Default::default(),
                buffers: &[wgpu::VertexBufferLayout {
                    array_stride: std::mem::size_of::<LineVertex>() as u64,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &[
                        wgpu::VertexAttribute {
                            format: wgpu::VertexFormat::Float32x3,
                            offset: 0,
                            shader_location: 0,
                        },
                        wgpu::VertexAttribute {
                            format: wgpu::VertexFormat::Float32x3,
                            offset: 12,
                            shader_location: 1,
                        },
                    ],
                }],
            },
            fragment: Some(wgpu::FragmentState {
                module: &line_shader,
                entry_point: Some("fs_main"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: color_format,
                    blend: Some(wgpu::BlendState::REPLACE),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::LineList,
                ..Default::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: DEPTH_FORMAT,
                depth_write_enabled: Some(false),
                depth_compare: Some(wgpu::CompareFunction::Always),
                stencil: wgpu::StencilState::default(),
                bias: wgpu::DepthBiasState::default(),
            }),
            multisample: wgpu::MultisampleState {
                count: SAMPLE_COUNT,
                ..Default::default()
            },
            multiview_mask: None,
            cache: None,
        });

        let mesh_buffer = vertex_buffer(device, "nextlayer mesh vertices", &scene.mesh);
        let line_buffer = vertex_buffer(device, "nextlayer line vertices", &scene.lines);
        let overlay_buffer = vertex_buffer(device, "nextlayer overlay vertices", &scene.overlay);

        Self {
            mesh_pipeline,
            line_pipeline,
            overlay_pipeline,
            globals_buffer,
            bind_group,
            mesh_buffer,
            mesh_vertices: scene.mesh.len() as u32,
            line_buffer,
            line_vertices: scene.lines.len() as u32,
            overlay_buffer,
            overlay_vertices: scene.overlay.len() as u32,
            depth: None,
            colour: None,
            color_format,
        }
    }

    /// Samples per pixel this renderer draws with, for the tests and the status line.
    pub fn sample_count(&self) -> u32 {
        SAMPLE_COUNT
    }

    pub fn color_format(&self) -> wgpu::TextureFormat {
        self.color_format
    }

    /// Replaces the geometry, keeping the pipelines and the depth target.
    ///
    /// Loading a model or changing the selection calls this instead of rebuilding
    /// the whole renderer, which would recompile both shader pipelines.
    pub fn upload_scene(&mut self, device: &wgpu::Device, scene: &Scene) {
        self.mesh_buffer = vertex_buffer(device, "nextlayer mesh vertices", &scene.mesh);
        self.mesh_vertices = scene.mesh.len() as u32;
        self.line_buffer = vertex_buffer(device, "nextlayer line vertices", &scene.lines);
        self.line_vertices = scene.lines.len() as u32;
        self.overlay_buffer = vertex_buffer(device, "nextlayer overlay vertices", &scene.overlay);
        self.overlay_vertices = scene.overlay.len() as u32;
    }

    /// Draws `scene` into `view`, whose size is `size` in device pixels.
    ///
    /// `clear` is the colour behind everything, in the same 0..=1 scale wgpu uses. It comes
    /// from the palette rather than from a constant here: the canvas behind the plate is part
    /// of the application's look, and the Qt application paints it a warm grey taken from its
    /// own palette (`viewportBackground`), not black.
    ///
    /// Neither dimension may be zero: a zero-sized attachment is a wgpu validation error,
    /// and GPUI can ask for a 0-pixel viewport while a panel is being collapsed.
    pub fn render(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        view: &wgpu::TextureView,
        size: [u32; 2],
        view_projection: Mat4,
        clear: [f32; 3],
    ) {
        let width = size[0].max(1);
        let height = size[1].max(1);
        self.ensure_targets(device, width, height);

        let globals = Globals {
            view_proj: view_projection.to_cols_array_2d(),
            light_dir: [LIGHT_DIR[0], LIGHT_DIR[1], LIGHT_DIR[2], 0.0],
        };
        queue.write_buffer(&self.globals_buffer, 0, bytemuck::bytes_of(&globals));

        let depth = self.depth.as_ref().expect("depth target created above");
        let colour = self.colour.as_ref().expect("colour target created above");

        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("nextlayer encoder"),
        });
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("nextlayer scene pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    // Drawn into the multisampled texture and resolved into the
                    // caller's view, so GPUI composites the antialiased result.
                    view: &colour.view,
                    resolve_target: Some(view),
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color {
                            r: clear[0] as f64,
                            g: clear[1] as f64,
                            b: clear[2] as f64,
                            a: 1.0,
                        }),
                        store: wgpu::StoreOp::Discard,
                    },
                    depth_slice: None,
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &depth.view,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.0),
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                ..Default::default()
            });

            if self.mesh_vertices > 0 {
                pass.set_pipeline(&self.mesh_pipeline);
                pass.set_bind_group(0, &self.bind_group, &[]);
                pass.set_vertex_buffer(0, self.mesh_buffer.slice(..));
                pass.draw(0..self.mesh_vertices, 0..1);
            }

            if self.line_vertices > 0 {
                pass.set_pipeline(&self.line_pipeline);
                pass.set_bind_group(0, &self.bind_group, &[]);
                pass.set_vertex_buffer(0, self.line_buffer.slice(..));
                pass.draw(0..self.line_vertices, 0..1);
            }

            // Last, with the depth test off, so the gizmo is never hidden.
            if self.overlay_vertices > 0 {
                pass.set_pipeline(&self.overlay_pipeline);
                pass.set_bind_group(0, &self.bind_group, &[]);
                pass.set_vertex_buffer(0, self.overlay_buffer.slice(..));
                pass.draw(0..self.overlay_vertices, 0..1);
            }
        }
        queue.submit([encoder.finish()]);
    }

    /// Creates or resizes the multisampled colour target and the depth target.
    ///
    /// Both must have the same size and sample count: a depth attachment for a
    /// multisampled pass has to be multisampled too.
    fn ensure_targets(&mut self, device: &wgpu::Device, width: u32, height: u32) {
        let size = (width, height);
        if self.depth.as_ref().is_none_or(|depth| depth.size != size) {
            let texture = device.create_texture(&wgpu::TextureDescriptor {
                label: Some("nextlayer depth"),
                size: wgpu::Extent3d {
                    width,
                    height,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: SAMPLE_COUNT,
                dimension: wgpu::TextureDimension::D2,
                format: DEPTH_FORMAT,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
                view_formats: &[],
            });
            let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
            self.depth = Some(DepthTarget {
                _texture: texture,
                view,
                size,
            });
        }
        if self
            .colour
            .as_ref()
            .is_none_or(|colour| colour.size != size)
        {
            let texture = device.create_texture(&wgpu::TextureDescriptor {
                label: Some("nextlayer msaa colour"),
                size: wgpu::Extent3d {
                    width,
                    height,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: SAMPLE_COUNT,
                dimension: wgpu::TextureDimension::D2,
                format: self.color_format,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
                view_formats: &[],
            });
            let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
            self.colour = Some(MsaaTarget {
                _texture: texture,
                view,
                size,
            });
        }
    }
}

/// Uploads vertices, tolerating an empty list (wgpu rejects a zero-sized buffer, and
/// the scene legitimately has no mesh before a model is loaded).
fn vertex_buffer<T: Pod>(device: &wgpu::Device, label: &str, vertices: &[T]) -> wgpu::Buffer {
    if vertices.is_empty() {
        return device.create_buffer(&wgpu::BufferDescriptor {
            label: Some(label),
            size: std::mem::size_of::<T>() as u64,
            usage: wgpu::BufferUsages::VERTEX,
            mapped_at_creation: false,
        });
    }
    device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some(label),
        contents: bytemuck::cast_slice(vertices),
        usage: wgpu::BufferUsages::VERTEX,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_scene_is_drawn_with_multisampling() {
        // Single-pixel speckles on a bead wall are an aliasing problem: a bead is a
        // fraction of a millimetre wide and its faces meet at edges far finer than a
        // pixel. A const assertion keeps a tidy-up from silently dropping the sample
        // count to 1.
        const { assert!(SAMPLE_COUNT >= 4, "the offscreen pass must be multisampled") };
        assert_eq!(
            SAMPLE_COUNT % 2,
            0,
            "sample counts are powers or multiples of 2"
        );
    }

    #[test]
    fn globals_match_the_wgsl_uniform_layout() {
        // mat4x4<f32> is 64 bytes, then a vec4; both 16-byte aligned.
        assert_eq!(std::mem::size_of::<Globals>(), 80);
    }

    #[test]
    fn vertex_strides_match_the_pipeline_layouts() {
        assert_eq!(std::mem::size_of::<MeshVertex>() as u64, 36);
        assert_eq!(std::mem::size_of::<LineVertex>() as u64, 24);
    }
}
