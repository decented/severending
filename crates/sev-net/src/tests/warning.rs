//! How much warning a partner gets of an announced attack, beside the host's, and how far the attacker they see is from where the host has it.
//!
//! One attack is staged at a time, by the real rules: somebody stands within reach of a samurai and is let go. The same attack is then played
//! again and again, with the samurai setting off a little later each time, until it is hurt. For the host that is done in the simulation
//! alone, for the partner through two phones and the network between them, from their thumb to the host's verdict.
//!
//! `SEV_NET_SEEDS=200 cargo test --release -p sev-net warning -- --nocapture` prints the tables; `SEV_WARNING_RAW=1` prints every attack too.

use super::made::Crowd;
use super::net::*;
use crate::rules::{Rules, Run};
use crate::session::Session;
use crate::wire::{pack_mv, unpack_mv};
use crate::Carrier;
use glam::Vec2;
use sev_sim::cut::{radius_of, shape_of};
use sev_sim::geom::{dir, is_free, left, yaw_of};
use sev_sim::mind::footprint_hits;
use sev_sim::tune::{
    Pace, HIT_PAD, HOP_LENGTH, LEG_RAM_GIRTH, RAM_GIRTH, RUN_SPEED, SAMURAI_RADIUS, STALL_DOWN,
};
use sev_sim::{
    attack_shape, charge_path, is_charge, Action, Arena, AttackKind, Band, Event, Footprint,
    Ground, Mind, Parts, Piece, PieceId, Place, PlayerInput, RunConfig, Scenario, Shape, Sight,
    Sim, Stall, Stance, World, ZombieKind, DT,
};
use std::cell::{Cell, RefCell};

mod fair;
mod places;

const HAND: Parts = Parts::PALM_L.with(Parts::FINGERS_L);
/// The one that attacks. It is the only zombie of the quiet scene, made into whatever is wanted.
const ATTACKER: PieceId = 1;
/// The partner's seat.
const PARTNER: usize = 1;
/// How long somebody takes from seeing it to setting off, in seconds, and how near is a touch, in metres: marks 4b, 4c and 5.
const REACTION: f64 = 0.35;
const TOUCH: f32 = 0.15;

// ------------------------------------------------------------------------------------------------------------------------------- what is staged

struct Attacker {
    name: &'static str,
    kind: ZombieKind,
    parts: Parts,
    attack: AttackKind,
    /// From how near and how far it sets about it: from where it would stop walking to the end of its reach.
    gap: (f32, f32),
    /// The samurai is running at it, flat out, from the moment it is let go.
    met: bool,
}

const ATTACKERS: [Attacker; 7] = [
    Attacker {
        name: "Sprinter's charge",
        kind: ZombieKind::Sprinter,
        parts: Parts::ALL,
        attack: AttackKind::Dash,
        gap: (4.0, 9.0),
        met: false,
    },
    Attacker {
        name: "Shuffler's swat",
        kind: ZombieKind::Shuffler,
        parts: Parts::ALL,
        attack: AttackKind::Swat,
        gap: (0.85, 1.35),
        met: false,
    },
    Attacker {
        name: "Boxer's punch",
        kind: ZombieKind::Boxer,
        parts: Parts::ALL,
        attack: AttackKind::Jab,
        gap: (0.85, 2.2),
        met: false,
    },
    Attacker {
        name: "torso's headbutt",
        kind: ZombieKind::Shuffler,
        parts: Parts::HEAD_TORSO,
        attack: AttackKind::Headbutt,
        gap: (0.85, 1.2),
        met: false,
    },
    Attacker {
        name: "arm's swing",
        kind: ZombieKind::Shuffler,
        parts: Parts::ARM_L.with(HAND),
        attack: AttackKind::ArmSwing,
        gap: (0.75, 1.05),
        met: false,
    },
    Attacker {
        name: "handless arm's trip",
        kind: ZombieKind::Shuffler,
        parts: Parts::ARM_L,
        attack: AttackKind::Trip,
        gap: (0.64, 0.7),
        met: false,
    },
    Attacker {
        name: "hand's grab",
        kind: ZombieKind::Shuffler,
        parts: HAND,
        attack: AttackKind::AnkleGrab,
        gap: (0.62, 0.7),
        met: false,
    },
];

/// Somebody who is running already: has to stop first, or turn, and is near sooner. Only a charge finds them on its line still; whatever swings, they
/// have run past.
const MET: [Attacker; 1] = [Attacker {
    name: "Sprinter's charge at a runner",
    gap: (7.5, 9.0),
    met: true,
    ..ATTACKERS[0]
}];

/// Only the host's side of these is played. The partner's side of all that runs down a line is in `places.rs`.
const HOST_ONLY: [Attacker; 4] = [
    Attacker {
        name: "single leg's trip",
        kind: ZombieKind::Shuffler,
        parts: Parts::LEG_L,
        attack: AttackKind::Trip,
        gap: (0.7, 1.0),
        met: false,
    },
    Attacker {
        name: "single leg's hop",
        kind: ZombieKind::Sprinter,
        parts: Parts::LEG_L,
        attack: AttackKind::Hop,
        gap: (1.5, HOP_LENGTH),
        met: false,
    },
    Attacker {
        name: "crooked charge",
        kind: ZombieKind::Sprinter,
        parts: Parts::LEGS,
        attack: AttackKind::LegCharge,
        gap: (4.0, 9.0),
        met: false,
    },
    Attacker {
        name: "pair of legs' kick",
        kind: ZombieKind::Shuffler,
        parts: Parts::LEGS,
        attack: AttackKind::Kick,
        gap: (0.8, 1.0),
        met: false,
    },
];

/// One attack: who, from where, on whom, and which way out.
#[derive(Clone, Copy, Debug)]
struct Plan {
    seed: u64,
    scenario: Scenario,
    kind: ZombieKind,
    parts: Parts,
    attack: AttackKind,
    seat: usize,
    at: Vec2,
    from: Vec2,
    /// Straight aside from whatever runs or lunges, straight back from whatever swings.
    out: Vec2,
    /// Where the samurai is running until it sets off.
    run: Vec2,
    /// It is let go in the step after this one.
    tick: u32,
    /// So many pieces in the place, the others all harmless.
    pieces: usize,
    place: Place,
    /// Bit per stall that lies across its gap.
    fallen: u8,
    /// Among walls, stalls and water: it may do something else than is wanted there.
    anywhere: bool,
}

/// Room for a body of this radius, at this place and on, so far.
fn open(from: Vec2, way: Vec2, far: f32, r: f32) -> bool {
    let arena = Arena::fair();
    (0..=(far / 0.25).ceil() as u32).all(|i| {
        let p = from + way * (i as f32 * 0.25).min(far);
        let low = |min: Vec2, max: Vec2| p.distance(p.clamp(min, max)) < r;
        is_free(arena, p, r) && !arena.barriers.iter().any(|b| low(b.min, b.max))
    })
}

impl Plan {
    fn new(who: &Attacker, seed: u64, pieces: usize) -> Plan {
        let mut dice = Dice(seed.wrapping_mul(0x5851_f42d_4c95_7f2d) ^ who.attack as u64);
        let mut roll = |a: f32, b: f32| a + (b - a) * dice.unit() as f32;
        let (at, yaw, from) = loop {
            let at = Vec2::new(roll(-22.0, 22.0), roll(-15.0, 15.0));
            let yaw = roll(-3.1, 3.1);
            let gap = roll(who.gap.0, who.gap.1);
            let from = at - dir(yaw) * gap;
            let ways = [dir(yaw), left(yaw), -left(yaw)];
            if open(from, dir(yaw), gap, 0.9) && ways.iter().all(|w| open(at, *w, 2.5, 0.4)) {
                break (at, yaw, from);
            }
        };
        let lane = matches!(attack_shape(who.attack, who.kind).1, Footprint::Lane { .. });
        let aside = left(yaw) * if roll(0.0, 1.0) < 0.5 { 1.0 } else { -1.0 };
        Plan {
            seed,
            scenario: Scenario::Quiet,
            kind: who.kind,
            parts: who.parts,
            attack: who.attack,
            seat: PARTNER,
            at,
            from,
            out: if lane { aside } else { dir(yaw) },
            run: if who.met { -dir(yaw) } else { Vec2::ZERO },
            // Five seconds are enough for playback to settle. The phones drift past each other once in 35 ticks.
            tick: 300 + roll(0.0, 60.0) as u32,
            pieces,
            place: Place::Fair,
            fallen: 0,
            anywhere: false,
        }
    }
}

/// What the host had, tick by tick.
#[derive(Clone, Default)]
struct Log {
    /// The attacker and whom it is after, after tick 1, 2 and so on.
    ticks: Vec<(Piece, Vec2)>,
    /// The first tick of the wind-up, of the strike, and of what comes after.
    wound: Option<u32>,
    struck: Option<u32>,
    over: Option<u32>,
    hurt: Option<u32>,
    /// How late the host took its target to be as it began to wind up: by so many ticks the rules let it wind up longer.
    late: u8,
    /// It did something else than is wanted.
    other: bool,
    /// The furthest it was off its own line as it ran down it, and whether it had one.
    off_line: Option<f32>,
}

/// How far a place is from this line, in metres.
pub fn off_way(way: &sev_sim::Way, at: Vec2) -> f32 {
    let points = &way.points[..way.count as usize];
    let near = |w: &[Vec2]| {
        let on = w[1] - w[0];
        let share = ((at - w[0]).dot(on) / on.length_squared().max(1e-9)).clamp(0.0, 1.0);
        (w[0] + on * share).distance(at)
    };
    points.windows(2).map(near).fold(f32::MAX, f32::min)
}

/// How far the attacker is off the line it is running down in this world, if it is running and there is one.
fn off_its_line(world: &World) -> Option<f32> {
    let p = world.pieces.iter().find(|p| p.id == ATTACKER)?;
    let way = world.ways.iter().find(|w| w.piece == ATTACKER)?;
    matches!(p.mind, Mind::Strike { .. }).then(|| off_way(way, p.pos))
}

impl Log {
    fn piece(&self, tick: u32) -> &Piece {
        let last = self.ticks.len() - 1;
        &self.ticks[(tick.max(1) as usize - 1).min(last)].0
    }
    /// Where it was at this moment, between two ticks if need be.
    fn place(&self, at: f64) -> Vec2 {
        let tick = at.max(1.0) as u32;
        let (a, b) = (self.piece(tick).pos, self.piece(tick + 1).pos);
        a.lerp(b, (at - tick as f64) as f32)
    }
}

thread_local! {
    static PLAN: Cell<Option<Plan>> = const { Cell::new(None) };
    static LOG: RefCell<Log> = RefCell::default();
    /// The rule for longer wind-ups.
    static PACE: Cell<Pace> = const { Cell::new(sev_sim::tune::PACE) };
    /// Nothing gets through either way from this tick of the host's on, for so many seconds.
    static FADE: Cell<Option<(u32, f64)>> = const { Cell::new(None) };
}

/// The real simulation, with one attack staged in it and written down. What the phones are shown is kept beside it: a crowd, if there is one. The lines
/// on the floor and the longer wind-up are the rules' own.
struct Stage {
    sim: Sim,
    plan: Plan,
    shown: World,
    late: [u8; 4],
}

impl Stage {
    fn new(plan: Plan) -> Stage {
        let mut sim = Sim::new(RunConfig {
            seed: plan.seed,
            place: plan.place,
            ..config(plan.scenario)
        });
        // As far off as can be, the other samurai in one corner and the rest of the zombie in the next.
        let mut corners =
            [(-20.0, -14.0), (-20.0, 14.0), (20.0, -14.0), (20.0, 14.0)].map(Vec2::from);
        if plan.place == Place::Bath {
            corners = corners.map(|c| c * Vec2::new(0.975, 0.985));
        }
        sim.set_pace(PACE.get());
        corners.sort_by(|a, b| b.distance(plan.at).total_cmp(&a.distance(plan.at)));
        for (k, s) in sim.world_mut().players.iter_mut().enumerate() {
            s.pos = if k == plan.seat { plan.at } else { corners[0] };
        }
        if sim.world().pieces.is_empty() {
            sim.spawn_zombie(plan.kind, plan.from, 0.0);
        }
        let parts = [
            Parts::HEAD_TORSO,
            Parts::LEGS,
            Parts::ARM_L,
            Parts::ARM_R,
            HAND,
        ];
        let parts = parts
            .into_iter()
            .chain([Parts::PALM_R.with(Parts::FINGERS_R)]);
        for rest in parts.filter(|p| !plan.parts.singly().any(p.singly())) {
            let id = sim.spawn_zombie(plan.kind, corners[1], 0.0);
            let p = sim.world_mut().pieces.iter_mut().find(|p| p.id == id);
            let p = p.expect("it has just been put there");
            (p.parts, p.shape, p.origin) = (rest, shape_of(rest), ATTACKER);
        }
        let p = &mut sim.world_mut().pieces[0];
        assert_eq!(p.id, ATTACKER);
        (p.kind, p.parts, p.shape) = (plan.kind, plan.parts, shape_of(plan.parts));
        p.legs = p.kind;
        p.target = plan.seat as u8;
        while plan.pieces != CROWDED && sim.world().pieces.len() < plan.pieces {
            let n = sim.world().pieces.len() as f32;
            let at = Vec2::new((n * 1.7).sin() * 20.0, (n * 0.9).cos() * 14.0);
            sim.spawn_zombie(ZombieKind::Sprinter, at, n);
        }
        keep_down(sim.world_mut(), plan.fallen);
        LOG.set(Log::default());
        let mut stage = Stage {
            shown: sim.world().clone(),
            sim,
            plan,
            late: [0; 4],
        };
        stage.look();
        stage
    }

    fn look(&mut self) {
        let Stage {
            sim, plan, shown, ..
        } = self;
        shown.clone_from(sim.world());
        if plan.pieces == CROWDED {
            Crowd::Real.join(shown);
        }
    }

    fn step(&mut self, inputs: &[PlayerInput]) {
        let Stage {
            sim, plan, late, ..
        } = self;
        let before = sim.world().tick;
        let done = LOG.with_borrow(|l| l.over.is_some());
        let world = sim.world_mut();
        keep_down(world, plan.fallen);
        for p in world.pieces.iter_mut().skip(1) {
            p.mind = Mind::Arrive { t: 0.0 };
            // They walk as they arrive, and would push the samurai aside.
            let (off, clear) = (p.pos - plan.at, radius_of(p.shape) + SAMURAI_RADIUS + 0.5);
            if off.length() < clear {
                p.pos = plan.at + off.try_normalize().unwrap_or(Vec2::X) * clear;
            }
        }
        let p = &mut world.pieces[0];
        if before <= plan.tick {
            let yaw = yaw_of(plan.at - plan.from);
            (p.pos, p.yaw, p.aim, p.vel) = (plan.from, yaw, yaw, Vec2::ZERO);
        }
        if before <= plan.tick && plan.run != Vec2::ZERO {
            let s = &mut world.players[plan.seat];
            (s.pos, s.vel) = (plan.at, plan.run * RUN_SPEED);
        }
        let p = &mut world.pieces[0];
        if before == plan.tick {
            p.mind = Mind::Roam;
        } else if before < plan.tick || done {
            p.mind = Mind::Recover { t: 0.1, total: 1.0 };
        }
        sim.step(inputs);
        if matches!(sim.world().pieces[0].mind, Mind::WindUp { t: 0.0, .. }) {
            LOG.with_borrow_mut(|log| log.late = late[plan.seat]);
        }
        let world = sim.world();
        let hurts = |e: &Event| {
            let whom = match *e {
                Event::Hurt { player, piece, .. } | Event::Tripped { player, piece } => {
                    (player, piece)
                }
                _ => return false,
            };
            assert_eq!(whom, (plan.seat as u8, ATTACKER), "nobody else is there");
            true
        };
        let hurt = sim.events().iter().any(hurts);
        LOG.with_borrow_mut(|log| {
            let (tick, p) = (world.tick, &world.pieces[0]);
            assert!(p.id == ATTACKER && tick as usize == log.ticks.len() + 1);
            log.ticks.push((p.clone(), world.players[plan.seat].pos));
            match p.mind {
                Mind::WindUp { attack, .. } if !done => {
                    assert!(plan.anywhere || attack == plan.attack, "{attack:?}");
                    log.other |= attack != plan.attack;
                    log.wound.get_or_insert(tick);
                }
                Mind::Strike { .. } if !done => _ = log.struck.get_or_insert(tick),
                _ if log.struck.is_some() => _ = log.over.get_or_insert(tick),
                _ => {}
            }
            if hurt {
                log.hurt.get_or_insert(tick);
            }
            if let Some(off) = off_its_line(world) {
                log.off_line = Some(log.off_line.map_or(off, |o| o.max(off)));
            }
        });
        self.look();
    }
}

impl Run for Stage {
    fn step(&mut self, inputs: &[PlayerInput]) {
        Stage::step(self, inputs);
    }
    fn world(&self) -> &World {
        &self.shown
    }
    fn events(&self) -> &[Event] {
        self.sim.events()
    }
    fn set_here(&mut self, player: u8, here: bool) {
        self.sim.set_here(player, here);
    }
    fn set_late(&mut self, player: u8, ticks: u8) {
        self.late[player as usize] = ticks;
        self.sim.set_late(player as usize, ticks);
    }
    fn set_sight(&mut self, player: u8, late: u8, sight: Option<Sight>) {
        self.sim.set_sight(player as usize, late, sight);
    }
}

/// These stalls lie across their gaps and stay there.
fn keep_down(world: &mut World, fallen: u8) {
    for (i, stall) in world.stalls.iter_mut().enumerate() {
        if fallen >> i & 1 == 1 {
            *stall = Stall::Down { left: STALL_DOWN };
        }
    }
}

const STAGED: Rules = Rules {
    new_run: |_| Box::new(Stage::new(PLAN.get().expect("something is planned"))),
    step_samurai: sev_sim::step_among,
    give_way: sev_sim::bodies::give_way,
};

// ------------------------------------------------------------------------------------------------------------------------- the ways out of it

#[derive(Clone, Copy, PartialEq, Debug)]
enum Way {
    Step,
    Roll,
    /// Only over what is low.
    Jump,
}

const WAYS: [Way; 3] = [Way::Step, Way::Roll, Way::Jump];

impl Way {
    fn is_one(self, plan: &Plan) -> bool {
        self != Way::Jump || attack_shape(plan.attack, plan.kind).0 == Band::Low
    }
    fn mv(self, plan: &Plan) -> Vec2 {
        match self {
            Way::Jump => Vec2::ZERO,
            _ => unpack_mv(pack_mv(plan.out)),
        }
    }
    fn action(self) -> Option<Action> {
        match self {
            Way::Step => None,
            Way::Roll => Some(Action::Roll),
            Way::Jump => Some(Action::Jump),
        }
    }
}

/// The last of `lo..=hi` that is safe. For a step or a roll out of a straight attack whatever is later than one that is not is not either. A jump
/// can also be too early, and whoever keeps clear of a crooked charge can run into it after a bounce: those are looked for one by one from the
/// end. `None` if none is.
fn last_safe(by_halves: bool, lo: usize, hi: usize, safe: impl Fn(usize) -> bool) -> Option<usize> {
    if !by_halves {
        return (lo..=hi).rev().find(|n| safe(*n));
    }
    if !safe(lo) {
        return None;
    }
    let (mut good, mut bad) = (lo, hi + 1);
    while bad - good > 1 {
        let mid = (good + bad) / 2;
        *(if safe(mid) { &mut good } else { &mut bad }) = mid;
    }
    Some(good)
}

/// The attack in the simulation alone, with the samurai setting off in this tick, or not at all.
fn played(plan: &Plan, start: Option<(u32, Way)>) -> Log {
    let mut stage = Stage::new(*plan);
    for tick in 1..plan.tick + 400 {
        let mut inputs = [PlayerInput::default(); 2];
        inputs[plan.seat].mv = unpack_mv(pack_mv(plan.run));
        if let Some((_, way)) = start.filter(|s| s.0 <= tick) {
            inputs[plan.seat] = PlayerInput {
                mv: way.mv(plan),
                action: way.action().filter(|_| start.is_some_and(|s| s.0 == tick)),
                action_num: 1,
            };
        }
        stage.step(&inputs);
        if LOG.with_borrow(|l| l.over.is_some()) {
            break;
        }
    }
    LOG.take()
}

/// The host's warning, in ticks: from the first tick of the wind-up to the last in which they can set off and still not be hurt.
fn host_warning(plan: &Plan, still: &Log, way: Way) -> Option<u32> {
    let (wound, hurt) = (still.wound?, still.hurt?);
    if !way.is_one(plan) {
        return None;
    }
    let safe = |k: usize| played(plan, Some((wound + k as u32, way))).hurt.is_none();
    let by_halves = way != Way::Jump && plan.scenario != Scenario::Tryout;
    last_safe(by_halves, 1, (hurt - wound) as usize, safe).map(|k| k as u32)
}

// --------------------------------------------------------------------------------------------------------------------------------- the partner

/// One of the links that the other tests use.
#[derive(Clone, Copy)]
struct Radio {
    name: &'static str,
    weather: Weather,
    carrier: Carrier,
    pieces: usize,
    twist: Twist,
}

const GOOD_WIFI: Radio = Radio {
    name: "good Wi-Fi",
    weather: CALM,
    carrier: Carrier::Wifi,
    pieces: 0,
    twist: Twist {
        uphill: 0.0,
        gaps: (0.0, 0.0),
    },
};
const BAD_WIFI: Radio = Radio {
    name: "bad Wi-Fi",
    weather: ROUGH,
    ..GOOD_WIFI
};
const CALM_BLUETOOTH: Radio = Radio {
    name: "calm Bluetooth",
    carrier: Carrier::Bluetooth,
    ..GOOD_WIFI
};
/// As `narrow` in `runs.rs` has it. Two real phones measured a round trip of 64 to 101 ms: see `docs/measurements`.
const BLUETOOTH: Radio = Radio {
    name: "Bluetooth",
    weather: RADIO,
    ..CALM_BLUETOOTH
};
const FULL_BLUETOOTH: Radio = Radio {
    name: "Bluetooth, 96 pieces",
    pieces: 96,
    ..BLUETOOTH
};
/// Not a number of harmless ones standing about, but a crowd as it occurs: see [`Crowd::Real`].
const CROWDED: usize = super::made::FULL;
const CROWDED_BLUETOOTH: Radio = Radio {
    name: "Bluetooth, 180 pieces",
    pieces: CROWDED,
    ..BLUETOOTH
};
const CROWDED_WIFI: Radio = Radio {
    name: "good Wi-Fi, 180 pieces",
    pieces: CROWDED,
    ..GOOD_WIFI
};
const DRY_BLUETOOTH: Radio = Radio {
    name: "poor Bluetooth, no loss",
    weather: Weather { loss: 0.0, ..POOR },
    ..CALM_BLUETOOTH
};
const POOR_BLUETOOTH: Radio = Radio {
    name: "poor Bluetooth",
    weather: POOR,
    ..CALM_BLUETOOTH
};

const ROUGH_RADIOS: [Radio; 2] = [BAD_WIFI, POOR_BLUETOOTH];

/// One frame on the partner's phone.
#[derive(Clone)]
struct Look {
    /// Seconds.
    time: f64,
    /// The tick in which the host will use the last input made in this frame, as their phone reckons.
    counts: u32,
    /// Their own clock: the moment, in ticks, at which their own samurai is drawn. And the one at which everybody else is.
    own: f64,
    picture: f64,
    attacker: Option<Piece>,
    me: Vec2,
    /// How far the attacker is off the line it is seen to run down, if it does.
    off_line: Option<f32>,
    /// The attacker's line or circle is on the floor.
    marked: bool,
    /// Their own samurai is seen to stumble. And to have lost its balance, which is seen even if the stumble was over before word of it came.
    stumbles: bool,
    balance: u8,
}

impl Look {
    fn winds_up(&self) -> bool {
        matches!(&self.attacker, Some(p) if matches!(p.mind, Mind::WindUp { .. }))
    }
    fn strikes(&self) -> bool {
        matches!(&self.attacker, Some(p) if matches!(p.mind, Mind::Strike { .. }))
    }
}

/// An attack on the partner, from both ends.
struct Seen {
    log: Log,
    /// When the host's first tick of the wind-up ran.
    wound_at: f64,
    /// Number of the frame that `looks` begins with, since the phones met.
    first: usize,
    looks: Vec<Look>,
    /// The first of `looks` by which word of the wind-up was there, and the first that shows it.
    heard: Option<usize>,
    shown: Option<usize>,
    /// When the host ran the tick of the snapshot that brought the word.
    word_at: f64,
}

fn phones(radio: &Radio, plan: &Plan) -> Duo {
    PLAN.set(Some(Plan {
        pieces: radio.pieces,
        ..*plan
    }));
    let wire = Wire::new(plan.seed, radio.weather);
    wire.net().twist = radio.twist;
    let host = Session::host_with(
        guest("Heron", 3),
        RunConfig {
            place: plan.place,
            ..config(plan.scenario)
        },
        Some(wire.listener()),
        radio.carrier,
        STAGED,
    );
    let join = Session::join_with(
        guest("Otter", 5),
        guest("Heron", 3),
        wire.dialler(),
        radio.carrier,
        STAGED,
    );
    let mut duo = Duo {
        wire,
        host: Phone::new(host, 1, 1.0 / 60.0),
        guest: Phone::new(join, 2, 1.0 / 61.7),
        check: |_| {},
    };
    (duo.host.thumb.idle, duo.guest.thumb.idle) = (true, true);
    duo.guest.cost = Some(Vec::new());
    duo
}

/// The attack over the network, with the partner's thumb going down in this frame, or not at all. To the end of what the partner sees of it, or
/// only until the host is done with it.
fn watched(radio: &Radio, plan: &Plan, start: Option<(usize, Way)>, to_the_end: bool) -> Seen {
    let mut duo = phones(radio, plan);
    duo.play();
    let frames = |duo: &Duo| duo.guest.cost.as_ref().map_or(0, Vec::len);
    let mut seen = Seen {
        log: Log::default(),
        wound_at: 0.0,
        first: 0,
        looks: Vec::new(),
        heard: None,
        shown: None,
        word_at: 0.0,
    };
    let mut ran = vec![0.0; plan.tick as usize + 600];
    let mut count = frames(&duo);
    let mut tapped = false;
    duo.guest.thumb.hold = Some(plan.run).filter(|r| *r != Vec2::ZERO);
    for _ in 0..12_000 {
        if let Some((_, way)) = start.filter(|s| s.0 == count) {
            let mv = way.mv(plan);
            duo.guest.thumb.hold = (mv != Vec2::ZERO).then_some(mv);
            if !std::mem::replace(&mut tapped, true) {
                duo.guest.thumb.tap = way.action();
            }
        }
        duo.pass(0.001);
        let now = duo.wire.net().now;
        if let Some((from, long)) = FADE.get() {
            let since = ran.get(from as usize).copied().filter(|t| *t > 0.0);
            duo.wire
                .set_up(since.is_none_or(|t| !(t..t + long).contains(&now)));
        }
        let (wound, over) = LOG.with_borrow(|l| (l.wound, l.over));
        if seen.wound_at == 0.0 && wound.is_some() {
            seen.wound_at = now;
        }
        let tick = duo.host.world().tick as usize;
        ran.iter_mut()
            .take(tick + 1)
            .rev()
            .take_while(|t| **t == 0.0)
            .for_each(|t| *t = now);
        if over.is_some() && !to_the_end {
            break;
        }
        if frames(&duo) == count {
            continue;
        }
        count += 1;
        if duo.host.world().tick + 90 < plan.tick {
            continue;
        }
        let joined = duo.guest.session.guest_for_tests();
        let world = duo.guest.world();
        let look = Look {
            time: now,
            counts: joined.predictor.ticks,
            own: joined.predictor.ticks as f64 - 1.0 + joined.predictor.acc.clamp(0.0, 1.0) as f64,
            picture: joined.replica.at(),
            attacker: world.pieces.iter().find(|p| p.id == ATTACKER).cloned(),
            me: world.players[plan.seat].pos,
            off_line: off_its_line(world),
            marked: world.ways.iter().any(|w| w.piece == ATTACKER)
                || world.circles.iter().any(|c| c.piece == ATTACKER),
            stumbles: matches!(world.players[plan.seat].stance, Stance::Stumble { .. }),
            balance: world.players[plan.seat].balance,
        };
        if seen.looks.is_empty() {
            seen.first = count - 1;
        }
        let n = seen.looks.len();
        if seen.shown.is_none() && (look.winds_up() || look.strikes()) {
            seen.shown = Some(n);
        }
        if seen.heard.is_none() {
            let track = joined.replica.tracks.get(&ATTACKER);
            let winds = |p: &Piece| matches!(p.mind, Mind::WindUp { .. } | Mind::Strike { .. });
            let word = track.and_then(|t| t.samples.iter().find(|s| winds(&s.1)));
            if let Some((tick, _)) = word {
                (seen.heard, seen.word_at) = (Some(n), ran[*tick as usize]);
            }
        }
        // Word of the hurt may be lost, and comes later then: up to two seconds are waited for it.
        let told = LOG.with_borrow(|l| l.hurt.is_none())
            || look.stumbles
            || seen.looks.iter().any(|l| l.stumbles);
        let past = |n: f64| over.is_some_and(|t| look.picture > t as f64 + n);
        let done = (told && past(2.0) || past(120.0)) && !look.strikes();
        seen.looks.push(look);
        if done {
            break;
        }
    }
    seen.log = LOG.take();
    seen
}

/// As far off as is told apart, in metres.
const FAR: f32 = 3.0;

/// How far a samurai is from what this strike hits, in metres: from body to body for a charge, and from the edge of the area for anything else.
pub fn gap(p: &Piece, from: Vec2, me: Vec2) -> f32 {
    let Mind::Strike { attack, t, total } = p.mind else {
        return FAR;
    };
    if is_charge(attack) {
        let girth = match (attack, p.shape) {
            (AttackKind::Ram, Shape::Whole) => RAM_GIRTH,
            (AttackKind::Ram, _) => LEG_RAM_GIRTH,
            _ => radius_of(p.shape),
        };
        return p.pos.distance(me) - girth - SAMURAI_RADIUS;
    }
    let shape = attack_shape(attack, p.kind).1;
    if attack == AttackKind::Headbutt && p.shape == Shape::Whole {
        // A whole one's head comes with the whole body, and hurts only whom that touches.
        return p.pos.distance(me) - radius_of(p.shape) - SAMURAI_RADIUS;
    }
    let hits = |at: Vec2| {
        // Whom the body itself comes against it has got to, however far the fist is.
        let touches = p.pos.distance(at) < radius_of(p.shape) + SAMURAI_RADIUS;
        let reached = match shape {
            Footprint::Lane { length, .. } if !touches => {
                length * ((t + DT * 3.0) / total).min(1.0) + HIT_PAD
            }
            _ => f32::MAX,
        };
        let ahead =
            !matches!(shape, Footprint::Lane { .. }) || (at - p.pos).dot(dir(p.aim)) > -HIT_PAD;
        ahead && footprint_hits(shape, from, p.aim, at, reached)
    };
    let near = |r: &f32| (0..32).any(|k| hits(me + dir(k as f32 * 0.19635) * *r));
    let rings = (0..100).map(|i| i as f32 * 0.03);
    rings.into_iter().find(near).unwrap_or(FAR)
}

/// The same from where the body is drawn: its blow goes with it, but for what its own lunge has taken it.
pub fn drawn_gap(p: &Piece, me: Vec2) -> f32 {
    let Mind::Strike { attack, t, .. } = p.mind else {
        return FAR;
    };
    let stays = attack == AttackKind::Slam;
    gap(p, if stays { p.pos } else { p.pos - p.vel * t }, me)
}

impl Seen {
    /// The nearest that the strike came to the samurai on the partner's own screen: as it is drawn today, or as it would be on their own clock
    /// from the moment they have word of it.
    fn nearest(&self, own_clock: bool) -> f32 {
        let gaps = self.looks.iter().enumerate().filter_map(|(n, look)| {
            let drawn = look.attacker.as_ref()?;
            if !own_clock || self.heard.is_none_or(|h| n < h) {
                return Some(drawn_gap(drawn, look.me));
            }
            let mut p = self.log.piece(look.own.round().max(1.0) as u32).clone();
            p.pos = self.log.place(look.own);
            Some(drawn_gap(&p, look.me))
        });
        gaps.fold(FAR, f32::min)
    }

    /// The frame that is nearest to this tick on the partner's own clock.
    fn at_own(&self, tick: u32) -> &Look {
        let off = |l: &Look| (l.own - tick as f64).abs();
        let near = self.looks.iter().min_by(|a, b| off(a).total_cmp(&off(b)));
        near.expect("somebody is looking")
    }

    /// How far the attacker is drawn from where the host has it in that very moment, in metres, and how many ticks late.
    fn apart(&self, tick: u32) -> (f32, f64) {
        let look = self.at_own(tick);
        let drawn = look.attacker.as_ref().expect("it is there");
        (
            drawn.pos.distance(self.log.place(look.own)),
            look.own - look.picture,
        )
    }
}

/// All that one attack on a partner tells. Times are in seconds.
#[derive(Clone, Debug, Default)]
struct Found {
    /// By way out. `None` if it is none.
    host: [Option<f64>; 3],
    partner: [Option<f64>; 3],
    /// Ticks that the wind-up was longer than on the host alone.
    more: u32,
    /// By how many ticks later the host could set off than the partner's last good input counted.
    late: i64,
    /// From the wind-up on the host to word of it, and to the picture of it.
    heard: f64,
    shown: f64,
    /// Of that so long on the host, until a snapshot left that got there.
    waited: f64,
    /// How far the partner's clock is ahead of the host's tick as they set off in time.
    ahead: f64,
    /// Drawn so far from where the host has it: as the strike begins and as it lands. And so many ticks late as it lands.
    began: f32,
    landed: f32,
    behind: f64,
    /// The nearest the strike came on the partner's own screen to somebody it hurt: who stood still, who stepped out too late, who rolled out too
    /// late. As it is drawn today, and on their own clock.
    near: [Option<f32>; 3],
    own_near: [Option<f32>; 3],
    /// How many times as fast as it is the wind-up has to run to be level with the partner's own clock as the strike begins. `None`: the strike has
    /// begun by the time they hear.
    hurry: Option<f64>,
    /// From the moment the blow lands on the partner's own clock until they know that it hurt them, and from there until it is drawn landing today.
    /// `None` for a trip that they never got to know of.
    verdict: Option<f64>,
    early: Option<f64>,
    /// They were hurt and never saw themselves stumble.
    unseen: bool,
    /// The strike was never drawn, by somebody who stood still.
    undrawn: bool,
}

impl Found {
    fn lost(&self) -> f64 {
        self.host[0].unwrap() - self.partner[0].unwrap()
    }
    /// What is lost if it shows as soon as there is word of it.
    fn lost_at_once(&self) -> f64 {
        self.lost() - self.shown + self.heard
    }
}

fn best(of: &[Option<f64>; 3]) -> f64 {
    of.iter().flatten().copied().fold(f64::MIN, f64::max)
}

fn find(radio: &Radio, who: &Attacker, seed: u64) -> Found {
    let plan = Plan::new(who, seed, 0);
    let alone = played(&plan, None);
    let still = watched(radio, &plan, None, true);
    let (log, looks) = (&still.log, &still.looks);
    let (wound, struck, hurt) = (log.wound.unwrap(), log.struck.unwrap(), log.hurt.unwrap());
    assert_eq!(wound, plan.tick + 1, "{plan:?}");
    let more = log.late as u32;
    let later = |t: Option<u32>| t.map(|t| t + more);
    // Whoever runs on meanwhile is met somewhere else, a tick sooner or later.
    let runs = plan.run != Vec2::ZERO;
    let met = |log: &Log| log.hurt.filter(|_| !runs);
    assert_eq!(
        (alone.wound, later(alone.struck), later(met(&alone))),
        (log.wound, log.struck, met(log)),
        "the same attack with and without a network, but for the longer wind-up"
    );
    let (heard, shown) = (still.heard.unwrap(), still.shown.unwrap());
    // Well into the wind-up, or an input could be used before it begins, as their clock is put right now and then, and nobody would attack.
    let first = looks.iter().position(|l| l.counts > wound + 3).unwrap();
    let last = looks.iter().position(|l| l.counts > hurt).unwrap();

    let mut found = Found {
        heard: looks[heard].time - still.wound_at,
        shown: looks[shown].time - still.wound_at,
        waited: still.word_at - still.wound_at,
        more,
        near: [Some(still.nearest(false)), None, None],
        own_near: [Some(still.nearest(true)), None, None],
        ..Found::default()
    };
    let mut latest = [None; 3];
    for (n, way) in WAYS.into_iter().enumerate().filter(|w| w.1.is_one(&plan)) {
        let host = host_warning(&plan, &alone, way);
        let safe = |i: usize| {
            let run = watched(radio, &plan, Some((still.first + i, way)), false);
            run.log.hurt.is_none()
        };
        latest[n] = last_safe(way != Way::Jump, first, last, safe);
        found.host[n] = host.map(|k| (k as f32 * DT) as f64);
        found.partner[n] = latest[n].map(|i: usize| looks[i].time - looks[shown].time);
        if let (Way::Step, Some(k), Some(i)) = (way, host, latest[n]) {
            found.late = (wound + k) as i64 - looks[i].counts as i64;
            found.ahead =
                (looks[i].counts - wound) as f64 / 60.0 - (looks[i].time - still.wound_at);
        }
    }
    (found.began, _) = still.apart(struck);
    (found.landed, found.behind) = still.apart(hurt);

    let when = |is: &dyn Fn(&Look) -> bool| looks.iter().find(|l| is(l)).map(|l| l.time);
    let told = when(&|l| l.stumbles || l.balance < looks[0].balance);
    found.unseen = !looks.iter().any(|l| l.stumbles);
    found.verdict = told
        .zip(when(&|l| l.own >= hurt as f64))
        .map(|(told, lands)| told - lands);
    found.early = when(&|l| l.picture >= hurt as f64)
        .zip(told)
        .map(|(lands, told)| lands - told);
    let left = struck as f64 - looks[heard].own;
    found.hurry = (left > 0.0).then(|| (struck - wound) as f64 / left);

    // Somebody who does try, but too late: at any moment between the last good one and the end of what they see.
    // On a poor link the whole strike can fall between two snapshots, and is never drawn.
    let over = log.over.unwrap() as f64;
    let end = looks.iter().rposition(Look::strikes);
    found.undrawn = end.is_none();
    let end = end
        .or_else(|| looks.iter().rposition(|l| l.picture <= over))
        .unwrap();
    for (n, way) in [Way::Step, Way::Roll].into_iter().enumerate() {
        let from = latest[n].map_or(shown, |i| i.max(shown)) + 1;
        if from > end {
            continue;
        }
        let start = from + Dice(seed).below(end - from + 1);
        let run = watched(radio, &plan, Some((still.first + start, way)), true);
        if run.log.hurt.is_some() {
            found.near[1 + n] = Some(run.nearest(false));
            found.own_near[1 + n] = Some(run.nearest(true));
        }
    }
    found
}

// ---------------------------------------------------------------------------------------------------------------------------------- the tables

/// The median, what nine in ten do not exceed, and the most.
fn spread(all: impl Iterator<Item = f64>) -> [f64; 3] {
    let mut all: Vec<f64> = all.collect();
    all.sort_by(f64::total_cmp);
    let n = all.len();
    [all[(n - 1) / 2], all[(n - 1) * 9 / 10], all[n - 1]]
}

/// The same from the other end: what nine in ten do have, and the least.
fn spread_down(all: impl Iterator<Item = f64>) -> [f64; 3] {
    spread(all.map(|x| -x)).map(|x| -x)
}

fn hundredth(some: usize, all: usize) -> f64 {
    100.0 * some as f64 / all.max(1) as f64
}

/// What one link does to all the attacks.
struct Table {
    lost: Vec<f64>,
    lost_at_once: Vec<f64>,
    heard: f64,
    shown: f64,
    /// Of the first attacker, which is the charge: how far off it is drawn as it lands.
    charge_off: f64,
    /// Seconds by which the rules made the wind-up longer for them.
    longer: f64,
}

fn head(columns: &[&str]) {
    println!(
        "\n| {} |\n|{}",
        columns.join(" | "),
        "---|".repeat(columns.len())
    );
}

fn cell(c: [f64; 3], places: usize) -> String {
    let [a, b, c] = c.map(|x| format!("{x:.places$}"));
    format!("{a} / {b} / {c}")
}

fn enough(seconds: f64) -> bool {
    seconds >= REACTION - 1e-3
}

/// Every attack by itself, over one link.
fn collect(radio: &Radio, attackers: &[Attacker], seeds: &std::ops::Range<u64>) -> Vec<Vec<Found>> {
    let raw = std::env::var("SEV_WARNING_RAW").is_ok();
    let one = |who: &Attacker, seed| {
        let found = find(radio, who, seed);
        if raw {
            println!("raw|{}|{}|{seed}|{found:?}", radio.name, who.name);
        }
        found
    };
    let all = attackers.iter();
    all.map(|who| seeds.clone().map(|seed| one(who, seed)).collect())
        .collect()
}

fn measure(radio: &Radio, attackers: &[Attacker], seeds: &std::ops::Range<u64>) -> Table {
    let mut all = collect(radio, attackers, seeds);
    // A packet lost at the wrong time can make every input too late.
    let mut stuck = 0;
    for found in &mut all {
        stuck += found.iter().filter(|f| f.partner[0].is_none()).count();
        found.retain(|f| f.partner[0].is_some());
    }
    let named = || attackers.iter().map(|who| who.name).zip(&all);
    println!("\n## {}: {} of each", radio.name, seeds.clone().count());

    head(&[
        "Seconds to step out",
        "Host",
        "Partner",
        "Lost",
        "Lost if shown at once",
    ]);
    for (name, found) in named() {
        let host = spread_down(found.iter().filter_map(|f| f.host[0]));
        let partner = spread_down(found.iter().filter_map(|f| f.partner[0]));
        let lost = spread(found.iter().map(Found::lost));
        let at_once = spread(found.iter().map(Found::lost_at_once));
        let cells = [host, partner, lost, at_once].map(|c| cell(c, 3));
        println!("| {name} | {} |", cells.join(" | "));
    }

    let ways = [
        "Seconds by the best way out",
        "Host",
        "Partner",
        "Partner, shown at once",
        "0.35 s or more, of 100: host",
        "partner",
        "partner, shown at once",
    ];
    head(&ways);
    for (name, found) in named() {
        let host = |f: &Found| best(&f.host);
        let partner = |f: &Found| best(&f.partner);
        let at_once = |f: &Found| partner(f) + f.shown - f.heard;
        let of: [&dyn Fn(&Found) -> f64; 3] = [&host, &partner, &at_once];
        let cells = of.map(|of| cell(spread_down(found.iter().map(of)), 3));
        // Of the partner only where the host has as much.
        let there = |f: &&Found| enough(host(f));
        let count = found.iter().filter(there).count();
        let [_, today, once] = of.map(|of| {
            let some = found.iter().filter(there).filter(|f| enough(of(f)));
            hundredth(some.count(), count)
        });
        let hosts = hundredth(count, found.len());
        println!(
            "| {name} | {} | {hosts:.0} | {today:.0} | {once:.0} |",
            cells.join(" | ")
        );
    }

    let off = [
        "Metres off on the partner's own clock",
        "As the strike begins",
        "As it lands",
        "Within 0.15 m as it lands, of 100",
        "Ticks late",
    ];
    head(&off);
    for (name, found) in named() {
        let near = found.iter().filter(|f| f.landed <= TOUCH).count();
        println!(
            "| {name} | {} | {} | {:.0} | {} |",
            cell(spread(found.iter().map(|f| f.began as f64)), 2),
            cell(spread(found.iter().map(|f| f.landed as f64)), 2),
            hundredth(near, found.len()),
            cell(spread(found.iter().map(|f| f.behind)), 1)
        );
    }

    let unseen = [
        "Of 100 hurts, never within 0.15 m on the partner's screen",
        "Stood still",
        "Stepped too late",
        "Rolled too late",
        "The furthest",
        "Own clock: stood",
        "stepped",
        "rolled",
        "Hurts",
    ];
    head(&unseen);
    for (name, found) in named() {
        let far = |of: &dyn Fn(&Found) -> Option<f32>| {
            let there: Vec<f32> = found.iter().filter_map(of).collect();
            let some = there.iter().filter(|g| **g > TOUCH + 1e-3).count();
            hundredth(some, there.len())
        };
        let count = |n: usize| found.iter().filter(|f| f.near[n].is_some()).count();
        let most = found.iter().flat_map(|f| f.near.into_iter().flatten());
        println!(
            "| {name} | {:.1} | {:.1} | {:.1} | {:.2} m | {:.1} | {:.1} | {:.1} | {:?} |",
            far(&|f| f.near[0]),
            far(&|f| f.near[1]),
            far(&|f| f.near[2]),
            most.fold(0.0, f32::max),
            far(&|f| f.own_near[0]),
            far(&|f| f.own_near[1]),
            far(&|f| f.own_near[2]),
            [0, 1, 2].map(count),
        );
    }

    let times = [
        "Seconds after the wind-up begins",
        "A snapshot leaves that gets there",
        "Word of it",
        "Picture of it",
        "In between",
        "The wind-up runs so many times as fast to be level",
        "Too late for that, of 100",
    ];
    head(&times);
    for (name, found) in named() {
        let of: [&dyn Fn(&Found) -> f64; 4] = [&|f| f.waited, &|f| f.heard, &|f| f.shown, &|f| {
            f.shown - f.heard
        }];
        let cells = of.map(|of| cell(spread(found.iter().map(of)), 3));
        let hurry = spread(found.iter().map(|f| f.hurry.unwrap_or(f64::INFINITY)));
        let late = found.iter().filter(|f| f.hurry.is_none()).count();
        println!(
            "| {name} | {} | {} | {:.1} |",
            cells.join(" | "),
            cell(hurry, 2),
            hundredth(late, found.len())
        );
    }

    let each = || all.iter().flatten();
    let table = Table {
        lost: each().map(Found::lost).collect(),
        lost_at_once: each().map(Found::lost_at_once).collect(),
        heard: spread(each().map(|f| f.heard))[0],
        shown: spread(each().map(|f| f.shown))[0],
        charge_off: spread(all[0].iter().map(|f| f.landed as f64))[0],
        longer: spread(each().map(|f| f.more as f64 / 60.0))[0],
    };
    head(&["All of them", "Seconds"]);
    let rows = [
        ("Lost", spread(table.lost.iter().copied())),
        (
            "Lost if shown at once",
            spread(table.lost_at_once.iter().copied()),
        ),
        ("Word of it", spread(each().map(|f| f.heard))),
        ("Picture of it", spread(each().map(|f| f.shown))),
        (
            "The partner's clock ahead of the host",
            spread(each().map(|f| f.ahead)),
        ),
        (
            "They know they were hurt after the blow lands on their own clock",
            spread(each().filter_map(|f| f.verdict)),
        ),
        (
            "It is drawn landing after that",
            spread(each().filter_map(|f| f.early)),
        ),
    ];
    for (name, c) in rows {
        println!("| {name} | {} |", cell(c, 3));
    }
    let late = spread(each().map(|f| f.late as f64));
    println!("\nThe partner's last good input counted {late:?} ticks before the host's.");
    let unseen = each().filter(|f| f.unseen).count();
    println!("Left out, as no input was in time: {stuck}.");
    let more = spread(each().map(|f| f.more as f64));
    println!("The wind-up was longer by {more:?} ticks.");
    let some =
        |is: &dyn Fn(&Found) -> bool| hundredth(each().filter(|f| is(f)).count(), each().count());
    let far = |f: &Found| {
        f.near
            .iter()
            .flatten()
            .filter(|g| **g > TOUCH + 1e-3)
            .count()
    };
    let hurts = each().flat_map(|f| f.near.iter().flatten()).count();
    let there = |f: &Found| !enough(best(&f.host)) || enough(best(&f.partner));
    println!(
        "Marks, of 100: 4: {:.1} lose at most 0.10 s, {:.1} at most 0.20 s; 4b: {:.1}; 4c: {:.1} within 0.15 m as it strikes, {:.1} as it lands; 5: {:.1} hurts untouched on their own screen",
        some(&|f| f.lost() <= 0.1 + 1e-3),
        some(&|f| f.lost() <= 0.2 + 1e-3),
        some(&there),
        some(&|f| f.began <= TOUCH),
        some(&|f| f.landed <= TOUCH),
        hundredth(each().map(far).sum(), hurts)
    );
    // Mark 5 holds for each of them by itself: in the sum one that is bad would hide behind the others.
    let mut bad = Vec::new();
    for (name, found) in named() {
        let hurts = found.iter().flat_map(|f| f.near.iter().flatten()).count();
        let some: usize = found.iter().map(far).sum();
        println!(
            "Mark 5, {name}: {some} of {hurts} hurts untouched, {:.1} of 100",
            hundredth(some, hurts)
        );
        // A single one says nothing before there have been fifty.
        if some * 50 > hurts.max(50) {
            bad.push(format!("{name}: {some} of {hurts}"));
        }
    }
    assert!(
        bad.is_empty(),
        "{}: more than 2 of 100 hurts untouched: {bad:?}",
        radio.name
    );
    println!(
        "Of {} hurts {unseen} never showed them stumbling.",
        each().count()
    );
    let undrawn = each().filter(|f| f.undrawn).count();
    println!("In {undrawn} the strike itself was never drawn.");
    assert_eq!(
        (unseen, undrawn),
        (0, 0),
        "whoever is hurt sees it, and by whom"
    );
    table
}

/// An attack in the Try-out, where there is only a host: its warning by the best way out and by a step alone.
fn on_the_host(who: &Attacker, seeds: std::ops::Range<u64>) -> Vec<(f64, f64)> {
    let (mut found, mut stuck) = (Vec::new(), 0);
    for seed in seeds.start.. {
        if found.len() == seeds.clone().count() {
            break;
        }
        let mut plan = Plan {
            scenario: Scenario::Tryout,
            seat: 0,
            tick: 20,
            ..Plan::new(who, seed, 0)
        };
        let still = played(&plan, None);
        // It is off by up to 22.5 degrees and tracks nobody: many go past.
        let (Some(wound), Some(_)) = (still.wound, still.hurt) else {
            continue;
        };
        if let Footprint::Lane { length, .. } = attack_shape(who.attack, who.kind).1 {
            // Off its line by the short way, wherever it comes from by then.
            let p = still.piece(wound);
            let ground = Ground::clear(Arena::fair());
            let path = charge_path(ground, plan.from, p.aim, length, radius_of(p.shape));
            let foot = |w: &[Vec2]| {
                let (d, way) = (plan.at - w[0], w[1] - w[0]);
                w[0] + way * (d.dot(way) / way.length_squared()).clamp(0.0, 1.0)
            };
            let near = path.points().windows(2).min_by(|a, b| {
                let far = |w: &[Vec2]| foot(w).distance(plan.at);
                far(a).total_cmp(&far(b))
            });
            let near = near.unwrap();
            let side = left(yaw_of(near[1] - near[0]));
            plan.out = side
                * if side.dot(plan.at - near[0]) < 0.0 {
                    -1.0
                } else {
                    1.0
                };
        }
        let warning =
            WAYS.map(|way| host_warning(&plan, &still, way).map(|k| (k as f32 * DT) as f64));
        match warning[0] {
            Some(step) => found.push((best(&warning), step)),
            None => stuck += 1,
        }
    }
    if stuck > 0 {
        println!("\n{}: {stuck} left out, where no step helps", who.name);
    }
    found
}

/// The host's warning is played, the partner's is worked out: every one of the host's with every loss that this link had with other attacks.
fn work_out(table: &Table, seeds: &std::ops::Range<u64>) {
    let hosts = HOST_ONLY
        .each_ref()
        .map(|who| on_the_host(who, seeds.clone()));
    let columns = [
        "CALCULATED for the partner, seconds",
        "Host, a step (played)",
        "Host, best (played)",
        "Partner, best",
        "Partner, best, shown at once",
        "0.35 s or more, of 100: host",
        "partner",
        "partner, shown at once",
    ];
    head(&columns);
    for (n, who) in HOST_ONLY.iter().enumerate() {
        let host = &hosts[n];

        let less = |lost: &[f64], there: fn(f64) -> bool| -> Vec<f64> {
            let each = host.iter().filter(|h| there(h.0));
            each.flat_map(|h| lost.iter().map(move |l| h.0 - l))
                .collect()
        };
        let share = |all: Vec<f64>| {
            let some = all.iter().filter(|w| enough(**w)).count();
            hundredth(some, all.len())
        };
        let cells = [
            host.iter().map(|h| h.1).collect(),
            host.iter().map(|h| h.0).collect(),
            less(&table.lost, |_| true),
            less(&table.lost_at_once, |_| true),
        ]
        .map(|all: Vec<f64>| cell(spread_down(all.into_iter()), 3));
        println!(
            "| {} | {} | {:.0} | {:.0} | {:.0} |",
            who.name,
            cells.join(" | "),
            share(host.iter().map(|h| h.0).collect()),
            share(less(&table.lost, enough)),
            share(less(&table.lost_at_once, enough))
        );
    }
}

// ----------------------------------------------------------------------------------------------------------------------------------- the tests

/// Measures one link, and holds its medians to those of 200 attacks of each on 25 December 2026: seconds lost, seconds lost if shown at once,
/// seconds to word of it and to the picture of it, and metres that a charge is drawn off as it lands.
fn holds(radio: &Radio, before: [f64; 5], found: [f64; 5]) {
    let seeds = seeds(1);
    let table = measure(radio, &ATTACKERS, &seeds);
    work_out(&table, &seeds);
    let median = |all: &[f64]| spread(all.iter().copied())[0];
    let now = [
        median(&table.lost),
        median(&table.lost_at_once),
        table.heard,
        table.shown,
        table.charge_off,
    ];
    println!(
        "\n{}: {now:.3?}, and {before:.3?} before version 6",
        radio.name
    );
    for ((now, found), slack) in now
        .into_iter()
        .zip(found)
        .zip([0.03, 0.03, 0.03, 0.03, 0.05])
    {
        assert!(
            (now - found).abs() <= slack,
            "{}: {now:.3?} where {found:?} was found",
            radio.name
        );
    }
}

#[test]
fn a_partners_warning_over_good_wifi() {
    holds(
        &GOOD_WIFI,
        [0.146, 0.076, 0.019, 0.09, 1.305],
        [0.009, 0.009, 0.016, 0.016, 0.0],
    );
}

#[test]
fn a_partners_warning_over_bad_wifi() {
    holds(
        &BAD_WIFI,
        [0.285, 0.227, 0.09, 0.146, 2.7],
        [0.033, 0.033, 0.099, 0.099, 0.0],
    );
}

#[test]
fn a_partners_warning_over_calm_bluetooth() {
    holds(
        &CALM_BLUETOOTH,
        [0.158, 0.091, 0.021, 0.09, 1.42],
        [0.0, 0.0, 0.016, 0.016, 0.0],
    );
}

#[test]
fn a_partners_warning_over_bluetooth() {
    holds(
        &BLUETOOTH,
        [0.204, 0.139, 0.047, 0.114, 1.86],
        [0.012, 0.012, 0.044, 0.044, 0.0],
    );
}

#[test]
fn a_partners_warning_over_bluetooth_in_a_full_place() {
    holds(
        &FULL_BLUETOOTH,
        [0.237, 0.167, 0.072, 0.141, 2.19],
        [0.0, 0.0, 0.059, 0.059, 0.0],
    );
}

#[test]
fn a_partners_warning_over_poor_bluetooth_without_loss() {
    holds(
        &DRY_BLUETOOTH,
        [0.452, 0.352, 0.149, 0.25, 4.25],
        [0.123, 0.123, 0.132, 0.132, 0.0],
    );
}

#[test]
fn a_partners_warning_over_poor_bluetooth() {
    holds(
        &POOR_BLUETOOTH,
        [0.463, 0.366, 0.151, 0.252, 4.32],
        [0.145, 0.145, 0.142, 0.142, 0.0],
    );
}

/// Not held to anything yet: the full place, and somebody who is running already, over the links that the marks are for.
#[test]
fn a_partners_warning_in_a_full_place_and_on_the_run() {
    let seeds = seeds(1);
    for radio in [CROWDED_WIFI, CROWDED_BLUETOOTH] {
        measure(&radio, &ATTACKERS, &seeds);
    }
    for radio in [GOOD_WIFI, BLUETOOTH] {
        measure(&radio, &MET, &seeds);
    }
}

/// Fifty milliseconds more each way, on purpose, are in every figure, each as often as it has to be: once in the word and in the picture, and twice
/// in the warning, which the longer wind-up gives back. A charge is drawn no further off for it: it runs on their own clock.
#[test]
fn a_longer_way_shows_in_every_figure() {
    let further = Radio {
        name: "good Wi-Fi, 50 ms further",
        weather: Weather {
            latency: CALM.latency + 0.05,
            ..CALM
        },
        ..GOOD_WIFI
    };
    let [near, far] = [GOOD_WIFI, further].map(|r| measure(&r, &ATTACKERS[..2], &seeds(1)));
    let lost = |t: &Table| spread(t.lost.iter().copied())[0] + t.longer;
    let more = [
        ("lost", lost(&far) - lost(&near), 0.1, 0.02),
        ("word of it", far.heard - near.heard, 0.05, 0.017),
        ("picture of it", far.shown - near.shown, 0.05, 0.017),
        ("charge off by", far.charge_off - near.charge_off, 0.0, 0.02),
    ];
    for (what, more, due, slack) in more {
        println!("{what}: {more:.3} more, {due} are due");
        assert!((more - due).abs() < slack, "{what}: {more}");
    }
}

/// A picture that is held back by six frames, on purpose, is off by what a charge runs in that time, and says how late it is.
#[test]
fn a_picture_held_back_is_that_much_further_off() {
    let plan = Plan::new(&ATTACKERS[0], 5, 0);
    let still = watched(&GOOD_WIFI, &plan, None, true);
    let hurt = still.log.hurt.unwrap();
    let held = Seen {
        log: still.log.clone(),
        looks: (6..still.looks.len())
            .map(|n| Look {
                attacker: still.looks[n - 6].attacker.clone(),
                picture: still.looks[n - 6].picture,
                ..still.looks[n].clone()
            })
            .collect(),
        ..still
    };
    let (now, then) = (still.apart(hurt), held.apart(hurt));
    println!("drawn {now:?} off, and {then:?} held back by six frames");
    assert!((then.0 - now.0 - 0.97).abs() < 0.1 && (then.1 - now.1 - 5.8).abs() < 0.5);
}

/// The whole of it rests on this: the same attack over the same link is the same to the last frame, but for what the partner does.
#[test]
fn the_same_attack_twice_is_the_same_to_the_last_frame() {
    for radio in [ROUGH_RADIOS[0], ROUGH_RADIOS[1], FULL_BLUETOOTH] {
        for who in &ATTACKERS[..2] {
            let plan = Plan::new(who, 3, 0);
            let [a, b] = [(), ()].map(|_| watched(&radio, &plan, None, true));
            let all = |s: &Seen| -> Vec<(f64, u32, f64, f64)> {
                let each = s.looks.iter();
                each.map(|l| (l.time, l.counts, l.own, l.picture)).collect()
            };
            assert_eq!(all(&a), all(&b), "{}", radio.name);
            assert_eq!(
                (a.heard, a.shown, a.log.hurt),
                (b.heard, b.shown, b.log.hurt)
            );
            // Up to when they set off nothing is different, and so what they had seen by then is not either.
            let start = a.shown.unwrap() + 4;
            let c = watched(&radio, &plan, Some((a.first + start, Way::Step)), true);
            assert_eq!(all(&a)[..start], all(&c)[..start], "{}", radio.name);
        }
    }
}

/// Once too late is always too late, for a step and for a roll, on the host and for the partner: only then can the last good moment be looked for by
/// halves.
#[test]
fn whoever_is_too_late_once_is_too_late_from_then_on() {
    for (n, who) in ATTACKERS.iter().enumerate() {
        let plan = Plan::new(who, 11 + n as u64, 0);
        let alone = played(&plan, None);
        let (wound, hurt) = (alone.wound.unwrap(), alone.hurt.unwrap());
        for way in [Way::Step, Way::Roll] {
            let safe = |k: u32| played(&plan, Some((wound + k, way))).hurt.is_none();
            let all: Vec<bool> = (1..=hurt - wound + 2).map(safe).collect();
            let good = all.iter().take_while(|s| **s).count();
            assert!(
                !all[good..].contains(&true),
                "{} {way:?}: {all:?}",
                who.name
            );
            assert_eq!(host_warning(&plan, &alone, way), Some(good as u32));
        }
        let radio = ROUGH_RADIOS[n % 2];
        let still = watched(&radio, &plan, None, true);
        let from = still
            .looks
            .iter()
            .position(|l| l.counts > wound + 3)
            .unwrap();
        let to = still.looks.iter().position(|l| l.counts > hurt).unwrap();
        let safe = |i: usize| {
            let run = watched(&radio, &plan, Some((still.first + i, Way::Step)), false);
            run.log.hurt.is_none()
        };
        let all: Vec<bool> = (from..=to).map(safe).collect();
        let good = all.iter().take_while(|s| **s).count();
        assert!(
            good > 0 && !all[good..].contains(&true),
            "{}: {all:?}",
            who.name
        );
    }
}

/// Mark 4b for the short attacks, each by itself: wherever somebody on the host who sets off 0.35 s after it shows gets away, a partner does too, 0.35 s
/// after it shows on their own screen. One that can do nothing at all any more, as every input comes too late, has no way out either. And mark 4 for
/// each of them, not only in the middle: nobody gets over a tenth of a second less of it than the host.
#[test]
fn a_partner_gets_out_of_every_short_attack_that_the_host_gets_out_of() {
    let (mut asked, mut all, mut bad) = (0, 0, Vec::new());
    for radio in [GOOD_WIFI, CALM_BLUETOOTH, BLUETOOTH] {
        let found = collect(&radio, &ATTACKERS, &seeds(1));
        for (who, found) in ATTACKERS.iter().zip(&found) {
            let could: Vec<&Found> = found.iter().filter(|f| enough(best(&f.host))).collect();
            let held = could.iter().filter(|f| !enough(best(&f.partner))).count();
            let both = found
                .iter()
                .filter(|f| f.host[0].is_some() && f.partner[0].is_some());
            let lost = both.map(Found::lost).fold(0.0, f64::max);
            println!(
                "4b, {}, {}: {held} of {} without a way out, {lost:.3} s lost at the most",
                radio.name,
                who.name,
                could.len()
            );
            (asked, all) = (asked + could.len(), all + found.len());
            if held > 0 || lost > 0.1 + 1e-3 {
                bad.push(format!(
                    "{}, {}: {held} of {}, {lost:.3} s lost",
                    radio.name,
                    who.name,
                    could.len()
                ));
            }
        }
    }
    assert!(asked * 10 > all * 9, "the host itself hardly ever gets out");
    assert!(bad.is_empty(), "no way out, or too late: {bad:?}");
}

/// What is called the partner's own clock is that: the host uses an input in the tick that it says, but for one that a lost packet made late, and
/// one just as their clock is put right.
#[test]
fn the_partners_clock_says_in_which_tick_an_input_counts() {
    for (radio, most) in [
        (GOOD_WIFI, 0),
        (BLUETOOTH, 0),
        (BAD_WIFI, 2),
        (POOR_BLUETOOTH, 6),
    ] {
        let (mut late, mut count) = (0, 0);
        let mut uneven = Vec::new();
        for seed in seeds(1).start..seeds(1).end.max(24) {
            let plan = Plan::new(&ATTACKERS[0], seed, 0);
            let looks = watched(&radio, &plan, None, false);
            let start = 40 + seed as usize % 50;
            let run = watched(&radio, &plan, Some((looks.first + start, Way::Step)), false);
            let moved = run
                .log
                .ticks
                .iter()
                .position(|t| t.1.distance(plan.at) > 1e-3);
            let used = moved.expect("they set off") as i64 + 1;
            // Their frames are a little shorter than a tick. Now and then there is none in one: what the thumb does then is in the next, on their own
            // screen as well. Of two made up for at once it is the first.
            let before = run.looks[start - 1].counts as i64;
            let ticks = run.looks[start].counts as i64 - before;
            let off = used - (before + 1);
            if ticks != 1 {
                uneven.push((seed, ticks, off));
            }
            assert!((-1..=12).contains(&off), "{}: {off} ticks", radio.name);
            (late, count) = (late + (off != 0) as usize, count + 1);
        }
        println!(
            "{}: {late} of {count} inputs did not count when reckoned; frames with none or several ticks, by seed, and how far off: {uneven:?}",
            radio.name
        );
        assert!(
            late * 24 <= most * count,
            "{}: {late} of {count}",
            radio.name
        );
    }
}

/// The same the other way about, by what is on their screen: their own samurai is drawn setting off in the tick in which the host will use the input,
/// by their own clock, whatever number of ticks the frame had in which the thumb went down.
#[test]
fn an_input_moves_the_own_samurai_in_the_tick_in_which_it_counts() {
    for (radio, most) in [
        (GOOD_WIFI, 0),
        (BLUETOOTH, 0),
        (BAD_WIFI, 2),
        (POOR_BLUETOOTH, 6),
    ] {
        let mut off = Vec::new();
        let all = seeds(1).start..seeds(1).end.max(24);
        for seed in all.clone() {
            let plan = Plan::new(&ATTACKERS[0], seed, 0);
            let looks = watched(&radio, &plan, None, false);
            let start = looks.first + 40 + seed as usize % 50;
            let run = watched(&radio, &plan, Some((start, Way::Step)), false);
            let gone = |at: Vec2| at.distance(plan.at) > 1e-4;
            let used = run.log.ticks.iter().position(|t| gone(t.1));
            let used = used.expect("they set off") as f64 + 1.0;
            let seen = run.looks.iter().position(|l| gone(l.me));
            let seen = seen.expect("they see it");
            // Drawn between the tick before and this one. The frame before it shows none of that yet, but for less than can be seen.
            let (last, now) = (run.looks[seen - 1].own, run.looks[seen].own);
            if last > used - 0.9 || now <= used - 1.0 {
                off.push((seed, last - used, now - used));
            }
        }
        println!(
            "{}: {} of {} inputs were drawn in another tick than they counted in; seed, and the own clock before and as it was drawn, from that tick: {off:.2?}",
            radio.name,
            off.len(),
            all.clone().count()
        );
        assert!(
            off.len() * 24 <= most * all.count(),
            "{}: {off:.2?}",
            radio.name
        );
    }
}
