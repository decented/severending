//! Cutting and mending: every rule that has a number, with the number written out, in the real game.

mod common;
use common::{act, all_there, fair, free, freeze, in_pieces, put, spot, still, strike};
use glam::{vec2, Vec2};
use sev_sim::cut::shape_of;
use sev_sim::rng::Rng;
use sev_sim::*;

const HAND_L: Parts = Parts::PALM_L.with(Parts::FINGERS_L);
const HAND_R: Parts = Parts::PALM_R.with(Parts::FINGERS_R);
const LEVEL: [Action; 4] =
    [Action::Slash(Swing::Left), Action::Slash(Swing::Right), Action::Spin { clockwise: true }, Action::Spin { clockwise: false }];
const UP: [Action; 2] = [Action::Slash(Swing::UpLeft), Action::Slash(Swing::UpRight)];
const DOWN: [Action; 2] = [Action::Slash(Swing::DownLeft), Action::Slash(Swing::DownRight)];

/// The samurai at `me` with nobody about yet, and these parts of a zombie of this kind in front of them, held still.
fn scene(kind: ZombieKind, parts: Parts, me: Vec2, at: Vec2) -> Sim {
    let mut s = Sim::new(RunConfig { seed: 7, scenario: Scenario::Run, ..RunConfig::default() });
    s.world_mut().players[0].pos = me;
    put(&mut s, kind, parts, at);
    s
}

/// Whether a samurai gets from here to there in a straight line, without a jump.
fn walkable(from: Vec2, to: Vec2) -> bool {
    let rail = |at: Vec2| Arena::fair().barriers.iter().any(|b| at.distance(at.clamp(b.min, b.max)) < 0.4);
    (1..=60).map(|k| from.lerp(to, k as f32 / 60.0)).all(|at| free(fair(0), at, 0.36) && !rail(at))
}

/// Twenty thousand ways from anywhere to anywhere: none ends early but at its fifth point, none leads through anything hard, and at every bounce there is
/// something hard that sends it back as light goes off a mirror.
#[test]
fn a_crooked_way_goes_off_everything_hard_like_light() {
    let mut rng = Rng::new(1);
    let (mut bounces, mut early) = ([0usize; 4], 0);
    for n in 0..20_000 {
        let ground = fair(if n % 2 == 0 { 0 } else { (rng.below(16)) as u8 });
        let (r, length) = if n % 3 == 0 { (0.25, 5.0) } else { (0.35, 12.0) };
        let (from, aim) = (spot(&mut rng, ground, r), rng.range(-3.2, 3.2));
        let path = charge_path(ground, from, aim, length, r);
        let points = path.points();
        assert_eq!(points[0], from);
        let short = length - path.length();
        assert!(
            short.abs() < 1e-3 || short > 0.0 && points.len() == 5,
            "{} m from {from} along {aim}, stalls {}",
            path.length(),
            ground.fallen
        );
        early += (short > 1e-3) as usize;
        bounces[points.len() - 2] += 1;
        for k in 0..=(path.length() / 0.05) as usize {
            let (at, _) = path.at(k as f32 * 0.05);
            assert!(free(ground, at, r - 0.005), "in a wall at {at}, from {from} along {aim}, stalls {}", ground.fallen);
        }
        for w in points.windows(3) {
            let (before, after) = ((w[1] - w[0]).normalize(), (w[2] - w[1]).normalize());
            let turn = after - before;
            // Hardly touched: rounding decides which way it faces.
            if turn.length() < 0.05 || w[1].distance(w[0]) < 0.01 || w[2].distance(w[1]) < 0.01 {
                continue;
            }
            let n = turn.normalize();
            assert!(!free(ground, w[1] - n * 0.02, r), "nothing hard at {}, from {from} along {aim}", w[1]);
            assert!(before.dot(n) < 0.0 && (before.dot(n) + after.dot(n)).abs() < 0.01, "{before} and {after} at {}", w[1]);
        }
    }
    println!("ways with 0, 1, 2 and 3 bounces: {bounces:?}, {early} end at the fifth point before they are used up");
    assert!(bounces.iter().all(|&n| n > 100) && early < 400, "{bounces:?}, {early}");
}

/// Whoever lies exactly against the fence, in a rounded corner or along a straight side, and aims along it or a hair into it, meets the corner and
/// stays inside, however the last digit is rounded.
#[test]
fn no_way_through_the_fence_at_its_rounded_corners() {
    for place in [Place::Fair, Place::Bath] {
        no_way_through(Arena::of(place));
    }
    let arena = Arena::fair();
    let b = &arena.bounds;
    let round = b.corner_radius;
    let out = |p: Vec2, r: f32| {
        let q = ((p - (b.min + b.max) * 0.5).abs() - (b.max - b.min) * 0.5 + Vec2::splat(round)).max(Vec2::ZERO);
        q.length() - (round - r)
    };
    // Three pairs that found the seam between a corner and the side beside it, where each left the other to meet them.
    for (from, aim) in
        [(vec2(23.635754, 12.363703), 3.0437324), (vec2(23.364342, 13.604686), 2.774593), (vec2(-22.07676, -15.486552), -0.8212528)]
    {
        let path = charge_path(Ground::clear(arena), from, aim, 12.0, 0.35);
        let deep = path.points().iter().map(|&p| out(p, 0.35)).fold(0.0f32, f32::max);
        assert!(deep <= 0.05, "{deep} m through the fence from {from} along {aim}");
    }
}

fn no_way_through(arena: &'static Arena) {
    let b = &arena.bounds;
    let round = b.corner_radius;
    // How far outside the fence a body of radius `r` at `p` is.
    let out = |p: Vec2, r: f32| {
        let q = ((p - (b.min + b.max) * 0.5).abs() - (b.max - b.min) * 0.5 + Vec2::splat(round)).max(Vec2::ZERO);
        q.length() - (round - r)
    };
    let mut rng = Rng::new(31);
    // A single leg's hop and a pair's charge.
    for (r, length) in [(0.25, 5.0), (0.35, 12.0)] {
        let (mut bad, mut worst) = (0, 0.0f32);
        for n in 0..40_000 {
            let corner = vec2(if n & 1 == 0 { -1.0 } else { 1.0 }, if n & 2 == 0 { -1.0 } else { 1.0 });
            let centre = corner * (b.max - Vec2::splat(round));
            // Most lie in the corner, some along one of its straight sides.
            let start = if n % 8 < 6 {
                let a = rng.range(0.0, std::f32::consts::FRAC_PI_2);
                centre + corner * vec2(a.cos(), a.sin()) * round
            } else if n % 8 == 6 {
                vec2(rng.range(-10.0, 10.0), corner.y * 30.0)
            } else {
                vec2(corner.x * 30.0, rng.range(-8.0, 8.0))
            };
            let from = sev_sim::geom::collide(arena, start, r, false);
            let normal = if n % 8 < 6 {
                (from - centre).normalize()
            } else if n % 8 == 6 {
                vec2(0.0, corner.y)
            } else {
                vec2(corner.x, 0.0)
            };
            let along = if rng.below(2) == 0 { normal.perp() } else { -normal.perp() };
            let lean = if rng.below(4) == 0 { 0.0 } else { rng.range(-0.002, 0.002) };
            let aim = sev_sim::geom::yaw_of(along + normal * lean);
            let path = charge_path(Ground::clear(arena), from, aim, length, r);
            assert!(path.points().len() >= 2);
            let deep = path.points().iter().map(|&p| out(p, r)).fold(0.0f32, f32::max);
            bad += (deep > 0.05) as u32;
            worst = worst.max(deep);
        }
        assert_eq!(bad, 0, "radius {r}: through the fence, {worst} m at the deepest");
    }
}

/// By hand: straight at a wall and back, and off one at 45 degrees.
#[test]
fn a_wall_sends_it_back() {
    // The north side of the south-east shops is the pond; the bounds are at 24. From the middle of the drum bridge's east end.
    let path = charge_path(fair(0), vec2(21.0, 0.0), std::f32::consts::FRAC_PI_2, 12.0, 0.35);
    assert_eq!(path.points().len(), 3, "{:?}", path.points());
    assert!(path.points()[1].distance(vec2(23.65, 0.0)) < 1e-3 && path.points()[2].distance(vec2(14.3, 0.0)) < 1e-3);
    let path = charge_path(fair(0), vec2(21.0, 0.0), std::f32::consts::FRAC_PI_4, 4.0, 0.35);
    let turn = vec2(23.65, 2.65);
    let left = 4.0 - turn.distance(vec2(21.0, 0.0));
    let end = turn + vec2(-1.0, 1.0).normalize() * left;
    assert!(path.points()[1].distance(turn) < 1e-3 && path.points()[2].distance(end) < 1e-3, "{:?}", path.points());
    // Half way along it has turned round, and so has whoever runs there.
    let (at, yaw) = path.at(turn.distance(vec2(21.0, 0.0)) + left * 0.5);
    assert!(at.distance((turn + end) * 0.5) < 1e-3 && (yaw + std::f32::consts::FRAC_PI_4).abs() < 1e-3, "{at} {yaw}");
}

/// The whole table: what every blow makes of everything that can be lying about.
#[test]
fn what_a_blow_takes_apart() {
    use Parts as P;
    let (me, at) = (vec2(0.0, 2.0), vec2(0.0, 0.3));
    for kind in [ZombieKind::Shuffler, ZombieKind::Sprinter] {
        for action in LEVEL.into_iter().chain(UP).chain(DOWN) {
            let up = UP.contains(&action);
            for (parts, to) in [
                (P::LEGS, (!up).then_some([P::LEG_L, P::LEG_R])),
                (P::LEG_L, None),
                (P::LEG_R, None),
                (P::ARM_L.with(HAND_L), (!up).then_some([P::ARM_L, HAND_L])),
                (P::ARM_R.with(HAND_R), (!up).then_some([P::ARM_R, HAND_R])),
                (P::ARM_L, None),
                (HAND_L, None),
                (HAND_R, None),
            ] {
                let mut s = scene(kind, parts, me, at);
                let e = strike(&mut s, action);
                let pieces = &s.world().pieces;
                let now: Vec<Parts> = pieces.iter().map(|p| p.parts).collect();
                assert_eq!(now, to.map_or(vec![parts], |two| two.to_vec()), "{action:?} on {parts:?}: {e:?}");
                assert_eq!(matches!(e, Event::Cut { .. }), to.is_some(), "{e:?}");
                assert!(pieces.iter().all(|p| p.origin == pieces[0].id && p.kind == kind && p.shape == shape_of(p.parts)));
                // Up means up.
                assert!(to.is_some() || (pieces[0].vy > 5.0) == up, "{action:?} on {parts:?} rises at {}", pieces[0].vy);
            }
            // Whole ones and torsos exactly as in the other game.
            for parts in [P::ALL, P::ALL.without(P::LEGS), P::ALL.without(P::ARM_L.with(HAND_L)), P::HEAD_TORSO.with(P::ARM_R)] {
                let mut s = scene(kind, parts, me, at);
                let mut old = Sim::new(RunConfig { seed: 7, scenario: Scenario::Run, ..RunConfig::default() });
                old.world_mut().players[0].pos = me;
                put(&mut old, kind, parts, at);
                let (new, was) = (strike(&mut s, action), strike(&mut old, action));
                assert_eq!(matches!(new, Event::Cut { .. }), matches!(was, Event::Cut { .. }));
                if matches!(new, Event::Cut { .. }) {
                    assert_eq!(new, was);
                }
                let parts = |s: &Sim| s.world().pieces.iter().map(|p| (p.parts, p.shape)).collect::<Vec<_>>();
                assert_eq!(parts(&s), parts(&old));
            }
        }
    }
}

/// Struck again and again, whichever way, a zombie never comes to more than seven pieces.
#[test]
fn seven_pieces_at_most() {
    let mut rng = Rng::new(5);
    let mut most = 0;
    for _ in 0..40 {
        let mut s = scene(ZombieKind::Sprinter, Parts::ALL, vec2(0.0, 2.0), vec2(0.0, 0.3));
        let ours = s.world().pieces[0].id;
        for _ in 0..40 {
            // Whoever comes in meanwhile is not our business.
            let of_ours: Vec<usize> = (0..s.world().pieces.len()).filter(|&i| s.world().pieces[i].origin == ours).collect();
            let i = of_ours[rng.below(of_ours.len())];
            for k in 0..s.world().pieces.len() {
                freeze(&mut s, k);
                s.world_mut().pieces[k].pos = vec2(-20.0, 14.0);
            }
            let w = s.world_mut();
            w.players[0].pos = vec2(0.0, 2.0);
            (w.players[0].stance, w.players[0].balance) = (Stance::Free, 3);
            w.pieces[i].pos = vec2(0.0, 0.3);
            strike(&mut s, LEVEL.into_iter().chain(UP).chain(DOWN).nth(rng.below(8)).unwrap());
        }
        most = most.max(s.world().pieces.iter().filter(|p| p.origin == ours).count());
    }
    assert_eq!(most, 7);
}

/// The two legs land well to the left and right of the way the blow went, each on the side it was on, and there is room to run through.
#[test]
fn a_cut_pair_leaves_a_gap() {
    for kind in [ZombieKind::Shuffler, ZombieKind::Sprinter] {
        for yaw in [0.0, 0.7, 2.0, 3.1, -1.2] {
            for action in LEVEL.into_iter().chain(DOWN) {
                let (me, at) = (vec2(0.0, 2.0), vec2(0.3, 0.3));
                let mut s = scene(kind, Parts::LEGS, me, at);
                s.world_mut().pieces[0].yaw = yaw;
                strike(&mut s, action);
                common::run(&mut s, 30);
                let w = s.world();
                let ahead = (at - me).normalize();
                let side = |p: &Piece| (p.pos - me).perp_dot(ahead);
                let (l, r) = (&w.pieces[0], &w.pieces[1]);
                assert_eq!((l.parts, r.parts), (Parts::LEG_L, Parts::LEG_R));
                assert!(side(l) * side(r) < 0.0 && side(l).abs() > 1.0 && side(r).abs() > 1.0, "{action:?}: {} and {}", side(l), side(r));
                // A samurai is 0.7 m wide.
                assert!((side(l) - side(r)).abs() - 0.5 > 1.5, "{action:?}");
                // Neither has crossed over: the left one is still to the left of the right one, as the pair was looking.
                assert!((l.pos - r.pos).dot(geom::left(yaw)) >= -0.1, "{action:?} yaw {yaw}: {} and {}", l.pos, r.pos);
            }
        }
    }
}

/// Everything in reach that cannot be cut ends at least 5.5 m from where it was, and then does nothing for a second and a half: wherever at the
/// fair that is, and with ten of them in one blow.
#[test]
fn what_cannot_be_cut_is_knocked_clear() {
    let mut rng = Rng::new(9);
    let (mut cornered, mut all, mut near, mut least) = (0, 0, 0, f32::MAX);
    for n in 0..600 {
        let fallen = if n % 2 == 0 { 0 } else { rng.below(16) as u8 };
        let me = spot(&mut rng, fair(fallen), 0.35);
        let up = n % 3 == 0;
        let action = if up { UP[rng.below(2)] } else { LEVEL.into_iter().chain(DOWN).nth(rng.below(6)).unwrap() };
        let many = if n % 4 == 0 { 10 } else { 1 };
        let facing = rng.range(-3.1, 3.1);
        let mut s = Sim::new(RunConfig { seed: 7, scenario: Scenario::Run, ..RunConfig::default() });
        for (i, stall) in s.world_mut().stalls.iter_mut().enumerate() {
            *stall = if fallen & 1 << i != 0 { Stall::Down { left: 100.0 } } else { Stall::Up { rest: 100.0 } };
        }
        let w = s.world_mut();
        (w.players[0].pos, w.players[0].yaw) = (me, facing);
        let mut from = Vec::new();
        for _ in 0..200 {
            if from.len() == many {
                break;
            }
            let parts = [HAND_L, HAND_R, Parts::LEG_L, Parts::LEG_R, Parts::ARM_L][rng.below(5)];
            let parts = if up && rng.below(3) == 0 { Parts::LEGS } else { parts };
            let at = me + geom::dir(facing + rng.range(-0.7, 0.7)) * rng.range(0.8, 1.7);
            if free(fair(fallen), at, 0.36) {
                put(&mut s, ZombieKind::Shuffler, parts, at);
                from.push(at);
            }
        }
        if from.is_empty() {
            continue;
        }
        let num = s.world().players[0].last_action_num + 1;
        s.step(&[act(action, num)]);
        // When each was struck, where, and when it came to the ground.
        let mut struck: Vec<Option<(u32, Vec2)>> = vec![None; from.len()];
        let mut landed: Vec<Option<u32>> = vec![None; from.len()];
        for _ in 0..200 {
            let was: Vec<Vec2> = s.world().pieces.iter().map(|p| p.pos).collect();
            s.step(&[]);
            let tick = s.world().tick;
            for e in s.events() {
                if let Event::Bat { piece, .. } = e {
                    let i = s.world().pieces.iter().position(|p| p.id == *piece).unwrap();
                    struck[i] = Some((tick, was[i]));
                }
            }
            for (i, p) in s.world().pieces.iter().take(from.len()).enumerate() {
                let Some((when, at)) = struck[i] else { continue };
                if tick > when && p.y <= 0.0 && landed[i].is_none() {
                    landed[i] = Some(tick);
                }
                let since = landed[i].map_or(0, |l| tick - l);
                if since < 90 {
                    assert!(matches!(p.mind, Mind::Tumble { .. }), "up again after {since} ticks: {p:?}");
                }
                if since == 90 {
                    let gone = p.pos.distance(at);
                    assert!(
                        gone >= 5.5,
                        "{action:?} from {me}, stalls {fallen}, {many} at once: {:?} only {gone} m, {at} to {}",
                        p.shape,
                        p.pos
                    );
                    least = least.min(gone);
                    assert!(p.pos.distance(me) >= 5.0, "{action:?} from {me}: {:?} at {}", p.shape, p.pos);
                    (all, near) = (all + 1, near + (p.pos.distance(me) < 5.5) as usize);
                }
            }
        }
        // One or two of ten may have been jostled out of reach before the blade came round.
        assert!(struck.iter().filter(|s| s.is_some()).count() * 3 >= from.len() * 2, "{struck:?}");
        assert!(struck.iter().zip(&landed).all(|(s, l)| s.is_some() == l.is_some()), "{struck:?} {landed:?}");
        cornered += (geom::is_free(Arena::fair(), me, 1.5) as usize) ^ 1;
    }
    println!("{all} knocked away, {least:.2} m at the least, {near} of them to within 5.5 m of the samurai; {cornered} blows with a wall within 1.5 m");
    assert!(cornered > 100 && near * 100 < all, "{cornered}, {near} of {all}");
}

/// A pair of Sprinter's legs or a single one, somewhere at the fair, with the samurai in sight and as far off as `dist`.
fn legs_at(rng: &mut Rng, one: bool, fallen: u8, dist: (f32, f32)) -> Option<(Sim, usize)> {
    let ground = fair(fallen);
    let me = spot(rng, ground, 0.5);
    let at = me + geom::dir(rng.range(-3.1, 3.1)) * rng.range(dist.0, dist.1);
    let between = (0..=20).all(|k| free(ground, me.lerp(at, k as f32 / 20.0), 0.5));
    if !between {
        return None;
    }
    let mut s = Sim::new(RunConfig { seed: rng.below(1 << 30) as u64, scenario: Scenario::Run, ..RunConfig::default() });
    for (i, stall) in s.world_mut().stalls.iter_mut().enumerate() {
        *stall = if fallen & 1 << i != 0 { Stall::Down { left: 100.0 } } else { Stall::Up { rest: 100.0 } };
    }
    s.world_mut().players[0].pos = me;
    let parts = if one { [Parts::LEG_L, Parts::LEG_R][rng.below(2)] } else { Parts::LEGS };
    let i = put(&mut s, ZombieKind::Sprinter, parts, at);
    s.world_mut().pieces[i].mind = Mind::Roam;
    Some((s, i))
}

/// Runs until this piece winds up a crooked one, and gives the line on the floor. `None` if it does not within a second.
fn until_shown(s: &mut Sim, i: usize) -> Option<ChargePath> {
    for _ in 0..60 {
        s.step(&[]);
        if let Some(c) = charge_of(&s.world().pieces[i], s.world().ground()) {
            return Some(c.path);
        }
    }
    None
}

/// The line on the floor from the first moment of the wind-up is the way that is run, to 5 cm, after no bounce, one, two and three. Charges: 0.9 s,
/// then 12 m at 10 m/s, then 0.9 s. Leaps: 1.0 s, then 5 m at 9 m/s, then 2.0 s on the floor. Off by up to 22.5 degrees, evenly, and locked. One that has
/// bounced three times may end before that. All in equal steps, as many as it takes at that speed to the nearest one.
#[test]
fn the_way_shown_is_the_way_run() {
    let mut rng = Rng::new(21);
    let (mut off, mut runs) = ([0.0f32; 4], [[0usize; 4]; 2]);
    let mut quarters = [0usize; 4];
    for n in 0..4000 {
        let one = n % 2 == 0;
        let fallen = if n % 4 < 2 { 0 } else { rng.below(16) as u8 };
        let Some((mut s, i)) = legs_at(&mut rng, one, fallen, if one { (1.0, 4.8) } else { (1.8, 8.8) }) else { continue };
        let Some(path) = until_shown(&mut s, i) else { continue };
        let began = s.world().tick;
        let (id, from) = (s.world().pieces[i].id, s.world().pieces[i].pos);
        let to = s.world().players[0].pos - from;
        let turned = geom::wrap(s.world().pieces[i].aim - geom::yaw_of(to)).to_degrees();
        assert!(turned.abs() <= 22.51, "{turned}");
        quarters[(((turned + 22.5) / 11.25) as usize).min(3)] += 1;
        let (wind, speed, long, lies) = if one { (1.0, 9.0, 5.0, 2.0) } else { (0.9, 10.0, 12.0, 0.9) };
        let short = long - path.length();
        assert!((short.abs() < 1e-3 || short > 0.0 && path.points().len() == 5) && path.points()[0].distance(from) < 0.02);
        let steps = (path.length() / speed * 60.0).round().max(1.0);
        let (mut ran, mut rested) = (0u32, 0u32);
        for _ in 0..300 {
            // They are off at once: nothing of that changes the line.
            s.world_mut().players[0].pos = vec2(0.0, 12.0);
            s.world_mut().players[0].balance = 3;
            s.step(&[]);
            let (tick, p) = (s.world().tick, &s.world().pieces[i]);
            assert_eq!(p.id, id);
            match p.mind {
                Mind::WindUp { .. } => assert!(p.pos.distance(from) < 0.02),
                Mind::Strike { attack, .. } => {
                    if ran == 0 {
                        assert_eq!(attack, if one { AttackKind::Hop } else { AttackKind::LegCharge });
                        assert!(((tick - began) as f32 / 60.0 - wind).abs() < 0.025, "{}", tick - began);
                    }
                    let gone = path.length() * ran as f32 / steps;
                    ran += 1;
                    let shown = charge_of(p, s.world().ground()).expect("no line under a crooked run");
                    assert_eq!(shown.path, path, "the line has moved");
                    assert!((shown.gone - gone).abs() < 1e-3, "{} m along at {gone}", shown.gone);
                    let k = path.points().windows(2).scan(0.0, |sum, w| {
                        *sum += w[0].distance(w[1]);
                        Some(*sum)
                    });
                    let k = k.filter(|&sum| sum < gone).count().min(3);
                    let (at, yaw) = path.at(gone);
                    off[k] = off[k].max(p.pos.distance(at));
                    assert!(p.pos.distance(at) < 0.05, "{} off the line after {k} bounces", p.pos.distance(at));
                    assert!(geom::wrap(p.yaw - yaw).abs() < 0.01 || (gone - 0.2..gone + 0.2).contains(&path.points()[1].distance(from)));
                }
                Mind::Recover { .. } => {
                    // Others may push it about once it lies there.
                    assert!(rested > 0 || p.pos.distance(*path.points().last().unwrap()) < 0.13);
                    rested += 1;
                }
                _ => break,
            }
        }
        assert!(ran as f32 == steps && (rested as f32 / 60.0 - lies).abs() < 0.025, "{ran} {rested}");
        runs[one as usize][(path.points().len() - 2).min(3)] += 1;
    }
    println!("charges and leaps with 0, 1, 2, 3 bounces: {runs:?}; off the line at most {off:?}; headings by quarters {quarters:?}");
    assert!(runs[0].iter().all(|&n| n > 15) && runs[1][..2].iter().all(|&n| n > 20), "{runs:?}");
    let all = quarters.iter().sum::<usize>();
    assert!(quarters.iter().all(|&n| n * 100 > all * 20 && n * 100 < all * 30), "{quarters:?}");
}

/// Whoever steps 1.5 m aside from the line, in the 0.9 s that there are at least, is hurt by nothing but what a wall sends back.
#[test]
fn a_step_aside_is_enough() {
    let mut rng = Rng::new(22);
    let (mut told, mut hit, mut after) = ([0usize; 2], [0usize; 2], Vec::new());
    let mut unmoved = [0usize; 2];
    for n in 0..6000 {
        let one = n % 2 == 0;
        let dice = Rng::new(rng.next_u64());
        for moves in [true, false] {
            let Some((mut s, i)) = legs_at(&mut dice.clone(), one, 0, if one { (1.0, 4.8) } else { (1.8, 8.8) }) else { break };
            let Some(path) = until_shown(&mut s, i) else { break };
            let (began, id) = (s.world().tick, s.world().pieces[i].id);
            let me = s.world().players[0].pos;
            let first = (path.points()[1] - path.points()[0]).normalize_or_zero();
            // Away from the line; if there is no room there, to the other side of it.
            let side = if (me - path.points()[0]).dot(vec2(-first.y, first.x)) >= 0.0 { 1.0 } else { -1.0 };
            let aside = vec2(-first.y, first.x) * side;
            let mut goal = me + aside * 1.5;
            if !walkable(me, goal) {
                let foot = path.points()[0] + first * (me - path.points()[0]).dot(first);
                goal = foot - aside * 1.5;
                if !walkable(me, goal) {
                    break;
                }
            }
            if moves {
                told[one as usize] += 1;
            }
            let (mut gone, mut bounce) = (false, None);
            while s.world().tick < began + 240 {
                let to = goal - s.world().players[0].pos;
                gone |= to.length() < 0.1 || !moves;
                let mv = if gone { Vec2::ZERO } else { to.normalize() };
                s.step(&[PlayerInput { mv, action: None, action_num: 0 }]);
                let (tick, p) = (s.world().tick, &s.world().pieces[i]);
                let Some(c) = charge_of(p, s.world().ground()) else { break };
                if bounce.is_none() && c.gone > path.points()[0].distance(path.points()[1]) {
                    bounce = Some(tick);
                }
                if s.events().iter().any(|e| matches!(e, Event::Hurt { piece, .. } | Event::Tripped { piece, .. } if *piece == id)) {
                    let since = (tick - began) as f32 / 60.0;
                    assert!(since >= 0.9, "hurt {since} s after the line showed");
                    if !moves {
                        unmoved[one as usize] += 1;
                        break;
                    }
                    let bounce = bounce.unwrap_or_else(|| panic!("hurt though 1.5 m aside, and by no bounce: {me} to {goal}, {path:?}"));
                    hit[one as usize] += 1;
                    after.push((tick - bounce) as f32 / 60.0);
                    break;
                }
            }
        }
    }
    after.sort_by(f32::total_cmp);
    println!("{told:?} charges and leaps: {unmoved:?} hit whoever stays, {hit:?} whoever steps aside, all after a bounce;");
    println!(
        "then {:.2} s after it at the soonest, {:.2} in the middle, {:.2} at the latest",
        after[0],
        after[after.len() / 2],
        after[after.len() - 1]
    );
    assert!(told[0] > 1000 && told[1] > 1000, "{told:?}");
    assert!(unmoved[0] * 100 > told[0] * 15, "it is no danger at all: {unmoved:?}");
}

/// It hurts whom the body touches, once a charge, also after a bounce; and nobody by the line alone.
#[test]
fn the_body_hurts_and_not_the_line() {
    let mut rng = Rng::new(23);
    let (mut before, mut later) = (0, 0);
    for n in 0..1500 {
        let dice = Rng::new(rng.next_u64());
        for beside in [0.0, 0.75] {
            let Some((mut s, i)) = legs_at(&mut dice.clone(), n % 2 == 0, 0, (2.0, 4.8)) else { break };
            let Some(path) = until_shown(&mut s, i) else { break };
            let id = s.world().pieces[i].id;
            // On the way, or just beside it, at any point of it.
            let gone = rng.range(1.0, path.length() - 0.5);
            let (at, yaw) = path.at(gone);
            let at = at + geom::left(yaw) * beside;
            let near = (0..=(path.length() * 20.0) as usize).map(|k| path.at(k as f32 / 20.0).0.distance(at)).fold(f32::MAX, f32::min);
            if !free(fair(0), at, 0.36) || beside > 0.0 && near < 0.72 {
                continue;
            }
            let (mut hurt, mut moved) = (0, false);
            loop {
                let me = &mut s.world_mut().players[0];
                (me.pos, me.vel, me.balance, me.stance, me.shield) = (at, Vec2::ZERO, 3, Stance::Free, 0.0);
                s.step(&[]);
                let (p, me) = (&s.world().pieces[i], s.world().players[0].pos);
                // There is a barrier on the spot: they stand beside it.
                moved |= hurt == 0 && me.distance(at) > 0.01;
                if s.events().iter().any(|e| matches!(e, Event::Hurt { piece, .. } | Event::Tripped { piece, .. } if *piece == id)) {
                    hurt += 1;
                    assert!(p.pos.distance(me) < 0.72, "hurt from {} m", p.pos.distance(me));
                }
                // Whoever is touched from the front is hit in that same tick, whichever way it runs after a bounce.
                let ahead = (me - p.pos).dot(geom::dir(p.yaw)) > 0.0;
                if matches!(p.mind, Mind::Strike { .. })
                    && ahead
                    && p.pos.distance(me) < cut::radius_of(p.shape) + tune::SAMURAI_RADIUS - 0.01
                {
                    assert!(
                        hurt > 0 || moved,
                        "touched and not hurt, {} m off, after {} of {path:?}",
                        p.pos.distance(me),
                        path.points().len() - 2
                    );
                }
                if charge_of(p, s.world().ground()).is_none() {
                    break;
                }
            }
            if moved {
                continue;
            }
            assert_eq!(hurt, (beside == 0.0) as i32, "{beside} m beside the way at {gone} m of {path:?}");
            if beside == 0.0 {
                *(if gone < path.points()[0].distance(path.points()[1]) { &mut before } else { &mut later }) += 1;
            }
        }
    }
    println!("{before} hit before a bounce, {later} after one");
    assert!(before > 100 && later > 50, "{before} {later}");
}

/// Never more than two crooked ones at once, and whoever has to wait walks on. Between two leaps of one leg there are at least 4 s.
#[test]
fn two_crooked_ones_at_once() {
    let mut s = Sim::new(RunConfig { seed: 3, scenario: Scenario::Run, ..RunConfig::default() });
    let me = vec2(0.0, 12.0);
    s.world_mut().players[0].pos = me;
    let mut rng = Rng::new(3);
    let mut ours = Vec::new();
    while ours.len() < 10 {
        let at = me + geom::dir(rng.range(-3.1, 3.1)) * rng.range(2.5, 4.5);
        if free(fair(0), at, 0.4) {
            let parts = [Parts::LEGS, Parts::LEG_L, Parts::LEG_R][ours.len() % 3];
            let i = put(&mut s, ZombieKind::Sprinter, parts, at);
            s.world_mut().pieces[i].mind = Mind::Roam;
            ours.push(s.world().pieces[i].id);
        }
    }
    // Late enough for four to attack at a time: only the two crooked ones are left to hold them.
    s.world_mut().score.ticks = 200 * 60;
    let (mut both, mut waited, mut walked) = (0, 0, 0);
    let mut last_leap: std::collections::BTreeMap<PieceId, u32> = Default::default();
    let mut leaps = 0;
    for _ in 0..60 * 60 {
        let p = &mut s.world_mut().players[0];
        (p.pos, p.balance) = (me, 3);
        s.step(&[]);
        let w = s.world();
        let crooked = w.pieces.iter().filter(|p| charge_of(p, w.ground()).is_some()).count();
        assert!(crooked <= 2, "{crooked} at once");
        both += (crooked == 2) as usize;
        if crooked == 2 {
            for p in w.pieces.iter().filter(|p| ours.contains(&p.id) && p.shape == Shape::Legs && matches!(p.mind, Mind::Roam)) {
                waited += 1;
                walked += (p.vel.length() > 0.5) as usize;
            }
        }
        for p in w.pieces.iter().filter(|p| p.shape == Shape::Leg) {
            if let Mind::Strike { attack: AttackKind::Hop, t, .. } = p.mind {
                if t == 0.0 {
                    leaps += 1;
                    if let Some(end) = last_leap.get(&p.id) {
                        assert!(w.tick - end >= 239, "only {} ticks between two leaps", w.tick - end);
                    }
                }
                last_leap.insert(p.id, w.tick);
            }
        }
    }
    println!("{both} ticks with two, {leaps} leaps; of {waited} waiting {walked} walked");
    assert!(both > 600 && leaps > 10 && walked * 10 > waited * 8, "{both} {leaps} {waited} {walked}");
}

/// A Shuffler's single leg: 1.0 m/s in hops, falls over every 4 to 6 s and lies 1.2 s, and trips whoever is within 1.0 m after 0.6 s. A
/// Sprinter's makes 1.2 m/s between its leaps.
#[test]
fn a_single_leg_hobbles() {
    for (kind, speed) in [(ZombieKind::Shuffler, 1.0), (ZombieKind::Sprinter, 1.2)] {
        let mut s = Sim::new(RunConfig { seed: 4, scenario: Scenario::Run, ..RunConfig::default() });
        let far = vec2(-20.0, 12.0);
        s.world_mut().players[0].pos = far;
        let i = put(&mut s, kind, Parts::LEG_L, vec2(20.0, 12.0));
        s.world_mut().pieces[i].mind = Mind::Roam;
        let (mut way, mut up, mut falls, mut lay) = (0.0, 0u32, Vec::new(), Vec::new());
        let mut was = s.world().pieces[i].pos;
        for _ in 0..25 * 60 {
            let p = &mut s.world_mut().players[0];
            (p.pos, p.balance) = (far, 3);
            s.step(&[]);
            let (tick, p) = (s.world().tick, &s.world().pieces[i]);
            match p.mind {
                Mind::Tripped { t: 0.0, .. } => {
                    falls.push(tick);
                    lay.push(0);
                }
                Mind::Tripped { .. } => *lay.last_mut().unwrap() += 1,
                _ => (way, up) = (way + p.pos.distance(was), up + 1),
            }
            was = p.pos;
        }
        let mean = way * 60.0 / up as f32;
        assert!((mean - speed).abs() < 0.12, "{kind:?} makes {mean} m/s");
        if kind == ZombieKind::Shuffler {
            assert!(falls.len() >= 4, "{falls:?}");
            for w in falls.windows(2) {
                assert!((239..=361).contains(&(w[1] - w[0])), "{falls:?}");
            }
            assert!(lay[..lay.len() - 1].iter().all(|n| (70..=73).contains(n)), "{lay:?}");
        } else {
            assert!(falls.is_empty());
        }
    }
    // Within a metre it winds up, and not further off.
    let me = vec2(0.0, 12.0);
    for (gap, near) in [(0.95, true), (1.6, false)] {
        let mut s = scene(ZombieKind::Shuffler, Parts::LEG_R, me, me + vec2(gap, 0.0));
        s.world_mut().pieces[0].mind = Mind::Roam;
        s.step(&[]);
        assert_eq!(matches!(s.world().pieces[0].mind, Mind::WindUp { attack: AttackKind::Trip, .. }), near, "at {gap} m");
        if near {
            let began = s.world().tick;
            for _ in 0..60 {
                s.step(&[]);
                if s.events().iter().any(|e| matches!(e, Event::Hurt { .. } | Event::Tripped { .. })) {
                    break;
                }
            }
            let after = (s.world().tick - began) as f32 / 60.0;
            assert!((0.59..0.8).contains(&after), "{after}");
            assert_eq!(attack_shape(AttackKind::Trip, ZombieKind::Shuffler).0, Band::Low);
        }
    }
}

/// A stall that comes down across the line, or goes up from it, takes the line away: whoever was to run it does not.
#[test]
fn a_stall_across_the_line_ends_it() {
    let (mut off, mut kept) = (0, 0);
    let mut rng = Rng::new(24);
    for n in 0..4000 {
        let (down, stall) = (n % 2 == 0, rng.below(Arena::fair().stalls.len()));
        let Some((mut s, i)) = legs_at(&mut rng, false, if down { 1 << stall } else { 0 }, (2.0, 8.8)) else { continue };
        let Some(path) = until_shown(&mut s, i) else { continue };
        common::run(&mut s, rng.below(110) as u32);
        let Some(charge) = charge_of(&s.world().pieces[i], s.world().ground()) else { continue };
        s.world_mut().stalls[stall] = if down { Stall::Up { rest: 100.0 } } else { Stall::Down { left: 100.0 } };
        let other = charge_path(s.world().ground(), path.points()[0], s.world().pieces[i].aim, 12.0, 0.35);
        s.step(&[]);
        let p = &s.world().pieces[i];
        let now = charge_of(p, s.world().ground());
        if other == path {
            assert!(charge.gone > 11.7 || now.is_some_and(|c| c.path == path));
            kept += 1;
        } else {
            assert!(now.is_none(), "it runs on another way than it showed");
            assert!(matches!(p.mind, Mind::Recover { .. }) == (charge.gone > 0.0));
            off += 1;
        }
    }
    println!("{off} broken off, {kept} went on");
    assert!(off > 20 && kept > 100, "{off} {kept}");
}

/// The scripted player reads the line, bends and all: standing on it or right beside it as it is shown, they are off it in time.
#[test]
fn the_scripted_player_reads_a_crooked_line() {
    let mut rng = Rng::new(41);
    let (mut told, mut hurt, mut unread) = ([0usize; 2], [0usize; 2], [0usize; 2]);
    for n in 0..3000 {
        let (one, seed) = (n % 2 == 0, rng.next_u64());
        for reads in [true, false] {
            let mut dice = Rng::new(seed);
            let Some((mut s, i)) = legs_at(&mut dice, one, 0, if one { (1.0, 4.8) } else { (1.8, 8.8) }) else { break };
            let Some(path) = until_shown(&mut s, i) else { break };
            // Before a bounce or after it.
            let (at, _) = path.at(dice.range(1.0, path.length()));
            if !free(fair(0), at, 0.36) {
                break;
            }
            let (began, id) = (s.world().tick, s.world().pieces[i].id);
            s.world_mut().players[0].pos = at;
            // One that never misses a wind-up.
            let mut bot = sev_sim::bot::Bot::new(0, seed, 1 << 40);
            told[one as usize] += reads as usize;
            while s.world().tick < began + 180 && charge_of(&s.world().pieces[i], s.world().ground()).is_some() {
                let input = if reads { bot.input(s.world()) } else { PlayerInput::default() };
                s.step(&[input]);
                if s.events().iter().any(|e| matches!(e, Event::Hurt { piece, .. } | Event::Tripped { piece, .. } if *piece == id)) {
                    (if reads { &mut hurt } else { &mut unread })[one as usize] += 1;
                    break;
                }
            }
        }
    }
    println!("{told:?} charges and leaps at the scripted player: {hurt:?} hit, {unread:?} if they stand still");
    for k in 0..2 {
        assert!(told[k] > 500 && unread[k] * 10 > told[k] * 9 && hurt[k] * 50 < told[k], "{told:?} {hurt:?} {unread:?}");
    }
}

/// Somebody whole of this kind with these parts, 0.8 to 1.15 m from the samurai, anywhere at the fair, in the tick in which it winds up. With
/// what it is about to do.
fn close_by(rng: &mut Rng, scenario: Scenario, kind: ZombieKind, parts: Parts) -> Option<(Sim, usize, AttackKind)> {
    let me = spot(rng, fair(0), 0.4);
    let at = me + geom::dir(rng.range(-3.1, 3.1)) * rng.range(0.8, 1.15);
    if !free(fair(0), at, 0.4) || !walkable(me, at) {
        return None;
    }
    let mut s = Sim::new(RunConfig { seed: rng.below(1 << 30) as u64, scenario, ..RunConfig::default() });
    s.world_mut().players[0].pos = me;
    let i = put(&mut s, kind, parts, at);
    assert_eq!(s.world().pieces[i].shape, Shape::Whole);
    s.world_mut().pieces[i].mind = Mind::Roam;
    for _ in 0..30 {
        s.step(&[]);
        if let Mind::WindUp { attack, .. } = s.world().pieces[i].mind {
            return Some((s, i, attack));
        }
    }
    None
}

const NO_ARMS: Parts = Parts::ALL.without(Parts::ARM_L).without(Parts::ARM_R).without(HAND_L).without(HAND_R);

/// A whole Shuffler with nothing left to swat with uses its head, 0.6 s after it shows. With one arm, or what is left of one, it swats as before.
/// The same everywhere.
#[test]
fn without_arms_nobody_swats() {
    let mut rng = Rng::new(61);
    let one = NO_ARMS.with(Parts::ARM_L).with(HAND_L);
    let (head, swat) = ((AttackKind::Headbutt, 0.6), (AttackKind::Swat, 0.7));
    for (scenario, parts, what) in [
        (Scenario::Run, Parts::ALL, swat),
        (Scenario::Night, one, swat),
        (Scenario::Run, NO_ARMS.with(Parts::ARM_R), swat),
        (Scenario::Run, NO_ARMS, head),
        (Scenario::Night, NO_ARMS, head),
        (Scenario::Quiet, NO_ARMS, head),
    ] {
        let mut seen = 0;
        for _ in 0..100 {
            let Some((s, i, attack)) = close_by(&mut rng, scenario, ZombieKind::Shuffler, parts) else { continue };
            let Mind::WindUp { total, .. } = s.world().pieces[i].mind else { unreachable!() };
            assert_eq!((attack, total), what, "{scenario:?} {parts:?}");
            seen += 1;
        }
        assert!(seen > 30, "{scenario:?} {parts:?}: only {seen}");
    }
    // A Sprinter needs no arms to dash.
    let dash = (0..20).find_map(|_| close_by(&mut rng, Scenario::Run, ZombieKind::Sprinter, NO_ARMS)).unwrap();
    assert_eq!(dash.2, AttackKind::Dash);
}

/// That blow is the whole body coming, with the samurai anywhere in the lane or beside it. Whoever stands on the paint and is touched is hurt, and
/// once. Nobody is hurt whom the body does not touch, or who is further than 0.2 m from the paint.
#[test]
fn a_whole_ones_head_hurts_whom_it_touches() {
    let mut rng = Rng::new(67);
    let (mut hits, mut spared, mut beside) = (0, 0, 0);
    for _ in 0..6000 {
        let Some((mut s, i, _)) = close_by(&mut rng, Scenario::Run, ZombieKind::Shuffler, NO_ARMS) else { continue };
        let (id, from, aim) = (s.world().pieces[i].id, s.world().pieces[i].pos, s.world().pieces[i].aim);
        let (mut along, mut side) = (rng.range(-0.3, 1.8), rng.range(-0.9, 0.9));
        let at = from + geom::dir(aim) * along + geom::left(aim) * side;
        if !free(fair(0), at, 0.36) {
            continue;
        }
        let (mut hurt, mut touched, mut moved) = (0, false, false);
        while let Mind::WindUp { .. } | Mind::Strike { .. } = s.world().pieces[i].mind {
            let me = &mut s.world_mut().players[0];
            (me.pos, me.vel, me.balance, me.stance, me.shield) = (at, Vec2::ZERO, 3, Stance::Free, 0.0);
            s.step(&[]);
            let (p, me) = (&s.world().pieces[i], s.world().players[0].pos);
            // There is a barrier on the spot: they stand beside it. The blow itself pushes them on as it comes.
            moved |= me.distance(at) > 0.01 && matches!(p.mind, Mind::WindUp { .. });
            let gap = p.pos.distance(me) - 0.4 - 0.35;
            if matches!(p.mind, Mind::Strike { .. }) {
                // Whoever stands in its way as it plants its feet pushes it off a little: the lane is where it strikes from.
                let to = at - vec2(p.timer, p.timer2);
                (along, side) = (to.dot(geom::dir(aim)), to.dot(geom::left(aim)));
            }
            touched |= matches!(p.mind, Mind::Strike { .. }) && gap < -0.01;
            if s.events().iter().any(|e| matches!(e, Event::Hurt { piece, .. } if *piece == id)) {
                hurt += 1;
                assert!(gap < 0.01, "hurt with {gap} m of air between, {along} along and {side} beside");
            }
        }
        if moved {
            continue;
        }
        let paint = (0.0..=1.4).contains(&along) && side.abs() <= 0.45;
        let near = |by: f32| (-by..=1.4 + by).contains(&along) && side.abs() <= 0.45 + by;
        assert!(hurt <= near(0.21) as i32, "hurt {hurt} times, {along} along and {side} beside");
        assert!(hurt == 1 || !(paint && touched), "touched on the paint and not hurt, {along} along and {side} beside");
        hits += hurt;
        spared += (!touched && near(0.19)) as i32;
        beside += !near(0.21) as i32;
    }
    println!("{hits} hurt, {spared} in the lane and not touched, {beside} beside it");
    assert!(hits > 500 && spared > 20 && beside > 200, "{hits} {spared} {beside}");
}

/// The scripted player reads that as it reads every other attack. Here it may jump and roll, but not strike.
#[test]
fn the_scripted_player_reads_a_headbutt() {
    let mut rng = Rng::new(71);
    let (mut told, mut hurt, mut unread) = (0, 0, 0);
    for _ in 0..2000 {
        let seed = rng.next_u64();
        for reads in [true, false] {
            let Some((mut s, i, attack)) = close_by(&mut Rng::new(seed), Scenario::Run, ZombieKind::Shuffler, NO_ARMS) else { break };
            assert_eq!(attack, AttackKind::Headbutt);
            let id = s.world().pieces[i].id;
            let mut bot = sev_sim::bot::Bot::new(0, seed, 1 << 40);
            told += reads as usize;
            while let Mind::WindUp { .. } | Mind::Strike { .. } = s.world().pieces[i].mind {
                let mut input = if reads { bot.input(s.world()) } else { PlayerInput::default() };
                input.action = input.action.filter(|a| matches!(a, Action::Jump | Action::Roll));
                s.step(&[input]);
                *(if reads { &mut hurt } else { &mut unread }) +=
                    s.events().iter().any(|e| matches!(e, Event::Hurt { piece, .. } if *piece == id)) as usize;
            }
        }
    }
    println!("{told} headbutts at the scripted player: {hurt} hit, {unread} if they stand still");
    assert!(told > 500 && unread * 10 > told * 9 && hurt * 50 < told, "{told} {hurt} {unread}");
}

/// Nobody near for so many seconds: the samurai stands far off, and whoever comes in meanwhile is not looked at. Returns the first join.
fn left_alone(s: &mut Sim, secs: u32, me: Vec2) -> Option<(u32, PieceId)> {
    for _ in 0..secs * 60 {
        let p = &mut s.world_mut().players[0];
        (p.pos, p.balance, p.shield, p.vel) = (me, 3, 1.0, Vec2::ZERO);
        s.step(&[]);
        if let Some(Event::Joined { piece }) = s.events().iter().find(|e| matches!(e, Event::Joined { .. })) {
            return Some((s.world().tick, *piece));
        }
    }
    None
}

/// What goes together, and what does not: legs only with their own kind, a left one with a right one, arms and hands with anybody.
#[test]
fn what_goes_together() {
    use Parts as P;
    use ZombieKind::{Shuffler, Sprinter};
    let torso = P::HEAD_TORSO.with(P::ARM_L).with(HAND_L);
    let (arm, bare) = (P::ARM_R.with(HAND_R), P::ARM_R);
    for (a, b, same, other) in [
        (P::LEG_L, P::LEG_R, true, false),
        (P::LEG_L, P::LEG_L, false, false),
        (P::LEG_R, P::LEG_R, false, false),
        (P::HEAD_TORSO, P::LEGS, true, false),
        (P::HEAD_TORSO, P::LEG_L, false, false),
        (torso, arm, true, true),
        (torso, bare, true, true),
        (bare, HAND_R, true, true),
        (bare, HAND_L, false, false),
        (P::ARM_L, HAND_R, false, false),
    ] {
        for kinds in [(Shuffler, Shuffler), (Sprinter, Sprinter), (Shuffler, Sprinter), (Sprinter, Shuffler)] {
            let mut s = Sim::new(RunConfig { seed: 7, scenario: Scenario::Run, ..RunConfig::default() });
            let far = vec2(-21.0, -13.0);
            s.world_mut().players[0].pos = far;
            // Two zombies, each whole but for the one part looked at, which lies loose. The rest stands so far off that nobody goes there.
            let mut loose = Vec::new();
            for (k, (kind, parts)) in [(kinds.0, a), (kinds.1, b)].into_iter().enumerate() {
                let at = vec2(20.0 + k as f32 * 0.6, 12.0);
                let groups = [P::HEAD_TORSO, P::ARM_L.with(HAND_L), P::ARM_R.with(HAND_R), P::LEG_L.with(P::LEG_R)];
                let rest = groups.map(|g| Parts(g.0 & !parts.singly().0).tidy()).into_iter().filter(|g| *g != Parts::default());
                let mut list = vec![(parts, at)];
                list.extend(rest.map(|g| (g, vec2(-4.0, -14.0 + k as f32 * 1.5))));
                let first = s.world().pieces.len();
                in_pieces(&mut s, kind, &list);
                loose.push(s.world().pieces[first].id);
                // Out of the way of all this, and never at leisure.
                (first + 1..s.world().pieces.len()).for_each(|i| still(&mut s, i));
            }
            all_there(&s);
            let joined = left_alone(&mut s, 12, far);
            let wanted = if kinds.0 == kinds.1 { same } else { other };
            assert_eq!(joined.is_some(), wanted, "{a:?} and {b:?}, {kinds:?}");
            if let Some((_, id)) = joined {
                let p = s.world().pieces.iter().find(|p| p.id == id).unwrap();
                assert!(loose.contains(&id) && p.parts == a.with(b).tidy() && p.shape == shape_of(a.with(b)), "{p:?}");
                assert_eq!(p.kind, kinds.0, "the body says what it is");
            }
            all_there(&s);
        }
    }
}

/// Only under the conditions there are today: nobody within 5 m, and not within 2 s of a blow. From then on it takes them seconds.
#[test]
fn a_pair_of_legs_comes_together_when_left_alone() {
    for kind in [ZombieKind::Shuffler, ZombieKind::Sprinter] {
        let at = vec2(20.0, 12.0);
        let legs = [(Parts::HEAD_TORSO, vec2(-4.0, -14.0)), (Parts::LEG_L, at), (Parts::LEG_R, at + vec2(1.0, 0.0))];
        let make = || {
            let mut s = Sim::new(RunConfig { seed: 7, scenario: Scenario::Run, ..RunConfig::default() });
            in_pieces(&mut s, kind, &legs);
            still(&mut s, 0);
            s
        };
        // Somebody 4 m off, whom they cannot trouble.
        assert_eq!(left_alone(&mut make(), 10, at + vec2(-4.0, 0.0)), None, "{kind:?}");
        assert!(left_alone(&mut make(), 10, vec2(-21.0, -13.0)).is_some(), "{kind:?}");
        // Cut in two by a blow, and then left alone at once.
        let mut s = scene(kind, Parts::LEGS, at + vec2(-1.7, 0.0), at);
        s.world_mut().players[0].yaw = std::f32::consts::FRAC_PI_2;
        let hit = strike(&mut s, Action::Slash(Swing::Left));
        assert!(matches!(hit, Event::Cut { seam: Seam::Hips, .. }));
        let when = s.world().tick;
        let (then, _) = left_alone(&mut s, 12, vec2(-21.0, -13.0)).expect("they never got together");
        assert!(then - when >= 120, "{} ticks after the blow", then - when);
        assert_eq!(s.world().pieces[0].parts, Parts::LEGS);
    }
}

/// On paper: whatever part of a stranger's it is, in however many pieces the body's own one lies about, both zombies stay whole. Tried by
/// playing: arms and hands of both kinds in every state, for a minute each, with nobody near.
#[test]
fn a_strangers_part_is_paid_for() {
    use Parts as P;
    let mut rng = Rng::new(31);
    let (mut joins, mut strange) = (0, 0);
    for seed in 0..60 {
        let mut s = Sim::new(RunConfig { seed, scenario: Scenario::Run, ..RunConfig::default() });
        for k in 0..6 {
            let kind = if k % 2 == 0 { ZombieKind::Shuffler } else { ZombieKind::Sprinter };
            // Torsos far apart from their own arms, hands on or off, legs in one or two.
            let mut at = || vec2(rng.range(13.0, 23.0), rng.range(11.0, 15.0));
            let mut pieces = vec![(P::HEAD_TORSO, at())];
            for (arm, hand) in [(P::ARM_L, HAND_L), (P::ARM_R, HAND_R)] {
                if (seed + k) % 3 == 0 {
                    pieces.push((arm.with(hand), at()));
                } else {
                    pieces.extend([(arm, at()), (hand, at())]);
                }
            }
            if (seed + k) % 2 == 0 {
                pieces.push((P::LEGS, at()));
            } else {
                pieces.extend([(P::LEG_L, at()), (P::LEG_R, at())]);
            }
            in_pieces(&mut s, kind, &pieces);
        }
        all_there(&s);
        while s.world().tick < 60 * 60 {
            let kinds: Vec<(PieceId, ZombieKind, Parts)> = s.world().pieces.iter().map(|p| (p.id, p.kind, p.parts)).collect();
            let Some((_, id)) = left_alone(&mut s, 60, vec2(-21.0, -13.0)) else { break };
            joins += 1;
            let gone: Vec<_> = kinds.iter().filter(|k| !s.world().pieces.iter().any(|p| p.id == k.0)).collect();
            let body = s.world().pieces.iter().find(|p| p.id == id).unwrap();
            // Two at once cannot be told apart.
            if let [part] = gone[..] {
                strange += (part.1 != body.kind) as usize;
                assert!(part.1 == body.kind || !part.2.singly().any(P::LEGS.singly()), "{part:?} on {body:?}");
            }
            all_there(&s);
        }
    }
    println!("{joins} joins, {strange} of them of two kinds");
    assert!(joins > 300 && strange > 50, "{joins} {strange}");
}

/// So many zombies, of which some stand and the others lie in two, all held still.
fn crowd(s: &mut Sim, standing: usize, lying: usize) {
    for k in 0..standing + lying {
        let at = vec2(-7.0 + (k % 8) as f32 * 1.6, -15.0 + (k / 8) as f32);
        let kind = if k % 2 == 0 { ZombieKind::Shuffler } else { ZombieKind::Sprinter };
        let first = s.world().pieces.len();
        if k < standing {
            put(s, kind, Parts::ALL, at);
        } else {
            in_pieces(s, kind, &[(Parts::ALL.without(Parts::LEGS), at), (Parts::LEGS, at)]);
        }
        (first..s.world().pieces.len()).for_each(|i| still(s, i));
    }
}

/// Who has come within so many seconds, with everybody else held still.
fn who_came(s: &mut Sim, secs: u32) -> Vec<ZombieKind> {
    let mut came = Vec::new();
    for _ in 0..secs * 60 {
        let p = &mut s.world_mut().players[0];
        (p.pos, p.balance, p.shield) = (vec2(0.0, 13.0), 3, 1.0);
        s.step(&[]);
        let new: Vec<PieceId> =
            s.events().iter().filter_map(|e| if let Event::Arrive { piece, .. } = e { Some(*piece) } else { None }).collect();
        for id in new {
            let i = s.world().pieces.iter().position(|p| p.id == id).unwrap();
            came.push(s.world().pieces[i].kind);
        }
        for i in 0..s.world().pieces.len() {
            still(s, i);
        }
    }
    came
}

/// At most 24 zombies, counted by their heads, and at most 12 on their feet: nothing else keeps anybody away.
#[test]
fn how_many_may_come() {
    let new = |seed| Sim::new(RunConfig { seed, scenario: Scenario::Run, ..RunConfig::default() });
    for (standing, lying, more) in [(0, 0, 12), (0, 14, 10), (3, 20, 1), (0, 23, 1), (0, 24, 0), (11, 5, 1), (12, 5, 0), (12, 0, 0)] {
        let mut s = new(1);
        crowd(&mut s, standing, lying);
        let came = who_came(&mut s, 240);
        assert_eq!(came.len(), more, "with {standing} standing and {lying} in pieces");
    }
    // Any number of loose parts of these 23 makes no difference.
    let mut s = new(1);
    for k in 0..23 {
        let at = vec2(-7.0 + (k % 8) as f32 * 1.6, -15.0 + (k / 8) as f32);
        in_pieces(
            &mut s,
            ZombieKind::Sprinter,
            &[
                (Parts::HEAD_TORSO.with(Parts::ARM_L).with(HAND_L).with(Parts::ARM_R).with(HAND_R), at),
                (Parts::LEG_L, at),
                (Parts::LEG_R, at),
            ],
        );
    }
    assert_eq!(s.world().pieces.len(), 69);
    (0..69).for_each(|i| still(&mut s, i));
    assert_eq!(who_came(&mut s, 60).len(), 1);
}

/// Two halves get up while fewer than twelve stand, however many zombies there are; with twelve up they do not.
#[test]
fn getting_up_hangs_on_the_twelve_alone() {
    for (standing, lying, gets_up) in [(11, 12, true), (0, 23, true), (12, 11, false)] {
        let mut s = Sim::new(RunConfig { seed: 1, scenario: Scenario::Run, ..RunConfig::default() });
        crowd(&mut s, standing, lying);
        let at = vec2(20.0, 12.0);
        let id = in_pieces(&mut s, ZombieKind::Shuffler, &[(Parts::ALL.without(Parts::LEGS), at), (Parts::LEGS, at + vec2(1.0, 0.0))]);
        let joined = left_alone(&mut s, 15, vec2(-21.0, -13.0));
        assert_eq!(joined.map(|j| j.1), gets_up.then_some(id), "with {standing} standing and {lying} in pieces");
    }
}

/// One Shuffler, then a Sprinter, then more, gently for two minutes; and about three Shufflers to two Sprinters. The Rammers and Lobbers have their own tests.
#[test]
fn who_comes_and_when() {
    let (mut shufflers, mut all, mut early) = (0, 0, 0);
    let runs = 40;
    for seed in 0..runs {
        let mut s = Sim::new(RunConfig { seed, scenario: Scenario::Run, ..RunConfig::default() });
        let mut came: Vec<(f32, ZombieKind)> = Vec::new();
        while s.world().tick < 240 * 60 {
            for kind in who_came(&mut s, 1) {
                came.push((s.world().tick as f32 / 60.0, kind));
            }
            // They are taken apart as they come, so that there is always room to stand.
            let standing: Vec<usize> = (0..s.world().pieces.len()).filter(|&i| s.world().pieces[i].shape == Shape::Whole).collect();
            for i in standing {
                let (kind, origin, at) = (s.world().pieces[i].kind, s.world().pieces[i].origin, s.world().pieces[i].pos);
                let p = &mut s.world_mut().pieces[i];
                (p.parts, p.shape) = (Parts::ALL.without(Parts::LEGS), Shape::Upper);
                let legs = put(&mut s, kind, Parts::LEGS, at);
                s.world_mut().pieces[legs].origin = origin;
            }
        }
        assert_eq!((came[0].1, came[1].1), (ZombieKind::Shuffler, ZombieKind::Sprinter));
        assert!(came[0].0 < 4.0 && came[1].0 > 8.0, "{came:?}");
        // Nobody is left standing for longer than a second: so the next one comes after 8 s at the latest.
        assert!(came.windows(2).all(|w| w[1].0 - w[0].0 <= 10.0), "{came:?}");
        early += came.iter().filter(|c| c.0 <= 120.0).count();
        shufflers += came.iter().filter(|c| c.1 == ZombieKind::Shuffler).count();
        all += came.iter().filter(|c| !matches!(c.1, ZombieKind::Rammer | ZombieKind::Lobber)).count();
        use ZombieKind::*;
        assert!(came.iter().all(|c| matches!(c.1, Shuffler | Sprinter | Rammer | Lobber)));
    }
    println!("{all} came in {runs} runs, {shufflers} of them Shufflers, {early} in the first two minutes");
    assert!((50..=70).contains(&(shufflers * 100 / all)), "{shufflers} of {all}");
    assert!((12..=20).contains(&(early / runs as usize)), "{early} in the first two minutes of {runs} runs");
}

/// Nobody waits for what has crumbled: such a zombie gets up without it, and may be given a stranger's, who then lacks it instead.
#[test]
fn what_has_crumbled_is_owed_by_nobody() {
    let mut s = Sim::new(RunConfig { seed: 1, scenario: Scenario::Run, ..RunConfig::default() });
    let me = vec2(-21.0, -13.0);
    s.world_mut().players[0].pos = me;
    let arm = Parts::ARM_L.with(HAND_L);
    // Far more arms than there may be, those above the limit and all: fourteen go at the first tick. The legs are held far off to begin with.
    let mut names = Vec::new();
    let spot = |k: usize| vec2(12.0 + (k % 6) as f32 * 1.7, 11.5 + (k / 6) as f32 * 2.0);
    for k in 0..20 {
        let at = spot(k);
        let kind = if k % 2 == 0 { ZombieKind::Shuffler } else { ZombieKind::Sprinter };
        let mut list = vec![(Parts::HEAD_TORSO, at), (Parts::LEGS, vec2(-6.0 + k as f32, -14.0))];
        if k % 2 == 0 {
            list.push((arm, at + vec2(0.0, 0.8)));
        } else {
            list.extend([(Parts::ARM_L, at + vec2(0.0, 0.8)), (HAND_L, at + vec2(-0.4, 0.4))]);
        }
        list.extend([(Parts::ARM_R, at + vec2(0.8, 0.0)), (HAND_R, at + vec2(0.4, 0.4))]);
        let first = s.world().pieces.len();
        names.push(in_pieces(&mut s, kind, &list));
        still(&mut s, first + 1);
    }
    s.step(&[]);
    let lost: Vec<PieceId> = names.iter().copied().filter(|&n| s.crumbled(n) != Parts::default()).collect();
    assert!(lost.len() >= 3, "{lost:?}");
    all_there(&s);
    let owed = |s: &Sim| names.iter().map(|&n| s.crumbled(n).singly().0.count_ones()).sum::<u32>();
    let all = owed(&s);
    let mut moved = false;
    for _ in 0..40 {
        left_alone(&mut s, 1, me);
        all_there(&s);
        moved |= names.iter().any(|&n| !lost.contains(&n) && s.crumbled(n) != Parts::default());
        assert!(owed(&s) >= all, "something has been made of nothing");
    }
    assert!(moved, "no note ever changed hands");
    // And now their legs.
    for i in 0..s.world().pieces.len() {
        let p = &s.world().pieces[i];
        if p.shape == Shape::Legs {
            let body = s.world().pieces.iter().find(|b| b.origin == p.origin && b.shape == Shape::Upper).map(|b| b.pos);
            let p = &mut s.world_mut().pieces[i];
            (p.pos, p.mind) = (body.unwrap_or(spot(0)) + vec2(0.7, 0.7), Mind::Roam);
        }
    }
    for _ in 0..40 {
        left_alone(&mut s, 1, me);
        all_there(&s);
    }
    let up = s.world().pieces.iter().filter(|p| p.shape == Shape::Whole && s.crumbled(p.origin) != Parts::default()).count();
    assert!(up >= 2, "only {up} got up of those who lack something");
    // Whoever lacks something and still lies there does so because twelve are up.
    let whole = s.world().pieces.iter().filter(|p| p.shape == Shape::Whole).count();
    let down = names.iter().filter(|&&n| s.crumbled(n) != Parts::default()).count() - up;
    assert!(down == 0 || whole == 12, "{down} still down with {whole} on their feet");
}

/// One player, at the fair, whatever is asked for; the run ends when they are down for good, as endless does alone.
#[test]
fn for_one_player_at_the_fair() {
    for players in 1..=4 {
        for place in [Place::Fair, Place::Bath] {
            let s = Sim::new(RunConfig { seed: 1, players, place, scenario: Scenario::Tryout, ..RunConfig::default() });
            assert_eq!((s.world().players.len(), s.world().place, s.config().players), (1, Place::Fair, 1));
        }
    }
    let mut s = Sim::new(RunConfig { seed: 1, scenario: Scenario::Run, ..RunConfig::default() });
    let mut hurts = 0;
    while s.world().over.is_none() && s.world().tick < 600 * 60 {
        s.step(&[]);
        hurts += s.events().iter().filter(|e| matches!(e, Event::Hurt { .. })).count();
    }
    assert!(matches!(s.world().over, Some(End::Fell(_))) && hurts >= 3, "{:?} after {hurts}", s.world().over);
}

/// A samurai who stands in a heap of twenty to fifty loose parts, and one whole zombie 8 to 9 m off: the parts give way, and it is there within
/// 10 s in 95 cases of a hundred, and never later than 20 s.
#[test]
fn whole_ones_wade_through_a_heap() {
    let mut rng = Rng::new(51);
    let (mut took, mut parts) = (Vec::new(), Vec::new());
    while took.len() < 200 {
        let me = spot(&mut rng, fair(0), 1.0);
        let from = me + geom::dir(rng.range(-3.1, 3.1)) * rng.range(8.0, 9.0);
        if !(0..=20).all(|k| free(fair(0), me.lerp(from, k as f32 / 20.0), 0.5)) {
            continue;
        }
        let mut s = Sim::new(RunConfig { seed: rng.below(1 << 30) as u64, scenario: Scenario::Run, ..RunConfig::default() });
        let kind = if took.len() % 2 == 0 { ZombieKind::Shuffler } else { ZombieKind::Sprinter };
        let whole = put(&mut s, kind, Parts::ALL, from);
        s.world_mut().pieces[whole].mind = Mind::Roam;
        let id = s.world().pieces[whole].id;
        let heap = 20 + rng.below(31);
        let mut near = 0;
        while near < heap {
            let at = me + geom::dir(rng.range(-3.1, 3.1)) * (rng.f32().sqrt() * 4.8);
            if free(fair(0), at, 0.4) {
                // No more small ones than the floor holds: the others are legs and torsos.
                let sort = [Parts::LEG_L, Parts::LEGS, Parts::HEAD_TORSO][if near < 20 { 0 } else { 1 + near % 2 }];
                let i = put(&mut s, ZombieKind::Shuffler, sort, at);
                s.world_mut().pieces[i].mind = Mind::Roam;
                near += 1;
            }
        }
        parts.push(heap);
        let began = s.world().tick;
        let secs = loop {
            let p = &mut s.world_mut().players[0];
            (p.pos, p.vel, p.balance, p.shield) = (me, Vec2::ZERO, 3, 1.0);
            s.step(&[]);
            let secs = (s.world().tick - began) as f32 / 60.0;
            let at = s.world().pieces.iter().find(|p| p.id == id).unwrap().pos;
            if at.distance(me) <= 1.5 || secs > 30.0 {
                break secs;
            }
        };
        took.push(secs);
    }
    took.sort_by(f32::total_cmp);
    let (median, most) = (took[100], took[199]);
    let late = took.iter().filter(|&&t| t > 10.0).count();
    println!("through a heap of 20 to 50: {median:.1} s in the middle, {most:.1} at the most, {late} of 200 later than 10 s");
    assert!(late <= 10 && most <= 20.0, "{late} later than 10 s, {most} at the most");
}

/// What a blow cannot cut is knocked clear of whoever struck, and does not come down within 3 m of another samurai as long as there is somewhere else.
#[test]
fn nothing_is_knocked_at_a_friend() {
    let mut rng = Rng::new(83);
    let (mut told, mut near) = (0, 0);
    while told < 300 {
        let me = spot(&mut rng, fair(0), 1.0);
        let friend = me + geom::dir(rng.range(-3.1, 3.1)) * rng.range(4.0, 9.0);
        if !free(fair(0), friend, 0.5) || !(0..24).all(|k| free(fair(0), me + geom::dir(k as f32 * 0.2618) * 4.0, 0.5)) {
            continue;
        }
        let mut s = Sim::new(RunConfig { seed: told, players: 2, scenario: Scenario::Run, ..RunConfig::default() });
        (s.world_mut().players[0].pos, s.world_mut().players[1].pos) = (me, friend);
        let yaw = rng.range(-3.1, 3.1);
        s.world_mut().players[0].yaw = yaw;
        let parts = [Parts::LEG_L, Parts::ARM_L, HAND_L, Parts::HEAD_TORSO][told as usize % 4];
        let i = put(&mut s, ZombieKind::Shuffler, parts, me + geom::dir(yaw) * 1.2);
        let id = s.world().pieces[i].id;
        let stroke = [Action::Slash(Swing::Left), Action::Slash(Swing::Right), Action::Spin { clockwise: true }][told as usize % 3];
        let Event::Bat { .. } = strike(&mut s, stroke) else { panic!("{parts:?} was cut") };
        for _ in 0..90 {
            for (p, at) in s.world_mut().players.iter_mut().zip([me, friend]) {
                (p.pos, p.vel, p.balance, p.shield) = (at, Vec2::ZERO, 3, 1.0);
            }
            s.step(&[]);
        }
        let at = s.world().pieces.iter().find(|p| p.id == id).unwrap().pos;
        assert!(at.distance(me) > 2.9, "{} m from whoever struck", at.distance(me));
        if at.distance(friend) < 2.9 {
            near += 1;
            println!("{parts:?} {stroke:?} from {me}: to {at}, {:.2} m from the friend at {friend}", at.distance(friend));
        }
        told += 1;
    }
    println!("{near} of {told} came down within 3 m of the friend");
    assert!(near <= 3, "{near} of {told}");
}

/// Whoever is whole gets a turn at each samurai by themselves, however many loose parts are at them: that one of its like is at a friend elsewhere does not
/// matter. With three and four there is a most for all together, and it holds for that as well.
#[test]
fn a_turn_is_kept_at_every_samurai() {
    for players in [2, 3, 4usize] {
        let mut waits = Vec::new();
        for seed in 0..12 {
            let at = &[vec2(-1.3, 13.4), vec2(20.5, 13.4), vec2(-20.5, 13.4), vec2(-1.3, -13.4)][..players];
            let mut s = Sim::new(RunConfig { seed, players: players as u8, scenario: Scenario::Run, ..RunConfig::default() });
            s.world_mut().score.ticks = 300 * 60;
            // One for good at the first, and one that would like to at every other.
            let busy = put(&mut s, ZombieKind::Shuffler, Parts::ALL, at[0] + vec2(0.0, 1.0));
            s.world_mut().pieces[busy].mind = Mind::WindUp { attack: AttackKind::Swat, t: 0.0, total: 1e9 };
            let mut ones = Vec::new();
            for (k, at) in at.iter().enumerate() {
                for n in 0..12 {
                    let i = put(&mut s, ZombieKind::Shuffler, Parts::ARM_L.with(HAND_L), *at + geom::dir(n as f32 * 0.52) * 0.9);
                    s.world_mut().pieces[i].mind = Mind::Roam;
                }
                if k > 0 {
                    let i = put(&mut s, ZombieKind::Shuffler, Parts::ALL, *at + vec2(1.2, 0.6));
                    s.world_mut().pieces[i].mind = Mind::Roam;
                    ones.push((s.world().pieces[i].id, None));
                }
            }
            for t in 0..30 * 60 {
                for (p, at) in s.world_mut().players.iter_mut().zip(at) {
                    (p.pos, p.vel, p.balance, p.shield) = (*at, Vec2::ZERO, 3, 1.0);
                }
                s.step(&[]);
                for (id, first) in &mut ones {
                    if first.is_none() && s.events().iter().any(|e| matches!(e, Event::WindUp { piece, .. } if piece == id)) {
                        *first = Some(t as f32 / 60.0);
                    }
                }
            }
            waits.extend(ones.iter().map(|o| o.1.unwrap_or(99.0)));
        }
        waits.sort_by(f32::total_cmp);
        println!("{players}: a turn after {:.1} s in the middle, {:.1} at the most", waits[waits.len() / 2], waits[waits.len() - 1]);
        assert!(waits[waits.len() - 1] < 6.0, "{players}: {waits:.1?}");
    }
}

/// Whoever is whole and walks up behind a loose leg going the same way passes it: it slips aside and gets no further than it hops by itself.
#[test]
fn nothing_is_pushed_along_in_front() {
    for kind in [ZombieKind::Shuffler, ZombieKind::Sprinter] {
        let far = vec2(-20.0, 12.0);
        let mut s = Sim::new(RunConfig { seed: 4, scenario: Scenario::Run, ..RunConfig::default() });
        let leg = put(&mut s, ZombieKind::Shuffler, Parts::LEG_L, vec2(14.0, 12.25));
        let whole = put(&mut s, kind, Parts::ALL, vec2(16.0, 12.25));
        let (leg, whole) = (s.world().pieces[leg].id, s.world().pieces[whole].id);
        s.world_mut().pieces.iter_mut().for_each(|p| p.mind = Mind::Roam);
        let at = |s: &Sim, id: PieceId| s.world().pieces.iter().find(|p| p.id == id).unwrap().pos;
        let mut touched = false;
        for _ in 0..12 * 60 {
            let p = &mut s.world_mut().players[0];
            (p.pos, p.balance) = (far, 3);
            s.step(&[]);
            touched |= at(&s, leg).distance(at(&s, whole)) < 0.7;
        }
        let (l, w) = (at(&s, leg), at(&s, whole));
        assert!(touched, "{kind:?} never came near");
        assert!(w.x < l.x - 1.0, "{kind:?} is not past: {w} and {l}");
        // It falls over twice in that time.
        assert!(14.0 - l.x < 11.5, "behind it {kind:?}, and it got as far as {l}");
    }
}
