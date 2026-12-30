//! What a frame is made of. Plain data, no GPU handles, so the stage can be tested headless.

use glam::{Mat4, Vec2, Vec3};

#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub struct MeshId(pub u32);

/// One node of a loaded GLB.
#[derive(Clone, Debug)]
pub struct Node {
    pub name: String,
    pub parent: Option<usize>,
    /// Joint offset from the parent, metres.
    pub offset: Vec3,
    pub mesh: Option<MeshId>,
}

#[derive(Clone, Debug, Default)]
pub struct Model {
    pub nodes: Vec<Node>,
}

impl Model {
    pub fn find(&self, name: &str) -> Option<usize> {
        self.nodes.iter().position(|n| n.name == name)
    }
}

/// Every model in the game, parsed on the CPU. The renderer uploads the meshes; the stage reads the trees.
#[derive(Clone, Debug, Default)]
pub struct Library {
    /// By samurai model, a to d: the outermost points of the helmet and its crest, from the head joint.
    pub crests: [Vec<Vec3>; 4],
    pub shuffler: Model,
    pub sprinter: Model,
    pub boxer: Model,
    pub hugger: Model,
    pub drummer: Model,
    pub stitcher: Model,
    pub rammer: Model,
    pub lobber: Model,
    pub samurai_a: Model,
    pub samurai_b: Model,
    pub samurai_c: Model,
    pub samurai_d: Model,
    pub arena: Model,
    pub props: Model,
}

#[derive(Clone, Copy, Debug)]
pub struct Instance {
    pub mesh: MeshId,
    pub transform: Mat4,
    /// Multiplies albedo; white leaves it alone.
    pub tint: [f32; 3],
    /// 0 to 1: blend to pure white, for the frame of impact.
    pub flash: f32,
    /// Added rim light colour (telegraph glow, shield shimmer). Zero for none.
    pub glow: [f32; 3],
    /// 1 solid, 0 invisible. Dithered, never sorted.
    pub opacity: f32,
    pub casts_shadow: bool,
    /// Outline colour (linear), and its width in metres. Shows through whatever is in front, and touching parts share
    /// one line. Width zero for none. Meshes of the arena model have no outline.
    pub outline: [f32; 4],
    /// Which outfit a zombie's cloth is in: its kind (in the order of `KINDS` in outfits.rs) times 3, plus its outfit,
    /// plus 1. Zero leaves the colours as the model has them.
    pub outfit: u8,
}

impl Instance {
    pub fn new(mesh: MeshId, transform: Mat4) -> Instance {
        Instance {
            mesh,
            transform,
            tint: [1.0; 3],
            flash: 0.0,
            glow: [0.0; 3],
            opacity: 1.0,
            casts_shadow: true,
            outline: [0.0; 4],
            outfit: 0,
        }
    }
}

/// Flat shapes painted on the floor, drawn after the ground and before characters, never over them.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum DecalShape {
    /// Soft contact shadow.
    Blob,
    Arc {
        half_angle: f32,
    },
    /// Strip from the origin along the yaw; `size.x` half width, `size.y` length.
    Lane,
    Disc,
    /// `fill` drives a sweep around the ring.
    Ring {
        thickness: f32,
    },
    /// Chevrons marching along the yaw: the active passage.
    Chevrons,
    /// Expanding shock ring.
    Shock,
    /// A small chevron pointing along the yaw; `size.x` is half its width.
    Arrow,
}

#[derive(Clone, Copy, Debug)]
pub struct Decal {
    pub shape: DecalShape,
    pub pos: Vec3,
    pub yaw: f32,
    /// Radius in x for round shapes; see `Lane`.
    pub size: Vec2,
    pub color: [f32; 4],
    /// 0 to 1: how full the telegraph is.
    pub fill: f32,
    /// Dashed outline (High attacks) instead of solid (Low).
    pub dashed: bool,
}

/// A ribbon: pairs of edge points, oldest first. Additive, bright at the leading edge.
#[derive(Clone, Debug)]
pub struct Trail {
    pub points: Vec<(Vec3, Vec3)>,
    pub color: [f32; 3],
    /// Overall strength 0 to 1.
    pub alpha: f32,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SpriteShape {
    Star,
    Spark,
    Puff,
    Petal,
    Glow,
    Paper,
}

/// Camera-facing particle.
#[derive(Clone, Copy, Debug)]
pub struct Sprite {
    pub shape: SpriteShape,
    pub pos: Vec3,
    pub size: f32,
    pub rot: f32,
    /// Alpha below zero is not allowed; `additive` ignores alpha blending order.
    pub color: [f32; 4],
    pub additive: bool,
}

/// A short-lived light (sword flash, open gate). At most 8 are used, nearest first.
#[derive(Clone, Copy, Debug)]
pub struct PointLight {
    pub pos: Vec3,
    pub radius: f32,
    pub color: [f32; 3],
}

#[derive(Clone, Copy, Debug)]
pub struct Camera {
    pub eye: Vec3,
    pub target: Vec3,
    pub fov_y: f32,
}

impl Default for Camera {
    fn default() -> Self {
        Camera {
            eye: Vec3::new(0.0, 14.0, 11.0),
            target: Vec3::ZERO,
            fov_y: 0.72,
        }
    }
}

impl Camera {
    pub fn view_proj(&self, aspect: f32) -> Mat4 {
        Mat4::perspective_rh(self.fov_y, aspect, 0.3, 160.0)
            * Mat4::look_at_rh(self.eye, self.target, Vec3::Y)
    }
}

/// Screen-wide dressing.
#[derive(Clone, Copy, Debug)]
pub struct Post {
    /// 0 to 1: desaturate and darken towards the edges (one balance left, or down).
    pub peril: f32,
    /// 0 to 1: brief lift of exposure on a big impact.
    pub flash: f32,
    /// Fade to the ink colour, 0 to 1.
    pub fade: f32,
    /// 0 night to 1 sunrise: it begins before the end of a night, and gets there once that was lasted.
    pub dawn: f32,
    /// 0 to 1: how far the great bell's last ringing has got. It swings hard as soon as this leaves 0, and is still again at 1.
    pub toll: f32,
}

impl Default for Post {
    fn default() -> Self {
        Post {
            peril: 0.0,
            flash: 0.0,
            fade: 0.0,
            dawn: 0.0,
            toll: 0.0,
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct Scene {
    pub camera: Camera,
    pub time: f32,
    /// Where the action is: the shadow map and hero fade centre on it.
    pub focus: Vec3,
    pub instances: Vec<Instance>,
    pub decals: Vec<Decal>,
    /// Drawn after the figures, only where something hides them: a samurai's ring and facing mark in a pile-up.
    pub crowns: Vec<Decal>,
    pub trails: Vec<Trail>,
    pub sprites: Vec<Sprite>,
    pub lights: Vec<PointLight>,
    pub post: Post,
    pub air: Air,
}

/// What the place itself does to the picture.
#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub struct Air {
    /// The bathhouse's light and wet floor.
    pub bath: bool,
    /// How thick the steam is in its north-west, north-east, south-east and south-west quarter, 0 to 1.
    pub steam: [f32; 4],
}

impl Scene {
    pub fn clear(&mut self) {
        self.instances.clear();
        self.decals.clear();
        self.crowns.clear();
        self.trails.clear();
        self.sprites.clear();
        self.lights.clear();
        self.post = Post::default();
        self.air = Air::default();
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tier {
    /// Blob shadows, no edge smoothing.
    Low,
    /// Real shadows, no edge smoothing.
    Medium,
    High,
}
