// SPDX-License-Identifier: AGPL-3.0-or-later
//! wgpu rendering for the NextLayer-Rust viewport.
//!
//! The renderer owns pipelines, buffers and a depth texture. It does **not** own a
//! surface or a window: GPUI-CE owns the device, and the caller hands in an
//! offscreen texture view to draw into. That keeps this crate free of GUI code and
//! makes the GPU work testable in isolation.

#![forbid(unsafe_code)]

pub mod plate_asset;
pub mod scene;
pub mod thumbnail;

use bytemuck::{Pod, Zeroable};
use glam::Mat4;
use nextlayer_core::ModelMesh;
use std::sync::Arc;
use wgpu::util::DeviceExt;

pub use plate_asset::{PlateTexture, load_plate_mesh, load_plate_texture};
pub use scene::{DecalVertex, LineVertex, MeshVertex, ObjectDraw, Scene};

const DEPTH_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;

/// The half-resolution ambient-occlusion map's format: 16-bit float, as libvgcode's `R16F`
/// target is (D217).
const AO_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::R16Float;
/// Eye-space normals, the ambient-occlusion geometry pass's only colour output.
const AO_GBUFFER_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;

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
    /// The view matrix on its own, because the lights are pinned to the camera (D136).
    view: [[f32; 4]; 4],
    /// Where the eye is. `w` is padding.
    eye: [f32; 4],
    /// Three per-frame numbers the bed's passes need, and one float of padding.
    ///
    /// `x` - millimetres of plate one screen pixel spans at the orbit target: the grid's line
    /// width. `y` - how far the bed's pictures stand above the plate, in millimetres. `z` - how
    /// far the grid and the rim stand above *that*. All three are described where they are
    /// computed and used, but the reason they are per frame is the same: a 32-bit depth buffer
    /// resolves about `z^2 * 1e-7 / near` millimetres, so a fixed 10 um lift was below what this
    /// buffer can tell apart and the artwork and the plate fought over every pixel as the camera
    /// turned (D194).
    ///
    /// The grid's line width is this, not `fwidth` of the interpolated position: `fwidth` is
    /// resolved per 2x2 quad and per triangle, so on a fan it steps at every triangle seam and
    /// the lines change width as the camera turns - which reads as the grid crawling and
    /// shimmering over the bed. Both references pass one number per frame instead
    /// (`bedgrid.frag`'s `pixelSize`), and a number that only changes when the camera does is
    /// flicker-free by construction (D192).
    mm_per_pixel: [f32; 4],
}

/// The reference's ambient occlusion, as `GraphicsSettings.hpp` runs it (D217).
///
/// The Qt application's toolpath preview is libvgcode over the shared scene renderer, whose
/// default shading type is `ShadingType::PBR` — past `Shadows`, so `ao_enabled()` is true — with
/// `AmbientOcclusion`'s defaults. `ao.wgsl` and `ao_blur.wgsl` carry these same numbers as
/// constants: 32 kernel samples, a 4 x 4 rotation noise, a 5-tap horizontal then vertical box
/// blur, an AO map at half the viewport's resolution, radius 30 mm, bias 1.5, z threshold 5 mm
/// and intensity 1.0. The numbers live in one place here so a change starts from the reference.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AoSettings {
    pub kernel_size: u32,
    pub noise_size: u32,
    pub blur_taps: u32,
    pub scale: u32,
    pub radius_mm: f32,
    pub bias: f32,
    pub z_threshold: f32,
    pub intensity: f32,
}

/// `GraphicsSettings.hpp`'s `AmbientOcclusion` defaults, value for value.
pub const REFERENCE_AO: AoSettings = AoSettings {
    kernel_size: 32,
    noise_size: 4,
    blur_taps: 5,
    scale: 2,
    radius_mm: 30.0,
    bias: 1.5,
    z_threshold: 5.0,
    intensity: 1.0,
};

/// One frame's camera, as the renderer needs it.
///
/// `clear` is the colour behind everything, in the same 0..=1 scale wgpu uses: it comes from the
/// palette rather than from a constant, because the canvas behind the plate is part of the
/// application's look. `eye` is the camera's position, for the toolpath's highlight.
#[derive(Clone, Copy, Debug)]
pub struct Frame {
    pub view_projection: Mat4,
    /// The projection matrix alone: the ambient-occlusion pass projects its samples with it.
    pub projection: Mat4,
    /// The view matrix alone: the fragment shader needs it to put a normal into the space the
    /// lights live in (D136).
    pub view: Mat4,
    pub eye: glam::Vec3,
    pub clear: [f32; 3],
    /// Whether to run the ambient-occlusion passes this frame (D217).
    ///
    /// Qt's toolpath renderer runs them and its model viewport does not (`aoEnabled: false` in
    /// `Viewport.qml`); this renderer draws both, so the caller says which is up.
    pub ambient_occlusion: bool,
    /// Millimetres of plate per screen pixel at the orbit target: the grid's line width.
    pub mm_per_pixel: f32,
    /// How far the bed's pictures stand above the plate, in millimetres.
    pub decal_lift_mm: f32,
    /// How far the grid and the plate's rim stand above that.
    pub overlay_lift_mm: f32,
}

/// White, which is what an object's own vertices are uploaded as.
///
/// The object's colour is a uniform (`ModelUniform::tint`), not a vertex field: a selection
/// changing colour must not mean re-sending 28 MiB of vertices (D92).
const OBJECT_VERTEX_COLOR: [f32; 3] = [1.0, 1.0, 1.0];

/// The fewest model slots the uniform buffer has room for, whatever the plate holds.
///
/// Growing it means recreating the buffer and its bind group, so one plate-sized allocation
/// up front is cheaper than doing that on the frame the second object arrives.
const MIN_MODEL_SLOTS: u32 = 8;

/// One object's placement and colour: the whole of a drag frame's traffic.
///
/// The vertices stay in their own buffer and the shader is told where to put them. 128 bytes,
/// one `write_buffer` per rebuild, against the 28 MiB a Benchy frame used to send (D90, D92).
#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
struct ModelUniform {
    /// The model matrix, one `vec4` per column so the byte layout is written down here
    /// rather than inherited from `glam`'s.
    model: [[f32; 4]; 4],
    /// Inverse-transpose of the model's linear part: three columns padded to 16 bytes each,
    /// which is exactly what `mat3x3<f32>` occupies in a uniform block.
    normal: [[f32; 4]; 3],
    /// Multiplies the vertex colour. `w` is the **no-lighting** flag: 1.0 draws the object in
    /// its own colour, flat, which is what a highlight wants (Qt's `NoLighting`, D138).
    tint: [f32; 4],
    /// How much of the plate's own grain this object takes, in `x`, and three floats of
    /// padding.
    ///
    /// A print bed is a textured sheet, not a colour: OrcaSlicer tiles a picture of its PEI
    /// surface over the plate (`resources/images/bed_pei.png`, 80 x 80, mean (187,166,131),
    /// sigma 32) and the grain is what makes a bed read as a surface rather than a swatch. This
    /// draws the same idea as a field computed in the shader, so no picture of somebody else's
    /// bed ends up in this repository (D196).
    surface: [f32; 4],
}

impl ModelUniform {
    /// Bytes one instance takes. Also the layout's `min_binding_size`.
    const SIZE: u64 = std::mem::size_of::<Self>() as u64;

    /// Where the vertices already are, in this colour: the stage's own entry.
    ///
    /// The stage is **unlit**, which is what Qt draws its plate, its slab and its grid with
    /// (`PrincipledMaterial.NoLighting`). A lit plate takes a gradient across its face and a band
    /// along its bevelled rim, so one plate reads as two tones from a low camera; unlit it is one
    /// tone from every angle, which is what the reference measures (D187).
    fn identity(tint: [f32; 3]) -> Self {
        Self::identity_flat(tint, true)
    }

    /// The same entry with the no-lighting flag chosen by the caller.
    fn identity_flat(tint: [f32; 3], unlit: bool) -> Self {
        Self {
            model: Mat4::IDENTITY.to_cols_array_2d(),
            normal: [
                [1.0, 0.0, 0.0, 0.0],
                [0.0, 1.0, 0.0, 0.0],
                [0.0, 0.0, 1.0, 0.0],
            ],
            tint: [tint[0], tint[1], tint[2], if unlit { 1.0 } else { 0.0 }],
            // The stage is the bed: it carries the grain. Everything else is a part, which has
            // its own surface and must not look like the sheet (D196).
            surface: [1.0, 0.0, 0.0, 0.0],
        }
    }

    fn for_object(draw: &ObjectDraw) -> Self {
        let model = draw.model.to_cols_array_2d();
        let normal = draw.normal_matrix();
        Self {
            model,
            normal: [
                [normal.x_axis.x, normal.x_axis.y, normal.x_axis.z, 0.0],
                [normal.y_axis.x, normal.y_axis.y, normal.y_axis.z, 0.0],
                [normal.z_axis.x, normal.z_axis.y, normal.z_axis.z, 0.0],
            ],
            tint: [
                draw.tint[0],
                draw.tint[1],
                draw.tint[2],
                if draw.unlit { 1.0 } else { 0.0 },
            ],
            surface: [0.0, 0.0, 0.0, 0.0],
        }
    }
}

/// The ambient-occlusion pass's uniform block, laid out for `ao.wgsl`'s `AoParams`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
struct AoParams {
    projection: [[f32; 4]; 4],
    inverse_projection: [[f32; 4]; 4],
    /// x, y: the full-resolution viewport in pixels; z, w: the AO map's own size.
    viewport: [f32; 4],
    /// x: radius (mm), y: bias, z: z threshold, w: intensity — `REFERENCE_AO`.
    config: [f32; 4],
}

impl AoParams {
    const SIZE: u64 = std::mem::size_of::<Self>() as u64;
}

/// What one wanted mesh needs from the caller.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MeshSlot {
    /// Which of the GPU's per-object buffers holds it.
    pub slot: usize,
    /// The vertices are not on the GPU yet: they must be uploaded into `slot` first.
    pub upload: bool,
}

/// Which object meshes the GPU already holds, and how many times it was sent any.
///
/// Keyed by the mesh's own address, and the entry keeps that `Arc` alive: the address cannot
/// be handed to a *different* mesh while it is cached, so `Arc::ptr_eq` here means "these are
/// the same vertices" and not "something is at the same address".
///
/// Deliberately free of wgpu types: this is the decision, and it is the part a test can prove
/// without a GPU — thirty drag frames plan thirty reuses and one upload (D92).
#[derive(Debug, Default)]
pub struct MeshCache {
    /// One entry per GPU buffer. `None` is a free slot whose buffer can be reused.
    slots: Vec<Option<Arc<ModelMesh>>>,
    uploads: u64,
}

impl MeshCache {
    /// Frees the slots of deleted objects, and says what each wanted mesh needs.
    pub fn plan(&mut self, wanted: &[Arc<ModelMesh>]) -> Vec<MeshSlot> {
        // A slot whose mesh nothing else holds belongs to an object that is gone: this cache
        // holds the only clone, so a strong count of one means no document refers to it.
        for slot in &mut self.slots {
            if slot
                .as_ref()
                .is_some_and(|mesh| Arc::strong_count(mesh) == 1)
            {
                *slot = None;
            }
        }

        let mut plan = Vec::with_capacity(wanted.len());
        for mesh in wanted {
            if let Some((index, _)) = self
                .slots
                .iter()
                .enumerate()
                .find(|(_, held)| held.as_ref().is_some_and(|held| Arc::ptr_eq(held, mesh)))
            {
                plan.push(MeshSlot {
                    slot: index,
                    upload: false,
                });
                continue;
            }
            let index = match self.slots.iter().position(Option::is_none) {
                Some(free) => free,
                None => {
                    self.slots.push(None);
                    self.slots.len() - 1
                }
            };
            self.slots[index] = Some(mesh.clone());
            self.uploads += 1;
            plan.push(MeshSlot {
                slot: index,
                upload: true,
            });
        }
        plan
    }

    /// How many meshes have been sent to the GPU since the renderer was built.
    pub fn uploads(&self) -> u64 {
        self.uploads
    }

    /// Buffers the caller must have, which is one per slot ever allocated.
    pub fn slots(&self) -> usize {
        self.slots.len()
    }
}

/// GPU resources for the viewport.
pub struct Renderer {
    mesh_pipeline: wgpu::RenderPipeline,
    line_pipeline: wgpu::RenderPipeline,
    overlay_pipeline: wgpu::RenderPipeline,
    /// Text and symbols lying on the plate, textured from the chrome atlas (D93).
    decal_pipeline: wgpu::RenderPipeline,
    /// The bed grid: a distance field over one quad rather than line geometry (D190).
    grid_pipeline: wgpu::RenderPipeline,
    grid_buffer: VertexBuffer,
    globals_buffer: wgpu::Buffer,
    bind_group: wgpu::BindGroup,
    /// Decal group 1: the plate artwork or chrome atlas.
    texture_layout: wgpu::BindGroupLayout,
    /// Mesh group 1: the per-object model matrix, read through a dynamic offset so one buffer
    /// and one bind group serve every object drawn.
    model_layout: wgpu::BindGroupLayout,
    model_buffer: wgpu::Buffer,
    model_bind_group: wgpu::BindGroup,
    /// Bytes per entry in `model_buffer`: the device's uniform-offset alignment, rounded up
    /// from the 128 a `ModelUniform` takes.
    model_slot_size: u32,
    /// Entries `model_buffer` holds. Entry 0 is the stage's identity matrix.
    model_slots: u32,
    /// The plate's chrome: white glyphs and text on transparent, sampled by the decal pass.
    chrome_bind_group: wgpu::BindGroup,
    mesh_buffer: VertexBuffer,
    line_buffer: VertexBuffer,
    overlay_buffer: VertexBuffer,
    /// Pictures lying on the plate: the plate's name, its number and its button glyphs.
    decal_buffer: VertexBuffer,
    /// The bed picture, drawn with the decal pipeline but sampled from the plate texture: it
    /// is a mostly-transparent image that has to blend, not a lit surface (D190).
    artwork_buffer: VertexBuffer,
    /// The bed picture itself, for that pass.
    artwork_bind_group: wgpu::BindGroup,
    /// The GPU's copy of each object's vertices, indexed by [`MeshCache`] slot.
    object_buffers: Vec<VertexBuffer>,
    /// Which slots hold which meshes, and how many uploads there have been.
    object_meshes: MeshCache,
    /// One entry per object drawn: the slot its vertices are in, and how to draw them.
    object_draws: Vec<(usize, ModelUniform)>,
    depth: Option<DepthTarget>,
    colour: Option<MsaaTarget>,
    color_format: wgpu::TextureFormat,
    /// The ambient-occlusion geometry pass: the mesh vertex shader with a fragment shader that
    /// writes eye-space normals (D217).
    gbuffer_pipeline: wgpu::RenderPipeline,
    ao_pipeline: wgpu::RenderPipeline,
    ao_blur_h_pipeline: wgpu::RenderPipeline,
    ao_blur_v_pipeline: wgpu::RenderPipeline,
    ao_params_buffer: wgpu::Buffer,
    ao_params_bind_group: wgpu::BindGroup,
    ao_depth_layout: wgpu::BindGroupLayout,
    ao_texel_layout: wgpu::BindGroupLayout,
    ao_sample_layout: wgpu::BindGroupLayout,
    ao_linear_sampler: wgpu::Sampler,
    /// 1 x 1 white, bound as the AO map whenever the frame is not the preview: the mesh shader's
    /// ambient term is then multiplied by 1.0, exactly its shading before D217.
    _ao_white_texture: wgpu::Texture,
    ao_white_bind_group: wgpu::BindGroup,
    ao: Option<AoTargets>,
}

/// The ambient-occlusion targets, resized with the viewport.
struct AoTargets {
    size: (u32, u32),
    /// The geometry pass's attachments: eye-space normal colour and depth.
    normal_view: wgpu::TextureView,
    depth_view: wgpu::TextureView,
    /// The AO map, the horizontal blur's output and the final map, at half resolution.
    raw_view: wgpu::TextureView,
    hblur_view: wgpu::TextureView,
    final_view: wgpu::TextureView,
    /// Group 1 of the AO pass (depth + normal), group 0 of each blur, and the mesh shader's AO map.
    depth_bind_group: wgpu::BindGroup,
    raw_bind_group: wgpu::BindGroup,
    hblur_bind_group: wgpu::BindGroup,
    sample_bind_group: wgpu::BindGroup,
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
    pub fn new(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        color_format: wgpu::TextureFormat,
        scene: &Scene,
    ) -> Self {
        let globals = Globals {
            view_proj: Mat4::IDENTITY.to_cols_array_2d(),
            view: Mat4::IDENTITY.to_cols_array_2d(),
            eye: [0.0, 0.0, 0.0, 0.0],
            mm_per_pixel: [0.1, 0.3, 0.4, 0.0],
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

        // Only the decal pipeline samples artwork (D190).
        let texture_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("nextlayer plate artwork layout"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });
        // The chrome atlas starts as a white 1x1, so the decal pass always has a texture bound;
        // the app replaces it as soon as it has one (D93).
        let chrome_bind_group =
            plate_bind_group(device, queue, &texture_layout, &PlateTexture::white());

        // Mesh group 1 is each object's placement and colour, reached through a dynamic offset:
        // one buffer, one bind group, and one uniform write per rebuild instead of one buffer
        // per object (D92 records the choice against a storage buffer indexed by instance).
        let model_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("nextlayer model layout"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: true,
                    min_binding_size: std::num::NonZeroU64::new(ModelUniform::SIZE),
                },
                count: None,
            }],
        });
        let model_slot_size = uniform_slot_size(device);
        let model_slots = Self::slots_for(scene.objects.len());
        let model_buffer = model_buffer(device, model_slots, model_slot_size);
        let model_bind_group =
            model_bind_group(device, &model_layout, &model_buffer, model_slot_size);

        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("nextlayer pipeline layout"),
            bind_group_layouts: &[Some(&bind_group_layout), Some(&model_layout)],
            immediate_size: 0,
        });

        // Ambient occlusion's layouts (D217). The mesh pipeline takes the AO map as group 2;
        // the occlusion pass reads the geometry pass's depth and normals; the blur passes read
        // one float texture.
        let ao_params_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("nextlayer ao params layout"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: std::num::NonZeroU64::new(AoParams::SIZE),
                },
                count: None,
            }],
        });
        let ao_depth_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("nextlayer ao gbuffer layout"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Depth,
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: false },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
            ],
        });
        let ao_texel_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("nextlayer ao blur layout"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: false },
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
                count: None,
            }],
        });
        let ao_sample_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("nextlayer ao sample layout"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });
        let mesh_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("nextlayer mesh layout"),
            bind_group_layouts: &[
                Some(&bind_group_layout),
                Some(&model_layout),
                Some(&ao_sample_layout),
            ],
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
            layout: Some(&mesh_layout),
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
                        wgpu::VertexAttribute {
                            format: wgpu::VertexFormat::Uint32,
                            offset: 36,
                            shader_location: 3,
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
                // **No depth bias here.** wgpu validation forbids depth bias on a
                // `LineList` topology ("Depth bias is not compatible with non-triangle
                // topology LineList"): with a constant -64 the pipeline was invalid, and the
                // first frame that drew a line (a generated slab's rim, i.e. the second plate
                // the moment one was added) had its whole command buffer rejected, leaving the
                // viewport frozen on its last frame (D210). Lines are lifted geometrically
                // instead (`RIM_LIFT_MM`), which is what the rim already did.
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

        // The decal pass has a layout of its own: it reads the view-projection and the chrome
        // atlas, and nothing else. The model uniform and the bed artwork are for geometry that
        // is drawn rather than pictured (D93).
        let decal_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("nextlayer decal shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("shaders/decal.wgsl").into()),
        });
        let decal_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("nextlayer decal layout"),
            bind_group_layouts: &[Some(&bind_group_layout), Some(&texture_layout)],
            immediate_size: 0,
        });
        let decal_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("nextlayer decal pipeline"),
            layout: Some(&decal_layout),
            vertex: wgpu::VertexState {
                module: &decal_shader,
                entry_point: Some("vs_main"),
                compilation_options: Default::default(),
                buffers: &[wgpu::VertexBufferLayout {
                    array_stride: std::mem::size_of::<DecalVertex>() as u64,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &[
                        wgpu::VertexAttribute {
                            format: wgpu::VertexFormat::Float32x3,
                            offset: 0,
                            shader_location: 0,
                        },
                        wgpu::VertexAttribute {
                            format: wgpu::VertexFormat::Float32x4,
                            offset: 12,
                            shader_location: 1,
                        },
                        wgpu::VertexAttribute {
                            format: wgpu::VertexFormat::Float32x2,
                            offset: 28,
                            shader_location: 2,
                        },
                    ],
                }],
            },
            fragment: Some(wgpu::FragmentState {
                module: &decal_shader,
                entry_point: Some("fs_main"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: color_format,
                    // Premultiplied alpha: a chrome picture carries its own colours and its own
                    // coverage, and one that is itself translucent (a button's 82% fill) has to
                    // composite the way Qt's `Rectangle` does (D94).
                    blend: Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                cull_mode: None,
                ..Default::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: DEPTH_FORMAT,
                // Tested, so a model standing on the plate hides the chrome over it; not
                // written, so a glyph's transparent pixels do not punch a hole behind them.
                depth_write_enabled: Some(false),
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

        // Built before the struct takes the layout by value.
        let artwork_bind_group =
            plate_bind_group(device, queue, &texture_layout, &PlateTexture::white());

        // The bed grid: the same vertex layout and the same blending as a decal, but its own
        // shader - a distance field that draws one-pixel lines at any zoom and fades a spacing
        // out when its cells get small (D190). No texture: everything it needs is the fragment
        // position in plate millimetres and its own derivative.
        let grid_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("nextlayer grid shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("shaders/grid.wgsl").into()),
        });
        let grid_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("nextlayer grid layout"),
            bind_group_layouts: &[Some(&bind_group_layout)],
            immediate_size: 0,
        });
        let grid_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("nextlayer grid pipeline"),
            layout: Some(&grid_layout),
            vertex: wgpu::VertexState {
                module: &grid_shader,
                entry_point: Some("vs_main"),
                compilation_options: Default::default(),
                buffers: &[wgpu::VertexBufferLayout {
                    array_stride: std::mem::size_of::<DecalVertex>() as u64,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &[
                        wgpu::VertexAttribute {
                            format: wgpu::VertexFormat::Float32x3,
                            offset: 0,
                            shader_location: 0,
                        },
                        wgpu::VertexAttribute {
                            format: wgpu::VertexFormat::Float32x4,
                            offset: 12,
                            shader_location: 1,
                        },
                        wgpu::VertexAttribute {
                            format: wgpu::VertexFormat::Float32x2,
                            offset: 28,
                            shader_location: 2,
                        },
                    ],
                }],
            },
            fragment: Some(wgpu::FragmentState {
                module: &grid_shader,
                entry_point: Some("fs_main"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: color_format,
                    blend: Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                cull_mode: None,
                ..Default::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: DEPTH_FORMAT,
                depth_write_enabled: Some(false),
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
        // The ambient-occlusion geometry pass: the same vertices, model matrices and view
        // projection as the mesh pass, writing eye-space normals for ao.wgsl (D217).
        let gbuffer_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("nextlayer ao gbuffer pipeline"),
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
                        wgpu::VertexAttribute {
                            format: wgpu::VertexFormat::Uint32,
                            offset: 36,
                            shader_location: 3,
                        },
                    ],
                }],
            },
            fragment: Some(wgpu::FragmentState {
                module: &mesh_shader,
                entry_point: Some("fs_gbuffer"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: AO_GBUFFER_FORMAT,
                    blend: Some(wgpu::BlendState::REPLACE),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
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
            multisample: wgpu::MultisampleState::default(),
            multiview_mask: None,
            cache: None,
        });

        let ao_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("nextlayer ao shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("shaders/ao.wgsl").into()),
        });
        let ao_blur_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("nextlayer ao blur shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("shaders/ao_blur.wgsl").into()),
        });
        let ao_pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("nextlayer ao layout"),
            bind_group_layouts: &[Some(&ao_params_layout), Some(&ao_depth_layout)],
            immediate_size: 0,
        });
        let ao_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("nextlayer ao pipeline"),
            layout: Some(&ao_pipeline_layout),
            vertex: wgpu::VertexState {
                module: &ao_shader,
                entry_point: Some("vs_fullscreen"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            fragment: Some(wgpu::FragmentState {
                module: &ao_shader,
                entry_point: Some("fs_ao"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: AO_FORMAT,
                    blend: Some(wgpu::BlendState::REPLACE),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview_mask: None,
            cache: None,
        });
        let ao_blur_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("nextlayer ao blur pipeline layout"),
            bind_group_layouts: &[Some(&ao_texel_layout)],
            immediate_size: 0,
        });
        let ao_blur_pipeline = |entry: &str| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("nextlayer ao blur pipeline"),
                layout: Some(&ao_blur_layout),
                vertex: wgpu::VertexState {
                    module: &ao_blur_shader,
                    entry_point: Some("vs_fullscreen"),
                    compilation_options: Default::default(),
                    buffers: &[],
                },
                fragment: Some(wgpu::FragmentState {
                    module: &ao_blur_shader,
                    entry_point: Some(entry),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: AO_FORMAT,
                        blend: Some(wgpu::BlendState::REPLACE),
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                }),
                primitive: wgpu::PrimitiveState::default(),
                depth_stencil: None,
                multisample: wgpu::MultisampleState::default(),
                multiview_mask: None,
                cache: None,
            })
        };
        let ao_blur_h_pipeline = ao_blur_pipeline("fs_hblur");
        let ao_blur_v_pipeline = ao_blur_pipeline("fs_vblur");

        let ao_params = AoParams {
            projection: Mat4::IDENTITY.to_cols_array_2d(),
            inverse_projection: Mat4::IDENTITY.to_cols_array_2d(),
            viewport: [1.0, 1.0, 1.0, 1.0],
            config: [
                REFERENCE_AO.radius_mm,
                REFERENCE_AO.bias,
                REFERENCE_AO.z_threshold,
                REFERENCE_AO.intensity,
            ],
        };
        let ao_params_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("nextlayer ao params"),
            contents: bytemuck::bytes_of(&ao_params),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });
        let ao_params_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("nextlayer ao params"),
            layout: &ao_params_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: ao_params_buffer.as_entire_binding(),
            }],
        });
        let ao_linear_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("nextlayer ao sampler"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            address_mode_w: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let ao_white_texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("nextlayer ao white"),
            size: wgpu::Extent3d {
                width: 1,
                height: 1,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::R8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &ao_white_texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            &[255u8],
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(1),
                rows_per_image: Some(1),
            },
            wgpu::Extent3d {
                width: 1,
                height: 1,
                depth_or_array_layers: 1,
            },
        );
        let ao_white_view = ao_white_texture.create_view(&wgpu::TextureViewDescriptor::default());
        let ao_white_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("nextlayer ao white"),
            layout: &ao_sample_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&ao_white_view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&ao_linear_sampler),
                },
            ],
        });

        let mut renderer = Self {
            mesh_pipeline,
            line_pipeline,
            overlay_pipeline,
            decal_pipeline,
            grid_pipeline,
            grid_buffer: VertexBuffer::empty(device, "nextlayer bed grid"),
            globals_buffer,
            bind_group,
            texture_layout,
            model_layout,
            model_buffer,
            model_bind_group,
            model_slot_size,
            model_slots,
            chrome_bind_group,
            mesh_buffer: VertexBuffer::empty(device, "nextlayer mesh vertices"),
            line_buffer: VertexBuffer::empty(device, "nextlayer line vertices"),
            overlay_buffer: VertexBuffer::empty(device, "nextlayer overlay vertices"),
            decal_buffer: VertexBuffer::empty(device, "nextlayer chrome decals"),
            artwork_buffer: VertexBuffer::empty(device, "nextlayer bed picture"),
            artwork_bind_group,
            object_buffers: Vec::new(),
            object_meshes: MeshCache::default(),
            object_draws: Vec::new(),
            depth: None,
            colour: None,
            color_format,
            gbuffer_pipeline,
            ao_pipeline,
            ao_blur_h_pipeline,
            ao_blur_v_pipeline,
            ao_params_buffer,
            ao_params_bind_group,
            ao_depth_layout,
            ao_texel_layout,
            ao_sample_layout,
            ao_linear_sampler,
            _ao_white_texture: ao_white_texture,
            ao_white_bind_group,
            ao: None,
        };
        // One path for the first scene and every later one, so the two cannot disagree about
        // what an upload means.
        renderer.upload_scene(device, queue, scene);
        renderer
    }

    /// Entries needed for `objects` objects: one identity entry for the stage, then one each.
    fn slots_for(objects: usize) -> u32 {
        (objects as u32 + 1)
            .next_power_of_two()
            .max(MIN_MODEL_SLOTS)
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
    ///
    /// An object's vertices are sent to the GPU only the first time its mesh is seen here;
    /// afterwards this is one uniform write per object (D92).
    pub fn upload_scene(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, scene: &Scene) {
        self.mesh_buffer.upload(device, queue, &scene.mesh);
        self.line_buffer.upload(device, queue, &scene.lines);
        self.overlay_buffer.upload(device, queue, &scene.overlay);
        self.decal_buffer.upload(device, queue, &scene.decals);
        self.artwork_buffer.upload(device, queue, &scene.artwork);
        self.grid_buffer.upload(device, queue, &scene.grid);

        let wanted: Vec<Arc<ModelMesh>> = scene
            .objects
            .iter()
            .map(|draw| Arc::clone(&draw.mesh))
            .collect();
        let plan = self.object_meshes.plan(&wanted);
        while self.object_buffers.len() < self.object_meshes.slots() {
            self.object_buffers
                .push(VertexBuffer::empty(device, "nextlayer object vertices"));
        }
        for (draw, slot) in scene.objects.iter().zip(&plan) {
            if slot.upload {
                let vertices = object_vertices(&draw.mesh);
                self.object_buffers[slot.slot].upload(device, queue, &vertices);
            }
        }
        self.object_draws = scene
            .objects
            .iter()
            .zip(&plan)
            .map(|(draw, slot)| (slot.slot, ModelUniform::for_object(draw)))
            .collect();

        let needed = Self::slots_for(self.object_draws.len());
        if needed > self.model_slots {
            self.model_slots = needed;
            self.model_buffer = model_buffer(device, needed, self.model_slot_size);
            self.model_bind_group = model_bind_group(
                device,
                &self.model_layout,
                &self.model_buffer,
                self.model_slot_size,
            );
        }
        self.write_model_table(queue);
    }

    /// Sends the placement of every object drawn, and the stage's identity, to the GPU.
    ///
    /// The identity entry is rewritten too: it costs 128 bytes and it means the buffer is
    /// never in a state where a frame reads a stale entry.
    fn write_model_table(&self, queue: &wgpu::Queue) {
        let slot_size = self.model_slot_size;
        let size = ModelUniform::SIZE as usize;
        let mut table = vec![0u8; (self.object_draws.len() + 1) * slot_size as usize];
        let stage = ModelUniform::identity(OBJECT_VERTEX_COLOR);
        table[..size].copy_from_slice(bytemuck::bytes_of(&stage));
        for (index, (_, uniform)) in self.object_draws.iter().enumerate() {
            let at = entry_offset(index, slot_size) as usize;
            table[at..at + size].copy_from_slice(bytemuck::bytes_of(uniform));
        }
        queue.write_buffer(&self.model_buffer, 0, &table);
    }

    /// How many times object vertices have been sent to the GPU.
    ///
    /// One per mesh, not one per frame: this is the counter that says a drag is not
    /// re-uploading the model (WP-04).
    pub fn mesh_uploads(&self) -> u64 {
        self.object_meshes.uploads()
    }

    /// Puts the chrome on the plate: the atlas of names, numbers and button glyphs, or `None`
    /// to take it away.
    ///
    /// Separate from [`Renderer::upload_scene`] for the same reason the bed artwork is: it
    /// changes when a plate is renamed or added, not when the model moves (D93).
    pub fn set_chrome_texture(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        atrophy: Option<&PlateTexture>,
    ) {
        self.chrome_bind_group = plate_bind_group(
            device,
            queue,
            &self.texture_layout,
            atrophy.unwrap_or(&PlateTexture::white()),
        );
    }

    /// Puts a bed picture on the plate, or takes it away (`None`).
    ///
    /// Separate from [`Renderer::upload_scene`] because the artwork changes when the owner
    /// drops a file in the bed directory, not when the model or the selection does. Uploading
    /// a few megabytes on every click would be wasted work.
    pub fn set_plate_texture(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        texture: Option<&PlateTexture>,
    ) {
        // The bed picture is sampled by the artwork pass through the decal pipeline, which
        // has a texture slot of its own (D190).
        self.artwork_bind_group = plate_bind_group(
            device,
            queue,
            &self.texture_layout,
            texture.unwrap_or(&PlateTexture::white()),
        );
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
        frame: Frame,
    ) {
        let Frame {
            view_projection,
            projection,
            view: view_matrix,
            eye,
            clear,
            ambient_occlusion,
            mm_per_pixel,
            decal_lift_mm,
            overlay_lift_mm,
        } = frame;
        let width = size[0].max(1);
        let height = size[1].max(1);
        self.ensure_targets(device, width, height);
        let ao_enabled = ambient_occlusion;
        if ao_enabled {
            self.ensure_ao(device, width, height);
            let half = self.ao.as_ref().map(|ao| ao.size).unwrap_or((1, 1));
            let params = AoParams {
                projection: projection.to_cols_array_2d(),
                inverse_projection: projection.inverse().to_cols_array_2d(),
                viewport: [width as f32, height as f32, half.0 as f32, half.1 as f32],
                config: [
                    REFERENCE_AO.radius_mm,
                    REFERENCE_AO.bias,
                    REFERENCE_AO.z_threshold,
                    REFERENCE_AO.intensity,
                ],
            };
            queue.write_buffer(&self.ao_params_buffer, 0, bytemuck::bytes_of(&params));
        }

        let globals = Globals {
            view_proj: view_projection.to_cols_array_2d(),
            view: view_matrix.to_cols_array_2d(),
            eye: [eye.x, eye.y, eye.z, 0.0],
            mm_per_pixel: [
                mm_per_pixel.max(1.0e-4),
                decal_lift_mm.max(0.0),
                overlay_lift_mm.max(0.0),
                0.0,
            ],
        };
        queue.write_buffer(&self.globals_buffer, 0, bytemuck::bytes_of(&globals));

        let depth = self.depth.as_ref().expect("depth target created above");
        let colour = self.colour.as_ref().expect("colour target created above");

        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("nextlayer encoder"),
        });
        if ao_enabled {
            let ao = self.ao.as_ref().expect("ao targets created above");
            // The ambient-occlusion geometry pass: eye-space normals and depth for the solid
            // geometry the preview draws (D217).
            {
                let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("nextlayer ao gbuffer pass"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: &ao.normal_view,
                        resolve_target: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                            store: wgpu::StoreOp::Store,
                        },
                        depth_slice: None,
                    })],
                    depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                        view: &ao.depth_view,
                        depth_ops: Some(wgpu::Operations {
                            load: wgpu::LoadOp::Clear(1.0),
                            store: wgpu::StoreOp::Store,
                        }),
                        stencil_ops: None,
                    }),
                    ..Default::default()
                });
                if self.mesh_buffer.len > 0 {
                    pass.set_pipeline(&self.gbuffer_pipeline);
                    pass.set_bind_group(0, &self.bind_group, &[]);
                    pass.set_bind_group(1, &self.model_bind_group, &[0]);
                    pass.set_vertex_buffer(0, self.mesh_buffer.buffer.slice(..));
                    pass.draw(0..self.mesh_buffer.len, 0..1);
                }
                let mut pipeline_set = self.mesh_buffer.len > 0;
                for (entry, (slot, _)) in self.object_draws.iter().enumerate() {
                    let vertices = &self.object_buffers[*slot];
                    if vertices.len == 0 {
                        continue;
                    }
                    if !pipeline_set {
                        pass.set_pipeline(&self.gbuffer_pipeline);
                        pass.set_bind_group(0, &self.bind_group, &[]);
                        pipeline_set = true;
                    }
                    let offset = entry_offset(entry, self.model_slot_size);
                    pass.set_bind_group(1, &self.model_bind_group, &[offset]);
                    pass.set_vertex_buffer(0, vertices.buffer.slice(..));
                    pass.draw(0..vertices.len, 0..1);
                }
            }
            // The occlusion pass, then the horizontal and vertical box blurs (D217).
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("nextlayer ao pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &ao.raw_view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                    depth_slice: None,
                })],
                ..Default::default()
            });
            pass.set_pipeline(&self.ao_pipeline);
            pass.set_bind_group(0, &self.ao_params_bind_group, &[]);
            pass.set_bind_group(1, &ao.depth_bind_group, &[]);
            pass.draw(0..3, 0..1);
            drop(pass);
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("nextlayer ao blur h pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &ao.hblur_view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                    depth_slice: None,
                })],
                ..Default::default()
            });
            pass.set_pipeline(&self.ao_blur_h_pipeline);
            pass.set_bind_group(0, &ao.raw_bind_group, &[]);
            pass.draw(0..3, 0..1);
            drop(pass);
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("nextlayer ao blur v pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &ao.final_view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                    depth_slice: None,
                })],
                ..Default::default()
            });
            pass.set_pipeline(&self.ao_blur_v_pipeline);
            pass.set_bind_group(0, &ao.hblur_bind_group, &[]);
            pass.draw(0..3, 0..1);
        }
        let ao_bind_group = if ao_enabled {
            &self
                .ao
                .as_ref()
                .expect("ao targets created above")
                .sample_bind_group
        } else {
            &self.ao_white_bind_group
        };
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

            // The stage first: its world positions are baked in, so its entry is the identity
            // matrix and its vertices are drawn exactly where they were built.
            if self.mesh_buffer.len > 0 {
                pass.set_pipeline(&self.mesh_pipeline);
                pass.set_bind_group(0, &self.bind_group, &[]);
                pass.set_bind_group(1, &self.model_bind_group, &[0]);
                pass.set_bind_group(2, ao_bind_group, &[]);
                pass.set_vertex_buffer(0, self.mesh_buffer.buffer.slice(..));
                pass.draw(0..self.mesh_buffer.len, 0..1);
            }

            // Then the objects, one draw each: the vertices stay where they were uploaded and
            // the model matrix in the uniform says where they go this frame (D92). Drawn after
            // the stage so a model can hide the chrome lying on its plate (D83).
            //
            // The uniform entry is the object's position **in this list**, not its mesh slot:
            // a slot can outlive the objects around it (slot 3 while two objects are drawn),
            // and a table written per draw index must be read per draw index.
            let mut mesh_pipeline_set = self.mesh_buffer.len > 0;
            for (entry, (slot, _)) in self.object_draws.iter().enumerate() {
                let vertices = &self.object_buffers[*slot];
                if vertices.len == 0 {
                    continue;
                }
                if !mesh_pipeline_set {
                    pass.set_pipeline(&self.mesh_pipeline);
                    pass.set_bind_group(0, &self.bind_group, &[]);
                    pass.set_bind_group(2, ao_bind_group, &[]);
                    mesh_pipeline_set = true;
                }
                let offset = entry_offset(entry, self.model_slot_size);
                pass.set_bind_group(1, &self.model_bind_group, &[offset]);
                pass.set_vertex_buffer(0, vertices.buffer.slice(..));
                pass.draw(0..vertices.len, 0..1);
            }

            // The bed picture first, then the grid over it, then the chrome: the order Qt
            // composites them in, and the order that matters because none of the three writes
            // depth - a later blended layer covers an earlier one (D190, D191).
            if self.artwork_buffer.len > 0 {
                pass.set_pipeline(&self.decal_pipeline);
                pass.set_bind_group(0, &self.bind_group, &[]);
                pass.set_bind_group(1, &self.artwork_bind_group, &[]);
                pass.set_vertex_buffer(0, self.artwork_buffer.buffer.slice(..));
                pass.draw(0..self.artwork_buffer.len, 0..1);
            }

            // The bed grid: a distance field over one quad, so a line is one pixel wide at any
            // zoom and a spacing fades out when its cells get small (D190).
            if self.grid_buffer.len > 0 {
                pass.set_pipeline(&self.grid_pipeline);
                pass.set_bind_group(0, &self.bind_group, &[]);
                pass.set_vertex_buffer(0, self.grid_buffer.buffer.slice(..));
                pass.draw(0..self.grid_buffer.len, 0..1);
            }

            // The chrome: pictures lying on the plate, textured from the atlas and depth
            // tested, so a model in front of a button hides it (D93). Drawn after the geometry
            // so a glyph lands on top of the pill it sits on.
            if self.decal_buffer.len > 0 {
                pass.set_pipeline(&self.decal_pipeline);
                pass.set_bind_group(0, &self.bind_group, &[]);
                pass.set_bind_group(1, &self.chrome_bind_group, &[]);
                pass.set_vertex_buffer(0, self.decal_buffer.buffer.slice(..));
                pass.draw(0..self.decal_buffer.len, 0..1);
            }

            if self.line_buffer.len > 0 {
                pass.set_pipeline(&self.line_pipeline);
                pass.set_bind_group(0, &self.bind_group, &[]);
                // The pipeline layout carries the model group even though the line shader does
                // not read it; leaving the decal pass's bind group in slot 1 made the whole
                // command buffer invalid the first time a line was drawn (D210).
                pass.set_bind_group(1, &self.model_bind_group, &[0]);
                pass.set_vertex_buffer(0, self.line_buffer.buffer.slice(..));
                pass.draw(0..self.line_buffer.len, 0..1);
            }

            // Last, with the depth test off, so the gizmo is never hidden.
            if self.overlay_buffer.len > 0 {
                pass.set_pipeline(&self.overlay_pipeline);
                pass.set_bind_group(0, &self.bind_group, &[]);
                pass.set_bind_group(1, &self.model_bind_group, &[0]);
                pass.set_vertex_buffer(0, self.overlay_buffer.buffer.slice(..));
                pass.draw(0..self.overlay_buffer.len, 0..1);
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

    /// Creates or resizes the ambient-occlusion targets and their bind groups (D217).
    ///
    /// The geometry pass is full resolution; the AO map and both blur targets are half, as
    /// libvgcode's are (`viewport.width / 2, viewport.height / 2`, `R16F`).
    fn ensure_ao(&mut self, device: &wgpu::Device, width: u32, height: u32) {
        if self
            .ao
            .as_ref()
            .is_some_and(|ao| ao.size == (width, height))
        {
            return;
        }
        let half = (
            (width / REFERENCE_AO.scale).max(1),
            (height / REFERENCE_AO.scale).max(1),
        );
        let normal_texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("nextlayer ao normals"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: AO_GBUFFER_FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let normal_view = normal_texture.create_view(&wgpu::TextureViewDescriptor::default());
        let depth_texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("nextlayer ao depth"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: DEPTH_FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let depth_view = depth_texture.create_view(&wgpu::TextureViewDescriptor {
            aspect: wgpu::TextureAspect::DepthOnly,
            ..Default::default()
        });
        let half_target = |label: &'static str| {
            let texture = device.create_texture(&wgpu::TextureDescriptor {
                label: Some(label),
                size: wgpu::Extent3d {
                    width: half.0,
                    height: half.1,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: AO_FORMAT,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                    | wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            });
            texture.create_view(&wgpu::TextureViewDescriptor::default())
        };
        let raw_view = half_target("nextlayer ao map");
        let hblur_view = half_target("nextlayer ao blur horizontal");
        let final_view = half_target("nextlayer ao final");
        let depth_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("nextlayer ao gbuffer"),
            layout: &self.ao_depth_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&depth_view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&normal_view),
                },
            ],
        });
        let blur_group = |view: &wgpu::TextureView| {
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("nextlayer ao blur"),
                layout: &self.ao_texel_layout,
                entries: &[wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(view),
                }],
            })
        };
        let raw_bind_group = blur_group(&raw_view);
        let hblur_bind_group = blur_group(&hblur_view);
        let sample_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("nextlayer ao sample"),
            layout: &self.ao_sample_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&final_view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&self.ao_linear_sampler),
                },
            ],
        });
        self.ao = Some(AoTargets {
            size: (width, height),
            normal_view,
            depth_view,
            raw_view,
            hblur_view,
            final_view,
            depth_bind_group,
            raw_bind_group,
            hblur_bind_group,
            sample_bind_group,
        });
    }
}

/// Bytes of one mip level, premultiplied, from the level above it.
///
/// Premultiplied *before* the average: a bed picture's transparent pixels carry colour zero, so
/// averaging straight alpha drags the colour towards black and every edge of the picture gains a
/// dark halo as it is minified.
fn downsample_premultiplied(source: &[u8], width: u32, height: u32) -> Vec<u8> {
    let (next_width, next_height) = ((width / 2).max(1), (height / 2).max(1));
    let mut out = Vec::with_capacity((next_width * next_height * 4) as usize);
    for y in 0..next_height {
        for x in 0..next_width {
            let mut sum = [0u32; 4];
            for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                let sx = (x * 2 + dx).min(width - 1);
                let sy = (y * 2 + dy).min(height - 1);
                let index = ((sy * width + sx) * 4) as usize;
                for channel in 0..4 {
                    sum[channel] += u32::from(source[index + channel]);
                }
            }
            // Four samples, so the divide is by four and the alpha-weighted colour stays exact.
            for channel in &sum {
                out.push((channel / 4) as u8);
            }
        }
    }
    out
}

/// The image as a mip chain, premultiplied, level 0 first.
///
/// A bed picture is 2048 square and covers a plate a few hundred pixels wide on screen: sampled
/// from level 0 alone it aliases wherever it is minified, and minification changes with every
/// camera move - which is the Voron logo shimmering and dropping halves of itself while the plate
/// turns (D194). Linear filtering on a level-0-only texture cannot fix that: the sampler needs
/// smaller levels to filter *between*.
fn mip_chain(image: &PlateTexture) -> Vec<Vec<u8>> {
    let mut level: Vec<u8> = image
        .rgba
        .as_chunks::<4>()
        .0
        .iter()
        .flat_map(|texel| {
            let alpha = f32::from(texel[3]) / 255.0;
            [
                (f32::from(texel[0]) * alpha).round() as u8,
                (f32::from(texel[1]) * alpha).round() as u8,
                (f32::from(texel[2]) * alpha).round() as u8,
                texel[3],
            ]
        })
        .collect();
    let mut levels = vec![level.clone()];
    let (mut width, mut height) = (image.width, image.height);
    while width > 1 || height > 1 {
        level = downsample_premultiplied(&level, width, height);
        width = (width / 2).max(1);
        height = (height / 2).max(1);
        levels.push(level.clone());
    }
    levels
}

/// Builds bind group 1 from an image: the texture, its view and a filtering sampler.
///
/// Filtering, not nearest: a bed picture is drawn on a surface seen at an angle, and nearest
/// sampling would show the grid as stair steps along the whole plate. The picture is uploaded as
/// a full mip chain so that the angle does not cost detail stability (D194).
fn plate_bind_group(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    layout: &wgpu::BindGroupLayout,
    image: &PlateTexture,
) -> wgpu::BindGroup {
    let levels = mip_chain(image);
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("nextlayer plate artwork"),
        size: wgpu::Extent3d {
            width: image.width,
            height: image.height,
            depth_or_array_layers: 1,
        },
        mip_level_count: levels.len() as u32,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8UnormSrgb,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
    let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
        label: Some("nextlayer plate artwork sampler"),
        address_mode_u: wgpu::AddressMode::ClampToEdge,
        address_mode_v: wgpu::AddressMode::ClampToEdge,
        address_mode_w: wgpu::AddressMode::ClampToEdge,
        mag_filter: wgpu::FilterMode::Linear,
        min_filter: wgpu::FilterMode::Linear,
        // Between levels, not just within one: without this a minified picture samples level 0
        // and the levels it uploaded are never read.
        mipmap_filter: wgpu::MipmapFilterMode::Linear,
        // Eight samples along the footprint: the plate is a surface seen at a grazing angle, and
        // trilinear filtering alone blurs a grazing picture into one mip level and shimmers as a
        // result. Anisotropy is what a print bed needs.
        anisotropy_clamp: 8,
        ..Default::default()
    });
    for (index, level) in levels.iter().enumerate() {
        let (width, height) = (
            (image.width >> index).max(1),
            (image.height >> index).max(1),
        );
        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &texture,
                mip_level: index as u32,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            level,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(width * 4),
                rows_per_image: Some(height),
            },
            wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
        );
    }
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("nextlayer plate artwork"),
        layout,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(&view),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::Sampler(&sampler),
            },
        ],
    })
}

/// Bytes one rebuild of `scene` writes to the GPU.
///
/// The stage's geometry, which is rebuilt with the scene and so re-sent, plus one 128-byte
/// placement for every object and one for the stage's own identity entry. The number the timing
/// test prints: 28 MiB before WP-04, a few hundred bytes of it the model (D92).
pub fn rebuild_bytes(scene: &Scene) -> u64 {
    let stage = std::mem::size_of_val(scene.mesh.as_slice())
        + std::mem::size_of_val(scene.lines.as_slice())
        + std::mem::size_of_val(scene.overlay.as_slice());
    stage as u64 + (scene.objects.len() as u64 + 1) * ModelUniform::SIZE
}

/// Where the model uniform for the `index`th object drawn starts.
///
/// Entry 0 belongs to the stage's identity matrix, so the objects start at entry 1 — and the
/// index is the draw's position in the list, which is the order `write_model_table` lays the
/// entries out in. **Not** the mesh slot: a slot can outlive the objects around it.
fn entry_offset(index: usize, slot_size: u32) -> u32 {
    (index as u32 + 1) * slot_size
}

/// Bytes one entry of the model uniform buffer takes.
///
/// A dynamic offset must be a multiple of `min_uniform_buffer_offset_alignment`, which is 256
/// on the Vulkan devices this runs on, so a 128-byte matrix is padded rather than packed. The
/// device's own limit decides the padding; 128 is only the floor.
fn uniform_slot_size(device: &wgpu::Device) -> u32 {
    let align = device.limits().min_uniform_buffer_offset_alignment.max(1);
    (ModelUniform::SIZE as u32).div_ceil(align) * align
}

/// The buffer every object's placement is written into, one aligned entry each.
fn model_buffer(device: &wgpu::Device, slots: u32, slot_size: u32) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("nextlayer model uniforms"),
        size: u64::from(slots) * u64::from(slot_size),
        usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    })
}

/// One bind group serves every object: which entry is read is the dynamic offset.
fn model_bind_group(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    buffer: &wgpu::Buffer,
    slot_size: u32,
) -> wgpu::BindGroup {
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("nextlayer model uniforms"),
        layout,
        entries: &[wgpu::BindGroupEntry {
            binding: 0,
            resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                buffer,
                offset: 0,
                size: wgpu::BufferSize::new(u64::from(slot_size)),
            }),
        }],
    })
}

/// The GPU's copy of a mesh: white, untextured, in the model's own space.
///
/// White because the object's colour is a uniform; in model space because the shader applies
/// the placement. This runs once per mesh, not once per drag frame (D92).
fn object_vertices(mesh: &ModelMesh) -> Vec<MeshVertex> {
    mesh.positions
        .iter()
        .zip(&mesh.normals)
        .map(|(position, normal)| MeshVertex {
            position: *position,
            normal: *normal,
            color: OBJECT_VERTEX_COLOR,
            is_toolpath: 0,
        })
        .collect()
}

/// Uploads vertices, tolerating an empty list (wgpu rejects a zero-sized buffer, and
/// the scene legitimately has no mesh before a model is loaded).
/// One vertex buffer, kept between frames and written into.///
/// A drag rebuilds the geometry on every mouse move, and creating a 28 MiB buffer per frame
/// (the Benchy's 677,118 vertices at 44 bytes) made the driver allocate and free that much
/// memory at pointer rate. The buffer now grows only when the geometry does, and an ordinary
/// frame is one `write_buffer` into memory that is already there.
struct VertexBuffer {
    buffer: wgpu::Buffer,
    /// Bytes this buffer can hold without being replaced.
    capacity: u64,
    /// Vertices it holds, so the draw call cannot disagree with the upload.
    len: u32,
    /// Bytes the last upload wrote: what a rebuild actually cost the bus.
    bytes: u64,
}

impl VertexBuffer {
    fn empty(device: &wgpu::Device, label: &'static str) -> Self {
        Self {
            buffer: device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size: 4,
                usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }),
            capacity: 0,
            len: 0,
            bytes: 0,
        }
    }

    /// Makes the buffer hold `vertices`, growing it only when it no longer fits.
    fn upload<T: Pod>(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, vertices: &[T]) {
        let bytes = std::mem::size_of_val(vertices) as u64;
        if bytes > self.capacity {
            // Grow to the next power of two so a slowly growing scene does not reallocate on
            // every frame: the plate's furniture and the toolpath both arrive in steps.
            let wanted = bytes.next_power_of_two().max(4);
            self.buffer = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("nextlayer vertices"),
                size: wanted,
                usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            self.capacity = wanted;
        }
        if !vertices.is_empty() {
            queue.write_buffer(&self.buffer, 0, bytemuck::cast_slice(vertices));
        }
        self.len = vertices.len() as u32;
        self.bytes = bytes;
    }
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
        // Two mat4x4<f32> — 64 + 64 for the projection and the view — then two vec4s, the eye and
        // the grid's millimetres-per-pixel: every one 16-byte aligned, so the struct is 160.
        // `grid.wgsl` declares all four; `mesh.wgsl` declares the three above it, and the line
        // and decal shaders declare only the projection, which is a smaller struct over the same
        // buffer and therefore legal (D136, D192).
        assert_eq!(std::mem::size_of::<Globals>(), 160);
    }

    #[test]
    fn the_bed_picture_uploads_a_premultiplied_mip_chain() {
        // A 2048-square picture on a plate a few hundred pixels wide is minified by an order of
        // magnitude, and sampling level 0 alone is what made the Voron logo shimmer (D194).
        // The chain also has to premultiply: averaging straight alpha pulls a transparent
        // pixel's colour towards black, so every edge of the picture would gain a dark halo.
        let mut rgba = vec![0u8; 2 * 2 * 4];
        rgba[0..4].copy_from_slice(&[255, 0, 0, 255]);
        let image = PlateTexture {
            width: 2,
            height: 2,
            rgba,
        };
        let levels = mip_chain(&image);
        assert_eq!(levels.len(), 2, "2 x 2 halves once, then it is 1 x 1");
        assert_eq!(levels[0].len(), 2 * 2 * 4);
        assert_eq!(levels[1].len(), 4);
        // One opaque red texel of four: a quarter of the colour, a quarter of the alpha, and the
        // transparent neighbours contribute their own colour zero rather than black ink.
        assert_eq!(&levels[1][0..4], &[63, 0, 0, 63]);
    }

    #[test]
    fn vertex_strides_match_the_pipeline_layouts() {
        // position 12 + normal 12 + colour 12 + toolpath flag 4
        assert_eq!(std::mem::size_of::<MeshVertex>() as u64, 40);
        assert_eq!(std::mem::size_of::<LineVertex>() as u64, 24);
        // position 12 + colour 16 + uv 8, which is the decal pipeline's stride.
        assert_eq!(std::mem::size_of::<DecalVertex>() as u64, 36);
    }

    /// A mesh with four corners, so a test that only looks at pointers still holds real data.
    fn small_mesh() -> ModelMesh {
        ModelMesh {
            positions: vec![
                [0.0, 0.0, 0.0],
                [1.0, 0.0, 0.0],
                [1.0, 1.0, 0.0],
                [0.0, 1.0, 0.0],
            ],
            normals: vec![[0.0, 0.0, 1.0]; 4],
            ..ModelMesh::default()
        }
    }

    #[test]
    fn thirty_drag_frames_upload_one_mesh_once() {
        // WP-04's counter. A drag rebuilds the scene on every mouse move; the vertices must
        // cross the bus on the first frame and never again.
        let mesh = Arc::new(small_mesh());
        let wanted = [Arc::clone(&mesh)];
        let mut cache = MeshCache::default();

        let first = cache.plan(&wanted);
        assert!(first[0].upload, "the first frame should upload the mesh");
        assert_eq!(cache.uploads(), 1);

        for frame in 0..30 {
            let plan = cache.plan(&wanted);
            assert!(!plan[0].upload, "frame {frame} re-uploaded the mesh");
            assert_eq!(plan[0].slot, first[0].slot, "frame {frame} moved the slot");
        }
        assert_eq!(cache.uploads(), 1, "30 drag frames, more than one upload");
    }

    #[test]
    fn two_objects_sharing_a_mesh_share_one_upload() {
        // Ctrl+D duplicates an object and, since the mesh is an `Arc`, both objects point at
        // one copy of the vertices. One buffer is right, and it is what makes the duplicate
        // cheap.
        let mesh = Arc::new(small_mesh());
        let mut cache = MeshCache::default();
        let plan = cache.plan(&[Arc::clone(&mesh), Arc::clone(&mesh)]);
        assert!(plan[0].upload);
        assert!(!plan[1].upload);
        assert_eq!(plan[0].slot, plan[1].slot);
        assert_eq!(cache.uploads(), 1);
    }

    #[test]
    fn a_deleted_mesh_frees_its_slot_and_the_next_one_reuses_it() {
        let mut cache = MeshCache::default();
        let first = {
            let mesh = Arc::new(small_mesh());
            let plan = cache.plan(std::slice::from_ref(&mesh));
            assert!(plan[0].upload);
            plan[0].slot
            // The document's own reference goes away here: only the cache holds it now.
        };
        let next = Arc::new(small_mesh());
        let plan = cache.plan(&[next]);
        assert!(plan[0].upload, "a different mesh must be uploaded");
        assert_eq!(plan[0].slot, first, "the freed slot should be reused");
        assert_eq!(cache.uploads(), 2);
    }

    #[test]
    fn a_drag_frame_costs_a_matrix_not_the_vertices() {
        // Compare the placement uniform to re-uploading a Benchy in today's vertex format.
        let verts = 677_118;
        let vertex_bytes = verts * std::mem::size_of::<MeshVertex>();
        assert_eq!(vertex_bytes / (1024 * 1024), 25, "a full vertex upload");
        assert_eq!(ModelUniform::SIZE, 144);
    }

    #[test]
    fn the_model_uniform_matches_the_wgsl_layout() {
        // mat4x4<f32> is 64 bytes, mat3x3<f32> three 16-byte columns, then two vec4s: the tint
        // and the bed's grain flag (D196).
        assert_eq!(std::mem::size_of::<ModelUniform>(), 144);
        let draw = ObjectDraw::new(
            ModelMesh::default(),
            Mat4::from_translation(glam::Vec3::new(1.0, 2.0, 3.0)),
            [0.25, 0.5, 0.75],
        );
        let uniform = ModelUniform::for_object(&draw);
        let bytes = bytemuck::bytes_of(&uniform);
        // A translation lives in the fourth column of a column-major mat4x4.
        let translation: &[f32] = bytemuck::cast_slice(&bytes[48..64]);
        assert_eq!(translation, &[1.0, 2.0, 3.0, 1.0]);
        let tint: &[f32] = bytemuck::cast_slice(&bytes[112..128]);
        assert_eq!(tint, &[0.25, 0.5, 0.75, 0.0]);
    }

    #[test]
    fn an_unlit_draw_carries_the_no_lighting_flag() {
        // The one caller is the face under the pointer: it has to be flat in its own colour
        // whichever way the face is turned, or it stops reading as a highlight (D138).
        let draw =
            ObjectDraw::new(ModelMesh::default(), Mat4::IDENTITY, [0.18, 0.74, 0.99]).unlit();
        let uniform = ModelUniform::for_object(&draw);
        let bytes = bytemuck::bytes_of(&uniform);
        let tint: &[f32] = bytemuck::cast_slice(&bytes[112..128]);
        assert_eq!(tint, &[0.18, 0.74, 0.99, 1.0]);
    }

    #[test]
    fn object_vertices_use_the_draw_material() {
        // The colour comes from the uniform, so a selection changing colour never touches a
        // vertex buffer. Flat highlights must still respect that uniform.
        let vertices = object_vertices(&small_mesh());
        assert_eq!(vertices.len(), 4);
        assert!(vertices.iter().all(|v| v.is_toolpath == 0));
        assert!(vertices.iter().all(|v| v.color == [1.0, 1.0, 1.0]));
        assert_eq!(vertices[2].position, [1.0, 1.0, 0.0]);
    }

    #[test]
    fn the_stage_has_entry_zero_and_the_objects_follow_it() {
        // The draw's uniform offset and the table it was written from have to agree. Once the
        // offset was the *mesh slot* instead of the draw's position, and an object left in
        // slot 3 while two were drawn read an entry nobody had written.
        assert_eq!(entry_offset(0, 256), 256, "entry 1 is the first object");
        assert_eq!(entry_offset(1, 256), 512);
        assert_eq!(entry_offset(4, 256), 1280);
        // The stage's own entry is offset zero, which is what `render` passes for it, and every
        // other entry starts one padded slot later.
        assert_eq!(ModelUniform::SIZE as u32, 144);
        // The stride a dynamic offset uses is this rounded up to the device's alignment, so one
        // entry still has to fit inside one aligned slot.
        assert!(
            ModelUniform::SIZE as u32 <= 256,
            "one entry fits one aligned slot"
        );
    }

    #[test]
    fn the_ambient_occlusion_is_the_reference_s_own_settings() {
        // `GraphicsSettings.hpp`'s `AmbientOcclusion` defaults; `ao.wgsl` and `ao_blur.wgsl`
        // carry the same numbers (D217).
        assert_eq!(
            REFERENCE_AO,
            AoSettings {
                kernel_size: 32,
                noise_size: 4,
                blur_taps: 5,
                scale: 2,
                radius_mm: 30.0,
                bias: 1.5,
                z_threshold: 5.0,
                intensity: 1.0,
            }
        );
        // The shader module names the constants it shares with this struct, so a rename is a
        // compile error in the tests rather than a silent divergence.
        assert!(include_str!("shaders/ao.wgsl").contains("const KERNEL_SIZE: i32 = 32;"));
        assert!(include_str!("shaders/ao_blur.wgsl").contains("const FILTER_SIZE: i32 = 5;"));
    }
}
