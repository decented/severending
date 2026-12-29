//! What the names given ahead of their rules promise: legs of their own kind, and the word that a piece is on its way home.

mod common;
use common::sim;
use glam::{vec2, Vec2};
use sev_sim::bot::Bot;
use sev_sim::*;
use std::collections::{BTreeMap, BTreeSet};

/// Today nobody has legs of another kind than their own.
fn legs_are_their_own(s: &Sim) {
    for p in &s.world().pieces {
        assert_eq!(p.legs, p.kind, "{:?} {:?} at tick {}", p.kind, p.shape, s.world().tick);
    }
}

#[test]
fn legs_are_of_their_own_kind_through_whole_runs() {
    let (mut cuts, mut joins, mut kinds) = (0, 0, BTreeSet::new());
    for (scenario, players, seed) in [(Scenario::Night, 2, 1), (Scenario::Run, 2, 2), (Scenario::Tryout, 1, 3), (Scenario::Stress, 2, 4)] {
        let mut s = sim(players, scenario, seed);
        let mut bots: Vec<Bot> = (0..players as usize).map(|k| Bot::new(k, seed * 2 + k as u64, 20)).collect();
        legs_are_their_own(&s);
        for _ in 0..3 * 60 * TICK_HZ {
            // Nobody falls, so that the run goes its whole length.
            s.world_mut().players.iter_mut().for_each(|p| (p.balance, p.shield) = (3, 1.0));
            let inputs: Vec<PlayerInput> = bots.iter_mut().map(|b| b.input(s.world())).collect();
            s.step(&inputs);
            legs_are_their_own(&s);
            cuts += s.events().iter().filter(|e| matches!(e, Event::Cut { .. })).count();
            joins += s.events().iter().filter(|e| matches!(e, Event::Joined { .. })).count();
            kinds.extend(s.world().pieces.iter().map(|p| p.kind as u8));
        }
    }
    assert!(cuts > 100 && joins > 20 && kinds.len() >= 3, "{cuts} cuts, {joins} joins, {} kinds", kinds.len());
}

#[test]
fn homeward_says_what_the_rules_say_on_a_crowded_floor() {
    let (mut most, mut set_out, mut came_off) = (0, 0, 0);
    for seed in 1..=3 {
        let mut s = sim(1, Scenario::Tryout, seed);
        let mut bot = Bot::new(0, seed, 20);
        let mut before = BTreeSet::new();
        for _ in 0..5 * 60 * TICK_HZ {
            let p = &mut s.world_mut().players[0];
            (p.balance, p.shield) = (3, 1.0);
            let input = bot.input(s.world());
            s.step(&[input]);
            check_world_of_homes(&s);
            let now: BTreeSet<PieceId> = s.world().pieces.iter().filter(|p| p.homeward).map(|p| p.id).collect();
            set_out += now.difference(&before).count();
            came_off += before.difference(&now).filter(|id| s.world().pieces.iter().any(|p| p.id == **id)).count();
            most = most.max(now.len());
            before = now;
        }
    }
    assert!(set_out > 20 && came_off > 0 && most > 1, "{set_out} set out, {came_off} stopped, {most} at once");
}

fn check_world_of_homes(s: &Sim) {
    let on_the_way: BTreeSet<PieceId> = s.homeward().map(|(part, _)| part).collect();
    for p in &s.world().pieces {
        assert_eq!(p.homeward, on_the_way.contains(&p.id), "piece {} at tick {}", p.id, s.world().tick);
    }
}

/// Nobody there but one samurai, and nobody comes.
fn quiet(place: Place, at: Vec2) -> Sim {
    let mut s = Sim::new(RunConfig { place, scenario: Scenario::Quiet, ..RunConfig::default() });
    s.world_mut().players[0].pos = at;
    s
}

/// Whether this is an attack that runs down a line.
fn runs(attack: AttackKind) -> bool {
    matches!(attack, AttackKind::Dash | AttackKind::LegCharge | AttackKind::Hop | AttackKind::Ram)
}

/// Where somebody is who has been running down this way for `n` ticks, from nothing but what is written there.
fn along(w: &Way, n: u32) -> Vec2 {
    let points = &w.points[..w.count as usize];
    let long: f32 = points.windows(2).map(|p| p[0].distance(p[1])).sum();
    let mut left = long * n.min(w.ticks as u32) as f32 / w.ticks as f32;
    for p in points.windows(2) {
        let d = p[0].distance(p[1]);
        if left <= d {
            return p[0].lerp(p[1], left / d.max(1e-6));
        }
        left -= d;
    }
    points[points.len() - 1]
}

/// Every charge, hop, run and slam is on the floor from the first tick of its wind-up until it is over, and nothing else is. Nothing about it changes, but
/// for the line of a Rammer that still turns; from the planting of the feet on nobody pushes them further from where it begins, and they strike
/// from there; and in every tick whoever runs is where what was written on the floor says, to a centimetre.
#[test]
fn what_is_announced_is_what_comes() {
    let (mut told, mut slams, mut bent, mut turned, mut worst) = ([0; 4], 0, 0, 0, 0.0f32);
    let (mut planted, mut aside, mut furthest) = (0, 0, 0.0f32);
    let runs_of = [(Place::Fair, 40), (Place::Bath, 40), (Place::Fair, 50), (Place::Bath, 50)];
    for (place, players, seed) in runs_of.into_iter().flat_map(|(p, s)| (1..=4u8).map(move |n| (p, n, s + n as u64))) {
        let mut s = Sim::new(RunConfig { seed, players, place, scenario: Scenario::Run, ..RunConfig::default() });
        let mut bots: Vec<Bot> = (0..players as usize).map(|k| Bot::new(k, 9 + k as u64, 20)).collect();
        let (mut ways, mut circles): (BTreeMap<PieceId, (Way, bool)>, BTreeMap<PieceId, Circle>) = Default::default();
        // For the strike at which tick, and how far from where the line begins.
        let mut stood: BTreeMap<PieceId, (u32, f32)> = BTreeMap::new();
        for _ in 0..5 * 60 * TICK_HZ {
            s.world_mut().players.iter_mut().for_each(|p| (p.balance, p.shield) = (3, 1.0));
            // As slow as they like: it is settled in the first tick, whatever comes after.
            let late = (s.world().tick / 7 % 13) as u8;
            s.set_late(players as usize - 1, late);
            let inputs: Vec<PlayerInput> = bots.iter_mut().map(|b| b.input(s.world())).collect();
            s.step(&inputs);
            let (w, now) = (s.world(), s.world().tick);
            let who = format!("{place:?} with {players}, tick {now}");
            let attack_of = |p: &Piece| match p.mind {
                Mind::WindUp { attack, .. } | Mind::Strike { attack, .. } => Some(attack),
                _ => None,
            };
            let of = |f: fn(AttackKind) -> bool| w.pieces.iter().filter(|p| attack_of(p).is_some_and(f)).map(|p| p.id).collect::<Vec<_>>();
            assert_eq!(w.ways.iter().map(|w| w.piece).collect::<Vec<_>>(), of(runs), "{who}");
            // Those of what a Lobber throws belong to the arm: see `lobber.rs`.
            let thrown =
                |c: &&Circle| w.pieces.iter().any(|p| p.id == c.piece && matches!(p.mind, Mind::Held { .. } | Mind::Thrown { .. }));
            let slammed = w.circles.iter().filter(|c| !thrown(c)).map(|c| c.piece);
            assert_eq!(slammed.collect::<Vec<_>>(), of(|a| a == AttackKind::Slam), "{who}");
            let (mut now_on, mut now_stood) = (BTreeMap::new(), BTreeMap::new());
            for way in &w.ways {
                let p = w.pieces.iter().find(|p| p.id == way.piece).unwrap();
                assert!((2..=5).contains(&way.count) && way.ticks > 0 && way.half > 0.3, "{who}: {way:?}");
                let turns = ram_of(p, w.ground()).is_some_and(|r| !r.stands);
                if let Some((old, turned_then)) = ways.get(&p.id) {
                    assert_eq!((old.from, old.half), (way.from, way.half), "{who}: {:?}", p.mind);
                    assert!(*turned_then || old == way, "{who}: {old:?} has become {way:?}");
                    turned += (old != way) as usize;
                } else {
                    assert!(matches!(p.mind, Mind::WindUp { t: 0.0, .. }), "{who}: first told in {:?}", p.mind);
                }
                if matches!(p.mind, Mind::WindUp { .. }) {
                    // Until its feet are planted it gives way as before. From then on nobody gets it any further from where its line begins: what it has been
                    // pushed until then it makes up for just before it strikes, and strikes from there, as is asked below.
                    let firm = Body::of(p, Arena::of(place)).is_none_or(|b| b.fixed);
                    let off = p.pos.distance(way.points[0]);
                    let (_, was) = stood.get(&p.id).copied().filter(|(from, _)| *from == way.from).unwrap_or((way.from, off));
                    if firm {
                        (planted, furthest) = (planted + 1, furthest.max(off));
                        aside += (off >= 0.01) as u32;
                    }
                    assert!(now < way.from && (!firm || off < was + 0.001), "{who}: from {was} to {off} m off {way:?} {p:?}");
                    now_stood.insert(p.id, (way.from, off));
                } else {
                    let off = p.pos.distance(along(way, now - way.from));
                    worst = worst.max(off);
                    assert!(off < 0.01, "{who}: {off} m beside {way:?} {p:?}");
                    if now == way.from {
                        let kind =
                            [AttackKind::Dash, AttackKind::LegCharge, AttackKind::Hop, AttackKind::Ram].map(|a| Some(a) == attack_of(p));
                        told[kind.iter().position(|k| *k).unwrap()] += 1;
                        bent += (way.count > 2) as usize;
                    }
                }
                now_on.insert(p.id, (*way, turns));
            }
            // One that is no longer there is over or has been broken off: at its end to the tick, if it got there.
            for (id, (old, _)) in ways.iter().filter(|w| !now_on.contains_key(w.0)) {
                if let Some(p) = w.pieces.iter().find(|p| p.id == *id && matches!(p.mind, Mind::Recover { .. })) {
                    if now >= old.from + old.ticks as u32 {
                        // A Rammer is still running in the last tick of it. From the tick in which a run is over others may push it about.
                        let (over, off) = (now - old.from - old.ticks as u32, p.pos.distance(along(old, u32::MAX)));
                        assert!(off < 0.2 && (over == 0 || over == 1 && p.kind == ZombieKind::Rammer), "{who}: {off} m, {old:?} {p:?}");
                    }
                }
            }
            (ways, stood) = (now_on, now_stood);
            for e in s.events() {
                match *e {
                    Event::Strike { piece, attack } if runs(attack) => assert_eq!(ways[&piece].0.from, now, "{who}"),
                    Event::Slammed { piece, pos } => {
                        let c = w.circles.iter().find(|c| c.piece == piece).unwrap_or_else(|| panic!("{who}: a slam nobody was told of"));
                        assert_eq!((c.lands, c.at, c.radius), (now, pos, 2.5), "{who}");
                        slams += 1;
                    }
                    _ => {}
                }
            }
            let now_down: BTreeMap<PieceId, Circle> = w.circles.iter().map(|c| (c.piece, *c)).collect();
            assert!(now_down.iter().all(|(id, c)| circles.get(id).is_none_or(|old| old == c)), "{who}: a circle has changed");
            circles = now_down;
        }
    }
    println!("{planted} ticks of winding up for a run with the feet planted, {aside} of them off the beginning of the line, {furthest:.3} m at the most");
    println!("dashes, charges, hops, runs: {told:?}, {bent} of them with bends; {slams} slams; {turned} ticks of turning; {worst:.4} m beside it at the most");
    assert!(told.iter().all(|&n| n > 20) && bent > 20 && slams > 3 && turned > 100, "{told:?} {bent} {slams} {turned}");
}

/// A way has five points at most: a run that would bounce a fourth time ends there.
#[test]
fn a_run_ends_at_the_fifth_point() {
    let mut rng = sev_sim::rng::Rng::new(5);
    let mut told = 0;
    for _ in 0..200_000 {
        let place = [Place::Fair, Place::Bath][rng.below(2)];
        let arena = Arena::of(place);
        let b = &arena.bounds;
        let from = vec2(rng.range(b.min.x, b.max.x), rng.range(b.min.y, b.max.y));
        let aim = rng.range(-3.1, 3.1);
        if !geom::is_free(arena, from, 0.4) {
            continue;
        }
        let path = charge_path(Ground::clear(arena), from, aim, 12.0, 0.35);
        if path.points().len() < 5 || path.length() > 11.0 {
            continue;
        }
        let mut s = quiet(place, vec2(0.0, 7.0));
        let i = common::put(&mut s, ZombieKind::Sprinter, Parts::LEGS, from);
        let p = &mut s.world_mut().pieces[i];
        (p.aim, p.yaw, p.timer, p.timer2) = (aim, aim, from.x, from.y);
        p.mind = Mind::WindUp { attack: AttackKind::LegCharge, t: 0.0, total: 0.05 };
        let mut ran = 0;
        for _ in 0..100 {
            s.world_mut().players[0].shield = 1.0;
            s.step(&[]);
            match s.world().pieces[i].mind {
                Mind::Strike { .. } => {
                    ran += 1;
                    let way = s.world().ways[0];
                    assert_eq!((way.count, way.ticks as f32), (5, (path.length() * 6.0).round().max(1.0)));
                }
                Mind::Recover { .. } => break,
                _ => {}
            }
        }
        let end = s.world().pieces[i].pos;
        assert!(end.distance(path.points()[4]) < 0.01, "from {from} along {aim}: at {end}, not at {:?}", path.points());
        assert_eq!(ran, (path.length() * 6.0).round().max(1.0) as u32, "ticks of running {} m", path.length());
        told += 1;
        if told == 40 {
            break;
        }
    }
    assert!(told >= 10, "{told}");
}

/// Ticks from the first of the wind-up to the strike of whoever stands `dist` north of the first of these samurai, each of whom sees things so late.
fn wind_of(kind: ZombieKind, parts: Parts, dist: f32, people: &[(Vec2, u8)]) -> (AttackKind, u32) {
    let me = people[0].0;
    let mut s = Sim::new(RunConfig { seed: 4, players: people.len() as u8, scenario: Scenario::Quiet, ..RunConfig::default() });
    let i = common::put(&mut s, kind, parts, me - vec2(0.0, dist));
    s.world_mut().pieces[i].mind = Mind::Roam;
    for (k, (_, late)) in people.iter().enumerate() {
        s.set_late(k, *late);
    }
    let mut began = None;
    for _ in 0..5 * TICK_HZ {
        for (p, (at, _)) in s.world_mut().players.iter_mut().zip(people) {
            (p.pos, p.vel, p.balance, p.shield) = (*at, Vec2::ZERO, 3, 1.0);
        }
        s.step(&[]);
        let now = s.world().tick;
        for e in s.events() {
            match *e {
                Event::WindUp { attack, .. } => {
                    began = Some(now);
                    assert!(!runs(attack) || s.world().ways.len() == 1);
                }
                Event::Strike { attack, .. } => return (attack, now - began.unwrap()),
                _ => {}
            }
        }
        // From now on it changes nothing.
        if began == Some(now) {
            (0..people.len()).for_each(|k| s.set_late(k, 11));
        }
    }
    panic!("a {kind:?} {parts:?} never struck")
}

/// An attack winds up longer by as many ticks as those it can reach see it late: the latest of them, twelve at the most, settled in its first tick. Whoever
/// it cannot reach has no say in it, and with nobody late it is as ever.
#[test]
fn an_attack_waits_for_whoever_sees_it_late() {
    use ZombieKind::*;
    let me = vec2(0.0, 6.0);
    let torso = Parts::ALL.without(Parts::LEGS);
    let arm = Parts::ARM_L.with(Parts::PALM_L).with(Parts::FINGERS_L);
    // Who, from how far, what they do and for how many ticks, and where somebody stands whom it reaches as well and somebody it does not.
    let table = [
        (Shuffler, Parts::ALL, 1.2, AttackKind::Swat, 42, vec2(1.8, 5.0), vec2(4.5, 4.8)),
        (Shuffler, arm, 0.9, AttackKind::ArmSwing, 33, vec2(1.4, 5.4), vec2(4.0, 5.1)),
        (Shuffler, Parts::LEG_L, 0.9, AttackKind::Trip, 36, vec2(1.4, 5.4), vec2(4.0, 5.1)),
        (Sprinter, Parts::ALL, 6.0, AttackKind::Dash, 54, vec2(1.6, 6.5), vec2(6.5, 0.5)),
        (Sprinter, Parts::LEGS, 6.0, AttackKind::LegCharge, 54, vec2(1.0, 6.6), vec2(9.0, -4.0)),
        (Sprinter, Parts::LEG_L, 3.0, AttackKind::Hop, 60, vec2(0.9, 6.2), vec2(7.0, 1.0)),
        (Rammer, Parts::ALL, 6.0, AttackKind::Ram, 84, vec2(-7.0, -2.5), vec2(0.0, 14.5)),
        (Rammer, Parts::LEGS, 4.0, AttackKind::Ram, 60, vec2(1.6, 6.5), vec2(7.0, 2.0)),
        (Rammer, torso, 1.6, AttackKind::Slam, 72, vec2(3.2, 5.0), vec2(6.0, 4.4)),
    ];
    for (kind, parts, dist, attack, wind, near, far) in table {
        let took = |people: &[(Vec2, u8)]| {
            let (did, took) = wind_of(kind, parts, dist, people);
            assert_eq!(did, attack, "{kind:?} {parts:?}");
            took
        };
        let who = format!("{attack:?} of a {kind:?} {parts:?}");
        assert_eq!(took(&[(me, 0)]), wind, "{who}");
        assert_eq!(took(&[(me, 0), (near, 0), (far, 0)]), wind, "{who}");
        assert_eq!(took(&[(me, 7)]), wind + 7, "{who}");
        assert_eq!(took(&[(me, 200)]), wind + 12, "{who}: twelve at the most");
        assert_eq!(took(&[(me, 0), (near, 9), (far, 0)]), wind + 9, "{who}: a friend it reaches");
        assert_eq!(took(&[(me, 5), (near, 3), (far, 12)]), wind + 5, "{who}: a friend it does not reach");
        assert_eq!(took(&[(me, 2), (near, 8), (far, 11)]), wind + 8, "{who}: the latest it reaches");
    }
}

/// A Rammer turns for 0.9 s whoever sees it late: only the time in which its line stands grows.
#[test]
fn a_late_rammer_turns_no_longer() {
    for late in [0, 6, 12] {
        let me = vec2(0.0, 6.0);
        let mut s = quiet(Place::Fair, me);
        let i = common::put(&mut s, ZombieKind::Rammer, Parts::ALL, vec2(0.0, 0.0));
        s.world_mut().pieces[i].mind = Mind::Roam;
        s.set_late(0, late);
        let (mut turns, mut stands) = (0, 0);
        for t in 0..200 {
            let p = &mut s.world_mut().players[0];
            (p.pos, p.shield) = (me + vec2((t as f32 * 0.1).sin(), 0.0), 1.0);
            s.step(&[]);
            let p = &s.world().pieces[i];
            if matches!(p.mind, Mind::WindUp { .. }) {
                let stood = ram_of(p, s.world().ground()).unwrap().stands;
                (turns, stands) = (turns + !stood as u32, stands + stood as u32);
            } else if turns > 0 {
                break;
            }
        }
        assert_eq!((turns, stands), (54, 30 + late as u32), "{late} ticks late");
    }
}
