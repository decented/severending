//! Severending's stage. It turns the simulated world and its events into a [`Scene`], a list of sounds and a mood: rigs, procedural
//! animation, camera, telegraphs and effects. Nothing here decides anything. See `docs/SPEC.md`.

mod actor;
mod bath;
mod bits;
mod blade;
mod camera;
mod cues;
mod finale;
mod fx;
mod hero;
mod homing;
mod leg;
mod math;
mod menu;
mod newcomers;
mod paint;
mod pose;
mod rig;
mod signs;
mod stalls;
#[cfg(test)]
mod tests;
mod zombie;

pub use cues::{Rumble, Sound};
pub use hero::swept_yaw;
pub use sev_audio::Mood;

use actor::{Actor, Around, Look, Thud};
use camera::{Limits, Rig, Subject};
use cues::Cues;
use fx::Fx;
use glam::{Vec2, Vec3};
use hero::{Beat, Hero, HeroLook, Scenery};
use homing::Fit;
use math::*;
use paint::COLOURS;
use rig::{HeroRig, ZombieRig, J};
use sev_audio::Sfx;
use sev_net::{Phase, View};
use sev_render::{Decal, DecalShape, Instance, Library, Model, PointLight, Scene, Sprite, SpriteShape, Trail};
use sev_sim::arena::Axis;
use sev_sim::place::steam_at;
use sev_sim::{
    attack_shape, charge_of, is_charge, tune, Action, Arena, AttackKind, Charge, End, Event, Footprint, Mind, Parts, Piece, PieceId, Place,
    Samurai, Shape, Stance, World, ZombieKind, DT, MAX_PLAYERS,
};
use stalls::Stalls;

#[derive(Clone, Copy, Default, Debug)]
pub struct StageOptions {
    /// A stroke is being drawn: the camera must not turn.
    pub gesture_active: bool,
    pub reduced_motion: bool,
    pub reduced_shake: bool,
    /// The front page: the stage puts on its own show.
    pub menu: bool,
    /// The app is the Try-out: its front page shows only who comes in it.
    pub tryout: bool,
    /// Attack marks, and the light round an attacker, in blue and orange.
    pub second_palette: bool,
}

pub struct Stage {
    bath: bath::Bath,
    /// See [`rig::body`].
    zombies: Vec<ZombieRig>,
    samurai: [HeroRig; MAX_PLAYERS],
    scene: Scene,
    heroes: [Hero; MAX_PLAYERS],
    actors: Vec<Actor>,
    camera: Rig,
    fx: Fx,
    cues: Cues,
    cast: Option<menu::Cast>,
    time: f32,
    clock: f32,
    tick: u32,
    frame: u32,
    peril: f32,
    jolt: f32,
    crowd: f32,
    spare: Vec<Vec<(Vec3, Vec3)>>,
    thuds: Vec<Thud>,
    beats: Vec<Beat>,
    was_menu: bool,
    /// As asked for in the options of this frame.
    second_palette: bool,
    reduced_motion: bool,
    stalls: Stalls,
    /// Who has been seen and heard to set out, and how long ago.
    set_out: Vec<(PieceId, f32)>,
    /// Seconds since the run ended. The rules stand still from then on.
    over: Option<f32>,
    /// The run is said to be over, but not yet how: a guest may hear so before the picture that tells it.
    owed: bool,
    /// What [`Stage::breath`] was in the last picture.
    breathed: f32,
    /// At the end of a night: how long each piece has been at rest, in step with the pieces.
    rests: Vec<Option<f32>>,
    /// Seconds to the next voice from the crowd, and how many there have been.
    moan_wait: f32,
    moans: u32,
    /// Where the lines and circles announced stand in the last picture's marks on the floor, and whose they are.
    said: Vec<(PieceId, std::ops::Range<usize>)>,
    /// Hits landed by each samurai's present swing.
    landed: [u32; MAX_PLAYERS],
    /// Seconds before each samurai is seen and heard to bump into somebody again, and to kick something aside.
    bump_wait: [[f32; 2]; MAX_PLAYERS],
}

/// The room's countdown. The camera is where it belongs for the last second of it.
const COUNTDOWN: f32 = 3.0;

/// The rig of every torso on every kind's legs, in the order of [`rig::body`].
fn bodies<'a>(library: &'a Library) -> Vec<ZombieRig> {
    use ZombieKind::*;
    // Whoever has no body of its own in the files borrows that of the one it grew out of.
    let own = |kind: ZombieKind, model: &'a Model, like: ZombieKind, borrowed: &'a Model| {
        let there = !model.nodes.is_empty();
        let (kind, model) = if there { (kind, model) } else { (like, borrowed) };
        (ZombieRig::new(kind, model), model)
    };
    let l = library;
    let whole = [
        own(Shuffler, &l.shuffler, Shuffler, &l.shuffler),
        own(Sprinter, &l.sprinter, Sprinter, &l.sprinter),
        own(Boxer, &l.boxer, Boxer, &l.boxer),
        own(Hugger, &l.hugger, Hugger, &l.hugger),
        own(Drummer, &l.drummer, Drummer, &l.drummer),
        own(Stitcher, &l.stitcher, Hugger, &l.hugger),
        own(Rammer, &l.rammer, Boxer, &l.boxer),
        own(Lobber, &l.lobber, Shuffler, &l.shuffler),
    ];
    let on = |t: usize, b: usize| if t == b { whole[t].0.clone() } else { ZombieRig::sewn(&whole[t].0, &whole[b].0, whole[t].1) };
    (0..rig::KINDS * rig::KINDS).map(|n| on(n / rig::KINDS, n % rig::KINDS)).collect()
}

/// A part may be sent off, called back and sent off again within a moment. Seconds before it is seen and heard to set out once more.
const SETS_OUT_AGAIN: f32 = 2.0;

impl Stage {
    pub fn new(library: &Library) -> Stage {
        let mut stage = Stage {
            bath: Default::default(),
            zombies: bodies(library),
            samurai: {
                let mut rigs = [&library.samurai_a, &library.samurai_b, &library.samurai_c, &library.samurai_d].map(HeroRig::new);
                for (rig, crest) in rigs.iter_mut().zip(&library.crests) {
                    rig.crest = crest.clone();
                }
                rigs
            },
            scene: Scene::default(),
            heroes: Default::default(),
            actors: Vec::with_capacity(tune::CEILING),
            camera: Rig::default(),
            fx: Fx::new(&library.props),
            cues: Cues::default(),
            cast: None,
            time: 0.0,
            clock: 0.0,
            tick: 0,
            frame: 0,
            peril: 0.0,
            jolt: 0.0,
            crowd: 0.0,
            spare: Vec::new(),
            thuds: Vec::with_capacity(64),
            beats: Vec::with_capacity(8),
            was_menu: false,
            second_palette: false,
            reduced_motion: false,
            stalls: Stalls::new(&library.arena),
            set_out: Vec::new(),
            over: None,
            owed: false,
            breathed: 0.0,
            rests: Vec::new(),
            moan_wait: 2.0,
            moans: 0,
            said: Vec::new(),
            landed: [0; MAX_PLAYERS],
            bump_wait: Default::default(),
        };
        // Steering reads the camera before the first frame.
        let rest = Subject { pos: Vec2::ZERO, vel: Vec2::ZERO, y: 0.0, crowd: 0.0, steering: false };
        stage.scene.camera = stage.camera.follow(&rest, &Limits { gesture: false, reduced_motion: false }, 0.0);
        stage.camera.reset();
        stage
    }

    pub fn scene(&self) -> &Scene {
        &self.scene
    }
    /// The shapes that the last frame has of each piece. For tools and tests.
    pub fn figures(&self) -> impl Iterator<Item = (PieceId, &[Instance])> {
        let of = |a: &Actor| self.scene.instances.get(a.drawn.clone()).unwrap_or_default();
        self.actors.iter().map(move |a| (a.id, of(a)))
    }
    /// What the last frame has on the floor for the attack of each piece, first those announced. For tools and tests.
    pub fn signs(&self) -> impl Iterator<Item = (PieceId, &[Decal])> {
        let said = self.said.iter().map(|s| (s.0, s.1.clone()));
        let own = self.actors.iter().map(|a| (a.id, a.signs.clone()));
        said.chain(own).map(|(id, at)| (id, self.scene.decals.get(at).unwrap_or_default()))
    }
    /// Who is shown running home. For tools and tests.
    pub fn homing(&self) -> impl Iterator<Item = PieceId> + '_ {
        self.actors.iter().filter(|a| a.is_homing()).map(|a| a.id)
    }
    /// Sounds asked for by the last frame.
    pub fn sounds(&self) -> &[Sound] {
        &self.cues.sounds
    }
    /// The way the camera looks along the ground, for screen-relative steering.
    pub fn camera_yaw(&self) -> f32 {
        self.camera.yaw
    }
    pub fn mood(&self) -> Mood {
        self.cues.mood
    }
    /// A tap for the local player's hand, if the last frame had one.
    pub fn rumble(&self) -> Option<Rumble> {
        self.cues.rumble
    }
    /// Particles and scraps in the air.
    pub fn particles(&self) -> usize {
        self.fx.count()
    }

    pub fn frame(&mut self, view: &View, events: &[Event], dt: f32, opts: &StageOptions) -> &Scene {
        let dt = if dt.is_finite() { dt.clamp(0.0, 0.1) } else { 0.0 };
        self.time += dt;
        self.frame = self.frame.wrapping_add(1);
        self.camera.reduced_shake = opts.reduced_shake;
        (self.second_palette, self.reduced_motion) = (opts.second_palette, opts.reduced_motion);
        self.clear();
        self.cues.over = !opts.menu && view.world.over.is_some();
        if opts.menu != self.was_menu {
            self.was_menu = opts.menu;
            self.start_over();
        }
        if opts.menu {
            let mut cast = self.cast.take().unwrap_or_else(|| menu::Cast::new(opts.tryout));
            cast.step(dt);
            self.scene.camera = self.camera.dolly(dt);
            self.cues.begin(self.scene.camera.target, self.camera.yaw, dt);
            self.show(&cast.world, None, dt);
            self.cast = Some(cast);
        } else {
            let world = &view.world;
            // A new run, or a jump back in time: nobody is who they were.
            if world.tick.saturating_add(30) < self.tick || (self.over.is_some() && world.over.is_none()) {
                self.start_over();
            }
            for w in self.bump_wait.iter_mut().flatten() {
                *w = (*w - dt).max(0.0);
            }
            self.camera.descent = if let Phase::Countdown(left) = view.phase { span(1.0, COUNTDOWN, left) } else { 0.0 };
            let me = (view.me as usize).min(world.players.len().saturating_sub(1));
            self.cues.begin(self.scene.camera.target, self.camera.yaw, dt);
            self.hear(world, events, me);
            self.tell_a_loss(world);
            self.cues.runs(world);
            self.cues.throws(world);
            let before = self.over.unwrap_or(0.0);
            if world.over.is_some() {
                self.over = Some(before + dt);
            }
            if world.over == Some(End::Bell) {
                self.bell(world.place, before, before + dt, opts);
                let mut rests = std::mem::take(&mut self.rests);
                let after = finale::world(world, before + dt, &mut rests);
                self.rests = rests;
                self.play_on(&after, me, opts, dt);
                self.scene.post.toll = smooth((before + dt) / finale::RINGS);
            } else {
                self.scene.post.toll = 0.0;
                self.murmur(world, me, dt);
                self.play_on(world, me, opts, dt);
            }
        }
        let night = !opts.menu && view.config.scenario == sev_sim::Scenario::Night;
        let rung = self.over.filter(|_| !opts.menu && view.world.over == Some(End::Bell));
        self.scene.post.dawn = finale::light(view.world.score.ticks, night, rung.unwrap_or(0.0));
        self.cues.feel_mood(view, opts.menu, dt);
        self.scene.time = self.time;
        &self.scene
    }

    fn play_on(&mut self, world: &World, me: usize, opts: &StageOptions, dt: f32) {
        self.follow(world, me, opts, dt);
        self.show(world, Some(me), dt);
        self.dress(world, me, dt);
    }

    /// The great bell at the end of a night: strokes, light, and the sound going out over the square.
    fn bell(&mut self, place: Place, before: f32, now: f32, opts: &StageOptions) {
        let at = Vec3::from_array(Arena::of(place).bell);
        let ear = self.scene.camera.target;
        let from = ear + (at - ear).clamp_length_max(5.0);
        if let Some(loud) = finale::toll(before, now) {
            self.cues.play(Sfx::NightBell, loud, from, 1.0);
            self.cues.feel(if loud >= 1.0 { Rumble::Heavy } else { Rumble::Light });
            if loud >= 1.0 {
                self.cues.soon(0.45, Sfx::Sigh, 0.9, ear, 1.0);
                self.cues.soon(0.95, Sfx::Sigh, 0.6, ear, 0.84);
            }
            if !opts.reduced_motion {
                self.fx.shock(at, 26.0, [1.0, 0.80, 0.45, 0.30 * loud], 1.1);
            }
        }
        self.camera.ease = now / 3.0;
        let k = finale::ringing(now);
        self.scene.lights.push(PointLight { pos: at - Vec3::Y * 0.6, radius: 9.0, color: [2.4 * k, 1.7 * k, 0.8 * k] });
        self.scene.sprites.push(Sprite {
            shape: SpriteShape::Glow,
            pos: at,
            size: 3.0 + 2.5 * k,
            rot: 0.0,
            color: [1.0, 0.74, 0.32, 0.55 * k],
            additive: true,
        });
    }

    /// Idle voices: one at a time, from somebody near with nothing better to do, each always on its own note of one chord.
    fn murmur(&mut self, world: &World, me: usize, dt: f32) {
        const CHORD: [f32; 5] = [0.75, 0.89, 1.0, 1.19, 1.33];
        self.moan_wait -= dt;
        let Some(s) = world.players.get(me).filter(|_| self.moan_wait <= 0.0 && dt > 0.0) else { return };
        self.moans = self.moans.wrapping_add(1);
        let idle = |p: &&Piece| {
            matches!(p.shape, Shape::Whole | Shape::Upper) && matches!(p.mind, Mind::Roam) && p.pos.distance_squared(s.pos) < 121.0
        };
        let n = world.pieces.iter().filter(idle).count();
        // A crowd murmurs more often than a straggler, but never talks over itself.
        self.moan_wait = lerp(4.2, 1.7, span(0.0, 10.0, n as f32)) * lerp(0.75, 1.25, hash(self.moans));
        if let Some(p) = world.pieces.iter().filter(idle).nth((hash(self.moans ^ 0x55) * n as f32) as usize) {
            let note = CHORD[(hash(p.origin) * CHORD.len() as f32) as usize % CHORD.len()];
            if matches!(p.kind, ZombieKind::Hugger | ZombieKind::Stitcher) {
                self.cues.play(Sfx::HugMmm, 0.7, flat(p.pos) + Vec3::Y, note);
            } else {
                self.cues.play(Sfx::Moan, 0.55, flat(p.pos) + Vec3::Y, note);
            }
        }
    }

    fn clear(&mut self) {
        // Keep the ribbons' memory.
        for mut t in self.scene.trails.drain(..) {
            t.points.clear();
            self.spare.push(t.points);
        }
        self.scene.clear();
    }

    fn start_over(&mut self) {
        self.actors.clear();
        self.heroes = Default::default();
        self.fx.clear();
        self.camera.reset();
        self.tick = 0;
        self.clock = 0.0;
        self.peril = 0.0;
        self.crowd = 0.0;
        self.stalls.clear();
        self.cues.hush();
        self.over = None;
        self.owed = false;
        self.rests.clear();
        self.set_out.clear();
        self.moan_wait = 2.0;
        self.bump_wait = Default::default();
        self.camera.ease = 0.0;
    }

    fn follow(&mut self, world: &World, me: usize, opts: &StageOptions, dt: f32) {
        let Some(s) = world.players.get(me) else {
            let rest = Subject { pos: Vec2::ZERO, vel: Vec2::ZERO, y: 0.0, crowd: 0.0, steering: false };
            self.scene.camera = self.camera.follow(&rest, &Limits { gesture: true, reduced_motion: opts.reduced_motion }, dt);
            return;
        };
        let near = world.pieces.iter().filter(|p| p.pos.distance_squared(s.pos) < 49.0).count();
        self.crowd += (span(3.0, 14.0, near as f32) - self.crowd) * chase(0.8, dt);
        let steering = !matches!(s.stance, Stance::Stumble { .. } | Stance::Down { .. } | Stance::Rising { .. });
        let subject = Subject { pos: s.pos, vel: s.vel, y: s.y, crowd: self.crowd, steering };
        let limits = Limits { gesture: opts.gesture_active, reduced_motion: opts.reduced_motion };
        self.scene.camera = self.camera.follow(&subject, &limits, dt);
    }

    /// The sound of a loss, once, and not before it is known that it was no bell.
    fn tell_a_loss(&mut self, world: &World) {
        let Some(end) = world.over else { return };
        if std::mem::take(&mut self.owed) && end != End::Bell {
            self.cues.play(Sfx::GameOver, 1.0, self.scene.camera.target, 1.0);
            self.cues.feel(Rumble::Heavy);
        }
    }

    /// Events: everything that is more than a pose.
    fn hear(&mut self, world: &World, events: &[Event], me: usize) {
        let place = |k: u8| world.players.get(k as usize).map_or(Vec3::ZERO, |s| flat(s.pos) + Vec3::Y * (s.y + 0.8));
        let find = |id| world.pieces.iter().find(|p: &&Piece| p.id == id).map(|p| flat(p.pos) + Vec3::Y * 0.4);
        let way = |k: u8| match world.players.get(k as usize).map(|s| s.stance) {
            Some(Stance::Slash { swing, .. }) => blade::way_of(swing),
            Some(Stance::Spin { clockwise, .. }) => {
                if clockwise {
                    -1.0
                } else {
                    1.0
                }
            }
            _ => 0.0,
        };
        let stroke = |k: u8| match world.players.get(k as usize).map(|s| s.stance) {
            Some(Stance::Slash { swing, .. }) => Some(Action::Slash(swing)),
            Some(Stance::Spin { clockwise, .. }) => Some(Action::Spin { clockwise }),
            _ => None,
        };
        let mut cuts = 0;
        let mut crumbled = 0;
        for e in events {
            match *e {
                Event::SwingStart { player, action, .. } => {
                    self.landed[player as usize % MAX_PLAYERS] = 0;
                    self.cues.swing(action, place(player));
                }
                Event::Cut { player, seam, at, dir, kind, .. } => {
                    let at = Vec3::from_array(at);
                    self.fx.cut(at, flat(dir));
                    let nth = self.tally(player);
                    self.cues.cut(seam, kind, stroke(player), nth, at);
                    if let Some(h) = self.heroes.get_mut(player as usize) {
                        h.hit(way(player));
                    }
                    if player as usize == me {
                        cuts += 1;
                        self.camera.shake(0.30);
                        self.camera.kick(5.0);
                    }
                }
                Event::Bat { player, piece, at, dir } => {
                    let at = Vec3::from_array(at);
                    self.fx.bat(at, flat(dir));
                    let nth = self.tally(player);
                    let shape = world.pieces.iter().find(|p| p.id == piece).map_or(Shape::Hand, |p| p.shape);
                    self.cues.bat(shape, stroke(player), nth, at);
                    if let Some(a) = self.actors.iter_mut().find(|a| a.id == piece) {
                        a.freeze = 0.045;
                        a.flash = 1.0;
                    }
                    if let Some(h) = self.heroes.get_mut(player as usize) {
                        h.hit(way(player));
                    }
                    if player as usize == me {
                        self.camera.shake(0.24);
                        self.cues.feel(Rumble::Light);
                    }
                }
                Event::Whiff { player } => self.cues.play(Sfx::Whiff, 0.45, place(player), 1.0),
                Event::Jump { player } => {
                    self.cues.play(Sfx::Jump, 0.7, place(player), 1.0);
                    self.fx.puff(ground(place(player)), 0.35, Vec3::ZERO);
                }
                Event::Land { player } => {
                    let at = place(player);
                    self.cues.play(Sfx::Land, 0.8, at, 1.0);
                    self.fx.puff(ground(at), 0.9, Vec3::ZERO);
                    if let Some(h) = self.heroes.get_mut(player as usize) {
                        h.land();
                    }
                    if player as usize == me {
                        self.camera.shake(0.22);
                        self.cues.feel(Rumble::Light);
                    }
                }
                Event::Roll { player } => {
                    if world.place == Place::Bath {
                        // Over wet tiles, and on a little after.
                        self.cues.play(Sfx::RollWet, 0.8, place(player), 1.0);
                        self.cues.soon(tune::roll_time(world.place), Sfx::SlideWet, 0.7, place(player), 1.0);
                    } else {
                        self.cues.play(Sfx::Roll, 0.75, place(player), 1.0);
                    }
                    self.fx.puff(ground(place(player)), 0.6, Vec3::ZERO);
                }
                Event::Snag { player, .. } => {
                    self.cues.play(Sfx::Snag, 0.8, place(player), 1.0);
                    if let Some(h) = self.heroes.get_mut(player as usize) {
                        h.land();
                    }
                }
                Event::WindUp { piece, attack } => {
                    if let Some(at) = find(piece) {
                        let left = world.pieces.iter().find(|p| p.id == piece).and_then(|p| match p.mind {
                            Mind::WindUp { attack: a, t, total } if a == attack => Some(total - t),
                            _ => None,
                        });
                        self.cues.winds_up(attack, at, left.unwrap_or(cues::NOT_KNOWN));
                    }
                }
                Event::Strike { piece, attack } => {
                    if let Some(at) = find(piece) {
                        self.cues.strike(attack, at);
                        if matches!(attack, AttackKind::Dash | AttackKind::LegCharge | AttackKind::Ram) {
                            self.fx.puff(ground(at), 1.0, Vec3::ZERO);
                        }
                    }
                }
                Event::Dodge { player, .. } => {
                    self.cues.play(Sfx::Dodge, if player as usize == me { 0.7 } else { 0.35 }, place(player), 1.0)
                }
                Event::Hurt { player, piece, .. } | Event::Tripped { player, piece } => {
                    let trip = matches!(e, Event::Tripped { .. });
                    let at = place(player);
                    self.cues.play(if trip { Sfx::Snag } else { Sfx::Hurt }, 1.0, at, 1.0);
                    self.fx.joy(at, [1.0, 0.95, 0.85]);
                    self.fx.shock(at, 1.5, [1.0, 0.95, 0.85, 0.8], 0.28);
                    if let Some(h) = self.heroes.get_mut(player as usize) {
                        h.hurt();
                    }
                    if let Some(a) = self.actors.iter_mut().find(|a| a.id == piece) {
                        a.spent = true;
                    }
                    if player as usize == me {
                        self.camera.shake(if trip { 0.4 } else { 0.7 });
                        self.cues.feel(if trip { Rumble::Medium } else { Rumble::Heavy });
                        self.jolt = 0.6;
                    }
                }
                Event::Down { player } => {
                    self.cues.soon(0.35, Sfx::HelpCall, 1.0, place(player), 1.0);
                    if player as usize == me {
                        self.camera.shake(0.8);
                        self.cues.feel(Rumble::Heavy);
                    }
                }
                Event::Ping { player } => {
                    self.cues.play(Sfx::HelpCall, 1.0, place(player), 1.0);
                    self.fx.shock(
                        place(player),
                        2.4,
                        [
                            COLOURS[player as usize % MAX_PLAYERS][0],
                            COLOURS[player as usize % MAX_PLAYERS][1],
                            COLOURS[player as usize % MAX_PLAYERS][2],
                            0.9,
                        ],
                        0.6,
                    );
                    if let Some(h) = self.heroes.get_mut(player as usize) {
                        h.call();
                    }
                }
                Event::RescueStart { fallen, .. } => self.cues.play(Sfx::Tick, 0.7, place(fallen), 0.9),
                Event::RescueBroken { fallen } => self.cues.play(Sfx::Snag, 0.6, place(fallen), 1.2),
                Event::Rescued { fallen, .. } => {
                    let at = place(fallen);
                    self.cues.play(Sfx::Rescued, 1.0, at, 1.0);
                    self.fx.joy(at, [1.0, 0.82, 0.3]);
                    self.fx.shock(at, 2.8, [1.0, 0.85, 0.4, 0.9], 0.55);
                    self.fx.flash(at + Vec3::Y, 5.0, [1.4, 1.1, 0.5], 0.35);
                    self.cues.feel(Rumble::Medium);
                }
                Event::Arrive { piece, .. } => {
                    if let Some(at) = find(piece) {
                        self.cues.play(Sfx::Arrive, 0.7, at, 1.0);
                        self.fx.gate(ground(at), true);
                    }
                }
                Event::OfferOpen { .. } | Event::OfferEnter { .. } | Event::OfferCross { .. } | Event::OfferDone { .. } => {
                    let ear = self.scene.camera.target;
                    let bell = Vec3::from_array(Arena::of(world.place).bell);
                    // Heard everywhere, from roughly the right side.
                    let from = ear + (bell - ear).clamp_length_max(5.0);
                    match e {
                        Event::OfferOpen { .. } => self.cues.play(Sfx::BellOpen, 1.0, from, 1.0),
                        Event::OfferEnter { player } => self.cues.play(Sfx::Tick, 0.8, place(*player), 1.3),
                        Event::OfferCross { player } => {
                            self.cues.play(Sfx::BellCross, 0.9, from, 1.0);
                            self.fx.joy(place(*player), fx::MINT);
                        }
                        _ => {
                            self.cues.play(Sfx::BellDone, 1.0, from, 1.0);
                            for s in &world.players {
                                self.fx.joy(flat(s.pos) + Vec3::Y, [1.0, 0.85, 0.35]);
                            }
                            self.cues.feel(Rumble::Medium);
                        }
                    }
                }
                // The bell speaks for itself, and a loss as soon as it is known to be one.
                Event::RunOver => self.owed = true,
                Event::Act { act } => {
                    // The next act is a step higher.
                    let ear = self.scene.camera.target;
                    self.cues.play(Sfx::DrumCall, 1.0, ear, if act > 1 { 1.06 } else { 1.0 });
                    self.cues.feel(Rumble::Medium);
                }
                // The stalls themselves tell, in `Stalls::show`: a guest may miss an event but never the state.
                Event::StallCut { .. } | Event::StallDown { .. } | Event::StallUp { .. } => {}
                Event::OfferClose { .. } | Event::Director(_) => {}
                Event::Picked { piece, .. } => {
                    if let Some(at) = find(piece) {
                        self.cues.play(Sfx::PickUp, 0.8, at, 1.0);
                    }
                }
                // Soft, and fainter the further off.
                Event::Joined { piece } => {
                    if let Some(at) = find(piece) {
                        self.cues.play(Sfx::Join, 0.6, at, 1.0);
                    }
                }
                Event::Drummed { piece } => {
                    if let Some(at) = find(piece) {
                        self.cues.play(Sfx::DrumPulse, 0.7, at, 1.0);
                    }
                }
                Event::Horn => {
                    // Until the beam sets off.
                    self.cues.warn(Sfx::TrainHorn, 1.0, self.scene.camera.target, 1.0, tune::TUNNEL_WARNING)
                }
                Event::Beam { .. } => self.cues.play(Sfx::Beam, 0.9, self.scene.camera.target, 1.0),
                Event::Overboard { .. } => self.cues.play(Sfx::Overboard, 0.9, self.scene.camera.target, 1.0),
                Event::BellStruck { .. } => {
                    let bell = Vec3::from_array(Arena::of(world.place).bell);
                    self.cues.play(Sfx::BellStruck, 1.0, bell, 1.0);
                    self.cues.play(Sfx::BellWave, 0.8, bell, 1.0);
                }
                Event::Crumbled { pos, .. } => {
                    self.fx.crumble(flat(pos));
                    self.cues.crumble(crumbled, flat(pos));
                    crumbled += 1;
                }
                // Who is on its way home, every piece says by itself.
                Event::Homeward { .. } => {}
                Event::TunnelIn | Event::BellHit { .. } | Event::PlayerLeft { .. } => {}
                Event::RamOver { .. } | Event::Flung { .. } | Event::Slammed { .. } | Event::Shoved { .. } => {}
                // Seen by what the part itself is at: a guest may miss the word of it.
                Event::Thrown { .. } | Event::CameDown { .. } => {}
                Event::Bumped { player, piece, at, hard, rolled } => self.bump(world, (player as usize, me), piece, at, hard, rolled),
            }
        }
        match cuts {
            0 => {}
            1 => self.cues.feel(Rumble::Light),
            _ => self.cues.feel(Rumble::Medium),
        }
    }

    /// A shoulder into somebody, or a foot against something small. Seen, heard and felt, and nothing about it looks or sounds like being hurt: no
    /// flash, no stumble of the samurai, and the camera stays as it is.
    fn bump(&mut self, world: &World, (k, me): (usize, usize), piece: PieceId, at: Vec2, hard: f32, rolled: bool) {
        let (Some(s), Some(wait)) = (world.players.get(k), self.bump_wait.get_mut(k)) else { return };
        let there = world.pieces.iter().find(|p| p.id == piece);
        let small = there.is_some_and(|p| !matches!(p.shape, Shape::Whole | Shape::Upper | Shape::Legs));
        // The rules leave as long between two. This is for the word of one that comes twice, and pictures are not ticks.
        let ready = |w: f32| w <= 2.0 * DT;
        if !ready(wait[0]) || (small && !ready(wait[1])) {
            return;
        }
        wait[small as usize] = tune::BUMP_REST;
        let from = flat(at) + Vec3::Y * 0.8;
        if small {
            return self.cues.tap(ground(from), k == me);
        }
        let (kind, shape) = there.map_or((ZombieKind::Shuffler, Shape::Whole), |p| (p.kind, p.shape));
        self.cues.thud(&cues::Bump { hard, rolled, kind, shape, own: k == me }, from);
        self.fx.puff(ground(from), if rolled { 0.6 } else { 0.25 }, Vec3::ZERO);
        let body = there.map_or(at, |p| p.pos);
        let way = flat(body - s.pos).try_normalize().unwrap_or(heading(s.yaw));
        let force = lerp(0.65, 1.0, span(tune::BUMP_FROM, 6.0, hard)) * if rolled { 1.4 } else { 1.0 };
        self.heroes[k].shoulder(way, force);
        if let Some(a) = self.actors.iter_mut().find(|a| a.id == piece) {
            a.shoved(way, force);
        }
    }

    /// One more hit for this samurai's swing: how many went before it.
    fn tally(&mut self, player: u8) -> u32 {
        let n = &mut self.landed[player as usize % MAX_PLAYERS];
        *n += 1;
        *n - 1
    }

    /// Puts everybody on.
    fn show(&mut self, world: &World, me: Option<usize>, dt: f32) {
        self.keep_time(world, dt);
        let focus = me.and_then(|m| world.players.get(m)).map_or(self.scene.camera.target, |s| flat(s.pos));
        self.scene.focus = focus;
        self.show_heroes(world, dt);
        self.show_pieces(world, me, focus, dt);
        let past = self.over.unwrap_or(0.0);
        let jolt = self.stalls.show(world, me, past, self.time, dt, &mut self.scene, &mut self.fx, &mut self.cues);
        if let Some(j) = jolt {
            self.camera.shake(j.shake);
            self.cues.feel(j.rumble);
        }
        self.fx.update(self.scene.camera.target, self.time, dt);
        self.fx.draw(&mut self.scene);
        // Sparks and dust right on a samurai are thinned: they would take its colour with them.
        for p in &mut self.scene.sprites {
            let at = Vec2::new(p.pos.x, p.pos.z);
            let near = world.players.iter().map(|s| s.pos.distance(at)).fold(f32::MAX, f32::min);
            p.color[3] *= 1.0 - 0.5 * span(1.6, 0.9, near);
        }
    }

    fn keep_time(&mut self, world: &World, dt: f32) {
        let now = world.tick as f32 * DT;
        // The rules' clock stops with the run, and this one with it. If it stops for want of news, this one runs on for a moment and waits there:
        // put back to where the rules are, all that goes by it would jump back too, and again as soon as it had run on.
        if world.over.is_none() {
            self.clock += dt;
        }
        let ahead = (self.clock - now).min(0.2);
        self.clock = if ahead < -0.2 { now } else { now + ahead * (1.0 - chase(5.0, dt)) };
        self.tick = world.tick;
    }

    /// The clock that whoever breathes, hops and twitches goes by. The rules' stops with the run, breathing does not.
    fn breath(&self) -> f32 {
        self.clock + self.over.unwrap_or(0.0)
    }

    fn show_heroes(&mut self, world: &World, dt: f32) {
        let standing = |s: &Samurai| s.connected && !matches!(s.stance, Stance::Down { .. } | Stance::Stumble { .. });
        for (k, s) in world.players.iter().enumerate().take(MAX_PLAYERS) {
            let near = |o: &&Samurai| o.pos.distance(s.pos) <= tune::RESCUE_RANGE;
            let others = || world.players.iter().enumerate().filter(move |(i, _)| *i != k).map(|(_, o)| o);
            let hauling = others().filter(|o| o.rescue > 0.0 && standing(s)).find(near).map(|o| flat(o.pos));
            let helper = others().filter(|o| s.rescue > 0.0 && standing(o)).find(near).map(|o| flat(o.pos));
            let threat = world
                .pieces
                .iter()
                .filter(|p| p.pos.distance_squared(s.pos) < 36.0)
                .min_by(|a, b| a.pos.distance_squared(s.pos).total_cmp(&b.pos.distance_squared(s.pos)))
                .map(|p| flat(p.pos));
            let cheer = if world.over == Some(End::Bell) { finale::cheer(self.over.unwrap_or(0.0)) } else { 0.0 };
            let scenery = Scenery { dt, time: self.time, hauling, helper, threat, cheer, place: world.place };
            self.beats.clear();
            let hero = &mut self.heroes[k];
            hero.update(s, &self.samurai[k], &scenery, &mut self.beats);
            for b in self.beats.drain(..) {
                match b {
                    Beat::Step { at, weight } => {
                        self.fx.puff(at, 0.12 + 0.25 * weight, Vec3::ZERO);
                        self.cues.play(Sfx::StepSoft, 0.30 + 0.25 * weight, at, 1.0);
                    }
                    Beat::Scrape { at } => self.fx.sparks(at),
                }
            }
            if matches!(s.stance, Stance::Roll { t, .. } if t < hero::rolling(world.place)) && self.frame.is_multiple_of(3) {
                self.fx.puff(flat(s.pos), 0.2, Vec3::ZERO);
            }
            // Protection: a quick cool shimmer, hurrying as it runs out.
            let rate = if s.shield < 0.5 { 34.0 } else { 17.0 };
            let shimmer = if s.shield > 0.0 { (0.13 + 0.09 * (self.time * rate).sin()) * span(0.0, 0.2, s.shield) } else { 0.0 };
            let look = HeroLook {
                colour: COLOURS[k],
                glow: [0.45 * shimmer, 0.85 * shimmer, 1.25 * shimmer],
                lift: paint::LIFT[k],
                opacity: match s.stance {
                    Stance::Away { .. } => hero.presence(s),
                    _ if s.connected => 1.0,
                    _ => 0.45,
                },
            };
            let presence = hero.presence(s);
            if presence > 0.0 {
                hero.draw(&self.samurai[k], &look, &mut self.scene);
            }
            if hero.ribbon.len() >= 2 {
                let mut points = self.spare.pop().unwrap_or_default();
                points.extend(hero.ribbon.iter().map(|p| (p.inner, p.tip)));
                let c = COLOURS[k];
                let hot = hero.hot;
                let newest = hero.ribbon.last().map_or(0.0, |p| p.age);
                // Kept thin where samurai stand shoulder to shoulder, or their swings bury one another.
                let others = world.players.iter().enumerate().filter(|(j, _)| *j != k);
                let near = others.map(|(_, o)| o.pos.distance(s.pos)).fold(f32::MAX, f32::min);
                let color = [0, 1, 2].map(|i| lerp(lerp(c[i], 1.0, 0.45), 1.0, hot));
                let alpha = (0.70 + 0.30 * hot) * (1.0 - span(0.0, hero.ribbon_life, newest)) * (1.0 - 0.5 * span(5.0, 3.0, near));
                self.scene.trails.push(Trail { points, color, alpha });
            }
            let radius = if matches!(s.stance, Stance::Down { .. }) { 0.75 } else { 0.55 };
            if presence > 0.0 {
                self.blob(s.pos, radius, 0.42 * presence * (1.0 - span(0.0, 2.0, s.y) * 0.6));
            }
        }
    }

    fn blob(&mut self, at: Vec2, radius: f32, alpha: f32) {
        self.scene.decals.push(Decal {
            shape: DecalShape::Blob,
            pos: flat(at),
            yaw: 0.0,
            size: Vec2::splat(radius),
            color: [0.02, 0.015, 0.07, alpha],
            fill: 0.0,
            dashed: false,
        });
    }

    /// New pieces are cut from old ones: find who each came from and let it carry on from there.
    fn recast(&mut self, world: &World) {
        /// Halves farther apart than this did not visibly meet.
        const JOIN_REACH: f32 = 5.0;
        let known = self.actors.len();
        for (i, p) in world.pieces.iter().enumerate() {
            if self.actors.get(i).is_some_and(|a| a.id == p.id) || self.actors.iter().any(|a| a.id == p.id) {
                continue;
            }
            // Counted leg by leg, so that a pair is known to have had each of its two.
            let own = p.parts.singly();
            let from =
                self.actors[..known].iter().find(|a| a.origin == p.origin && a.kind_of(p.parts) == p.kind && a.parts.singly().has(own));
            let new = match from {
                Some(whole) => Actor::parted(whole, p),
                None => Actor::new(p),
            };
            self.actors.push(new);
        }
        for (i, p) in world.pieces.iter().enumerate() {
            let at = if self.actors.get(i).is_some_and(|a| a.id == p.id) { Some(i) } else { self.actors.iter().position(|a| a.id == p.id) };
            let Some(at) = at else { continue };
            let a = &mut self.actors[at];
            a.seen = self.frame;
            // A part taken over from a stranger wears the stranger's clothes no longer.
            a.origin = p.origin;
            if a.parts != p.parts {
                if a.parts.singly().has(p.parts.singly()) {
                    a.keep(p);
                } else if a.shape == Shape::Whole && p.shape == Shape::Whole {
                    // On its feet already: it goes on with what it is at, and gets its limbs on the way.
                    let (body, mut had, mut limbs) = (a.pos, a.parts, Vec::new());
                    loop {
                        let gone = |b: &&Actor| p.parts.has(b.parts) && !had.any(b.parts) && !world.pieces.iter().any(|q| q.id == b.id);
                        let near = |b: &&Actor| b.pos.distance_squared(body) < JOIN_REACH * JOIN_REACH;
                        let apart = |b: &&Actor| b.pos.distance_squared(body);
                        let all = self.actors.iter().filter(gone).filter(near);
                        let Some(b) = all.min_by(|x, y| apart(x).total_cmp(&apart(y))) else { break };
                        had = had.with(b.parts);
                        limbs.push(Fit::new(b.parts, &b.at, &b.turn));
                    }
                    self.actors[at].take_on(p, limbs);
                } else {
                    // Put together: the other half is the one that has just gone and fits what this one had not got, one of its own kind
                    // before a stranger. Found from the pieces themselves, so that a guest who missed the event sees it too.
                    let a = &self.actors[at];
                    let gone = |b: &&Actor| {
                        let (made, had, has) = (p.parts.singly(), a.parts.singly(), b.parts.singly());
                        made.has(has) && !had.any(has) && !world.pieces.iter().any(|q| q.id == b.id)
                    };
                    let apart = |b: &&Actor| b.pos.distance_squared(a.pos);
                    // The legs of a whole one say themselves of what kind they are.
                    let stranger = |b: &Actor| b.kind != if b.shape == Shape::Legs { p.legs } else { p.kind };
                    let order = |x: &&Actor, y: &&Actor| stranger(x).cmp(&stranger(y)).then(apart(x).total_cmp(&apart(y)));
                    let other = self.actors.iter().filter(gone).min_by(order);
                    let mut made = match other {
                        Some(b) if apart(&b) < JOIN_REACH * JOIN_REACH => Actor::joined(a, b, p),
                        _ => Actor::new(p),
                    };
                    made.seen = self.frame;
                    self.actors[at] = made;
                }
            }
            // Same order as the world from here on.
            if at != i && i < self.actors.len() {
                self.actors.swap(at, i);
            }
        }
        let frame = self.frame;
        self.actors.retain(|a| a.seen == frame);
    }

    fn show_pieces(&mut self, world: &World, me: Option<usize>, focus: Vec3, dt: f32) {
        self.recast(world);
        self.said.clear();
        // The rules stand still from the end on, and leave what was announced where it was. Nothing comes of that any more.
        let goes_on = world.over.is_none();
        if me.is_some() && goes_on {
            let how = signs::How { second: self.second_palette, calm: self.reduced_motion };
            signs::draw(world, Vec2::new(focus.x, focus.z), how, &mut self.scene.decals, &mut self.said);
        }
        let mut prey = [Vec3::ZERO; MAX_PLAYERS];
        for (k, s) in world.players.iter().enumerate().take(MAX_PLAYERS) {
            prey[k] = flat(s.pos) + Vec3::Y * s.y;
        }
        let prey = &prey[..world.players.len().min(MAX_PLAYERS)];
        let arena = Arena::of(world.place);
        let ground = world.ground();
        let mut actors = std::mem::take(&mut self.actors);
        let ear = me.and_then(|m| world.players.get(m)).map_or(self.scene.camera.target, |s| flat(s.pos));
        let mut patter: Option<Vec3> = None;
        let mut ashes = 0;
        let clock = self.breath();
        let clock_before = std::mem::replace(&mut self.breathed, clock);
        // Whose hand somebody is in, if that is a Lobber's. Those come last: by then the hand is where it is in this picture.
        let holder = |p: &Piece| match p.mind {
            Mind::Held { by } => world.pieces.iter().position(|q| q.id == by && q.kind == ZombieKind::Lobber),
            _ => None,
        };
        let all = || 0..actors.len().min(world.pieces.len());
        let order: Vec<usize> = {
            let (first, last): (Vec<_>, Vec<_>) = all().partition(|&n| holder(&world.pieces[n]).is_none());
            first.into_iter().chain(last).collect()
        };
        for n in order {
            let p = &world.pieces[n];
            let up = |held: &Piece| (held.y / tune::HOLD_HEIGHT).clamp(0.0, 1.0);
            let hand = holder(p).and_then(|h| {
                let (a, q) = (actors.get(h)?, &world.pieces[h]);
                Some(a.grip(&self.zombies[rig::body(rig::halves(q))], up(p)))
            });
            let load = if p.kind == ZombieKind::Lobber {
                let held = world.pieces.iter().position(|q| matches!(q.mind, Mind::Held { by } if by == p.id));
                held.and_then(|q| Some((up(&world.pieces[q]), actors.get(q)?.middle())))
            } else {
                None
            };
            let a = &mut actors[n];
            let rest = self.rests.get(n).copied().flatten();
            let rig = &self.zombies[rig::body(rig::halves(p))];
            let homeward = p.homeward && matches!(p.mind, Mind::Roam) && goes_on;
            if a.bound_for_home(homeward) && self.set_out.iter().all(|s| s.0 != p.id) {
                // While the game stands still nobody is taken off by their time, and a host could name others for ever: then the first one goes.
                if self.set_out.len() >= tune::CEILING {
                    self.set_out.remove(0);
                }
                self.set_out.push((p.id, 0.0));
                a.perk_up();
                let at = flat(p.pos);
                if at.distance(ear) < 14.0 {
                    let way = heading(p.yaw);
                    self.fx.puff(at - way * 0.2, 0.35, way * -2.0);
                }
                // Of all that leave at once only the nearest is heard.
                if patter.is_none_or(|l| at.distance(ear) < l.distance(ear)) {
                    patter = Some(at);
                }
            }
            let mut climb = 0.0f32;
            if matches!(p.shape, Shape::Whole | Shape::Legs | Shape::Leg) {
                for b in &arena.barriers {
                    let d = p.pos.distance(p.pos.clamp(b.min, b.max));
                    climb = climb.max(b.height * smooth(1.0 - d / 0.6));
                }
            }
            self.thuds.clear();
            let carrying = p.kind == ZombieKind::Hugger && world.pieces.iter().any(|q| matches!(q.mind, Mind::Held { by } if by == p.id));
            let far = flat(p.pos).distance(focus);
            // The nearest samurai: a zombie by one is awake, and stands back in the dark if it is not attacking.
            let beside = world.players.iter().filter(|s| s.connected).map(|s| s.pos.distance(p.pos)).fold(f32::MAX, f32::min);
            let dozing = world.place == sev_sim::Place::Bath
                && load.is_none()
                && p.shape == Shape::Whole
                && steam_at(world.score.ticks, p.pos) >= tune::STEAM_HIDES
                && beside > if a.dozing { 2.8 } else { 3.4 };
            a.update(p, rig, &Around { dt, clock, clock_before, prey, climb, carrying, load, hand, rest, dozing }, &mut self.thuds);
            // The line as announced; as long as the rules do not announce this one, as they have it for themselves.
            let announced = signs::is_announced(world, p);
            let way = charge_of(p, ground).filter(|_| !announced);
            let off = signs::bounced(a, world).unwrap_or_else(|| a.bounced(way.as_ref().map(|c| (c.path.points(), c.gone))));
            if let Some((at, into)) = off {
                let at = flat(at + into * sev_sim::cut::radius_of(p.shape)) + Vec3::Y * 0.3;
                self.fx.bounce(at, flat(-into));
                self.cues.bounce(at);
            }
            // Whoever is at a samurai's elbow without attacking steps back into the dark, so that the samurai stands out.
            let attacking = matches!(p.mind, Mind::WindUp { .. } | Mind::Strike { .. });
            let want = smooth(span(2.2, 1.5, beside));
            a.hush = if attacking { 0.0 } else { a.hush + (want - a.hush) * chase(10.0, dt) };
            let mut look = Look { yaw: p.yaw, shadow: far < 16.0, down: lying(p), hush: a.hush, ..Look::default() };
            if let Some(s) = me.and_then(|m| world.players.get(m)) {
                let (time, second) = (self.time, self.second_palette);
                let from = self.scene.decals.len();
                warn(p, a, way.as_ref(), far, focus, time, second, &mut look, &mut self.scene.decals);
                if announced || !goes_on {
                    self.scene.decals.truncate(from);
                }
                a.signs = from..self.scene.decals.len();
                // Nobody gets to hide the player from themselves. An attacker stays solid enough to read.
                let most = if matches!(p.mind, Mind::WindUp { .. } | Mind::Strike { .. }) { 0.35 } else { 0.68 };
                let hidden = cover(p, flat(s.pos) + Vec3::Y * (s.y + 0.9), self.scene.camera.eye);
                a.fade += (most * hidden - a.fade) * chase(9.0, dt);
                look.fade = a.fade;
            }
            // Daylight: what is left of them pales and goes, with a breath of ash as it begins and another half way.
            let gone = rest.map_or(0.0, finale::ash);
            if gone > 0.0 {
                let was = rest.map_or(0.0, |t| finale::ash(t - dt));
                let from = a.middle();
                if was <= 0.0 {
                    self.cues.crumble(ashes, from);
                    ashes += 1;
                }
                if was <= 0.0 || was < 0.5 && gone >= 0.5 {
                    self.fx.ash(from, sev_sim::cut::radius_of(p.shape), p.shape == Shape::Whole);
                }
                look.flash = 0.45 * smooth(gone);
                look.fade = look.fade.max(gone);
                look.edge = [0.0; 4];
            }
            for t in self.thuds.drain(..) {
                match t {
                    Thud::Landed { at, speed } => {
                        if world.place == sev_sim::Place::Bath {
                            self.bath.splash(at);
                        }
                        if far < 14.0 {
                            self.fx.puff(at, span(1.0, 6.0, speed) * 0.7, Vec3::ZERO);
                        }
                        self.cues.play(Sfx::Land, 0.30 * span(0.5, 5.0, speed), at, 1.35);
                    }
                    Thud::Flop { at, weight } => {
                        if far < 14.0 {
                            self.fx.puff(at, 0.7 * weight, Vec3::ZERO);
                        }
                        self.cues.play(Sfx::Land, 0.8 * weight, at, 0.85);
                    }
                    // On until about when it is down.
                    Thud::Flies { at } => self.cues.whoosh(at + Vec3::Y),
                    Thud::CameDown { at } => {
                        if far < 14.0 {
                            self.fx.puff(at, 0.9, Vec3::ZERO);
                        }
                        self.cues.comes_down(at);
                    }
                    Thud::Hop { at } => {
                        if far < 7.0 {
                            self.cues.play(Sfx::Jump, 0.14, at, 1.5);
                        }
                    }
                    Thud::Step { at, weight } => {
                        if weight > 0.5 && far < 13.0 {
                            self.fx.puff(at, 0.25 * weight, Vec3::ZERO);
                        }
                        if far < 9.0 {
                            let pitch = match a.legs {
                                ZombieKind::Rammer => 0.55,
                                ZombieKind::Shuffler => 0.75,
                                ZombieKind::Lobber => 1.0,
                                _ => 1.15,
                            };
                            self.cues.play(Sfx::StepSoft, 0.16 * weight, at, pitch);
                        }
                    }
                }
            }
            // Out of puff.
            if p.kind == ZombieKind::Sprinter
                && p.shape == Shape::Whole
                && matches!(p.mind, Mind::Recover { .. })
                && self.frame.is_multiple_of(9)
            {
                if let Some(at) = a.joint(J::Jaw) {
                    self.fx.steam(at + heading(p.yaw) * 0.35, heading(p.yaw));
                }
            }
            if let Mind::Arrive { t } = p.mind {
                let k = 1.0 - span(0.7, 1.2, t);
                let at = flat(p.pos) - heading(p.yaw) * 0.3;
                self.scene.lights.push(PointLight { pos: at + Vec3::Y * 0.7, radius: 4.0, color: [0.9 * k, 0.4 * k, 1.6 * k] });
                self.scene.sprites.push(Sprite {
                    shape: SpriteShape::Glow,
                    pos: at + Vec3::Y * 0.4,
                    size: 2.6,
                    rot: 0.0,
                    color: [0.6, 0.25, 1.0, 0.45 * k],
                    additive: true,
                });
                if self.frame.is_multiple_of(4) {
                    self.fx.gate(at, false);
                }
            }
            // What is about to be thrown, and what is in the air, stands out as whoever throws it does.
            let menace = match (p.mind, holder(p).map(|h| world.pieces[h].mind)) {
                (Mind::Thrown { .. }, _) => 1.0,
                (_, Some(Mind::WindUp { attack: AttackKind::Throw, t, .. })) => ramp(0.0, 0.16, t),
                _ => 0.0,
            };
            if menace > 0.0 {
                let band = attack_shape(AttackKind::Throw, ZombieKind::Lobber).0;
                look.menace = menace;
                look.glow = fx::glow_of(band, self.second_palette).map(|c| c * 0.30 * menace);
                edge(&mut look, band, self.second_palette);
            }
            let from = self.scene.instances.len();
            if gone < 1.0 {
                a.draw(rig, &look, &mut self.scene);
            }
            a.drawn = from..self.scene.instances.len();
            if let Mind::Drum { t } = p.mind {
                pulse(p, t, &mut self.scene.decals);
            }
            let (r, middle) = match p.shape {
                // The wider of its two halves.
                Shape::Whole if p.kind == ZombieKind::Rammer => (0.66, p.pos),
                Shape::Whole => (0.5, p.pos),
                Shape::Legs => (if p.kind == ZombieKind::Rammer { 0.48 } else { 0.40 }, p.pos),
                Shape::Leg => (0.30, Vec2::new(a.middle().x, a.middle().z)),
                Shape::Upper => (0.55, Vec2::new(a.middle().x, a.middle().z)),
                Shape::Arm | Shape::Sleeve => (0.32, Vec2::new(a.middle().x, a.middle().z)),
                _ => (0.24, Vec2::new(a.middle().x, a.middle().z)),
            };
            if !matches!(p.mind, Mind::Arrive { t } if t < 0.7) {
                let high = (a.middle().y - 0.6).max(0.0);
                // What is thrown at somebody has a shadow to go by, however high it is.
                let deep = if matches!(p.mind, Mind::Thrown { .. }) { 0.55 } else { 0.40 / (1.0 + high) };
                self.blob(middle, r, deep * (1.0 - gone));
            }
        }
        self.actors = actors;
        if let Some(at) = patter.filter(|at| at.distance(ear) <= 12.0) {
            self.cues.patter(at);
        }
        self.set_out.iter_mut().for_each(|s| s.1 += dt);
        self.set_out.retain(|s| s.1 < SETS_OUT_AGAIN);
    }

    /// Things drawn for the players rather than of them.
    fn dress(&mut self, world: &World, me: usize, dt: f32) {
        let ring = |scene: &mut Scene, at: Vec2, r: f32, thickness: f32, c: [f32; 3], a: f32, fill: f32| {
            let color = [c[0], c[1], c[2], a];
            scene.decals.push(Decal {
                shape: DecalShape::Ring { thickness },
                pos: flat(at),
                yaw: 0.0,
                size: Vec2::splat(r),
                color,
                fill,
                dashed: false,
            });
        };
        let won = world.over == Some(End::Bell);
        for (k, s) in world.players.iter().enumerate().take(MAX_PLAYERS) {
            if won || !matches!(s.stance, Stance::Down { .. }) {
                continue;
            }
            let gold = [1.0, 0.82, 0.35];
            if s.rescue > 0.0 {
                ring(&mut self.scene, s.pos, 1.15, 0.20, gold, 0.95, s.rescue);
                for (j, o) in world.players.iter().enumerate() {
                    if j != k && o.pos.distance(s.pos) <= tune::RESCUE_RANGE && !matches!(o.stance, Stance::Down { .. }) {
                        ring(&mut self.scene, o.pos, 0.85, 0.15, gold, 0.9, s.rescue);
                    }
                }
            } else {
                // Stand in here to help.
                let pulse = 0.5 + 0.5 * (self.time * 4.0).sin();
                ring(&mut self.scene, s.pos, tune::RESCUE_RANGE, 0.07, COLOURS[k], 0.30 + 0.25 * pulse, 1.0);
            }
        }
        self.footing(world, me);
        self.passage(world);
        self.bath.show(world, self.time, dt, &mut self.scene, &mut self.cues);

        let (mut want, mut now) = (0.0, false);
        if let Some(s) = world.players.get(me).filter(|_| !won) {
            if matches!(s.stance, Stance::Down { .. }) {
                want = 0.9;
            } else if s.balance <= 1 {
                want = 0.35;
            }
            now = true;
        }
        self.peril += (want - self.peril) * chase(if now { 4.0 } else { 20.0 }, dt);
        self.jolt = (self.jolt - dt * 3.5).max(0.0);
        self.scene.post.peril = self.peril;
        self.scene.post.flash = self.jolt * 0.35;
    }

    /// Light at the feet of every samurai and a ring to stand in: solid, dashed, double and dotted, by seat.
    fn footing(&mut self, world: &World, me: usize) {
        for (k, s) in world.players.iter().enumerate().take(MAX_PLAYERS) {
            let own = usize::from(k == me);
            let c = COLOURS[k];
            // Off the ground the ring stays on it and gives a little.
            let lift = 1.0 - 0.45 * span(0.0, 1.2, s.y);
            let here = match s.stance {
                Stance::Away { .. } => self.heroes[k].presence(s),
                _ if s.connected => 1.0,
                _ => 0.4,
            };
            if here <= 0.0 {
                continue;
            }
            let (radius, deep) = paint::HOLLOW;
            // Shared between samurai who stand together, so that the floor under a huddle does not go black.
            let others = world.players.iter().enumerate().filter(|(j, _)| *j != k);
            let crowded: f32 = others.map(|(_, o)| span(4.0, 1.5, o.pos.distance(s.pos))).sum();
            self.blob(s.pos, radius, deep / (1.0 + crowded) * lift * here);
            let (radius, cover, bright) = paint::POOL;
            let warm = paint::dim(paint::mix(c, [1.0; 3], 0.55), bright);
            self.scene.decals.push(Decal {
                shape: DecalShape::Blob,
                pos: flat(s.pos),
                yaw: 0.0,
                size: Vec2::splat(radius),
                color: [warm[0], warm[1], warm[2], cover * lift * here],
                fill: 0.0,
                dashed: false,
            });
            let pale = paint::mix(c, [1.0; 3], paint::RING_PALE);
            let color = [pale[0], pale[1], pale[2], paint::RING_ALPHA[own] * lift * here];
            let radius = paint::RING_RADIUS * lerp(0.9, 1.0, lift);
            let thickness = paint::RING_THICKNESS[own];
            let at = flat(s.pos);
            let ring = |radius: f32, thickness: f32| Decal {
                shape: DecalShape::Ring { thickness },
                pos: at,
                yaw: 0.0,
                size: Vec2::splat(radius),
                color,
                fill: 1.0,
                dashed: false,
            };
            let first = self.scene.decals.len();
            // Rings are only drawn solid, so broken ones are laid out piece by piece. They do not turn with the feet.
            let mut broken = |count: usize, long: f32, wide: f32| {
                for i in 0..count {
                    let yaw = std::f32::consts::TAU * i as f32 / count as f32;
                    let along = yaw + std::f32::consts::FRAC_PI_2;
                    self.scene.decals.push(Decal {
                        shape: DecalShape::Lane,
                        pos: at + heading(yaw) * (radius - wide * 0.5) - heading(along) * (long * 0.5),
                        yaw: along,
                        size: Vec2::new(wide * 0.5, long),
                        color,
                        fill: 0.0,
                        dashed: false,
                    });
                }
            };
            match k {
                0 => self.scene.decals.push(ring(radius, thickness)),
                1 => broken(paint::RING_DASHES, std::f32::consts::TAU * radius / paint::RING_DASHES as f32 * paint::RING_DASH, thickness),
                2 => {
                    let line = thickness * 0.6;
                    self.scene.decals.push(ring(radius, line));
                    self.scene.decals.push(ring(radius - paint::RING_GAP, line));
                }
                _ => broken(paint::RING_DOTS, paint::RING_DOT, paint::RING_DOT),
            }
            // Which way it faces: a small pale chevron just outside the ring.
            let yaw = s.yaw;
            self.scene.decals.push(Decal {
                shape: DecalShape::Arrow,
                pos: at + heading(yaw) * (paint::RING_RADIUS + paint::FACING * 1.8),
                yaw,
                size: Vec2::splat(paint::FACING),
                color: [pale[0], pale[1], pale[2], color[3]],
                fill: 1.0,
                dashed: false,
            });
            // Both again over whoever stands on them.
            self.scene.crowns.extend_from_slice(&self.scene.decals[first..]);
        }
    }

    /// The open passage: which way, where in, where out, and a bell to look at.
    fn passage(&mut self, world: &World) {
        let arena = Arena::of(world.place);
        let Some(offer) = &world.offer else { return };
        let Some(p) = arena.passages.get(offer.passage as usize) else { return };
        let mid = (p.min + p.max) * 0.5;
        let half = (p.max - p.min) * 0.5;
        let axis = match p.axis {
            Axis::X => Vec2::X,
            Axis::Z => Vec2::Y,
        };
        let dir = if offer.from_max { -axis } else { axis };
        let long = half.dot(axis);
        let wide = half.dot(Vec2::ONE - axis);
        let (into, away) = (mid - dir * long, mid + dir * long);
        let yaw = dir.x.atan2(dir.y);
        let hurry = if offer.left < 3.0 { 0.65 + 0.35 * (self.time * 11.0).sin() } else { 1.0 };
        let fade = span(0.0, 0.4, tune::OFFER_TIME - offer.left).max(0.3) * hurry;
        let c = fx::MINT;
        let mut put = |shape, pos: Vec2, yaw: f32, size: Vec2, a: f32, fill: f32| {
            self.scene.decals.push(Decal { shape, pos: flat(pos), yaw, size, color: [c[0], c[1], c[2], a * fade], fill, dashed: false });
        };
        put(DecalShape::Chevrons, into, yaw, Vec2::new(wide - 0.25, long * 2.0), 0.55, 0.0);
        // In here: rings that keep going in. Out there: a bright bar to cross.
        let beat = (self.time * 0.9).fract();
        put(DecalShape::Shock, into - dir * 0.4, 0.0, Vec2::splat(1.7), 0.8, beat.max(0.01));
        put(DecalShape::Lane, away - dir * 0.15, yaw, Vec2::new(wide - 0.1, 0.55), 0.95, 1.0);
        let y = Vec3::Y * 0.9;
        self.scene.lights.push(PointLight { pos: flat(into) + y, radius: 5.0, color: [0.25 * fade, 1.0 * fade, 0.75 * fade] });
        self.scene.lights.push(PointLight { pos: flat(away) + y, radius: 6.0, color: [0.35 * fade, 1.3 * fade, 0.95 * fade] });
        let bell = Vec3::from_array(arena.bell);
        let ring = 0.5 + 0.5 * (self.time * 5.0).sin();
        self.scene.lights.push(PointLight { pos: bell - Vec3::Y * 0.5, radius: 6.0, color: [1.5, 1.05, 0.45] });
        self.scene.sprites.push(Sprite {
            shape: SpriteShape::Glow,
            pos: bell,
            size: 3.2 + 0.8 * ring,
            rot: 0.0,
            color: [1.0, 0.72, 0.28, 0.35 + 0.2 * ring],
            additive: true,
        });
    }
}

/// The floor shape of whatever a piece is about to do, and the light it gives off as it commits.
/// `way` is the crooked one it is on, if it is on one.
#[allow(clippy::too_many_arguments)]
fn warn(
    p: &Piece,
    a: &Actor,
    way: Option<&Charge>,
    far: f32,
    focus: Vec3,
    time: f32,
    second: bool,
    look: &mut Look,
    decals: &mut Vec<Decal>,
) {
    // What comes back off a wall matters where it passes, not where it sets off.
    let far = way.map_or(far, |c| far.min(signs::distance_to(c.path.points(), Vec2::new(focus.x, focus.z))));
    // Full strength where it matters, fainter beyond.
    let near = lerp(1.0, 0.32, span(9.0, 13.0, far));
    if far > 24.0 {
        return;
    }
    match p.mind {
        Mind::WindUp { attack, t, total } => {
            let (band, shape) = attack_shape(attack, p.kind);
            let u = (t / total).clamp(0.0, 1.0);
            let alpha = 0.85 * near * span(0.0, 0.08, t);
            match (way, shape) {
                (Some(way), Footprint::Lane { half_width, .. }) => {
                    fx::way(way.path.points(), way.gone, half_width, band, u.max(0.01), alpha, second, decals)
                }
                _ => fx::telegraph(band, shape, a.mark, a.mark_aim, u.max(0.01), alpha, second, decals),
            }
            // Picked out from the crowd from the start; committed: a flare over the last moments.
            look.menace = ramp(0.0, 0.16, t);
            let k = 0.30 * look.menace + 0.85 * ramp(0.72, 1.0, u) * (0.8 + 0.2 * (time * 40.0).sin());
            look.glow = fx::glow_of(band, second).map(|c| c * k);
            look.flash = 0.35 * ramp(0.93, 1.0, u);
            edge(look, band, second);
        }
        // Once on its way is all it can hurt anybody.
        Mind::Strike { .. } if way.is_some() && a.spent => {}
        Mind::Strike { attack, t, total } => {
            let (band, shape) = attack_shape(attack, p.kind);
            let u = (t / total).clamp(0.0, 1.0);
            let long = total > 0.5;
            look.menace = 1.0;
            let fade = if long { lerp(0.75, 0.25, u) } else { 1.0 - 0.45 * u };
            // Whoever runs down its line leaves none of it behind: only what is still ahead is dangerous.
            let (at, shape) = match shape {
                Footprint::Lane { length, half_width } if is_charge(attack) => {
                    let along = Vec2::new(a.mark_aim.sin(), a.mark_aim.cos());
                    let gone = (p.pos - a.mark).dot(along).clamp(0.0, length);
                    (a.mark + along * gone, Footprint::Lane { length: length - gone, half_width })
                }
                _ => (a.mark, shape),
            };
            match (way, shape) {
                // What comes after a bounce is what nobody has in mind any more: it does not fade.
                (Some(way), Footprint::Lane { half_width, .. }) => {
                    fx::way(way.path.points(), way.gone, half_width, band, 1.0, 0.75 * near, second, decals)
                }
                _ => fx::telegraph(band, shape, at, a.mark_aim, 1.0, 0.9 * near * fade, second, decals),
            }
            look.glow = fx::glow_of(band, second).map(|c| c * if long { 0.28 } else { 0.9 });
            edge(look, band, second);
        }
        _ => {}
    }
}

/// The drummer's beat going out over the floor: one thin pale ring at a time, open and unfilled, so that nobody takes it for an
/// attack. Half a drummer reaches half as far.
fn pulse(p: &Piece, t: f32, decals: &mut Vec<Decal>) {
    let u = (t / zombie::BEAT).rem_euclid(1.0);
    let reach = if p.shape == Shape::Whole { 1.0 } else { 0.5 };
    // 11 m is how far its drumming is felt.
    let radius = lerp(0.7, 11.0 * reach, ease_out(u));
    decals.push(Decal {
        shape: DecalShape::Ring { thickness: 0.09 },
        pos: flat(p.pos),
        yaw: 0.0,
        size: Vec2::splat(radius),
        color: [1.0, 0.90, 0.66, 0.42 * (1.0 - u) * (1.0 - u * u)],
        fill: 1.0,
        dashed: false,
    });
}

/// How much of a fall is still to come, eased at both ends.
fn lying(p: &Piece) -> f32 {
    match p.mind {
        Mind::Tumble { t, total } | Mind::Tripped { t, total } => ramp(0.0, 0.2, t) * ramp(0.0, 0.25, total - t),
        _ => 0.0,
    }
}

fn edge(look: &mut Look, band: sev_sim::Band, second: bool) {
    let [r, g, b] = fx::edge_of(band, second);
    look.edge = [r, g, b, paint::MENACE_OUTLINE * look.menace];
}

fn ground(at: Vec3) -> Vec3 {
    v3(at.x, 0.0, at.z)
}

/// Which model nodes a mask shows, by name. For tests and tools.
#[doc(hidden)]
pub fn parts_of_node(name: &str) -> Option<Parts> {
    rig::node_part(name)
}

/// How much a body stands between the camera and `hero`: 0 clear, 1 right in the way.
fn cover(p: &Piece, hero: Vec3, eye: Vec3) -> f32 {
    let height = match p.shape {
        Shape::Whole => 1.1,
        Shape::Upper | Shape::Legs => 0.6,
        _ => return 0.0,
    };
    let sight = (eye - hero).normalize_or_zero();
    let to = flat(p.pos) + Vec3::Y * (p.y + height) - hero;
    let along = to.dot(sight);
    let aside = (to - sight * along).length();
    smooth(span(0.05, 0.45, along)) * smooth(span(1.05, 0.6, aside))
}
