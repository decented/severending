//! Everything that is neither a body nor the fair: particles, scraps, ribbons, floor paint and short-lived lights.

use crate::math::*;
use glam::{Mat4, Quat, Vec2, Vec3};
use sev_render::{Decal, DecalShape, Instance, MeshId, Model, PointLight, Scene, Sprite, SpriteShape};
use sev_sim::{Band, Footprint};

pub const MAX_PARTICLES: usize = 340;
const MAX_SCRAPS: usize = 12;

pub const AMBER: [f32; 3] = [1.0, 0.50, 0.07];
pub const MAGENTA: [f32; 3] = [1.0, 0.09, 0.55];
pub const MINT: [f32; 3] = [0.22, 1.0, 0.72];
/// The second palette: a light orange to jump and a much darker blue to roll under. Apart in lightness as well as hue, so that
/// they are told apart by any eyes.
pub const ORANGE: [f32; 3] = [1.0, 0.60, 0.02];
pub const BLUE: [f32; 3] = [0.07, 0.22, 1.0];

/// The colours of what is jumped and of what is rolled under.
fn pair(second: bool) -> ([f32; 3], [f32; 3]) {
    if second {
        (ORANGE, BLUE)
    } else {
        (AMBER, MAGENTA)
    }
}

#[derive(Clone, Copy)]
struct Particle {
    shape: SpriteShape,
    pos: Vec3,
    vel: Vec3,
    size: f32,
    grow: f32,
    rot: f32,
    spin: f32,
    color: [f32; 4],
    age: f32,
    life: f32,
    drag: f32,
    fall: f32,
    additive: bool,
}

/// A solid scrap from `props.glb`.
#[derive(Clone, Copy)]
struct Scrap {
    mesh: MeshId,
    tint: [f32; 3],
    pos: Vec3,
    vel: Vec3,
    rot: Quat,
    spin: Vec3,
    size: f32,
    age: f32,
    life: f32,
}

#[derive(Clone, Copy)]
struct Flash {
    pos: Vec3,
    radius: f32,
    color: [f32; 3],
    age: f32,
    life: f32,
}

#[derive(Clone, Copy)]
struct Shock {
    pos: Vec3,
    radius: f32,
    color: [f32; 4],
    age: f32,
    life: f32,
}

pub struct Fx {
    particles: Vec<Particle>,
    next: usize,
    scraps: Vec<Scrap>,
    next_scrap: usize,
    flashes: Vec<Flash>,
    shocks: Vec<Shock>,
    star: Option<MeshId>,
    /// Bursts of the last moment, dying away.
    glare: f32,
    seed: u32,
    petal_wait: f32,
}

fn mesh(model: &Model, name: &str) -> Option<MeshId> {
    model.find(name).and_then(|i| model.nodes[i].mesh)
}

impl Fx {
    pub fn new(props: &Model) -> Fx {
        Fx {
            particles: Vec::with_capacity(MAX_PARTICLES),
            next: 0,
            scraps: Vec::with_capacity(MAX_SCRAPS),
            next_scrap: 0,
            flashes: Vec::with_capacity(16),
            shocks: Vec::with_capacity(16),
            star: mesh(props, "paper_star"),
            glare: 0.0,
            seed: 1,
            petal_wait: 0.0,
        }
    }
    pub fn clear(&mut self) {
        self.particles.clear();
        self.scraps.clear();
        self.flashes.clear();
        self.shocks.clear();
    }
    pub fn count(&self) -> usize {
        self.particles.len() + self.scraps.len()
    }

    /// 0 to 1.
    fn r(&mut self) -> f32 {
        self.seed = self.seed.wrapping_add(1);
        hash(self.seed)
    }
    /// -1 to 1.
    fn rr(&mut self) -> f32 {
        self.r() * 2.0 - 1.0
    }
    fn ball(&mut self) -> Vec3 {
        v3(self.rr(), self.rr(), self.rr())
    }

    fn add(&mut self, p: Particle) {
        if self.particles.len() < MAX_PARTICLES {
            self.particles.push(p);
        } else {
            // Full: the longest-standing one makes room.
            self.next = (self.next + 1) % MAX_PARTICLES;
            self.particles[self.next] = p;
        }
    }

    fn scrap(&mut self, mesh: Option<MeshId>, tint: [f32; 3], pos: Vec3, vel: Vec3, size: f32) {
        let Some(mesh) = mesh else { return };
        let s = Scrap {
            mesh,
            tint,
            pos,
            vel,
            rot: exp(self.ball() * 3.0),
            spin: self.ball() * 14.0,
            size,
            age: 0.0,
            life: 0.40 + 0.15 * self.r(),
        };
        if self.scraps.len() < MAX_SCRAPS {
            self.scraps.push(s);
        } else {
            self.next_scrap = (self.next_scrap + 1) % MAX_SCRAPS;
            self.scraps[self.next_scrap] = s;
        }
    }

    pub fn flash(&mut self, pos: Vec3, radius: f32, color: [f32; 3], life: f32) {
        if self.flashes.len() < 16 {
            self.flashes.push(Flash { pos, radius, color, age: 0.0, life });
        }
    }
    pub fn shock(&mut self, pos: Vec3, radius: f32, color: [f32; 4], life: f32) {
        if self.shocks.len() < 16 {
            self.shocks.push(Shock { pos: v3(pos.x, 0.0, pos.z), radius, color, age: 0.0, life });
        }
    }

    /// How much of a burst is still worth it: the first of a swing gets all of it, the eighth next to nothing. A crowd cut at one
    /// stroke must not white out the picture.
    fn share(&mut self) -> f32 {
        let k = 1.0 / (1.0 + self.glare);
        self.glare = (self.glare + 1.0).min(6.0);
        k
    }

    /// A few small paper stars and a needle of light along the cut. Nothing in the victim's colours, nothing the size of a hand.
    pub fn cut(&mut self, at: Vec3, dir: Vec3) {
        let k = self.share();
        for _ in 0..1 + (3.0 * k) as usize {
            let vel = dir * (2.5 + 4.0 * self.r()) + self.ball() * 1.8 + Vec3::Y * (1.5 + 2.0 * self.r());
            let (size, rot, spin, life) = (0.09 + 0.06 * self.r(), self.r() * 6.0, self.rr() * 10.0, 0.22 + 0.16 * self.r());
            self.add(Particle {
                shape: SpriteShape::Star,
                pos: at,
                vel,
                size,
                grow: -0.12,
                rot,
                spin,
                color: [1.0, 0.86, 0.42, 1.0],
                age: 0.0,
                life,
                drag: 2.2,
                fall: 7.0,
                additive: false,
            });
        }
        for _ in 0..1 + (2.0 * k) as usize {
            let vel = dir * (5.0 + 4.0 * self.r()) + self.ball() * 1.2 + Vec3::Y * 0.8;
            let rot = self.r() * 3.2;
            self.add(Particle {
                shape: SpriteShape::Spark,
                pos: at,
                vel,
                size: 0.30,
                grow: -0.9,
                rot,
                spin: 0.0,
                color: [1.0, 0.88, 0.66, 0.9],
                age: 0.0,
                life: 0.14,
                drag: 5.0,
                fall: 2.0,
                additive: true,
            });
        }
        if k > 0.9 {
            let vel = dir * (2.0 + 2.0 * self.r()) + self.ball() * 1.5 + Vec3::Y * (2.5 + 1.5 * self.r());
            self.scrap(self.star, [1.0, 0.92, 0.7], at, vel, 0.42);
        }
        self.add(Particle {
            shape: SpriteShape::Glow,
            // High enough that the paving does not slice it off flat.
            pos: at.with_y(at.y.max(0.6)),
            vel: Vec3::ZERO,
            size: 0.7,
            grow: 3.5,
            rot: 0.0,
            spin: 0.0,
            color: [1.0, 0.92, 0.75, 0.42 * k],
            age: 0.0,
            life: 0.09,
            drag: 0.0,
            fall: 0.0,
            additive: true,
        });
        self.flash(at + Vec3::Y * 0.8, 3.0, [0.80, 0.66, 0.50].map(|c| c * k), 0.10);
    }

    pub fn bat(&mut self, at: Vec3, dir: Vec3) {
        let k = self.share();
        for _ in 0..2 + (3.0 * k) as usize {
            let vel = dir * (3.0 + 6.0 * self.r()) + self.ball() * 2.0 + Vec3::Y * 1.5;
            let rot = self.r() * 3.2;
            self.add(Particle {
                shape: SpriteShape::Spark,
                pos: at,
                vel,
                size: 0.30,
                grow: -0.9,
                rot,
                spin: 0.0,
                color: [1.0, 0.72, 0.30, 0.9],
                age: 0.0,
                life: 0.13 + 0.07 * (rot / 3.2),
                drag: 5.0,
                fall: 4.0,
                additive: true,
            });
        }
        self.flash(at, 2.5, [1.0, 0.65, 0.3].map(|c| c * k), 0.08);
    }

    /// Thrown back by something hard: sparks off it, and a little dust at its foot. `off` points away from it.
    pub fn bounce(&mut self, at: Vec3, off: Vec3) {
        for _ in 0..6 {
            let vel = off * (1.5 + 3.0 * self.r()) + self.ball() * 2.6 + Vec3::Y * (1.0 + 1.5 * self.r());
            let rot = self.r() * 3.2;
            self.add(Particle {
                shape: SpriteShape::Spark,
                pos: at,
                vel,
                size: 0.34,
                grow: -0.7,
                rot,
                spin: 0.0,
                color: [1.0, 0.80, 0.40, 1.0],
                age: 0.0,
                life: 0.16 + 0.10 * (rot / 3.2),
                drag: 3.0,
                fall: 9.0,
                additive: true,
            });
        }
        self.flash(at, 2.2, [1.0, 0.70, 0.35], 0.10);
        self.puff(v3(at.x, 0.0, at.z), 0.5, off);
    }

    /// Dust off the paving. `amount` 0 to 1.
    pub fn puff(&mut self, at: Vec3, amount: f32, along: Vec3) {
        let n = 1 + (amount * 6.0) as usize;
        for _ in 0..n {
            let mut vel = self.ball() * (0.5 + 1.1 * amount) + along * 0.25;
            vel.y = vel.y.abs() * 0.5 + 0.25;
            let (rot, r) = (self.r() * 6.0, self.r());
            self.add(Particle {
                shape: SpriteShape::Puff,
                pos: at + v3(vel.x * 0.1, 0.06, vel.z * 0.1),
                vel,
                size: 0.16 + 0.16 * amount + 0.08 * r,
                grow: 0.55 + 0.5 * amount,
                rot,
                spin: 0.6,
                color: [0.60, 0.56, 0.76, 0.16 + 0.22 * amount],
                age: 0.0,
                life: 0.32 + 0.25 * r,
                drag: 3.5,
                fall: 0.0,
                additive: false,
            });
        }
    }

    /// What has lain about too long goes to dust: grey, low and gone at once. Nobody has to look.
    pub fn crumble(&mut self, at: Vec3) {
        for _ in 0..4 {
            let mut vel = self.ball() * 0.7;
            vel.y = vel.y.abs() * 0.4 + 0.15;
            let (rot, r) = (self.r() * 6.0, self.r());
            self.add(Particle {
                shape: SpriteShape::Puff,
                pos: at + v3(vel.x * 0.2, 0.08, vel.z * 0.2),
                vel,
                size: 0.20 + 0.08 * r,
                grow: 0.45,
                rot,
                spin: 0.4,
                color: [0.36, 0.34, 0.42, 0.30],
                age: 0.0,
                life: 0.24 + 0.14 * r,
                drag: 3.5,
                fall: 0.0,
                additive: false,
            });
        }
    }

    /// Somebody the sun has caught: pale flakes that rise off them and hang in the light. `whole`: from as high as they stood.
    pub fn ash(&mut self, at: Vec3, radius: f32, whole: bool) {
        for _ in 0..if whole { 9 } else { 3 } {
            let mut vel = self.ball() * 0.8;
            vel.y = vel.y.abs() * 0.8 + 0.5;
            let out = self.ball() * radius;
            let (rot, r) = (self.r() * 6.0, self.r());
            let grey = 0.52 + 0.20 * r;
            self.add(Particle {
                shape: SpriteShape::Puff,
                pos: v3(at.x + out.x, (at.y + out.y * 1.4).max(0.08), at.z + out.z),
                vel,
                size: 0.16 + 0.14 * r,
                grow: 0.55,
                rot,
                spin: 0.8,
                color: [grey, grey * 0.96, grey * 0.94, 0.50],
                age: 0.0,
                life: 0.7 + 0.6 * r,
                drag: 1.6,
                fall: 0.0,
                additive: false,
            });
        }
    }

    pub fn sparks(&mut self, at: Vec3) {
        for _ in 0..2 {
            let vel = self.ball() * 1.8 + Vec3::Y * 1.8;
            let rot = self.r() * 3.2;
            self.add(Particle {
                shape: SpriteShape::Spark,
                pos: at,
                vel,
                size: 0.16,
                grow: -0.3,
                rot,
                spin: 0.0,
                color: [1.0, 0.75, 0.35, 0.9],
                age: 0.0,
                life: 0.16,
                drag: 2.0,
                fall: 8.0,
                additive: true,
            });
        }
    }

    /// Puffs of breath, beads of effort.
    pub fn steam(&mut self, at: Vec3, dir: Vec3) {
        let vel = dir * 1.1 + self.ball() * 0.25 + Vec3::Y * 0.4;
        let rot = self.r() * 6.0;
        self.add(Particle {
            shape: SpriteShape::Puff,
            pos: at,
            vel,
            size: 0.10,
            grow: 0.7,
            rot,
            spin: 0.5,
            color: [0.92, 0.94, 1.0, 0.35],
            age: 0.0,
            life: 0.45,
            drag: 2.5,
            fall: -0.4,
            additive: false,
        });
    }

    /// Violet light and dust spilling over the sill of a gate.
    pub fn gate(&mut self, at: Vec3, burst: bool) {
        let n = if burst { 8 } else { 1 };
        for _ in 0..n {
            let vel = v3(self.rr() * 0.8, 0.8 + 1.4 * self.r(), self.rr() * 0.8);
            let off = v3(self.rr() * 0.8, 0.05, self.rr() * 0.8);
            let r = self.r();
            self.add(Particle {
                shape: SpriteShape::Spark,
                pos: at + off,
                vel,
                size: 0.20 + 0.12 * r,
                grow: -0.2,
                rot: 1.57,
                spin: 0.0,
                color: [0.75, 0.42, 1.0, 0.8],
                age: 0.0,
                life: 0.45 + 0.3 * r,
                drag: 0.5,
                fall: -0.5,
                additive: true,
            });
        }
        if burst {
            self.puff(at, 0.9, Vec3::ZERO);
            self.shock(at, 1.6, [0.66, 0.34, 1.0, 0.8], 0.5);
        }
    }

    pub fn joy(&mut self, at: Vec3, color: [f32; 3]) {
        for _ in 0..16 {
            let vel = self.ball() * 2.4 + Vec3::Y * (3.0 + 2.0 * self.r());
            let (rot, spin, r) = (self.r() * 6.0, self.rr() * 9.0, self.r());
            let shape = if r > 0.5 { SpriteShape::Star } else { SpriteShape::Paper };
            self.add(Particle {
                shape,
                pos: at,
                vel,
                size: 0.15 + 0.1 * r,
                grow: 0.0,
                rot,
                spin,
                color: [color[0], color[1], color[2], 1.0],
                age: 0.0,
                life: 0.8 + 0.4 * r,
                drag: 1.8,
                fall: 6.0,
                additive: false,
            });
        }
    }

    /// Blossom from the trees beyond the wall, always a little of it in the air.
    fn petals(&mut self, focus: Vec3, dt: f32) {
        self.petal_wait -= dt;
        if self.petal_wait > 0.0 || dt <= 0.0 {
            return;
        }
        self.petal_wait = 0.22;
        let pos = focus + v3(self.rr() * 13.0, 4.0 + 3.0 * self.r(), self.rr() * 9.0 - 1.0);
        let (rot, spin, r) = (self.r() * 6.0, self.rr() * 2.5, self.r());
        self.add(Particle {
            shape: SpriteShape::Petal,
            pos,
            vel: v3(0.5 + 0.3 * r, -0.55, 0.25),
            size: 0.10 + 0.05 * r,
            grow: 0.0,
            rot,
            spin,
            color: [1.0, 0.55 + 0.2 * r, 0.75, 0.85],
            age: 0.0,
            life: 7.5,
            drag: 0.0,
            fall: 0.0,
            additive: false,
        });
    }

    pub fn update(&mut self, focus: Vec3, time: f32, dt: f32) {
        self.petals(focus, dt);
        self.glare = (self.glare - dt * 9.0).max(0.0);
        for p in &mut self.particles {
            p.age += dt;
            p.vel *= (-p.drag * dt).exp();
            p.vel.y -= p.fall * dt;
            if p.shape == SpriteShape::Petal {
                p.vel.x = 0.6 + 0.5 * (time * 0.9 + p.rot).sin();
            }
            p.pos += p.vel * dt;
            p.rot += p.spin * dt;
            p.size = (p.size + p.grow * dt).max(0.0);
            if p.pos.y < 0.04 {
                p.pos.y = 0.04;
                p.vel = v3(p.vel.x * 0.5, -p.vel.y * 0.35, p.vel.z * 0.5);
                p.spin *= 0.5;
            }
        }
        self.particles.retain(|p| p.age < p.life);
        for s in &mut self.scraps {
            s.age += dt;
            s.vel.y -= 11.0 * dt;
            s.vel *= (-1.1 * dt).exp();
            s.pos += s.vel * dt;
            if s.pos.y < 0.05 {
                s.pos.y = 0.05;
                s.vel = v3(s.vel.x * 0.55, -s.vel.y * 0.4, s.vel.z * 0.55);
                s.spin *= 0.45;
            }
            s.rot = (exp(s.spin * dt) * s.rot).normalize();
        }
        self.scraps.retain(|s| s.age < s.life);
        for f in &mut self.flashes {
            f.age += dt;
        }
        self.flashes.retain(|f| f.age < f.life);
        for s in &mut self.shocks {
            s.age += dt;
        }
        self.shocks.retain(|s| s.age < s.life);
    }

    pub fn draw(&self, scene: &mut Scene) {
        for p in &self.particles {
            let u = p.age / p.life;
            let mut color = p.color;
            color[3] *= if p.shape == SpriteShape::Petal { span(0.0, 0.1, u) * (1.0 - span(0.85, 1.0, u)) } else { 1.0 - u * u };
            scene.sprites.push(Sprite { shape: p.shape, pos: p.pos, size: p.size, rot: p.rot, color, additive: p.additive });
        }
        for s in &self.scraps {
            let size = s.size * (1.0 - span(0.75, 1.0, s.age / s.life));
            let mut i = Instance::new(s.mesh, Mat4::from_scale_rotation_translation(Vec3::splat(size.max(0.01)), s.rot, s.pos));
            i.tint = s.tint;
            scene.instances.push(i);
        }
        for f in &self.flashes {
            let k = 1.0 - f.age / f.life;
            scene.lights.push(PointLight { pos: f.pos, radius: f.radius, color: f.color.map(|c| c * k) });
        }
        for s in &self.shocks {
            scene.decals.push(Decal {
                shape: DecalShape::Shock,
                pos: s.pos,
                yaw: 0.0,
                size: Vec2::splat(s.radius),
                color: s.color,
                fill: (s.age / s.life).clamp(0.01, 1.0),
                dashed: false,
            });
        }
    }
}

fn with(c: [f32; 3], a: f32) -> [f32; 4] {
    [c[0], c[1], c[2], a]
}

/// The floor shape of an attack, exactly as the rules test it. Amber and solid can be jumped, magenta and dashed can be rolled
/// under, both side by side can only be avoided. `second` swaps in orange and blue.
#[allow(clippy::too_many_arguments)]
pub fn telegraph(band: Band, shape: Footprint, at: Vec2, aim: f32, fill: f32, alpha: f32, second: bool, out: &mut Vec<Decal>) {
    let (low, high) = pair(second);
    let mut put = |shape: DecalShape, pos: Vec2, size: Vec2, color: [f32; 3], dashed: bool| {
        out.push(Decal { shape, pos: flat(pos), yaw: aim, size, color: with(color, alpha), fill, dashed });
    };
    let (color, dashed) = if band == Band::High { (high, true) } else { (low, false) };
    match shape {
        Footprint::Arc { radius, half_angle } => put(DecalShape::Arc { half_angle }, at, Vec2::splat(radius), color, dashed),
        Footprint::Circle { radius } => put(DecalShape::Disc, at, Vec2::splat(radius), color, dashed),
        Footprint::Lane { length, half_width } if band == Band::All => {
            let side = Vec2::new(aim.cos(), -aim.sin()) * half_width * 0.5;
            put(DecalShape::Lane, at + side, Vec2::new(half_width * 0.5, length), low, false);
            put(DecalShape::Lane, at - side, Vec2::new(half_width * 0.5, length), high, true);
        }
        Footprint::Lane { length, half_width } => put(DecalShape::Lane, at, Vec2::new(half_width, length), color, dashed),
    }
}

/// The line around an attacker, to match its warning on the ground.
pub fn edge_of(band: Band, second: bool) -> [f32; 3] {
    match band {
        Band::Low if second => [1.0, 0.62, 0.05],
        Band::High if second => [0.20, 0.45, 1.0],
        Band::Low => [1.0, 0.60, 0.12],
        Band::High => [1.0, 0.24, 0.66],
        Band::All => [1.0, 0.84, 0.58],
    }
}

pub fn glow_of(band: Band, second: bool) -> [f32; 3] {
    match band {
        Band::Low if second => [1.0, 0.50, 0.0],
        Band::High if second => [0.02, 0.18, 1.0],
        Band::All if second => [0.75, 0.62, 0.50],
        Band::Low => [1.0, 0.45, 0.05],
        Band::High => [1.0, 0.08, 0.45],
        Band::All => [1.0, 0.25, 0.22],
    }
}

/// Half the width of the thin part of a crooked way, how long its dashes and gaps are, and half the width of the arrow at its end. No wider than
/// the outline of a lane, so that a dash is solid.
const THIN: f32 = 0.08;
const DASH: f32 = 0.50;
const GAP: f32 = 0.32;
const TIP: f32 = 0.42;

/// What is still to come of a way through these points, `gone` metres of which are behind the runner: a lane as far as the first bounce, thin dashes
/// after it, an arrow where it ends. The dashes are short solid pieces, since a dashed outline says that one can roll under it.
#[allow(clippy::too_many_arguments)]
pub fn way(points: &[Vec2], gone: f32, half_width: f32, band: Band, fill: f32, alpha: f32, second: bool, out: &mut Vec<Decal>) {
    let (low, high) = pair(second);
    let color = with(if band == Band::High { high } else { low }, alpha);
    let last = points.len().saturating_sub(2);
    let mut behind = 0.0;
    for (n, w) in points.windows(2).enumerate() {
        let long = w[0].distance(w[1]);
        let used = (gone - behind).max(0.0);
        behind += long;
        if long - used < 0.02 {
            continue;
        }
        let dir = (w[1] - w[0]) / long;
        let yaw = dir.x.atan2(dir.y);
        if n == 0 {
            telegraph(band, Footprint::Lane { length: long - used, half_width }, w[0] + dir * used, yaw, fill, alpha, second, out);
            continue;
        }
        let mut put = |shape: DecalShape, pos: Vec2, yaw: f32, size: Vec2, fill: f32| {
            out.push(Decal { shape, pos: flat(pos), yaw, size, color, fill, dashed: false });
        };
        // Dashes begin and end at the bounces, so that each corner is seen, and stay where they are as they are used up.
        let end = if n == last { (long - TIP * 2.0).max(0.0) } else { long };
        let count = ((end + GAP) / (DASH + GAP)).round().max(1.0);
        let pitch = (end + GAP) / count;
        for k in 0..count as usize {
            let from = (k as f32 * pitch).max(used);
            let to = (k + 1) as f32 * pitch - GAP;
            if to - from > 0.05 {
                put(DecalShape::Lane, w[0] + dir * from, yaw, Vec2::new(THIN, to - from), 1.0);
            }
        }
        if n == last {
            put(DecalShape::Arrow, w[1] - dir * TIP, yaw, Vec2::splat(TIP), 1.0);
        }
    }
}
