//! The frame: shadow map, one forward HDR pass, bloom and the composite onto the target.

use crate::arena::{self, ArenaDraw};
use crate::hull::{HullRange, HullVertex};
use crate::library::{MeshRange, MeshStore, Vertex};
use crate::lightmap::{self, to_half};
use crate::outfits;
use crate::scene::*;
use crate::{shader_sources, Lantern};
use bytemuck::{Pod, Zeroable};
use glam::{Mat4, Vec2, Vec3, Vec4};
use wgpu::util::DeviceExt;

const SHADOW_DEPTH: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;
/// The stencil half tells the outlines what is what: `OUTSIDE` where no outlined figure is, less where one is seen,
/// more where one is hidden behind something.
const DEPTH: wgpu::TextureFormat = wgpu::TextureFormat::Depth24PlusStencil8;
const OUTSIDE: u32 = 128;
/// Narrowest and widest outline, in pixels on a screen 1080 high.
const OUTLINE_PIXELS: (f32, f32) = (2.2, 4.5);
const SHADOW_SIZE: u32 = 1536;
pub(crate) const NOISE_SIZE: u32 = 256;
/// Half width of the square the shadow map covers, metres.
const SHADOW_HALF: f32 = 19.0;

/// What may be saved, one bit each. High takes only what changes nothing in the picture; the tiers below take the lot.
/// Point lights are not worked out for pixels they cannot reach.
#[doc(hidden)]
pub const SAVE_LIGHTS: u32 = 1;
/// Shadows are cast by coarse copies, and not by scraps.
#[doc(hidden)]
pub const SAVE_CASTERS: u32 = 2;
/// Three looks into the shadow map for a pixel instead of five.
#[doc(hidden)]
pub const SAVE_TAPS: u32 = 4;
/// The last pass dithers without converting to sRGB and back.
#[doc(hidden)]
pub const SAVE_DITHER: u32 = 8;

const SAME_PICTURE: u32 = SAVE_LIGHTS;
const ALL_SAVINGS: u32 = 15;
/// Meshes no longer than this cast no shadow worth drawing: fingers, palms, lids, end faces.
const SCRAP: f32 = 0.2;

fn savings_of(tier: Tier) -> u32 {
    match tier {
        Tier::High => SAME_PICTURE,
        Tier::Medium | Tier::Low => ALL_SAVINGS,
    }
}

/// The light of the hour, by night and with the sun up. The order is that of the shader.
const NIGHT: [[f32; 4]; 5] = [
    [0.54, 0.68, 0.98, 0.0],
    // The last number is the strength of the lanterns.
    [0.29, 0.31, 0.52, 1.0],
    [0.20, 0.12, 0.22, 0.0],
    [0.050, 0.046, 0.125, 0.0],
    [0.30, 0.55, 1.0, 0.0],
];
const DAWN: [[f32; 4]; 5] = [
    [2.30, 1.65, 1.02, 0.0],
    [1.10, 0.92, 0.84, 0.20],
    [0.58, 0.42, 0.34, 0.0],
    [1.00, 0.68, 0.46, 0.0],
    [1.2, 0.86, 0.56, 0.0],
];

/// The bathhouse by night: teal under a clear sky, its few lamps low and gold.
const BATH: [[f32; 4]; 5] = [
    [0.55, 0.80, 0.92, 0.0],
    [0.23, 0.44, 0.52, 1.0],
    [0.17, 0.16, 0.11, 0.0],
    [0.022, 0.062, 0.085, 0.0],
    [0.28, 0.82, 0.88, 0.0],
];

/// By material, as in `library::MATERIALS` counted from one: strength of the highlight, its tightness, softness with a
/// sheen at the edge, and warmth under the surface. Plain, the first, must leave the light exactly as it is.
const FINISH: [[f32; 4]; 10] = [
    [1.0, 0.0, 0.0, 0.0],
    [0.0, 0.0, 1.0, 0.0],  // cloth
    [0.6, -1.0, 0.0, 1.0], // skin
    [3.5, 1.0, 0.0, 0.0],  // lacquer
    [4.0, 1.0, 0.0, 0.0],  // steel
    [0.4, -1.0, 0.0, 0.0], // wood
    [0.5, 0.0, 0.0, 0.0],  // stone
    [0.0, 0.0, 0.5, 0.0],  // paper
    [1.3, -1.0, 0.0, 0.0], // leather
    [1.0, 0.0, 0.0, 0.0],  // wet
];

/// Key, sky, bounce, haze and rim. Dawn 0 gives the night to the last bit.
fn palette(dawn: f32, bath: bool) -> [[f32; 4]; 5] {
    let t = if dawn > 0.0 { dawn.min(1.0) } else { 0.0 };
    let night = if bath { BATH } else { NIGHT };
    std::array::from_fn(|i| std::array::from_fn(|k| night[i][k] + (DAWN[i][k] - night[i][k]) * t))
}

fn key_dir() -> Vec3 {
    Vec3::new(-0.55, 0.76, 0.28).normalize()
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Globals {
    view_proj: [[f32; 4]; 4],
    light_vp: [[f32; 4]; 4],
    eye: [f32; 4],
    key_dir: [f32; 4],
    cam_right: [f32; 4],
    cam_up: [f32; 4],
    map: [f32; 4],
    area: [f32; 4],
    frame: [f32; 4],
    hero: [f32; 4],
    palette: [[f32; 4]; 5],
    finish: [[f32; 4]; 10],
    point_pos: [[f32; 4]; 8],
    point_col: [[f32; 4]; 8],
    /// Outfit colours over the painted ones: three cloth slots of three outfits of eight kinds.
    cloth: [[f32; 4]; outfits::SLOTS],
    steam: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct PostParams {
    a: [f32; 4],
    b: [f32; 4],
}

/// Rows of the affine transform, then tint and flash, glow and opacity, parameters, and the outline.
type RawInstance = [[f32; 4]; 7];
type RawDecal = [[f32; 4]; 4];
type RawSprite = [[f32; 4]; 3];

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct TrailVertex {
    pos: [f32; 3],
    uv: [f32; 2],
    color: [f32; 4],
}

/// `character` is 1 for figures and props, 0 for scenery.
fn raw_instance(i: &Instance, character: f32) -> RawInstance {
    let [x, y, z, _] = i.transform.transpose().to_cols_array_2d();
    [
        x,
        y,
        z,
        [i.tint[0], i.tint[1], i.tint[2], i.flash.clamp(0.0, 1.0)],
        [i.glow[0], i.glow[1], i.glow[2], i.opacity],
        [
            character,
            f32::from(i.outline[3] > 0.0),
            f32::from(i.outfit),
            0.0,
        ],
        i.outline,
    ]
}

/// A vertex buffer that only ever grows.
struct Grow {
    label: &'static str,
    buffer: wgpu::Buffer,
    capacity: u64,
}

impl Grow {
    fn new(device: &wgpu::Device, label: &'static str, capacity: u64) -> Grow {
        Grow {
            label,
            buffer: Self::make(device, label, capacity),
            capacity,
        }
    }

    fn make(device: &wgpu::Device, label: &str, size: u64) -> wgpu::Buffer {
        device.create_buffer(&wgpu::BufferDescriptor {
            label: Some(label),
            size,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        })
    }

    fn write<T: Pod>(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, data: &[T]) {
        let bytes: &[u8] = bytemuck::cast_slice(data);
        if bytes.is_empty() {
            return;
        }
        if bytes.len() as u64 > self.capacity {
            self.capacity = (bytes.len() as u64).next_power_of_two();
            self.buffer = Self::make(device, self.label, self.capacity);
        }
        queue.write_buffer(&self.buffer, 0, bytes);
    }
}

/// Consecutive instances of one mesh.
#[derive(Clone, Copy)]
struct Run {
    mesh: u32,
    first: u32,
    count: u32,
    /// The leading `casters` of them cast shadows.
    casters: u32,
    dithered: bool,
    outlined: bool,
    scenery: bool,
}

#[derive(Clone, Copy)]
struct Pending {
    mesh: u32,
    dithered: bool,
    outlined: bool,
    scenery: bool,
    casts: bool,
    raw: RawInstance,
}

struct MeshPipelines {
    solid: wgpu::RenderPipeline,
    scenery: wgpu::RenderPipeline,
    floor: wgpu::RenderPipeline,
    dither: wgpu::RenderPipeline,
    /// The same two for figures with an outline: they mark the stencil.
    solid_marked: wgpu::RenderPipeline,
    dither_marked: wgpu::RenderPipeline,
}

struct Pipelines {
    /// For the other places, and for the bathhouse.
    mesh: [MeshPipelines; 2],
    outline: wgpu::RenderPipeline,
    outline_dither: wgpu::RenderPipeline,
    /// The samurai's marks again, where the crowd stands in front of them.
    crown: wgpu::RenderPipeline,
    shadow: wgpu::RenderPipeline,
    decal: wgpu::RenderPipeline,
    sprite: wgpu::RenderPipeline,
    trail: wgpu::RenderPipeline,
    bright: wgpu::RenderPipeline,
    down: wgpu::RenderPipeline,
    up: wgpu::RenderPipeline,
    composite: wgpu::RenderPipeline,
}

struct Layouts {
    main: wgpu::BindGroupLayout,
    globals: wgpu::BindGroupLayout,
    post: wgpu::BindGroupLayout,
}

struct Targets {
    msaa: Option<wgpu::TextureView>,
    depth: wgpu::TextureView,
    hdr: wgpu::TextureView,
    down: Vec<wgpu::TextureView>,
    up: Vec<wgpu::TextureView>,
    bright_bind: wgpu::BindGroup,
    down_binds: Vec<wgpu::BindGroup>,
    up_binds: Vec<wgpu::BindGroup>,
    composite_bind: wgpu::BindGroup,
}

pub struct Renderer {
    format: wgpu::TextureFormat,
    hdr_format: wgpu::TextureFormat,
    tier: Tier,
    scale: Option<f32>,
    size: (u32, u32),
    savings: u32,
    cloth: [[f32; 4]; outfits::SLOTS],
    drawn: (u64, u64),

    meshes: Vec<MeshRange>,
    /// By mesh: the coarse copy that casts the shadow.
    lods: Vec<Option<MeshRange>>,
    vertices: wgpu::Buffer,
    indices: wgpu::Buffer,
    hulls: Vec<HullRange>,
    hull_vertices: wgpu::Buffer,
    hull_indices: wgpu::Buffer,
    arena: ArenaDraw,
    identity: wgpu::Buffer,

    layouts: Layouts,
    /// Without and with edge smoothing. Both are made at the start: building one mid-run costs a visible hitch.
    pipelines: [Pipelines; 2],
    /// The place of the frame being drawn.
    bath: bool,
    targets: Targets,

    globals: wgpu::Buffer,
    post_params: wgpu::Buffer,
    light_map: wgpu::TextureView,
    noise: (wgpu::TextureView, wgpu::Sampler),
    linear: wgpu::Sampler,
    compare: wgpu::Sampler,
    shadow: wgpu::TextureView,
    main_bind: wgpu::BindGroup,
    shadow_bind: wgpu::BindGroup,
    map_xform: [f32; 4],
    extent: Vec2,

    instance_buf: Grow,
    decal_buf: Grow,
    sprite_buf: Grow,
    trail_buf: Grow,

    pending: Vec<Pending>,
    instances: Vec<RawInstance>,
    runs: Vec<Run>,
    decals: Vec<RawDecal>,
    floor_decals: u32,
    sprites: Vec<(f32, RawSprite)>,
    sprite_raw: Vec<RawSprite>,
    trail_verts: Vec<TrailVertex>,
    last_time: Option<f32>,
    last_focus: Vec3,
}

impl Renderer {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        target_format: wgpu::TextureFormat,
        mut store: MeshStore,
        library: &Library,
        lanterns: &[Lantern],
        blockers: &[(Vec2, Vec2, f32)],
        tier: Tier,
    ) -> Renderer {
        let arena = arena::prepare(&library.arena, &mut store);
        let hdr_format = if device
            .features()
            .contains(wgpu::Features::RG11B10UFLOAT_RENDERABLE)
        {
            wgpu::TextureFormat::Rg11b10Ufloat
        } else {
            wgpu::TextureFormat::Rgba16Float
        };

        // Empty stores still need non-empty buffers.
        let dummy_vertex = [Vertex::zeroed(); 3];
        let dummy_index = [0u32; 3];
        let vertex_data: &[Vertex] = if store.vertices.is_empty() {
            &dummy_vertex
        } else {
            &store.vertices
        };
        let index_data: &[u32] = if store.indices.is_empty() {
            &dummy_index
        } else {
            &store.indices
        };
        let init = |label, contents: &[u8], usage| {
            device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some(label),
                contents,
                usage,
            })
        };
        let vertices = init(
            "sev vertices",
            bytemuck::cast_slice(vertex_data),
            wgpu::BufferUsages::VERTEX,
        );
        let indices = init(
            "sev indices",
            bytemuck::cast_slice(index_data),
            wgpu::BufferUsages::INDEX,
        );
        let dummy_hull = [HullVertex::zeroed(); 3];
        let hulls = store.hulls;
        let (hull_vertex_data, hull_index_data): (&[HullVertex], &[u32]) =
            if hulls.indices.is_empty() {
                (&dummy_hull, &dummy_index)
            } else {
                (&hulls.vertices, &hulls.indices)
            };
        let hull_vertices = init(
            "sev hull vertices",
            bytemuck::cast_slice(hull_vertex_data),
            wgpu::BufferUsages::VERTEX,
        );
        let hull_indices = init(
            "sev hull indices",
            bytemuck::cast_slice(hull_index_data),
            wgpu::BufferUsages::INDEX,
        );
        let identity_raw = raw_instance(&Instance::new(MeshId(0), Mat4::IDENTITY), 0.0);
        let identity = init(
            "sev identity",
            bytemuck::cast_slice(&[identity_raw]),
            wgpu::BufferUsages::VERTEX,
        );

        let uniform = |label, size: usize| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size: size as u64,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            })
        };
        let globals = uniform("sev globals", size_of::<Globals>());
        let post_params = uniform("sev post", size_of::<PostParams>());

        let map = lightmap::bake(lanterns, blockers);
        let halves: Vec<[u16; 4]> = map.texels.iter().map(|t| t.map(to_half)).collect();
        let light_map = device
            .create_texture_with_data(
                queue,
                &wgpu::TextureDescriptor {
                    label: Some("sev light map"),
                    size: wgpu::Extent3d {
                        width: lightmap::WIDTH,
                        height: lightmap::HEIGHT,
                        depth_or_array_layers: 1,
                    },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format: wgpu::TextureFormat::Rgba16Float,
                    usage: wgpu::TextureUsages::TEXTURE_BINDING,
                    view_formats: &[],
                },
                wgpu::util::TextureDataOrder::LayerMajor,
                bytemuck::cast_slice(&halves),
            )
            .create_view(&Default::default());

        let noise = make_noise(device, queue);
        let linear = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("sev linear"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let compare = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("sev compare"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            compare: Some(wgpu::CompareFunction::LessEqual),
            ..Default::default()
        });

        let layouts = make_layouts(device);
        let pipelines = [Tier::Low, Tier::High]
            .map(|tier| make_pipelines(device, &layouts, target_format, hdr_format, tier));
        let shadow = make_shadow(device, tier);
        let main_bind = make_main_bind(
            device, &layouts, &globals, &light_map, &noise, &linear, &shadow, &compare,
        );
        let shadow_bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("sev shadow bind"),
            layout: &layouts.globals,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: globals.as_entire_binding(),
            }],
        });
        let size = (1280, 720);
        let targets = make_targets(
            device,
            &layouts,
            &linear,
            &post_params,
            hdr_format,
            tier,
            render_size(size, None, tier),
        );

        Renderer {
            format: target_format,
            hdr_format,
            tier,
            scale: None,
            size,
            savings: savings_of(tier),
            cloth: outfits::table(),
            drawn: (0, 0),
            meshes: store.meshes,
            lods: store.lods,
            vertices,
            indices,
            hulls: hulls.ranges,
            hull_vertices,
            hull_indices,
            arena,
            identity,
            layouts,
            pipelines,
            bath: false,
            targets,
            globals,
            post_params,
            light_map,
            noise,
            linear,
            compare,
            shadow,
            main_bind,
            shadow_bind,
            map_xform: [map.min.x, map.min.y, 1.0 / map.size.x, 1.0 / map.size.y],
            extent: lightmap::play_extent(lanterns, blockers),
            instance_buf: Grow::new(
                device,
                "sev instances",
                512 * size_of::<RawInstance>() as u64,
            ),
            decal_buf: Grow::new(device, "sev decals", 128 * size_of::<RawDecal>() as u64),
            sprite_buf: Grow::new(device, "sev sprites", 512 * size_of::<RawSprite>() as u64),
            trail_buf: Grow::new(device, "sev trails", 2048 * size_of::<TrailVertex>() as u64),
            pending: Vec::new(),
            instances: Vec::new(),
            runs: Vec::new(),
            decals: Vec::new(),
            floor_decals: 0,
            sprites: Vec::new(),
            sprite_raw: Vec::new(),
            trail_verts: Vec::new(),
            last_time: None,
            last_focus: Vec3::ZERO,
        }
    }

    pub fn resize(&mut self, device: &wgpu::Device, width: u32, height: u32) {
        if width == 0 || height == 0 || self.size == (width, height) {
            return;
        }
        self.size = (width, height);
        self.rebuild_targets(device);
    }

    fn pipelines(&self) -> &Pipelines {
        &self.pipelines[(samples(self.tier) > 1) as usize]
    }

    /// The pipelines that draw the models, for the place the frame is in.
    fn mesh_pipelines(&self) -> &MeshPipelines {
        &self.pipelines().mesh[usize::from(self.bath)]
    }

    pub fn set_tier(&mut self, device: &wgpu::Device, tier: Tier) {
        if tier == self.tier {
            return;
        }
        self.tier = tier;
        self.savings = savings_of(tier);
        self.shadow = make_shadow(device, tier);
        self.main_bind = make_main_bind(
            device,
            &self.layouts,
            &self.globals,
            &self.light_map,
            &self.noise,
            &self.linear,
            &self.shadow,
            &self.compare,
        );
        self.rebuild_targets(device);
    }

    /// Internal resolution as a fraction of the target, 0.3 to 1. Until called, the tier's default applies.
    pub fn set_render_scale(&mut self, device: &wgpu::Device, scale: f32) {
        let scale = Some(scale.clamp(0.3, 1.0));
        if scale != self.scale {
            self.scale = scale;
            self.rebuild_targets(device);
        }
    }

    fn rebuild_targets(&mut self, device: &wgpu::Device) {
        self.targets = make_targets(
            device,
            &self.layouts,
            &self.linear,
            &self.post_params,
            self.hdr_format,
            self.tier,
            render_size(self.size, self.scale, self.tier),
        );
    }

    /// Switches savings by hand, to measure them. Changing the tier sets them again.
    #[doc(hidden)]
    pub fn set_savings(&mut self, savings: u32) {
        self.savings = savings;
    }

    /// Triangles the last frame asked for: into the shadow map, and into the picture (outlines left out).
    #[doc(hidden)]
    pub fn triangles(&self) -> (u64, u64) {
        self.drawn
    }

    /// Gather arena groups and scene instances, sorted into one run per mesh.
    fn collect_instances(&mut self, scene: &Scene) {
        self.pending.clear();
        // A jump in time or place is a new shot: fades take their places at once.
        let dt = self.last_time.map(|t| scene.time - t).filter(|dt| {
            (0.0..0.5).contains(dt) && self.last_focus.distance_squared(scene.focus) < 25.0
        });
        self.last_focus = scene.focus;
        self.last_time = Some(scene.time);
        for group in &mut self.arena.groups {
            if matches!(group.kind, arena::Kind::Fade | arena::Kind::Lantern) {
                let want = group.wanted(scene.camera.eye, scene.focus);
                // The eye crosses a painting's wall edge on, so nobody sees it go.
                group.opacity = match dt {
                    Some(dt) if !group.behind(scene.camera.eye) => {
                        group.opacity + (want - group.opacity) * (1.0 - (-dt * 9.0).exp())
                    }
                    _ => want,
                };
                if !group.drawn() {
                    continue;
                }
            }
            let base = group.sway(scene.time, scene.post.toll);
            let dithered = group.opacity < 0.995;
            for &(mesh, offset) in &group.parts {
                let m = base * Mat4::from_translation(offset);
                let mut raw = raw_instance(
                    &Instance {
                        opacity: group.opacity,
                        ..Instance::new(mesh, m)
                    },
                    0.0,
                );
                raw[5][3] = f32::from(group.whole);
                self.pending.push(Pending {
                    mesh: mesh.0,
                    dithered,
                    outlined: false,
                    scenery: true,
                    casts: true,
                    raw,
                });
            }
        }
        let save_casters = self.savings & SAVE_CASTERS != 0;
        for i in &scene.instances {
            let Some(mesh) = self.meshes.get(i.mesh.0 as usize) else {
                continue;
            };
            if i.opacity <= 0.004 {
                continue;
            }
            let outlined = i.outline[3] > 0.0;
            let coarse = self
                .lods
                .get(i.mesh.0 as usize)
                .is_some_and(Option::is_some);
            let scrap = save_casters && coarse && (mesh.max - mesh.min).max_element() < SCRAP;
            self.pending.push(Pending {
                mesh: i.mesh.0,
                dithered: i.opacity < 0.995,
                outlined,
                scenery: false,
                casts: i.casts_shadow && i.opacity >= 0.5 && !scrap,
                raw: raw_instance(i, 1.0),
            });
        }
        // Outlined figures come last, so that everything that may hide them is already there.
        self.pending
            .sort_unstable_by_key(|p| (p.outlined, p.dithered, !p.scenery, p.mesh, !p.casts));
        self.instances.clear();
        self.runs.clear();
        for p in &self.pending {
            let at = self.instances.len() as u32;
            self.instances.push(p.raw);
            match self.runs.last_mut() {
                Some(run)
                    if (run.mesh, run.dithered, run.outlined, run.scenery)
                        == (p.mesh, p.dithered, p.outlined, p.scenery) =>
                {
                    run.count += 1;
                    run.casters += u32::from(p.casts);
                }
                _ => self.runs.push(Run {
                    mesh: p.mesh,
                    first: at,
                    count: 1,
                    casters: u32::from(p.casts),
                    dithered: p.dithered,
                    outlined: p.outlined,
                    scenery: p.scenery,
                }),
            }
        }
    }

    fn collect_effects(&mut self, scene: &Scene) {
        self.decals.clear();
        // Contact shadows go down first, under the telegraphs; what is drawn again over the crowd goes last.
        let floor = |blobs: bool| {
            scene
                .decals
                .iter()
                .filter(move |d| (d.shape == DecalShape::Blob) == blobs)
        };
        self.floor_decals = scene.decals.len() as u32;
        for d in floor(true).chain(floor(false)).chain(&scene.crowns) {
            {
                let (kind, param) = match d.shape {
                    DecalShape::Blob => (0.0, 0.0),
                    DecalShape::Arc { half_angle } => (1.0, half_angle),
                    DecalShape::Lane => (2.0, 0.0),
                    DecalShape::Disc => (3.0, 0.0),
                    DecalShape::Ring { thickness } => (4.0, thickness),
                    DecalShape::Chevrons => (5.0, 0.0),
                    DecalShape::Shock => (6.0, 0.0),
                    DecalShape::Arrow => (7.0, 0.0),
                };
                self.decals.push([
                    [d.pos.x, d.pos.y, d.pos.z, d.yaw],
                    [d.size.x, d.size.y, kind, param],
                    d.color,
                    [d.fill, f32::from(d.dashed), 0.0, 0.0],
                ]);
            }
        }

        self.sprites.clear();
        for s in &scene.sprites {
            let shape = match s.shape {
                SpriteShape::Star => 0.0,
                SpriteShape::Spark => 1.0,
                SpriteShape::Puff => 2.0,
                SpriteShape::Petal => 3.0,
                SpriteShape::Glow => 4.0,
                SpriteShape::Paper => 5.0,
            };
            let depth = s.pos.distance_squared(scene.camera.eye);
            let raw = [
                [s.pos.x, s.pos.y, s.pos.z, s.size],
                s.color,
                [s.rot, shape, f32::from(s.additive), 0.0],
            ];
            self.sprites.push((depth, raw));
        }
        self.sprites.sort_by(|a, b| b.0.total_cmp(&a.0));
        self.sprite_raw.clear();
        self.sprite_raw.extend(self.sprites.iter().map(|s| s.1));

        self.trail_verts.clear();
        for trail in &scene.trails {
            build_trail(trail, &mut self.trail_verts);
        }
    }

    pub fn render(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        target: &wgpu::TextureView,
        scene: &Scene,
    ) {
        self.bath = scene.air.bath;
        self.collect_instances(scene);
        self.collect_effects(scene);
        self.instance_buf.write(device, queue, &self.instances);
        self.decal_buf.write(device, queue, &self.decals);
        self.sprite_buf.write(device, queue, &self.sprite_raw);
        self.trail_buf.write(device, queue, &self.trail_verts);

        let shadows = matches!(self.tier, Tier::High | Tier::Medium);
        let aspect = self.size.0 as f32 / self.size.1 as f32;
        let view_proj = scene.camera.view_proj(aspect);
        let rows = render_size(self.size, self.scale, self.tier).1 as f32;
        // Under two rows of the picture itself a line without edge smoothing falls apart.
        let thinnest = (OUTLINE_PIXELS.0 / 1080.0).max(1.9 / rows);
        let view = Mat4::look_at_rh(scene.camera.eye, scene.camera.target, Vec3::Y);
        let light = key_dir();
        let light_vp = light_matrix(light, scene.focus);
        let palette = palette(scene.post.dawn, scene.air.bath);
        let mut g = Globals {
            view_proj: view_proj.to_cols_array_2d(),
            light_vp: light_vp.to_cols_array_2d(),
            eye: scene.camera.eye.extend(scene.time).to_array(),
            key_dir: light.extend(f32::from(shadows)).to_array(),
            cam_right: view
                .row(0)
                .truncate()
                .extend(f32::from(self.savings & SAVE_TAPS != 0))
                .to_array(),
            cam_up: view
                .row(1)
                .truncate()
                .extend(f32::from(self.savings & SAVE_LIGHTS != 0))
                .to_array(),
            map: self.map_xform,
            area: [self.extent.x, self.extent.y, 1.0 / SHADOW_SIZE as f32, 0.0],
            frame: [
                aspect,
                1.0 / (scene.camera.fov_y * 0.5).tan(),
                thinnest * 2.0,
                (OUTLINE_PIXELS.1 / 1080.0).max(thinnest) * 2.0,
            ],
            hero: (scene.focus + Vec3::Y * 0.9).extend(0.0).to_array(),
            palette,
            finish: FINISH,
            point_pos: [[0.0; 4]; 8],
            point_col: [[0.0; 4]; 8],
            cloth: self.cloth,
            steam: scene.air.steam,
        };
        let mut nearest: [(f32, usize); 8] = [(f32::MAX, usize::MAX); 8];
        for (index, l) in scene.lights.iter().enumerate() {
            if l.radius <= 0.0 {
                continue;
            }
            let mut item = (l.pos.distance_squared(scene.focus), index);
            for slot in &mut nearest {
                if item.0 < slot.0 {
                    std::mem::swap(&mut item, slot);
                }
            }
        }
        for (slot, &(_, index)) in nearest.iter().enumerate() {
            if let Some(l) = scene.lights.get(index) {
                g.point_pos[slot] = l.pos.extend(l.radius).to_array();
                g.point_col[slot] = [l.color[0], l.color[1], l.color[2], 0.0];
                // How many there are.
                g.area[3] = (slot + 1) as f32;
            }
        }
        queue.write_buffer(&self.globals, 0, bytemuck::bytes_of(&g));
        let levels = self.targets.down.len() as f32;
        let params = PostParams {
            a: [
                scene.post.peril.clamp(0.0, 1.0),
                scene.post.flash.clamp(0.0, 1.0),
                scene.post.fade.clamp(0.0, 1.0),
                f32::from(self.format.is_srgb()),
            ],
            b: [
                0.55 / levels,
                scene.post.dawn.clamp(0.0, 1.0),
                f32::from(self.savings & SAVE_DITHER != 0),
                0.0,
            ],
        };
        queue.write_buffer(&self.post_params, 0, bytemuck::bytes_of(&params));

        self.drawn = self.tally(&planes(light_vp), &planes(view_proj), shadows);
        if shadows {
            self.shadow_pass(encoder, &planes(light_vp));
        }
        self.world_pass(encoder, &planes(view_proj), palette[3]);
        self.post_passes(encoder, target);
    }

    /// Counts what the two passes are about to draw.
    fn tally(&self, light: &[Vec4; 6], view: &[Vec4; 6], shadows: bool) -> (u64, u64) {
        let coarse = self.savings & SAVE_CASTERS != 0;
        let mut out = (0, 0);
        for c in &self.arena.chunks {
            if visible(light, c.min, c.max) {
                out.0 += u64::from(if coarse { c.shade.index_count } else { c.tall });
            }
            if visible(view, c.min, c.max) {
                out.1 += u64::from(self.meshes[c.mesh.0 as usize].index_count);
            }
        }
        for run in &self.runs {
            let full = &self.meshes[run.mesh as usize];
            let lods = self.lods.get(run.mesh as usize).and_then(Option::as_ref);
            let cast = lods.filter(|_| coarse).unwrap_or(full);
            out.0 += u64::from(cast.index_count) * u64::from(run.casters);
            out.1 += u64::from(full.index_count) * u64::from(run.count);
        }
        (out.0 / 3 * u64::from(shadows), out.1 / 3)
    }

    fn draw_mesh(&self, pass: &mut wgpu::RenderPass, mesh: u32, instances: std::ops::Range<u32>) {
        draw_range(pass, &self.meshes[mesh as usize], instances);
    }

    fn shadow_pass(&self, encoder: &mut wgpu::CommandEncoder, frustum: &[Vec4; 6]) {
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("sev shadow"),
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: &self.shadow,
                depth_ops: Some(wgpu::Operations {
                    load: wgpu::LoadOp::Clear(1.0),
                    store: wgpu::StoreOp::Store,
                }),
                stencil_ops: None,
            }),
            ..Default::default()
        });
        pass.set_pipeline(&self.pipelines().shadow);
        pass.set_bind_group(0, &self.shadow_bind, &[]);
        pass.set_vertex_buffer(0, self.vertices.slice(..));
        pass.set_index_buffer(self.indices.slice(..), wgpu::IndexFormat::Uint32);
        pass.set_vertex_buffer(1, self.identity.slice(..));
        for chunk in &self.arena.chunks {
            if chunk.tall > 0 && visible(frustum, chunk.min, chunk.max) {
                if self.savings & SAVE_CASTERS != 0 {
                    draw_range(&mut pass, &chunk.shade, 0..1);
                } else {
                    let m = &self.meshes[chunk.mesh.0 as usize];
                    pass.draw_indexed(
                        m.first_index..m.first_index + chunk.tall,
                        m.base_vertex,
                        0..1,
                    );
                }
            }
        }
        pass.set_vertex_buffer(1, self.instance_buf.buffer.slice(..));
        for run in &self.runs {
            if run.casters > 0 {
                let coarse = self.lods.get(run.mesh as usize).and_then(Option::as_ref);
                let range = match coarse.filter(|_| self.savings & SAVE_CASTERS != 0) {
                    Some(lod) => lod,
                    None => &self.meshes[run.mesh as usize],
                };
                draw_range(&mut pass, range, run.first..run.first + run.casters);
            }
        }
    }

    fn world_pass(&self, encoder: &mut wgpu::CommandEncoder, frustum: &[Vec4; 6], haze: [f32; 4]) {
        let t = &self.targets;
        let (view, resolve_target, store) = match &t.msaa {
            Some(msaa) => (msaa, Some(&t.hdr), wgpu::StoreOp::Discard),
            None => (&t.hdr, None, wgpu::StoreOp::Store),
        };
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("sev world"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view,
                depth_slice: None,
                resolve_target,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color {
                        r: f64::from(haze[0]),
                        g: f64::from(haze[1]),
                        b: f64::from(haze[2]),
                        a: 1.0,
                    }),
                    store,
                },
            })],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: &t.depth,
                depth_ops: Some(wgpu::Operations {
                    load: wgpu::LoadOp::Clear(1.0),
                    store: wgpu::StoreOp::Discard,
                }),
                stencil_ops: Some(wgpu::Operations {
                    load: wgpu::LoadOp::Clear(OUTSIDE),
                    store: wgpu::StoreOp::Discard,
                }),
            }),
            ..Default::default()
        });
        pass.set_bind_group(0, &self.main_bind, &[]);
        let meshes = |pass: &mut wgpu::RenderPass| {
            pass.set_vertex_buffer(0, self.vertices.slice(..));
            pass.set_index_buffer(self.indices.slice(..), wgpu::IndexFormat::Uint32);
        };

        // Ground and static scenery, then the floor decals, then everything that may stand on them.
        pass.set_pipeline(&self.mesh_pipelines().scenery);
        meshes(&mut pass);
        pass.set_vertex_buffer(1, self.identity.slice(..));
        // Tall parts first, so the ground hidden behind them is never shaded.
        for tall in [true, false] {
            if !tall {
                pass.set_pipeline(&self.mesh_pipelines().floor);
            }
            for chunk in &self.arena.chunks {
                if visible(frustum, chunk.min, chunk.max) {
                    let m = &self.meshes[chunk.mesh.0 as usize];
                    let split = m.first_index + chunk.tall;
                    let range = if tall {
                        m.first_index..split
                    } else {
                        split..m.first_index + m.index_count
                    };
                    if !range.is_empty() {
                        pass.draw_indexed(range, m.base_vertex, 0..1);
                    }
                }
            }
        }
        if self.floor_decals > 0 {
            pass.set_pipeline(&self.pipelines().decal);
            pass.set_vertex_buffer(0, self.decal_buf.buffer.slice(..));
            pass.draw(0..4, 0..self.floor_decals);
        }
        let (p, m) = (self.pipelines(), self.mesh_pipelines());
        // Dithered scenery and figures are few enough to share one that works it out.
        let pipeline = |r: &Run| match (r.outlined, r.dithered, r.scenery) {
            (false, false, true) => &m.scenery,
            (false, false, false) => &m.solid,
            (false, true, _) => &m.dither,
            (true, false, _) => &m.solid_marked,
            (true, true, _) => &m.dither_marked,
        };
        if !self.runs.is_empty() {
            meshes(&mut pass);
            pass.set_vertex_buffer(1, self.instance_buf.buffer.slice(..));
        }
        for same in self.runs.chunk_by(|a, b| {
            (a.outlined, a.dithered, a.scenery) == (b.outlined, b.dithered, b.scenery)
        }) {
            pass.set_pipeline(pipeline(&same[0]));
            for run in same {
                self.draw_mesh(&mut pass, run.mesh, run.first..run.first + run.count);
            }
        }
        // Over whoever hides them, but never over an outlined figure that is seen.
        if self.decals.len() as u32 > self.floor_decals {
            pass.set_stencil_reference(OUTSIDE);
            pass.set_pipeline(&self.pipelines().crown);
            pass.set_vertex_buffer(0, self.decal_buf.buffer.slice(..));
            pass.draw(0..4, self.floor_decals..self.decals.len() as u32);
        }
        if !self.trail_verts.is_empty() {
            pass.set_pipeline(&self.pipelines().trail);
            pass.set_vertex_buffer(0, self.trail_buf.buffer.slice(..));
            pass.draw(0..self.trail_verts.len() as u32, 0..1);
        }
        if !self.sprite_raw.is_empty() {
            pass.set_pipeline(&self.pipelines().sprite);
            pass.set_vertex_buffer(0, self.sprite_buf.buffer.slice(..));
            pass.draw(0..4, 0..self.sprite_raw.len() as u32);
        }
        if self.runs.last().is_some_and(|r| r.outlined) {
            pass.set_stencil_reference(OUTSIDE);
            pass.set_vertex_buffer(0, self.hull_vertices.slice(..));
            pass.set_index_buffer(self.hull_indices.slice(..), wgpu::IndexFormat::Uint32);
            pass.set_vertex_buffer(1, self.instance_buf.buffer.slice(..));
            for run in self.runs.iter().filter(|r| r.outlined) {
                pass.set_pipeline(if run.dithered {
                    &p.outline_dither
                } else {
                    &p.outline
                });
                if let Some(hull) = self.hulls.get(run.mesh as usize) {
                    pass.draw_indexed(
                        hull.first_index..hull.first_index + hull.index_count,
                        hull.base_vertex,
                        run.first..run.first + run.count,
                    );
                }
            }
        }
    }

    fn post_passes(&self, encoder: &mut wgpu::CommandEncoder, target: &wgpu::TextureView) {
        let t = &self.targets;
        let mut full =
            |view: &wgpu::TextureView, pipeline: &wgpu::RenderPipeline, bind: &wgpu::BindGroup| {
                let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("sev post"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view,
                        depth_slice: None,
                        resolve_target: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                            store: wgpu::StoreOp::Store,
                        },
                    })],
                    ..Default::default()
                });
                pass.set_pipeline(pipeline);
                pass.set_bind_group(0, bind, &[]);
                pass.draw(0..3, 0..1);
            };
        full(&t.down[0], &self.pipelines().bright, &t.bright_bind);
        for (i, bind) in t.down_binds.iter().enumerate() {
            full(&t.down[i + 1], &self.pipelines().down, bind);
        }
        for i in (0..t.up.len()).rev() {
            full(&t.up[i], &self.pipelines().up, &t.up_binds[i]);
        }
        full(target, &self.pipelines().composite, &t.composite_bind);
    }
}

fn draw_range(pass: &mut wgpu::RenderPass, m: &MeshRange, instances: std::ops::Range<u32>) {
    pass.draw_indexed(
        m.first_index..m.first_index + m.index_count,
        m.base_vertex,
        instances,
    );
}

fn build_trail(trail: &Trail, out: &mut Vec<TrailVertex>) {
    const STEPS: usize = 4;
    let n = trail.points.len();
    if n < 2 || trail.alpha <= 0.0 {
        return;
    }
    let color = [
        trail.color[0],
        trail.color[1],
        trail.color[2],
        trail.alpha.min(1.0),
    ];
    // Catmull-Rom through the samples so that fast swings stay round.
    let at = |i: usize, t: f32, edge: usize| {
        let p = |k: usize| {
            let pair = trail.points[k.min(n - 1)];
            if edge == 0 {
                pair.0
            } else {
                pair.1
            }
        };
        let (p0, p1, p2, p3) = (p(i.saturating_sub(1)), p(i), p(i + 1), p(i + 2));
        0.5 * (2.0 * p1
            + (p2 - p0) * t
            + (2.0 * p0 - 5.0 * p1 + 4.0 * p2 - p3) * t * t
            + (3.0 * p1 - p0 - 3.0 * p2 + p3) * t * t * t)
    };
    let vertex = |i: usize, t: f32, edge: usize| TrailVertex {
        pos: at(i, t, edge).to_array(),
        uv: [(i as f32 + t) / (n - 1) as f32, edge as f32],
        color,
    };
    for i in 0..n - 1 {
        for s in 0..STEPS {
            let (a, b) = (s as f32 / STEPS as f32, (s + 1) as f32 / STEPS as f32);
            let quad = [
                vertex(i, a, 0),
                vertex(i, a, 1),
                vertex(i, b, 0),
                vertex(i, b, 1),
            ];
            out.extend([quad[0], quad[1], quad[2], quad[2], quad[1], quad[3]]);
        }
    }
}

/// Orthographic view along the key light, centred on the focus and snapped to whole texels.
fn light_matrix(light: Vec3, focus: Vec3) -> Mat4 {
    let turn = Mat4::look_at_rh(Vec3::ZERO, -light, Vec3::Y);
    let texel = SHADOW_HALF * 2.0 / SHADOW_SIZE as f32;
    let mut p = turn.transform_point3(focus);
    p.x = (p.x / texel).round() * texel;
    p.y = (p.y / texel).round() * texel;
    let centre = turn.inverse().transform_point3(p);
    let view = Mat4::look_at_rh(centre + light * 35.0, centre, Vec3::Y);
    Mat4::orthographic_rh(
        -SHADOW_HALF,
        SHADOW_HALF,
        -SHADOW_HALF,
        SHADOW_HALF,
        1.0,
        71.0,
    ) * view
}

fn planes(m: Mat4) -> [Vec4; 6] {
    let (x, y, z, w) = (m.row(0), m.row(1), m.row(2), m.row(3));
    [w + x, w - x, w + y, w - y, z, w - z]
}

fn visible(planes: &[Vec4; 6], min: Vec3, max: Vec3) -> bool {
    planes.iter().all(|p| {
        let corner = Vec3::select(p.truncate().cmpge(Vec3::ZERO), max, min);
        p.truncate().dot(corner) + p.w >= 0.0
    })
}

fn render_size(size: (u32, u32), scale: Option<f32>, tier: Tier) -> (u32, u32) {
    let scale = scale.unwrap_or(match tier {
        Tier::High => 1.0,
        Tier::Medium => 0.72,
        Tier::Low => 0.7,
    });
    let s = |v: u32| ((v as f32 * scale).round() as u32).max(1);
    (s(size.0), s(size.1))
}

fn samples(tier: Tier) -> u32 {
    match tier {
        Tier::High => 4,
        Tier::Medium | Tier::Low => 1,
    }
}

fn texture(
    device: &wgpu::Device,
    label: &str,
    (width, height): (u32, u32),
    format: wgpu::TextureFormat,
    sample_count: u32,
    usage: wgpu::TextureUsages,
) -> wgpu::TextureView {
    device
        .create_texture(&wgpu::TextureDescriptor {
            label: Some(label),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage,
            view_formats: &[],
        })
        .create_view(&Default::default())
}

fn make_shadow(device: &wgpu::Device, tier: Tier) -> wgpu::TextureView {
    let size = match tier {
        Tier::High | Tier::Medium => SHADOW_SIZE,
        Tier::Low => 1,
    };
    let usage = wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING;
    texture(
        device,
        "sev shadow map",
        (size, size),
        SHADOW_DEPTH,
        1,
        usage,
    )
}

fn make_targets(
    device: &wgpu::Device,
    layouts: &Layouts,
    linear: &wgpu::Sampler,
    params: &wgpu::Buffer,
    hdr_format: wgpu::TextureFormat,
    tier: Tier,
    size: (u32, u32),
) -> Targets {
    use wgpu::TextureUsages as U;
    let n = samples(tier);
    // Attachments that never leave tile memory.
    let transient = U::RENDER_ATTACHMENT | U::TRANSIENT;
    let kept = U::RENDER_ATTACHMENT | U::TEXTURE_BINDING;
    let msaa = (n > 1).then(|| texture(device, "sev msaa", size, hdr_format, n, transient));
    let depth = texture(device, "sev depth", size, DEPTH, n, transient);
    let hdr = texture(device, "sev hdr", size, hdr_format, 1, kept);
    let levels: u32 = match tier {
        Tier::High => 5,
        Tier::Medium | Tier::Low => 3,
    };
    let level = |i: u32| ((size.0 >> (i + 1)).max(1), (size.1 >> (i + 1)).max(1));
    let down: Vec<_> = (0..levels)
        .map(|i| texture(device, "sev bloom down", level(i), hdr_format, 1, kept))
        .collect();
    let up: Vec<_> = (0..levels - 1)
        .map(|i| texture(device, "sev bloom up", level(i), hdr_format, 1, kept))
        .collect();
    let bind = |src: &wgpu::TextureView, other: &wgpu::TextureView| {
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("sev post bind"),
            layout: &layouts.post,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::Sampler(linear),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(src),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(other),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: params.as_entire_binding(),
                },
            ],
        })
    };
    let bright_bind = bind(&hdr, &hdr);
    let down_binds = (1..down.len())
        .map(|i| bind(&down[i - 1], &down[i - 1]))
        .collect();
    let up_binds = (0..up.len())
        .map(|i| {
            let smaller = if i + 1 == up.len() {
                &down[i + 1]
            } else {
                &up[i + 1]
            };
            bind(smaller, &down[i])
        })
        .collect();
    let composite_bind = bind(&hdr, &up[0]);
    Targets {
        msaa,
        depth,
        hdr,
        down,
        up,
        bright_bind,
        down_binds,
        up_binds,
        composite_bind,
    }
}

/// Smooth random blotches, 64 cells across and repeating, four texels to a cell.
pub(crate) fn noise_texels() -> Vec<u8> {
    const CELLS: usize = 64;
    let mut seed = 0x9E37_79B9u32;
    let lattice: Vec<f32> = (0..CELLS * CELLS)
        .map(|_| {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            (seed >> 8) as f32 / 16_777_215.0
        })
        .collect();
    let ease = [0.0f32, 0.25, 0.5, 0.75].map(|f| f * f * (3.0 - 2.0 * f));
    let at = |x: usize, y: usize| lattice[(y % CELLS) * CELLS + x % CELLS];
    let size = NOISE_SIZE as usize;
    (0..size * size)
        .map(|i| {
            let (x, y) = (i % size, i / size);
            let (cx, cy, u, v) = (x / 4, y / 4, ease[x % 4], ease[y % 4]);
            let top = at(cx, cy) * (1.0 - u) + at(cx + 1, cy) * u;
            let bottom = at(cx, cy + 1) * (1.0 - u) + at(cx + 1, cy + 1) * u;
            ((top * (1.0 - v) + bottom * v) * 255.0).round() as u8
        })
        .collect()
}

fn make_noise(device: &wgpu::Device, queue: &wgpu::Queue) -> (wgpu::TextureView, wgpu::Sampler) {
    let map = device
        .create_texture_with_data(
            queue,
            &wgpu::TextureDescriptor {
                label: Some("sev noise"),
                size: wgpu::Extent3d {
                    width: NOISE_SIZE,
                    height: NOISE_SIZE,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::R8Unorm,
                usage: wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            },
            wgpu::util::TextureDataOrder::LayerMajor,
            &noise_texels(),
        )
        .create_view(&Default::default());
    let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
        label: Some("sev noise"),
        address_mode_u: wgpu::AddressMode::Repeat,
        address_mode_v: wgpu::AddressMode::Repeat,
        mag_filter: wgpu::FilterMode::Linear,
        min_filter: wgpu::FilterMode::Linear,
        ..Default::default()
    });
    (map, sampler)
}

fn make_layouts(device: &wgpu::Device) -> Layouts {
    use wgpu::ShaderStages as S;
    let entry = |binding, visibility, ty| wgpu::BindGroupLayoutEntry {
        binding,
        visibility,
        ty,
        count: None,
    };
    let uniform = wgpu::BindingType::Buffer {
        ty: wgpu::BufferBindingType::Uniform,
        has_dynamic_offset: false,
        min_binding_size: None,
    };
    let texture = |sample_type| wgpu::BindingType::Texture {
        sample_type,
        view_dimension: wgpu::TextureViewDimension::D2,
        multisampled: false,
    };
    let float = wgpu::TextureSampleType::Float { filterable: true };
    let sampler = wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering);
    let comparison = wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Comparison);
    let make = |label, entries: &[wgpu::BindGroupLayoutEntry]| {
        device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some(label),
            entries,
        })
    };
    Layouts {
        main: make(
            "sev main layout",
            &[
                entry(0, S::VERTEX_FRAGMENT, uniform),
                entry(1, S::FRAGMENT, texture(float)),
                entry(2, S::FRAGMENT, sampler),
                entry(3, S::FRAGMENT, texture(wgpu::TextureSampleType::Depth)),
                entry(4, S::FRAGMENT, comparison),
                entry(5, S::FRAGMENT, texture(float)),
                entry(6, S::FRAGMENT, sampler),
            ],
        ),
        globals: make("sev globals layout", &[entry(0, S::VERTEX, uniform)]),
        post: make(
            "sev post layout",
            &[
                entry(0, S::FRAGMENT, sampler),
                entry(1, S::FRAGMENT, texture(float)),
                entry(2, S::FRAGMENT, texture(float)),
                entry(3, S::FRAGMENT, uniform),
            ],
        ),
    }
}

#[allow(clippy::too_many_arguments)]
fn make_main_bind(
    device: &wgpu::Device,
    layouts: &Layouts,
    globals: &wgpu::Buffer,
    light_map: &wgpu::TextureView,
    noise: &(wgpu::TextureView, wgpu::Sampler),
    linear: &wgpu::Sampler,
    shadow: &wgpu::TextureView,
    compare: &wgpu::Sampler,
) -> wgpu::BindGroup {
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("sev main bind"),
        layout: &layouts.main,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: globals.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::TextureView(light_map),
            },
            wgpu::BindGroupEntry {
                binding: 2,
                resource: wgpu::BindingResource::Sampler(linear),
            },
            wgpu::BindGroupEntry {
                binding: 3,
                resource: wgpu::BindingResource::TextureView(shadow),
            },
            wgpu::BindGroupEntry {
                binding: 4,
                resource: wgpu::BindingResource::Sampler(compare),
            },
            wgpu::BindGroupEntry {
                binding: 5,
                resource: wgpu::BindingResource::TextureView(&noise.0),
            },
            wgpu::BindGroupEntry {
                binding: 6,
                resource: wgpu::BindingResource::Sampler(&noise.1),
            },
        ],
    })
}

fn make_pipelines(
    device: &wgpu::Device,
    layouts: &Layouts,
    target: wgpu::TextureFormat,
    hdr: wgpu::TextureFormat,
    tier: Tier,
) -> Pipelines {
    let modules: Vec<(&str, wgpu::ShaderModule)> = shader_sources()
        .into_iter()
        .map(|(name, source)| {
            let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some(name),
                source: wgpu::ShaderSource::Wgsl(source.into()),
            });
            (name, module)
        })
        .collect();
    let module = |name: &str| &modules.iter().find(|m| m.0 == name).expect("shader").1;
    let pipeline_layout = |layout: &wgpu::BindGroupLayout| {
        device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: None,
            bind_group_layouts: &[Some(layout)],
            immediate_size: 0,
        })
    };
    let main = pipeline_layout(&layouts.main);
    let globals = pipeline_layout(&layouts.globals);
    let post = pipeline_layout(&layouts.post);

    let vertex_attrs = wgpu::vertex_attr_array![0 => Float32x3, 1 => Snorm8x4, 2 => Unorm16x4];
    let instance_attrs = wgpu::vertex_attr_array![
        3 => Float32x4, 4 => Float32x4, 5 => Float32x4, 6 => Float32x4, 7 => Float32x4, 8 => Float32x4, 9 => Float32x4];
    let hull_attrs = wgpu::vertex_attr_array![0 => Float32x3, 1 => Snorm8x4];
    let shadow_attrs = wgpu::vertex_attr_array![0 => Float32x3];
    let shadow_instance = wgpu::vertex_attr_array![3 => Float32x4, 4 => Float32x4, 5 => Float32x4];
    let decal_attrs =
        wgpu::vertex_attr_array![0 => Float32x4, 1 => Float32x4, 2 => Float32x4, 3 => Float32x4];
    let sprite_attrs = wgpu::vertex_attr_array![0 => Float32x4, 1 => Float32x4, 2 => Float32x4];
    let trail_attrs = wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x2, 2 => Float32x4];
    fn buffer(
        stride: usize,
        step_mode: wgpu::VertexStepMode,
        attributes: &[wgpu::VertexAttribute],
    ) -> wgpu::VertexBufferLayout<'_> {
        wgpu::VertexBufferLayout {
            array_stride: stride as u64,
            step_mode,
            attributes,
        }
    }
    use wgpu::VertexStepMode::{Instance as Per, Vertex as Each};
    let mesh_buffers = [
        buffer(size_of::<Vertex>(), Each, &vertex_attrs),
        buffer(size_of::<RawInstance>(), Per, &instance_attrs),
    ];
    let hull_buffers = [
        buffer(size_of::<HullVertex>(), Each, &hull_attrs),
        buffer(size_of::<RawInstance>(), Per, &instance_attrs),
    ];
    let shadow_buffers = [
        buffer(size_of::<Vertex>(), Each, &shadow_attrs),
        buffer(size_of::<RawInstance>(), Per, &shadow_instance),
    ];

    /// Writes, bias, stencil and format.
    type Depth = (
        bool,
        wgpu::DepthBiasState,
        wgpu::StencilState,
        wgpu::TextureFormat,
    );
    struct Spec<'a> {
        label: &'a str,
        layout: &'a wgpu::PipelineLayout,
        module: &'a wgpu::ShaderModule,
        vs: &'a str,
        fs: Option<&'a str>,
        buffers: &'a [wgpu::VertexBufferLayout<'a>],
        format: wgpu::TextureFormat,
        blend: Option<wgpu::BlendState>,
        topology: wgpu::PrimitiveTopology,
        cull: bool,
        depth: Option<Depth>,
        samples: u32,
        /// How it is tested against what is already there.
        test: wgpu::CompareFunction,
        /// Values for the shader's overrides.
        constants: &'a [(&'a str, f64)],
    }
    let make = |s: Spec| {
        let targets = [Some(wgpu::ColorTargetState {
            format: s.format,
            blend: s.blend,
            write_mask: wgpu::ColorWrites::ALL,
        })];
        device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some(s.label),
            layout: Some(s.layout),
            vertex: wgpu::VertexState {
                module: s.module,
                entry_point: Some(s.vs),
                compilation_options: wgpu::PipelineCompilationOptions {
                    constants: s.constants,
                    ..Default::default()
                },
                buffers: s.buffers,
            },
            primitive: wgpu::PrimitiveState {
                topology: s.topology,
                cull_mode: s.cull.then_some(wgpu::Face::Back),
                ..Default::default()
            },
            depth_stencil: s
                .depth
                .map(|(write, bias, stencil, format)| wgpu::DepthStencilState {
                    format,
                    depth_write_enabled: Some(write),
                    depth_compare: Some(s.test),
                    stencil,
                    bias,
                }),
            multisample: wgpu::MultisampleState {
                count: s.samples,
                ..Default::default()
            },
            fragment: s.fs.map(|fs| wgpu::FragmentState {
                module: s.module,
                entry_point: Some(fs),
                compilation_options: wgpu::PipelineCompilationOptions {
                    constants: s.constants,
                    ..Default::default()
                },
                targets: &targets,
            }),
            multiview_mask: None,
            cache: None,
        })
    };

    let n = samples(tier);
    let premultiplied = Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING);
    let add = wgpu::BlendComponent {
        src_factor: wgpu::BlendFactor::One,
        dst_factor: wgpu::BlendFactor::One,
        operation: wgpu::BlendOperation::Add,
    };
    let additive = Some(wgpu::BlendState {
        color: add,
        alpha: add,
    });
    let level = wgpu::DepthBiasState::default();
    let plain = wgpu::StencilState::default();
    let solid_depth = Some((true, level, plain.clone(), DEPTH));
    let glass_depth = Some((false, level, plain.clone(), DEPTH));
    use wgpu::{CompareFunction as Compare, StencilOperation as Op};
    let face = |compare, depth_fail_op| wgpu::StencilFaceState {
        compare,
        fail_op: Op::Keep,
        depth_fail_op,
        pass_op: Op::Zero,
    };
    let both = |front, back| wgpu::StencilState {
        front,
        back,
        read_mask: 0xFF,
        write_mask: 0xFF,
    };
    // Zero is seen, and hidden layers count up: from zero they never reach `OUTSIDE`, so seen wins in any order.
    let marks = face(Compare::Always, Op::IncrementClamp);
    let marked_depth = Some((true, level, both(marks, marks), DEPTH));
    // Every pixel is drawn once, then cleared: limbs that cross leave no seams.
    let line = both(
        face(Compare::Equal, Op::Keep),
        face(Compare::Less, Op::Keep),
    );
    let outline_depth = Some((false, level, line, DEPTH));
    // Only where no outlined figure is seen or hidden.
    let unmarked = wgpu::StencilFaceState {
        compare: Compare::Equal,
        fail_op: Op::Keep,
        depth_fail_op: Op::Keep,
        pass_op: Op::Keep,
    };
    use wgpu::PrimitiveTopology::{TriangleList, TriangleStrip};

    let mesh = |label, fs, depth, bath| {
        make(Spec {
            label,
            layout: &main,
            module: module("mesh"),
            vs: "vs_mesh",
            fs: Some(fs),
            buffers: &mesh_buffers,
            format: hdr,
            blend: None,
            topology: TriangleList,
            cull: true,
            depth,
            samples: n,
            test: Compare::LessEqual,
            constants: if bath { &[("BATHHOUSE", 1.0)] } else { &[] },
        })
    };
    let outline = |label, fs| {
        make(Spec {
            label,
            layout: &main,
            module: module("outline"),
            vs: "vs_outline",
            fs: Some(fs),
            buffers: &hull_buffers,
            format: hdr,
            blend: premultiplied,
            topology: TriangleList,
            cull: false,
            depth: outline_depth.clone(),
            samples: n,
            test: Compare::Always,
            constants: &[],
        })
    };
    let effect = |label, name, vs, fs, buffers, blend, topology, depth| {
        make(Spec {
            label,
            layout: &main,
            module: module(name),
            vs,
            fs: Some(fs),
            buffers,
            format: hdr,
            blend,
            topology,
            cull: false,
            depth,
            samples: n,
            test: Compare::LessEqual,
            constants: &[],
        })
    };
    let screen = |label, fs, format| {
        make(Spec {
            label,
            layout: &post,
            module: module("post"),
            vs: "vs_full",
            fs: Some(fs),
            buffers: &[],
            format,
            blend: None,
            topology: TriangleList,
            cull: false,
            depth: None,
            samples: 1,
            test: Compare::LessEqual,
            constants: &[],
        })
    };
    let decal_depth = Some((
        false,
        wgpu::DepthBiasState {
            constant: -8,
            slope_scale: -1.0,
            clamp: 0.0,
        },
        plain.clone(),
        DEPTH,
    ));
    Pipelines {
        mesh: [false, true].map(|bath| MeshPipelines {
            solid: mesh("sev solid", "fs_solid", solid_depth.clone(), bath),
            scenery: mesh("sev scenery", "fs_scenery", solid_depth.clone(), bath),
            floor: mesh("sev floor", "fs_floor", solid_depth.clone(), bath),
            dither: mesh("sev dither", "fs_dither", solid_depth.clone(), bath),
            solid_marked: mesh("sev solid marked", "fs_solid", marked_depth.clone(), bath),
            dither_marked: mesh("sev dither marked", "fs_dither", marked_depth.clone(), bath),
        }),
        outline: outline("sev outline", "fs_outline"),
        outline_dither: outline("sev outline dither", "fs_outline_dither"),
        shadow: make(Spec {
            label: "sev shadow",
            layout: &globals,
            module: module("shadow"),
            vs: "vs_shadow",
            fs: None,
            buffers: &shadow_buffers,
            format: hdr,
            blend: None,
            topology: TriangleList,
            cull: false,
            depth: Some((
                true,
                wgpu::DepthBiasState {
                    constant: 2,
                    slope_scale: 1.8,
                    clamp: 0.0,
                },
                plain,
                SHADOW_DEPTH,
            )),
            samples: 1,
            test: Compare::LessEqual,
            constants: &[],
        }),
        crown: make(Spec {
            label: "sev crown",
            layout: &main,
            module: module("decal"),
            vs: "vs_decal",
            fs: Some("fs_decal"),
            buffers: &[buffer(size_of::<RawDecal>(), Per, &decal_attrs)],
            format: hdr,
            blend: premultiplied,
            topology: TriangleStrip,
            cull: false,
            depth: Some((
                false,
                wgpu::DepthBiasState {
                    constant: -8,
                    slope_scale: -1.0,
                    clamp: 0.0,
                },
                both(unmarked, unmarked),
                DEPTH,
            )),
            samples: n,
            test: Compare::Greater,
            constants: &[],
        }),
        decal: effect(
            "sev decal",
            "decal",
            "vs_decal",
            "fs_decal",
            &[buffer(size_of::<RawDecal>(), Per, &decal_attrs)],
            premultiplied,
            TriangleStrip,
            decal_depth,
        ),
        sprite: effect(
            "sev sprite",
            "sprite",
            "vs_sprite",
            "fs_sprite",
            &[buffer(size_of::<RawSprite>(), Per, &sprite_attrs)],
            premultiplied,
            TriangleStrip,
            glass_depth.clone(),
        ),
        trail: effect(
            "sev trail",
            "trail",
            "vs_trail",
            "fs_trail",
            &[buffer(size_of::<TrailVertex>(), Each, &trail_attrs)],
            additive,
            TriangleList,
            glass_depth,
        ),
        bright: screen("sev bright", "fs_bright", hdr),
        down: screen("sev down", "fs_down", hdr),
        up: screen("sev up", "fs_up", hdr),
        composite: screen("sev composite", "fs_composite", target),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dawn_starts_from_the_night_to_the_last_bit() {
        for none in [0.0, -0.0, -3.0, f32::NAN] {
            assert_eq!(palette(none, false), NIGHT);
        }
        for (got, want) in palette(1.0, false)
            .iter()
            .flatten()
            .zip(DAWN.iter().flatten())
        {
            assert!((got - want).abs() < 1e-6);
        }
        assert_eq!(palette(7.0, false), palette(1.0, false));
        // One first light for both places.
        for (bath, fair) in palette(1.0, true)
            .iter()
            .flatten()
            .zip(palette(1.0, false).iter().flatten())
        {
            assert!((bath - fair).abs() < 1e-6);
        }
        // The plain material changes nothing either.
        assert_eq!(FINISH[0], [1.0, 0.0, 0.0, 0.0]);
    }
}
