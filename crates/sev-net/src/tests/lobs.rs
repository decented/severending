//! What a Lobber throws, on both phones: the circle, the arm in its hand and in the air, and what is left of all that once it is struck. The host plays
//! the real rules; the guest's samurai is the one who is thrown at.

use super::hostile::{circle_is_sane, piece_is_sane};
use super::net::*;
use crate::Carrier;
use glam::{vec2, Vec2};
use sev_sim::cut::shape_of;
use sev_sim::tune::{THROW_AIR, THROW_RADIUS};
use sev_sim::{
    air_ticks, Action, AttackKind, Circle, Event, Mind, Parts, Piece, PieceId, RunConfig, Scenario,
    Shape, Sim, Stance, Swing, World, ZombieKind, DT,
};
use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;

const DRY: Weather = Weather { loss: 0.0, ..POOR };
const LOSSY: Weather = Weather {
    loss: 0.08,
    ..RADIO
};
/// All the links there are figures of the other attacks for, and whether what is seen has to keep up with the host on them: not where one packet in
/// twelve is lost.
const LINKS: [(Carrier, Weather, &str, bool); 7] = [
    (Carrier::Bluetooth, CALM, "calm Bluetooth", true),
    (Carrier::Wifi, CALM, "good Wi-Fi", true),
    (Carrier::Bluetooth, RADIO, "Bluetooth", true),
    (Carrier::Bluetooth, LOSSY, "Bluetooth, 8 of 100 lost", false),
    (Carrier::Wifi, ROUGH, "bad Wi-Fi", true),
    (Carrier::Bluetooth, DRY, "poor Bluetooth", true),
    (
        Carrier::Bluetooth,
        POOR,
        "poor Bluetooth, 8 of 100 lost",
        false,
    ),
];

/// From one throw to the next, longer than a Lobber rests.
const ROUND: u32 = 480;
const TOP: Vec2 = vec2(0.0, 15.0);
const FAR: Vec2 = vec2(-21.0, -13.0);
const ARM: Parts = Parts::ARM_L.with(Parts::PALM_L).with(Parts::FINGERS_L);
/// A quarter of what the stick can do: somebody who walks.
const WALK: f32 = 0.25;

/// What becomes of a throw.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Act {
    /// It comes down, on whoever stands there.
    Lands,
    /// The samurai walks off, a third of a second after the circle is on their phone.
    Left,
    /// The Lobber is struck so many ticks after it has got the arm, or after the first of its wind-up.
    StruckHolding(u32),
    Struck(u32),
    /// A Rammer has run into it: it flies off itself.
    Flung(u32),
    /// It is in the water.
    Swims(u32),
    /// Its samurai goes down.
    Falls(u32),
}

/// One tick of the host's.
#[derive(Clone)]
struct Told {
    tick: u32,
    arm: Piece,
    ring: Option<Circle>,
    hurt: bool,
    events: Vec<Event>,
}

thread_local! {
    static ACT: Cell<Act> = const { Cell::new(Act::Lands) };
    static IDS: Cell<(PieceId, PieceId)> = const { Cell::new((0, 0)) };
    /// When it got the arm in this round, and when it began to wind up.
    static SINCE: Cell<(u32, u32)> = const { Cell::new((0, 0)) };
    static LOG: RefCell<Vec<Told>> = const { RefCell::new(Vec::new()) };
}

fn find(w: &World, id: PieceId) -> Option<&Piece> {
    w.pieces.iter().find(|p| p.id == id)
}

/// Puts everybody where the round wants them, before each tick.
fn stage(sim: &mut Sim) {
    let tick = sim.world().tick + 1;
    let at = TOP - vec2(0.0, 6.0);
    if IDS.get().0 == 0 || find(sim.world(), IDS.get().0).is_none() {
        for parts in [Parts::ALL, ARM] {
            let kind = if parts == ARM {
                ZombieKind::Shuffler
            } else {
                ZombieKind::Lobber
            };
            sim.spawn_zombie(kind, at, 0.0);
            let p = sim.world_mut().pieces.last_mut().unwrap();
            (p.parts, p.shape) = (parts, shape_of(parts));
        }
        let all = &sim.world().pieces;
        IDS.set((all[all.len() - 2].id, all[all.len() - 1].id));
        SINCE.set((0, 0));
    }
    let (lobber, arm) = IDS.get();
    let n = tick % ROUND;
    let (held, winds) = SINCE.get();
    let done = matches!(ACT.get(), Act::StruckHolding(after) if held > 0 && tick > held + after);
    let w = sim.world_mut();
    w.players[0].pos = FAR;
    w.players.iter_mut().for_each(|p| p.balance = 3);
    let still = Mind::Tripped { t: 0.0, total: 1e3 };
    for p in &mut w.pieces {
        let flies = matches!(p.mind, Mind::Thrown { .. } | Mind::Held { .. });
        if p.id == arm && n == 0 && !flies {
            (p.pos, p.vel, p.y, p.vy) = (at + vec2(1.6, 0.0), Vec2::ZERO, 0.0, 0.0);
            p.mind = still;
        } else if p.id == lobber && n == 0 {
            (p.pos, p.vel, p.y, p.vy) = (at, Vec2::ZERO, 0.0, 0.0);
            p.mind = Mind::Roam;
            SINCE.set((0, 0));
        } else if p.id == lobber && (winds > 0 || tick < ROUND || done) && p.mind == Mind::Roam
            || p.mind == Mind::Roam && p.id != lobber
        {
            // It has done what it was to do, and so has the arm.
            (p.mind, p.vel) = (still, Vec2::ZERO);
        }
    }
    let struck = match ACT.get() {
        Act::StruckHolding(after) => held > 0 && tick == held + after,
        Act::Struck(after) | Act::Flung(after) | Act::Swims(after) | Act::Falls(after) => {
            winds > 0 && tick == winds + after
        }
        _ => false,
    };
    let guest = &mut w.players[1];
    if n == 0 {
        (guest.pos, guest.vel, guest.stance) = (TOP, Vec2::ZERO, Stance::Free);
        guest.shield = 0.0;
    }
    if matches!(ACT.get(), Act::StruckHolding(_)) && n < 200 {
        // Always a little too near to throw.
        let at = w.pieces.iter().find(|p| p.id == lobber).unwrap().pos;
        w.players[1].pos = at + vec2(0.0, 2.8);
    }
    if !struck {
        return;
    }
    if let Act::Falls(_) = ACT.get() {
        w.players[1].stance = Stance::Down { t: 0.0 };
        return;
    }
    let p = w.pieces.iter_mut().find(|p| p.id == lobber).unwrap();
    if let Act::Flung(_) = ACT.get() {
        (p.vel, p.vy) = (vec2(9.0, 0.0), 4.0);
    }
    p.mind = if let Act::Swims(_) = ACT.get() {
        (p.timer, p.timer2) = (p.pos.x, p.pos.y);
        Mind::Away { t: 0.0, total: 2.0 }
    } else {
        Mind::Tumble { t: 0.0, total: 0.8 }
    };
}

fn note(w: &World, events: &[Event]) {
    let (lobber, arm) = IDS.get();
    let (Some(l), Some(a)) = (find(w, lobber), find(w, arm)) else {
        return;
    };
    let (held, winds) = SINCE.get();
    let holds = matches!(a.mind, Mind::Held { .. });
    let throws = matches!(
        l.mind,
        Mind::WindUp {
            attack: AttackKind::Throw,
            ..
        }
    );
    SINCE.set((
        if held == 0 && holds { w.tick } else { held },
        if winds == 0 && throws { w.tick } else { winds },
    ));
    let ours = |e: &&Event| match **e {
        Event::Thrown { piece, .. } | Event::CameDown { piece, .. } => piece == arm,
        _ => false,
    };
    LOG.with_borrow_mut(|log| {
        log.push(Told {
            tick: w.tick,
            arm: a.clone(),
            ring: w.circles.iter().find(|c| c.piece == arm).copied(),
            hurt: events
                .iter()
                .any(|e| matches!(e, Event::Hurt { piece, .. } if *piece == arm)),
            events: events.iter().filter(ours).copied().collect(),
        })
    });
}

/// One frame of the joined phone.
struct Frame {
    /// The own clock, the tick of the picture that is shown, and that of the newest word there is.
    own: f64,
    newest: u32,
    tick: u32,
    arm: Option<Piece>,
    lobber: Option<Piece>,
    circles: Vec<Circle>,
    me: Vec2,
    events: Vec<Event>,
}

/// Plays rounds for so many seconds. Returns what the host had in each tick and what the joined phone showed in each frame.
fn film(act: Act, link: (Carrier, Weather, &str, bool), seconds: f64) -> (Vec<Told>, Vec<Frame>) {
    ACT.set(act);
    IDS.set((0, 0));
    LOG.take();
    script(|s| {
        *s = Script {
            stage: Some(stage),
            each_tick: Some(note),
            ..Default::default()
        }
    });
    let mut duo = Duo::new(11, link.1, link.0, config(Scenario::Quiet));
    (duo.host.thumb.idle, duo.guest.thumb.idle) = (true, true);
    duo.guest.cost = Some(Vec::new());
    duo.play();
    duo.pass(3.0);
    let mut frames: Vec<Frame> = Vec::new();
    let mut seen = duo.guest.cost.as_ref().unwrap().len();
    let mut heard = duo.guest.events.len();
    // When the circle was on the screen first, by the own clock.
    let mut since: Option<f64> = None;
    let mut way = 0;
    let until = duo.wire.net().now + seconds;
    while duo.wire.net().now < until {
        duo.pass(0.001);
        let count = duo.guest.cost.as_ref().unwrap().len();
        if count == seen {
            continue;
        }
        seen = count;
        let events = duo.guest.events[heard..].to_vec();
        heard = duo.guest.events.len();
        let joined = duo.guest.session.guest_for_tests();
        let (own, newest) = (
            joined.predictor.clock().expect("it is running"),
            joined.replica.newest,
        );
        let world = duo.guest.world();
        assert!(world.pieces.iter().all(piece_is_sane) && world.circles.iter().all(circle_is_sane));
        let (lobber, arm) = IDS.get();
        let ring = world.circles.iter().find(|c| c.piece == arm);
        match (ring, since) {
            (Some(_), None) => since = Some(own),
            (None, Some(_)) => (since, way) = (None, way + 1),
            _ => {}
        }
        let sees = since.is_some_and(|s| own - s >= 21.0);
        let me = world.players[1].pos;
        frames.push(Frame {
            own,
            newest,
            tick: world.tick,
            arm: find(world, arm).cloned(),
            lobber: find(world, lobber).cloned(),
            circles: world
                .circles
                .iter()
                .filter(|c| c.piece == arm)
                .copied()
                .collect(),
            me,
            events,
        });
        duo.guest.thumb.hold = (act == Act::Left && sees)
            .then(|| Vec2::from_angle(way as f32 * 2.4) * WALK)
            .filter(|_| me.distance(TOP) < 2.0);
    }
    (LOG.take(), frames)
}

/// The first tick of every circle the host had, with that, and the tick after its last.
fn rings(log: &[Told]) -> Vec<(u32, Circle, u32)> {
    let mut all: Vec<(u32, Circle, u32)> = Vec::new();
    for t in log {
        match (t.ring, all.last_mut()) {
            (Some(c), Some(last)) if last.1.lands == c.lands => last.2 = t.tick + 1,
            (Some(c), _) => all.push((t.tick, c, t.tick + 1)),
            _ => {}
        }
    }
    all
}

fn at_tick(log: &[Told], own: f64) -> Option<(Vec2, f32)> {
    let first = log.first()?.tick;
    let (n, share) = (own.floor(), own.fract() as f32);
    let a = log.get((n as u32).checked_sub(first)? as usize)?;
    let b = log.get((n as u32 + 1).checked_sub(first)? as usize)?;
    Some((
        a.arm.pos.lerp(b.arm.pos, share),
        a.arm.y + (b.arm.y - a.arm.y) * share,
    ))
}

fn middle(all: &mut [f64]) -> f64 {
    all.sort_by(f64::total_cmp);
    all.get(all.len() / 2).copied().unwrap_or(f64::NAN)
}

/// The circle is there with the first word of it, in the same place and full in the same tick, and gone as the arm is down. The arm flies by the own
/// clock, is where the host has it, comes down once and is heard once. And how much warning there is: the figures for every link.
#[test]
fn the_same_throw_on_both_phones() {
    let mut red = Red::default();
    for link in LINKS {
        let (log, frames) = film(Act::Lands, link, 100.0);
        let name = link.2;
        let (mut left, mut after, mut off, mut held) = (Vec::new(), 0, Vec::new(), Vec::new());
        let last = frames.last().unwrap().own;
        for &(began, c, _) in rings(&log)
            .iter()
            .filter(|r| (r.1.lands as f64) < last - 60.0)
        {
            let lands = c.lands as f64;
            let its = |f: &&Frame| f.own >= began as f64 - 5.0 && f.own < lands + 60.0;
            let first = frames
                .iter()
                .filter(its)
                .find(|f| f.circles.iter().any(|s| s.at.distance(c.at) < 0.02));
            let Some(first) = first else {
                after += 1;
                continue;
            };
            left.push((lands - first.own) / 60.0);
            red.ask(
                first.newest >= began,
                format!("{name}: a circle before there was one"),
            );
            let (mut let_go, mut down) = (0, 0);
            for f in frames.iter().filter(its) {
                for e in &f.events {
                    let_go += matches!(e, Event::Thrown { .. }) as u32;
                    down += matches!(e, Event::CameDown { .. }) as u32;
                }
                for s in &f.circles {
                    let full = s.lands as f64 - f.tick as f64;
                    red.ask(
                        s.at.distance(c.at) < 0.02 && (s.radius - THROW_RADIUS).abs() < 0.01,
                        format!("{name}: it is somewhere else"),
                    );
                    red.ask(
                        (full - (lands - f.own)).abs() <= 1.0 && f.own < lands,
                        format!("{name}: full in {full} and not in {}", lands - f.own),
                    );
                }
                red.ask(
                    f.circles.len() == (f.own >= first.own && f.own < lands) as usize,
                    format!("{name}: {} circles at {}", f.circles.len(), f.own - lands),
                );
                let (Some(p), Some(there)) = (&f.arm, at_tick(&log, f.own)) else {
                    red.ask(false, format!("{name}: no arm"));
                    continue;
                };
                let release = lands - air_ticks() as f64;
                if f.own > release + 1.0 && f.own < lands && f.own > first.own + 8.0 {
                    red.ask(
                        matches!(p.mind, Mind::Thrown { .. }),
                        format!("{name}: {:?} in the air", p.mind),
                    );
                    off.push((p.pos.distance(there.0) + (p.y - there.1).abs()) as f64);
                } else if f.own < release && matches!(p.mind, Mind::Held { .. }) {
                    if let Some(l) = &f.lobber {
                        held.push(p.pos.distance(l.pos) as f64);
                    }
                }
            }
            red.ask(
                (let_go, down) == (1, 1),
                format!("{name}: let go of {let_go} times, down {down} times"),
            );
        }
        let throws = left.len() + after;
        red.ask(throws >= 10, format!("{name}: {throws} throws"));
        let mid = middle(&mut left);
        println!(
            "{name}: {throws} throws, warning: middle {mid:.2} s, shortest {:.2}; {after} circles came after the arm",
            left[0]
        );
        let mid = middle(&mut off);
        let (nine, worst) = (off[off.len() * 9 / 10], off[off.len() - 1]);
        println!("    in the air {mid:.3} m from where the host has it, nine in ten {nine:.3}, worst {worst:.3}");
        red.ask(nine < 0.15, format!("{name}: {nine} m off in the air"));
        let far = held.iter().copied().fold(0.0, f64::max);
        red.ask(far < 1.3, format!("{name}: held {far} m away"));
        if link.3 {
            red.ask(
                after == 0 && left[0] > THROW_AIR as f64,
                format!("{name}: {:.2} s, {after} too late", left[0]),
            );
            red.ask(worst < 0.4, format!("{name}: {worst} m off"));
        }
        let hits = log.iter().filter(|t| t.hurt).count();
        red.ask(
            hits >= throws - 1,
            format!("{name}: {hits} of {throws} hit"),
        );
    }
    red.tell();
}

/// Whoever stands in the very middle and walks off a third of a second after the circle is on their own phone is never hurt, whichever way they go.
#[test]
fn walking_off_is_enough_on_the_joined_phone() {
    let mut red = Red::default();
    for link in LINKS {
        let (log, frames) = film(Act::Left, link, 100.0);
        let last = frames.last().unwrap().own;
        let all: Vec<_> = rings(&log)
            .into_iter()
            .filter(|r| (r.1.lands as f64) < last)
            .collect();
        let hit = log.iter().filter(|t| t.hurt).count();
        // How many ticks before it is down the samurai is out of the circle on the own phone.
        let mut spare = Vec::new();
        for (began, c, _) in &all {
            let out = frames.iter().find(|f| {
                f.own > *began as f64
                    && f.me.distance(c.at) > THROW_RADIUS
                    && f.own < c.lands as f64
            });
            spare.push(out.map_or(-1.0, |f| c.lands as f64 - f.own));
        }
        let mid = middle(&mut spare);
        println!(
            "{}: {hit} of {} hurt; out {mid:.0} ticks before it is down, {:.0} at the least",
            link.2,
            all.len(),
            spare[0]
        );
        red.ask(all.len() >= 10, format!("{}: {} throws", link.2, all.len()));
        red.ask(hit == 0 || !link.3, format!("{}: {hit} hurt", link.2));
    }
    red.tell();
}

/// Struck, in the water, or with its samurai down: as soon as there is word of that the circle is gone, nothing flies and nothing comes down. What flies
/// already goes on as announced. Nowhere is anything there twice or not at all.
#[test]
fn what_is_called_off_is_gone_on_both() {
    let mut red = Red::default();
    let acts = [
        Act::StruckHolding(12),
        Act::StruckHolding(40),
        Act::Struck(3),
        Act::Struck(35),
        Act::Struck(66),
        Act::Struck(90),
        Act::Struck(110),
        Act::Flung(40),
        Act::Flung(95),
        Act::Swims(40),
        Act::Swims(95),
        Act::Falls(40),
        Act::Falls(95),
    ];
    for link in LINKS {
        for act in acts {
            let (log, frames) = film(act, link, 34.0);
            let who = format!("{}, {act:?}", link.2);
            let last = frames.last().unwrap().own;
            let landed = |c: &Circle| {
                log.iter().any(|t| {
                    t.tick == c.lands
                        && t.events.iter().any(|e| matches!(e, Event::CameDown { .. }))
                })
            };
            let all = rings(&log);
            if matches!(act, Act::StruckHolding(_)) {
                red.ask(all.is_empty(), format!("{who}: it threw"));
                red.ask(
                    frames.iter().all(|f| f.circles.is_empty()),
                    format!("{who}: a circle of nothing"),
                );
                red.ask(
                    log.iter().any(|t| matches!(t.arm.mind, Mind::Held { .. })),
                    format!("{who}: it never held it"),
                );
            } else {
                red.ask(all.len() >= 2, format!("{who}: {} throws", all.len()));
            }
            for (began, c, over) in all {
                if c.lands as f64 > last - 60.0 {
                    continue;
                }
                let flew = landed(&c);
                red.ask(
                    flew == (over == c.lands),
                    format!("{who}: circle to {over}, down at {}", c.lands),
                );
                let its = |f: &&Frame| f.own > began as f64 && f.own < c.lands as f64 + 60.0;
                let (mut downs, mut throws) = (0, 0);
                for f in frames.iter().filter(its) {
                    for e in &f.events {
                        downs += matches!(e, Event::CameDown { .. }) as u32;
                        throws += matches!(e, Event::Thrown { .. }) as u32;
                    }
                    if !flew && f.newest >= over {
                        red.ask(
                            f.circles.is_empty(),
                            format!("{who}: the circle is still there at {}", f.newest - over),
                        );
                    }
                    red.ask(f.arm.is_some(), format!("{who}: the arm is gone"));
                }
                red.ask(
                    downs == flew as u32,
                    format!("{who}: down {downs} times, thrown {throws}, flew {flew}"),
                );
            }
        }
    }
    red.tell();
}

/// Nothing leaps: from one frame to the next the arm goes no further than it flies in that time and a tenth of a second's share of what is put right.
#[test]
fn the_arm_does_not_leap() {
    let mut red = Red::default();
    for link in LINKS.into_iter().filter(|l| l.3) {
        for act in [
            Act::Lands,
            Act::Struck(35),
            Act::Struck(66),
            Act::Struck(82),
        ] {
            let (log, frames) = film(act, link, 50.0);
            let restart = |own: f64| (own + 40.0).rem_euclid(ROUND as f64) < 80.0;
            let mut worst = (0.0f32, 0.0);
            for pair in frames.windows(2) {
                let (a, b) = (&pair[0], &pair[1]);
                let (Some(p), Some(q)) = (&a.arm, &b.arm) else {
                    continue;
                };
                if restart(b.own) || p.shape != Shape::Arm {
                    continue;
                }
                let leap = p.pos.distance(q.pos) + (p.y - q.y).abs();
                if leap > worst.0 {
                    worst = (leap, b.own % ROUND as f64);
                }
            }
            println!(
                "{}, {act:?}: {:.2} m in one frame, {:.0} ticks into the round",
                link.2, worst.0, worst.1
            );
            red.ask(log.len() > 1000, "nothing was played");
            // 6 m in 0.7 s and up at 15 m/s, for a frame; the rest is what is hidden.
            let flies = (6.0 / THROW_AIR + 15.0) * DT;
            red.ask(
                worst.0 < flies + 0.35,
                format!("{}, {act:?}: {:.2} m", link.2, worst.0),
            );
        }
    }
    red.tell();
}

thread_local! {
    /// What the host's Lobbers held a tick ago, and what has happened to them in this game.
    static HELD: RefCell<Vec<(PieceId, PieceId, bool)>> = const { RefCell::new(Vec::new()) };
    static CASES: RefCell<BTreeMap<&'static str, u32>> = const { RefCell::new(BTreeMap::new()) };
}

/// Whenever none is on its feet a Shuffler becomes one: far more of them than come by themselves.
fn more_of_them(sim: &mut Sim) {
    let whole = |p: &Piece| p.shape == Shape::Whole && p.kind == ZombieKind::Lobber;
    if !sim.world().tick.is_multiple_of(120) || sim.world().pieces.iter().any(whole) {
        return;
    }
    let fit = |p: &&mut Piece| {
        (p.parts, p.kind, p.mind) == (Parts::ALL, ZombieKind::Shuffler, Mind::Roam)
    };
    if let Some(p) = sim.world_mut().pieces.iter_mut().find(fit) {
        (p.kind, p.legs) = (ZombieKind::Lobber, ZombieKind::Lobber);
    }
}

fn count_cases(w: &World, events: &[Event]) {
    let count = |what| {
        CASES.with_borrow_mut(|c| *c.entry(what).or_default() += 1);
    };
    let had = HELD.take();
    let had_it = |id: PieceId| had.iter().find(|h| h.0 == id);
    for e in events {
        match *e {
            Event::Thrown { .. } => count("thrown"),
            Event::CameDown { .. } => count("came down"),
            Event::Cut { kept, .. } if had_it(kept).is_some_and(|h| h.2) => count("cut winding up"),
            Event::Cut { kept, .. } if had_it(kept).is_some() => count("cut holding"),
            Event::Flung { piece, .. } if had_it(piece).is_some() => count("flung with it"),
            Event::Bat { piece, .. } if had_it(piece).is_some() => count("knocked back with it"),
            _ => {}
        }
    }
    let now = w.pieces.iter().filter_map(|p| match p.mind {
        Mind::Held { by } => {
            let h = find(w, by).filter(|h| h.kind == ZombieKind::Lobber)?;
            Some((by, p.id, matches!(h.mind, Mind::WindUp { .. })))
        }
        _ => None,
    });
    HELD.set(now.collect());
}

/// What the joined phone shows has everything the host has and nothing twice, and every circle on it has its arm, in a hand or in the air.
fn is_whole(w: &World) {
    as_many_as_the_host(w);
    let mut seen: BTreeMap<PieceId, u32> = BTreeMap::new();
    for p in &w.pieces {
        assert!(piece_is_sane(p), "{p:?}");
        *seen.entry(p.id).or_default() += 1;
    }
    assert!(seen.values().all(|n| *n == 1), "somebody is there twice");
    for c in &w.circles {
        assert!(circle_is_sane(c), "{c:?}");
        let p = find(w, c.piece).expect("a circle of nobody");
        let slams = p.shape == Shape::Upper;
        let thrown = matches!(p.mind, Mind::Held { .. } | Mind::Thrown { .. });
        // On the own clock it may have come down already in a picture that has one tick to go.
        let down = matches!(p.mind, Mind::Tumble { .. }) && c.lands <= w.tick + 1;
        assert!(slams || thrown || down, "a circle and {p:?}");
    }
}

fn real_ones(skip_to: u32) {
    CASES.take();
    HELD.take();
    script(|s| {
        *s = Script {
            no_knockdowns: true,
            skip_to,
            stage: Some(more_of_them),
            each_tick: Some(count_cases),
            ..Default::default()
        }
    });
}

/// Real nights by thumbs that go anywhere and strike at anything, right through the bell, on the good and the bad links: whatever happens to whoever fetches,
/// holds or throws, and whatever Rammers and other blows do to them, the joined phone has it all once.
#[test]
fn nights_with_them_are_whole_on_both() {
    let mut all: BTreeMap<&'static str, u32> = BTreeMap::new();
    for link in [LINKS[2], LINKS[4], LINKS[6]] {
        for seed in [31, 32] {
            real_ones(200);
            let mut duo = Duo::new(seed, link.1, link.0, config(Scenario::Night));
            duo.play();
            let over = duo.pass_until(130.0, |d| {
                // From the first second on: before that there is no picture yet.
                if d.guest.phase() == crate::Phase::Playing && d.guest.world().tick > 201 * 60 {
                    is_whole(d.guest.world());
                }
                d.both(|p| *p == crate::Phase::Results)
            });
            assert!(over, "{}: {:?}", link.2, duo.guest.phase());
            let cases = CASES.take();
            println!(
                "{} {seed}, to tick {}: {cases:?}",
                link.2,
                duo.guest.world().tick
            );
            for (what, n) in cases {
                *all.entry(what).or_default() += n;
            }
        }
    }
    println!("{all:?}");
    assert!(all["thrown"] > 40 && all["thrown"] - all["came down"] < 7);
    assert!(all.contains_key("cut winding up") && all.contains_key("cut holding"));
}

/// Three phones, and one of them is gone in the middle of it all: the other goes on seeing everything once.
#[test]
fn somebody_leaves_among_them() {
    real_ones(100);
    let mut party = Party::new(3, 41, RADIO, config(Scenario::Night));
    party.play();
    party.pass(25.0);
    party.wire.cut(2, true);
    for _ in 0..(60 * 60) {
        party.pass(1.0 / 60.0);
        let guest = &party.phones[1];
        if guest.phase() == crate::Phase::Playing {
            is_whole(guest.world());
        }
    }
    let cases = CASES.take();
    println!("{cases:?}");
    assert!(cases["thrown"] > 10 && !party.phones[0].world().players[2].connected);
}

/// What gets in between, once in a game.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Twist {
    /// The host's blade meets the part it is on its way to, or the Lobber itself on that way.
    PartIsCut,
    IsCut,
    /// A Hugger has that part, close to the body it belongs to. By the rules it goes for none that somebody else is after, so it is put into its arms by
    /// hand, for one tick. All that comes of it is by the rules.
    Taken,
    /// The phone whose samurai it throws at says goodbye so many ticks after the first of the wind-up.
    Leaves(u32),
    /// It wakes so many ticks before the bell.
    Bell(u32),
}

impl Twist {
    fn is_early(self) -> bool {
        matches!(self, Twist::PartIsCut | Twist::IsCut | Twist::Taken)
    }
}

/// One tick of the host's, with everybody in it.
struct Tick {
    tick: u32,
    pieces: Vec<Piece>,
    circles: Vec<Circle>,
    players: Vec<Vec2>,
    events: Vec<Event>,
    /// Somebody was after the part, or had it, as the tick began.
    after_it: bool,
}

/// One frame of the phone that looks on.
struct Look {
    own: Option<f64>,
    newest: u32,
    circles: Vec<Circle>,
}

/// Who is in it: the Lobber, the part, and the Hugger if there is one.
#[derive(Clone, Copy, Default)]
struct Cast {
    lobber: PieceId,
    part: PieceId,
    hugger: PieceId,
}

thread_local! {
    static TWIST: Cell<Twist> = const { Cell::new(Twist::PartIsCut) };
    static CAST: Cell<Cast> = const { Cell::new(Cast { lobber: 0, part: 0, hugger: 0 }) };
    /// When it wakes, and when it winds up.
    static WAKES: Cell<(u32, u32)> = const { Cell::new((0, 0)) };
    static AFTER_IT: Cell<bool> = const { Cell::new(false) };
    static TICKS: RefCell<Vec<Tick>> = const { RefCell::new(Vec::new()) };
}

/// From waking until the blade or the Hugger gets there: it is on its way then. And until everybody left lies down.
const MEETS: u32 = 66;
const LIES_DOWN: u32 = 700;
const BELL: u32 = sev_sim::tune::NIGHT_LENGTH as u32 * 60;

/// A scene that is set once, and left to the rules but for its one twist.
fn stage_once(sim: &mut Sim) {
    let (tick, twist) = (sim.world().tick + 1, TWIST.get());
    let at = TOP - vec2(0.0, 6.0);
    let lies = at + vec2(if twist.is_early() { 5.0 } else { 1.6 }, 0.0);
    let still = Mind::Tripped { t: 0.0, total: 1e3 };
    if CAST.get().lobber == 0 {
        let mut put = |kind, parts: Parts, at| {
            sim.spawn_zombie(kind, at, 0.0);
            let p = sim.world_mut().pieces.last_mut().unwrap();
            (p.parts, p.shape, p.mind) = (parts, shape_of(parts), still);
            p.id
        };
        let mut cast = Cast {
            lobber: put(ZombieKind::Lobber, Parts::ALL, at),
            part: put(ZombieKind::Shuffler, ARM, lies),
            hugger: 0,
        };
        if twist == Twist::Taken {
            let body = Parts::ALL.without(Parts::LEGS).without(ARM);
            let body = put(ZombieKind::Shuffler, body, lies + vec2(2.0, -1.5));
            cast.hugger = put(ZombieKind::Hugger, Parts::ALL, lies + vec2(1.0, 1.0));
            let all = &mut sim.world_mut().pieces;
            all.iter_mut().find(|p| p.id == cast.part).unwrap().origin = body;
        }
        CAST.set(cast);
        // The tick after it is one in which nobody looks for anything.
        let from = match twist {
            Twist::Bell(before) => BELL - before,
            _ => (tick + 120).next_multiple_of(12) + 4,
        };
        WAKES.set((from, 0));
    }
    let cast = CAST.get();
    let (wakes, winds) = WAKES.get();
    let is_after = |id| sim.loads().any(|l| l.0 == id);
    AFTER_IT.set(sim.loads().any(|l| l.1 == cast.part));
    let busy = is_after(cast.lobber);
    let w = sim.world_mut();
    for p in &mut w.pieces {
        let its_turn = match p.id {
            id if id == cast.lobber => tick >= wakes && (busy || winds == 0),
            id if id == cast.hugger => tick >= wakes + MEETS,
            _ => false,
        };
        if p.id == cast.lobber && tick == wakes || p.id == cast.hugger && tick == wakes + MEETS {
            p.mind = Mind::Roam;
        } else if p.mind == Mind::Roam && (!its_turn || tick > wakes + LIES_DOWN) {
            (p.mind, p.vel) = (still, Vec2::ZERO);
        }
    }
    for (k, s) in w.players.iter_mut().enumerate() {
        s.balance = 3;
        if tick < wakes {
            let there = if k + 1 == samurai(twist) {
                TOP
            } else {
                FAR + vec2(k as f32 * 2.0, 0.0)
            };
            (s.pos, s.vel) = (there, Vec2::ZERO);
        }
    }
    if matches!(twist, Twist::PartIsCut | Twist::IsCut) {
        let from = wakes + MEETS - 20;
        let id = if twist == Twist::IsCut {
            cast.lobber
        } else {
            cast.part
        };
        let spot = w.pieces.iter().find(|p| p.id == id).map(|p| p.pos);
        let host = &mut w.players[0];
        if let (Some(spot), true) = (spot, (from..wakes + MEETS).contains(&tick)) {
            (host.pos, host.vel, host.yaw) =
                (spot + vec2(0.0, 1.2), Vec2::ZERO, std::f32::consts::PI);
        } else if tick > wakes + MEETS + 60 {
            host.pos = FAR;
        }
    }
    if twist == Twist::Taken && tick == wakes + MEETS {
        let by = cast.hugger;
        if let Some(p) = w.pieces.iter_mut().find(|p| p.id == cast.part) {
            p.mind = Mind::Held { by };
        }
    }
}

/// How many samurai there are in it. The last of them is the one who is thrown at.
fn samurai(twist: Twist) -> usize {
    if matches!(twist, Twist::Leaves(_)) {
        3
    } else {
        2
    }
}

fn note_all(w: &World, events: &[Event]) {
    let throws = |p: &&Piece| {
        matches!(
            p.mind,
            Mind::WindUp {
                attack: AttackKind::Throw,
                ..
            }
        )
    };
    let (wakes, winds) = WAKES.get();
    if winds == 0 && w.pieces.iter().any(|p| throws(&p)) {
        WAKES.set((wakes, w.tick));
    }
    TICKS.with_borrow_mut(|all| {
        all.push(Tick {
            tick: w.tick,
            pieces: w.pieces.clone(),
            circles: w.circles.clone(),
            players: w.players.iter().map(|s| s.pos).collect(),
            events: events.to_vec(),
            after_it: AFTER_IT.get(),
        })
    });
}

/// What the phone that looks on shows now, if there has been a frame since `seen`.
fn look(phone: &mut Phone, seen: &mut usize, looks: &mut Vec<Look>, red: &mut Red, who: &str) {
    let count = phone.cost.as_ref().unwrap().len();
    let begun = TICKS.with_borrow(|log| {
        log.first()
            .is_some_and(|t| phone.world().tick > t.tick + 60)
    });
    // In the first second there may be no picture yet.
    if std::mem::replace(seen, count) == count || !begun {
        return;
    }
    let joined = phone.session.guest_for_tests();
    let (own, newest) = (joined.predictor.clock(), joined.replica.newest);
    let w = phone.world();
    is_whole(w);
    let odd = odd_zombies(w);
    red.ask(odd.is_empty(), format!("{who}: {odd:?} at {}", w.tick));
    looks.push(Look {
        own: own.filter(|_| phone.phase() == crate::Phase::Playing),
        newest,
        circles: w.circles.clone(),
    });
}

/// How many times this was let go of, came down, and hurt somebody.
fn tally(events: &[Event], id: PieceId) -> [usize; 3] {
    let count =
        |f: fn(&Event) -> Option<PieceId>| events.iter().filter(|e| f(e) == Some(id)).count();
    [
        count(|e| {
            if let Event::Thrown { piece, .. } = e {
                Some(*piece)
            } else {
                None
            }
        }),
        count(|e| {
            if let Event::CameDown { piece, .. } = e {
                Some(*piece)
            } else {
                None
            }
        }),
        count(|e| {
            if let Event::Hurt { piece, .. } = e {
                Some(*piece)
            } else {
                None
            }
        }),
    ]
}

/// What has to be so whatever came between: nobody is hurt but by what has just come down on them, each throw is there as often on both, a circle goes with
/// the word that nothing comes of it, and in the end everything lies in the same place once, and no circle is left.
fn is_settled(who: &str, poor: bool, looks: &[Look], ends: [(&World, &[Event]); 2], red: &mut Red) {
    let [(host, on_host), (guest, on_guest)] = ends;
    TICKS.with_borrow(|log| {
        let first = log[0].tick;
        let then = |tick: u32| tick.checked_sub(first).and_then(|n| log.get(n as usize));
        let thrown = |id: PieceId| log.iter().flat_map(|t| &t.events).any(|e| matches!(e, Event::Thrown { piece, .. } if *piece == id));
        for t in log {
            for e in &t.events {
                let Event::Hurt { player, piece, .. } = *e else { continue };
                if !thrown(piece) {
                    continue;
                }
                let down = t.events.iter().find_map(|e| match *e {
                    Event::CameDown { piece: p, pos } if p == piece => Some(pos),
                    _ => None,
                });
                let near = down.is_some_and(|pos| pos.distance(t.players[player as usize]) < THROW_RADIUS + 0.5);
                red.ask(near, format!("{who}: {player} was hurt by {piece} at {}, which was not there", t.tick));
            }
        }
        for l in looks {
            for c in &l.circles {
                let Some(told) = then(l.newest) else { continue };
                let goes_on = told.circles.iter().any(|r| r.piece == c.piece);
                let landed = log.iter().rev().any(|t| {
                    t.tick <= l.newest && t.events.iter().any(|e| matches!(e, Event::CameDown { piece, .. } if *piece == c.piece))
                });
                red.ask(goes_on || landed, format!("{who}: a circle of nothing at {:?}, word to {}", l.own, l.newest));
            }
        }
        let ids: std::collections::BTreeSet<PieceId> = log.iter().flat_map(|t| t.pieces.iter().map(|p| p.id)).collect();
        for id in ids {
            let ([_, down, hurt], [let_go, came_down, hurt_too]) = (tally(on_host, id), tally(on_guest, id));
            // By the own clock it may be seen to be let go of just before the word that it is not. It does not come down then.
            let mut rings: Vec<u32> = log.iter().flat_map(|t| &t.circles).filter(|c| c.piece == id).map(|c| c.lands).collect();
            rings.dedup();
            // On the poor link it may be a few ticks further on than the bell when word of that comes, and have been seen to land there. It is put back.
            let landed = came_down == down || poor && host.over.is_some() && came_down == down + 1;
            red.ask(
                landed && hurt == hurt_too && let_go <= rings.len(),
                format!("{who}: {id} came down {down}, hurt {hurt} on the host; let go of {let_go}, down {came_down}, hurt {hurt_too} on the other"),
            );
        }
    });
    // The bell stops the rules where they are. What was announced then stays in the world, with the part in the hand or in the air, on both phones: they
    // have to agree on it, and it is the picture that leaves it out from then on (`nothing_is_announced_after_the_end` in `sev-stage`).
    let stopped = host.over.is_some();
    let rings = |w: &World| {
        w.circles
            .iter()
            .map(|c| (c.piece, c.at))
            .collect::<Vec<_>>()
    };
    if stopped {
        red.ask(
            rings(host) == rings(guest) && host.over == guest.over,
            format!(
                "{who}: {:?} on the host, {:?} on the other",
                rings(host),
                rings(guest)
            ),
        );
    } else {
        for (name, w) in [("the host", host), ("the other", guest)] {
            red.ask(
                w.circles.is_empty(),
                format!("{who}: {} circles are left on {name}", w.circles.len()),
            );
        }
    }
    let list = |w: &World| {
        let mut all: Vec<_> = w.pieces.iter().map(|p| (p.id, p.origin, p.parts)).collect();
        all.sort_by_key(|p| p.0);
        all
    };
    red.ask(
        list(host) == list(guest),
        format!(
            "{who}: not the same pieces: {:?} and {:?}",
            list(host),
            list(guest)
        ),
    );
    for p in &host.pieces {
        let Some(q) = find(guest, p.id) else { continue };
        let off = p.pos.distance(q.pos) + (p.y - q.y).abs();
        red.ask(
            off < 0.05,
            format!(
                "{who}: {} ({:?}, {:?} and {:?}) is {off:.2} m from where the host has it",
                p.id, p.shape, p.mind, q.mind
            ),
        );
    }
}

fn set_scene(twist: Twist) {
    TWIST.set(twist);
    CAST.take();
    WAKES.set((0, 0));
    AFTER_IT.set(false);
    TICKS.take();
    script(|s| {
        *s = Script {
            no_knockdowns: true,
            keeps_zombies: true,
            skip_to: if let Twist::Bell(_) = twist {
                BELL / 60 - 9
            } else {
                0
            },
            stage: Some(stage_once),
            each_tick: Some(note_all),
            ..Default::default()
        }
    });
}

/// The good link and the worst.
const TWO: [(Carrier, Weather, &str, bool); 2] = [LINKS[1], LINKS[6]];

/// What happened to the part from the tick of the twist on, as the host has it.
fn from_then_on(tick: u32, what: fn(&Event) -> bool) -> usize {
    TICKS.with_borrow(|log| {
        log.iter()
            .filter(|t| t.tick >= tick)
            .flat_map(|t| &t.events)
            .filter(|e| what(e))
            .count()
    })
}

fn play_two(twist: Twist, link: (Carrier, Weather, &str, bool), seed: u64, red: &mut Red) {
    let who = format!("{}, {twist:?}, {seed}", link.2);
    set_scene(twist);
    let kind = if let Twist::Bell(_) = twist {
        Scenario::Night
    } else {
        Scenario::Quiet
    };
    let mut duo = Duo::new(seed, link.1, link.0, config(kind));
    (duo.host.thumb.idle, duo.guest.thumb.idle) = (true, true);
    duo.guest.cost = Some(Vec::new());
    duo.play();
    let (mut seen, mut looks, mut struck) = (0, Vec::new(), false);
    let mut lasts = 0;
    while lasts < 2500 {
        duo.pass(0.001);
        look(&mut duo.guest, &mut seen, &mut looks, red, &who);
        let (wakes, tick) = (WAKES.get().0, duo.host.world().tick);
        if !struck && tick + 1 >= wakes + MEETS && matches!(twist, Twist::PartIsCut | Twist::IsCut)
        {
            duo.host.thumb.tap = Some(Action::Slash(Swing::DownLeft));
            struck = true;
        }
        let over = if let Twist::Bell(_) = twist {
            duo.both(|p| *p == crate::Phase::Results)
        } else {
            tick > wakes + LIES_DOWN + 120
        };
        lasts += over as u32;
        assert!(
            looks.len() < 4000,
            "{who}: it does not end, {:?}",
            duo.guest.phase()
        );
    }
    let ends = [
        (duo.host.world(), &duo.host.events[..]),
        (duo.guest.world(), &duo.guest.events[..]),
    ];
    is_settled(&who, link.2 == LINKS[6].2, &looks, ends, red);
}

/// The part it is on its way to is cut in two, or it is itself, by a real blade: nothing is held or thrown that is not there, and whoever still can goes on
/// by the rules.
#[test]
fn cut_on_its_way_to_the_part() {
    let mut red = Red::default();
    for link in TWO {
        for twist in [Twist::PartIsCut, Twist::IsCut] {
            for seed in 51..54 {
                play_two(twist, link, seed, &mut red);
                let who = format!("{}, {twist:?}, {seed}", link.2);
                let cast = CAST.get();
                let id = if twist == Twist::IsCut {
                    cast.lobber
                } else {
                    cast.part
                };
                let met = TICKS.with_borrow(|log| {
                    let cut = |t: &&Tick| {
                        t.events
                            .iter()
                            .any(|e| matches!(e, Event::Cut { kept, .. } if *kept == id))
                    };
                    log.iter().find(cut).map(|t| {
                        let part = t.pieces.iter().find(|p| p.id == cast.part);
                        (
                            t.tick,
                            t.after_it,
                            part.is_some_and(|p| matches!(p.mind, Mind::Held { .. })),
                        )
                    })
                });
                let throws = from_then_on(0, |e| matches!(e, Event::Thrown { .. }));
                println!("{who}: cut at (tick, it was after the part, had it) {met:?}, {throws} throws afterwards");
                red.ask(
                    met.is_some_and(|m| m.1 && !m.2),
                    format!("{who}: no cut on its way there: {met:?}"),
                );
                // Whoever is struck gives up what it was after, and looks for something anew only later.
                let still = TICKS.with_borrow(|log| {
                    let cut = met.map_or(0, |m| m.0);
                    let next = |t: &&Tick| (cut + 2..cut + 5).contains(&t.tick);
                    log.iter().filter(next).filter(|t| t.after_it).count()
                });
                red.ask(
                    twist != Twist::IsCut || still == 0,
                    format!("{who}: cut, and after it all the same"),
                );
            }
        }
    }
    red.tell();
}

/// A Hugger has the part it is on its way to, and puts it on where it belongs: the Lobber is after it no more, and it is there once, as part of that body.
#[test]
fn taken_by_a_hugger() {
    let mut red = Red::default();
    for link in TWO {
        for seed in 61..64 {
            play_two(Twist::Taken, link, seed, &mut red);
            let who = format!("{}, {seed}", link.2);
            let cast = CAST.get();
            let taken = WAKES.get().0 + MEETS;
            let (was, picked, joined, last) = TICKS.with_borrow(|log| {
                let was = log.iter().find(|t| t.tick == taken).is_some_and(|t| t.after_it);
                let by = |t: &Tick| t.events.iter().any(|e| matches!(e, Event::Picked { by, piece } if (*by, *piece) == (cast.hugger, cast.part)));
                let picked = log.iter().find(|t| by(t)).map(|t| t.tick);
                let joined = log.iter().find(|t| t.tick > taken && t.pieces.iter().all(|p| p.id != cast.part)).map(|t| t.tick);
                (was, picked, joined, log.iter().rev().find(|t| t.after_it).map(|t| t.tick))
            });
            println!("{who}: in its arms at {taken}, picked up at {picked:?}, put on at {joined:?}, the Lobber after it until {last:?}");
            red.ask(was, format!("{who}: nobody was after it"));
            red.ask(
                picked.is_some() && joined.is_some(),
                format!("{who}: the Hugger did nothing with it"),
            );
            red.ask(
                last.is_some_and(|l| l <= taken + 1),
                format!("{who}: the Lobber went on after it"),
            );
            red.ask(
                from_then_on(taken, |e| matches!(e, Event::Thrown { .. })) == 0,
                format!("{who}: it threw"),
            );
        }
    }
    red.tell();
}

/// The one it throws at says goodbye while it winds up or while the part is in the air. Two phones play on. Only Wi-Fi has more than two, so the bad link
/// here is Wi-Fi with the weather of the poor Bluetooth.
#[test]
fn its_samurai_leaves_the_game() {
    let mut red = Red::default();
    for (weather, link) in [
        (CALM, "good Wi-Fi"),
        (POOR, "Wi-Fi as poor as the worst Bluetooth"),
    ] {
        let mut met = [0, 0];
        for after in [4, 30, 55, 76, 88, 100] {
            let twist = Twist::Leaves(after);
            let who = format!("{link}, {twist:?}");
            set_scene(twist);
            let run = RunConfig {
                players: 3,
                ..config(Scenario::Quiet)
            };
            let mut party = Party::new(3, 70 + after as u64, weather, run);
            party.phones.iter_mut().for_each(|p| p.thumb.idle = true);
            party.phones[1].cost = Some(Vec::new());
            party.play();
            let (mut seen, mut looks, mut gone) = (0, Vec::new(), false);
            loop {
                party.pass(0.001);
                look(&mut party.phones[1], &mut seen, &mut looks, &mut red, &who);
                let (tick, (wakes, winds)) = (party.phones[0].world().tick, WAKES.get());
                if !gone && winds > 0 && tick >= winds + after {
                    party.phones[2].session.leave();
                    gone = true;
                }
                if tick > wakes + LIES_DOWN + 180 && wakes > 0 {
                    break;
                }
            }
            let ends = [0, 1].map(|k| (party.phones[k].world(), &party.phones[k].events[..]));
            is_settled(&who, false, &looks, ends, &mut red);
            let left = script(|s| s.here.iter().find(|h| h.1 == 2 && !h.2).map(|h| h.0));
            let how = TICKS.with_borrow(|log| {
                let t = log.iter().find(|t| Some(t.tick) == left)?;
                let is = |f: fn(&Mind) -> bool| t.pieces.iter().any(|p| f(&p.mind));
                let winds = is(|m| {
                    matches!(
                        m,
                        Mind::WindUp {
                            attack: AttackKind::Throw,
                            ..
                        }
                    )
                });
                Some((winds, is(|m| matches!(m, Mind::Thrown { .. }))))
            });
            let downs = from_then_on(0, |e| matches!(e, Event::CameDown { .. }));
            println!("{who}: the rules hear of it at {left:?}, {} ticks into it, (winds up, flies) {how:?}, {downs} came down", left.unwrap_or(0) - WAKES.get().1);
            if let Some((winds, flies)) = how {
                met[0] += winds as u32;
                met[1] += flies as u32;
            }
            // Called off in the wind-up. In the air it is on its way to a spot, whoever stood there: that one comes down, and no other is thrown.
            let let_go = from_then_on(left.unwrap_or(0) + 1, |e| matches!(e, Event::Thrown { .. }));
            let due = how.map_or(9, |(_, flies)| flies as usize);
            red.ask(
                (let_go, downs) == (0, due),
                format!(
                    "{who}: let go of {let_go} after that one left, {downs} came down, {due} due"
                ),
            );
            red.ask(
                party.phones[0].world().players[2].pos.is_finite() && gone,
                format!("{who}: nobody left"),
            );
        }
        red.ask(
            met[0] >= 2 && met[1] >= 2,
            format!("{link}: winding up and flying {met:?}"),
        );
    }
    red.tell();
}

/// The bell ends the night while it winds up or while the part is in the air.
#[test]
fn the_bell_in_the_middle_of_a_throw() {
    let mut red = Red::default();
    for link in TWO {
        let mut met = [0, 0];
        for before in (100..=220).step_by(15) {
            play_two(Twist::Bell(before), link, 80 + before as u64, &mut red);
            let how = TICKS.with_borrow(|log| {
                let t = log.last().unwrap();
                let is = |f: fn(&Mind) -> bool| t.pieces.iter().any(|p| f(&p.mind));
                let winds = is(|m| {
                    matches!(
                        m,
                        Mind::WindUp {
                            attack: AttackKind::Throw,
                            ..
                        }
                    )
                });
                (
                    winds,
                    is(|m| matches!(m, Mind::Thrown { .. })),
                    t.circles
                        .iter()
                        .map(|c| c.lands as i32 - t.tick as i32)
                        .collect::<Vec<_>>(),
                )
            });
            println!(
                "{}, {before} before the bell: (winds up, flies, ticks to go) {how:?}",
                link.2
            );
            met[0] += how.0 as u32;
            met[1] += how.1 as u32;
        }
        red.ask(
            met[0] >= 2 && met[1] >= 2,
            format!("{}: winding up and flying {met:?}", link.2),
        );
    }
    red.tell();
}
