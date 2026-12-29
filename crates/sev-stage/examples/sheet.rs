//! Contact sheets of the real models in motion, driven by the real rules:
//! `cargo run -p sev-stage --example sheet [-- <sheet> ...]`
//! With no names, all of them. Each row of a sheet is one action, time running left to right. Goes to `docs/local/stage/`.
//! `crowd` and `gameplay` are full frames from the camera of the game, also at the size of a phone in the hand.

use glam::{vec2, Vec2, Vec3};
use sev_net::{Guest, Phase, Seat, View};
use sev_render::*;
use sev_sim::*;
use sev_stage::{Stage, StageOptions};
use std::f32::consts::{FRAC_PI_2, PI};
use std::path::{Path, PathBuf};

mod halves;

const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8UnormSrgb;
const COLUMNS: usize = 10;
const TILE: (u32, u32) = (230, 230);

struct Gpu {
    device: wgpu::Device,
    queue: wgpu::Queue,
    renderer: Renderer,
    size: (u32, u32),
    target: wgpu::Texture,
}

struct Picture {
    w: u32,
    h: u32,
    rgba: Vec<u8>,
}

fn target(device: &wgpu::Device, (w, h): (u32, u32)) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: None,
        size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: FORMAT,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    })
}

impl Gpu {
    fn new(library: &Library, store: MeshStore, place: Place) -> Gpu {
        let mut descriptor = wgpu::InstanceDescriptor::new_without_display_handle();
        descriptor.backends = wgpu::Backends::from_env().unwrap_or_default();
        let instance = wgpu::Instance::new(descriptor);
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            ..Default::default()
        }))
        .expect("adapter");
        let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            required_features: pick_adapter_features(&adapter),
            required_limits: pick_adapter_limits(&adapter),
            ..Default::default()
        }))
        .expect("device");
        let arena = Arena::of(place);
        let lanterns: Vec<Lantern> =
            arena.lanterns.iter().map(|l| Lantern { pos: l.pos.into(), radius: l.radius, intensity: l.intensity }).collect();
        let blockers: Vec<(Vec2, Vec2, f32)> = arena.blocks.iter().map(|b| (b.min, b.max, b.height)).collect();
        let size = (TILE.0 * 2, TILE.1 * 2);
        // The stage draws the stalls. Kept from the renderer here, so that the pictures are right even if it would draw them too.
        let mut fixed = library.clone();
        for node in fixed.arena.nodes.iter_mut().filter(|n| n.name.starts_with("stall_")) {
            node.mesh = None;
        }
        let mut renderer = Renderer::new(&device, &queue, FORMAT, store, &fixed, &lanterns, &blockers, Tier::High);
        renderer.resize(&device, size.0, size.1);
        let target = target(&device, size);
        Gpu { device, queue, renderer, size, target }
    }

    fn shoot(&mut self, scene: &Scene, size: (u32, u32)) -> Picture {
        if size != self.size {
            self.size = size;
            self.renderer.resize(&self.device, size.0, size.1);
            self.target = target(&self.device, size);
        }
        let (w, h) = size;
        let stride = (w * 4).next_multiple_of(256);
        let buffer = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: u64::from(stride * h),
            usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let mut encoder = self.device.create_command_encoder(&Default::default());
        let view = self.target.create_view(&Default::default());
        self.renderer.render(&self.device, &self.queue, &mut encoder, &view, scene);
        encoder.copy_texture_to_buffer(
            self.target.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &buffer,
                layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(stride), rows_per_image: None },
            },
            wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
        );
        self.queue.submit([encoder.finish()]);
        buffer.slice(..).map_async(wgpu::MapMode::Read, |r| r.expect("map"));
        self.device.poll(wgpu::PollType::wait_indefinitely()).expect("poll");
        let data = buffer.slice(..).get_mapped_range();
        let rgba = data.chunks(stride as usize).flat_map(|row| &row[..(w * 4) as usize]).copied().collect();
        Picture { w, h, rgba }
    }
}

impl Picture {
    fn blank(w: u32, h: u32) -> Picture {
        Picture { w, h, rgba: vec![18; (w * h * 4) as usize] }
    }
    /// Puts a picture of twice the size down at half scale.
    fn paste_half(&mut self, from: &Picture, x0: u32, y0: u32) {
        for y in 0..from.h / 2 {
            for x in 0..from.w / 2 {
                for c in 0..4 {
                    let at = |dx, dy| u32::from(from.rgba[(((y * 2 + dy) * from.w + x * 2 + dx) * 4 + c) as usize]);
                    let v = (at(0, 0) + at(1, 0) + at(0, 1) + at(1, 1)) / 4;
                    self.rgba[(((y0 + y) * self.w + x0 + x) * 4 + c) as usize] = v as u8;
                }
            }
        }
    }
    fn save(&self, path: &Path) {
        let file = std::io::BufWriter::new(std::fs::File::create(path).expect("create png"));
        let mut png = png::Encoder::new(file, self.w, self.h);
        png.set_color(png::ColorType::Rgba);
        png.set_depth(png::BitDepth::Eight);
        png.write_header().and_then(|mut w| w.write_image_data(&self.rgba)).expect("write png");
        println!("wrote {}", path.display());
    }
}

/// Who the inspection camera watches.
#[derive(Clone, Copy)]
enum Watch {
    Hero(usize),
    /// A piece and its offspring, from wherever the first one stood when the cameras started.
    Spot,
    First,
    Between,
}

/// Stages the scene and works the players' controls, tick by tick.
type Drive = Box<dyn FnMut(&mut Sim, u32) -> [PlayerInput; 2]>;

/// One row: a situation, what sets it off, and when to take the pictures.
struct Row {
    name: &'static str,
    players: u8,
    set: Box<dyn Fn(&mut Sim)>,
    /// Before every tick: change the world, give the inputs.
    drive: Drive,
    /// Time zero.
    cue: Box<dyn Fn(&Sim) -> bool>,
    from: f32,
    every: f32,
    watch: Watch,
    /// Bearing the camera looks along, how far down, how far off, how high it aims.
    cam: [f32; 4],
}

fn view_of(sim: &Sim) -> View {
    View {
        world: sim.world().clone(),
        config: *sim.config(),
        seats: vec![Seat { guest: Guest { name: "Aki".into(), crest: 0 }, ready: true, connected: true, gone: false }],
        me: 0,
        phase: Phase::Playing,
        rtt_ms: None,
        partner_left: false,
    }
}

fn act(num: u32, action: Action, mv: Vec2) -> PlayerInput {
    PlayerInput { mv, action: Some(action), action_num: num }
}

fn go(mv: Vec2) -> PlayerInput {
    PlayerInput { mv, ..Default::default() }
}

fn park(sim: &mut Sim) {
    let p = &mut sim.world_mut().pieces[0];
    p.pos = vec2(0.0, 40.0);
    p.mind = Mind::Tripped { t: 0.0, total: 99.0 };
}

/// Turns the only resident of the quiet fair into somebody else.
fn become_(sim: &mut Sim, kind: ZombieKind, parts: Parts, pos: Vec2, yaw: f32) {
    let p = &mut sim.world_mut().pieces[0];
    p.kind = kind;
    p.legs = kind;
    p.parts = parts;
    p.shape = cut::shape_of(parts);
    p.pos = pos;
    p.yaw = yaw;
    p.aim = yaw;
    p.phase = 0.3;
}

const HERO: Vec2 = Vec2::new(0.0, 1.0);
/// Where a run starts, so that the pictures are taken on open ground.
const START: Vec2 = Vec2::new(0.0, 5.5);
const SIDE: [f32; 4] = [-PI * 0.5, 0.22, 5.2, 0.95];
const GAME: [f32; 4] = [PI, 0.95, 7.5, 0.8];
const BIT: [f32; 4] = [2.3, 0.42, 2.5, 0.20];

fn hero(name: &'static str, cam: [f32; 4], from: f32, every: f32, drive: impl FnMut(&mut Sim, u32) -> PlayerInput + 'static) -> Row {
    let mut drive = drive;
    Row {
        name,
        players: 1,
        set: Box::new(|sim| {
            park(sim);
            sim.world_mut().players[0].pos = HERO;
        }),
        drive: Box::new(move |sim, n| {
            park(sim);
            if n == 30 && sim.world().players[0].vel.length() > 5.0 {
                sim.world_mut().players[0].pos = START;
            }
            [drive(sim, n), PlayerInput::default()]
        }),
        cue: Box::new(|sim| sim.world().tick >= 60),
        from,
        every,
        watch: Watch::Hero(0),
        cam,
    }
}

/// The hero runs, and at time zero acts.
fn does(name: &'static str, cam: [f32; 4], from: f32, every: f32, mv: Vec2, action: Action) -> Row {
    hero(name, cam, from, every, move |_, n| if n >= 60 { act(1, action, mv) } else { go(mv) })
}

/// A piece on its way to a hero who stands and waits.
fn walks(name: &'static str, kind: ZombieKind, parts: Parts, cam: [f32; 4], every: f32) -> Row {
    Row {
        name,
        players: 1,
        set: Box::new(move |sim| {
            become_(sim, kind, parts, vec2(0.0, -3.0), 0.0);
            sim.world_mut().players[0].pos = vec2(0.0, 7.5);
        }),
        drive: Box::new(|sim, _| {
            // Always the same distance ahead.
            let p = sim.world().pieces[0].pos;
            let s = &mut sim.world_mut().players[0];
            s.pos = p + vec2(0.0, 12.0);
            s.shield = 9.0;
            [PlayerInput::default(); 2]
        }),
        cue: Box::new(|sim| sim.world().tick >= 80),
        from: 0.0,
        every,
        watch: Watch::First,
        cam,
    }
}

/// A piece attacks a hero who takes it standing.
fn fights(name: &'static str, kind: ZombieKind, parts: Parts, dist: f32, cam: [f32; 4], every: f32) -> Row {
    Row {
        name,
        players: 1,
        set: Box::new(move |sim| {
            become_(sim, kind, parts, vec2(0.0, -2.0), 0.0);
            sim.world_mut().players[0].pos = vec2(0.0, -2.0 + dist);
        }),
        drive: Box::new(|sim, _| {
            sim.world_mut().players[0].shield = 9.0;
            [PlayerInput::default(); 2]
        }),
        cue: Box::new(|sim| sim.events().iter().any(|e| matches!(e, Event::WindUp { .. }))),
        from: 0.0,
        every,
        watch: Watch::First,
        cam,
    }
}

/// The hero cuts whatever is in front.
fn cuts(name: &'static str, kind: ZombieKind, parts: Parts, dist: f32, swing: Swing, cam: [f32; 4], [from, every]: [f32; 2]) -> Row {
    Row {
        name,
        players: 1,
        set: Box::new(move |sim| {
            become_(sim, kind, parts, vec2(0.0, 1.0 - dist - 0.5), 0.0);
            let s = &mut sim.world_mut().players[0];
            s.pos = HERO;
            s.shield = 99.0;
        }),
        drive: Box::new(move |_, n| {
            let now = if n >= 20 { act(1, Action::Slash(swing), Vec2::ZERO) } else { PlayerInput::default() };
            [now, PlayerInput::default()]
        }),
        cue: Box::new(|sim| sim.events().iter().any(|e| matches!(e, Event::Cut { .. } | Event::Bat { .. }))),
        from,
        every,
        watch: Watch::Spot,
        cam,
    }
}

const NORTH: Vec2 = Vec2::new(0.0, -1.0);
const HAND_L: Parts = Parts::PALM_L.with(Parts::FINGERS_L);
const HAND_R: Parts = Parts::PALM_R.with(Parts::FINGERS_R);
const LIMB_L: Parts = Parts::ARM_L.with(HAND_L);
const LIMB_R: Parts = Parts::ARM_R.with(HAND_R);
const UPPER: Parts = Parts::ALL.without(Parts::LEGS);

fn rows(sheet: &str) -> Vec<Row> {
    use ZombieKind::*;
    let slash = |name, swing| does(name, [PI - 0.5, 0.62, 7.2, 0.7], 0.0, 0.045, Vec2::ZERO, Action::Slash(swing));
    match sheet {
        "hero_move" => vec![
            hero("run, side", SIDE, 0.0, 0.0395, |_, _| go(NORTH)),
            hero("run, front", [0.6, 0.35, 5.6, 0.9], 0.0, 0.0395, |_, _| go(NORTH)),
            hero("idle", [0.6, 0.3, 5.2, 0.95], 0.0, 0.62, |_, _| go(Vec2::ZERO)),
            hero("turning", GAME, 0.0, 0.08, |_, n| go(vec2((n as f32 * 0.06).sin(), -(n as f32 * 0.06).cos()))),
            does("running jump", SIDE, -0.05, 0.085, NORTH, Action::Jump),
            does("roll", SIDE, -0.03, 0.072, NORTH, Action::Roll),
        ],
        "hero_cuts" => vec![
            slash("level, to the left", Swing::Left),
            slash("level, to the right", Swing::Right),
            slash("rising, to the left", Swing::UpLeft),
            slash("rising, to the right", Swing::UpRight),
            slash("falling, to the left", Swing::DownLeft),
            slash("falling, to the right", Swing::DownRight),
            does("spin", [PI - 0.5, 0.62, 7.8, 0.7], 0.0, 0.105, Vec2::ZERO, Action::Spin { clockwise: true }),
            does("running cut", [PI - 0.5, 0.62, 7.2, 0.7], -0.04, 0.045, NORTH, Action::Slash(Swing::Right)),
        ],
        "hero_cuts_front" => vec![
            does("level right, front", [0.4, 0.3, 6.6, 0.8], 0.0, 0.045, Vec2::ZERO, Action::Slash(Swing::Right)),
            does("level left, front", [0.4, 0.3, 6.6, 0.8], 0.0, 0.045, Vec2::ZERO, Action::Slash(Swing::Left)),
            does("falling right, front", [0.4, 0.3, 6.6, 0.8], 0.0, 0.045, Vec2::ZERO, Action::Slash(Swing::DownRight)),
            does("rising right, front", [0.4, 0.3, 6.6, 0.8], 0.0, 0.045, Vec2::ZERO, Action::Slash(Swing::UpRight)),
            does("spin, front", [0.4, 0.3, 7.2, 0.8], 0.0, 0.105, Vec2::ZERO, Action::Spin { clockwise: false }),
        ],
        "hero_fall" => {
            let downed = |sim: &mut Sim| {
                park(sim);
                let w = sim.world_mut();
                w.players[0].pos = vec2(-5.0, 1.0);
                w.players[1].pos = HERO;
                w.players[1].yaw = 0.4;
            };
            let fall = |name, from: f32, every, near: f32, watch| Row {
                name,
                players: 2,
                set: Box::new(downed),
                drive: Box::new(move |sim, n| {
                    park(sim);
                    if n == 60 {
                        let w = sim.world_mut();
                        w.players[1].stance = Stance::Down { t: 0.0 };
                        w.players[1].balance = 0;
                        w.players[0].pos = HERO + vec2(-near, 0.3);
                    }
                    let crawl = if near > 3.0 && n > 150 { vec2(0.4, 1.0) } else { Vec2::ZERO };
                    [PlayerInput::default(), go(crawl)]
                }),
                cue: Box::new(|sim| sim.world().tick >= 60),
                from,
                every,
                watch,
                cam: [PI + 0.4 + 0.75, 0.55, 5.4, 0.5],
            };
            vec![
                fall("falling", -0.02, 0.07, 5.0, Watch::Hero(1)),
                fall("waving, crawling", 1.1, 0.16, 5.0, Watch::Hero(1)),
                fall("rescue", 0.2, 0.20, 1.15, Watch::Between),
                hero("stumble", [0.6, 0.35, 5.6, 0.9], -0.02, 0.06, |sim, n| {
                    if n == 60 {
                        let s = &mut sim.world_mut().players[0];
                        s.stance = Stance::Stumble { t: 0.0 };
                        s.vel = vec2(1.0, 3.5);
                    }
                    PlayerInput::default()
                }),
            ]
        }
        "zombies" => vec![
            walks("shuffler", Shuffler, Parts::ALL, [2.35, 0.3, 5.0, 0.95], 0.085),
            fights("shuffler swats", Shuffler, Parts::ALL, 1.7, [2.0, 0.42, 6.0, 0.8], 0.115),
            walks("sprinter", Sprinter, Parts::ALL, [2.35, 0.3, 5.0, 0.95], 0.05),
            fights("sprinter dashes", Sprinter, Parts::ALL, 5.0, [2.0, 0.35, 5.6, 0.8], 0.235),
            {
                let mut launch = fights("sprinter launches", Sprinter, Parts::ALL, 5.0, [2.0, 0.35, 5.6, 0.8], DT);
                launch.cue = Box::new(|sim| sim.events().iter().any(|e| matches!(e, Event::Strike { .. })));
                launch.from = -2.0 * DT;
                launch
            },
            walks("boxer", Boxer, Parts::ALL, [2.35, 0.3, 5.0, 0.95], 0.07),
            fights("boxer jabs", Boxer, Parts::ALL, 1.9, [2.0, 0.42, 6.0, 0.8], 0.115),
        ],
        "cuts" => vec![
            cuts("sprinter, waist", Sprinter, Parts::ALL, 1.7, Swing::Right, [1.95, 0.35, 5.4, 0.7], [-0.04, 0.04]),
            cuts("sprinter, waist, later", Sprinter, Parts::ALL, 1.7, Swing::Right, [1.95, 0.40, 8.4, 0.5], [0.36, 0.17]),
            cuts("shuffler, shoulder", Shuffler, Parts::ALL, 1.7, Swing::UpRight, [1.95, 0.35, 5.6, 0.7], [-0.04, 0.11]),
            cuts("shuffler, shoulder, falling", Shuffler, Parts::ALL, 1.7, Swing::DownLeft, [1.95, 0.35, 5.6, 0.7], [-0.04, 0.15]),
            cuts("boxer, wrist", Boxer, LIMB_R, 1.3, Swing::Right, [1.95, 0.5, 4.4, 0.35], [-0.05, 0.10]),
            cuts("shuffler, fingers", Shuffler, HAND_L, 1.3, Swing::Left, [1.95, 0.5, 3.8, 0.3], [-0.05, 0.10]),
        ],
        "bits_walk" => vec![
            walks("shuffler torso", Shuffler, UPPER, [2.3, 0.4, 3.6, 0.42], 0.12),
            walks("sprinter torso, no arms", Sprinter, Parts::HEAD_TORSO, [2.3, 0.4, 3.6, 0.42], 0.12),
            walks("shuffler legs", Shuffler, Parts::LEGS, [2.3, 0.35, 3.4, 0.45], 0.09),
            walks("arm", Shuffler, LIMB_L, BIT, 0.08),
            walks("sleeve", Sprinter, Parts::ARM_R, BIT, 0.10),
            walks("hand", Sprinter, HAND_R, BIT, 0.12),
            walks("glove", Boxer, HAND_R, BIT, 0.09),
        ],
        "bits_rest" => vec![
            walks("palm", Shuffler, Parts::PALM_L, BIT, 0.26),
            walks("fingers", Shuffler, Parts::FINGERS_R, BIT, 0.12),
            walks("boxer arm", Boxer, LIMB_L, BIT, 0.08),
            walks("boxer torso", Boxer, UPPER, [2.3, 0.4, 3.6, 0.42], 0.12),
            walks("sprinter legs", Sprinter, Parts::LEGS, [2.3, 0.35, 3.4, 0.45], 0.07),
            walks("one arm left", Shuffler, Parts::ALL.without(LIMB_L), [2.35, 0.3, 5.0, 0.95], 0.085),
            walks("boxer, one arm", Boxer, Parts::ALL.without(LIMB_R), [2.35, 0.3, 5.0, 0.95], 0.085),
        ],
        "bits_fight" => vec![
            fights("torso swats", Shuffler, UPPER, 1.2, [2.0, 0.45, 4.4, 0.4], 0.115),
            fights("headbutt", Sprinter, Parts::HEAD_TORSO, 1.1, [2.0, 0.45, 4.4, 0.4], 0.105),
            fights("legs kick", Shuffler, Parts::LEGS, 1.3, [2.0, 0.4, 4.4, 0.45], 0.115),
            fights("arm swings", Shuffler, LIMB_L, 1.2, [2.0, 0.5, 3.6, 0.25], 0.10),
            fights("boxer arm", Boxer, LIMB_L, 1.4, [2.0, 0.5, 3.6, 0.3], 0.105),
            fights("glove", Boxer, HAND_R, 1.2, [2.0, 0.5, 3.2, 0.3], 0.105),
        ],
        "bits_spring" => vec![
            fights("sleeve trips", Shuffler, Parts::ARM_L, 0.9, [2.0, 0.5, 3.4, 0.25], 0.10),
            fights("hand grabs", Sprinter, HAND_L, 1.0, [2.0, 0.5, 2.8, 0.22], 0.10),
            fights("palm snaps", Shuffler, Parts::PALM_R, 0.6, [2.0, 0.5, 2.8, 0.22], 0.10),
            fights("fingers spring", Shuffler, Parts::FINGERS_L, 1.2, [2.0, 0.5, 2.8, 0.22], 0.10),
            fights("sprinter legs charge", Sprinter, Parts::LEGS, 3.4, [2.0, 0.4, 5.0, 0.45], 0.16),
            fights("boxer torso", Boxer, UPPER, 1.3, [2.0, 0.45, 4.4, 0.4], 0.115),
        ],
        "fair_folk" => vec![
            walks("hugger", Hugger, Parts::ALL, [2.35, 0.3, 5.2, 0.95], 0.11),
            walks("hugger, from the game", Hugger, Parts::ALL, GAME, 0.11),
            fights("hugger hugs", Hugger, Parts::ALL, 1.7, [2.0, 0.42, 6.0, 0.8], 0.12),
            walks("drummer", Drummer, Parts::ALL, [2.35, 0.3, 5.2, 0.95], 0.09),
            drumming("drummer drums", Parts::ALL, [2.35, 0.55, 6.5, 0.8]),
            fights("drummer thumps", Drummer, Parts::ALL, 1.3, [2.0, 0.42, 5.6, 0.8], 0.12),
            walks("hugger torso", Hugger, UPPER, [2.3, 0.4, 3.8, 0.42], 0.12),
            walks("hugger legs", Hugger, Parts::LEGS, [2.3, 0.35, 3.6, 0.45], 0.09),
            drumming("drummer torso drums", UPPER, [2.35, 0.45, 4.2, 0.6]),
            walks("drummer legs", Drummer, Parts::LEGS, [2.3, 0.35, 3.4, 0.45], 0.09),
        ],
        "together" => vec![
            carries("hugger carries a torso", Parts::HEAD_TORSO, Parts::LEGS.with(LIMB_L).with(LIMB_R), [2.0, 0.45, 6.5, 0.8]),
            carries("hugger carries legs", Parts::LEGS, UPPER, [2.0, 0.45, 6.5, 0.8]),
            joins("join, halves", Parts::LEGS, UPPER, [2.0, 0.42, 5.4, 0.7]),
            joins("join, from the game", Parts::LEGS, UPPER, GAME),
            joins("join, an arm", LIMB_L, Parts::ALL.without(LIMB_L), [2.0, 0.42, 5.4, 0.7]),
        ],
        _ => Vec::new(),
    }
}

/// A drummer at it, in time.
fn drumming(name: &'static str, parts: Parts, cam: [f32; 4]) -> Row {
    let mut row = walks(name, ZombieKind::Drummer, parts, cam, 0.11);
    row.drive = Box::new(|sim, n| {
        sim.world_mut().pieces[0].mind = Mind::Drum { t: n as f32 * DT };
        [PlayerInput::default(); 2]
    });
    row
}

/// A second piece of the first one's kind and origin.
fn second(sim: &mut Sim, parts: Parts, pos: Vec2) {
    let (kind, origin) = (sim.world().pieces[0].kind, sim.world().pieces[0].origin);
    // Sent in like anybody else, so that the rules keep their books on it, and then cut down to size.
    sim.spawn_zombie(kind, pos, 0.0);
    let p = sim.world_mut().pieces.last_mut().expect("just sent in");
    (p.origin, p.parts, p.shape, p.pos, p.mind) = (origin, parts, cut::shape_of(parts), pos, Mind::Roam);
}

/// A hugger walks off with one part to the other.
fn carries(name: &'static str, held: Parts, other: Parts, cam: [f32; 4]) -> Row {
    Row {
        name,
        players: 1,
        set: Box::new(move |sim| {
            become_(sim, ZombieKind::Shuffler, held, vec2(-1.0, -2.0), 0.0);
            second(sim, other, vec2(4.0, -2.0));
            sim.spawn_zombie(ZombieKind::Hugger, vec2(-2.5, -2.0), 0.0);
            sim.world_mut().players[0].pos = vec2(1.5, 1.5);
        }),
        drive: Box::new(|sim, _| {
            sim.world_mut().players[0].shield = 9.0;
            // Near enough that the parts do not set off to find each other themselves.
            sim.world_mut().players[0].pos = vec2(1.5, 1.5);
            [PlayerInput::default(); 2]
        }),
        cue: Box::new(|sim| sim.events().iter().any(|e| matches!(e, Event::Picked { .. }))),
        from: 0.0,
        every: 0.2,
        watch: Watch::First,
        cam,
    }
}

/// Two parts lie near each other, and at time zero the rules make them one.
fn joins(name: &'static str, a: Parts, b: Parts, cam: [f32; 4]) -> Row {
    Row {
        name,
        players: 1,
        set: Box::new(move |sim| {
            become_(sim, ZombieKind::Shuffler, a, vec2(0.7, -2.0), 0.3);
            second(sim, b, vec2(-0.7, -2.0));
            sim.world_mut().players[0].pos = vec2(0.0, 9.0);
        }),
        drive: Box::new(move |sim, n| {
            let w = sim.world_mut();
            w.players[0].shield = 9.0;
            for p in &mut w.pieces {
                p.mind = Mind::Recover { t: 0.0, total: 9.0 };
            }
            if n >= 60 && w.pieces.len() == 2 {
                w.pieces.truncate(1);
                let p = &mut w.pieces[0];
                (p.parts, p.shape, p.pos) = (a.with(b), cut::shape_of(a.with(b)), vec2(0.0, -2.0));
            }
            if w.pieces.len() == 1 {
                w.pieces[0].mind = Mind::Tripped { t: 0.3 + (n.saturating_sub(60)) as f32 * DT, total: 1.2 };
            }
            [PlayerInput::default(); 2]
        }),
        cue: Box::new(|sim| sim.world().tick >= 61),
        from: -DT,
        every: 0.075,
        watch: Watch::Spot,
        cam,
    }
}

const SHEETS: [&str; 12] = [
    "hero_move",
    "hero_cuts",
    "hero_cuts_front",
    "hero_fall",
    "zombies",
    "cuts",
    "bits_walk",
    "bits_rest",
    "bits_fight",
    "bits_spring",
    "fair_folk",
    "together",
];

fn inspect([yaw, tilt, dist, height]: [f32; 4], at: Vec2) -> Camera {
    let target = Vec3::new(at.x, height, at.y);
    let back = Vec3::new(-yaw.sin() * tilt.cos(), tilt.sin(), -yaw.cos() * tilt.cos());
    Camera { eye: target + back * dist, target, fov_y: 0.62 }
}

fn film(gpu: &mut Gpu, library: &Library, sheet: &str, out: &Path) {
    let rows = rows(sheet);
    let mut page = Picture::blank(TILE.0 * COLUMNS as u32, TILE.1 * rows.len() as u32);
    for (r, mut row) in rows.into_iter().enumerate() {
        println!("  row {}: {}", r + 1, row.name);
        let mut sim = Sim::new(RunConfig { players: row.players, scenario: Scenario::Quiet, aim_assist: false, ..RunConfig::default() });
        (row.set)(&mut sim);
        // Find the cue first, then play it again from the top with the cameras ready.
        let mut stage = Stage::new(library);
        let mut taken = 0;
        let mut zero = None;
        let mut spot = None;
        let mut held: Vec<(f32, Scene, Vec2)> = Vec::new();
        for n in 0..1500u32 {
            let inputs = (row.drive)(&mut sim, n);
            sim.step(&inputs);
            let view = view_of(&sim);
            let scene = stage.frame(&view, sim.events(), DT, &StageOptions { reduced_motion: true, ..Default::default() }).clone();
            let w = sim.world();
            let at = match row.watch {
                Watch::Hero(k) => w.players[k].pos,
                Watch::First => w.pieces[0].pos,
                Watch::Spot => *spot.get_or_insert(w.pieces[0].pos),
                Watch::Between => (w.players[0].pos + w.players[1].pos) * 0.5,
            };
            let now = n as f32 * DT;
            if zero.is_none() && (row.cue)(&sim) {
                zero = Some(now);
            }
            held.push((now, scene, at));
            if let Some(z) = zero {
                // The first pictures may lie before the cue.
                for (t, scene, at) in held.drain(..) {
                    while taken < COLUMNS && t + 1e-4 >= z + row.from + taken as f32 * row.every {
                        let mut scene = scene.clone();
                        scene.camera = inspect(row.cam, at);
                        scene.focus = Vec3::new(at.x, 0.0, at.y);
                        let tile = gpu.shoot(&scene, (TILE.0 * 2, TILE.1 * 2));
                        page.paste_half(&tile, taken as u32 * TILE.0, r as u32 * TILE.1);
                        taken += 1;
                    }
                }
            } else if held.len() > 30 {
                held.remove(0);
            }
            if taken >= COLUMNS {
                break;
            }
        }
        if taken < COLUMNS {
            println!("  row {} stopped after {taken} pictures", r + 1);
        }
    }
    page.save(&out.join(format!("{sheet}.png")));
}

/// Somebody who runs about and swings at what is near, as a player would.
fn play(w: &World, me: usize, n: u32) -> PlayerInput {
    let s = &w.players[me];
    let near = w.pieces.iter().min_by(|a, b| a.pos.distance_squared(s.pos).total_cmp(&b.pos.distance_squared(s.pos)));
    let round = n as f32 * 0.012 + me as f32 * 2.0;
    let to = vec2(round.sin() * 5.0, round.cos() * 3.4 - 0.5) - s.pos;
    let mv = to.clamp_length_max(1.0);
    let num = n / 40 + 1;
    let swings = [Swing::Right, Swing::Left, Swing::DownRight, Swing::UpLeft];
    match near {
        Some(p) if p.pos.distance(s.pos) < 2.7 => {
            act(num, if num.is_multiple_of(5) { Action::Spin { clockwise: true } } else { Action::Slash(swings[num as usize % 4]) }, mv)
        }
        _ => go(mv),
    }
}

/// Twice the size of a phone in the hand; saved at half.
const PHONE: (u32, u32) = (1800, 810);

impl Gpu {
    fn phone(&mut self, scene: &Scene, path: &Path) {
        let big = self.shoot(scene, PHONE);
        let mut small = Picture::blank(PHONE.0 / 2, PHONE.1 / 2);
        small.paste_half(&big, 0, 0);
        small.save(path);
    }
}

/// The worst crowds there are, at phone size: whoever is hardest to find.
fn crowd(gpu: &mut Gpu, library: &Library, out: &Path) {
    for (name, players, seed, at) in [("crowd_two", 2, 7, [4.0, 9.0, 13.0]), ("crowd_one", 1, 5, [5.0, 9.0, 13.0])] {
        let mut sim = Sim::new(RunConfig { players, scenario: Scenario::Stress, seed, ..RunConfig::default() });
        let mut stage = Stage::new(library);
        let mut taken = 0;
        for n in 0..900 {
            for s in &mut sim.world_mut().players {
                s.balance = 3;
            }
            let w = sim.world();
            sim.step(&[play(w, 0, n), if players > 1 { play(w, 1, n) } else { PlayerInput::default() }]);
            let scene = stage.frame(&view_of(&sim), sim.events(), DT, &StageOptions::default());
            if taken < at.len() && n as f32 * DT >= at[taken] {
                taken += 1;
                gpu.phone(scene, &out.join(format!("{name}_{taken}.png")));
            }
        }
    }
}

/// Films a run and keeps the pictures taken at the given seconds, side by side two to a row at phone size.
struct Reel {
    at: Vec<f32>,
    taken: Vec<Scene>,
}

impl Reel {
    fn new(at: &[f32]) -> Reel {
        Reel { at: at.to_vec(), taken: Vec::new() }
    }
    fn look(&mut self, t: f32, scene: &Scene) {
        if self.at.get(self.taken.len()).is_some_and(|at| t + 1e-3 >= *at) {
            self.taken.push(scene.clone());
        }
    }
    fn save(self, gpu: &mut Gpu, path: &Path) {
        let (w, h) = (PHONE.0 / 2, PHONE.1 / 2);
        let mut page = Picture::blank(w * 2, h * self.taken.len().div_ceil(2) as u32);
        for (i, scene) in self.taken.iter().enumerate() {
            let big = gpu.shoot(scene, PHONE);
            page.paste_half(&big, i as u32 % 2 * w, i as u32 / 2 * h);
        }
        page.save(path);
    }
}

fn has_stalls(library: &Library) -> bool {
    library.arena.nodes.iter().any(|n| n.name.starts_with("stall_"))
}

/// One stall from the cut to standing again.
fn stall_reel(gpu: &mut Gpu, library: &Library, out: &Path) {
    if !has_stalls(library) {
        println!("  no stall_ nodes in the arena yet");
    }
    for (i, spot) in Arena::fair().stalls.iter().enumerate() {
        let mut sim = Sim::new(RunConfig { scenario: Scenario::Quiet, ..RunConfig::default() });
        let mid = (spot.min + spot.max) * 0.5;
        let back = (vec2(0.0, 0.0) - mid).normalize_or_zero();
        let stand = spot.post + (spot.post - mid).normalize_or_zero() * 0.8 + back * 1.4;
        let mut stage = Stage::new(library);
        let mut reel = Reel::new(&[0.8, 1.15, 1.3, 1.4, 1.47, 1.8, 4.0, 10.7, 11.1, 11.6]);
        for k in 0..3 {
            sim.spawn_zombie(ZombieKind::Shuffler, mid + (mid - stand).normalize_or_zero() * 2.0 + vec2(0.4 * k as f32, 0.3), 0.0);
        }
        for n in 0..720 {
            let w = sim.world_mut();
            w.players[0].pos = stand;
            w.players[0].shield = 9.0;
            if n == 60 {
                w.stalls[i] = Stall::Falling { t: 0.0 };
            }
            sim.step(&[PlayerInput::default()]);
            reel.look(n as f32 * DT, stage.frame(&view_of(&sim), sim.events(), DT, &StageOptions::default()));
        }
        reel.save(gpu, &out.join(format!("{}.png", spot.id)));
    }
}

/// The camera coming down, and a night that ends in the thick of it.
fn night(gpu: &mut Gpu, library: &Library, out: &Path) {
    let mut stage = Stage::new(library);
    let sim = Sim::new(RunConfig { players: 2, scenario: Scenario::Night, ..RunConfig::default() });
    let mut reel = Reel::new(&[0.0, 0.5, 1.0, 1.5, 2.0, 2.9]);
    for n in 0..180 {
        let t = n as f32 * DT;
        let mut view = view_of(&sim);
        view.phase = Phase::Countdown(3.0 - t);
        reel.look(t, stage.frame(&view, &[], DT, &StageOptions::default()));
    }
    reel.save(gpu, &out.join("beginning.png"));

    let mut sim = Sim::new(RunConfig { players: 2, scenario: Scenario::Stress, seed: 7, ..RunConfig::default() });
    let mut stage = Stage::new(library);
    for n in 0..420 {
        for s in &mut sim.world_mut().players {
            s.balance = 3;
        }
        let w = sim.world();
        sim.step(&[play(w, 0, n), play(w, 1, n)]);
        stage.frame(&view_of(&sim), sim.events(), DT, &StageOptions::default());
    }
    sim.world_mut().over = Some(End::Bell);
    let mut view = view_of(&sim);
    view.phase = Phase::Results;
    let mut reel = Reel::new(&[0.05, 0.5, 0.9, 1.4, 2.4, 4.2]);
    for n in 0..300 {
        reel.look(n as f32 * DT, stage.frame(&view, &[], DT, &StageOptions::default()));
    }
    reel.save(gpu, &out.join("end.png"));
}

/// All four samurai: at rest, rolling and spinning, close up and at phone size.
fn seats(gpu: &mut Gpu, library: &Library, out: &Path) {
    let mut sim = Sim::new(RunConfig { players: 4, scenario: Scenario::Quiet, aim_assist: false, ..RunConfig::default() });
    let spot = |k: usize| vec2(k as f32 * 2.6 - 3.9, 3.0);
    for (k, s) in sim.world_mut().players.iter_mut().enumerate() {
        s.pos = spot(k);
        s.yaw = 0.0;
    }
    let mut stage = Stage::new(library);
    let mut taken: Vec<Scene> = Vec::new();
    // Rest from the front and from behind, then a roll and a spin.
    // Then two phones go: kneeling, and the bow when the wait is over.
    let gone = 260 + (tune::AWAY_TIME / DT) as u32;
    let shots = [59u32, 60, 126, 130, 134, 138, 214, 224, 340, gone + 45];
    for n in 0..gone + 60 {
        if n == 260 {
            sim.set_here(1, false);
            sim.set_here(3, false);
        }
        sim.world_mut().pieces.clear();
        let input = match n {
            120..180 => act(1, Action::Roll, NORTH),
            200.. => act(2, Action::Spin { clockwise: true }, Vec2::ZERO),
            _ => PlayerInput::default(),
        };
        sim.step(&[input; 4]);
        let scene = stage.frame(&view_of(&sim), sim.events(), DT, &StageOptions { reduced_motion: true, ..Default::default() });
        if shots.contains(&n) {
            let mut scene = scene.clone();
            let z = sim.world().players[0].pos.y;
            let cam = match n {
                59 => [PI + 0.25, 0.3, 11.0, 0.9],
                60 => [0.25, 0.3, 11.0, 0.9],
                61..300 => [PI, 0.8, 12.0, 0.7],
                _ => [0.5, 0.3, 11.0, 0.7],
            };
            scene.camera = inspect(cam, vec2(0.0, z));
            scene.focus = Vec3::new(0.0, 0.0, z);
            taken.push(scene);
        }
    }
    let (w, h) = (PHONE.0 / 2, PHONE.1 / 2);
    let mut page = Picture::blank(w * 2, h * taken.len().div_ceil(2) as u32);
    for (i, scene) in taken.iter().enumerate() {
        let big = gpu.shoot(scene, PHONE);
        page.paste_half(&big, i as u32 % 2 * w, i as u32 / 2 * h);
    }
    page.save(&out.join("seats.png"));
}

/// Every kind in every head and outfit, at phone size.
fn wardrobe(gpu: &mut Gpu, library: &Library, out: &Path) {
    use ZombieKind::*;
    let mut sim = Sim::new(RunConfig { scenario: Scenario::Quiet, ..RunConfig::default() });
    for (row, kind) in [Shuffler, Sprinter, Boxer, Hugger, Drummer].into_iter().enumerate() {
        for k in 0..7 {
            sim.spawn_zombie(kind, vec2(k as f32 * 1.6 - 4.8, row as f32 * 2.2 - 3.0), 0.0);
        }
    }
    sim.world_mut().pieces.remove(0);
    sim.world_mut().players[0].pos = vec2(0.0, 9.5);
    let mut stage = Stage::new(library);
    let mut view = view_of(&sim);
    for p in &mut view.world.pieces {
        p.mind = Mind::Roam;
        p.yaw = 0.0;
    }
    let mut scene = stage.frame(&view, &[], DT, &StageOptions::default()).clone();
    for _ in 0..30 {
        scene = stage.frame(&view, &[], DT, &StageOptions::default()).clone();
    }
    scene.camera = inspect([PI, 0.8, 17.0, 0.5], vec2(0.0, 1.0));
    scene.focus = Vec3::new(0.0, 0.0, 1.0);
    gpu.phone(&scene, &out.join("wardrobe.png"));
}

/// Relative luminance of one pixel, linear.
fn luma(p: &[u8]) -> f32 {
    let lin = |v: u8| (f32::from(v) / 255.0).powf(2.2);
    0.2126 * lin(p[0]) + 0.7152 * lin(p[1]) + 0.0722 * lin(p[2])
}

/// How far the waiting zombies stand out from what is behind them: the middle value over the pixels they cover.
fn contrast(with: &Picture, without: &Picture) -> (f32, usize) {
    let mut all: Vec<f32> = with
        .rgba
        .chunks_exact(4)
        .zip(without.rgba.chunks_exact(4))
        .filter(|(a, b)| a.iter().zip(*b).any(|(x, y)| x.abs_diff(*y) > 14))
        .map(|(a, b)| (luma(a) - luma(b)).abs() / luma(a).max(luma(b)).max(1e-4))
        .collect();
    all.sort_by(f32::total_cmp);
    (all.get(all.len() / 2).copied().unwrap_or(0.0), all.len())
}

/// The bathhouse from all four sides, then what its wet floor and its pool do.
fn bath(root: &Path, out: &Path) {
    let names = [
        ("zombie_shuffler", "zombie_shuffler"),
        ("zombie_sprinter", "zombie_sprinter"),
        ("zombie_boxer", "zombie_boxer"),
        ("zombie_hugger", "zombie_hugger"),
        ("samurai_a", "samurai_a"),
        ("samurai_b", "samurai_b"),
        ("arena", "bath"),
        ("props", "props"),
    ];
    let files: Vec<(&str, Vec<u8>)> =
        names.iter().map(|(k, f)| (*k, std::fs::read(root.join(format!("app/assets/models/{f}.glb"))).expect("a model"))).collect();
    let files: Vec<(&str, &[u8])> = files.iter().map(|(n, b)| (*n, b.as_slice())).collect();
    let (library, store) = load_library(&files).expect("models");
    let mut gpu = Gpu::new(&library, store, Place::Bath);
    let config =
        RunConfig { players: 2, place: Place::Bath, scenario: Scenario::Stress, seed: 3, aim_assist: false, ..RunConfig::default() };
    let mut sim = Sim::new(config);
    let mut stage = Stage::new(&library);
    let (w, h) = (PHONE.0 / 2, PHONE.1 / 2);
    let mut page = Picture::blank(w * 2, h * 9);
    let mut put = |gpu: &mut Gpu, scene: &Scene, i: u32| {
        let big = gpu.shoot(scene, PHONE);
        page.paste_half(&big, i % 2 * w, i / 2 * h);
    };
    for n in 0..1800u32 {
        for s in &mut sim.world_mut().players {
            s.balance = 3;
        }
        let world = sim.world();
        sim.step(&[play(world, 0, n), play(world, 1, n)]);
        let scene = stage.frame(&view_of(&sim), sim.events(), DT, &StageOptions::default());
        match n {
            600 => put(&mut gpu, scene, 0),
            1500 => put(&mut gpu, scene, 1),
            _ => {}
        }
    }
    // Round the walls, the camera turned each way, from near each side.
    let mut view = view_of(&sim);
    for (i, (yaw, at)) in [(PI, vec2(-9.0, 14.6)), (0.0, vec2(9.0, -14.6)), (PI * 0.5, vec2(-20.6, 1.0)), (-PI * 0.5, vec2(20.6, -1.0))]
        .into_iter()
        .enumerate()
    {
        view.world.players[0].pos = at;
        let mut scene = stage.frame(&view, &[], DT, &StageOptions::default()).clone();
        for _ in 0..30 {
            scene = stage.frame(&view, &[], DT, &StageOptions::default()).clone();
        }
        scene.camera = inspect([yaw, 0.85, 17.0, 0.8], at);
        scene.focus = Vec3::new(at.x, 0.0, at.y);
        put(&mut gpu, &scene, 2 + i as u32);
    }
    // A roll, and pieces in the water.
    let mut sim = Sim::new(RunConfig { scenario: Scenario::Quiet, place: Place::Bath, aim_assist: false, ..config });
    let mut stage = Stage::new(&library);
    sim.world_mut().players[0].pos = vec2(-6.0, 8.0);
    for n in 0..150u32 {
        sim.world_mut().pieces[0].pos = vec2(0.0, 1.0);
        sim.world_mut().pieces[0].mind = Mind::Away { t: 0.1, total: 9.0 };
        let input = if n >= 100 { act(1, Action::Roll, vec2(1.0, 0.0)) } else { PlayerInput::default() };
        sim.step(&[input]);
        let scene = stage.frame(&view_of(&sim), sim.events(), DT, &StageOptions::default());
        match n {
            90 => put(&mut gpu, scene, 6),
            140 => put(&mut gpu, scene, 7),
            _ => {}
        }
    }
    // Thick steam over every quarter, to see what shows through; then the end of the night.
    let mut view = view_of(&sim);
    view.world = {
        let mut sim = Sim::new(RunConfig { players: 2, place: Place::Bath, scenario: Scenario::Stress, seed: 5, ..RunConfig::default() });
        for n in 0..420 {
            let world = sim.world();
            sim.step(&[play(world, 0, n), play(world, 1, n)]);
        }
        sim.world().clone()
    };
    // In full steam, with attacks on the way: the quarter that is thickest at this tick, from the game's own height.
    let crowd = view.world.pieces.clone();
    for (i, ticks) in [(0u32, 60 * 39), (1, 60 * 49)] {
        view.world.score.ticks = ticks;
        let steam = sev_sim::place::steam(ticks);
        let q = (0..4).max_by(|a, b| steam[*a].total_cmp(&steam[*b])).unwrap_or(0);
        let at = [vec2(-13.0, -9.0), vec2(13.0, -9.0), vec2(13.0, 9.0), vec2(-13.0, 9.0)][q];
        println!("  steam {steam:?}");
        view.world.pieces = crowd.iter().filter(|p| p.shape == Shape::Whole).take(9).cloned().collect();
        for (n, p) in view.world.pieces.iter_mut().enumerate() {
            let a = n as f32 * 0.7;
            p.pos = at + vec2(a.sin(), a.cos()) * (2.4 + 0.25 * n as f32);
            p.yaw = a + PI;
            (p.aim, p.mind) = (p.yaw, Mind::Roam);
            if n % 3 == 0 {
                p.mind = Mind::WindUp { attack: AttackKind::Swat, t: 0.5, total: 0.9 };
            }
        }
        view.world.players[0].pos = at;
        view.world.players[1].pos = at + vec2(2.0, 1.0);
        let mut stage = Stage::new(&library);
        let mut scene = stage.frame(&view, &[], DT, &StageOptions::default()).clone();
        for _ in 0..30 {
            scene = stage.frame(&view, &[], DT, &StageOptions::default()).clone();
        }
        scene.camera = inspect([PI, 0.9, 12.0, 0.6], at);
        scene.focus = Vec3::new(at.x, 0.0, at.y);
        put(&mut gpu, &scene, 8 + i);
        let with = gpu.shoot(&scene, PHONE);
        let mut bare = View { world: view.world.clone(), seats: Vec::new(), phase: Phase::Playing, ..view };
        bare.world.pieces.retain(|p| matches!(p.mind, Mind::WindUp { .. }));
        let mut stage = Stage::new(&library);
        let mut other = stage.frame(&bare, &[], DT, &StageOptions::default()).clone();
        for _ in 0..30 {
            other = stage.frame(&bare, &[], DT, &StageOptions::default()).clone();
        }
        (other.camera, other.focus) = (scene.camera, scene.focus);
        let (c, pixels) = contrast(&with, &gpu.shoot(&other, PHONE));
        println!("  view {}: waiting zombies {:.0} % contrast, {pixels} pixels", 9 + i, c * 100.0);
    }
    // The camera turned: south, east, west, from both bridges, and from inside the steam. Seconds played choose the steam.
    let turned: [(f32, Vec2, u32, f32); 6] = [
        (0.0, vec2(1.0, -7.0), 5, 14.0),
        (PI * 0.5, vec2(-11.0, 6.5), 5, 14.0),
        (-PI * 0.5, vec2(12.0, -6.0), 25, 14.0),
        (PI * 0.75, vec2(-4.0, 1.0), 55, 14.0),
        (-PI * 0.75, vec2(4.0, -1.0), 35, 14.0),
        (-PI * 0.6, vec2(-12.0, 7.0), 55, 10.0),
    ];
    for (i, (yaw, at, seconds, far)) in turned.into_iter().enumerate() {
        view.world.score.ticks = 60 * seconds;
        view.world.pieces = crowd.iter().filter(|p| p.shape == Shape::Whole).take(14).cloned().collect();
        for (n, p) in view.world.pieces.iter_mut().enumerate() {
            let a = n as f32 * 0.9;
            p.pos = at + vec2(a.sin(), a.cos()) * (2.2 + 0.28 * n as f32);
            p.yaw = a + PI;
            (p.aim, p.mind) = (p.yaw, Mind::Roam);
            if n % 4 == 0 {
                let attack = if n % 8 == 0 { AttackKind::Swat } else { AttackKind::Headbutt };
                p.mind = Mind::WindUp { attack, t: 0.5, total: 0.9 };
            }
        }
        view.world.players[0].pos = at;
        view.world.players[1].pos = at + vec2(1.6, 1.2);
        let shot = |gpu: &mut Gpu, view: &View| {
            let mut stage = Stage::new(&library);
            // `PALETTE=1`: these six in the second palette.
            let opts = StageOptions { second_palette: std::env::var_os("PALETTE").is_some(), ..Default::default() };
            let mut scene = stage.frame(view, &[], DT, &opts).clone();
            for _ in 0..30 {
                scene = stage.frame(view, &[], DT, &opts).clone();
            }
            scene.camera = inspect([yaw, 0.85, far, 0.7], at);
            scene.focus = Vec3::new(at.x, 0.0, at.y);
            (gpu.shoot(&scene, PHONE), scene)
        };
        let (with, scene) = shot(&mut gpu, &view);
        let mut bare = View { world: view.world.clone(), seats: Vec::new(), phase: Phase::Playing, ..view };
        bare.world.pieces.retain(|p| matches!(p.mind, Mind::WindUp { .. }));
        let (without, _) = shot(&mut gpu, &bare);
        let (c, pixels) = contrast(&with, &without);
        println!("  view {}: waiting zombies {:.0} % contrast, {pixels} pixels", 13 + i, c * 100.0);
        put(&mut gpu, &scene, 12 + i as u32);
    }
    let mut stage = Stage::new(&library);
    view.world.over = Some(End::Bell);
    view.phase = Phase::Results;
    for n in 0..300 {
        let scene = stage.frame(&view, &[], DT, &StageOptions::default());
        match n {
            60 => put(&mut gpu, scene, 10),
            280 => put(&mut gpu, scene, 11),
            _ => {}
        }
    }
    page.save(&out.join("bath.png"));
}

/// Everything a picture needs for one place.
fn gpu_for(root: &Path, place: Place) -> (Library, Gpu) {
    let arena = if place == Place::Bath { "bath" } else { "arena" };
    let names = [
        "zombie_shuffler",
        "zombie_sprinter",
        "zombie_boxer",
        "zombie_hugger",
        "zombie_drummer",
        "zombie_stitcher",
        "zombie_rammer",
        "zombie_lobber",
        "samurai_a",
        "samurai_b",
        "samurai_c",
        "samurai_d",
        "arena",
        "props",
    ];
    let files: Vec<(&str, Vec<u8>)> = names
        .iter()
        .filter_map(|n| {
            let file = if *n == "arena" { arena } else { n };
            std::fs::read(root.join(format!("app/assets/models/{file}.glb"))).ok().map(|b| (*n, b))
        })
        .collect();
    let files: Vec<(&str, &[u8])> = files.iter().map(|(n, b)| (*n, b.as_slice())).collect();
    let (library, store) = load_library(&files).expect("models");
    let gpu = Gpu::new(&library, store, place);
    (library, gpu)
}

fn meshes(models: &[&Model]) -> std::collections::HashSet<MeshId> {
    models.iter().flat_map(|m| m.nodes.iter().filter_map(|n| n.mesh)).collect()
}

fn differs(a: &Picture, b: &Picture, by: u8) -> Vec<bool> {
    a.rgba.chunks_exact(4).zip(b.rgba.chunks_exact(4)).map(|(a, b)| a.iter().zip(b).any(|(x, y)| x.abs_diff(*y) > by)).collect()
}

fn middle(mut all: Vec<f32>) -> f32 {
    all.sort_by(f32::total_cmp);
    all.get(all.len() / 2).copied().unwrap_or(0.0)
}

/// Each samurai against whatever else shows within 1.5 m of it, in grey: the middle value over its own pixels, the same
/// with its sign, and how much of it can be seen.
fn samurai_contrast(gpu: &mut Gpu, library: &Library, scene: &Scene, at: &[Vec2]) -> Vec<[f32; 3]> {
    let heroes = [&library.samurai_a, &library.samurai_b, &library.samurai_c, &library.samurai_d];
    let zombies = meshes(&[
        &library.shuffler,
        &library.sprinter,
        &library.boxer,
        &library.hugger,
        &library.drummer,
        &library.stitcher,
        &library.rammer,
        &library.lobber,
    ]);
    let dark = |scene: &Scene, k: usize| {
        let own = meshes(&[heroes[k]]);
        let mut scene = scene.clone();
        for i in scene.instances.iter_mut().filter(|i| own.contains(&i.mesh)) {
            (i.tint, i.glow, i.flash) = ([0.0; 3], [0.0; 3], 0.0);
        }
        scene
    };
    let full = gpu.shoot(scene, PHONE);
    let masks: Vec<Vec<bool>> = (0..at.len()).map(|k| differs(&full, &gpu.shoot(&dark(scene, k), PHONE), 30)).collect();
    let mut alone = scene.clone();
    alone.instances.retain(|i| !zombies.contains(&i.mesh));
    let bare = gpu.shoot(&alone, PHONE);
    let view_proj = scene.camera.view_proj(PHONE.0 as f32 / PHONE.1 as f32);
    (0..at.len())
        .map(|k| {
            let whole = differs(&bare, &gpu.shoot(&dark(&alone, k), PHONE), 30).iter().filter(|m| **m).count();
            let round: Vec<Vec2> = (0..24)
                .map(|n| {
                    let a = n as f32 / 24.0 * std::f32::consts::TAU;
                    let p = view_proj.project_point3(Vec3::new(at[k].x + 1.5 * a.cos(), 0.6, at[k].y + 1.5 * a.sin()));
                    vec2((p.x * 0.5 + 0.5) * PHONE.0 as f32, (0.5 - p.y * 0.5) * PHONE.1 as f32)
                })
                .collect();
            let inside = |q: Vec2| {
                let turns: Vec<f32> = (0..24).map(|n| (round[(n + 1) % 24] - round[n]).perp_dot(q - round[n])).collect();
                turns.iter().all(|t| *t >= 0.0) || turns.iter().all(|t| *t <= 0.0)
            };
            let mut own = Vec::new();
            let mut beside = Vec::new();
            for (n, px) in full.rgba.chunks_exact(4).enumerate() {
                if masks[k][n] {
                    own.push(luma(px));
                } else if !masks.iter().any(|m| m[n]) && inside(vec2((n % PHONE.0 as usize) as f32, (n / PHONE.0 as usize) as f32)) {
                    beside.push(luma(px));
                }
            }
            let share = own.len() as f32 / whole.max(1) as f32;
            let near = middle(beside);
            let against = |l: f32| (l - near) / l.max(near).max(1e-4);
            let signed = against(middle(own.clone()));
            [middle(own.into_iter().map(|l| against(l).abs()).collect()), signed, share]
        })
        .collect()
}

/// Four samurai in the thick of it, both places: the busiest moment in colour and in grey at phone size, and how well each
/// samurai stands out in the six busiest.
fn crowd_grey(root: &Path, out: &Path) {
    let (w, h) = (PHONE.0 * 2 / 3, PHONE.1 * 2 / 3);
    let mut page = Picture::blank(w, h * 4);
    for (row, (place, mid)) in [(Place::Fair, vec2(0.0, 5.5)), (Place::Bath, vec2(0.0, 10.0))].into_iter().enumerate() {
        let (library, mut gpu) = gpu_for(root, place);
        let spots = [vec2(-1.6, -0.9), vec2(1.6, -0.9), vec2(-1.6, 1.2), vec2(1.6, 1.2)].map(|o| mid + o);
        let mut sim = Sim::new(RunConfig { players: 4, place, scenario: Scenario::Stress, seed: 7, ..RunConfig::default() });
        let mut stage = Stage::new(&library);
        let opts = StageOptions { second_palette: std::env::var_os("PALETTE").is_some(), ..Default::default() };
        let mut busy: Vec<(usize, u32, Scene)> = Vec::new();
        for n in 0..1800u32 {
            for (s, at) in sim.world_mut().players.iter_mut().zip(spots) {
                (s.balance, s.pos, s.vel) = (3, at, Vec2::ZERO);
            }
            let inputs: [PlayerInput; 4] = std::array::from_fn(|k| play(sim.world(), k, n));
            sim.step(&inputs);
            let scene = stage.frame(&view_of(&sim), sim.events(), DT, &opts);
            let near = sim.world().pieces.iter().filter(|p| spots.iter().any(|s| s.distance(p.pos) < 1.5)).count();
            if n < 300 {
                continue;
            }
            match busy.iter_mut().find(|b| n - b.1 < 60) {
                Some(b) if near > b.0 => *b = (near, n, scene.clone()),
                Some(_) => {}
                None => busy.push((near, n, scene.clone())),
            }
        }
        busy.sort_by_key(|b| std::cmp::Reverse(b.0));
        busy.truncate(6);
        // Whoever has been darkened must still show against the floor.
        let zombies = meshes(&[
            &library.shuffler,
            &library.sprinter,
            &library.boxer,
            &library.hugger,
            &library.drummer,
            &library.stitcher,
            &library.rammer,
            &library.lobber,
        ]);
        let mut darkened = 1.0f32;
        for (_, _, scene) in &busy {
            let hushed = |i: &Instance| {
                let at = vec2(i.transform.w_axis.x, i.transform.w_axis.z);
                zombies.contains(&i.mesh) && i.outline[3] == 0.0 && spots.iter().any(|s| s.distance(at) < 1.5)
            };
            let mut bare = scene.clone();
            bare.instances.retain(|i| !hushed(i));
            darkened = darkened.min(contrast(&gpu.shoot(scene, PHONE), &gpu.shoot(&bare, PHONE)).0);
        }
        println!("  {place:?}: darkened zombies against what is behind them, worst frame {:.0} %", darkened * 100.0);
        let mut worst = [1.0f32; 4];
        for (i, (near, tick, scene)) in busy.iter().enumerate() {
            let all = samurai_contrast(&mut gpu, &library, scene, &spots);
            for (k, [c, signed, share]) in all.iter().enumerate() {
                worst[k] = worst[k].min(*c);
                if i == 0 {
                    println!(
                        "  {place:?} tick {tick}, {near} pieces near, seat {k}: {:.0} % ({:+.0} % signed), {:.0} % seen",
                        c * 100.0,
                        signed * 100.0,
                        share * 100.0
                    );
                }
            }
        }
        println!("  {place:?}, worst of the six busiest, by seat: {:?}", worst.map(|c| (c * 100.0).round()));
        let shot = gpu.shoot(&busy[0].2, (w * 2, h * 2));
        page.paste_half(&shot, 0, row as u32 * 2 * h);
        let mut grey = shot;
        for px in grey.rgba.chunks_exact_mut(4) {
            let l = (luma(px).powf(1.0 / 2.2) * 255.0).round() as u8;
            px[..3].fill(l);
        }
        page.paste_half(&grey, 0, (row as u32 * 2 + 1) * h);
    }
    page.save(out);
}

/// The four helmets from the camera of the game: facing it, away, and to either side.
fn crest(root: &Path, out: &Path) {
    let (library, mut gpu) = gpu_for(root, Place::Fair);
    let (w, h) = (PHONE.0 / 2, PHONE.1 / 2);
    let mut page = Picture::blank(w * 2, h * 2);
    let mid = vec2(0.0, 5.5);
    for (i, yaw) in [0.0, PI, PI * 0.5, -PI * 0.5].into_iter().enumerate() {
        let mut sim = Sim::new(RunConfig { players: 4, scenario: Scenario::Quiet, aim_assist: false, ..RunConfig::default() });
        sim.world_mut().pieces.clear();
        for (k, s) in sim.world_mut().players.iter_mut().enumerate() {
            (s.pos, s.yaw) = (mid + vec2(k as f32 * 2.4 - 3.6, 0.0), yaw);
        }
        let mut stage = Stage::new(&library);
        let view = view_of(&sim);
        let mut scene = Scene::default();
        for _ in 0..60 {
            scene = stage.frame(&view, &[], DT, &StageOptions { reduced_motion: true, ..Default::default() }).clone();
        }
        scene.camera = inspect([PI, 0.95, 10.0, 0.9], mid);
        scene.focus = Vec3::new(mid.x, 0.0, mid.y);
        let big = gpu.shoot(&scene, PHONE);
        page.paste_half(&big, i as u32 % 2 * w, i as u32 / 2 * h);
    }
    page.save(out);
}

/// Boxers and huggers as black shapes from the camera of the game, at phone size: from behind and from the side, whole
/// above and torsos below.
fn shapes(root: &Path, out: &Path) {
    use ZombieKind::*;
    let (library, mut gpu) = gpu_for(root, Place::Fair);
    let zombies = meshes(&[&library.boxer, &library.hugger]);
    let (w, h) = (PHONE.0 / 2, PHONE.1 / 2);
    let mut page = Picture::blank(w * 2, h * 4);
    let mid = vec2(0.0, 9.0);
    for (i, (kind, parts, side)) in [Parts::ALL, Parts::ALL.without(Parts::LEGS)]
        .into_iter()
        .flat_map(|parts| [false, true].into_iter().flat_map(move |side| [Boxer, Hugger].into_iter().map(move |k| (k, parts, side))))
        .enumerate()
    {
        let mut sim = Sim::new(RunConfig { scenario: Scenario::Quiet, ..RunConfig::default() });
        for n in 0..6 {
            sim.spawn_zombie(kind, mid + vec2(n as f32 % 3.0 * 3.0 - 3.0, (n / 3) as f32 * 3.0 - 1.5), 0.0);
        }
        sim.world_mut().pieces.remove(0);
        sim.world_mut().players[0].pos = mid + vec2(0.0, 6.0);
        let mut stage = Stage::new(&library);
        let mut view = view_of(&sim);
        // The camera of the game, moved over to look at them.
        let cam = stage.frame(&view, &[], DT, &StageOptions::default()).camera;
        let back = cam.eye - cam.target;
        let yaw = (-back.x).atan2(-back.z) + if side { PI * 0.5 } else { 0.0 };
        for p in &mut view.world.pieces {
            (p.mind, p.yaw, p.aim, p.parts, p.shape) = (Mind::Roam, yaw, yaw, parts, cut::shape_of(parts));
        }
        let way = vec2(yaw.sin(), yaw.cos()) * DT * 0.9;
        let mut scene = Scene::default();
        for _ in 0..70 {
            for p in &mut view.world.pieces {
                p.pos += way;
                p.vel = way / DT;
            }
            scene = stage.frame(&view, &[], DT, &StageOptions::default()).clone();
        }
        let centre = view.world.pieces.iter().fold(Vec2::ZERO, |a, p| a + p.pos) / view.world.pieces.len() as f32;
        scene.camera.target = Vec3::new(centre.x, 0.6, centre.y);
        scene.camera.eye = scene.camera.target + back;
        scene.focus = scene.camera.target;
        scene.instances.retain(|i| zombies.contains(&i.mesh));
        scene.decals.clear();
        scene.sprites.clear();
        scene.trails.clear();
        for i in &mut scene.instances {
            i.outline = [0.0; 4];
            i.casts_shadow = false;
        }
        let mut empty = scene.clone();
        empty.instances.clear();
        let seen = differs(&gpu.shoot(&scene, PHONE), &gpu.shoot(&empty, PHONE), 14);
        let mut black = Picture::blank(PHONE.0, PHONE.1);
        for (px, seen) in black.rgba.chunks_exact_mut(4).zip(seen) {
            px.copy_from_slice(if seen { &[0, 0, 0, 255] } else { &[232, 232, 232, 255] });
        }
        page.paste_half(&black, i as u32 % 2 * w, i as u32 / 2 * h);
    }
    page.save(out);
}

/// Who can attack? Dozers in full steam beside two who are winding up, by night and towards dawn, and the start they
/// wake with when the steam has gone.
fn waiting(root: &Path, out: &Path) {
    let (library, mut gpu) = gpu_for(root, Place::Bath);
    let mut sim = Sim::new(RunConfig { players: 2, place: Place::Bath, scenario: Scenario::Stress, seed: 5, ..RunConfig::default() });
    for n in 0..420 {
        let world = sim.world();
        sim.step(&[play(world, 0, n), play(world, 1, n)]);
    }
    let mut view = view_of(&sim);
    let ticks = 60 * 39;
    view.world.score.ticks = ticks;
    let steam = sev_sim::place::steam(ticks);
    let q = (0..4).max_by(|a, b| steam[*a].total_cmp(&steam[*b])).unwrap_or(0);
    let side = [vec2(-1.0, -1.0), vec2(1.0, -1.0), vec2(1.0, 1.0), vec2(-1.0, 1.0)][q];
    // At the edge of its quarter, so that the border is in the picture.
    let at = side * vec2(1.5, 11.0);
    view.world.pieces.retain(|p| p.shape == Shape::Whole);
    view.world.pieces.truncate(12);
    for (n, p) in view.world.pieces.iter_mut().enumerate() {
        let a = n as f32 * 0.55;
        p.pos = at + vec2(side.x * (1.0 + (n % 4) as f32 * 2.3), (n / 4) as f32 * 2.2 - 2.2 + (n % 3) as f32 * 0.4);
        p.yaw = a;
        (p.aim, p.mind, p.vel) = (p.yaw, Mind::Roam, Vec2::ZERO);
    }
    view.world.players[0].pos = at - side * vec2(2.0, 0.0);
    view.world.players[1].pos = view.world.players[0].pos + vec2(0.0, 1.8);
    for (n, p) in view.world.pieces.iter_mut().take(2).enumerate() {
        p.pos = view.world.players[0].pos + vec2(side.x * 1.6, n as f32 * 2.4 - 1.0);
        p.mind = Mind::WindUp { attack: AttackKind::Swat, t: 0.5, total: 0.9 };
    }
    let (w, h) = (PHONE.0 / 2, PHONE.1 / 2);
    let mut page = Picture::blank(w * 2, h * 2);
    let mut stage = Stage::new(&library);
    let mut scene = Scene::default();
    for _ in 0..90 {
        scene = stage.frame(&view, &[], DT, &StageOptions::default()).clone();
    }
    let camera = inspect([if side.x < 0.0 { PI * 0.9 } else { PI * 1.1 }, 1.0, 19.0, 0.6], at);
    let mut put = |gpu: &mut Gpu, scene: &Scene, i: u32, dawn: f32| {
        let mut scene = scene.clone();
        (scene.camera, scene.focus, scene.post.dawn) = (camera, Vec3::new(at.x, 0.0, at.y), dawn);
        let big = gpu.shoot(&scene, PHONE);
        page.paste_half(&big, i % 2 * w, i / 2 * h);
    };
    put(&mut gpu, &scene, 0, 0.0);
    put(&mut gpu, &scene, 1, 0.9);
    // The steam goes: the next quarter has it.
    view.world.score.ticks = ticks + 60 * 10;
    for n in 0..60 {
        scene = stage.frame(&view, &[], DT, &StageOptions::default()).clone();
        if n == 11 {
            put(&mut gpu, &scene, 2, 0.0);
        }
    }
    put(&mut gpu, &scene, 3, 0.0);
    page.save(out);
}

/// Full frames from the camera of the game.
fn gameplay(gpu: &mut Gpu, library: &Library, out: &Path) {
    let shots: [(&str, Scenario, u8, u32); 4] = [
        ("quiet", Scenario::Run, 1, 60 * 12),
        ("crowded", Scenario::Run, 2, 60 * 75),
        ("stress", Scenario::Stress, 2, 60 * 6),
        ("menu", Scenario::Quiet, 1, 60 * 9),
    ];
    for (name, scenario, players, ticks) in shots {
        let mut sim = Sim::new(RunConfig { players, scenario, seed: 7, ..RunConfig::default() });
        let mut stage = Stage::new(library);
        let opts = StageOptions { menu: name == "menu", ..Default::default() };
        let mut best: Option<Scene> = None;
        for n in 0..ticks {
            for s in &mut sim.world_mut().players {
                s.balance = 3;
            }
            let w = sim.world();
            let inputs = [play(w, 0, n), if players > 1 { play(w, 1, n) } else { PlayerInput::default() }];
            sim.step(&inputs);
            let view = view_of(&sim);
            let scene = stage.frame(&view, sim.events(), DT, &opts);
            // The last moment in which a blade is going through somebody.
            let cut = sim.events().iter().any(|e| matches!(e, Event::Cut { player: 0, .. }));
            if n > ticks * 2 / 3 && (cut || (best.is_none() && n + 1 == ticks)) {
                best = Some(scene.clone());
            }
        }
        let scene = best.unwrap_or_else(|| stage.scene().clone());
        println!("  {name}: {} instances, {} decals, {} sprites", scene.instances.len(), scene.decals.len(), scene.sprites.len());
        gpu.shoot(&scene, (2400, 1080)).save(&out.join(format!("{name}.png")));
    }
}

/// A piece like the quiet fair's only one, but of these parts, standing there and up to that.
fn put(view: &mut View, kind: ZombieKind, parts: Parts, at: Vec2, yaw: f32, mind: Mind) {
    let mut p = view.world.pieces[0].clone();
    p.id = 100 + view.world.pieces.len() as u32;
    p.origin = p.id;
    p.phase = (p.id as f32 * 0.37).fract();
    (p.kind, p.parts, p.shape, p.pos, p.yaw, p.aim, p.mind) = (kind, parts, cut::shape_of(parts), at, yaw, yaw, mind);
    p.legs = kind;
    view.world.pieces.push(p);
}

/// Somebody on a crooked way, with `run` metres of it behind them or still winding up.
fn crooked(view: &mut View, parts: Parts, from: Vec2, aim: f32, run: Option<f32>) {
    let (attack, times) = if parts == Parts::LEGS { (AttackKind::LegCharge, tune::CROOKED_CHARGE) } else { (AttackKind::Hop, tune::HOP) };
    put(view, ZombieKind::Sprinter, parts, from, aim, Mind::WindUp { attack, t: times.wind * 0.7, total: times.wind });
    let way = charge_path(view.world.ground(), from, aim, times.travel, cut::radius_of(cut::shape_of(parts)));
    let p = view.world.pieces.last_mut().expect("just put there");
    (p.timer, p.timer2) = (from.x, from.y);
    if let Some(run) = run {
        (p.pos, p.yaw) = way.at(run);
        p.mind = Mind::Strike { attack, t: run / times.travel * times.active, total: times.active };
    }
}

/// What only the Try-out has, as large as a phone draws it: loose legs in every state, crooked ways, one of each run by the rules, and the
/// fullest moment of a run.
fn tryout(gpu: &mut Gpu, library: &Library, out: &Path) {
    use ZombieKind::{Shuffler, Sprinter};
    let full = (2400, 1080);
    let empty = |hero: Vec2| {
        let sim = Sim::new(RunConfig { scenario: Scenario::Quiet, ..RunConfig::default() });
        let mut view = view_of(&sim);
        view.config.scenario = Scenario::Tryout;
        view.world.players[0] = Samurai::at(hero);
        view.world.pieces[0].pos = vec2(0.0, 40.0);
        view
    };
    // Held still but for the clock, until every blend is over.
    let still = |view: &mut View, second_palette: bool| {
        let mut stage = Stage::new(library);
        for _ in 0..75 {
            view.world.tick += 1;
            stage.frame(view, &[], DT, &StageOptions { second_palette, ..Default::default() });
        }
        stage.scene().clone()
    };

    let (left, right) = (Parts::LEG_L, Parts::LEG_R);
    let trip = Mind::WindUp { attack: AttackKind::Trip, t: 0.5, total: tune::LEG_TRIP.wind };
    let fell = Mind::Tripped { t: 0.8, total: 1.2 };
    let lies = Mind::Recover { t: 1.0, total: tune::HOP.recover };
    let mut view = empty(vec2(0.0, 1.0));
    for (kind, parts, x, z, yaw, mind) in [
        (Shuffler, left, -4.6, -1.6, 0.5, Mind::Roam),
        (Shuffler, right, -3.2, -1.6, 0.2, Mind::Roam),
        (Shuffler, left, -1.8, -1.6, 0.0, trip),
        (Shuffler, right, -4.0, 1.0, 0.4, fell),
        (Sprinter, left, 1.2, -1.6, -0.2, Mind::Roam),
        (Sprinter, right, 2.6, -1.6, -0.3, Mind::Roam),
        (Sprinter, left, 4.2, 1.2, -0.8, lies),
        (Shuffler, LIMB_R, -2.0, 1.6, 0.6, Mind::Roam),
        (Sprinter, LIMB_R, 2.2, 2.0, -0.6, Mind::Roam),
        (Shuffler, Parts::LEGS, -3.0, -4.6, 0.2, Mind::Roam),
        (Shuffler, Parts::ALL, -5.2, -4.4, 0.3, Mind::Roam),
        (Sprinter, Parts::ALL, 4.6, -4.6, -0.4, Mind::Roam),
    ] {
        put(&mut view, kind, parts, vec2(x, z), yaw, mind);
    }
    // One getting ready and one in the air, each on its line.
    crooked(&mut view, right, vec2(4.2, -1.6), 2.6, None);
    crooked(&mut view, left, vec2(-1.0, -4.2), 1.2, Some(2.0));
    gpu.shoot(&still(&mut view, false), full).save(&out.join("legs.png"));

    // All after a samurai with the pond's fence behind it.
    for lines in 2..=4 {
        let mut view = empty(vec2(3.8, -2.5));
        type Way = (Parts, [f32; 2], f32, Option<f32>);
        let ways: [Way; 4] = [
            (Parts::LEGS, [-2.3, 1.0], 2.09, None),
            (right, [5.0, -5.0], 0.79, None),
            (Parts::LEGS, [0.4, -3.4], 1.31, Some(2.0)),
            (Parts::LEGS, [4.7, 0.9], -2.88, None),
        ];
        for (parts, from, aim, run) in &ways[..lines] {
            crooked(&mut view, *parts, Vec2::from(*from), *aim, *run);
        }
        put(&mut view, Shuffler, Parts::ALL, vec2(1.6, -5.4), 0.9, Mind::Roam);
        gpu.shoot(&still(&mut view, false), full).save(&out.join(format!("lines_{lines}.png")));
        if lines == 3 {
            gpu.shoot(&still(&mut view, true), full).save(&out.join("lines_3_second_palette.png"));
        }
    }

    // The headbutt of a whole one without arms, posed: from the wind-up to its end, as near as its body gets.
    let (attack, times) = (AttackKind::Headbutt, tune::HEADBUTT);
    let armless = Parts::HEAD_TORSO.with(Parts::LEGS);
    let mut film = Vec::new();
    for (mind, gone) in [
        (Mind::Roam, 0.0),
        (Mind::WindUp { attack, t: times.wind * 0.35, total: times.wind }, 0.0),
        (Mind::WindUp { attack, t: times.wind * 0.8, total: times.wind }, 0.0),
        (Mind::Strike { attack, t: times.active * 0.3, total: times.active }, 0.35),
        (Mind::Strike { attack, t: times.active * 0.9, total: times.active }, 0.55),
        (Mind::Recover { t: times.recover * 0.45, total: times.recover }, 0.55),
    ] {
        let mut view = empty(vec2(1.0, 0.0));
        for (from, aim) in [(vec2(-0.3, 0.0), FRAC_PI_2), (vec2(-3.4, -1.6), 0.4), (vec2(4.0, 0.6), -2.6)] {
            put(&mut view, Shuffler, armless, from, aim, mind);
        }
        let mut stage = Stage::new(library);
        // Through the strike first: getting over it has to know from what.
        let last = view.clone();
        for p in view.world.pieces.iter_mut().skip(1) {
            p.mind = Mind::Strike { attack, t: 0.0, total: times.active };
        }
        stage.frame(&view, &[], DT, &StageOptions::default());
        view = last;
        for _ in 0..75 {
            view.world.tick += 1;
            stage.frame(&view, &[], DT, &StageOptions::default());
        }
        for p in view.world.pieces.iter_mut().skip(1) {
            p.pos += vec2(p.aim.sin(), p.aim.cos()) * gone;
        }
        for _ in 0..40 {
            view.world.tick += 1;
            stage.frame(&view, &[], DT, &StageOptions::default());
        }
        film.push(stage.scene().clone());
    }
    gpu.shoot(&film[2], full).save(&out.join("headbutt_wind.png"));
    gpu.shoot(&film[4], full).save(&out.join("headbutt_hit.png"));
    Reel { at: Vec::new(), taken: film }.save(gpu, &out.join("headbutt.png"));

    // Run by the rules, from the wind-up on, for a samurai who stands and takes it.
    for (name, kind, parts, from, times) in [
        ("run_pair", Sprinter, Parts::LEGS, vec2(-1.6, -1.2), [0.6, 1.0, 1.3, 1.7, 1.95, 2.3]),
        ("run_leg", Sprinter, right, vec2(1.6, -4.4), [0.3, 0.8, 1.05, 1.3, 1.7, 3.2]),
        ("run_trip", Shuffler, left, vec2(2.0, -2.0), [0.3, 0.55, 0.63, 0.70, 0.95, 1.4]),
        ("run_headbutt", Shuffler, armless, vec2(0.8, -1.6), [0.2, 0.5, 0.66, 0.72, 0.95, 1.35]),
    ] {
        let mut sim = Sim::new(RunConfig { scenario: Scenario::Tryout, seed: 4, ..RunConfig::default() });
        let id = sim.spawn_zombie(kind, from, 0.0);
        let mut stage = Stage::new(library);
        let mut reel = Reel::new(&times);
        let mut zero = None;
        for n in 0..900 {
            let w = sim.world_mut();
            w.players[0] = Samurai::at(vec2(3.8, -2.5));
            w.players[0].shield = 9.0;
            for p in &mut w.pieces {
                if p.id != id {
                    (p.pos, p.mind) = (vec2(0.0, 40.0), Mind::Tripped { t: 0.0, total: 99.0 });
                } else if n == 0 {
                    (p.parts, p.shape) = (parts, cut::shape_of(parts));
                }
            }
            sim.step(&[PlayerInput::default()]);
            let scene = stage.frame(&view_of(&sim), sim.events(), DT, &StageOptions::default());
            if sim.events().iter().any(|e| matches!(e, Event::WindUp { piece, .. } if *piece == id)) {
                zero.get_or_insert(n);
            }
            if let Some(z) = zero {
                reel.look((n - z) as f32 * DT, scene);
            }
        }
        println!("  {name}: {} pictures", reel.taken.len());
        if let (Shuffler, Some(hit)) = (kind, reel.taken.get(3)) {
            gpu.shoot(hit, full).save(&out.join(format!("{name}_hit.png")));
        }
        reel.save(gpu, &out.join(format!("{name}.png")));
    }

    // The fullest moment there is in three minutes, by what a player has to keep in mind.
    let mut fullest: Option<(f32, u32, Scene)> = None;
    for seed in 1..=3 {
        let mut sim = Sim::new(RunConfig { scenario: Scenario::Tryout, seed, ..RunConfig::default() });
        let mut stage = Stage::new(library);
        for n in 0..180 * TICK_HZ {
            for s in &mut sim.world_mut().players {
                s.balance = 3;
            }
            let input = play(sim.world(), 0, n);
            sim.step(&[input]);
            let scene = stage.frame(&view_of(&sim), sim.events(), DT, &StageOptions::default());
            let w = sim.world();
            let near = |p: &&Piece| p.pos.distance(w.players[0].pos) < 6.5;
            let score: f32 = w
                .pieces
                .iter()
                .filter(near)
                .map(|p| 1.0 + if charge_of(p, w.ground()).is_some() { 8.0 } else { 0.0 } + if p.shape == Shape::Leg { 1.5 } else { 0.0 })
                .sum();
            if n > 20 * TICK_HZ && fullest.as_ref().is_none_or(|f| score > f.0) {
                fullest = Some((score, n / TICK_HZ, scene.clone()));
            }
        }
    }
    if let Some((score, at, scene)) = fullest {
        println!("  busy: {score} after {at} s, {} instances", scene.instances.len());
        gpu.shoot(&scene, full).save(&out.join("busy.png"));
    }
}

/// A window of a picture round a point of the scene.
fn window(big: &Picture, scene: &Scene, at: Vec3, (w, h): (u32, u32)) -> Picture {
    let clip = scene.camera.view_proj(big.w as f32 / big.h as f32) * at.extend(1.0);
    let x = (clip.x / clip.w * 0.5 + 0.5) * big.w as f32 - w as f32 * 0.5;
    let y = (0.5 - clip.y / clip.w * 0.5) * big.h as f32 - h as f32 * 0.5;
    let (x, y) = ((x.max(0.0) as u32).min(big.w - w), (y.max(0.0) as u32).min(big.h - h));
    let row = |r: u32| {
        let from = (((y + r) * big.w + x) * 4) as usize;
        &big.rgba[from..from + (w * 4) as usize]
    };
    Picture { w, h, rgba: (0..h).flat_map(row).copied().collect() }
}

/// Pictures side by side, so many to a row.
fn side_by_side(all: &[Picture], columns: usize) -> Picture {
    let (w, h) = (all[0].w, all[0].h);
    let mut page = Picture::blank((w + 6) * columns.min(all.len()) as u32, (h + 6) * all.len().div_ceil(columns) as u32);
    for (i, one) in all.iter().enumerate() {
        let (x0, y0) = ((w + 6) * (i % columns) as u32, (h + 6) * (i / columns) as u32);
        for y in 0..h {
            let (to, from) = ((((y0 + y) * page.w + x0) * 4) as usize, (y * w * 4) as usize);
            page.rgba[to..to + (w * 4) as usize].copy_from_slice(&one.rgba[from..from + (w * 4) as usize]);
        }
    }
    page
}

/// Into somebody at a run, in a roll, and into a crowd that hardly lets anybody through: by the rules, as a phone shows it, from the bump on.
fn bumps(gpu: &mut Gpu, library: &Library, out: &Path) {
    let still = Mind::Recover { t: 0.0, total: 9.0 };
    let crowd = [(1.5, 0.4), (1.5, -0.5), (2.2, 0.0), (2.4, 0.9), (2.4, -0.9), (3.1, 0.4), (3.1, -0.5)];
    let (one, met) = ([(2.0, 0.15)], [(2.6, 0.1)]);
    for (name, rolls, there) in [("bump", false, &one[..]), ("shouldering", true, &met), ("squeeze", false, &crowd)] {
        let mut sim = Sim::new(RunConfig { players: 1, scenario: Scenario::Quiet, aim_assist: false, ..RunConfig::default() });
        let at = vec2(-2.0, 3.0);
        sim.world_mut().players[0].pos = at;
        sim.world_mut().players[0].yaw = PI * 0.5;
        sim.world_mut().pieces.clear();
        for (k, (x, y)) in there.iter().enumerate() {
            let kind = [ZombieKind::Shuffler, ZombieKind::Sprinter, ZombieKind::Shuffler, ZombieKind::Rammer][k % 4];
            let id = sim.spawn_zombie(kind, at + vec2(*x, *y), -PI * 0.5);
            let p = sim.world_mut().pieces.iter_mut().find(|p| p.id == id).expect("just come");
            // They do nothing but stand there: of a blow that begins, more is seen than of a bump.
            (p.phase, p.yaw, p.aim, p.vel, p.mind) = (0.37 * k as f32 % 1.0, -PI * 0.5, -PI * 0.5, Vec2::ZERO, still);
        }
        let mut stage = Stage::new(library);
        for _ in 0..90 {
            stage.frame(&view_of(&sim), &[], DT, &StageOptions::default());
        }
        let mut since: Option<u32> = None;
        let mut all = Vec::new();
        for n in 0..240 {
            let input = if rolls { act(1, Action::Roll, vec2(1.0, 0.0)) } else { go(vec2(1.0, 0.0)) };
            sim.step(&[input]);
            let bump = sim.events().iter().find(|e| matches!(e, Event::Bumped { .. }));
            if let (Some(bump), None) = (bump, since) {
                println!("  {name}: {bump:?} in tick {n}");
                since = Some(0);
            }
            let scene = stage.frame(&view_of(&sim), sim.events(), DT, &StageOptions::default());
            if let Some(ticks) = &mut since {
                if [0, 3, 6, 10, 16, 26].contains(ticks) {
                    let me = sim.world().players[0].pos;
                    let big = gpu.shoot(scene, (2400, 1080));
                    all.push(window(&big, scene, Vec3::new(me.x + 0.6, 0.8, me.y), (460, 460)));
                }
                *ticks += 1;
            }
        }
        assert_eq!(all.len(), 6, "{name}");
        side_by_side(&all, 3).save(&out.join(format!("bumps_{name}.png")));
    }
}

/// A Lobber's throw by the rules and from the camera of the game: whole and as a torso, at the Fair and in the Bathhouse, in both sets of colours. Every picture
/// is cut out of a frame of the size of a phone, point for point.
fn lobber(root: &Path, out: &Path) {
    std::fs::create_dir_all(out).expect("output dir");
    let arm = Parts::ARM_L.with(Parts::PALM_L).with(Parts::FINGERS_L);
    let torso = Parts::ALL.without(Parts::LEGS);
    let names = [
        "fetching",
        "taking",
        "up",
        "holding",
        "wind-up",
        "right back",
        "lets go",
        "in the air",
        "at the top",
        "coming down",
        "down",
        "after",
    ];
    println!("  each: {names:?}");
    for (place, me, what) in [(Place::Fair, vec2(0.0, 15.0), "fair"), (Place::Bath, vec2(0.0, 9.0), "bath")] {
        let (library, mut gpu) = gpu_for(root, place);
        carried(&mut gpu, &library, place, me).save(&out.join(format!("lobber_{what}_carrying.png")));
        for (body, parts, second_palette, load) in [
            ("whole", Parts::ALL, false, arm),
            ("torso", torso, false, arm),
            ("palette2", Parts::ALL, true, arm),
            ("hand", Parts::ALL, false, Parts::PALM_L.with(Parts::FINGERS_L)),
        ] {
            let mut sim =
                Sim::new(RunConfig { players: 1, scenario: Scenario::Quiet, aim_assist: false, place, seed: 5, ..RunConfig::default() });
            sim.world_mut().players[0].pos = me;
            sim.world_mut().pieces.clear();
            let mut add = |kind, parts, at, mind| {
                let id = sim.spawn_zombie(kind, at, 0.0);
                let p = sim.world_mut().pieces.last_mut().expect("just put there");
                (p.parts, p.shape, p.mind, p.vel) = (parts, cut::shape_of(parts), mind, Vec2::ZERO);
                id
            };
            // A torso crawls on towards it while it fetches, and from too near it swats.
            let (from, beside, wide) =
                if parts == torso { (me - vec2(4.4, 3.8), vec2(-1.4, 0.8), 860) } else { (me - vec2(1.2, 5.0), vec2(2.0, 0.6), 620) };
            let lobber = add(ZombieKind::Lobber, parts, from, Mind::Roam);
            let part = add(ZombieKind::Shuffler, load, from + beside, Mind::Tripped { t: 0.0, total: 1e9 });
            let mut stage = Stage::new(&library);
            let opts = StageOptions { second_palette, ..StageOptions::default() };
            for _ in 0..90 {
                stage.frame(&view_of(&sim), &[], DT, &opts);
            }
            let mut settled = 0;
            let mut all: Vec<Picture> = Vec::new();
            for n in 0..1500 {
                sim.world_mut().players[0].balance = 3;
                sim.step(&[PlayerInput::default()]);
                let scene = stage.frame(&view_of(&sim), sim.events(), DT, &opts);
                let of = |id| sim.world().pieces.iter().find(|p| p.id == id).expect("there");
                let (l, p) = (of(lobber), of(part));
                let up = p.y / tune::HOLD_HEIGHT;
                settled += u32::from(up >= 1.0);
                let due = match all.len() {
                    0 => l.pos.distance(p.pos) < 1.4,
                    1 => up > 0.35,
                    2 => up > 0.7,
                    // A torso throws at once.
                    3 => settled > if parts == torso { 0 } else { 14 },
                    4 => matches!(l.mind, Mind::WindUp { attack: AttackKind::Throw, t, .. } if t > 0.4),
                    5 => matches!(l.mind, Mind::WindUp { attack: AttackKind::Throw, t, .. } if t > 0.98),
                    6 => matches!(p.mind, Mind::Thrown { .. }),
                    7 => matches!(p.mind, Mind::Thrown { t, .. } if t > 0.16),
                    8 => matches!(p.mind, Mind::Thrown { t, .. } if t > 0.36),
                    9 => matches!(p.mind, Mind::Thrown { t, .. } if t > 0.58),
                    10 => matches!(p.mind, Mind::Tumble { .. }),
                    _ => matches!(p.mind, Mind::Tumble { t, .. } if t > 0.2),
                };
                if due {
                    let big = gpu.shoot(scene, (2400, 1080));
                    let to = (from + (me - from) * 0.45) + vec2(0.4, 0.0);
                    all.push(window(&big, scene, Vec3::new(to.x, 0.9, to.y), (wide, 760)));
                }
                if all.len() == names.len() {
                    println!("  {what} {body}: {n} ticks");
                    break;
                }
            }
            if all.len() < names.len() {
                println!("  {what} {body}: only {} of {}, {:?}", all.len(), names.len(), sim.world().pieces);
                continue;
            }
            side_by_side(&all, if parts == torso { 4 } else { 6 }).save(&out.join(format!("lobber_{what}_{body}.png")));
        }
    }
}

/// Too near for a throw it backs away with what it has: a row of steps for a whole one, and one for a torso.
fn carried(gpu: &mut Gpu, library: &Library, place: Place, me: Vec2) -> Picture {
    let arm = Parts::ARM_L.with(Parts::PALM_L).with(Parts::FINGERS_L);
    let mut all = Vec::new();
    for parts in [Parts::ALL, Parts::ALL.without(Parts::LEGS)] {
        let mut sim =
            Sim::new(RunConfig { players: 1, scenario: Scenario::Quiet, aim_assist: false, place, seed: 5, ..RunConfig::default() });
        sim.world_mut().players[0].pos = me;
        sim.world_mut().pieces.clear();
        let from = me - vec2(0.8, 2.3);
        for (kind, parts, at, mind) in [
            (ZombieKind::Lobber, parts, from, Mind::Roam),
            (ZombieKind::Shuffler, arm, from + vec2(1.0, -0.4), Mind::Tripped { t: 0.0, total: 1e9 }),
        ] {
            sim.spawn_zombie(kind, at, 0.0);
            let p = sim.world_mut().pieces.last_mut().expect("just put there");
            (p.parts, p.shape, p.mind, p.vel) = (parts, cut::shape_of(parts), mind, Vec2::ZERO);
        }
        let mut stage = Stage::new(library);
        let (mut held, most) = (0, all.len() + 6);
        for _ in 0..600 {
            sim.world_mut().players[0].balance = 3;
            sim.step(&[PlayerInput::default()]);
            let scene = stage.frame(&view_of(&sim), sim.events(), DT, &StageOptions::default());
            let has = sim.world().pieces.iter().any(|p| matches!(p.mind, Mind::Held { .. }));
            held += u32::from(has);
            if has && held % 9 == 6 && all.len() < most {
                let big = gpu.shoot(scene, (2400, 1080));
                all.push(window(&big, scene, Vec3::new(me.x - 0.6, 0.9, me.y - 2.4), (560, 560)));
            }
        }
    }
    assert_eq!(all.len(), 12, "a row for each");
    side_by_side(&all, 6)
}

/// Parts that run home in the Try-out, by the rules and from the camera of the game: setting out, running, arriving, and a full floor.
fn home(gpu: &mut Gpu, library: &Library, out: &Path) {
    use ZombieKind::{Boxer, Shuffler, Sprinter};
    std::fs::create_dir_all(out).expect("output dir");
    let full = (2400, 1080);
    let lies = Mind::Tripped { t: 0.0, total: 1e9 };
    let hand = Parts::PALM_L.with(Parts::FINGERS_L);
    let arm = Parts::ARM_L.with(hand);
    let hand_r = Parts::PALM_R.with(Parts::FINGERS_R);
    let add = |sim: &mut Sim, kind, parts, at: Vec2, mind| {
        let id = sim.spawn_zombie(kind, at, 0.3);
        let p = sim.world_mut().pieces.last_mut().expect("just put there");
        (p.parts, p.shape, p.mind) = (parts, cut::shape_of(parts), mind);
        id
    };
    let me = vec2(0.0, 5.0);
    for (name, kind, parts, body_kind, body, walks) in [
        ("arm", Shuffler, arm, Sprinter, Parts::ALL.without(arm), false),
        ("arm_of_a_boxer", Boxer, arm, Shuffler, Parts::HEAD_TORSO, false),
        ("sleeve", Shuffler, Parts::ARM_L, Shuffler, Parts::HEAD_TORSO.with(hand_r).with(Parts::ARM_R), false),
        ("hand", Shuffler, hand, Shuffler, Parts::ALL.without(hand), false),
        ("leg", Shuffler, Parts::LEG_R, Shuffler, Parts::LEG_L, false),
        ("leg_of_a_sprinter", Sprinter, Parts::LEG_L, Sprinter, Parts::LEG_R, false),
        ("arm_to_a_walking_one", Shuffler, arm, Shuffler, Parts::ALL.without(arm), true),
        ("hand_to_a_walking_one", Shuffler, hand, Shuffler, Parts::ALL.without(hand), true),
    ] {
        let mut sim = Sim::new(RunConfig { scenario: Scenario::Tryout, seed: 4, ..RunConfig::default() });
        sim.world_mut().pieces.iter_mut().for_each(|p| (p.pos, p.mind) = (vec2(-20.0, 13.0), lies));
        let from = vec2(-5.2, 0.6);
        let part = add(&mut sim, kind, parts, from, lies);
        let to = if walks { vec2(5.4, -2.6) } else { vec2(4.6, -1.4) };
        let body = add(&mut sim, body_kind, body, to, if walks { Mind::Roam } else { lies });
        for k in 0..tune::TRYOUT_SMALL + 1 {
            add(&mut sim, Boxer, Parts::LEG_L, vec2(20.0 + (k % 6) as f32 * 0.5, -14.5 + (k / 6) as f32 * 0.5), lies);
        }
        let mut stage = Stage::new(library);
        let (mut off, mut met) = (None, None);
        let mut taken: Vec<(i32, Scene, Vec3)> = Vec::new();
        let mut at = from;
        for n in 0..900i32 {
            let w = sim.world_mut();
            w.players[0].pos = me;
            (w.players[0].vel, w.players[0].shield, w.players[0].balance) = (Vec2::ZERO, 9.0, 3);
            for p in &mut w.pieces {
                // Down until the camera is there; its home gets up as it comes near.
                let near = p.id == body && off.is_some() && p.pos.distance(at) < 0.9;
                if p.id == part && n == 60 || near {
                    p.mind = Mind::Roam;
                }
            }
            sim.step(&[PlayerInput::default()]);
            let scene = stage.frame(&view_of(&sim), sim.events(), DT, &StageOptions::default());
            for e in sim.events() {
                match e {
                    Event::Homeward { piece, .. } if *piece == part => off = off.or(Some(n)),
                    Event::Joined { piece } if [part, body].contains(piece) => met = met.or(Some(n)),
                    _ => {}
                }
            }
            let of = |id| sim.world().pieces.iter().find(|p| p.id == id).map(|p| p.pos);
            at = of(part).or(of(body)).unwrap_or(at);
            taken.push((n, scene.clone(), Vec3::new(at.x, if met.is_some() { 0.7 } else { 0.3 }, at.y)));
            if met.is_some_and(|m| n > m + 70) {
                break;
            }
        }
        let (Some(off), Some(met)) = (off, met) else {
            println!("  {name}: off {off:?}, met {met:?}");
            continue;
        };
        println!("  {name}: off in picture {off}, there in {met}");
        let mut show = |file: String, when: &[i32], size: (u32, u32), columns: usize| {
            let shots: Vec<Picture> = when
                .iter()
                .filter_map(|w| taken.iter().find(|t| t.0 == *w))
                .map(|(_, scene, at)| window(&gpu.shoot(scene, full), scene, *at, size))
                .collect();
            side_by_side(&shots, columns).save(&out.join(file));
        };
        if walks {
            show(format!("{name}.png"), &[met - 4, met, met + 5, met + 10, met + 15, met + 25], (420, 420), 6);
            show(format!("{name}_game.png"), &[met + 5], full, 1);
        } else {
            show(format!("{name}_sets_out.png"), &[-3, 1, 4, 7, 10, 13, 17, 21].map(|d| off + d), (360, 300), 4);
            show(format!("{name}_runs.png"), &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11].map(|d| off + 30 + d), (300, 260), 6);
            show(format!("{name}_arrives.png"), &[-6, -2, 0, 4, 9, 14, 20, 32].map(|d| met + d), (400, 360), 4);
            show(format!("{name}_game.png"), &[off + 34], full, 1);
        }
    }

    // A full floor as it is played, with several on their way beside attackers winding up.
    let mut fullest: Vec<(f32, String, Scene)> = Vec::new();
    for seed in 1..=6 {
        let mut sim = Sim::new(RunConfig { scenario: Scenario::Tryout, seed, ..RunConfig::default() });
        let mut stage = Stage::new(library);
        let mut best: Option<(f32, String, Scene)> = None;
        for n in 0..180 * TICK_HZ {
            for s in &mut sim.world_mut().players {
                s.balance = 3;
            }
            let input = play(sim.world(), 0, n);
            sim.step(&[input]);
            let scene = stage.frame(&view_of(&sim), sim.events(), DT, &StageOptions::default());
            let w = sim.world();
            let near = |p: &Piece| (p.pos - w.players[0].pos).abs().cmplt(vec2(9.0, 5.0)).all();
            let off = sim.homeward().filter(|r| w.pieces.iter().any(|p| p.id == r.0 && near(p) && p.vel.length() > 5.0)).count();
            let winds = w.pieces.iter().filter(|p| near(p) && matches!(p.mind, Mind::WindUp { .. })).count();
            let score = off.min(4) as f32 * 3.0 + winds.min(3) as f32 * 2.0;
            if n > 40 * TICK_HZ && winds > 0 && best.as_ref().is_none_or(|b| score > b.0) {
                let clip = |p: &Piece| scene.camera.view_proj(2400.0 / 1080.0) * Vec3::new(p.pos.x, 0.2, p.pos.y).extend(1.0);
                let on_screen = |p: &Piece| {
                    let c = clip(p);
                    (((c.x / c.w * 0.5 + 0.5) * 2400.0) as i32, ((0.5 - c.y / c.w * 0.5) * 1080.0) as i32)
                };
                let where_: Vec<(Shape, (i32, i32))> = sim
                    .homeward()
                    .filter_map(|r| w.pieces.iter().find(|p| p.id == r.0 && near(p)))
                    .map(|p| (p.shape, on_screen(p)))
                    .collect();
                let what = format!(
                    "seed {seed}, {} s: {} pieces, {off} on their way at {where_:?}, {winds} winding up",
                    n / TICK_HZ,
                    w.pieces.len()
                );
                best = Some((score, what, scene.clone()));
            }
        }
        fullest.extend(best);
    }
    fullest.sort_by(|a, b| b.0.total_cmp(&a.0));
    for (k, (_, what, scene)) in fullest.iter().take(3).enumerate() {
        println!("  full floor {k}: {what}");
        gpu.shoot(scene, full).save(&out.join(format!("full_floor_{k}.png")));
    }
}

/// The controls that `nothing_pops_at_a_cut_or_a_change_of_mind` and `the_samurai_never_pops` are played with, so that their moments can be looked at.
fn bot(w: &World, me: usize, n: u32) -> PlayerInput {
    let s = &w.players[me];
    let round = n as f32 * 0.012 + me as f32 * 2.0;
    let mv = (vec2(round.sin() * 7.0, round.cos() * 5.0) - s.pos).clamp_length_max(1.0);
    let num = n / 38 + 1;
    let near = w.pieces.iter().any(|p| p.pos.distance(s.pos) < 2.8);
    let action = match num % 11 {
        0 => Action::Spin { clockwise: num.is_multiple_of(2) },
        4 => Action::Jump,
        7 => Action::Roll,
        k if near => {
            Action::Slash([Swing::Right, Swing::Left, Swing::DownRight, Swing::UpLeft, Swing::DownLeft, Swing::UpRight][k as usize % 6])
        }
        _ => Action::Ping,
    };
    PlayerInput { mv, action: Some(action), action_num: num }
}

/// Moments of the runs of those tests in which something leapt, picture by picture: from close by with nobody else in the way, and from the camera of
/// the game. One of them is after the bell of `the_end_of_a_night_settles_everybody_and_never_moves_the_rules`.
fn pops(gpu: &mut Gpu, library: &Library, out: &Path) {
    enum Who {
        Piece(PieceId),
        Seat(usize),
    }
    std::fs::create_dir_all(out).expect("output dir");
    const SHOWN: u32 = 8;
    // The picture before which `before` others are shown; the bearing of the camera from that of the figure.
    for (name, scenario, seed, bell, at, before, who, [bearing, tilt, far, high]) in [
        ("arm_running_home", Scenario::Stress, 6, u32::MAX, 1871, 4, Who::Piece(105), [1.6, 0.5, 2.6, 0.3]),
        ("arm_put_on", Scenario::Stress, 6, u32::MAX, 1931, 4, Who::Piece(17), [2.6, 0.25, 3.4, 0.8]),
        ("cut", Scenario::Run, 7, u32::MAX, 4218, 3, Who::Seat(0), [2.6, 0.3, 3.4, 0.9]),
        ("stumble", Scenario::Run, 4, u32::MAX, 4994, 4, Who::Seat(0), [2.6, 0.2, 3.4, 0.7]),
        ("leg_after_the_bell", Scenario::Stress, 7, 612, 612 + 272, 4, Who::Piece(61), [1.6, 1.2, 1.7, 0.1]),
    ] {
        let mut sim = Sim::new(RunConfig { players: 2, scenario, seed, ..RunConfig::default() });
        let mut stage = Stage::new(library);
        let mut taken: Vec<(Scene, Scene, Vec2, f32)> = Vec::new();
        for n in 0..at + SHOWN - before {
            let mut view = view_of(&sim);
            if n < bell {
                let w = sim.world_mut();
                if scenario == Scenario::Run {
                    if n % 900 == 700 {
                        let near = w.players[0].pos + vec2(0.0, 1.0);
                        (w.players[1].stance, w.players[1].balance, w.players[1].pos) = (Stance::Down { t: 0.0 }, 0, near);
                    }
                    let fallen = matches!(w.players[1].stance, Stance::Down { .. });
                    for s in &mut w.players {
                        s.balance = s.balance.max(u8::from(!matches!(s.stance, Stance::Down { .. })) * 2);
                    }
                    let first = if fallen && n % 900 > 740 { PlayerInput::default() } else { bot(w, 0, n) };
                    let second = bot(w, 1, n);
                    sim.step(&[first, second]);
                } else {
                    w.players.iter_mut().for_each(|s| s.balance = 3);
                    let inputs = [bot(w, 0, n), bot(w, 1, n)];
                    sim.step(&inputs);
                }
                view = view_of(&sim);
            } else {
                (view.phase, view.world.over) = (Phase::Results, Some(End::Bell));
            }
            let rung = [Event::RunOver];
            let events = if n < bell {
                sim.events()
            } else if n == bell {
                &rung[..]
            } else {
                &[]
            };
            stage.frame(&view, events, DT, &StageOptions::default());
            if n + before < at {
                continue;
            }
            let scene = stage.scene().clone();
            // Without the others. The samurai are drawn before any piece.
            let first = stage.scene().instances.as_ptr() as usize;
            let mut gone = vec![false; scene.instances.len()];
            if let (Who::Piece(_), Some((_, shapes))) = (&who, stage.figures().find(|f| !f.1.is_empty())) {
                let samurai = (shapes.as_ptr() as usize - first) / std::mem::size_of::<Instance>();
                gone[..samurai].fill(true);
            }
            for (id, shapes) in stage.figures() {
                if !matches!(who, Who::Piece(p) if p == id) {
                    let from = (shapes.as_ptr() as usize - first) / std::mem::size_of::<Instance>();
                    gone.iter_mut().skip(from).take(shapes.len()).for_each(|g| *g = true);
                }
            }
            let mut alone = scene.clone();
            let mut k = 0;
            alone.instances.retain(|_| {
                k += 1;
                !gone[k - 1]
            });
            let w = &view.world;
            let (pos, yaw) = match who {
                Who::Seat(k) => (w.players[k].pos, w.players[k].yaw),
                Who::Piece(id) => w.pieces.iter().find(|p| p.id == id).map_or((Vec2::ZERO, 0.0), |p| (p.pos, p.yaw)),
            };
            taken.push((alone, scene, pos, yaw));
        }
        let yaw = taken[before as usize].3 + bearing;
        let near: Vec<Picture> = taken
            .iter()
            .map(|(alone, _, pos, _)| {
                let mut scene = alone.clone();
                scene.camera = inspect([yaw, tilt, far, high], *pos);
                scene.focus = Vec3::new(pos.x, 0.0, pos.y);
                gpu.shoot(&scene, (420, 420))
            })
            .collect();
        side_by_side(&near, SHOWN as usize).save(&out.join(format!("{name}.png")));
        let game: Vec<Picture> = taken
            .iter()
            .map(|(_, scene, pos, _)| window(&gpu.shoot(scene, (2400, 1080)), scene, Vec3::new(pos.x, high, pos.y), (300, 300)))
            .collect();
        side_by_side(&game, SHOWN as usize).save(&out.join(format!("{name}_game.png")));
    }
}

fn main() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let out = root.join("docs/local/stage");
    std::fs::create_dir_all(&out).expect("output dir");
    let names = [
        "zombie_shuffler",
        "zombie_sprinter",
        "zombie_boxer",
        "zombie_hugger",
        "zombie_drummer",
        "zombie_stitcher",
        "zombie_rammer",
        "zombie_lobber",
        "samurai_a",
        "samurai_b",
        "samurai_c",
        "samurai_d",
        "arena",
        "props",
    ];
    let files: Vec<(&str, Vec<u8>)> =
        names.iter().filter_map(|n| std::fs::read(root.join(format!("app/assets/models/{n}.glb"))).ok().map(|b| (*n, b))).collect();
    let files: Vec<(&str, &[u8])> = files.iter().map(|(n, b)| (*n, b.as_slice())).collect();
    let (library, store) = load_library(&files).expect("models");
    let mut gpu = Gpu::new(&library, store, Place::Fair);
    let wanted: Vec<String> = std::env::args().skip(1).collect();
    let all = wanted.is_empty();
    for sheet in SHEETS {
        if all || wanted.iter().any(|w| w == sheet) {
            println!("{sheet}");
            film(&mut gpu, &library, sheet, &out);
        }
    }
    if all || wanted.iter().any(|w| w == "crowd") {
        crowd(&mut gpu, &library, &out);
    }
    if wanted.iter().any(|w| w == "crowd_grey") {
        crowd_grey(&root, &std::env::var_os("OUT").map_or(out.join("crowd_grey.png"), PathBuf::from));
    }
    if wanted.iter().any(|w| w == "tryout") {
        tryout(&mut gpu, &library, &std::env::var_os("OUT").map_or(out.clone(), PathBuf::from));
    }
    if wanted.iter().any(|w| w == "bumps") {
        bumps(&mut gpu, &library, &std::env::var_os("OUT").map_or(out.clone(), PathBuf::from));
    }
    if wanted.iter().any(|w| w == "home") {
        home(&mut gpu, &library, &std::env::var_os("OUT").map_or(out.clone(), PathBuf::from));
    }
    if wanted.iter().any(|w| w == "lobber") {
        lobber(&root, &std::env::var_os("OUT").map_or(out.clone(), PathBuf::from));
    }
    if wanted.iter().any(|w| w == "pops") {
        pops(&mut gpu, &library, &std::env::var_os("OUT").map_or(out.clone(), PathBuf::from));
    }
    if wanted.iter().any(|w| w == "halves") {
        halves::halves(&mut gpu, &library, &std::env::var_os("OUT").map_or(out.clone(), PathBuf::from), &wanted);
    }
    if wanted.iter().any(|w| w == "waiting") {
        waiting(&root, &std::env::var_os("OUT").map_or(out.join("waiting.png"), PathBuf::from));
    }
    if wanted.iter().any(|w| w == "crest") {
        crest(&root, &std::env::var_os("OUT").map_or(out.join("crest.png"), PathBuf::from));
    }
    if wanted.iter().any(|w| w == "shapes") {
        shapes(&root, &std::env::var_os("OUT").map_or(out.join("shapes.png"), PathBuf::from));
    }
    if all || wanted.iter().any(|w| w == "bath") {
        bath(&root, &out);
    }
    if all || wanted.iter().any(|w| w == "seats") {
        seats(&mut gpu, &library, &out);
    }
    if all || wanted.iter().any(|w| w == "wardrobe") {
        wardrobe(&mut gpu, &library, &out);
    }
    if all || wanted.iter().any(|w| w == "stalls") {
        stall_reel(&mut gpu, &library, &out);
    }
    if all || wanted.iter().any(|w| w == "night") {
        night(&mut gpu, &library, &out);
    }
    if all || wanted.iter().any(|w| w == "gameplay") {
        println!("gameplay");
        gameplay(&mut gpu, &library, &out);
    }
}
