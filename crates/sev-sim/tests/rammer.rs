//! The Rammer: every rule it has, with its numbers written out.

mod common;
use common::{act, all_there, fair, free, in_pieces, put, spot, still, strike};
use glam::{vec2, Vec2};
use sev_sim::bot::Bot;
use sev_sim::cut::radius_of;
use sev_sim::geom::yaw_of;
use sev_sim::rng::Rng;
use sev_sim::tune::KNOCK_WAYS;
use sev_sim::*;
use ZombieKind::{Rammer, Shuffler, Sprinter};

const HAND: Parts = Parts::PALM_L.with(Parts::FINGERS_L);
const HAND_R: Parts = Parts::PALM_R.with(Parts::FINGERS_R);
const ARM: Parts = Parts::ARM_L.with(HAND);
const ARM_R: Parts = Parts::ARM_R.with(HAND_R);
const TORSO: Parts = Parts::ALL.without(Parts::LEGS);
/// Down the middle of the square: eleven metres and more with nothing hard within 5 m to either side. A rail lies across it at 9.3 to 9.8.
const TOP: Vec2 = vec2(0.0, 15.0);
/// Out of everybody's way.
const FAR: Vec2 = vec2(-21.0, -13.0);

fn new(seed: u64, me: Vec2) -> Sim {
    let mut s = Sim::new(RunConfig { seed, scenario: Scenario::Run, ..RunConfig::default() });
    s.world_mut().players[0].pos = me;
    s
}

/// One more piece that is up and about. Returns its name.
fn awake(s: &mut Sim, kind: ZombieKind, parts: Parts, at: Vec2) -> PieceId {
    let i = put(s, kind, parts, at);
    let p = &mut s.world_mut().pieces[i];
    p.mind = Mind::Roam;
    p.id
}

/// One more that lies still. Returns its name.
fn lay(s: &mut Sim, kind: ZombieKind, parts: Parts, at: Vec2) -> PieceId {
    let i = put(s, kind, parts, at);
    still(s, i);
    s.world().pieces[i].id
}

fn find(s: &Sim, id: PieceId) -> &Piece {
    s.world().pieces.iter().find(|p| p.id == id).expect("it is gone")
}

/// Whoever has come in meanwhile takes no part in anything.
fn hush(s: &mut Sim, ours: &[PieceId]) {
    for p in s.world_mut().pieces.iter_mut().filter(|p| !ours.contains(&p.id)) {
        (p.mind, p.vel) = (Mind::Tripped { t: 0.0, total: 1e9 }, Vec2::ZERO);
    }
}

/// One tick with the samurai standing at `me`, whom nobody can hurt.
fn wait(s: &mut Sim, me: Vec2) {
    let p = &mut s.world_mut().players[0];
    (p.pos, p.vel, p.balance, p.shield) = (me, Vec2::ZERO, 3, 1.0);
    s.step(&[]);
}

fn winds_up(p: &Piece) -> Option<AttackKind> {
    match p.mind {
        Mind::WindUp { attack, .. } => Some(attack),
        _ => None,
    }
}

fn runs(p: &Piece) -> bool {
    matches!(p.mind, Mind::Strike { attack: AttackKind::Ram, .. })
}

fn hurts(s: &Sim) -> usize {
    s.events().iter().filter(|e| matches!(e, Event::Hurt { .. } | Event::Tripped { .. })).count()
}

/// A Rammer that has wound up at `from` for a samurai at `me` and is about to take its first step, with `others` lying about. All others are out of it.
fn about_to_run(parts: Parts, from: Vec2, me: Vec2, others: &[(ZombieKind, Parts, Vec2)]) -> (Sim, PieceId, Vec<PieceId>) {
    let mut s = new(7, me);
    let id = awake(&mut s, Rammer, parts, from);
    let laid: Vec<PieceId> = others.iter().map(|o| lay(&mut s, o.0, o.1, o.2)).collect();
    for _ in 0..90 {
        wait(&mut s, me);
        assert!(winds_up(find(&s, id)) == Some(AttackKind::Ram) || runs(find(&s, id)), "{:?}", find(&s, id).mind);
        if runs(find(&s, id)) {
            return (s, id, laid);
        }
    }
    panic!("it never runs");
}

/// Rule 1, 4 and 5: how fast each part of it gets about.
#[test]
fn it_is_slow() {
    // Metres in four seconds along the south road, with the samurai too far off for anything but walking.
    let far = |kind: ZombieKind, parts: Parts| {
        let (from, me) = (vec2(-20.0, 13.4), vec2(20.0, 13.4));
        let mut s = new(3, me);
        let id = awake(&mut s, kind, parts, from);
        let p = s.world_mut().pieces.last_mut().unwrap();
        (p.phase, p.yaw, p.aim) = (0.3, 1.57, 1.57);
        for _ in 0..60 {
            hush(&mut s, &[id]);
            wait(&mut s, me);
        }
        let at = find(&s, id).pos;
        for _ in 0..240 {
            hush(&mut s, &[id]);
            wait(&mut s, me);
        }
        find(&s, id).pos.distance(at)
    };
    for (parts, speed) in [(Parts::ALL, 1.4), (TORSO, 0.7), (TORSO.without(ARM), 0.7), (Parts::HEAD_TORSO, 0.4)] {
        let went = far(Rammer, parts) / 4.0;
        assert!((went - speed).abs() < 0.03, "{parts:?} at {went} m/s");
    }
    for parts in [Parts::LEGS, Parts::LEG_L, ARM, Parts::ARM_L, HAND] {
        let share = far(Rammer, parts) / far(Shuffler, parts);
        assert!((share - 0.8).abs() < 0.03, "{parts:?} at {share} of a Shuffler's pace");
    }
}

/// Rule 1: from 4 to 11 m off, with a clear way of its own width, it winds up for a run. Nearer it only comes on, and swats like a Shuffler.
#[test]
fn it_runs_from_four_to_eleven_metres_with_a_clear_way() {
    for (dist, does) in [
        (1.3, Some(AttackKind::Swat)),
        (1.45, None),
        (2.5, None),
        (3.9, None),
        (4.05, Some(AttackKind::Ram)),
        (8.0, Some(AttackKind::Ram)),
        (10.95, Some(AttackKind::Ram)),
        (11.1, None),
    ] {
        let mut s = new(1, TOP - vec2(0.0, dist));
        let id = awake(&mut s, Rammer, Parts::ALL, TOP);
        s.step(&[]);
        assert_eq!(winds_up(find(&s, id)), does, "from {dist} m");
        let total = if let Mind::WindUp { total, .. } = find(&s, id).mind { total } else { 0.0 };
        assert!(total == [0.0, 0.7, 1.4][does.map_or(0, |d| 1 + (d == AttackKind::Ram) as usize)], "{total} s from {dist} m");
    }
    // Without arms it has its head, near enough for that.
    let mut s = new(1, TOP - vec2(0.0, 1.1));
    let id = awake(&mut s, Rammer, Parts::HEAD_TORSO.with(Parts::LEGS), TOP);
    s.step(&[]);
    assert_eq!(winds_up(find(&s, id)), Some(AttackKind::Headbutt));
    // Past the post at (6.6, 7.4), which is 0.22 m thick: 0.55 m of room to that side, or not quite.
    for (off, does) in [(0.72, false), (0.82, true)] {
        let x = 6.6 - off;
        assert!(ram_clear(&spare(vec2(x, 12.0)), vec2(x, 4.0), fair(0)) == does);
        let mut s = new(1, vec2(x, 4.0));
        let id = awake(&mut s, Rammer, Parts::ALL, vec2(x, 12.0));
        s.step(&[]);
        assert_eq!(winds_up(find(&s, id)), does.then_some(AttackKind::Ram), "{off} m beside the post");
    }
    // Behind a corner, and through a stall that lies there.
    let mut s = new(1, vec2(5.0, -13.0));
    let id = awake(&mut s, Rammer, Parts::ALL, vec2(4.9, -6.0));
    s.step(&[]);
    assert_eq!(winds_up(find(&s, id)), None);
    for (down, does) in [(false, true), (true, false)] {
        let mut s = new(1, vec2(-9.0, 0.0));
        if down {
            s.world_mut().stalls[0] = Stall::Down { left: 100.0 };
        }
        let id = awake(&mut s, Rammer, Parts::ALL, vec2(-3.0, 0.0));
        s.step(&[]);
        assert_eq!(winds_up(find(&s, id)), does.then_some(AttackKind::Ram), "stall down: {down}");
    }
}

/// A whole Rammer at a place, to ask questions with.
fn spare(at: Vec2) -> Piece {
    static ONE: std::sync::OnceLock<Piece> = std::sync::OnceLock::new();
    let one = ONE.get_or_init(|| {
        let mut s = new(1, FAR);
        let i = put(&mut s, Rammer, Parts::ALL, TOP);
        s.world().pieces[i].clone()
    });
    Piece { pos: at, ..one.clone() }
}

/// These names and some more.
fn with(id: PieceId, more: &[PieceId]) -> Vec<PieceId> {
    more.iter().copied().chain([id]).collect()
}

/// Rule 1: for 0.9 s of the 1.4 the line turns with the samurai, then it stands. It runs that line at 7 m/s, 11 m or up to the first hard thing, and then
/// stands bent over for 1.6 s or 2.2.
#[test]
fn the_line_shown_is_the_way_it_runs() {
    let mut rng = Rng::new(11);
    let (mut full, mut short, mut worst) = (0, 0, 0.0f32);
    for n in 0..4000 {
        if full + short >= 400 {
            break;
        }
        let fallen = if n % 2 == 0 { 0 } else { rng.below(16) as u8 };
        let ground = fair(fallen);
        let from = spot(&mut rng, ground, 0.56);
        let me = from + geom::dir(rng.range(-3.2, 3.2)) * rng.range(4.0, 11.0);
        if !free(ground, me, 0.36) || !ram_clear(&spare(from), me, ground) {
            continue;
        }
        let mut s = new(rng.below(1 << 30) as u64, me);
        for (i, stall) in s.world_mut().stalls.iter_mut().enumerate() {
            *stall = if fallen & 1 << i != 0 { Stall::Down { left: 100.0 } } else { Stall::Up { rest: 100.0 } };
        }
        let id = awake(&mut s, Rammer, Parts::ALL, from);
        let mut walk = PlayerInput::default();
        let (mut stood, mut ran, mut over, mut last) = (None::<ChargePath>, 0u32, None, from);
        for tick in 1..=400u32 {
            if tick % 20 == 1 {
                walk.mv = geom::dir(rng.range(-3.2, 3.2)) * rng.below(2) as f32;
            }
            hush(&mut s, &[id]);
            (s.world_mut().players[0].balance, s.world_mut().players[0].shield) = (3, 1.0);
            s.step(&[walk]);
            let (p, at) = (find(&s, id).clone(), s.world().players[0].pos);
            let ram = ram_of(&p, ground);
            match p.mind {
                Mind::WindUp { t, total, .. } => {
                    let ram = ram.expect("no line under a wind-up");
                    assert_eq!((total, p.pos, ram.gone, ram.half_width), (1.4, from, 0.0, 0.9));
                    let points = ram.path.points();
                    assert!(points.len() == 2 && points[0] == from && ram.path.length() <= 11.0 + 1e-4);
                    if tick <= 55 {
                        let to = (at - from).normalize();
                        assert!(geom::dir(p.aim).distance(to) < 1e-3, "at {t} s it points {} and not {to}", geom::dir(p.aim));
                    }
                    assert_eq!(ram.stands, tick >= 55, "at {t} s");
                    if ram.stands {
                        assert_eq!(*stood.get_or_insert(ram.path), ram.path, "the line has moved");
                    }
                }
                Mind::Strike { .. } => {
                    let (ram, path) = (ram.expect("no line under a run"), stood.unwrap());
                    assert_eq!(ram.path, path);
                    // In equal steps, as many as there would be at 7 m/s to the nearest one.
                    let steps = (path.length() / 7.0 * 60.0).round().max(1.0);
                    let gone = path.length() * (ran as f32 / steps).min(1.0);
                    assert!((ram.gone - gone).abs() < 1e-3, "{} m after {ran} ticks", ram.gone);
                    worst = worst.max(p.pos.distance(path.at(gone).0));
                    last = p.pos;
                    assert!(free(ground, p.pos, 0.54), "in a wall at {}", p.pos);
                    assert!(ran > 0 || (85..=86).contains(&tick), "off after {tick} ticks");
                    ran += 1;
                }
                Mind::Recover { total, .. } if over.is_none() => {
                    let path = stood.unwrap();
                    let end = path.points()[1];
                    let hard = path.length() < 11.0 - 1e-3;
                    // Where it was in the last tick: from here on whoever stands there may push it a little.
                    worst = worst.max(last.distance(end));
                    assert!((ran as f32 * 7.0 / 60.0 - path.length()).abs() < 0.25, "{ran} ticks for {} m", path.length());
                    assert_eq!(total, if hard { 2.2 } else { 1.6 }, "after {} m", path.length());
                    // What it ran into is there: nothing was in the way before.
                    let on = |k: i32| end + geom::dir(p.aim) * 0.01 * k as f32;
                    assert!(!hard || (1..=30).any(|k| !free(ground, on(k), 0.55)), "nothing hard at {end}, {} m", path.length());
                    let told =
                        s.events()
                            .iter()
                            .find_map(|e| if let Event::RamOver { piece, against } = e { Some((*piece, *against)) } else { None });
                    let (who, against) = told.expect("nobody is told that it is over");
                    assert_eq!((who, against == Against::Nothing), (id, !hard));
                    assert!(against != Against::Blow && (against != Against::Stall || fallen != 0));
                    (over, full, short) = (Some((tick, total)), full + !hard as usize, short + hard as usize);
                }
                Mind::Recover { .. } => assert_eq!(p.vel, Vec2::ZERO),
                _ => {
                    let (since, total) = over.unwrap_or_else(|| panic!("{:?} after {tick} ticks", p.mind));
                    assert!((tick - since).abs_diff((total * 60.0) as u32) <= 1, "bent over for {} ticks, not {total} s", tick - since);
                    break;
                }
            }
        }
    }
    println!("{full} runs to the end, {short} against something hard, {:.5} m off the line at the most", worst);
    assert!(full >= 100 && short >= 100 && worst < 0.01, "{full} {short} {worst}");
}

/// Rule 1: it hurts whom it touches, 0.9 m to either side, once, on the ground or in the air, and throws them off its line. Beside that nobody is hurt.
#[test]
fn it_hurts_by_touch_once_and_pushes_aside() {
    for (side, along, hit) in
        [(0.0, 7.0, 1), (0.4, 7.0, 1), (-0.85, 7.0, 1), (0.85, 4.0, 1), (0.95, 7.0, 0), (-0.95, 3.0, 0), (0.0, 12.5, 0), (0.0, -0.5, 0)]
    {
        for jumps in [false, true] {
            let (mut s, id, _) = about_to_run(Parts::ALL, TOP, TOP - vec2(0.0, 8.0), &[]);
            let me = TOP + vec2(side, -along);
            let p = &mut s.world_mut().players[0];
            (p.pos, p.vel, p.balance, p.shield) = (me, Vec2::ZERO, 3, 0.0);
            let (mut all, mut num) = (0, p.last_action_num);
            for _ in 0..200 {
                hush(&mut s, &[id]);
                let near = jumps && find(&s, id).pos.distance(s.world().players[0].pos) < 2.5;
                num += near as u32;
                let input = PlayerInput { mv: Vec2::ZERO, action: near.then_some(Action::Jump), action_num: num };
                s.step(&[input]);
                all += hurts(&s);
                if matches!(find(&s, id).mind, Mind::Recover { .. }) {
                    break;
                }
            }
            let now = &s.world().players[0];
            assert_eq!((all, 3 - now.balance as usize), (hit, hit), "{side} m beside the line, {along} m along it, jumps: {jumps}");
            // Whoever is hit is off the line, on the side where they stood.
            assert!(hit == 0 || now.pos.x.abs() > 0.9 && now.pos.x * side >= 0.0, "hit at {side}, now at {}", now.pos.x);
        }
    }
    // With a wall close by it is the other side: along the west side of a shop that begins at -19.
    let (mut s, id, _) = about_to_run(Parts::ALL, vec2(-19.8, 1.0), vec2(-19.8, -7.0), &[]);
    let p = &mut s.world_mut().players[0];
    (p.pos, p.vel, p.balance, p.shield) = (vec2(-19.36, -7.0), Vec2::ZERO, 3, 0.0);
    let mut all = 0;
    for _ in 0..200 {
        hush(&mut s, &[id]);
        s.step(&[]);
        all += hurts(&s);
        if matches!(find(&s, id).mind, Mind::Recover { .. }) {
            break;
        }
    }
    assert!(all == 1 && s.world().players[0].pos.x < -19.8 - 0.9, "{all} hits, now at {}", s.world().players[0].pos);
}

/// If whoever it is after goes down or leaves while its line still turns, it takes the nearest who stands within its reach, else it breaks off. Once the
/// line stands it breaks off, as everybody does.
#[test]
fn with_its_samurai_gone_it_takes_another_in_reach() {
    let me = TOP - vec2(0.0, 6.0);
    // Where the others are, after how many ticks the first goes, and who it is after then.
    let (near, further, too_far) = (TOP - vec2(3.0, 7.0), TOP - vec2(-3.0, 9.0), vec2(0.0, 1.0));
    for (others, after, next) in [
        (vec![near, further], 20, Some(1)),
        (vec![further, near], 20, Some(2)),
        (vec![too_far, further], 50, Some(2)),
        (vec![too_far], 20, None),
        (vec![near, further], 60, None),
        (vec![], 20, None),
    ] {
        for leaves in [false, true] {
            if others.len() == 1 && leaves {
                // Of two samurai nobody is ever only away.
                continue;
            }
            let at: Vec<Vec2> = [me].into_iter().chain(others.iter().copied()).collect();
            let mut s = Sim::new(RunConfig { seed: 7, players: at.len() as u8, scenario: Scenario::Run, ..RunConfig::default() });
            let id = awake(&mut s, Rammer, Parts::ALL, TOP);
            let hold = |s: &mut Sim| {
                for (k, (p, at)) in s.world_mut().players.iter_mut().zip(&at).enumerate() {
                    (p.pos, p.vel, p.shield) = (*at, Vec2::ZERO, 1.0);
                    if k > 0 {
                        p.balance = 3;
                    }
                }
                hush(s, &[id]);
                s.step(&[]);
            };
            for _ in 0..after {
                hold(&mut s);
            }
            assert_eq!((winds_up(find(&s, id)), find(&s, id).target), (Some(AttackKind::Ram), 0));
            if leaves && at.len() > 2 {
                s.set_here(0, false);
            } else {
                (s.world_mut().players[0].balance, s.world_mut().players[0].stance) = (0, Stance::Down { t: 0.0 });
            }
            if s.world().players.iter().filter(|p| p.connected && p.balance > 0).count() == 0 {
                continue;
            }
            hold(&mut s);
            let p = find(&s, id);
            let who = format!("{others:?} after {after} ticks, leaves: {leaves}");
            match next {
                Some(k) => {
                    assert_eq!((winds_up(p), p.target), (Some(AttackKind::Ram), k), "{who}");
                    assert!(geom::dir(p.aim).distance((at[k as usize] - p.pos).normalize()) < 0.01, "{who}: it points elsewhere");
                }
                None => assert_eq!(p.mind, Mind::Roam, "{who}"),
            }
        }
    }
}

/// If whoever it is after LEAVES while its line still turns, it takes another only where there is a place free, by the same rule as for everybody: else there
/// would be five at one samurai from one tick to the next. With none free it breaks off, and its line is gone in the same tick.
#[test]
fn with_its_samurai_gone_it_goes_where_there_is_a_place() {
    let me = TOP - vec2(0.0, 6.0);
    let (near, further) = (TOP - vec2(3.0, 7.0), TOP - vec2(-3.0, 9.0));
    // How many are at the near one and at the further one when it goes, and whom it is after then.
    for (at_near, at_further, next) in [(4, 4, None), (3, 4, Some(1)), (4, 3, Some(2)), (0, 0, Some(1))] {
        for after in [2, 20, 50] {
            let who = format!("{at_near} and {at_further}, after {after} ticks");
            let mut s = Sim::new(RunConfig { seed: 7, players: 3, scenario: Scenario::Run, ..RunConfig::default() });
            // Late enough for four at each of them.
            (s.world_mut().tick, s.world_mut().score.ticks) = (300 * TICK_HZ, 300 * TICK_HZ);
            let at = [me, near, further];
            let id = awake(&mut s, Rammer, Parts::ALL, TOP);
            let mut ours = vec![id];
            for (k, many) in [(1, at_near), (2, at_further)] {
                for n in 0..many {
                    let one = awake(&mut s, Shuffler, Parts::ALL, at[k] + geom::dir(n as f32 * 1.57) * 1.3);
                    let p = s.world_mut().pieces.iter_mut().find(|p| p.id == one).unwrap();
                    p.mind = Mind::WindUp { attack: AttackKind::Swat, t: 0.0, total: 1e3 };
                    p.target = k as u8;
                    ours.push(one);
                }
            }
            let hold = |s: &mut Sim| {
                for (p, at) in s.world_mut().players.iter_mut().zip(at) {
                    (p.pos, p.vel, p.shield, p.balance) = (at, Vec2::ZERO, 1.0, 3);
                }
                hush(s, &ours);
                s.step(&[]);
            };
            let line = |s: &Sim| s.world().ways.iter().any(|w| w.piece == id);
            let attack = |p: &Piece| matches!(p.mind, Mind::WindUp { .. } | Mind::Strike { .. });
            let at_one = |s: &Sim, k: u8| s.world().pieces.iter().filter(|p| attack(p) && p.target == k).count();
            for _ in 0..300 {
                hold(&mut s);
                if winds_up(find(&s, id)).is_some() {
                    break;
                }
            }
            for _ in 1..after {
                hold(&mut s);
            }
            assert_eq!((winds_up(find(&s, id)), find(&s, id).target, line(&s)), (Some(AttackKind::Ram), 0, true), "{who}");
            s.set_here(0, false);
            hold(&mut s);
            let p = find(&s, id);
            match next {
                Some(k) => {
                    assert_eq!((winds_up(p), p.target, line(&s)), (Some(AttackKind::Ram), k, true), "{who}");
                    assert!(geom::dir(p.aim).distance((at[k as usize] - p.pos).normalize()) < 0.01, "{who}: it points elsewhere");
                }
                None => assert_eq!((p.mind, line(&s)), (Mind::Roam, false), "{who}: {} at the near one", at_one(&s, 1)),
            }
            for n in 0..120 {
                let most = at_one(&s, 1).max(at_one(&s, 2));
                assert!(most <= 4, "{who}: {most} at one, {n} ticks later");
                assert!(line(&s) == attack(find(&s, id)), "{who}: a line of nothing, {n} ticks later");
                hold(&mut s);
            }
        }
    }
}

/// Whoever a run pushes aside does not end where another samurai stands or is being pushed to: two side by side in its way, and one standing just there.
#[test]
fn nobody_is_pushed_to_where_another_stands() {
    let y = TOP.y - 6.0;
    for (a, b) in [(0.2, 0.7), (-0.1, 0.1), (0.3, 1.3), (0.5, 1.45), (-0.4, -1.2), (0.0, 0.0)] {
        let mut s = Sim::new(RunConfig { seed: 7, players: 2, scenario: Scenario::Run, ..RunConfig::default() });
        let at = [vec2(a, y), vec2(b, y)];
        for (p, at) in s.world_mut().players.iter_mut().zip(at) {
            p.pos = at;
        }
        let id = awake(&mut s, Rammer, Parts::ALL, TOP);
        let mut all = 0;
        for _ in 0..200 {
            hush(&mut s, &[id]);
            if winds_up(find(&s, id)).is_some() || find(&s, id).mind == Mind::Roam {
                for (p, at) in s.world_mut().players.iter_mut().zip(at) {
                    (p.pos, p.vel, p.balance, p.shield) = (at, Vec2::ZERO, 3, 0.0);
                }
            }
            s.step(&[]);
            all += hurts(&s);
            if matches!(find(&s, id).mind, Mind::Recover { .. }) {
                break;
            }
        }
        (0..30).for_each(|_| s.step(&[]));
        let [p, q] = [0, 1].map(|k| s.world().players[k].pos);
        assert!(all >= 1, "at {a} and {b}: nobody was hit");
        assert!(p.distance(q) > 0.69, "at {a} and {b}: now {} m apart, at {p} and {q}", p.distance(q));
    }
}

/// Rule 1: cut in the wind-up or in the run it comes apart like any other, and that is that. So it is with a stall that comes down across its line.
#[test]
fn a_blow_or_a_stall_ends_it() {
    for runs_already in [false, true] {
        let mut s = new(5, TOP - vec2(0.0, 4.8));
        let id = awake(&mut s, Rammer, Parts::ALL, TOP);
        while if runs_already { !runs(find(&s, id)) } else { s.world().tick < 60 } {
            hush(&mut s, &[id]);
            wait(&mut s, TOP - vec2(0.0, 4.8));
        }
        s.world_mut().players[0].pos = find(&s, id).pos - vec2(0.0, if runs_already { 2.6 } else { 1.5 });
        s.world_mut().players[0].yaw = 0.0;
        let mut over = Vec::new();
        s.step(&[act(Action::Slash(Swing::Left), 1)]);
        for _ in 0..200 {
            over.extend(s.events().iter().filter(|e| matches!(e, Event::RamOver { .. })).copied());
            hush(&mut s, &[id]);
            s.world_mut().players[0].balance = 3;
            s.step(&[]);
            assert!(find(&s, id).shape != Shape::Upper || !runs(find(&s, id)));
        }
        assert_eq!(find(&s, id).shape, Shape::Upper);
        let told = [Event::RamOver { piece: id, against: Against::Blow }];
        assert_eq!(over, if runs_already { &told[..] } else { &[] });
    }
    for runs_already in [false, true] {
        let (from, me) = (vec2(-2.0, 0.0), vec2(-10.5, 0.0));
        let mut s = new(5, me);
        let id = awake(&mut s, Rammer, Parts::ALL, from);
        while if runs_already { !runs(find(&s, id)) } else { s.world().tick < 60 } {
            wait(&mut s, me);
        }
        s.world_mut().stalls[0] = Stall::Falling { t: 10.0 };
        wait(&mut s, me);
        let p = find(&s, id);
        assert!(if runs_already { matches!(p.mind, Mind::Recover { .. }) } else { p.mind == Mind::Roam }, "{:?}", p.mind);
        assert!(ram_of(p, s.world().ground()).is_none() && p.pos.distance(from) < 0.3);
        assert_eq!(s.events().contains(&Event::RamOver { piece: id, against: Against::Stall }), runs_already);
    }
}

/// Rule 2: loose parts, legs and torsos fly 4 m to the side they lie on, whole ones are knocked over, 1.5 m to the side, and lie for 1.2 s. Each once.
#[test]
fn what_it_runs_into_flies_to_the_side() {
    let things = [
        (Shuffler, Parts::ALL, 0.3),
        (Sprinter, Parts::ALL.without(ARM), -0.7),
        (Shuffler, TORSO, 0.1),
        (Sprinter, Parts::LEGS, -0.2),
        (Rammer, Parts::LEG_L, 0.8),
        (Shuffler, Parts::LEG_R, -0.85),
        (Sprinter, ARM, 0.5),
        (Shuffler, Parts::ARM_R, -0.4),
        (Shuffler, HAND_R, 0.02),
        // Beside its way.
        (Shuffler, HAND, 0.95),
        (Shuffler, Parts::ALL, -0.95),
    ];
    for (kind, parts, side) in things {
        let at = TOP + vec2(side, -7.5);
        let (mut s, id, laid) = about_to_run(Parts::ALL, TOP, TOP - vec2(0.0, 10.0), &[(kind, parts, at)]);
        let (mut told, mut lies, mut up) = (Vec::new(), None, 0);
        for _ in 0..240 {
            wait(&mut s, FAR);
            told.extend(s.events().iter().filter(|e| matches!(e, Event::Flung { .. })).copied());
            let (p, tick) = (find(&s, laid[0]), s.world().tick);
            if told.is_empty() {
                assert_eq!(p.pos, at);
            } else if up == 0 {
                // From here on it lies where it is as long as anybody would.
                lies.get_or_insert(tick);
                if !matches!(p.mind, Mind::Tumble { .. } | Mind::Tripped { .. }) {
                    up = tick;
                    let went = p.pos - at;
                    let far = if parts.has(Parts::HEAD_TORSO.with(Parts::LEGS)) { 1.5 } else { 4.0 };
                    assert!((went.length() - far).abs() < 0.1 && went.y.abs() < 0.05, "{parts:?} went {went}");
                    assert!(went.x * side > 0.0, "{parts:?} from {side} went {went}");
                }
            }
        }
        let hit = side.abs() < 0.9;
        assert_eq!(told.len(), hit as usize, "{parts:?} at {side}: {told:?}");
        if hit {
            let Event::Flung { by, piece, dir } = told[0] else { unreachable!() };
            assert!(by == id && piece == laid[0] && dir.distance(vec2(side.signum(), 0.0)) < 1e-3, "{parts:?}: {:?}", told[0]);
            let whole = shape(parts) == Shape::Whole;
            assert!(!whole || (up - lies.unwrap()).abs_diff(72) <= 1, "it lay for {} ticks", up - lies.unwrap());
            assert!(up > 0);
        }
        assert_eq!(find(&s, laid[0]).parts, parts);
    }
    // Whoever is still climbing in is not touched.
    let (mut s, _, laid) = about_to_run(Parts::ALL, TOP, TOP - vec2(0.0, 10.0), &[(Shuffler, Parts::ALL, TOP + vec2(0.2, -4.0))]);
    for _ in 0..90 {
        s.world_mut().pieces.iter_mut().find(|p| p.id == laid[0]).unwrap().mind = Mind::Arrive { t: 0.3 };
        wait(&mut s, FAR);
        assert!(!s.events().iter().any(|e| matches!(e, Event::Flung { .. })));
    }
    // Whoever is knocked over goes as far with somebody standing there as without.
    let ways = [false, true].map(|there| {
        let mut lies = vec![(Shuffler, Parts::ALL, TOP + vec2(0.3, -4.0))];
        if there {
            lies.push((Shuffler, Parts::ALL, TOP + vec2(1.3, -4.0)));
        }
        let (mut s, _, laid) = about_to_run(Parts::ALL, TOP, TOP - vec2(0.0, 10.0), &lies);
        let mut way: Vec<Vec2> = Vec::new();
        while way.len() < 35 {
            wait(&mut s, FAR);
            if !way.is_empty() || s.events().iter().any(|e| matches!(e, Event::Flung { .. })) {
                way.push(find(&s, laid[0]).pos);
            }
        }
        way
    });
    assert!(ways[0][34].x > 1.2);
    assert_eq!(ways[0], ways[1], "pushed about by whoever stands there");
}

fn shape(parts: Parts) -> Shape {
    sev_sim::cut::shape_of(parts)
}

/// Rule 2 and 5: twelve in one run and no more, those nearest to its middle first; six for a pair of legs, which leaves alone what is not small.
#[test]
fn twelve_in_one_run_at_most() {
    for (parts, most, reach, wide) in [(Parts::ALL, 12, 8.0, 0.9f32), (Parts::LEGS, 6, 4.8, 0.8)] {
        // One by itself and then rows of three, further apart than they are wide, and bent so that all three are met in the same tick: of the row in
        // which the places run out, the middle one goes first, and then the one that is a little nearer to it. None is met just where a step ends.
        let row = |k: usize| {
            let x = [-0.6, 0.0, 0.61f32][k % 3];
            TOP + vec2(x, wide - (wide * wide - x * x).sqrt() - 2.03 - 0.8 * (k / 3) as f32)
        };
        let lies: Vec<_> = (0..19).map(|k| (Shuffler, HAND, if k == 0 { TOP - vec2(0.0, 1.2) } else { row(k - 1) })).collect();
        let (mut s, id, laid) = about_to_run(parts, TOP, TOP - vec2(0.0, reach), &lies);
        let mut flew = Vec::new();
        for _ in 0..200 {
            for e in s.events() {
                if let Event::Flung { by, piece, .. } = e {
                    assert_eq!(*by, id);
                    flew.push(laid.iter().position(|l| l == piece).unwrap());
                }
            }
            wait(&mut s, FAR);
        }
        assert_eq!(flew.len(), most, "{flew:?}");
        let last = flew.split_off(most - 2);
        flew.sort_unstable();
        assert_eq!(flew, (0..most - 2).collect::<Vec<_>>());
        assert_eq!(last, [most - 1, most - 2]);
    }
    let lies = [(Shuffler, TORSO, vec2(0.1, 12.5)), (Shuffler, Parts::ALL, vec2(0.0, 11.0)), (Shuffler, Parts::LEGS, vec2(-0.2, 11.8))];
    let (mut s, _, laid) = about_to_run(Parts::LEGS, TOP, TOP - vec2(0.0, 4.8), &lies);
    for _ in 0..120 {
        wait(&mut s, FAR);
        assert!(!s.events().iter().any(|e| matches!(e, Event::Flung { .. })));
    }
    assert!(laid.iter().all(|&l| matches!(find(&s, l).mind, Mind::Tripped { .. })));
}

/// Rule 2: nothing goes through a wall or a fence, wherever that is: it flies past, or less far.
#[test]
fn nothing_flies_through_a_wall() {
    let mut rng = Rng::new(21);
    let (mut thrown, mut close, mut bent) = (0, 0, 0);
    for _ in 0..3000 {
        if thrown > 1500 {
            break;
        }
        let ground = fair(0);
        let from = spot(&mut rng, ground, 0.56);
        let me = from + geom::dir(rng.range(-3.2, 3.2)) * rng.range(5.0, 11.0);
        if !free(ground, me, 0.36) || !ram_clear(&spare(from), me, ground) {
            continue;
        }
        let way = (me - from).normalize();
        let mut lies = Vec::new();
        for _ in 0..8 {
            let parts = [HAND, ARM_R, Parts::LEG_L, TORSO, Parts::LEGS, Parts::ALL][rng.below(6)];
            let at = from + way * rng.range(1.5, 6.0) + way.perp() * rng.range(-0.8, 0.8);
            if free(ground, at, 0.41) {
                lies.push((Shuffler, parts, at));
            }
        }
        let (mut s, id, _) = about_to_run(Parts::ALL, from, me, &lies);
        let mut off: Vec<(PieceId, Vec2)> = Vec::new();
        for _ in 0..200 {
            let before: Vec<(PieceId, Vec2)> = s.world().pieces.iter().map(|p| (p.id, p.pos)).collect();
            hush(&mut s, &with(id, &off.iter().map(|o| o.0).collect::<Vec<_>>()));
            wait(&mut s, FAR);
            for e in s.events() {
                if let Event::Flung { piece, dir, .. } = e {
                    let start = before.iter().find(|b| b.0 == *piece).unwrap().1;
                    off.push((*piece, start));
                    // Square off the line if there is room for all of it, else the nearest way that has some: into a wall only if there is no other.
                    let shape = find(&s, *piece).shape;
                    let far = if shape == Shape::Whole { 1.5 } else { 4.0 };
                    let room = |yaw: f32, far: f32| {
                        let path = charge_path(ground, start, yaw, far, radius_of(shape));
                        // Whoever touches a wall as it is turns off at once.
                        path.points()[1].distance(start + geom::dir(yaw) * far) < 1e-3
                    };
                    let runner = find(&s, id);
                    let across = geom::dir(runner.aim).perp();
                    let side = across * (start - runner.pos).dot(across).signum();
                    let turned = |k: i32| yaw_of(side) + k as f32 * std::f32::consts::TAU / KNOCK_WAYS as f32;
                    let nearest =
                        (0..KNOCK_WAYS / 2 - 1).map(|k| (k + 1) / 2).find(|&k| room(turned(k), far + 0.05) || room(turned(-k), far + 0.05));
                    if let Some(k) = nearest {
                        bent += (k > 0) as usize;
                        assert!(room(yaw_of(*dir), far - 0.05), "{shape:?} at {start} thrown along {dir} into something hard");
                        let turn = dir.angle_to(side).abs();
                        assert!(
                            turn < (k as f32 + 0.01) * std::f32::consts::TAU / KNOCK_WAYS as f32,
                            "{shape:?} at {start} thrown along {dir}, {turn} off"
                        );
                    }
                }
            }
            for &(piece, start) in &off {
                // It may have crumbled since, or have been taken up by another.
                let Some(p) = s.world().pieces.iter().find(|p| p.id == piece) else { continue };
                let r = radius_of(p.shape);
                assert!(free(ground, p.pos, r - 0.02), "{:?} in a wall at {}", p.shape, p.pos);
                // From tick to tick as well: up to a third of a metre.
                if let Some(was) = before.iter().find(|b| b.0 == piece).map(|b| b.1) {
                    assert!((0..=10).all(|k| free(ground, was.lerp(p.pos, k as f32 / 10.0), r - 0.06)), "{was} to {}, from {start}", p.pos);
                }
            }
        }
        thrown += off.len();
        close += off.iter().filter(|o| !free(ground, o.1, 2.0)).count();
    }
    println!("{thrown} thrown, {close} of them within 2 m of something hard, {bent} not square off the line for want of room");
    assert!(thrown > 1000 && close > 200 && bent > 100, "{thrown} {close} {bent}");
}

/// Rule 2: whoever is winding up or striking stops, and whoever is on its way home has been struck.
#[test]
fn whoever_is_hit_stops() {
    let at = TOP - vec2(0.3, 6.0);
    for (kind, parts, mind) in [
        (Shuffler, Parts::ALL, Mind::WindUp { attack: AttackKind::Swat, t: 0.0, total: 9.0 }),
        (Sprinter, Parts::LEGS, Mind::WindUp { attack: AttackKind::LegCharge, t: 0.0, total: 9.0 }),
        (Rammer, TORSO, Mind::WindUp { attack: AttackKind::Slam, t: 0.0, total: 9.0 }),
        (Shuffler, HAND, Mind::Strike { attack: AttackKind::AnkleGrab, t: 0.0, total: 9.0 }),
    ] {
        let (mut s, _, laid) = about_to_run(Parts::ALL, TOP, TOP - vec2(0.0, 10.0), &[(kind, parts, at)]);
        s.world_mut().pieces.iter_mut().find(|p| p.id == laid[0]).unwrap().mind = mind;
        let mut hit = false;
        for _ in 0..70 {
            wait(&mut s, FAR);
            hit |= s.events().iter().any(|e| matches!(e, Event::Flung { .. }));
            let busy = matches!(find(&s, laid[0]).mind, Mind::WindUp { .. } | Mind::Strike { .. });
            assert_eq!(busy, !hit);
        }
        assert!(hit, "{parts:?}");
    }
    // One of forty-one small parts sets out for the only body that lacks an arm, right across the way of the run.
    let (from, me) = (TOP, TOP - vec2(0.0, 10.0));
    let mut s = new(7, me);
    let id = awake(&mut s, Rammer, Parts::ALL, from);
    for k in 0..40 {
        lay(&mut s, ZombieKind::Boxer, Parts::LEG_L, vec2(20.0 + (k % 6) as f32 * 0.5, -14.5 + (k / 6) as f32 * 0.5));
    }
    lay(&mut s, Shuffler, Parts::ALL.without(ARM), vec2(-20.0, 13.4));
    while !runs(find(&s, id)) {
        wait(&mut s, me);
    }
    let arm = awake(&mut s, Shuffler, ARM, vec2(0.9, 13.2));
    let (mut set_out, mut struck) = (false, false);
    for _ in 0..60 {
        wait(&mut s, vec2(21.0, 0.0));
        let on_its_way = s.homeward().any(|h| h.0 == arm);
        struck |= s.events().iter().any(|e| matches!(e, Event::Flung { piece, .. } if *piece == arm));
        // From the very tick in which it is hit.
        assert!(!(struck && on_its_way), "it goes on as if nothing had happened");
        set_out |= on_its_way;
    }
    assert!(set_out && struck, "set out {set_out}, struck {struck}");
}

/// A samurai who does `inputs`, with a hand thrown past them from beside their way. Gives what the push alone has moved them, tick by tick.
fn pushed(s: &mut Sim, mut input: impl FnMut(u32) -> PlayerInput, ticks: u32) -> Vec<Vec2> {
    let mut moves = Vec::new();
    for k in 0..ticks {
        let mut alone = s.world().players[0].clone();
        let (input, ground) = (input(k), s.world().ground());
        // The torso is in the way of whoever runs at it.
        let mut bodies: Vec<Body> = s.world().pieces.iter().filter_map(|p| Body::of(p, ground.arena)).collect();
        step_among(&mut alone, &input, ground, &mut bodies, &mut Vec::new(), 0);
        s.step(&[input]);
        let me = &s.world().players[0];
        assert_eq!((me.stance, me.balance, me.vel), (alone.stance, alone.balance, alone.vel), "it did more than push");
        moves.push(me.pos - alone.pos);
        // Whoever is not flying is out of it.
        for p in s.world_mut().pieces.iter_mut().filter(|p| p.mind == Mind::Roam) {
            p.mind = Mind::Tripped { t: 0.0, total: 1e9 };
        }
    }
    moves
}

/// Rule 3: a flying part moves the samurai by 0.6 m at the most, never through a wall, not twice within half a second, and does nothing else to them.
#[test]
fn what_flies_pushes_and_does_not_hurt() {
    // A torso slams with hands about it, and the samurai stands outside the circle.
    let mut rng = Rng::new(5);
    let (mut pushes, mut stopped, mut most, mut in_the_air) = (0, 0, 0.0f32, 0);
    for n in 0..600 {
        let ground = fair(0);
        let at = spot(&mut rng, ground, 0.45);
        let me = at + geom::dir(rng.range(-3.2, 3.2)) * rng.range(2.6, 4.0);
        if !free(ground, me, 0.351) {
            continue;
        }
        let mut s = new(9, FAR);
        let torso = put(&mut s, Rammer, TORSO, at);
        let p = &mut s.world_mut().pieces[torso];
        (p.mind, p.timer, p.timer2) = (Mind::WindUp { attack: AttackKind::Slam, t: 1.1, total: 1.2 }, at.x, at.y);
        for _ in 0..6 {
            let there = at + (me - at).normalize() * rng.range(0.5, 2.3) + vec2(rng.range(-0.4, 0.4), rng.range(-0.4, 0.4));
            if free(ground, there, 0.3) {
                lay(&mut s, Shuffler, [HAND, ARM, Parts::LEG_R][rng.below(3)], there);
            }
        }
        s.world_mut().players[0].pos = me;
        // Standing, running, striking, rolling or jumping.
        let (kind, way) = (n % 5, geom::dir(rng.range(-3.2, 3.2)));
        let input = |k: u32| {
            let action = [None, None, Some(Action::Slash(Swing::Left)), Some(Action::Roll), Some(Action::Jump)][kind];
            // Not before it has landed: who runs into the circle is hurt.
            PlayerInput { mv: way * (kind != 0 && k > 7) as u8 as f32, action: action.filter(|_| k == 8), action_num: (k >= 8) as u32 }
        };
        let mut told: Vec<u32> = Vec::new();
        let mut sums: Vec<f32> = Vec::new();
        for k in 0..90 {
            let hit = pushed(&mut s, |_| input(k), 1)[0];
            if s.events().iter().any(|e| matches!(e, Event::Shoved { .. })) {
                assert!(told.last().is_none_or(|t| k - t >= 30), "twice within {} ticks", k - told.last().unwrap());
                told.push(k);
                sums.push(0.0);
                in_the_air += (s.world().players[0].y > 0.0) as usize;
            }
            if hit != Vec2::ZERO {
                *sums.last_mut().expect("moved by nobody") += hit.length();
                assert!(hit.length() <= 0.6 / 9.0 + 1e-3, "{} m in one tick", hit.length());
            }
            assert!(free(ground, s.world().players[0].pos, 0.34), "in a wall at {}", s.world().players[0].pos);
            assert_eq!(hurts(&s), 0);
        }
        pushes += told.len();
        for sum in sums {
            most = most.max(sum);
            stopped += (sum < 0.55) as usize;
            assert!(sum <= 0.6 + 1e-3, "{sum} m");
        }
    }
    println!("{pushes} pushes, {stopped} of them cut short by something hard, {most} m at the most, {in_the_air} in the air");
    assert!(pushes > 150 && stopped > 5 && most > 0.59 && in_the_air > 0);
    // What a blade knocks away pushes nobody.
    let mut s = new(9, vec2(0.0, 2.0));
    lay(&mut s, Shuffler, HAND, vec2(0.0, 0.6));
    strike(&mut s, Action::Slash(Swing::Left));
    let hand = &mut s.world_mut().pieces[0];
    (hand.pos, hand.vel) = (vec2(1.0, 2.0), vec2(-9.0, 0.0));
    assert!(pushed(&mut s, |_| PlayerInput::default(), 30).iter().all(|m| *m == Vec2::ZERO));
}

/// Rule 3, for all that a run sends flying: also a torso, which has a body of its own and stops where it meets the samurai. It has pushed them by then.
#[test]
fn a_torso_that_is_flung_pushes_as_well() {
    for (name, parts) in [("a torso", TORSO), ("a bare torso", Parts::HEAD_TORSO), ("legs", Parts::LEGS), ("an arm", ARM), ("a hand", HAND)]
    {
        let mut rng = Rng::new(17);
        let (mut flung, mut pushed) = (0, 0);
        for n in 0..400 {
            let from = vec2(0.0, -3.0);
            let side = rng.range(0.1, 0.5);
            let at = from + vec2(side + rng.range(1.0, 1.6), 3.0 + rng.range(-0.2, 0.2));
            let mut s = Sim::new(RunConfig { seed: n, scenario: Scenario::Quiet, passages: false, ..RunConfig::default() });
            let r = put(&mut s, Rammer, Parts::ALL, from);
            let id = lay(&mut s, Shuffler, parts, from + vec2(side, 3.0));
            let p = &mut s.world_mut().pieces[r];
            let way = yaw_of(vec2(0.0, 1.0));
            (p.aim, p.yaw, p.timer, p.timer2) = (way, way, from.x, from.y);
            p.mind = Mind::WindUp { attack: AttackKind::Ram, t: 1.0, total: 1.05 };
            let ours = [p.id, id];
            s.world_mut().players[0].pos = at;
            let told = |s: &Sim, what: fn(&Event) -> Option<PieceId>| s.events().iter().any(|e| what(e) == Some(id));
            let (mut one, mut two) = (false, false);
            for _ in 0..90 {
                hush(&mut s, &ours);
                s.world_mut().players[0].balance = 3;
                s.step(&[]);
                one |= told(&s, |e| if let Event::Flung { piece, .. } = *e { Some(piece) } else { None });
                two |= told(&s, |e| if let Event::Shoved { piece, .. } = *e { Some(piece) } else { None });
            }
            flung += one as usize;
            pushed += two as usize;
        }
        println!("{name}: flung {flung} of 400, pushed the samurai {pushed}");
        assert_eq!((flung, pushed), (400, 400), "{name}");
    }
}

/// Rule 4: a torso with an arm slams from 2 m: 1.2 s with the circle standing still, then one tick that hurts whoever is within 2.5 m and on the ground,
/// and nobody else; what is small flies 3 m outwards; then a second and a half of nothing.
#[test]
fn the_slam() {
    for (dist, parts, does) in [
        (1.9, TORSO, Some(AttackKind::Slam)),
        (1.9, TORSO.without(ARM), Some(AttackKind::Slam)),
        (0.8, TORSO.without(ARM_R), Some(AttackKind::Slam)),
        (2.1, TORSO, None),
        (1.9, Parts::HEAD_TORSO, None),
        (1.1, Parts::HEAD_TORSO, Some(AttackKind::Headbutt)),
    ] {
        let mut s = new(2, TOP - vec2(0.0, dist));
        let id = awake(&mut s, Rammer, parts, TOP);
        s.step(&[]);
        assert_eq!(winds_up(find(&s, id)), does, "{parts:?} from {dist} m");
        assert_eq!(slam_of(find(&s, id)).is_some(), does == Some(AttackKind::Slam));
    }
    // Where the samurai is as it lands, and how high.
    for (dist, y, hit) in [
        (0.0, 0.0, true),
        (1.5, 0.0, true),
        (2.49, 0.0, true),
        (2.51, 0.0, false),
        (2.65, 0.0, false),
        (1.0, 0.05, false),
        (1.0, 1.0, false),
    ] {
        for angle in [0.3, 2.0, -2.2] {
            let at = vec2(0.0, 3.0);
            let mut s = new(2, at + vec2(1.8, 0.0));
            let id = awake(&mut s, Rammer, TORSO, at);
            let me = at + geom::dir(angle) * dist;
            let lies = [
                (Shuffler, HAND, at + vec2(0.7, 0.5)),
                (Shuffler, ARM_R, at + vec2(-1.0, 1.0)),
                (Rammer, Parts::LEG_L, at + vec2(0.0, -2.4)),
                (Shuffler, HAND_R, at + vec2(0.0, 2.6)),
                (Shuffler, Parts::LEGS, at + vec2(-1.2, 0.0)),
                (Shuffler, TORSO, at + vec2(1.0, -1.0)),
                (Shuffler, Parts::ALL, at + vec2(1.4, 0.6)),
            ];
            let laid: Vec<PieceId> = lies.iter().map(|l| lay(&mut s, l.0, l.1, l.2)).collect();
            let (mut landed, mut all, mut flew, mut free_again) = (None, 0, Vec::new(), None);
            for tick in 1..=240u32 {
                // What has flown lies where it has come to lie.
                let flying = landed.is_some_and(|l| tick < l + 60);
                hush(&mut s, &with(id, if flying { &flew } else { &[] }));
                let p = &mut s.world_mut().players[0];
                (p.vel, p.balance, p.shield) = (Vec2::ZERO, 3, 0.0);
                p.pos = if tick == 1 { at + vec2(1.8, 0.0) } else { me };
                // Held up in the air as a jump would.
                (p.y, p.stance) = (y + if y > 0.0 { 8.0 / 60.0 } else { 0.0 }, Stance::Free);
                // It has landed: whoever comes in while the fists are still down is safe.
                if landed.is_some_and(|l| (l + 1..l + 12).contains(&tick)) {
                    (p.pos, p.y) = (at + vec2(-0.45, -1.0), 0.0);
                }
                s.step(&[]);
                let torso = find(&s, id).clone();
                if landed.is_none() {
                    if let Some(ring) = slam_of(&torso) {
                        assert_eq!((ring.at, ring.radius, torso.pos), (at, 2.5, at));
                        assert!((ring.left - (1.2 - (tick - 1) as f32 / 60.0)).abs() < 1e-3);
                    }
                    if s.events().contains(&Event::Slammed { piece: id, pos: at }) {
                        assert!((73..=74).contains(&tick), "it lands at {tick}");
                        landed = Some(tick);
                    }
                }
                let hurt = hurts(&s);
                assert!(hurt == 0 || landed == Some(tick), "hurt at {tick}, landed at {landed:?}");
                all += hurt;
                for e in s.events() {
                    if let Event::Flung { by, piece, dir } = e {
                        assert!(*by == id && landed == Some(tick));
                        let from = lies[laid.iter().position(|l| l == piece).unwrap()].2;
                        assert!(dir.distance((from - at).normalize()) < 1e-3);
                        flew.push(*piece);
                    }
                }
                if landed.is_some_and(|l| tick > l) && free_again.is_none() && torso.mind == Mind::Roam {
                    free_again = Some(tick);
                }
            }
            let landed = landed.expect("it never lands");
            assert_eq!(all, hit as usize, "{dist} m off, {y} m up");
            assert_eq!(flew, laid[..3], "what is small and inside, and nothing else");
            // Whoever stands among them pushes them about.
            for (k, l) in laid.iter().enumerate().filter(|_| dist > 2.5) {
                let went = find(&s, *l).pos - lies[k].2;
                assert!((went.length() - if k < 3 { 3.0 } else { 0.0 }).abs() < 0.1, "{:?} went {went}", lies[k].1);
            }
            assert!((free_again.unwrap() - landed).abs_diff(90) <= 1, "nothing for {} ticks", free_again.unwrap() - landed);
        }
    }
    // Struck as it winds up, there is no slam.
    let mut s = new(2, TOP - vec2(0.0, 1.8));
    awake(&mut s, Rammer, TORSO, TOP);
    s.step(&[]);
    s.world_mut().players[0].yaw = 0.0;
    strike(&mut s, Action::Slash(Swing::Left));
    for _ in 0..90 {
        hush(&mut s, &[]);
        s.step(&[]);
        assert!(!s.events().iter().any(|e| matches!(e, Event::Slammed { .. })) && hurts(&s) == 0);
    }
}

/// Rule 5: a pair of legs winds up for a second and runs 6 m straight on at 5 m/s, hurts by touch, throws what is small, and stumbles for 1.5 s. A single
/// leg and arms and hands do what a Shuffler's do.
#[test]
fn its_loose_parts() {
    for (dist, does) in
        [(0.9, Some(AttackKind::Kick)), (1.4, None), (1.7, Some(AttackKind::Ram)), (5.9, Some(AttackKind::Ram)), (6.1, None)]
    {
        // Below the rail, which would push the samurai away.
        let from = vec2(0.0, 8.5);
        let mut s = new(1, from - vec2(0.0, dist));
        let id = awake(&mut s, Rammer, Parts::LEGS, from);
        s.step(&[]);
        assert_eq!(winds_up(find(&s, id)), does, "from {dist} m");
    }
    for (side, hit) in [(0.0, 1), (0.75, 1), (0.85, 0)] {
        let mut s = new(1, TOP - vec2(0.0, 4.0));
        let id = awake(&mut s, Rammer, Parts::LEGS, TOP);
        let hand = lay(&mut s, Shuffler, HAND, TOP - vec2(0.3, 2.0));
        let (mut first, mut all, mut began, mut ended, mut up, mut threw) = (None, 0, 0, 0, 0, 0);
        for tick in 1..=260u32 {
            hush(&mut s, &[id]);
            let p = &mut s.world_mut().players[0];
            if tick < 60 {
                // From its first tick the line stands, wherever the samurai goes.
                (p.pos, p.vel) = (TOP - vec2(-side, 4.0), Vec2::ZERO);
                if tick == 1 {
                    p.pos.x = 0.0;
                }
            }
            (p.balance, p.shield) = (3, 0.0);
            s.step(&[]);
            all += hurts(&s);
            threw += s.events().iter().filter(|e| matches!(e, Event::Flung { piece, .. } if *piece == hand)).count();
            let p = find(&s, id);
            if let Some(ram) = ram_of(p, s.world().ground()) {
                assert_eq!(*first.get_or_insert(ram.path), ram.path);
                assert!(ram.stands && (ram.half_width - 0.8).abs() < 1e-3, "{ram:?}");
                assert!((ram.path.length() - 6.0).abs() < 1e-3, "{} m", ram.path.length());
                assert!(p.pos.distance(ram.path.at(ram.gone).0) < 1e-3);
                began = if runs(p) && began == 0 { tick } else { began };
            } else if ended == 0 {
                ended = tick;
                assert_eq!(p.mind, Mind::Recover { t: 0.0, total: 1.5 });
                assert!(p.pos.distance(TOP - vec2(0.0, 6.0)) < 0.13, "{}", p.pos);
            } else if p.mind == Mind::Roam {
                // The next run is another one.
                up = tick;
                break;
            }
        }
        assert_eq!((all, threw), (hit, 1), "{side} m beside the line");
        assert!((61..=62).contains(&began) && (ended - began).abs_diff(72) <= 1 && (up - ended).abs_diff(90) <= 1, "{began} {ended} {up}");
    }
    for (parts, does) in
        [(Parts::LEG_L, AttackKind::Trip), (ARM, AttackKind::ArmSwing), (Parts::ARM_R, AttackKind::Trip), (HAND, AttackKind::AnkleGrab)]
    {
        let mut s = new(1, TOP - vec2(0.0, 0.65));
        let id = awake(&mut s, Rammer, parts, TOP);
        s.step(&[]);
        assert_eq!(winds_up(find(&s, id)), Some(does), "{parts:?}");
    }
}

/// Where Rammers come, and so many samurai.
fn with_rammers(seed: u64, players: u8, scenario: Scenario, place: Place) -> Sim {
    Sim::new(RunConfig { seed, players, scenario, place, ..RunConfig::default() })
}

/// They come in Endless and in the nights and in nothing else, in either place, and not where they are kept out: there a run is what it was without them.
#[test]
fn where_they_come() {
    use Scenario::*;
    for (scenario, place) in [Run, Night, Tryout, FirstMinute, Quiet, Stress].into_iter().flat_map(|s| [(s, Place::Fair), (s, Place::Bath)])
    {
        if scenario == Tryout && place != Place::Fair {
            continue;
        }
        let mut came = [0; 2];
        for (n, kept_out) in [false, true].into_iter().enumerate() {
            let mut s = with_rammers(7, 1, scenario, place);
            if kept_out {
                s.keep_rammers_out();
            }
            for _ in 0..60 * TICK_HZ {
                s.world_mut().players.iter_mut().for_each(|p| (p.balance, p.shield) = (3, 1.0));
                s.step(&[PlayerInput::default()]);
                came[n] += s.events().iter().filter(|e| matches!(e, Event::Arrive { kind: Rammer, .. })).count();
            }
        }
        assert_eq!((came[0] > 0, came[1]), (matches!(scenario, Run | Night), 0), "{scenario:?} in {place:?}: {came:?}");
    }
}

/// The first one comes beside the others: whoever comes next comes in the tick in which they would have come without it.
#[test]
fn the_first_holds_nobody_up() {
    let mut wrong = Vec::new();
    for (scenario, place) in [Scenario::Run, Scenario::Night].into_iter().flat_map(|s| [(s, Place::Fair), (s, Place::Bath)]) {
        for seed in 0..12 {
            // When the first Rammer came, when each of the others did.
            let play = |kept_out: bool| {
                let mut s = with_rammers(seed, 1 + seed as u8 % 4, scenario, place);
                if kept_out {
                    s.keep_rammers_out();
                }
                let (mut rammer, mut others) = (None, Vec::new());
                for tick in 1..=80 * TICK_HZ {
                    s.world_mut().players.iter_mut().for_each(|p| (p.balance, p.shield) = (3, 1.0));
                    s.step(&[]);
                    for e in s.events() {
                        match e {
                            Event::Arrive { kind: Rammer, .. } if rammer.is_none() => rammer = Some(tick),
                            Event::Arrive { .. } => others.push(tick),
                            _ => {}
                        }
                    }
                }
                (rammer, others)
            };
            let (rammer, with) = play(false);
            let rammer = rammer.expect("no Rammer came");
            let next = |others: &[u32]| *others.iter().find(|t| **t > rammer).expect("nobody came after it");
            let (with, without) = (next(&with), next(&play(true).1));
            if with != without {
                wrong.push(format!("{scenario:?} in {place:?}, seed {seed}: it came at {rammer}, the next at {with} and not at {without}"));
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// Rule 6: the first comes 35 to 45 s into a run, then one in seven or less, and never are there more whole ones than one, with three or four samurai two.
#[test]
fn one_at_a_time() {
    for (players, most) in [(1, 1), (2, 1), (3, 2), (4, 2)] {
        so_many_at_a_time(players, most);
    }
}

fn so_many_at_a_time(players: u8, most: usize) {
    let (mut later, mut rammers, mut first, mut ever) = (0, 0, Vec::new(), 0);
    for seed in 0..24 {
        let mut s = with_rammers(seed, players, Scenario::Run, if seed % 2 == 0 { Place::Fair } else { Place::Bath });
        let (mut came, mut before) = (None, 0);
        for tick in 1..=(200 * 60u32) {
            // Spinning all the time, and nobody hurts them.
            s.world_mut().players.iter_mut().for_each(|p| (p.balance, p.shield) = (3, 1.0));
            let input = PlayerInput { mv: Vec2::ZERO, action: Some(Action::Spin { clockwise: true }), action_num: tick };
            s.step(&vec![input; players as usize]);
            let up = s.world().pieces.iter().filter(|p| p.kind == Rammer && p.shape == Shape::Whole).count();
            assert!(up <= most, "{up} at once with {players}, seed {seed} at {tick}");
            ever = ever.max(up);
            for e in s.events() {
                if let Event::Arrive { kind, .. } = e {
                    let t = tick as f32 / 60.0;
                    if *kind == Rammer && came.is_none() {
                        assert!((35.0..=45.1).contains(&t), "seed {seed}: the first at {t} s");
                        came = Some(t);
                    } else if came.is_some() && before < most {
                        // With as many up as may be, whoever comes is somebody else without any dice.
                        (later, rammers) = (later + 1, rammers + (*kind == Rammer) as usize);
                    }
                }
            }
            before = up;
        }
        first.push(came.unwrap_or_else(|| panic!("seed {seed}: nobody came")));
    }
    let share = rammers as f32 / later as f32;
    println!("{players}: the first at {first:.0?} s; then {rammers} of {later} who came while there was room for one: {share:.3}");
    assert_eq!(ever, most, "with {players}");
    assert!(first.iter().any(|&t| t < 38.0) && first.iter().any(|&t| t > 42.0));
    assert!(later > 200 && (0.08..0.21).contains(&share), "{rammers} of {later}");
    // Nobody ever gets to stand, so that all others come early: the first Rammer does not.
    for seed in 0..12 {
        let mut s = with_rammers(seed, players, Scenario::Run, Place::Fair);
        let mut others = 0;
        for tick in 1..=(46 * 60u32) {
            for p in s.world_mut().pieces.iter_mut().filter(|p| p.shape == Shape::Whole) {
                (p.shape, p.parts) = (Shape::Upper, TORSO);
            }
            wait(&mut s, FAR);
            let came: Vec<_> =
                s.events().iter().filter_map(|e| if let Event::Arrive { kind, .. } = e { Some(*kind) } else { None }).collect();
            if came.contains(&Rammer) {
                assert!((35 * 60..=45 * 60 + 6).contains(&tick) && others > 4, "seed {seed}: at {tick}, after {others} others");
                break;
            }
            others += came.len();
            assert!(tick < 46 * 60, "seed {seed}: it never came");
        }
    }
}

/// Rule 6: a second one does not get up while the first is about. Rule 7: with nobody about it does, with legs of its own kind and no others.
#[test]
fn halves_wait_for_the_one_who_is_up() {
    for up in [true, false] {
        let mut s = new(4, vec2(20.0, 13.4));
        let at = vec2(-20.0, -13.4);
        let body = in_pieces(&mut s, Rammer, &[(TORSO.without(ARM), at), (Parts::LEGS, at + vec2(1.0, 0.0)), (ARM, vec2(20.0, -13.4))]);
        in_pieces(
            &mut s,
            Shuffler,
            &[(ARM, at + vec2(-1.0, 0.0)), (TORSO.without(ARM), vec2(20.0, -13.4)), (Parts::LEGS, at + vec2(0.3, 0.3))],
        );
        let ours: Vec<PieceId> = s.world().pieces.iter().map(|p| p.id).collect();
        if up {
            lay(&mut s, Rammer, Parts::ALL, vec2(0.0, 0.0));
        }
        for _ in 0..(20 * 60) {
            hush(&mut s, &ours);
            wait(&mut s, vec2(20.0, 13.4));
            for p in s.world_mut().pieces.iter_mut().filter(|p| p.pos.x > 10.0 && ours.contains(&p.id)) {
                (p.mind, p.vel) = (Mind::Tripped { t: 0.0, total: 1e9 }, Vec2::ZERO);
            }
        }
        let p = find(&s, body);
        assert_eq!(p.parts.has(Parts::LEGS), !up, "another is up: {up}, it is {:?}", p.parts);
        let legs = s.world().pieces.iter().filter(|p| p.shape == Shape::Legs && p.kind == Shuffler).count();
        assert_eq!(legs, 1, "it has taken a Shuffler's");
        all_there(&s);
    }
}

/// Rule 7: with more than forty small parts about, an arm sets out for a Rammer's torso that lacks one, as it does for a Shuffler's, whoever's it is.
#[test]
fn it_mends_like_all_others() {
    for (body, arm) in [(Shuffler, Shuffler), (Rammer, Shuffler), (Shuffler, Rammer), (Rammer, Rammer)] {
        let mut s = new(7, vec2(20.0, 13.4));
        let body = awake(&mut s, body, TORSO.without(ARM), vec2(-20.0, -13.4));
        for k in 0..40 {
            lay(&mut s, ZombieKind::Boxer, Parts::LEG_L, vec2(14.0 + (k % 10) as f32 * 0.5, -14.5 + (k / 10) as f32 * 0.5));
        }
        let arm = awake(&mut s, arm, ARM, vec2(-16.0, -13.4));
        let ours: Vec<PieceId> = s.world().pieces.iter().map(|p| p.id).collect();
        let mut on_its_way = false;
        for _ in 0..(15 * 60) {
            hush(&mut s, &ours);
            wait(&mut s, vec2(20.0, 13.4));
            on_its_way |= s.homeward().any(|h| h == (arm, body));
        }
        let kinds = format!("{:?}", (find(&s, body).kind, on_its_way));
        assert!(on_its_way && find(&s, body).parts.has(ARM), "{kinds}: {:?}", find(&s, body).parts);
    }
}

/// Rule 6: a run and a slam take a place among those who attack at once: with two at it already nobody begins.
#[test]
fn they_count_as_attackers() {
    for (parts, dist) in [(Parts::ALL, 6.0), (Parts::LEGS, 4.0), (TORSO, 1.8)] {
        for others in 0..=2 {
            let me = TOP - vec2(0.0, dist);
            let mut s = new(4, me);
            for k in 0..others {
                let i = put(&mut s, Shuffler, HAND, FAR + vec2(k as f32, 0.0));
                s.world_mut().pieces[i].mind = Mind::WindUp { attack: AttackKind::AnkleGrab, t: 0.0, total: 1e9 };
            }
            let id = awake(&mut s, Rammer, parts, TOP);
            s.step(&[]);
            assert_eq!(winds_up(find(&s, id)).is_some(), others < 2, "{parts:?} with {others} others");
        }
    }
}

/// Rule 9: it sees the line 0.35 s after that has come to stand and the circle 0.35 s after it has appeared, and not before; then it leaves them.
#[test]
fn the_scripted_player_sees_as_late_as_a_person() {
    for (parts, attack, total, sees) in
        [(Parts::ALL, AttackKind::Ram, 1.4, 1.25), (Parts::LEGS, AttackKind::Ram, 1.0, 0.35), (TORSO, AttackKind::Slam, 1.2, 0.35)]
    {
        for seed in 0..40u64 {
            let me = vec2(0.0, 3.0);
            let way = geom::dir(seed as f32 * 0.7);
            let at = me - way * if attack == AttackKind::Slam { 1.5 } else { 4.5 };
            if !free(fair(0), at, 0.56) {
                continue;
            }
            let mut s = new(seed, me);
            let i = put(&mut s, Rammer, parts, at);
            // What it does in the very tick in which the line has stood for so long.
            let mut does = |t: f32| {
                let p = &mut s.world_mut().pieces[i];
                (p.aim, p.timer, p.timer2) = (geom::yaw_of(way), at.x, at.y);
                p.mind = Mind::WindUp { attack, t, total };
                Bot::new(0, seed, 1 << 30).input(s.world()).mv
            };
            let before = does(0.0);
            assert_eq!(does(sees - 0.02), before, "{attack:?} of {parts:?} at once");
            let after = does(sees + 0.02);
            let off = if attack == AttackKind::Slam { after.dot(way) } else { after.perp_dot(way).abs() };
            assert!(off > 0.5, "{attack:?} of {parts:?}, seed {seed}: it goes {after}, the line {way}");
        }
    }
}

/// Rule 9: played out, it is hit by few of them, and cuts the one that stands bent over.
#[test]
fn the_scripted_player_gets_the_better_of_it() {
    let (mut hit, mut all, mut cut) = (0, 0, 0);
    for seed in 0..120u64 {
        let me = vec2(0.0, 3.0 + (seed % 5) as f32);
        let from = me + geom::dir((seed % 7) as f32 * 0.4 - 1.2) * (5.0 + (seed % 6) as f32 * 0.9);
        if !ram_clear(&spare(from), me, fair(0)) {
            continue;
        }
        let mut s = new(seed, me);
        let id = awake(&mut s, Rammer, Parts::ALL, from);
        let mut bot = Bot::new(0, seed, 20);
        let (mut struck, mut apart) = (false, false);
        for _ in 0..300 {
            hush(&mut s, &[id]);
            let input = bot.input(s.world());
            s.step(&[input]);
            s.world_mut().players[0].balance = 3;
            struck |= hurts(&s) > 0;
            apart |= find(&s, id).shape == Shape::Upper;
        }
        (all, hit, cut) = (all + 1, hit + struck as usize, cut + apart as usize);
    }
    println!("{all} times one Rammer against the scripted player: {hit} times hurt, {cut} times cut in two within 5 s");
    assert!(all > 80 && hit * 4 < all && cut * 3 > all, "{all} {hit} {cut}");
    let (mut hit, mut all) = (0, 0);
    for seed in 0..60u64 {
        let (me, at) = (vec2(0.0, 3.0), vec2(0.0, 3.0) + geom::dir(seed as f32) * 1.6);
        let mut s = new(seed, me);
        let id = awake(&mut s, Rammer, TORSO, at);
        s.step(&[]);
        assert!(slam_of(find(&s, id)).is_some());
        // Only leaves: no strokes.
        let mut bot = Bot::new(0, seed, 20);
        for _ in 0..80 {
            hush(&mut s, &[id]);
            let input = PlayerInput { action: None, ..bot.input(s.world()) };
            s.step(&[input]);
            hit += hurts(&s);
        }
        all += 1;
    }
    println!("{hit} of {all} slams hit the scripted player");
    assert!(hit * 5 < all, "{hit} of {all}");
}

/// The same run twice is the same to the last bit, with everything a Rammer does in it.
#[test]
fn the_same_run_twice() {
    let play = || {
        let mut s = new(12, vec2(0.0, 3.0));
        let mut bot = Bot::new(0, 5, 20);
        let mut seen = String::new();
        for _ in 0..(120 * 60) {
            s.world_mut().players[0].balance = 3;
            let input = bot.input(s.world());
            s.step(&[input]);
            for e in s.events() {
                if matches!(e, Event::RamOver { .. } | Event::Flung { .. } | Event::Shoved { .. } | Event::Slammed { .. }) {
                    seen += &format!("{e:?}");
                }
            }
        }
        (format!("{:?}", s.world()), seen)
    };
    let (a, b) = (play(), play());
    assert!(a == b && a.1.contains("RamOver"), "{}", a.1.len());
}

/// How soon somebody who sets off now can be `far` metres away: the 0.12 s to full speed, then 6.2 m/s.
fn takes(far: f32) -> f32 {
    if far <= 0.0 {
        0.0
    } else if far < 0.372 {
        (2.0 * far * 0.12 / 6.2).sqrt()
    } else {
        0.12 + (far - 0.372) / 6.2
    }
}

/// The way out of somewhere for a samurai: from everywhere with a nav grid, to the nearest place where `out` holds. Gives how long it is and leads there.
struct WayOut {
    dist: std::collections::HashMap<(i32, i32), f32>,
    step: f32,
    origin: Vec2,
}

impl WayOut {
    fn new(ground: Ground, me: Vec2, out: impl Fn(Vec2) -> bool) -> WayOut {
        let step = 0.2;
        let mut dist = std::collections::HashMap::new();
        let rail = |at: Vec2| ground.arena.barriers.iter().any(|b| at.distance(at.clamp(b.min, b.max)) < 0.36);
        let open = |at: Vec2| free(ground, at, 0.35) && !rail(at);
        // From the outside in, over a square of 14 m about them.
        let mut heap = std::collections::BinaryHeap::new();
        let cell = |at: (i32, i32)| me + vec2(at.0 as f32, at.1 as f32) * step;
        let span = 35i32;
        let mut fine = std::collections::HashMap::new();
        for x in -span..=span {
            for y in -span..=span {
                let at = cell((x, y));
                if open(at) {
                    fine.insert((x, y), ());
                    if out(at) {
                        heap.push((std::cmp::Reverse(0u32), (x, y)));
                        dist.insert((x, y), 0.0);
                    }
                }
            }
        }
        while let Some((std::cmp::Reverse(d), at)) = heap.pop() {
            let d = d as f32 / 1e4;
            if d > dist[&at] + 1e-3 {
                continue;
            }
            for (dx, dy) in
                [(1, 0), (0, 1), (1, 1), (1, -1), (2, 1), (1, 2), (2, -1), (1, -2)].into_iter().flat_map(|(x, y)| [(x, y), (-x, -y)])
            {
                let next = (at.0 + dx, at.1 + dy);
                let half = cell(at).lerp(cell(next), 0.5);
                let far = d + vec2(dx as f32, dy as f32).length() * step;
                if fine.contains_key(&next) && open(half) && dist.get(&next).is_none_or(|&o| far < o - 1e-3) {
                    dist.insert(next, far);
                    heap.push((std::cmp::Reverse((far * 1e4) as u32), next));
                }
            }
        }
        WayOut { dist, step, origin: me }
    }

    fn from(&self, at: Vec2) -> Option<f32> {
        let c = ((at - self.origin) / self.step).round();
        self.dist.get(&(c.x as i32, c.y as i32)).copied()
    }

    /// Which way to run from here.
    fn way(&self, at: Vec2) -> Vec2 {
        let c = ((at - self.origin) / self.step).round();
        let c = (c.x as i32, c.y as i32);
        let near = (-3..=3).flat_map(|x| (-3..=3).map(move |y| (c.0 + x, c.1 + y)));
        let best = near.filter_map(|n| {
            let there = self.origin + vec2(n.0 as f32, n.1 as f32) * self.step;
            // Of those that are as good, the one furthest on: the nearest may lie to the side.
            Some((self.dist.get(&n)? + 0.97 * there.distance(at), there))
        });
        best.min_by(|a, b| a.0.total_cmp(&b.0)).map_or(Vec2::ZERO, |b| (b.1 - at).normalize_or_zero())
    }
}

/// Mark 5: from anywhere in the circle there is time to get out of it, for whoever moves off 0.35 s after it appears.
#[test]
fn there_is_time_to_leave_the_circle() {
    let mut rng = Rng::new(51);
    let (mut staged, mut out, mut none) = (0, 0, 0);
    while staged < 1000 {
        let fallen = if rng.below(2) == 0 { 0 } else { rng.below(16) as u8 };
        let ground = fair(fallen);
        let at = spot(&mut rng, ground, 0.41);
        let me = at + geom::dir(rng.range(-3.2, 3.2)) * 2.5 * rng.f32().sqrt();
        if !free(ground, me, 0.352) || ground.arena.barriers.iter().any(|b| me.distance(me.clamp(b.min, b.max)) < 0.36) {
            continue;
        }
        let out_of_it = |p: Vec2| p.distance(at) > 2.55;
        let ways = WayOut::new(ground, me, out_of_it);
        let mut s = new(rng.below(1 << 30) as u64, me);
        for (i, stall) in s.world_mut().stalls.iter_mut().enumerate() {
            *stall = if fallen & 1 << i != 0 { Stall::Down { left: 100.0 } } else { Stall::Up { rest: 100.0 } };
        }
        // Wound up just now, as if the samurai had been within 2 m a moment ago.
        let i = put(&mut s, Rammer, TORSO, at);
        let id = s.world().pieces[i].id;
        let p = &mut s.world_mut().pieces[i];
        (p.mind, p.timer, p.timer2) = (Mind::WindUp { attack: AttackKind::Slam, t: 0.0, total: 1.2 }, at.x, at.y);
        let enough = ways.from(me).is_some_and(|far| takes(far) <= 1.2 - 0.35);
        let (mut hurt, mut landed) = (false, false);
        for tick in 1..=80 {
            hush(&mut s, &[id]);
            let here = s.world().players[0].pos;
            let mv = if tick <= 21 || out_of_it(here) { Vec2::ZERO } else { ways.way(here) };
            s.step(&[PlayerInput { mv, action: None, action_num: 0 }]);
            hurt |= hurts(&s) > 0;
            landed |= s.events().iter().any(|e| matches!(e, Event::Slammed { .. }));
        }
        assert!(landed);
        if enough {
            staged += 1;
            out += !hurt as usize;
        } else {
            none += 1;
        }
    }
    println!("out of the circle in time: {out} of {staged}; {none} more places had no way out");
    assert_eq!(out, staged);
}

/// Mark 6: the same for the line, for whoever moves off 0.35 s after it stands. First where it aimed, then from anywhere on it.
#[test]
fn there_is_time_to_leave_the_line() {
    let mut rng = Rng::new(61);
    for anywhere in [false, true] {
        let (mut staged, mut out, mut none, mut none_near) = (0, 0, 0, 0);
        while staged < 1000 {
            let fallen = if rng.below(2) == 0 { 0 } else { rng.below(16) as u8 };
            let ground = fair(fallen);
            let from = spot(&mut rng, ground, 0.56);
            let aimed = from + geom::dir(rng.range(-3.2, 3.2)) * rng.range(4.0, 11.0);
            let rail = |at: Vec2| ground.arena.barriers.iter().any(|b| at.distance(at.clamp(b.min, b.max)) < 0.36);
            if !free(ground, aimed, 0.352) || rail(aimed) || !ram_clear(&spare(from), aimed, ground) {
                continue;
            }
            let mut s = new(rng.below(1 << 30) as u64, aimed);
            for (i, stall) in s.world_mut().stalls.iter_mut().enumerate() {
                *stall = if fallen & 1 << i != 0 { Stall::Down { left: 100.0 } } else { Stall::Up { rest: 100.0 } };
            }
            let id = awake(&mut s, Rammer, Parts::ALL, from);
            let mut line = None;
            while line.is_none() {
                hush(&mut s, &[id]);
                wait(&mut s, aimed);
                line = ram_of(find(&s, id), ground).filter(|r| r.stands);
                assert!(s.world().tick < 60, "{:?}", find(&s, id).mind);
            }
            let path = line.unwrap().path;
            let (end, long) = (path.points()[1], path.length());
            let way = (end - from) / long;
            let me = if anywhere { from + way * rng.range(0.0, long + 0.5) + way.perp() * rng.range(-0.9, 0.9) } else { aimed };
            if !free(ground, me, 0.352) || rail(me) {
                continue;
            }
            // Off it: nowhere near what it has yet to run.
            let off = |p: Vec2| p.distance(from + way * (p - from).dot(way).clamp(0.0, long)) > 0.95;
            let ways = WayOut::new(ground, me, off);
            // It touches them no sooner than this, standing where they are: 0.5 s after the line stands it sets off.
            let along = (me - from).dot(way);
            let reach = (0.81 - (me - from).perp_dot(way).powi(2)).max(0.0).sqrt();
            let left = 0.5 + ((along - reach) / 7.0).max(0.0) - 0.35;
            let enough = ways.from(me).is_some_and(|far| takes(far) <= left);
            let p = &mut s.world_mut().players[0];
            (p.pos, p.vel, p.shield, p.balance) = (me, Vec2::ZERO, 0.0, 3);
            let mut hurt = false;
            for tick in 1..=200 {
                hush(&mut s, &[id]);
                let here = s.world().players[0].pos;
                let mv = if tick <= 21 || off(here) { Vec2::ZERO } else { ways.way(here) };
                s.step(&[PlayerInput { mv, action: None, action_num: 0 }]);
                hurt |= hurts(&s) > 0;
                if !matches!(find(&s, id).mind, Mind::WindUp { .. } | Mind::Strike { .. }) {
                    break;
                }
            }
            if enough {
                staged += 1;
                out += !hurt as usize;
            } else {
                none += 1;
                none_near += (along < 2.0) as usize;
            }
        }
        println!("off the line in time, anywhere: {anywhere}: {out} of {staged}; {none} more places had no way out, {none_near} of them within 2 m of it");
        assert_eq!(out, staged, "anywhere: {anywhere}");
    }
}
