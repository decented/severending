//! Bodies that can be felt: how a samurai gets along among them, and who makes room for whom. Pure, without the world and without chance, so that a guest
//! can do the same with the bodies as they are on its screen.

use crate::arena::Ground;
use crate::cut::radius_of;
use crate::geom::{self, dir};
use crate::mind::{attack_shape, footprint_hits, is_charge};
use crate::stalls::is_big;
use crate::tune::*;
use crate::types::*;
use crate::way::{line_of, ChargePath};
use crate::Sim;
use glam::{vec2, Vec2};

/// How much somebody gives way.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Weight {
    /// Lies about: holds nobody up, and is kicked aside.
    Small,
    Light,
    Middling,
    /// Stands firm against everybody.
    Firm,
}

/// Somebody who can be in the way, as a samurai meets them.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Body {
    pub id: PieceId,
    pub shape: Shape,
    pub weight: Weight,
    pub pos: Vec2,
    /// Which way it runs, if it runs down a line. Nothing moves it off that.
    pub runs: Option<Vec2>,
    /// It has announced where it will strike and planted its feet, and stays there whatever comes.
    pub fixed: bool,
    /// A roll can shoulder it aside. Whoever winds up steps back to their place in time for that: see `step_back`.
    pub rollable: bool,
    /// How far it has yet to go aside since a roll has shouldered it or a foot has kicked it: see [`go_aside`].
    pub aside: Vec2,
    /// How far the samurai has pushed it in this tick.
    pub push: Vec2,
    /// Where it was before there was room made, and where that got it: of use to [`make_room`] alone.
    was: [Vec2; 2],
}

impl Body {
    /// The body that this piece has at this moment. `None` for what is carried, swims or flies past, and for legs that run: those trip nobody up but by
    /// their attack.
    pub fn of(p: &Piece, arena: &crate::Arena) -> Option<Body> {
        let (big, thrown) = (matches!(p.shape, Shape::Whole | Shape::Upper), matches!(p.mind, Mind::Tumble { .. }));
        let attacks = matches!(p.mind, Mind::WindUp { .. } | Mind::Strike { .. });
        let runs = matches!(p.mind, Mind::Strike { attack, .. } if is_charge(attack));
        let out = matches!(p.mind, Mind::Held { .. } | Mind::Thrown { .. }) || geom::pool_at(arena, p.pos).is_some();
        let small = !big && p.shape != Shape::Legs;
        let rammer = big && p.kind == ZombieKind::Rammer;
        let plants = !small && !rammer && is_planting(&p.mind);
        if out || !big && (runs || thrown || p.homeward) || small && attacks {
            return None;
        }
        let waits = matches!(p.mind, Mind::Arrive { .. } | Mind::Away { .. });
        let weight = if small {
            Weight::Small
        } else if attacks && !plants || waits || rammer && !thrown {
            Weight::Firm
        } else if thrown || p.shape == Shape::Legs || p.kind == ZombieKind::Sprinter {
            // What a blow has just sent off as well.
            Weight::Light
        } else {
            Weight::Middling
        };
        Some(Body {
            id: p.id,
            shape: p.shape,
            weight,
            pos: p.pos,
            runs: runs.then(|| dir(p.yaw)),
            rollable: match p.mind {
                Mind::WindUp { t, total, .. } => total - t > STEP_BACK,
                _ => !runs && !waits,
            } && !rammer,
            fixed: runs || matches!(p.mind, Mind::WindUp { .. }) && !plants,
            aside: Vec2::ZERO,
            push: Vec2::ZERO,
            was: [p.pos; 2],
        })
    }

    fn reach(&self) -> f32 {
        radius_of(self.shape) + SAMURAI_RADIUS
    }

    /// Whole ones and torsos: nobody is ever in them.
    fn is_big(&self) -> bool {
        matches!(self.shape, Shape::Whole | Shape::Upper)
    }

    /// Whether a samurai at this height meets it: one in the air goes over legs and over what lies.
    fn meets(&self, y: f32) -> bool {
        self.is_big() || y <= LOW_CLEAR_Y
    }

    /// From a samurai here to its middle, and how far they are in each other.
    fn from(&self, at: Vec2, pos: Vec2) -> (Vec2, f32) {
        let to = pos - at;
        let n = to.try_normalize().unwrap_or_else(|| dir(self.id as f32 * 2.4));
        (n, self.reach() - to.length())
    }

    /// Where it comes to stand if it is moved here.
    fn to(&self, ground: Ground, at: Vec2) -> Vec2 {
        stand(ground, self.shape, at)
    }
}

/// Whoever winds up plants their feet first: until they have, they give way as they did a moment before. Not if there would be no time left to step back
/// to where they announced it.
fn is_planting(mind: &Mind) -> bool {
    matches!(*mind, Mind::WindUp { t, total, .. } if t + 0.5 * DT < PLANT && total - t > STEP_BACK)
}

// What follows is asked by a guest as well, of the bodies as it reckons them: it is written here and nowhere else.

/// Where a piece of this shape comes to stand if it is moved here.
pub fn stand(ground: Ground, shape: Shape, at: Vec2) -> Vec2 {
    geom::collide_on(ground, at, radius_of(shape), false, is_big(shape))
}

/// One tick of going aside for whoever has been shouldered or kicked. Gives where that gets them. `None` for whoever stands firm by then: they go no
/// further, and nothing is left of it.
pub fn go_aside(ground: Ground, p: &Piece, aside: &mut Vec2) -> Option<Vec2> {
    if !Body::of(p, ground.arena).is_some_and(|b| b.rollable) {
        *aside = Vec2::ZERO;
        return None;
    }
    let step = aside.clamp_length_max(SHOULDER_SPEED * DT);
    *aside = if aside.distance_squared(step) < 1e-8 { Vec2::ZERO } else { *aside - step };
    Some(stand(ground, p.shape, p.pos + step))
}

/// One tick of stepping back for whoever winds up and is not at `place`, where they announced it. They are there by the time they strike, no sooner than they
/// have to be, and set out earlier only if they have been pushed and shouldered too far for that. If one of these samurai is in between by then, or they have been moved too far, they strike from where they are; but a line on the floor begins
/// where it began. Round whatever is hard and in between. `None` as long as they stay where they are.
pub fn step_back(ground: Ground, p: &Piece, place: Vec2, mut samurai: impl Iterator<Item = Vec2>) -> Option<Vec2> {
    let Mind::WindUp { attack, t, total } = p.mind else { return None };
    let ticks = ((total - t) / DT - 1.0).round().max(1.0);
    if total - t > STEP_BACK && p.pos.distance(place) + 1e-4 < ticks * STEP_BACK_SPEED * DT {
        return None;
    }
    let step = (place - p.pos) / ticks;
    if is_charge(attack) {
        return Some(if ticks > 1.0 { stand(ground, p.shape, p.pos + step) } else { place });
    }
    let to = stand(ground, p.shape, p.pos + step.clamp_length_max(SHOULDER_SPEED * DT));
    let near = |at: Vec2| at.distance(to) < (radius_of(p.shape) + SAMURAI_RADIUS).min(at.distance(p.pos));
    (!samurai.any(near)).then_some(to)
}

/// Whoever waits for their turn or their next blow walks no nearer to a samurai than this, middle to middle: a little short of touching them.
pub fn keeps_off(shape: Shape) -> f32 {
    radius_of(shape) + SAMURAI_RADIUS + 0.1
}

/// What came of a tick among bodies.
pub(crate) struct Went {
    pub to: Vec2,
    /// The speed that they really have, where that is not as fast as they would.
    pub vel: Vec2,
    /// So many have been shouldered aside.
    pub shouldered: u8,
}

/// Where a samurai gets to in a tick who goes `vel` from where they are, and what becomes of whoever is in the way. `top` is how fast they would go if
/// nobody were. The bodies are in the order of their ids.
pub(crate) fn push_through(
    s: &Samurai,
    (top, rolls): (f32, bool),
    ground: Ground,
    bodies: &mut [Body],
    events: &mut Vec<Event>,
    player: u8,
) -> Went {
    let (start, mut v) = (s.pos, s.vel);
    let speed = v.length();
    let solid = s.y <= BARRIER_CLEAR_Y;
    let stand = |at: Vec2| geom::collide_on(ground, at, SAMURAI_RADIUS, solid, solid);
    let (mut shouldered, mut met) = (0, false);
    let mut bump: Option<(f32, Event)> = None;
    let mut tell = |b: &Body, hard: f32, n: Vec2| {
        if hard >= BUMP_FROM && bump.is_none_or(|(most, _)| hard > most) {
            let at = start + n * SAMURAI_RADIUS;
            bump = Some((hard, Event::Bumped { player, piece: b.id, at, hard, rolled: rolls }));
        }
    };
    // Twice: held up by one, they may slide into the next.
    for round in 0..2 {
        for i in 0..bodies.len() {
            let b = bodies[i];
            if speed < 1e-3 || !b.meets(s.y) || b.from(start + v * DT, b.pos).1 <= 0.0 {
                continue;
            }
            let (n, deep) = b.from(start, b.pos);
            let into = v.dot(n);
            if into <= 1e-4 {
                continue;
            }
            // The side it is on, or the other if there is more room there and either not enough here or it is right ahead.
            let side_of = |from: Vec2| {
                let side = v.perp() / v.length();
                let off = n.dot(side);
                let side = if off < 0.0 { -side } else { side };
                let free = |to: Vec2| (1..=4).take_while(|k| geom::is_free_on(ground, from + to * 0.2 * *k as f32, RADIUS_BODY)).count();
                let (here, there) = (free(side), free(-side));
                if there > here && (here < 4 || off.abs() < 0.05) {
                    -side
                } else {
                    side
                }
            };
            if b.weight == Weight::Small {
                // Once, as the foot meets it. It holds nobody up.
                if round == 0 && deep <= 0.0 {
                    if b.aside == Vec2::ZERO {
                        bodies[i].aside = side_of(b.pos) * FOOT_KICK;
                    }
                    tell(&b, into.min(FOOT_HARD), n);
                }
                continue;
            }
            met = true;
            if round == 0 && deep <= 0.0 {
                tell(&b, into, n);
            }
            if rolls && b.rollable {
                if round == 0 && b.aside == Vec2::ZERO && into > SQUARE * speed {
                    bodies[i].aside = side_of(b.pos) * SHOULDER;
                    shouldered += 1;
                }
                continue;
            }
            if rolls {
                // Round it, with all the speed there is.
                let off = n - v * (into / v.length_squared());
                let side = if off.length() > 0.05 { -off } else { side_of(start) };
                let along = (side - n * side.dot(n)).normalize_or_zero();
                v = if along == Vec2::ZERO { along } else { along * v.length() };
                continue;
            }
            let behind = |c: &Body| {
                let to = c.pos - b.pos;
                c.id != b.id
                    && matches!(c.weight, Weight::Middling | Weight::Firm)
                    && to.dot(n) > 0.6 * to.length()
                    && to.length() < c.reach() + 0.2
            };
            let share = match b.weight {
                Weight::Firm => 0.0,
                _ if bodies.iter().any(behind) => PUSH_CROWD,
                Weight::Light => PUSH_LIGHT,
                _ => PUSH,
            };
            let most = share * top.max(speed) * (into / v.length());
            v -= n * (into - into.min(most));
        }
    }
    if let Some((_, event)) = bump {
        events.push(event);
    }
    let mut at = stand(start + v * DT);
    if !met {
        return Went { to: at, vel: v, shouldered };
    }
    // Whoever is in the way gives way, and whoever cannot holds them up.
    let mut stuck = 0u128;
    for _ in 0..8 {
        let mut clear = true;
        for (i, b) in bodies.iter_mut().enumerate() {
            let (n, deep) = b.from(at, b.pos + b.push);
            // Whoever comes down on legs is not thrown off them.
            let may = if b.is_big() { REST } else { b.from(start, b.pos).1.max(REST) };
            if b.weight == Weight::Small || !b.meets(s.y) || deep <= may + 1e-4 {
                continue;
            }
            clear = false;
            let by = n * (deep - may);
            let bit = 1 << (i % 128);
            if (b.weight != Weight::Firm || rolls && b.rollable) && stuck & bit == 0 {
                let (from, to) = (b.pos + b.push, b.pos + b.push + by);
                let got = b.to(ground, to);
                stuck |= if got.distance_squared(to) > 1e-6 { bit } else { 0 };
                b.push += got - from;
            } else {
                at = stand(at - by);
            }
        }
        if clear {
            break;
        }
    }
    let worst = |at: Vec2, bodies: &[Body]| {
        let big = bodies.iter().filter(|b| b.is_big());
        big.map(|b| b.from(at, b.pos + b.push).1).fold(REST + 0.01, f32::max)
    };
    if worst(at, bodies) > worst(start, bodies) {
        at = start;
    }
    Went { to: at, vel: v, shouldered }
}

/// Where somebody has announced that they will strike, or is striking: a line on the floor or a circle.
pub(crate) enum Mark {
    /// The way of a run, and how near to it a samurai is touched.
    Way(ChargePath, f32),
    /// A lane or a circle, where it begins and which way it points.
    Print(Footprint, Vec2, f32),
}

impl Mark {
    /// What this piece has announced. An arc is no more than the reach of whoever stands there, and is none.
    fn of(p: &Piece, ground: Ground) -> Option<Mark> {
        let (Mind::WindUp { attack, .. } | Mind::Strike { attack, .. }) = p.mind else { return None };
        // Its circle is not where it stands: see `Sim::stand_apart`.
        if attack == AttackKind::Throw {
            return None;
        }
        if let Some(line) = line_of(p, ground) {
            return Some(Mark::Way(line.path, line.half.max(radius_of(p.shape) + SAMURAI_RADIUS)));
        }
        let from = crate::mind::struck_from(p, vec2(p.timer, p.timer2));
        let shape = attack_shape(attack, p.kind).1;
        (!matches!(shape, Footprint::Arc { .. })).then_some(Mark::Print(shape, from, p.aim))
    }

    fn is_on(&self, at: Vec2) -> bool {
        match self {
            Mark::Way(path, near) => path.distance(at) < *near,
            Mark::Print(shape, from, aim) => footprint_hits(*shape, *from, *aim, at, f32::MAX),
        }
    }

    /// Whether somebody who stood at `was` would be put on it at `at`. Whoever stood on it already is not: they are no worse off there than they were, and
    /// to get off it they would have to be moved far.
    fn is_new_to(&self, was: Vec2, at: Vec2) -> bool {
        self.is_on(at) && !self.is_on(was)
    }
}

/// After everybody has moved: no samurai is left in somebody whole or in a torso; what else has a body does not matter here. Whoever can gives way to
/// the samurai; the samurai give way to whoever stands firm or runs down a line, and where they cannot, for a wall, whoever may be moved at all is held
/// up by them. It does not matter in which order the samurai are.
pub fn make_room(ground: Ground, samurai: &mut [Samurai], bodies: &mut [Body]) {
    let was = places(samurai);
    if !is_room_made(ground, samurai, bodies, &was) {
        look_for_room(ground, samurai, bodies, &was, &[]);
    }
}

fn places(samurai: &[Samurai]) -> [Vec2; MAX_PLAYERS] {
    let mut at = [Vec2::INFINITY; MAX_PLAYERS];
    for (at, s) in at.iter_mut().zip(samurai) {
        *at = s.pos;
    }
    at
}

/// The gentle part of [`make_room`]. False if that is not enough: somebody is still in somebody, or was pressed far.
fn is_room_made(ground: Ground, samurai: &mut [Samurai], bodies: &mut [Body], was: &[Vec2; MAX_PLAYERS]) -> bool {
    bodies.iter_mut().for_each(|b| b.was[0] = b.pos);
    give_way(ground, samurai, bodies);
    furthest(samurai, bodies, was) <= FAR_ENOUGH && samurai.iter().all(|s| !is_here(s) || deepest(bodies, s.pos, |_| true) <= TIGHT)
}

/// How far anybody at all has been moved.
fn furthest(samurai: &[Samurai], bodies: &[Body], was: &[Vec2; MAX_PLAYERS]) -> f32 {
    let players = samurai.iter().zip(was).map(|(s, was)| s.pos.distance(*was));
    players.chain(bodies.iter().map(|b| b.pos.distance(b.was[0]))).fold(0.0, f32::max)
}

/// How deep a samurai here is in the deepest of those whom it `minds`.
fn deepest(bodies: &[Body], at: Vec2, minds: impl Fn(&Body) -> bool) -> f32 {
    bodies.iter().filter(|b| b.is_big() && minds(b)).map(|b| b.from(at, b.pos).1).fold(0.0, f32::max)
}

/// The rest of [`make_room`]: a place is looked for. `was` is where the samurai stood before anybody made room.
fn look_for_room(ground: Ground, samurai: &mut [Samurai], bodies: &mut [Body], was: &[Vec2; MAX_PLAYERS], marks: &[Mark]) {
    // What is worst comes first: somebody left in somebody, a samurai moved too far, one of the others flung across the place, or a samurai put where a blow is
    // about to fall; then how far they all got.
    let cost = |samurai: &[Samurai], bodies: &[Body]| {
        let here = || samurai.iter().zip(was).filter(|(s, _)| is_here(s));
        let inside = here().any(|(s, _)| deepest(bodies, s.pos, |_| true) > TIGHT);
        let most = here().map(|(s, was)| s.pos.distance(*was)).fold(0.0, f32::max);
        let marked = here().any(|(s, was)| s.pos.distance(*was) > FAR_ENOUGH && marks.iter().any(|m| m.is_new_to(*was, s.pos)));
        let others = bodies.iter().any(|b| b.pos.distance(b.was[0]) > OTHERS_MOST);
        (inside, most > ROOM_MOST + 1e-3, others, marked, furthest(samurai, bodies, was))
    };
    // From where the gentle part has left them. But pressed from one to the next in a crowd they get far, and so does the crowd: then rather to where there
    // is room as everybody stood; and where the others cannot make way for that, rather on to a line than into somebody.
    let mut best = None;
    let mut went = [Vec2::ZERO; MAX_PLAYERS];
    let mut found = [Places::default(); MAX_PLAYERS];
    for (from, order) in [(None, [0, 1, 2, 3, 4, 5]), (Some(was), [0, 1, 2, 3, 4, 5]), (Some(was), [0, 2, 1, 3, 4, 5])] {
        if let Some(was) = from {
            samurai.iter_mut().zip(was).for_each(|(s, was)| s.pos = *was);
            bodies.iter_mut().for_each(|b| b.pos = b.was[0]);
        }
        // The third time from the very same places as the second.
        if order[1] == 1 {
            let is_in = |s: &Samurai| is_here(s) && deepest(bodies, s.pos, |_| true) > TIGHT;
            for ((found, s), was) in found.iter_mut().zip(samurai.iter()).zip(was) {
                *found = if is_in(s) { find_room(ground, s, *was, bodies, marks) } else { Places::default() };
            }
        }
        for (s, found) in samurai.iter_mut().zip(&found) {
            s.pos = order.iter().find_map(|n| found[*n]).unwrap_or(s.pos);
        }
        // And then whoever is in the way there makes way.
        keep_near(ground, samurai, bodies, f32::MAX);
        if from.is_none() {
            keep_near(ground, samurai, bodies, FAR_ENOUGH);
        }
        let now = cost(samurai, bodies);
        if best.is_none_or(|best| now < best) {
            best = Some(now);
            went.iter_mut().zip(samurai.iter()).for_each(|(went, s)| *went = s.pos);
            bodies.iter_mut().for_each(|b| b.was[1] = b.pos);
        }
        if best.is_some_and(|(inside, over, others, _, far)| !inside && !over && !others && (from.is_some() || far <= FAR_ENOUGH)) {
            break;
        }
    }
    samurai.iter_mut().zip(&went).for_each(|(s, went)| s.pos = *went);
    bodies.iter_mut().for_each(|b| b.pos = b.was[1]);
}

/// The nearest place of each kind, the better kinds first:
/// 0. clear of everybody, and nobody is about to strike there who was not about to strike where they stood;
/// 1. the same, but whoever does not stand firm has to make way;
/// 2. clear of everybody;
/// 3. clear of whoever has announced something;
/// 4. of whoever has announced something and cannot step back in time any more: whoever only winds up makes way as well;
/// 5. the same, further than a samurai should be moved.
type Places = [Option<Vec2>; 6];

/// Whether this samurai has a body yet. Whoever has left for good is in nobody's way.
pub fn is_here(s: &Samurai) -> bool {
    !matches!(s.stance, Stance::Away { t } if t >= AWAY_TIME)
}

/// One of them after the other gives way a little, until there is room. That is the gentle part of [`make_room`], and all of it that a guest may do by
/// itself: it does not search for a place, which on a picture that is a little older would be another one than the host finds.
pub fn give_way(ground: Ground, samurai: &mut [Samurai], bodies: &mut [Body]) {
    let stand = |s: &Samurai, at: Vec2| {
        let solid = s.y <= BARRIER_CLEAR_Y;
        geom::collide_on(ground, at, SAMURAI_RADIUS, solid, solid)
    };
    let mut stuck = 0u128;
    for round in 0..16 {
        let mut clear = true;
        let mut moves = [Vec2::ZERO; MAX_PLAYERS];
        for (i, b) in bodies.iter_mut().enumerate().filter(|(_, b)| b.is_big()) {
            let bit = 1 << (i % 128);
            // Whoever may be moved goes first, then the samurai, and at the last whoever stands firm but has announced nothing.
            let gives = match b.weight {
                _ if b.fixed => false,
                Weight::Firm => round >= 10,
                _ => stuck & bit == 0 && round < 4 || round >= 10,
            };
            let mut shift = Vec2::ZERO;
            for (s, go) in samurai.iter().zip(&mut moves).filter(|(s, _)| is_here(s)) {
                let (n, deep) = b.from(s.pos, b.pos);
                // A little more is left as it is, or somebody wedged beside a wall is worked in deeper by it; and whoever stands firm moves for no less.
                let may = if round < 10 { REST + 0.01 } else { TIGHT };
                if deep <= may + 1e-4 {
                    continue;
                }
                clear = false;
                let by = deep - REST;
                if gives {
                    shift += n * by;
                } else {
                    *go += off(ground, s.pos, b, n) * by;
                }
            }
            if shift != Vec2::ZERO {
                // A little at a time, or it is through whatever is thin.
                let to = b.pos + shift.clamp_length_max(PRESS);
                let got = b.to(ground, to);
                stuck |= if got.distance_squared(to) > 1e-6 { bit } else { 0 };
                b.pos = got;
            }
        }
        for (s, go) in samurai.iter_mut().zip(moves).filter(|(_, go)| *go != Vec2::ZERO) {
            s.pos = stand(s, s.pos + go.clamp_length_max(PRESS));
        }
        if clear {
            return;
        }
    }
}

/// Whoever has got further than `far` from where they stood goes to the nearest place to that where no samurai is now; and so does whoever is still in one.
fn keep_near(ground: Ground, samurai: &[Samurai], bodies: &mut [Body], far: f32) {
    // Whoever winds up is only ever in a samurai if there was no other way.
    for b in bodies.iter_mut().filter(|b| b.is_big() && (!b.fixed || b.rollable)) {
        let deep = |at: Vec2| samurai.iter().filter(|s| is_here(s)).map(|s| b.from(s.pos, at).1).fold(0.0, f32::max);
        let (gone, inside) = (b.pos.distance(b.was[0]), deep(b.pos) > TIGHT);
        if gone <= far && !inside {
            continue;
        }
        let was = if inside { b.pos } else { b.was[0] };
        let free = |at: &Vec2| deep(*at) <= REST && b.to(ground, *at).distance_squared(*at) < 1e-6;
        let open = |at: &Vec2| is_open(ground, was, *at, is_big(b.shape));
        if let Some(at) = ways().map(|w| was + w).take_while(|at| inside || at.distance(was) < gone).find(|at| free(at) && open(at)) {
            b.pos = at;
        }
    }
}

/// So far the search for room goes, step by step.
const ROOM_STEPS: u32 = 45;
const ROOM_STEP: f32 = 0.05;

/// Every way there is to a place near by, the shortest first.
fn ways() -> impl Iterator<Item = Vec2> {
    (0..=ROOM_STEPS).flat_map(|far| (0..24).map(move |k| dir(k as f32 * std::f32::consts::TAU / 24.0) * (far as f32 * ROOM_STEP)))
}

/// No wall is in between, nor, if that matters, anything low.
fn is_open(ground: Ground, from: Vec2, to: Vec2, low: bool) -> bool {
    let steps = (from.distance(to) / 0.1).ceil().max(1.0);
    (1..=steps as u32).map(|k| from.lerp(to, k as f32 / steps)).all(|p| geom::collide_on(ground, p, 0.05, low, low) == p)
}

/// Looks for a place for a samurai who is still in somebody. `was` is where they stood before anybody made room. It ends with the first of the best kind,
/// and looks further than they should be moved only if there is nothing nearer: it must not cost a phone a frame.
fn find_room(ground: Ground, s: &Samurai, was: Vec2, bodies: &[Body], marks: &[Mark]) -> Places {
    let mut found = Places::default();
    let solid = s.y <= BARRIER_CLEAR_Y;
    let reach = ROOM_MOST + s.pos.distance(was) + ROOM_STEP;
    for way in ways() {
        if way.length_squared() > reach * reach && found.iter().any(Option::is_some) {
            break;
        }
        let at = s.pos + way;
        // Whom it is in there: the worst of them says for which kinds it will do.
        let (mut all, mut loose, mut announced) = (true, true, true);
        let mut last = true;
        for b in bodies.iter().filter(|b| b.is_big() && b.from(at, b.pos).1 > TIGHT) {
            all = false;
            loose &= b.weight != Weight::Firm;
            announced &= !b.fixed;
            last &= !b.fixed || b.rollable;
        }
        if !last {
            continue;
        }
        let near = at.distance(was) <= ROOM_MOST;
        let clear = || !marks.iter().any(|m| m.is_new_to(was, at));
        let is_new = |n: usize, will_do: bool| will_do && found[n].is_none();
        let unmarked = near && (is_new(0, all) || is_new(1, loose)) && clear();
        let kinds = [unmarked && all, unmarked && loose, near && all, near && announced, near, true];
        if !kinds.iter().zip(&found).any(|(kind, found)| *kind && found.is_none()) {
            continue;
        }
        let stands = geom::collide_on(ground, at, SAMURAI_RADIUS, solid, solid).distance_squared(at) < 1e-6;
        if !stands || !is_open(ground, s.pos, at, solid) {
            continue;
        }
        for (found, _) in found.iter_mut().zip(kinds).filter(|(found, kind)| *kind && found.is_none()) {
            *found = Some(at);
        }
        if found[0].is_some() {
            break;
        }
    }
    found
}

/// Which way a samurai at `at` gets off a body that does not move, `n` being the way to its middle: straight away from it, and from one that runs also to
/// the side of its line, so that it does not carry them along in front. Long enough that a metre straight away is a metre.
fn off(ground: Ground, at: Vec2, b: &Body, n: Vec2) -> Vec2 {
    let Some(way) = b.runs.filter(|way| way.dot(n) < 0.0) else { return -n };
    let side = way.perp() * if way.perp().dot(n) > 0.0 { -1.0 } else { 1.0 };
    // Along a wall there is room.
    let far = SAMURAI_RADIUS + 0.3;
    let room = |side: Vec2| (geom::collide_on(ground, at + side * far, SAMURAI_RADIUS, true, true) - at).dot(side) > 0.8 * far;
    let side = if !room(side) && room(-side) { -side } else { side };
    let go = (side - n).try_normalize().unwrap_or(side);
    go / go.dot(-n).max(0.5)
}

/// Remembers where somebody announced their blow, before they are moved from there for the first time.
fn keep_place(p: &Piece, extra: &mut crate::Extra) {
    if matches!(p.mind, Mind::WindUp { .. }) {
        extra.place = extra.place.or(Some(p.pos));
    }
}

impl Sim {
    /// Every samurai's tick, all from how things stand at its beginning: none of them is the first, and several who push
    /// the same way push no further than one.
    pub(crate) fn step_players(&mut self, inputs: &[PlayerInput]) {
        let ground = self.ground();
        for (p, extra) in self.world.pieces.iter_mut().zip(&mut self.extra).filter(|(_, e)| e.goes_aside != Vec2::ZERO) {
            if let Some(to) = go_aside(ground, p, &mut extra.goes_aside) {
                keep_place(p, extra);
                p.pos = to;
            }
        }
        self.step_back();
        for k in 0..self.world.players.len() {
            let at = self.world.players[k].pos;
            self.find_near(|p| p.distance_squared(at) < BODIES_NEAR * BODIES_NEAR);
            self.bodies.clear();
            self.bodies.extend(self.near.iter().map(|n| n.0));
            let input = inputs.get(k).copied().unwrap_or_default();
            crate::step_among(&mut self.world.players[k], &input, ground, &mut self.bodies, &mut self.events, k as u8);
            for ((then, i), b) in self.near.iter().zip(&self.bodies) {
                let extra = &mut self.extra[*i];
                extra.pushed = [extra.pushed[0].max(b.push), extra.pushed[1].min(b.push)];
                // Two who roll into it at once from both sides: it stays between them.
                if b.aside != then.aside {
                    extra.sent_aside += b.aside;
                }
            }
        }
        // Only now, or the first who rolls into somebody would lose by it and the second not.
        for extra in self.extra.iter_mut().filter(|e| e.sent_aside != Vec2::ZERO) {
            extra.goes_aside = (extra.goes_aside + extra.sent_aside).clamp_length_max(SHOULDER);
            extra.sent_aside = Vec2::ZERO;
        }
        for (p, extra) in self.world.pieces.iter_mut().zip(&mut self.extra).filter(|(_, e)| e.pushed != [Vec2::ZERO; 2]) {
            keep_place(p, extra);
            p.pos = stand(ground, p.shape, p.pos + extra.pushed[0] + extra.pushed[1]);
            extra.pushed = [Vec2::ZERO; 2];
        }
    }

    /// Whoever has been pushed or shouldered aside as they wound up goes back to where they announced it: see [`step_back`].
    fn step_back(&mut self) {
        let (ground, players) = (self.ground(), &self.world.players);
        for (p, extra) in self.world.pieces.iter_mut().zip(&mut self.extra).filter(|(_, e)| e.place.is_some()) {
            if !matches!(p.mind, Mind::WindUp { .. }) {
                extra.place = None;
            } else if let Some(to) =
                extra.place.and_then(|place| step_back(ground, p, place, players.iter().filter(|s| is_here(s)).map(|s| s.pos)))
            {
                p.pos = to;
            }
        }
    }

    /// Whoever can be in the way and is where `here` says, in the order of their ids.
    fn find_near(&mut self, here: impl Fn(Vec2) -> bool) {
        self.near.clear();
        for (i, p) in self.world.pieces.iter().enumerate().filter(|(_, p)| here(p.pos)) {
            if let Some(b) = Body::of(p, self.arena) {
                self.near.push((Body { aside: self.extra[i].goes_aside, ..b }, i));
            }
        }
        self.near.sort_unstable_by_key(|n| n.0.id);
    }

    /// After everybody has moved: see [`make_room`].
    pub(crate) fn stand_apart(&mut self) {
        let at = places(&self.world.players);
        self.before_room = at;
        // Whoever they may come upon in the search for room as well.
        let far = ROOM_STEPS as f32 * ROOM_STEP + 1.0;
        self.find_near(|p| at.iter().any(|a| a.distance_squared(p) < far * far));
        self.near.retain(|n| n.0.is_big());
        self.bodies.clear();
        self.bodies.extend(self.near.iter().map(|n| n.0));
        let ground = self.ground();
        // What flies stops short of a samurai, however fast it is.
        for ((_, i), b) in self.near.iter().zip(&mut self.bodies) {
            let p = &self.world.pieces[*i];
            let meets = |at: Vec2| self.world.players.iter().any(|s| is_here(s) && b.from(s.pos, at).1 > REST);
            if matches!(p.mind, Mind::Tumble { .. }) && meets(p.pos) {
                let mut back = (1..=8).map(|k| p.pos - p.vel * DT * (k as f32 / 8.0));
                if let Some(at) = back.find(|at| !meets(*at) && b.to(ground, *at) == *at) {
                    b.pos = at;
                }
            }
        }
        if !is_room_made(ground, &mut self.world.players, &mut self.bodies, &at) {
            self.marks.clear();
            self.marks.extend(self.world.pieces.iter().filter_map(|p| Mark::of(p, ground)));
            let circle = Footprint::Circle { radius: THROW_RADIUS };
            self.marks.extend(self.lobs.circles().map(|at| Mark::Print(circle, at, 0.0)));
            look_for_room(ground, &mut self.world.players, &mut self.bodies, &at, &self.marks);
        }
        for ((moved, at), s) in self.made_room.iter_mut().zip(at).zip(&self.world.players) {
            *moved = s.pos.distance(at);
        }
        for ((then, i), b) in self.near.iter().zip(&self.bodies) {
            if b.pos == then.pos {
                continue;
            }
            let p = &mut self.world.pieces[*i];
            keep_place(p, &mut self.extra[*i]);
            p.pos = b.pos;
            // What flies does not go on against whoever it has met.
            let n = (b.pos - then.pos).normalize_or_zero();
            if matches!(p.mind, Mind::Tumble { .. } | Mind::Tripped { .. }) && p.vel.dot(n) < 0.0 {
                p.vel -= n * p.vel.dot(n);
            }
        }
    }

    /// Whoever was moved far to where there is room did not choose that place: nothing hurts them there at once, unless it already has.
    pub(crate) fn shield_the_moved(&mut self, hurt: &[bool; MAX_PLAYERS]) {
        for ((s, moved), hurt) in self.world.players.iter_mut().zip(&self.made_room).zip(hurt) {
            if *moved > FAR_ENOUGH && !hurt && s.connected && !matches!(s.stance, Stance::Down { .. }) {
                s.shield = s.shield.max(ROOM_SHIELD);
            }
        }
    }
}
