//! A second look at the rules of a night: whole nights played oddly, and every tick of them checked.

mod common;
use common::*;
use glam::{vec2, Vec2};
use sev_sim::bot::Bot;
use sev_sim::cut::radius_of;
use sev_sim::place::steam_at;
use sev_sim::rng::Rng;
use sev_sim::tune::*;
use sev_sim::*;
use std::collections::BTreeMap;

/// How they play.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Play {
    /// Nobody touches anything.
    Still,
    /// Random sticks and strokes.
    Sticks,
    /// Everybody into the same corner, and there they stay.
    Corner,
    /// Always at the nearest one, always swinging.
    Swing,
    /// Running the round without ever striking.
    Runner,
    /// As the balance is measured.
    Bots,
    /// Ten seconds of fighting, ten of running away as far as they can get.
    ComeAndGo,
}

const ALL_PLAYS: [Play; 7] = [Play::Still, Play::Sticks, Play::Corner, Play::Swing, Play::Runner, Play::Bots, Play::ComeAndGo];

#[derive(Clone, Copy, Debug)]
struct Setup {
    place: Place,
    players: u8,
    scenario: Scenario,
    seed: u64,
    play: Play,
    /// Nobody ever falls.
    immortal: bool,
    /// With three or four: the last seat goes missing now and then, and for good at 200 s.
    away: bool,
    secs: u32,
}

struct Players {
    play: Play,
    bots: Vec<Bot>,
    rng: Rng,
    inputs: Vec<PlayerInput>,
}

impl Players {
    fn new(c: &Setup) -> Players {
        Players {
            play: c.play,
            bots: (0..c.players as usize).map(|k| Bot::new(k, c.seed * 2 + k as u64, 20)).collect(),
            rng: Rng::new(c.seed ^ 0x2222),
            inputs: vec![PlayerInput::default(); c.players as usize],
        }
    }

    fn next(&mut self, w: &World) -> Vec<PlayerInput> {
        for k in 0..self.inputs.len() {
            let me = &w.players[k];
            let prev = &mut self.inputs[k];
            match self.play {
                Play::Still => *prev = PlayerInput::default(),
                Play::Sticks => {
                    random_input(&mut self.rng, prev);
                }
                Play::Corner => {
                    prev.mv = (vec2(-30.0, 30.0) - me.pos).normalize_or_zero();
                    prev.action = None;
                }
                Play::Swing => at_the_nearest(w, k, &mut self.rng, prev),
                Play::Runner => {
                    let i = self.bots[k].input(w);
                    *prev = PlayerInput { mv: i.mv, action: None, action_num: 0 };
                }
                Play::Bots => *prev = self.bots[k].input(w),
                Play::ComeAndGo => {
                    let fight = (w.score.ticks / (10 * TICK_HZ)).is_multiple_of(2);
                    if fight {
                        at_the_nearest(w, k, &mut self.rng, prev);
                    } else {
                        let i = self.bots[k].input(w);
                        (prev.mv, prev.action) = (i.mv, None);
                    }
                }
            }
        }
        self.inputs.clone()
    }
}

/// What was found, by name: how often, and where the first was.
#[derive(Default)]
struct Found {
    faults: BTreeMap<&'static str, (u32, String)>,
    /// The largest of each thing that is measured, and where it was.
    most: BTreeMap<&'static str, (f32, String)>,
    /// Not faults, but worth counting.
    seen: BTreeMap<&'static str, (u32, String)>,
    nights: u32,
}

impl Found {
    fn count(&mut self, name: &'static str, what: impl FnOnce() -> String) {
        self.seen.entry(name).or_insert_with(|| (0, what())).0 += 1;
    }
    fn fault(&mut self, name: &'static str, what: impl FnOnce() -> String) {
        let e = self.faults.entry(name).or_insert_with(|| (0, what()));
        e.0 += 1;
    }
    fn most(&mut self, name: &'static str, v: f32, what: impl FnOnce() -> String) {
        let e = self.most.entry(name).or_insert((f32::MIN, String::new()));
        if v > e.0 {
            *e = (v, what());
        }
    }
    fn tell(&self) {
        println!("{} nights", self.nights);
        for (n, (v, at)) in &self.most {
            println!("  most {n}: {v:.2}  ({at})");
        }
        for (n, (c, at)) in &self.seen {
            println!("  seen {n}: {c} times, first {at}");
        }
        for (n, (c, at)) in &self.faults {
            println!("  FAULT {n}: {c} times, first {at}");
        }
    }
}

/// A piece as it was one tick ago, and what has been going on with it.
#[derive(Clone)]
struct Was {
    p: Piece,
    /// Where it last was half a metre away from here, and when.
    anchor: Vec2,
    since: u32,
    held_since: Option<u32>,
    carried: u32,
    wet_since: Option<u32>,
    struck: [u8; MAX_PLAYERS],
    hit_at: u32,
    cut_at: Option<u32>,
}

/// The most that what a hugger holds, or has just put together, moves in a tick; and in the one tick in which a join makes a body wider, that is then
/// pushed off whatever it touches.
const ARMFUL_STEP: f32 = 0.15;
const ARMFUL_WIDER: f32 = 0.22;

fn armful(from: Shape, to: Shape) -> f32 {
    if radius_of(to) > radius_of(from) {
        ARMFUL_WIDER
    } else {
        ARMFUL_STEP
    }
}

/// The same for one that is put down as a body where a samurai stands, and pushed off them in the same tick.
const ARMFUL_PUSHED: f32 = 0.3;

/// If something has flung it in this very tick: which way, and the furthest that it gets in that first tick. That is of the whole way it slows down on,
/// which goes by who flung it and by what it is, and on a wet floor it slows down less.
fn flight(events: &[Event], id: PieceId, shape: Shape, place: Place) -> Option<(Vec2, f32)> {
    let (by, way) = events.iter().rev().find_map(|e| match *e {
        Event::Flung { by, piece, dir } if piece == id => Some((by, dir)),
        _ => None,
    })?;
    let slam = events.iter().any(|e| matches!(e, Event::Slammed { piece, .. } if *piece == by));
    let far = if slam {
        SLAM_FLINGS
    } else if shape == Shape::Whole {
        RAM_KNOCKS
    } else {
        RAM_FLINGS
    };
    Some((way, far * (1.0 - (-throw_decay(place) * DT).exp()) + 1e-3))
}

/// The furthest that anything flung gets in its first tick, wherever it is.
fn flung_step() -> f32 {
    RAM_FLINGS * (1.0 - (-THROW_DECAY * DT).exp()) + 1e-3
}

/// If a samurai pushed it off as it was put down: which way, and how far that can have been. It has to have lain in them before room was made, and to end up
/// touching them still: that it is near them proves nothing. `samurai` is where each of them stood before that, and where they stand now.
fn pushed_off(from: Vec2, to: Vec2, shape: Shape, samurai: impl Iterator<Item = (Vec2, Vec2)>) -> Option<(Vec2, f32)> {
    let touch = radius_of(shape) + SAMURAI_RADIUS;
    let deep =
        samurai.filter(|(_, is)| is.distance(to) < touch).map(|(was, _)| ((from - was).normalize_or_zero(), touch - was.distance(from)));
    deep.filter(|(_, deep)| *deep > 0.0).max_by(|a, b| a.1.total_cmp(&b.1))
}

/// How far to the side of the way it is flung something may get in that tick: nothing else moves it then.
const ASIDE: f32 = 0.01;

/// Whether it got further in a tick than it may, `step` along the floor and `up` in height. More than the ordinary has to be accounted for: it was flung as
/// it was put down, and went that way and no further than that sends it, or it was pushed off a samurai, and without what that can have been the
/// ordinary is left. What is still held is neither.
fn armful_jumped(
    step: Vec2,
    up: f32,
    put: bool,
    (from, to): (Shape, Shape),
    pushed: Option<(Vec2, f32)>,
    flight: Option<(Vec2, f32)>,
) -> bool {
    let most = if put { armful(from, to) } else { ARMFUL_STEP };
    if step.length().max(up) <= most {
        return false;
    }
    let flown = |(way, far): (Vec2, f32)| {
        let along = step.dot(way);
        (0.0..=far).contains(&along) && step.perp_dot(way).abs() <= ASIDE && step.length() <= flung_step()
    };
    let shoved =
        |(way, deep): (Vec2, f32)| step.length() <= ARMFUL_PUSHED && (step - way * step.dot(way).clamp(0.0, deep)).length() <= most;
    !put || up > most || !(flight.is_some_and(flown) || pushed.is_some_and(shoved))
}

/// The same leap is a fault unless that very piece has been flung as it was put down, and then only as far and the way that it was flung.
#[test]
fn an_armful_leaps_only_if_a_rammer_flings_it() {
    let by_it = [Event::Joined { piece: 149 }, Event::Flung { by: 19, piece: 149, dir: Vec2::Y }];
    let other = [Event::Joined { piece: 149 }, Event::Flung { by: 19, piece: 92, dir: Vec2::Y }];
    let slammed = [Event::Slammed { piece: 19, pos: Vec2::ZERO }, Event::Flung { by: 19, piece: 149, dir: Vec2::Y }];
    let jumped = |events: &[Event], place: Place, to: Shape, step: Vec2, up: f32, put: bool| {
        armful_jumped(step, up, put, (Shape::Upper, to), None, flight(events, 149, to, place))
    };
    let torso = |events: &[Event], place: Place, step: Vec2, up: f32, put: bool| jumped(events, place, Shape::Upper, step, up, put);
    // As it happened in the Bathhouse, and about as far as it can be in the fair.
    let (wet, dry) = (Vec2::Y * 0.17919542, Vec2::Y * 0.31);
    assert!(!torso(&by_it, Place::Bath, wet, 0.0, true) && !torso(&by_it, Place::Fair, dry, 0.0, true));
    assert!(torso(&by_it, Place::Bath, Vec2::Y * 0.25, 0.0, true) && torso(&by_it, Place::Fair, Vec2::Y * 0.33, 0.0, true));
    // The right length across the way it was flung, against it, and with a leap in height.
    for (place, step) in [(Place::Bath, wet), (Place::Fair, dry)] {
        assert!(torso(&by_it, place, step.perp(), 0.0, true) && torso(&by_it, place, -step, 0.0, true));
        assert!(torso(&by_it, place, step, 0.25, true));
        // Not flung, another one flung, and still held.
        assert!(torso(&by_it[..1], place, step, 0.0, true) && torso(&other, place, step, 0.0, true));
        assert!(torso(&by_it, place, step, 0.0, false));
    }
    // Nor what an armful may do anyway, to the side, on top of all that the throw does.
    assert!(torso(&by_it, Place::Bath, vec2(0.149, 0.179), 0.0, true) && torso(&by_it, Place::Bath, vec2(-0.149, 0.179), 0.0, true));
    // A run does not send a whole one so far, nor a slam anything.
    assert!(jumped(&by_it, Place::Fair, Shape::Whole, dry, 0.0, true));
    assert!(!torso(&slammed, Place::Fair, Vec2::Y * 0.23, 0.0, true) && torso(&slammed, Place::Fair, dry, 0.0, true));
}

/// Whoever stands near does not account for it. It has to have been in them, that deep, and to have gone away from them.
#[test]
fn only_a_samurai_it_lay_in_pushes_an_armful_off() {
    let touch = radius_of(Shape::Upper) + SAMURAI_RADIUS;
    let jumped = |from: Vec2, to: Vec2| {
        let pushed = pushed_off(from, to, Shape::Upper, [(Vec2::ZERO, Vec2::ZERO)].into_iter());
        armful_jumped(to - from, 0.0, true, (Shape::Upper, Shape::Upper), pushed, None)
    };
    let deep = |d: f32| vec2(touch - d, 0.0);
    assert!(!jumped(deep(0.25), deep(0.02)));
    // Beside them, but never in them, hardly in them, and further than out of them.
    assert!(jumped(deep(-0.05), vec2(touch - 0.1, 0.25)) && jumped(deep(0.02), vec2(touch - 0.1, 0.25)) && jumped(deep(0.1), deep(-0.1)));
    // In them, but it went across or further in.
    assert!(jumped(deep(0.25), deep(0.25) + vec2(0.0, 0.2)) && jumped(deep(0.02), deep(0.25)));
}

/// The furthest that anything ever gets in a tick: a torso that is knocked away hard, in its first, while it is still being eased out of a stall that has
/// come down on it.
fn longest_step() -> f32 {
    KNOCK_AWAY * STRONG_BAT * THROW_DECAY * (-THROW_DECAY * DT).exp() * DT + geom::EASE + 1e-3
}

/// Before each tick: phones that go missing, and whoever cannot fall.
fn come_and_go(c: &Setup, s: &mut Sim) {
    if c.immortal {
        s.world_mut().players.iter_mut().for_each(|p| p.balance = 3);
    }
    if c.away && c.players >= 3 {
        let (t, last) = (s.world().tick, c.players - 1);
        // Seven seconds gone out of every twenty; from 200 s on for good.
        let into = t % (20 * TICK_HZ);
        if t == 200 * TICK_HZ || t < 200 * TICK_HZ && into == 5 * TICK_HZ {
            s.set_here(last, false);
        } else if t < 200 * TICK_HZ && into == 12 * TICK_HZ {
            s.set_here(last, true);
        }
    }
}

fn play(c: Setup, found: &mut Found) {
    let mut s = Sim::new(RunConfig { seed: c.seed, players: c.players, scenario: c.scenario, place: c.place, ..RunConfig::default() });
    let mut who = Players::new(&c);
    let arena = arena::Arena::of(c.place);
    // Huggers come in no mode, but they keep their rules: two are in the Bathhouse from the first.
    if c.place == Place::Bath {
        for gate in &arena.spawns[..HUGGERS] {
            s.spawn_zombie(ZombieKind::Hugger, gate.pos + gate.facing, 0.0);
        }
    }
    let mut was: BTreeMap<PieceId, Was> = BTreeMap::new();
    // Every part that was on its way home as the last tick ended, and to whom.
    let mut on_way: Vec<(PieceId, PieceId)> = Vec::new();
    let mut halved: BTreeMap<PieceId, u32> = BTreeMap::new();
    let (mut last_came, mut last_full, mut waiting) = (0u32, 0u32, Waiting::default());
    let night = c.scenario == Scenario::Night;
    found.nights += 1;
    for _ in 0..c.secs * TICK_HZ {
        if s.world().over.is_some() {
            break;
        }
        come_and_go(&c, &mut s);
        let inputs = who.next(s.world());
        // Joining goes by who stands as the tick begins, and by where the pieces were then.
        let up: Vec<bool> = s.world().players.iter().map(standing).collect();
        let stood: Vec<Vec2> = s.world().players.iter().map(|p| p.pos).collect();
        let (before, lay, fallen) = (s.world().pieces.len(), small(&s), s.world().fallen_stalls());
        s.step(&inputs);
        let w = s.world();
        let tick = w.tick;
        let at = |what: String| format!("{c:?} tick {tick}: {what}");
        let near_then = |p: Vec2| {
            // Whoever is pushed in the same tick may come nearer by it, after that has been decided.
            let near = w.players.iter().zip(&stood).zip(&up).filter(|s| *s.1).map(|((s, was), _)| s.pos.distance(p).max(was.distance(p)));
            near.fold(f32::MAX, f32::min)
        };
        let near = |p: Vec2| w.players.iter().filter(|s| standing(s)).map(|s| s.pos.distance(p)).fold(f32::MAX, f32::min);
        for (k, moved) in s.made_room().iter().enumerate() {
            found.most("moved to where there is room, a tick", *moved, || at(format!("player {k}")));
            if *moved > 1.3 + 1e-3 {
                found.fault("moved more than 1.3 m to where there is room", || at(format!("player {k}: {moved} m")));
            }
        }
        let seen = |p: Vec2| {
            w.players.iter().filter(|s| !matches!(s.stance, Stance::Away { .. })).map(|s| s.pos.distance(p)).fold(f32::MAX, f32::min)
        };
        for (name, what) in wrong_with(&s) {
            found.fault(name, || at(what));
        }
        let whole = w.pieces.iter().filter(|p| p.shape == Shape::Whole).count();
        found.most("pieces", w.pieces.len() as f32, || at(String::new()));
        found.most("on their feet", whole as f32, || at(String::new()));

        // A blow of this very tick counts for the joins of it.
        for e in s.events() {
            let mut hit = |id: PieceId| {
                if let Some(o) = was.get_mut(&id) {
                    o.hit_at = tick;
                }
            };
            match *e {
                Event::Cut { kept, .. } => hit(kept),
                Event::Bat { piece, .. } => hit(piece),
                Event::StallDown { stall } => {
                    let spot = &arena.stalls[stall as usize];
                    for o in was.values_mut() {
                        let big = matches!(o.p.shape, Shape::Whole | Shape::Upper | Shape::Legs);
                        let reach = if big { radius_of(o.p.shape) } else { 0.0 };
                        if o.p.pos.distance(o.p.pos.clamp(spot.min, spot.max)) <= reach {
                            o.hit_at = tick;
                        }
                    }
                }
                _ => {}
            }
        }

        // Whatever a blade can cut comes apart, however many pieces there are.
        // What another blade has cut in this very tick has only what that left it.
        let (mut len, mut left): (usize, Vec<(PieceId, Parts)>) = (before, Vec::new());
        let parts = |left: &[(PieceId, Parts)], id: PieceId| {
            left.iter().rev().find(|l| l.0 == id).map(|l| l.1).or_else(|| was.get(&id).map(|o| o.p.parts))
        };
        for e in s.events() {
            match *e {
                Event::Cut { kept, seam, .. } => {
                    // From 96 on a blade once cut nobody but whole ones, and from 112 on nobody.
                    if len >= 96 {
                        found.count("cut with 96 pieces or more", || at(format!("{len} pieces, {e:?}")));
                    }
                    if matches!(seam, Seam::Fingers(_)) {
                        found.fault("a hand came apart", || at(format!("{e:?}")));
                    }
                    len += 1;
                    if let Some(had) = parts(&left, kept) {
                        left.push((kept, had.without(off(seam))));
                    }
                }
                Event::Bat { player, piece, .. } => {
                    let from_below = match w.players[player as usize].stance {
                        Stance::Slash { swing, .. } => matches!(swing, Swing::UpLeft | Swing::UpRight),
                        Stance::Spin { .. } => false,
                        // Struck down in the same tick: nobody knows how the blade came.
                        _ => true,
                    };
                    if let Some(p) = parts(&left, piece).filter(|p| can_be_cut(*p, from_below)) {
                        found.fault("struck and not cut", || at(format!("{len} pieces, {p:?}, {e:?}")));
                    }
                }
                Event::Joined { .. } | Event::Crumbled { .. } => len -= 1,
                Event::Arrive { piece, .. } if !was.contains_key(&piece) => len += 1,
                _ => {}
            }
        }
        let waits = waiting.see(&s);
        if !night || w.score.seconds() as f32 >= ACTS[1] {
            found.most(NEW, waits.new, || at(String::new()));
            found.most("nobody new with nothing to get up, seconds", waits.new_held, || at(String::new()));
            found.most(BARE, waits.bare, || at(String::new()));
            found.most("nobody on their feet with nothing to get up, seconds", waits.bare_held, || at(String::new()));
        }
        if len != w.pieces.len() {
            found.fault("pieces that nothing accounts for", || at(format!("{len} and {}", w.pieces.len())));
        }

        // Coming and going.
        let (mut came, mut cut, mut joined): (Vec<PieceId>, Vec<PieceId>, Vec<PieceId>) = Default::default();
        let mut crumbled: Vec<PieceId> = Vec::new();
        let mut dropped = 0;
        for e in s.events() {
            match *e {
                Event::Arrive { piece, .. } => came.push(piece),
                Event::Cut { loose, kept, seam, .. } => {
                    cut.push(loose);
                    if let Some(o) = was.get_mut(&kept) {
                        o.cut_at = Some(tick);
                    }
                    if seam == Seam::Waist {
                        halved.insert(kept, tick);
                    }
                }
                Event::Joined { piece } => joined.push(piece),
                Event::Crumbled { piece, .. } => crumbled.push(piece),
                _ => {}
            }
        }
        // Why anything goes to dust: more small parts than 40 and the places above that, or more than 180 pieces. Never a leg or a body, and but for the 180 nothing that was cut less
        // than 2 s ago, runs home or attacks.
        let new = came.iter().filter(|id| !was.contains_key(id)).count();
        let here = w.players.iter().filter(|p| p.connected).count().max(1);
        let (floor, ceiling) = (lay + 2 * cut.len() > 40 + [16, 20, 28, 28][here - 1], before + cut.len() + new > 180);
        for id in &crumbled {
            found.count("crumbled", || at(String::new()));
            if ceiling {
                found.count("crumbled at the ceiling", || at(String::new()));
            } else if !floor {
                found.fault("crumbled for nothing", || at(format!("{lay} small parts and {before} pieces before, {} cuts", cut.len())));
            }
            let Some(o) = was.get(id) else {
                if !ceiling {
                    found.fault("crumbled as it was cut off", || at(format!("{id}")));
                }
                continue;
            };
            if !matches!(o.p.shape, Shape::Arm | Shape::Sleeve | Shape::Hand) {
                found.fault("a leg or a body crumbled", || at(format!("{:?}", o.p)));
            }
            // An attack that went on until this tick is over before anything crumbles, if a blow met it, if whom it is meant for fell or left, or if this
            // was the last tick of its strike. For no other reason.
            let struck = s.events().iter().any(|e| matches!(e, Event::Bat { piece, .. } | Event::Flung { piece, .. } if piece == id));
            let alone = w.players.get(o.p.target as usize).is_none_or(|p| !standing(p));
            let over = matches!(o.p.mind, Mind::Strike { t, total, .. } if t + DT >= total - 1e-3);
            let attacks = matches!(o.p.mind, Mind::WindUp { .. } | Mind::Strike { .. });
            if attacks && !ceiling && (struck || alone || over) {
                let why = if struck {
                    "struck"
                } else if alone {
                    "nobody there to attack"
                } else {
                    "its strike was over"
                };
                found.count("crumbled in the tick in which its attack ended", || at(format!("{why}: {:?}", o.p)));
            }
            let busy = o.p.homeward || attacks && !(struck || alone || over);
            if !ceiling && (busy || o.cut_at.is_some_and(|t| tick - t < 2 * TICK_HZ)) {
                let of: Vec<_> = s.events().iter().filter(|e| format!("{e:?}").contains(&format!("piece: {id},"))).collect();
                let whom = w.players.get(o.p.target as usize).map(|p| (p.connected, p.stance, p.pos));
                found.fault("crumbled too soon", || at(format!("cut at {:?}: {:?}; {before} pieces, {of:?}, at {whom:?}", o.cut_at, o.p)));
            }
        }
        if waits.full {
            last_full = w.score.ticks;
        }
        if w.score.seconds() as f32 >= ACTS[1] {
            let wait = (w.score.ticks - last_came.max(last_full)) as f32 * DT;
            found.most("wait with room", wait, || at(String::new()));
        }
        if !came.is_empty() {
            if w.score.seconds() as f32 >= ACTS[1] {
                let wait = (w.score.ticks - last_came) as f32 * DT;
                found.most("wait for an arrival", wait, || at(String::new()));
            }
            last_came = w.score.ticks;
        }
        for p in &w.pieces {
            if tick > 1 && !was.contains_key(&p.id) && !came.contains(&p.id) && !cut.contains(&p.id) {
                found.fault("out of nowhere", || at(format!("{p:?}")));
            }
            if came.contains(&p.id) {
                if let Some(o) = was.get(&p.id) {
                    if seen(o.p.pos) <= STRAGGLER - 0.2 {
                        found.fault("gone in sight", || at(format!("{} m off: {:?}", seen(o.p.pos), o.p)));
                    }
                    if matches!(o.p.mind, Mind::Held { .. }) || o.p.shape != Shape::Whole {
                        found.fault("a piece taken round", || at(format!("{:?}", o.p)));
                    }
                }
            }
        }
        for (id, o) in &was {
            if !w.pieces.iter().any(|p| p.id == *id) && !crumbled.contains(id) {
                dropped += 1;
                // Into which it went. That may itself have gone on into another in the same tick, or, out of everybody's sight, to another gate: then what
                // counts is where it was.
                let there = |j: &&PieceId| w.pieces.iter().find(|p| p.id == **j).filter(|p| !came.contains(&p.id));
                let now = joined.iter().filter_map(|j| there(&j)).filter(|b| b.parts.singly().any(o.p.parts.singly()));
                let gone = joined.iter().filter(|j| **j != *id && there(j).is_none()).filter_map(|j| was.get(j));
                let best = now.map(|b| b.pos).chain(gone.map(|g| g.p.pos)).map(|at| at.distance(o.p.pos)).fold(f32::MAX, f32::min);
                if best > 1.6 {
                    found.fault("gone without a join", || at(format!("{:?}, nearest join {best}", o.p)));
                }
            }
        }
        for id in &cut {
            if !w.pieces.iter().any(|p| p.id == *id) && !crumbled.contains(id) {
                found.count("cut off and joined on in the same tick", || at(format!("{id}: {:?}", s.events())));
                dropped += 1;
            }
        }
        if joined.iter().any(|id| !w.pieces.iter().any(|p| p.id == *id)) {
            found.count("joined twice in one tick", || at(format!("{:?}", s.events())));
        }
        if dropped != joined.len() {
            found.fault("joins and pieces gone do not match", || at(format!("{dropped} and {}", joined.len())));
        }
        // What went on to which body: something of its kind that is gone, with just the parts the body has more now. Where two would do, the nearest pair of
        // all goes first, and nothing goes on to two bodies.
        let mut pairs: Vec<(f32, PieceId, PieceId)> = Vec::new();
        for b in w.pieces.iter().filter(|b| joined.contains(&b.id)) {
            // A single leg goes on like a pair, and makes one with the other.
            let own = |o: &Was| o.p.kind == b.kind || !o.p.parts.singly().any(Parts::LEGS.singly());
            let gone = |id| !w.pieces.iter().any(|p| p.id == id) && !crumbled.contains(&id);
            let more = b.parts.singly().0 & !was.get(&b.id).map_or(0, |o| o.p.parts.singly().0);
            let those =
                was.values().filter(|o| own(o) && gone(o.p.id) && o.p.parts.singly().0 == more && b.parts.singly().has(o.p.parts.singly()));
            pairs.extend(those.map(|o| (o.p.pos.distance(b.pos), b.id, o.p.id)));
        }
        pairs.sort_by(|x, y| x.0.total_cmp(&y.0));
        let mut went_on: BTreeMap<PieceId, PieceId> = BTreeMap::new();
        for (_, body, part) in pairs {
            if !went_on.contains_key(&body) && !went_on.values().any(|p| *p == part) {
                went_on.insert(body, part);
            }
        }
        // Put together by a hugger.
        let mut by_hand: Vec<PieceId> = Vec::new();
        // The parts that have come home to one body in this tick, and to which: they do not count for another. A body that two come home to is told of
        // as joined twice.
        let mut used: BTreeMap<PieceId, PieceId> = BTreeMap::new();
        for id in &joined {
            let Some(b) = w.pieces.iter().find(|p| p.id == *id) else { continue };
            // Cut or knocked a moment ago, and already on again.
            let fresh = |o: &Was| {
                o.hit_at > 0 && tick - o.hit_at < secs(0.75) && b.parts.singly().has(o.p.parts.singly()) && o.p.pos.distance(b.pos) < 1.6
            };
            let gone = was.iter().any(|(id, o)| fresh(o) && !w.pieces.iter().any(|p| p.id == *id));
            if gone || was.get(id).is_some_and(fresh) {
                found.count("on again within 0.75 s of a blow", || at(format!("{b:?}")));
            }
            if b.shape == Shape::Whole && halved.get(id).is_some_and(|t| tick - t < 2 * TICK_HZ) {
                found.count("cut in two and whole again within 2 s", || at(format!("{} m: {b:?}", near(b.pos))));
            }
            found.count("joins", || at(String::new()));
            // Whether a hugger did it: the body or what went on to it was in its arms, which may be on the far side of it from the other.
            let held = |o: &Was| matches!(o.p.mind, Mind::Held { .. });
            let part = went_on.get(id).and_then(|part| was.get(part));
            let hugged = was.get(id).is_some_and(held) || part.is_some_and(held);
            if hugged {
                by_hand.push(*id);
                // Whichever of the two is gone, it was as good as there.
                if let (Some(o), Some(part)) = (was.get(id), part) {
                    let apart = o.p.pos.distance(part.p.pos).max((o.p.y - part.p.y).abs());
                    found.most("apart as a hugger joins them", apart, || at(format!("{:?} and {:?}", o.p, part.p)));
                    if apart > armful(o.p.shape, b.shape) + 1e-4 {
                        found.fault("an armful jumped", || at(format!("{apart} m on to the other: {:?} and {:?}", o.p, part.p)));
                    }
                }
            } else {
                if night {
                    found.count("joins by themselves", || at(String::new()));
                }
                let both = [was.get(id), part];
                let lost = was.values().filter(|o| !w.pieces.iter().any(|p| p.id == o.p.id) && !crumbled.contains(&o.p.id));
                let ran_home = ran_home(b, was.get(id), part, &on_way, lost, &mut used);
                // For what has run home only the home counts, for any two others both of them.
                let asked = if ran_home { [was.get(id), None] } else { both };
                let dist = asked.iter().flatten().map(|o| near_then(o.p.pos)).fold(f32::MAX, f32::min);
                if dist < REUNITE_SCARE {
                    found.fault("joined under somebody's nose", || at(format!("{dist} m, ran home: {ran_home}: {b:?}")));
                }
                // What has run home does not ask about bruises: it was struck before it set out, or the home was.
                if with_fresh_bruises(both, ran_home, tick) {
                    let two = both.map(|o| o.map(|o| (tick - o.hit_at, format!("{:?}", o.p))));
                    let gone = was
                        .iter()
                        .filter(|(id, _)| !w.pieces.iter().any(|p| p.id == **id))
                        .map(|o| (o.1.p.id, o.1.p.parts, o.1.p.homeward));
                    found.fault("joined with fresh bruises", || {
                        at(format!("{b:?} out of {two:?}, gone {:?}, {:?}", gone.collect::<Vec<_>>(), s.events()))
                    });
                }
            }
        }

        // Charges and lunges.
        for e in s.events() {
            let (k, id, hurt) = match *e {
                Event::Hurt { player, piece, .. } | Event::Tripped { player, piece } => (player as usize, piece, true),
                Event::Dodge { player, piece } => (player as usize, piece, false),
                _ => continue,
            };
            let Some(p) = w.pieces.iter().find(|p| p.id == id) else {
                found.fault("hurt by nobody", || at(format!("{e:?}")));
                continue;
            };
            // What a Lobber threw has come down on them in this very tick: in its circle.
            let fell = s.events().iter().find_map(|e| match e {
                Event::CameDown { piece, pos } if *piece == id => Some(*pos),
                _ => None,
            });
            if let Some(at_) = fell {
                if w.players[k].pos.distance(at_) > THROW_RADIUS + 1e-2 {
                    found.fault("hurt outside its circle", || at(format!("{e:?} {p:?}")));
                }
                continue;
            }
            let Mind::Strike { attack, .. } = p.mind else {
                found.fault("hurt by somebody at rest", || at(format!("{e:?} {p:?}")));
                continue;
            };
            let you = &w.players[k];
            let d = you.pos - p.pos;
            if hurt {
                found.count(if is_charge(attack) { "hurt by a charge" } else { "hurt by anything else" }, || at(format!("{e:?}")));
            }
            if is_charge(attack) && hurt {
                // A Rammer is wider as it runs, and so is the line that it shows.
                let touch = ram_of(p, w.ground()).map_or(radius_of(p.shape) + SAMURAI_RADIUS, |ram| ram.half_width);
                // A crooked one turns with its line.
                let way = if matches!(attack, AttackKind::LegCharge | AttackKind::Hop) { p.yaw } else { p.aim };
                if d.length() > touch + 1e-3 || d.dot(geom::dir(way)) < -HIT_PAD - 1e-3 {
                    found.fault("hurt by a charge that did not touch", || at(format!("{} m: {p:?} {you:?}", d.length())));
                }
            }
            let shape = attack_shape(attack, p.kind).1;
            if matches!(shape, Footprint::Lane { .. }) && !is_charge(attack) && hurt && d.dot(geom::dir(p.aim)) < -HIT_PAD - 1e-3 {
                found.fault("hurt from in front by one who had gone by", || at(format!("{p:?} {you:?}")));
            }
            // Any other blow is felt where the body and its arm are drawn. A slam stays inside its circle.
            if hurt && !is_charge(attack) {
                if !touch::touches(p, w, touch::drawn_from(p), you.pos) {
                    found.fault("hurt by a blow that did not touch", || at(format!("{p:?} {you:?}")));
                }
                // `timer` and `timer2` say where it began: that was asked until 27 December 2026.
                if !mind::footprint_hits(shape, vec2(p.timer, p.timer2), p.aim, you.pos, f32::MAX) {
                    found.count("hurt, but not from where the blow began", || at(format!("{p:?} {you:?}")));
                }
            }
            if hurt && w.pieces.len() > 112 {
                found.count("hurt with more than 96 pieces about", || at(format!("{e:?}")));
            }
            if hurt && !standing_or_just_down(you) {
                found.fault("hurt while away", || at(format!("{you:?}")));
            }
            if let Some(o) = was.get_mut(&id) {
                o.struck[k] += 1;
                if o.struck[k] > 1 {
                    found.fault("struck twice by one blow", || at(format!("{e:?} {p:?}")));
                }
            }
        }
        for e in s.events() {
            if let Event::WindUp { piece, attack } = *e {
                let p = w.pieces.iter().find(|p| p.id == piece).unwrap();
                let you = &w.players[p.target as usize];
                // The steam is asked about before the tick is counted.
                let thick = |q: Vec2| steam_at(w.score.ticks.saturating_sub(1), q);
                // The quarters have sharp edges, and who stands on one may be pushed over it and back in the tick.
                let all = |p: Vec2| {
                    [Vec2::ZERO, Vec2::X, -Vec2::X, Vec2::Y, -Vec2::Y].map(|d| thick(p + d * 0.05)).into_iter().fold(1.0, f32::min)
                };
                let blind = c.place == Place::Bath && (all(p.pos) >= STEAM_HIDES + 0.02 || all(you.pos) >= STEAM_HIDES + 0.02);
                let runs = matches!(attack, AttackKind::Dash | AttackKind::LegCharge | AttackKind::Hop | AttackKind::Ram);
                if blind && runs {
                    found.fault("a dash in steam", || at(format!("{p:?} at {:?}", you.pos)));
                }
                if c.place == Place::Bath && runs {
                    found.count("dashes begun in the Bathhouse", || at(String::new()));
                }
                if !standing(you) && !matches!(you.stance, Stance::Down { t: 0.0 }) {
                    found.fault("at somebody who is out of it", || at(format!("{p:?} {you:?}")));
                }
            }
        }
        let huggers = w.pieces.iter().filter(|p| p.kind == ZombieKind::Hugger && p.shape == Shape::Whole).count();
        found.most("whole huggers", huggers as f32, || at(String::new()));
        // Attackers.
        let at_it = |k: usize| {
            w.pieces.iter().filter(|p| matches!(p.mind, Mind::WindUp { .. } | Mind::Strike { .. }) && p.target as usize == k).count()
        };
        let all: usize = (0..w.players.len()).map(at_it).sum();
        for k in 0..w.players.len() {
            if at_it(k) as u32 > TOKENS_MAX {
                let who = w.pieces.iter().filter(|p| p.target as usize == k).map(|p| (p.kind, p.shape, p.mind));
                let who: Vec<_> = who.filter(|p| matches!(p.2, Mind::WindUp { .. } | Mind::Strike { .. })).collect();
                found.fault("too many at one", || at(format!("{} at {k}: {who:?}", at_it(k))));
            }
        }
        if w.players.len() >= 3 && all as u32 > MOB_ATTACKERS {
            found.fault("too many at them all", || at(format!("{all}")));
        }

        // Huggers and what they hold.
        let held: Vec<(&Piece, PieceId)> =
            w.pieces.iter().filter_map(|p| if let Mind::Held { by } = p.mind { Some((p, by)) } else { None }).collect();
        // A Lobber holds something as well.
        let throws = |by: PieceId| w.pieces.iter().any(|h| h.id == by && h.kind == ZombieKind::Lobber);
        let loads = held.iter().filter(|h| throws(h.1)).count();
        if held.len() - loads > HUGGERS || loads > LOBBERS_MOST {
            found.fault("more held than huggers", || at(format!("{} and {loads}", held.len() - loads)));
        }
        for (n, &(p, by)) in held.iter().enumerate() {
            match w.pieces.iter().find(|h| h.id == by) {
                Some(h)
                    if h.kind == ZombieKind::Hugger && h.shape == Shape::Whole
                        || h.kind == ZombieKind::Lobber && matches!(h.shape, Shape::Whole | Shape::Upper) =>
                {
                    // Checked after the hugger has moved on by one tick.
                    if h.pos.distance(p.pos) > 1.3 {
                        found.fault("held at arm's length and more", || at(format!("{} m {p:?} {h:?}", h.pos.distance(p.pos))));
                    }
                    if matches!(h.mind, Mind::Tumble { .. } | Mind::Tripped { .. } | Mind::Arrive { .. })
                        && was.get(&p.id).is_some_and(|o| o.held_since.is_some_and(|t| tick - t > 1))
                    {
                        found.fault("held by one who is down", || at(format!("{p:?} {h:?}")));
                    }
                }
                h => found.fault("held by nobody", || at(format!("{p:?} {h:?}"))),
            }
            if held[..n].iter().any(|o| o.1 == by) {
                found.fault("one hugger with two", || at(format!("{p:?}")));
            }
        }

        // Every piece from one tick to the next.
        let mut now = BTreeMap::new();
        for p in &w.pieces {
            let mut n = was.remove(&p.id).unwrap_or(Was {
                p: p.clone(),
                anchor: p.pos,
                since: tick,
                held_since: None,
                carried: 0,
                wet_since: None,
                struck: [0; MAX_PLAYERS],
                hit_at: 0,
                cut_at: cut.contains(&p.id).then_some(tick),
            });
            let step = n.p.pos.distance(p.pos);
            let put = by_hand.contains(&p.id);
            let excused = came.contains(&p.id) || joined.contains(&p.id) && !put;
            // A stall coming down shoves them clear quicker than that.
            let shoved =
                s.events().iter().any(|e| matches!(e, Event::StallDown { .. })) || w.stalls.iter().any(|s| matches!(s, Stall::Down { .. }));
            // In a hugger's arms, on the way down out of them, and as it goes on to the other or the other to it: a step at a time.
            if put || matches!(p.mind, Mind::Held { .. }) {
                let most = step.max((p.y - n.p.y).abs());
                let how = if put { "joined by a hugger, a tick" } else { "held, a tick" };
                found.most(how, most, || at(format!("{} m up at {} to {} up at {}", n.p.y, n.p.pos, p.y, p.pos)));
                // Put down as a body where a samurai stands, it is pushed off them as well.
                let samurai = s.before_room().iter().zip(&w.players).map(|(was, s)| (*was, s.pos));
                let pushed = pushed_off(n.p.pos, p.pos, p.shape, samurai);
                let flown = flight(s.events(), p.id, p.shape, w.place);
                if armful_jumped(p.pos - n.p.pos, (p.y - n.p.y).abs(), put, (n.p.shape, p.shape), pushed, flown) {
                    found.fault("an armful jumped", || at(format!("{most} m, {how}: from {} m up at {} to {p:?}", n.p.y, n.p.pos)));
                }
            } else if !excused && !shoved && step > 0.45 && step <= longest_step() {
                found.count("shoved half a metre in a tick", || at(format!("{step} m from {} to {}", n.p.pos, p.pos)));
            } else if !excused && step > longest_step() {
                found.fault("jumped", || at(format!("{step} m from {} {:?} to {p:?}", n.p.pos, n.p.mind)));
            }
            // A stall that has come down is solid for all that is big: nobody gets from one side of it to the other. But whoever it came down on goes out by
            // the shortest way: that can be the other side for one who is under the very middle of it, where a wall is in the way on their own.
            if matches!(p.shape, Shape::Whole | Shape::Upper | Shape::Legs | Shape::Leg) && !came.contains(&p.id) {
                for (_, spot) in arena.stalls.iter().enumerate().filter(|(i, _)| (fallen & w.fallen_stalls()) >> i & 1 == 1) {
                    let across = if spot.max.x - spot.min.x < spot.max.y - spot.min.y { Vec2::X } else { Vec2::Y };
                    let (off, end) = (|q: Vec2| (q - (spot.min + spot.max) * 0.5).dot(across), |q: Vec2| q.clamp(spot.min, spot.max) - q);
                    let along = |q: Vec2| end(q).dot(Vec2::ONE - across) == 0.0;
                    let over = along(n.p.pos) && along(p.pos) && off(n.p.pos) * off(p.pos) < 0.0;
                    let r = radius_of(p.shape);
                    // How far it is to a free place on this side, 1 or -1: straight off the stall, and so far along it.
                    let out = |side: f32| {
                        let far = (spot.max - spot.min).dot(across) * 0.5 + r + 1e-3 - side * off(n.p.pos);
                        let to = n.p.pos + across * side * far;
                        let step = |k: i32| (Vec2::ONE - across) * (k as f32 * 0.01);
                        let free = |k: &i32| geom::is_free(arena, to + step(*k), r) || geom::is_free(arena, to - step(*k), r);
                        far + (0..=100).find(free).map_or(9.0, |k| k as f32 * 0.01)
                    };
                    let own = off(n.p.pos).signum();
                    if over && out(own) > out(-own) - 0.06 {
                        found.count("slid off a stall on its other side, which was nearer", || {
                            at(format!("{} from {} to {}", spot.id, n.p.pos, p.pos))
                        });
                    } else if over {
                        found.fault("through a stall", || at(format!("{} from {} {:?} to {p:?}", spot.id, n.p.pos, n.p.mind)));
                    }
                }
            }
            if !excused {
                found.most("step", step, || at(format!("from {} {:?} to {p:?}", n.p.pos, n.p.mind)));
            }
            if s.events().iter().any(|e| {
                matches!(e, Event::Cut { kept, loose, .. } if *kept == p.id || *loose == p.id)
                    || matches!(e, Event::Bat { piece, .. } if *piece == p.id)
            }) {
                n.hit_at = tick;
                if matches!(n.p.mind, Mind::Away { .. } | Mind::Held { .. }) {
                    found.fault("cut in the water or in somebody's arms", || at(format!("{:?}", n.p)));
                }
            }
            if !matches!(p.mind, Mind::Strike { .. }) {
                n.struck = [0; MAX_PLAYERS];
            }
            n.held_since = matches!(p.mind, Mind::Held { .. }).then_some(n.held_since.unwrap_or(tick));
            // Waiting for a place to stand does not count: that is allowed for as long as it takes.
            n.carried = if n.held_since.is_none() { 0 } else { n.carried + (whole + 4 < common::MOST[c.players as usize - 1].0) as u32 };
            found.most("carried with room, seconds", n.carried as f32 * DT, || at(format!("{p:?}")));
            if n.held_since.is_some_and(|t| tick - t == 30 * TICK_HZ) {
                found.count("carried for more than 30 s", || at(format!("{p:?}")));
            }
            if let Some(t) = n.held_since {
                found.most("carried, seconds", (tick - t) as f32 * DT, || at(format!("{p:?}")));
            }
            let in_water = arena.pools.iter().any(|o| p.pos.cmpgt(o.min).all() && p.pos.cmplt(o.max).all());
            n.wet_since = in_water.then_some(n.wet_since.unwrap_or(tick));
            if let Some(t) = n.wet_since {
                found.most("in the water, seconds", (tick - t) as f32 * DT, || at(format!("{p:?}")));
            }
            // Under or beside anybody, fallen or not, there is a reason to stay.
            let beside = w.players.iter().any(|s| s.pos.distance(p.pos) < 5.0);
            if p.pos.distance(n.anchor) > 0.5 || !matches!(p.mind, Mind::Roam) || beside {
                (n.anchor, n.since) = (p.pos, tick);
            }
            let name = match p.shape {
                Shape::Whole => "rooted, whole",
                Shape::Upper => "rooted, upper",
                Shape::Legs => "rooted, legs",
                _ => "rooted, small",
            };
            found.most(name, (tick - n.since) as f32 * DT, || at(format!("{p:?} nearest {}", near(p.pos))));
            n.p = p.clone();
            now.insert(p.id, n);
        }
        was = now;
        on_way = s.homeward().collect();
    }
    if s.world().over.is_none() || c.immortal {
        let wait = (s.world().score.ticks - last_came) as f32 * DT;
        found.most("wait at the end", wait, || format!("{c:?}"));
    }
}

/// Mark 8 of `home.md`, by name: with room for one more on their feet, and nobody at all there.
const NEW: &str = "nobody new on their feet with room, seconds";
const BARE: &str = "nobody on their feet, seconds";

/// Arms, legs and hands lying about by themselves.
fn small(s: &Sim) -> usize {
    s.world().pieces.iter().filter(|p| !matches!(p.shape, Shape::Whole | Shape::Upper | Shape::Legs)).count()
}

/// What a cut at this seam takes off.
fn off(seam: Seam) -> Parts {
    let hand = |s| if s == Side::Left { Parts::PALM_L.with(Parts::FINGERS_L) } else { Parts::PALM_R.with(Parts::FINGERS_R) };
    match seam {
        Seam::Waist => Parts::LEGS.with(Parts::LEG_L).with(Parts::LEG_R),
        // The pair is written with one bit: what stays is the other leg.
        Seam::Hips => Parts::LEGS,
        Seam::Shoulder(s) => hand(s).with(if s == Side::Left { Parts::ARM_L } else { Parts::ARM_R }),
        Seam::Wrist(s) | Seam::Fingers(s) => hand(s),
    }
}

/// Whether what `body` has more now came home to it: only what was on its way to that very body counts, and only for one. Two may do so in the same
/// tick, as both its arms: then neither is all that it has more, and there is no `part`, but the two together are. `lost` is all that is gone from the
/// world and has not crumbled.
fn ran_home<'a>(
    body: &Piece,
    before: Option<&Was>,
    part: Option<&Was>,
    on_way: &[(PieceId, PieceId)],
    lost: impl Iterator<Item = &'a Was>,
    used: &mut BTreeMap<PieceId, PieceId>,
) -> bool {
    let bound = |o: &Was| on_way.contains(&(o.p.id, body.id));
    let free = |used: &BTreeMap<PieceId, PieceId>, id: PieceId| used.get(&id).is_none_or(|to| *to == body.id);
    if let Some(part) = part {
        let home = bound(part) && free(used, part.p.id);
        if home {
            used.insert(part.p.id, body.id);
        }
        return home;
    }
    let more = body.parts.singly().0 & !before.map_or(0, |o| o.p.parts.singly().0);
    let own: Vec<&Was> = lost.filter(|o| bound(o) && free(used, o.p.id) && o.p.parts.singly().0 & !more == 0).collect();
    let home = more != 0 && own.iter().fold(0, |all, o| all | o.p.parts.singly().0) == more;
    if home {
        used.extend(own.iter().map(|o| (o.p.id, body.id)));
    }
    home
}

/// What has run home does not ask about bruises, any two others do, both of them.
fn with_fresh_bruises(both: [Option<&Was>; 2], ran_home: bool, tick: u32) -> bool {
    !ran_home && both.iter().flatten().any(|o| o.hit_at > 0 && tick - o.hit_at < secs(UNHIT_FOR))
}

/// Two parts home in one tick are no fault, and a join too soon after a blow still is one: with one of the two or both only lying about, and with a
/// single part.
#[test]
fn fresh_bruises_are_told_from_parts_that_come_home_together() {
    let whole = sim(1, Scenario::Quiet, 3).world().pieces[0].clone();
    let was = |id, parts, homeward, hit_at| Was {
        p: Piece { id, parts, homeward, shape: cut::shape_of(parts), ..whole.clone() },
        anchor: whole.pos,
        since: 0,
        held_since: None,
        carried: 0,
        wet_since: None,
        struck: [0; MAX_PLAYERS],
        hit_at,
        cut_at: None,
    };
    let tick = 1000;
    let arm = |arm: Parts, palm, fingers| arm.with(palm).with(fingers);
    let (left, right) = (arm(Parts::ARM_L, Parts::PALM_L, Parts::FINGERS_L), arm(Parts::ARM_R, Parts::PALM_R, Parts::FINGERS_R));
    // Both arms, as it happened, and both legs.
    for (left, right) in [(left, right), (Parts::LEG_L, Parts::LEG_R)] {
        let rest = if left == Parts::LEG_L { whole.parts.without(Parts::LEGS) } else { whole.parts.without(left).without(right) };
        let body = |hit_at| was(whole.id, rest, false, hit_at);
        // Those that are homeward are on their way to `home`.
        let way = |two: [&Was; 2], home: PieceId| -> Vec<(PieceId, PieceId)> {
            two.into_iter().filter(|o| o.p.homeward).map(|o| (o.p.id, home)).collect()
        };
        let fault = |body: &Was, two: [&Was; 2], home: PieceId| {
            let came = ran_home(&whole, Some(body), None, &way(two, home), two.into_iter(), &mut BTreeMap::new());
            with_fresh_bruises([Some(body), None], came, tick)
        };
        let (l, r) = (was(whole.id + 1, left, true, 0), was(whole.id + 2, right, true, 0));
        let (lies_l, lies_r) = (was(whole.id + 1, left, false, 0), was(whole.id + 2, right, false, 0));
        let struck = body(tick - 73);
        assert!(!fault(&struck, [&l, &r], whole.id));
        assert!(fault(&struck, [&l, &lies_r], whole.id) && fault(&struck, [&lies_l, &r], whole.id));
        assert!(fault(&struck, [&lies_l, &lies_r], whole.id));
        // Both on their way to somebody else.
        assert!(fault(&struck, [&l, &r], whole.id + 3));
        // What has come home to one body does not do for another, though the same body may be asked again: it is told of once for each of them.
        let next = Piece { id: whole.id + 3, ..whole.clone() };
        let mut both = way([&l, &r], whole.id);
        both.extend(way([&l, &r], next.id));
        let mut used = BTreeMap::new();
        let mut came = |to: &Piece| ran_home(to, Some(&struck), None, &both, [&l, &r].into_iter(), &mut used);
        assert!(came(&whole) && !came(&next) && came(&whole));
        // Long after the blow anybody may.
        assert!(secs(UNHIT_FOR) < tick - 1 && !fault(&body(1), [&lies_l, &lies_r], whole.id));
    }
    let torso = was(whole.id, whole.parts.without(Parts::LEGS), false, tick - 73);
    let one = |part: &Was, home: PieceId| {
        let on_way: Vec<(PieceId, PieceId)> = [part].into_iter().filter(|o| o.p.homeward).map(|o| (o.p.id, home)).collect();
        let came = ran_home(&whole, Some(&torso), Some(part), &on_way, [].into_iter(), &mut BTreeMap::new());
        with_fresh_bruises([Some(&torso), Some(part)], came, tick)
    };
    let legs = |homeward| was(whole.id + 1, Parts::LEGS, homeward, 0);
    assert!(one(&legs(false), whole.id) && !one(&legs(true), whole.id) && one(&legs(true), whole.id + 3));
    // Nor does a single one do for two.
    let (part, next) = (legs(true), Piece { id: whole.id + 3, ..whole.clone() });
    let both = [(part.p.id, whole.id), (part.p.id, next.id)];
    let mut used = BTreeMap::new();
    let mut came = |to: &Piece| ran_home(to, Some(&torso), Some(&part), &both, [].into_iter(), &mut used);
    assert!(came(&whole) && !came(&next) && came(&whole));
}

/// What is wrong with a world at this moment: the same as `check_world` asks, told instead of asserted.
fn wrong_with(s: &Sim) -> Vec<(&'static str, String)> {
    let w = s.world();
    let mut wrong = Vec::new();
    let arena = arena::Arena::of(w.place);
    let mut seen: BTreeMap<PieceId, u16> = BTreeMap::new();
    for p in &w.pieces {
        let mask = seen.entry(p.origin).or_default();
        if *mask & p.parts.singly().0 != 0 {
            wrong.push(("a part twice", format!("{p:?}")));
        }
        *mask |= p.parts.singly().0;
        if p.shape != sev_sim::cut::shape_of(p.parts) || p.parts.0 == 0 {
            wrong.push(("not the shape of its parts", format!("{p:?}")));
        }
        if !(p.pos.is_finite() && p.vel.is_finite() && p.y.is_finite() && p.vy.is_finite() && p.yaw.is_finite() && p.aim.is_finite()) {
            wrong.push(("not a number", format!("{p:?}")));
        }
        let r = radius_of(p.shape);
        let off = arena.pools.iter().map(|o| p.pos.distance(p.pos.clamp(o.min, o.max))).fold(f32::MAX, f32::min);
        let may = matches!(p.mind, Mind::Tumble { .. } | Mind::Away { .. }) || p.y > 0.0 || p.vy > 0.0;
        if matches!(p.mind, Mind::Held { .. }) {
            if !geom::is_free(arena, p.pos, r - 0.02) {
                wrong.push(("carried through a wall or the pool", format!("{off} m from the water {p:?}")));
            }
        } else if off == 0.0 && !may {
            wrong.push(("dry in the pool", format!("{p:?}")));
        } else if off < r - 0.02 && !may {
            wrong.push(("over the edge of the pool", format!("{off} m {p:?}")));
        } else if off < r && p.shape == Shape::Whole {
            if off < r - 0.02 {
                wrong.push(("a whole one in the pool", format!("{off} m {p:?}")));
            }
        } else if matches!(p.mind, Mind::Thrown { .. }) {
            // Over everything.
        } else if off >= r - 0.02 && !geom::is_free(arena, p.pos, r - 0.02) {
            wrong.push(("in a wall or outside", format!("{p:?}")));
        }
    }
    for (origin, mask) in seen {
        // What has crumbled is gone, and nobody has it as well.
        let gone = s.crumbled(origin).0;
        if mask | gone != Parts::ALL.singly().0 {
            wrong.push(("a part lost", format!("{origin}")));
        }
        if mask & gone != 0 {
            wrong.push(("a part crumbled and still there", format!("{origin}")));
        }
    }
    for p in &w.players {
        if !(p.pos.is_finite() && p.y.is_finite() && p.yaw.is_finite() && p.vel.is_finite()) {
            wrong.push(("a samurai is not a number", format!("{p:?}")));
        }
        if !geom::is_free(arena, p.pos, 0.33) {
            wrong.push(("a samurai in a wall or in the water", format!("{p:?}")));
        }
    }
    if w.pieces.len() > 180 {
        wrong.push(("more than there may ever be", format!("{}", w.pieces.len())));
    }
    let most = common::MOST[w.players.len() - 1];
    if common::up(s) > most.0 {
        wrong.push(("too many up", format!("{}", common::up(s))));
    }
    if common::heads(s) > most.1 {
        wrong.push(("too many zombies", format!("{}", common::heads(s))));
    }
    let huggers = w.pieces.iter().filter(|p| p.kind == ZombieKind::Hugger && p.shape == Shape::Whole).count();
    if huggers > HUGGERS {
        wrong.push(("more than two huggers up", format!("{huggers}")));
    }
    wrong
}

fn secs(t: f32) -> u32 {
    (t * TICK_HZ as f32) as u32
}

fn standing_or_just_down(s: &Samurai) -> bool {
    s.connected && matches!(s.stance, Stance::Stumble { .. } | Stance::Down { t: 0.0 })
}

fn all(setups: Vec<Setup>) -> Found {
    let parts = side_by_side(&setups, |c| {
        let mut found = Found::default();
        play(c, &mut found);
        found
    });
    let mut sum = Found::default();
    for part in parts {
        sum.nights += part.nights;
        for (n, (v, at)) in part.most {
            sum.most(n, v, || at);
        }
        for (n, (c, at)) in part.seen {
            sum.seen.entry(n).or_insert((0, at)).0 += c;
        }
        for (n, (c, at)) in part.faults {
            let e = sum.faults.entry(n).or_insert((0, at));
            e.0 += c;
        }
    }
    sum
}

fn seeds() -> u64 {
    std::env::var("SECOND_SEEDS").ok().and_then(|s| s.parse().ok()).unwrap_or(1)
}

/// Played once, however many tests ask about them.
fn nights(place: Place, scenario: Scenario, immortal: bool) -> &'static Found {
    static PLAYED: [std::sync::OnceLock<Found>; 8] = [const { std::sync::OnceLock::new() }; 8];
    let which = (place == Place::Bath) as usize + 2 * (scenario == Scenario::Run) as usize + 4 * immortal as usize;
    PLAYED[which].get_or_init(|| play_nights(place, scenario, immortal))
}

fn play_nights(place: Place, scenario: Scenario, immortal: bool) -> Found {
    let from: u64 = std::env::var("SECOND_FROM").ok().and_then(|s| s.parse().ok()).unwrap_or(100);
    let mut setups = Vec::new();
    for seed in from..from + seeds() {
        for players in 1..=4u8 {
            for play in ALL_PLAYS {
                if std::env::var("SECOND_PLAY").is_ok_and(|x| x != format!("{play:?}")) {
                    continue;
                }
                setups.push(Setup { place, players, scenario, seed, play, immortal, away: players >= 3 && seed % 2 == 0, secs: 300 });
            }
        }
    }
    let found = all(setups);
    println!("{place:?} {scenario:?} immortal {immortal}");
    found.tell();
    found
}

#[test]
fn odd_nights_in_the_fair() {
    assert!(nights(Place::Fair, Scenario::Night, true).faults.is_empty());
}

#[test]
fn odd_nights_in_the_bathhouse() {
    assert!(nights(Place::Bath, Scenario::Night, true).faults.is_empty());
}

#[test]
fn odd_nights_that_can_be_lost() {
    let a = nights(Place::Bath, Scenario::Night, false);
    let b = nights(Place::Fair, Scenario::Night, false);
    assert!(a.faults.is_empty() && b.faults.is_empty());
}

#[test]
fn odd_endless_runs() {
    let a = nights(Place::Bath, Scenario::Run, true);
    let b = nights(Place::Fair, Scenario::Run, true);
    assert!(a.faults.is_empty() && b.faults.is_empty());
}

/// Mark 8, however oddly it is played, with a seat that comes and goes as well: 20 s at the most with nobody new on their feet while there is room for one more,
/// and in a night 5 s with nobody there at all.
#[test]
fn somebody_new_within_twenty_seconds_however_it_is_played() {
    let mut late = Vec::new();
    for (place, scenario, immortal) in [
        (Place::Fair, Scenario::Night, true),
        (Place::Bath, Scenario::Night, true),
        (Place::Fair, Scenario::Night, false),
        (Place::Bath, Scenario::Night, false),
        (Place::Fair, Scenario::Run, true),
        (Place::Bath, Scenario::Run, true),
    ] {
        late.extend(too_late(nights(place, scenario, immortal), scenario));
    }
    assert!(late.is_empty(), "{late:#?}");
}

fn too_late(found: &Found, scenario: Scenario) -> Vec<String> {
    let bare = if scenario == Scenario::Night { 5.0 } else { f32::MAX };
    let late = [(NEW, 20.0), (BARE, bare)].map(|(name, most)| {
        let (t, at) = &found.most[name];
        (*t > most).then(|| format!("{name}: {t:.2}, {at}"))
    });
    late.into_iter().flatten().collect()
}

/// Bots on nights that can be lost, the same number with each number of samurai: how it goes when it is played to win.
fn as_played_by(place: Place, players: std::ops::RangeInclusive<u8>, from: u64, each: u64) -> Found {
    let night = |players: u8, seed: u64| Setup {
        place,
        players,
        scenario: Scenario::Night,
        seed,
        play: Play::Bots,
        immortal: false,
        away: false,
        secs: 300,
    };
    let found = all((from..from + each).flat_map(|seed| players.clone().map(move |p| (p, seed))).map(|(p, seed)| night(p, seed)).collect());
    println!("{place:?}, as played by {players:?}");
    found.tell();
    found
}

fn as_played(place: Place, from: u64) -> Found {
    as_played_by(place, 1..=4, from, 10)
}

/// Near a samurai they attack, and only once left alone do they put themselves together again. In a
/// crowded night, too: never within 5 m of anybody standing, never less than 2 s after a blow, a hugger's work left out. And with that, for
/// each number of samurai: nothing lost, doubled or hurt without a touch, never too many, and newcomers no later than they ever were.
#[test]
fn a_crowded_night_joins_only_out_of_reach() {
    let mut wrong = Vec::new();
    for place in [Place::Fair, Place::Bath] {
        for players in 1..=4 {
            let found = as_played_by(place, players..=players, 400, 12);
            let who = format!("{place:?} with {players}");
            wrong.extend(found.faults.iter().map(|f| format!("{who}: {f:?}")));
            let joins = found.seen["joins by themselves"].0;
            if joins <= 12 * 20 {
                wrong.push(format!("{who}: hardly anybody joined, {joins}"));
            }
            // Somebody is due after `NIGHT_QUIET`, alone after a quarter more; a tick or two to come in by a gate.
            let quiet = NIGHT_QUIET * if players == 1 { ALONE_GAP } else { 1.0 };
            let wait = &found.most["wait with room"];
            if wait.0 > quiet + 0.05 {
                wrong.push(format!("{who}: nobody for {} s, {}", wait.0, wait.1));
            }
            wrong.extend(too_late(&found, Scenario::Night).into_iter().map(|l| format!("{who}: {l}")));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// The runs in which a blade once did not cut, or nobody came, for long.
const LOCKED: [Setup; 5] = {
    const fn night(place: Place, players: u8, seed: u64) -> Setup {
        Setup { place, players, scenario: Scenario::Night, seed, play: Play::Bots, immortal: false, away: false, secs: 300 }
    }
    const fn endless(seed: u64, play: Play) -> Setup {
        Setup { place: Place::Bath, players: 4, scenario: Scenario::Run, seed, play, immortal: true, away: false, secs: 1200 }
    }
    [
        night(Place::Bath, 2, 324),
        night(Place::Bath, 3, 50),
        night(Place::Fair, 1, 2083),
        endless(7001, Play::ComeAndGo),
        endless(7002, Play::Sticks),
    ]
};

/// In all four, a night and an endless run with one samurai and with several, a blade cuts however many pieces there are, and nothing else goes
/// wrong there: every tick is looked at. Nobody is kept out for long while there is room.
#[test]
fn a_sword_always_cuts_however_many_there_are() {
    use Scenario::{Night, Run};
    let mut all_of_them: Vec<Vec<Setup>> = LOCKED.iter().map(|&c| vec![c]).collect();
    // Samurai who swing at whatever is nearest and never fall see the most pieces there can be.
    for place in [Place::Fair, Place::Bath] {
        for players in 1..=4 {
            let one = |scenario, seed, secs| Setup { place, players, scenario, seed, play: Play::Swing, immortal: true, away: false, secs };
            all_of_them.push((700..704).map(|seed| one(Night, seed, 300)).collect());
            all_of_them.push((700..702).map(|seed| one(Run, seed, 600)).collect());
        }
    }
    let (mut many, mut wrong) = (Vec::new(), Vec::new());
    for setups in all_of_them {
        let c = setups[0];
        let found = all(setups);
        found.tell();
        wrong.extend(found.faults.iter().map(|f| format!("{c:?}: {f:?}")));
        if found.seen.contains_key("cut with 96 pieces or more") {
            many.push((c.scenario, c.players > 1));
        }
        let wait = &found.most["wait with room"];
        if wait.0 > 15.0 {
            wrong.push(format!("{c:?}: nobody for {} s, {}", wait.0, wait.1));
        }
        wrong.extend(too_late(&found, c.scenario).into_iter().map(|l| format!("{c:?}: {l}")));
    }
    println!("{many:?}");
    assert!(wrong.is_empty(), "{wrong:#?}");
    assert!(many.contains(&(Night, true)) && many.contains(&(Run, true)), "never so many");
}

/// What a hugger carries goes round a corner with it, and not in one tick from one side of it to the other. Nor does it get to what it goes
/// on to in a single leap, or that to it: it is put down there. In nights and in twenty minutes of an endless run.
#[test]
fn an_armful_does_not_jump() {
    let run =
        |play| Setup { place: Place::Bath, players: 1, scenario: Scenario::Run, seed: 7001, play, immortal: true, away: false, secs: 1200 };
    for found in [as_played(Place::Bath, 400), all(ALL_PLAYS.map(run).to_vec())] {
        found.tell();
        let seen = found.faults.get("an armful jumped");
        assert!(seen.is_none(), "{} times in {} runs, first {}", seen.unwrap().0, found.nights, seen.unwrap().1);
        assert!(found.most["joined by a hugger, a tick"].0 > 0.0);
        // Nor does anybody else: one that climbs out of the water and is pushed aside there does not leap back.
        let leapt = found.faults.get("jumped");
        assert!(leapt.is_none(), "{} times in {} runs, first {}", leapt.unwrap().0, found.nights, leapt.unwrap().1);
    }
}

/// Never more than two Huggers on their feet, though a third is there: in two pieces from the first, beside others that are up and join whatever they can.
#[test]
fn never_a_third_hugger() {
    let nights: Vec<(u8, u64)> = (0..40).map(|n| (1 + (n % 4) as u8, 400 + n / 4)).collect();
    let told = side_by_side(&nights, |(players, seed)| {
        let mut s = sim_in(Place::Bath, players, Scenario::Night, seed);
        let mut bots: Vec<Bot> = (0..players as usize).map(|k| Bot::new(k, seed * 2 + k as u64, 20)).collect();
        let gates = &arena::Arena::of(Place::Bath).spawns;
        for gate in &gates[..HUGGERS] {
            s.spawn_zombie(ZombieKind::Hugger, gate.pos + gate.facing, 0.0);
        }
        let at = gates[0].pos + gates[0].facing * 2.0;
        in_pieces(&mut s, ZombieKind::Hugger, &[(Parts::ALL.without(Parts::LEGS), at), (Parts::LEGS, at + vec2(0.6, 0.0))]);
        let (mut most, mut up_again) = (0, 0);
        while s.world().over.is_none() {
            let inputs: Vec<PlayerInput> = bots.iter_mut().map(|b| b.input(s.world())).collect();
            s.step(&inputs);
            let w = s.world();
            let whole = |p: &&Piece| p.kind == ZombieKind::Hugger && p.shape == Shape::Whole;
            most = most.max(w.pieces.iter().filter(whole).count());
            up_again += s
                .events()
                .iter()
                .filter(|e| matches!(e, Event::Joined { piece } if w.pieces.iter().filter(whole).any(|p| p.id == *piece)))
                .count();
        }
        (most, up_again)
    });
    let up_again: usize = told.iter().map(|t| t.1).sum();
    println!("{up_again} Huggers put together in {} nights", told.len());
    let bad: Vec<_> = nights.iter().zip(&told).filter(|(_, t)| t.0 > HUGGERS).collect();
    assert!(bad.is_empty() && up_again > 10, "{} nights, {up_again} put together: {bad:?}", bad.len());
}

/// What a blade has just cut off is seen to come off, hugger or no hugger.
#[test]
fn nothing_goes_on_again_in_the_tick_it_is_cut_off() {
    let found = as_played(Place::Bath, 400);
    let seen = found.seen.get("cut off and joined on in the same tick");
    assert!(seen.is_none(), "{} times in {} nights, first {}", seen.unwrap().0, found.nights, seen.unwrap().1);
}

/// Samurai leaning, rolling and jumping into every corner of the Bathhouse: never in the water or in a post, and free again at once.
#[test]
fn nobody_sticks_to_the_pool_or_its_posts() {
    let arena = arena::Arena::of(Place::Bath);
    let (mut worst, mut tried) = (f32::MAX, 0);
    let ground = Ground { arena, fallen: 0, place: Place::Bath, ticks: 0 };
    for ix in 0..88 {
        for iz in 0..64 {
            let from = vec2(-21.8 + ix as f32 * 0.5, -15.8 + iz as f32 * 0.5);
            // The stools and benches are another matter: they are pushed off those.
            let low = arena.barriers.iter().any(|b| from.distance(from.clamp(b.min, b.max)) < 1.0);
            if low || !geom::is_free(arena, from, SAMURAI_RADIUS) || !(from.x.abs() < 10.0 && from.y.abs() < 8.0) {
                continue;
            }
            for k in 0..16 {
                let way = geom::dir(k as f32 * std::f32::consts::TAU / 16.0);
                for action in [None, Some(Action::Roll), Some(Action::Jump)] {
                    let mut you = Samurai::at(from);
                    let mut told = Vec::new();
                    for t in 0..75u32 {
                        let input = PlayerInput { mv: way, action: action.filter(|_| t < 60), action_num: 1 + t / 20 };
                        let was = you.pos;
                        step_samurai(&mut you, &input, ground, &mut told, 0);
                        assert!(
                            geom::is_free(arena, you.pos, SAMURAI_RADIUS - 0.02),
                            "{from} {way} {action:?} tick {t}: in something at {}",
                            you.pos
                        );
                        let low = arena.barriers.iter().any(|b| was.distance(was.clamp(b.min, b.max)) < 1.0);
                        assert!(low || you.pos.distance(was) < 0.35, "{from} {way} {action:?} tick {t}: from {was} to {}", you.pos);
                    }
                    // Away again: some way out must give nearly full speed.
                    let stuck = you.clone();
                    let best = (0..16)
                        .map(|j| {
                            let mut you = stuck.clone();
                            let out = PlayerInput { mv: geom::dir(j as f32 * std::f32::consts::TAU / 16.0), action: None, action_num: 9 };
                            for _ in 0..45 {
                                step_samurai(&mut you, &out, ground, &mut told, 0);
                            }
                            you.pos.distance(stuck.pos)
                        })
                        .fold(0.0, f32::max);
                    worst = worst.min(best);
                    tried += 1;
                }
            }
        }
    }
    println!("{tried} tries, slowest way out {worst} m in 0.75 s");
    assert!(worst > 2.0, "{worst}");
}

/// Every shape there is, dropped in every part of the water: it comes out, on dry floor, and not in a post.
#[test]
fn every_shape_gets_out_of_the_pool() {
    let arena = arena::Arena::of(Place::Bath);
    let hand = Parts::PALM_L.with(Parts::FINGERS_L);
    let shapes =
        [Parts::ALL.without(Parts::LEGS), Parts::LEGS, Parts::ARM_L.with(hand), Parts::ARM_L, hand, Parts::PALM_L, Parts::FINGERS_L];
    let mut longest = 0;
    for pool in &arena.pools {
        for parts in shapes {
            for n in 0..256 {
                let mut s = sim_in(Place::Bath, 1, Scenario::Quiet, 3);
                s.world_mut().players[0].pos = vec2(0.0, 13.5);
                let at = pool.min + (pool.max - pool.min) * vec2((n % 16) as f32 + 0.5, (n / 16) as f32 + 0.5) / 16.0;
                let p = &mut s.world_mut().pieces[0];
                (p.parts, p.shape, p.pos, p.y) = (parts, cut::shape_of(parts), at, 0.01);
                p.mind = Mind::Tumble { t: 0.0, total: 0.75 };
                let mut ticks = 0;
                let mut went_in = false;
                loop {
                    s.step(&[]);
                    ticks += 1;
                    let p = &s.world().pieces[0];
                    let wet = matches!(p.mind, Mind::Away { .. });
                    went_in |= wet;
                    if went_in && !wet {
                        break;
                    }
                    assert!(ticks < 10 * TICK_HZ, "{parts:?} in at {at}: still there");
                }
                let p = &s.world().pieces[0];
                assert!(geom::is_free(arena, p.pos, radius_of(p.shape) - 0.02), "{parts:?} in at {at}: out at {}", p.pos);
                longest = longest.max(ticks);
            }
        }
    }
    println!("longest in the water {} s", longest as f32 * DT);
}

/// Whether somebody whose phone is away was moved further in a tick than may be: from where they `was`, by way of where they stood before room was
/// made, to where they are. Where somebody would stand in them they are put where there is room, like anybody else and no further than the rules put
/// anybody. Nothing else moves them by as much as 0.3 m.
fn moved_while_away(was: Vec2, before_room: Vec2, is: Vec2) -> bool {
    was.distance(before_room) >= 0.3 || before_room.distance(is) > ROOM_MOST + 1e-3
}

#[test]
fn only_making_room_moves_somebody_away_by_more_than_a_foot() {
    let (at, far) = (Vec2::ZERO, |x| vec2(x, 0.0));
    assert!(!moved_while_away(at, at, far(0.334)) && !moved_while_away(at, far(0.29), far(0.29)));
    assert!(!moved_while_away(at, at, far(ROOM_MOST)));
    // By anything else, out and back again by making room, and to a place too far off.
    assert!(moved_while_away(at, far(0.334), far(0.334)) && moved_while_away(at, far(0.4), at));
    assert!(moved_while_away(at, at, far(1.4)));
}

/// Phones coming and going at random, falls and rescues included: nobody is hurt while away, and it ends when it should.
#[test]
fn anybody_may_go_missing_at_any_time() {
    let (mut over, mut left) = (0, 0);
    for seed in 0..60u64 {
        let place = [Place::Bath, Place::Fair][seed as usize % 2];
        let players = 3 + (seed / 2 % 2) as u8;
        let mut s = sim_in(place, players, Scenario::Night, seed);
        let mut bots: Vec<Bot> = (0..players as usize).map(|k| Bot::new(k, seed * 7 + k as u64, 6)).collect();
        let mut rng = Rng::new(seed ^ 0x77);
        for _ in 0..NIGHT_LENGTH as u32 * TICK_HZ {
            if rng.below(240) == 0 {
                s.set_here(1 + rng.below(players as usize - 1) as u8, rng.below(5) < 3);
            }
            let before: Vec<Samurai> = s.world().players.clone();
            let inputs: Vec<PlayerInput> = bots.iter_mut().map(|b| b.input(s.world())).collect();
            s.step(&inputs);
            for (k, (was, is)) in before.iter().zip(&s.world().players).enumerate() {
                if matches!(was.stance, Stance::Away { .. }) {
                    let before_room = s.before_room()[k];
                    assert!(
                        is.balance == was.balance && !moved_while_away(was.pos, before_room, is.pos),
                        "seed {seed} player {k}, at {before_room} before room was made: {was:?} {is:?}"
                    );
                }
            }
            if let Some((name, what)) = wrong_with(&s).first() {
                panic!("seed {seed} tick {}: {name}: {what}", s.world().tick);
            }
            left += s.events().iter().filter(|e| matches!(e, Event::PlayerLeft { .. })).count();
            let up = s.world().players.iter().any(standing);
            if s.world().over.is_some() {
                over += 1;
                assert!(!up || s.world().over == Some(End::Bell), "seed {seed}: over with somebody standing");
                break;
            }
            assert!(up, "seed {seed} tick {}: nobody stands and it goes on: {:?}", s.world().tick, s.world().players);
        }
    }
    println!("{over} of 60 ended, {left} left for good");
    assert!(left > 5);
}

/// The same seed and the same sticks give the same night, to the last bit, whatever is going on in it.
#[test]
fn same_seed_same_night_everywhere() {
    for (n, play) in ALL_PLAYS.into_iter().enumerate() {
        for place in [Place::Fair, Place::Bath] {
            let players = 1 + n as u8 % 4;
            let c = Setup { place, players, scenario: Scenario::Night, seed: 900 + n as u64, play, immortal: true, away: true, secs: 300 };
            let start =
                || (Sim::new(RunConfig { seed: c.seed, players, scenario: c.scenario, place, ..RunConfig::default() }), Players::new(&c));
            let ((mut a, mut pa), (mut b, mut pb)) = (start(), start());
            while a.world().over.is_none() {
                for (s, p) in [(&mut a, &mut pa), (&mut b, &mut pb)] {
                    come_and_go(&c, s);
                    let inputs = p.next(s.world());
                    s.step(&inputs);
                }
                assert!(a.events() == b.events(), "{c:?} tick {}", a.world().tick);
                if a.world().tick % 30 == 0 {
                    assert_eq!(format!("{:?}", a.world()), format!("{:?}", b.world()), "{c:?} tick {}", a.world().tick);
                }
            }
        }
    }
}

/// What a hugger lets go of falls at its feet, legs like anything else.
#[test]
fn what_a_hugger_drops_falls_at_its_feet() {
    let mut far = Vec::new();
    for legs_first in [false, true] {
        let mut s = sim_in(Place::Bath, 1, Scenario::Quiet, 3);
        let at = vec2(-13.0, 6.5);
        // A blade cuts it in two; what is left is as the game leaves it.
        let me = &mut s.world_mut().players[0];
        (me.pos, me.yaw) = (at + vec2(0.0, 2.0), std::f32::consts::PI);
        s.world_mut().pieces[0].pos = at;
        freeze(&mut s, 0);
        slash(&mut s, Action::Slash(Swing::Left));
        assert_eq!(s.world().pieces.len(), 2);
        // Near enough that the halves do not set off for each other.
        s.world_mut().players[0].pos = vec2(-7.0, 7.5);
        let (near, _) = if legs_first { (Shape::Legs, Shape::Upper) } else { (Shape::Upper, Shape::Legs) };
        for p in &mut s.world_mut().pieces {
            p.pos = if p.shape == near { vec2(-13.0, 6.5) } else { vec2(-19.5, 13.5) };
        }
        for i in 0..2 {
            freeze(&mut s, i);
        }
        let h = s.spawn_zombie(ZombieKind::Hugger, vec2(-14.0, 7.0), 0.0);
        let mut held = false;
        for _ in 0..4 * TICK_HZ {
            s.step(&[]);
            held = s.world().pieces.iter().any(|p| matches!(p.mind, Mind::Held { .. }) && p.y > 0.85);
            if held {
                break;
            }
        }
        assert!(held, "never picked up");
        // Bowled over, it drops it.
        let hugger = s.world_mut().pieces.iter_mut().find(|p| p.id == h).unwrap();
        hugger.mind = Mind::Tripped { t: 0.0, total: 1.2 };
        let from = hugger.pos;
        run(&mut s, 37);
        let p = s.world().pieces.iter().find(|p| p.shape == near).unwrap();
        println!("{near:?} dropped: {:.2} m from the hugger after 0.6 s", p.pos.distance(from));
        far.push(p.pos.distance(from));
    }
    assert!(far[1] < far[0] + 0.5, "{far:?}");
}

/// For looking closely: `SECOND_ID=215 SECOND_AT=14000,17000`.
#[test]
#[ignore = "a magnifying glass"]
fn follow_one() {
    let env = |n: &str| std::env::var(n).ok();
    let id: PieceId = env("SECOND_ID").unwrap().parse().unwrap();
    let at: Vec<u32> = env("SECOND_AT").unwrap().split(',').map(|x| x.parse().unwrap()).collect();
    let play = ALL_PLAYS[env("SECOND_PLAY").unwrap().parse::<usize>().unwrap()];
    let num = |n: &str, d: u64| env(n).and_then(|x| x.parse().ok()).unwrap_or(d);
    let place = if num("SECOND_BATH", 0) == 1 { Place::Bath } else { Place::Fair };
    let scenario = if num("SECOND_RUN", 0) == 1 { Scenario::Run } else { Scenario::Night };
    let players = num("SECOND_N", 2) as u8;
    let c = Setup {
        place,
        players,
        scenario,
        seed: num("SECOND_SEED", 100),
        play,
        immortal: num("SECOND_IMM", 0) == 1,
        away: players > 2,
        secs: 300,
    };
    let mut s = Sim::new(RunConfig { seed: c.seed, players: c.players, scenario: c.scenario, place: c.place, ..RunConfig::default() });
    let mut who = Players::new(&c);
    while s.world().tick < at[1] && s.world().over.is_none() {
        come_and_go(&c, &mut s);
        let inputs = who.next(s.world());
        s.step(&inputs);
        let w = s.world();
        if w.tick >= at[0] && (w.tick - at[0]).is_multiple_of(at.get(2).copied().unwrap_or(1)) {
            let p = w.pieces.iter().find(|p| p.id == id);
            println!(
                "{} {:?} players {:?}",
                w.tick,
                p.map(|p| (p.pos, p.vel, p.yaw, p.shape, p.mind)),
                w.players.iter().map(|s| s.pos).collect::<Vec<_>>()
            );
            for e in s.events().iter().filter(|e| matches!(e, Event::Joined { .. } | Event::Cut { .. } | Event::Picked { .. })) {
                println!("    {e:?}");
            }
        }
    }
}
