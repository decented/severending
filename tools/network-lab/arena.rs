// Stationary-arc adapter. Unsupported charge/ram and non-flat paths panic.
use crate::window::{Key, Short};
fn crooked(a: AttackKind) -> Option<()> {
    assert!(matches!(a, AttackKind::Trip | AttackKind::AnkleGrab));
    None
}
fn secs(t: f32) -> u32 {
    ticks(t)
}
struct Line {
    ticks: u32,
}
struct Ram {
    half_width: f32,
}
fn line_of(_: &Piece, _: Ground) -> Option<Line> {
    None
}
fn ram_of(_: &Piece, _: Ground) -> Option<Ram> {
    None
}
fn radius_of(_: Shape) -> f32 {
    unreachable!()
}
mod ram {
    use super::*;
    pub fn comes_to_rest(_: &Samurai) -> Vec2 {
        unreachable!()
    }
    pub fn aside(_: Ground, _: Vec2, _: Vec2, _: f32, _: f32, _: &[Vec2; MAX_PLAYERS]) -> Vec2 {
        unreachable!()
    }
}
fn attack_shape(a: AttackKind, k: ZombieKind) -> (Band, Footprint) {
    assert_eq!(k, ZombieKind::Shuffler);
    let (radius, half_angle) = match a {
        AttackKind::Trip => TRIP_ARC,
        AttackKind::AnkleGrab => GRAB_ARC,
        _ => unreachable!(),
    };
    (Band::Low, Footprint::Arc { radius, half_angle })
}
#[derive(Clone, Copy, PartialEq)]
enum Scenario {
    Run,
    Stress,
}
#[derive(Clone)]
struct Config {
    place: Place,
    scenario: Scenario,
}
#[derive(Clone)]
pub struct World {
    pub tick: u32,
    pub players: Vec<Samurai>,
    pub pieces: Vec<Piece>,
}
impl World {
    fn ground(&self) -> Ground {
        Ground {
            place: Place::Fair,
            fallen: 0,
        }
    }
}
#[derive(Clone, Default)]
pub struct Extra {
    pub struck: u8,
    travel: f32,
    active: f32,
    recover: f32,
    flung: u8,
    ran_at: u32,
    slide: bool,
    hop_at: u32,
}
#[derive(Clone, Copy, Debug)]
pub struct Held {
    pub key: Key,
    pub k: usize,
    pub id: PieceId,
    pub attack: AttackKind,
    pub pshape: Shape,
    pub kind: ZombieKind,
    pub trip: bool,
    pub knock: Vec2,
    pub tick: u32,
}
#[derive(Clone)]
pub struct ArenaCase {
    pub world: World,
    config: Config,
    pub extra: Vec<Extra>,
    pub events: Vec<Event>,
    pub knockdown_tick: Option<u32>,
    pub last_blow: Option<FinalBlow>,
    pub reserve: Vec<Key>,
    pub wind: Vec<u32>,
    pub holds: Vec<Held>,
}
impl ArenaCase {
    fn ground(&self) -> Ground {
        self.world.ground()
    }
    fn run_down(&mut self, _: usize, _: AttackKind, _: f32, _: f32) {
        unreachable!()
    }
    fn run_ram(&mut self, _: usize, _: f32, _: f32) {
        unreachable!()
    }
    fn point_ram(&mut self, _: usize, _: f32) {
        unreachable!()
    }
    fn land_slam(&mut self, _: usize) {
        unreachable!()
    }
    // The lab measures the released rule, which waits for nobody once a wind-up has begun.
    fn waits_for_sight(&mut self, _: usize) -> Option<f32> {
        None
    }
    pub fn new(n: usize, k: Key, extra: u32, reserve: Vec<Key>) -> Self {
        let (timing, shape) = match k.kind {
            Short::HandGrab => (ANKLE_GRAB, Shape::Hand),
            Short::SleeveTrip => (TRIP, Shape::Sleeve),
        };
        let piece = Piece {
            id: k.piece,
            origin: 41,
            kind: ZombieKind::Shuffler,
            legs: ZombieKind::Shuffler,
            shape,
            parts: if shape == Shape::Hand {
                Parts::PALM_L.with(Parts::FINGERS_L)
            } else {
                Parts::ARM_L
            },
            pos: Vec2::ZERO,
            y: 0.,
            vel: Vec2::ZERO,
            vy: 0.,
            yaw: 0.,
            mind: Mind::WindUp {
                attack: k.kind.attack(),
                t: 0.,
                total: timing.wind + DT * extra as f32,
            },
            aim: 0.,
            target: k.target,
            phase: 0.,
            born_swing: 0,
            timer: 0.,
            timer2: 0.,
            homeward: false,
        };
        Self {
            world: World {
                tick: 0,
                pieces: vec![piece],
                players: vec![standing(); n],
            },
            config: Config {
                place: Place::Fair,
                scenario: Scenario::Run,
            },
            extra: vec![Extra {
                active: timing.active,
                recover: timing.recover,
                ..Default::default()
            }],
            events: vec![],
            knockdown_tick: None,
            last_blow: None,
            reserve,
            wind: vec![k.wind],
            holds: vec![],
        }
    }
}
include!(".build/engine.inc");
pub struct Reference {
    pub world: World,
    config: Config,
    pub extra: Vec<Extra>,
    pub events: Vec<Event>,
    pub knockdown_tick: Option<u32>,
    pub last_blow: Option<FinalBlow>,
}
impl Reference {
    fn ground(&self) -> Ground {
        self.world.ground()
    }
    pub fn from(a: &ArenaCase) -> Self {
        Self {
            world: a.world.clone(),
            config: a.config.clone(),
            extra: a.extra.clone(),
            events: a.events.clone(),
            knockdown_tick: a.knockdown_tick,
            last_blow: a.last_blow,
        }
    }
}
include!(".build/reference.inc");
