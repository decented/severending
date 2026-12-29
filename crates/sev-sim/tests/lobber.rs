//! The Lobber: every rule it has, with its numbers written out.

mod common;
use common::{act, all_there, check_world, in_pieces, put, side_by_side, still};
use glam::{vec2, Vec2};
use sev_sim::bot::Bot;
use sev_sim::tune::HOLD_HEIGHT;
use sev_sim::*;
use ZombieKind::{Lobber, Rammer, Shuffler};

const HAND: Parts = Parts::PALM_L.with(Parts::FINGERS_L);
const HAND_R: Parts = Parts::PALM_R.with(Parts::FINGERS_R);
const ARM: Parts = Parts::ARM_L.with(HAND);
const ARM_R: Parts = Parts::ARM_R.with(HAND_R);
const TORSO: Parts = Parts::ALL.without(Parts::LEGS);
/// Down the middle of the square, with nothing hard within 5 m to either side and nothing across for nine metres.
const TOP: Vec2 = vec2(0.0, 15.0);
/// Out of everybody's way.
const FAR: Vec2 = vec2(-21.0, -13.0);
/// How fast somebody goes who walks: a quarter of what the stick can do.
const WALK: f32 = 0.25;

/// So many samurai: the first at the top of the square, the others out of the way.
fn new(players: u8) -> Sim {
    let mut s = Sim::new(RunConfig { seed: 5, players, scenario: Scenario::Run, ..RunConfig::default() });
    for (k, p) in s.world_mut().players.iter_mut().enumerate() {
        p.pos = if k == 0 { TOP } else { FAR + vec2(k as f32, 0.0) };
    }
    s
}

fn awake(s: &mut Sim, kind: ZombieKind, parts: Parts, at: Vec2) -> PieceId {
    let i = put(s, kind, parts, at);
    let p = &mut s.world_mut().pieces[i];
    p.mind = Mind::Roam;
    p.id
}

fn lay(s: &mut Sim, parts: Parts, at: Vec2) -> PieceId {
    let i = put(s, Shuffler, parts, at);
    still(s, i);
    s.world().pieces[i].id
}

fn find(s: &Sim, id: PieceId) -> &Piece {
    s.world().pieces.iter().find(|p| p.id == id).expect("it is gone")
}

fn change(s: &mut Sim, id: PieceId, how: impl FnOnce(&mut Piece)) {
    how(s.world_mut().pieces.iter_mut().find(|p| p.id == id).expect("it is gone"));
}

/// One tick in which whoever is none of ours takes no part.
fn step(s: &mut Sim, ours: &[PieceId], inputs: &[PlayerInput]) {
    for p in s.world_mut().pieces.iter_mut().filter(|p| !ours.contains(&p.id)) {
        (p.mind, p.vel) = (Mind::Tripped { t: 0.0, total: 1e9 }, Vec2::ZERO);
    }
    s.step(inputs);
    sound(s);
}

/// What holds in every tick: whoever is carried has somebody who carries them, every circle has its part, in the hand or in the air, and no more circles
/// than there may be.
fn sound(s: &Sim) {
    let w = s.world();
    for c in &w.circles {
        let p = find(s, c.piece);
        match p.mind {
            Mind::Held { by } => assert_eq!(winds_up(find(s, by)), Some(AttackKind::Throw), "a circle of nobody who throws"),
            Mind::Thrown { .. } => assert!(c.lands > w.tick, "a circle that lasts too long"),
            _ => assert_eq!(p.shape, Shape::Upper, "a circle of {p:?}"),
        }
    }
    let thrown = w.circles.iter().filter(|c| find(s, c.piece).shape != Shape::Upper).count();
    let most = if w.players.iter().filter(|p| p.connected).count() < 2 { 1 } else { 2 };
    assert!(thrown <= most || w.players.iter().any(|p| !p.connected), "{thrown} circles");
    for p in &w.pieces {
        match p.mind {
            Mind::Held { by } => assert!(w.pieces.iter().any(|q| q.id == by), "carried by nobody"),
            Mind::Thrown { .. } => assert!(w.circles.iter().any(|c| c.piece == p.id), "in the air without a circle"),
            _ => {}
        }
    }
}

fn winds_up(p: &Piece) -> Option<AttackKind> {
    match p.mind {
        Mind::WindUp { attack, .. } => Some(attack),
        _ => None,
    }
}

fn is_held(s: &Sim, id: PieceId) -> bool {
    matches!(find(s, id).mind, Mind::Held { .. })
}

fn flies(s: &Sim, id: PieceId) -> bool {
    matches!(find(s, id).mind, Mind::Thrown { .. })
}

fn hurts(s: &Sim) -> Vec<u8> {
    s.events().iter().filter_map(|e| if let Event::Hurt { player, .. } = e { Some(*player) } else { None }).collect()
}

fn ring(s: &Sim, id: PieceId) -> Option<Circle> {
    s.world().circles.iter().find(|c| c.piece == id).copied()
}

/// How far a throw is to have come before a test begins.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Phase {
    Fetches,
    Holds,
    WindsUp,
    Flies,
}
const PHASES: [Phase; 4] = [Phase::Fetches, Phase::Holds, Phase::WindsUp, Phase::Flies];

/// A Lobber `far` below the first samurai and an arm beside it, played on to there. Nobody else is about.
fn staged(players: u8, far: f32, phase: Phase) -> (Sim, PieceId, PieceId) {
    let mut s = new(players);
    let at = TOP - vec2(0.0, far);
    let lobber = awake(&mut s, Lobber, Parts::ALL, at);
    let arm = lay(&mut s, ARM, at + vec2(2.5, 0.0));
    until(&mut s, &[lobber, arm], phase, lobber, arm);
    (s, lobber, arm)
}

fn until(s: &mut Sim, ours: &[PieceId], phase: Phase, lobber: PieceId, arm: PieceId) {
    for tick in 0..600 {
        step(s, ours, &[]);
        let there = match phase {
            Phase::Fetches => tick > 20,
            Phase::Holds => is_held(s, arm),
            Phase::WindsUp => winds_up(find(s, lobber)) == Some(AttackKind::Throw),
            Phase::Flies => flies(s, arm),
        };
        if there {
            return;
        }
    }
    panic!("it never {phase:?}: {:?} {:?}", find(s, lobber), find(s, arm));
}

/// Rule 1: the nearest arm or hand within 9 m, a torso within 4 m, and nothing else.
#[test]
fn it_fetches_the_nearest() {
    let fetched = |parts: Parts, things: &[(Parts, f32)]| {
        let mut s = new(1);
        s.world_mut().players[0].pos = FAR;
        let lobber = awake(&mut s, Lobber, parts, vec2(0.0, 14.0));
        let laid: Vec<_> = things.iter().map(|t| lay(&mut s, t.0, vec2(0.0, 14.0 - t.1))).collect();
        // Not so long that it has walked nearer to them on its way to the samurai.
        for _ in 0..360 {
            change(&mut s, lobber, |p| {
                if winds_up(p).is_some() {
                    p.mind = Mind::Roam
                }
            });
            let mut ours = laid.clone();
            ours.push(lobber);
            step(&mut s, &ours, &[]);
            if let Some(n) = laid.iter().position(|id| is_held(&s, *id)) {
                return Some(n);
            }
            if things.len() == 1 && things[0].1 > 4.0 && find(&s, lobber).pos.distance(vec2(0.0, 14.0)) < 0.4 {
                // It stays where it is until it has seen something.
                let far = things[0].1;
                change(&mut s, laid[0], |p| p.pos = vec2(0.0, 14.0 - far));
            }
        }
        None
    };
    assert_eq!(fetched(Parts::ALL, &[(ARM, 5.0), (HAND, 3.0), (ARM_R, 7.0)]), Some(1));
    for parts in [ARM, ARM_R, HAND, HAND_R] {
        assert_eq!(fetched(Parts::ALL, &[(parts, 3.0)]), Some(0), "{parts:?}");
    }
    for parts in [Parts::LEG_L, Parts::LEGS, TORSO] {
        assert_eq!(fetched(Parts::ALL, &[(parts, 3.0)]), None, "{parts:?}");
    }
    assert_eq!(fetched(TORSO, &[(HAND, 2.0)]), Some(0));
    assert_eq!(fetched(TORSO.without(ARM), &[(HAND, 2.0)]), Some(0));
    assert_eq!(fetched(TORSO.without(ARM).without(ARM_R), &[(HAND, 2.0)]), None);
    assert_eq!(fetched(Parts::ALL.without(ARM).without(ARM_R), &[(HAND, 2.0)]), None);
}

/// Rule 1: how near is near enough. It looks once in twelve ticks, and is held in its place until it has.
#[test]
fn it_sees_nine_metres_and_a_torso_four() {
    for (parts, far, sees) in [(Parts::ALL, 8.9, true), (Parts::ALL, 9.1, false), (TORSO, 3.9, true), (TORSO, 4.1, false)] {
        let mut s = new(1);
        // The samurai stands on one side, the arm lies on the other.
        let at = vec2(0.0, 5.5);
        s.world_mut().players[0].pos = at + vec2(0.0, 9.5);
        let lobber = awake(&mut s, Lobber, parts, at);
        let arm = lay(&mut s, HAND, at - vec2(0.0, far));
        for _ in 0..30 {
            step(&mut s, &[lobber, arm], &[]);
            change(&mut s, lobber, |p| p.pos = at);
        }
        assert_eq!(find(&s, lobber).vel.y < -0.3, sees, "{parts:?} at {far}: {:?}", find(&s, lobber).vel);
    }
}

/// Rule 1: it takes 0.4 s to pick something up, and after 12 s it has had enough of what it cannot reach.
#[test]
fn picking_up_and_giving_up() {
    let (mut s, lobber, arm) = staged(1, 6.0, Phase::Holds);
    let mut ticks = 1;
    while find(&s, arm).y < HOLD_HEIGHT - 1e-3 {
        step(&mut s, &[lobber, arm], &[]);
        ticks += 1;
    }
    assert!((23..=26).contains(&ticks), "{ticks}");

    // An arm that is always 5 m further on, the other way than the samurai.
    let mut s = new(1);
    let at = TOP - vec2(0.0, 4.0);
    let lobber = awake(&mut s, Lobber, Parts::ALL, at);
    let arm = lay(&mut s, ARM, at - vec2(0.0, 5.0));
    let mut gave_up = None;
    for tick in 1..=(14 * 60) {
        step(&mut s, &[lobber, arm], &[]);
        change(&mut s, lobber, |p| p.pos = at);
        if tick > 30 && gave_up.is_none() && find(&s, lobber).vel.y > 0.0 {
            gave_up = Some(tick as f32 / 60.0);
        }
    }
    let gave_up = gave_up.expect("it never gave up");
    assert!((12.0..12.6).contains(&gave_up), "{gave_up}");
}

/// Rule 1: what it is after or has does not go home and joins nothing, though the body it belongs to is right there.
#[test]
fn what_it_wants_joins_nothing() {
    let mut s = new(1);
    let at = TOP - vec2(0.0, 6.0);
    let lobber = awake(&mut s, Lobber, Parts::ALL, at);
    let body = in_pieces(&mut s, Shuffler, &[(Parts::ALL.without(ARM), at + vec2(3.0, 0.0)), (ARM, at + vec2(1.0, 0.0))]);
    let arm = s.world().pieces.last().unwrap().id;
    let mut held = 0;
    for _ in 0..240 {
        step(&mut s, &[lobber, body, arm], &[]);
        all_there(&s);
        let p = &mut s.world_mut().players[0];
        (p.pos, p.shield, p.balance) = (TOP, 1.0, 3);
        held += is_held(&s, arm) as usize;
    }
    assert!(held > 40, "{held}");
}

/// Rule 2: the spot stands from the first tick of the wind-up and is where the samurai was then, wherever they go. Rule 3: 1.2 s and 0.7 s later it is down,
/// and until then its place follows from where it began, from the spot and from the time alone, 3 m up at the most.
#[test]
fn the_throw() {
    for players in 1..=4 {
        let (mut s, lobber, arm) = staged(players, 6.0, Phase::WindsUp);
        let c = ring(&s, arm).expect("no circle in the first tick");
        assert_eq!((c.at, c.radius), (TOP, 0.9));
        let began = s.world().tick;
        assert_eq!(c.lands, began + 72 + 42);
        let (mut from, mut top, mut down) = (None, 0.0f32, None);
        for _ in 0..130 {
            let gone = s.world().tick - began;
            // Running off to the side at once.
            step(&mut s, &[lobber, arm], &[PlayerInput { mv: vec2(1.0, 0.0), ..PlayerInput::default() }]);
            assert!(hurts(&s).is_empty());
            let p = find(&s, arm);
            if s.events().iter().any(|e| matches!(e, Event::Thrown { .. })) {
                assert_eq!(gone + 1, 72);
                from = Some(p.pos);
                assert!((p.y - HOLD_HEIGHT).abs() < 0.02, "{}", p.y);
            }
            if s.events().iter().any(|e| matches!(e, Event::CameDown { piece, pos } if *piece == arm && pos.distance(TOP) < 0.01)) {
                down = Some(s.world().tick);
            }
            if let (true, Some(from)) = (flies(&s, arm), from) {
                let (at, y) = arc(from, TOP, 1.0 - (c.lands - s.world().tick) as f32 / 42.0);
                assert!(at.distance(p.pos) < 1e-4 && (y - p.y).abs() < 1e-4);
                top = top.max(p.y);
            }
            if down.is_none() {
                assert_eq!(ring(&s, arm), Some(c), "it moved");
            } else {
                assert_eq!(ring(&s, arm), None);
            }
        }
        assert_eq!(down, Some(c.lands), "with {players}");
        assert!((2.9..=3.05).contains(&top), "{top}");
    }
}

/// Rule 2: from 3 to 9 m, with nobody within 1.5 m of the samurai who could hold them up, and 5 s after its last throw.
#[test]
fn when_it_throws() {
    let throws = |far: f32, beside: Option<(Parts, f32)>| {
        let (mut s, lobber, arm) = staged(1, 6.0, Phase::Holds);
        for _ in 0..90 {
            shift(&mut s, lobber, arm, TOP - vec2(0.0, 6.0));
            // Too near to throw, until it has it up.
            s.world_mut().players[0].pos = TOP - vec2(0.0, 6.0 - 2.99);
            if find(&s, arm).y > 0.85 {
                break;
            }
            step(&mut s, &[lobber, arm], &[]);
        }
        let mut ours = vec![lobber, arm];
        if let Some((parts, d)) = beside {
            ours.push(lay(&mut s, parts, TOP + vec2(d, 0.0)));
        }
        for _ in 0..40 {
            let p = &mut s.world_mut().players[0];
            (p.pos, p.vel) = (TOP, Vec2::ZERO);
            shift(&mut s, lobber, arm, TOP - vec2(0.0, far));
            step(&mut s, &ours, &[]);
            if winds_up(find(&s, lobber)) == Some(AttackKind::Throw) {
                return true;
            }
        }
        false
    };
    assert_eq!([2.9, 3.1, 6.0, 8.9, 9.1].map(|far| throws(far, None)), [false, true, true, true, false]);
    for parts in [Parts::ALL, TORSO, Parts::LEGS] {
        assert_eq!([1.4, 1.6].map(|d| throws(6.0, Some((parts, d)))), [false, true], "{parts:?}");
    }
    assert!(throws(6.0, Some((HAND, 1.0))));

    let (mut s, lobber, arm) = staged(1, 6.0, Phase::WindsUp);
    let beside = find(&s, lobber).pos - vec2(0.0, 1.5);
    let second = lay(&mut s, ARM_R, beside);
    let (mut thrown, mut again) = (None, None);
    for _ in 0..(9 * 60) {
        let p = &mut s.world_mut().players[0];
        (p.pos, p.shield, p.balance) = (TOP, 1.0, 3);
        let ours: Vec<PieceId> = [lobber, second].into_iter().chain(flies_or_held(&s, arm)).collect();
        step(&mut s, &ours, &[]);
        for e in s.events() {
            match e {
                Event::Thrown { .. } if thrown.is_none() => thrown = Some(s.world().tick),
                Event::WindUp { piece, attack: AttackKind::Throw } if *piece == lobber && thrown.is_some() && again.is_none() => {
                    again = Some(s.world().tick)
                }
                _ => {}
            }
        }
    }
    let rest = again.expect("it threw once and no more") - thrown.unwrap();
    assert!((300..330).contains(&rest), "{rest}");
}

/// Puts a Lobber somewhere else, with what it holds.
fn shift(s: &mut Sim, lobber: PieceId, arm: PieceId, to: Vec2) {
    let by = to - find(s, lobber).pos;
    change(s, lobber, |p| (p.pos, p.vel) = (to, Vec2::ZERO));
    change(s, arm, |p| p.pos += by);
}

fn flies_or_held(s: &Sim, id: PieceId) -> Option<PieceId> {
    (is_held(s, id) || flies(s, id)).then_some(id)
}

/// Rule 4: whoever is in the circle in that tick loses one diamond, once, jumping, rolling or neither; nobody outside does, nor with a shield, nor any zombie.
#[test]
fn it_hurts_in_its_circle_once() {
    for players in 1..=4u8 {
        for far in [0.0, 0.5, 0.89, 0.91, 1.5] {
            for tries in [None, Some(Action::Jump), Some(Action::Roll)] {
                // A roll takes them on by a decimetre in the very tick it comes down: at the edge that says nothing.
                if tries == Some(Action::Roll) && (far - 0.9f32).abs() < 0.2 {
                    continue;
                }
                let (mut s, lobber, arm) = staged(players, 6.0, Phase::Flies);
                let c = ring(&s, arm).unwrap();
                // A zombie right in the middle of it.
                let bystander = put(&mut s, Shuffler, HAND_R, TOP);
                let bystander = s.world().pieces[bystander].id;
                let before = s.world().players.iter().map(|p| p.balance).collect::<Vec<_>>();
                let mut hit = Vec::new();
                while s.world().tick < c.lands + 60 {
                    let left = c.lands.saturating_sub(s.world().tick);
                    for k in 0..players as usize {
                        let p = &mut s.world_mut().players[k];
                        if left > 0 {
                            (p.pos, p.vel) = (TOP + geom::dir(k as f32 * 1.5) * far, Vec2::ZERO);
                        }
                    }
                    let input = tries.filter(|_| left == 14).map_or(PlayerInput::default(), |a| act(a, 1));
                    let ours = if left > 0 { vec![lobber, arm] } else { vec![] };
                    step(&mut s, &ours, &vec![input; players as usize]);
                    if left == 1 && tries.is_some() {
                        assert!(s.world().players[0].stance != Stance::Free);
                    }
                    if !hurts(&s).is_empty() {
                        assert_eq!(s.world().tick, c.lands);
                    }
                    hit.extend(hurts(&s));
                    assert!(s.events().iter().all(|e| !matches!(e, Event::Hurt { piece, .. } if *piece != arm)));
                }
                hit.sort();
                let all: Vec<u8> = (0..players).filter(|_| far <= 0.9).collect();
                assert_eq!(hit, all, "{players} at {far}, trying {tries:?}");
                for (p, b) in s.world().players.iter().zip(before) {
                    assert_eq!(p.balance, b - (far <= 0.9) as u8);
                }
                assert_eq!(find(&s, bystander).parts, HAND_R);
            }
        }
    }
    let (mut s, lobber, arm) = staged(1, 6.0, Phase::Flies);
    s.world_mut().players[0].shield = 2.0;
    let mut dodged = 0;
    for _ in 0..50 {
        step(&mut s, &[lobber, arm], &[]);
        dodged += s.events().iter().filter(|e| matches!(e, Event::Dodge { piece, .. } if *piece == arm)).count();
        assert!(hurts(&s).is_empty());
    }
    assert_eq!(dodged, 1);
}

/// Rule 4: what has come down tumbles for 0.6 s and is an arm like any other after that: it crawls, and can be fetched again.
#[test]
fn then_it_is_an_ordinary_part() {
    let (mut s, lobber, arm) = staged(1, 6.0, Phase::Flies);
    s.world_mut().players[0].pos = TOP + vec2(3.0, 0.0);
    while flies(&s, arm) {
        step(&mut s, &[lobber, arm], &[]);
    }
    let mut tumbles = 1;
    while matches!(find(&s, arm).mind, Mind::Tumble { .. }) {
        step(&mut s, &[arm], &[]);
        tumbles += 1;
    }
    assert!((35..=38).contains(&tumbles), "{tumbles}");
    assert_eq!((find(&s, arm).mind, find(&s, arm).parts), (Mind::Roam, ARM));
    // The Lobber has been out of it all that time.
    change(&mut s, lobber, |p| p.mind = Mind::Roam);
    let mut again = false;
    for _ in 0..600 {
        s.world_mut().players[0].pos = FAR;
        step(&mut s, &[lobber, arm], &[]);
        again |= is_held(&s, arm);
    }
    assert!(again);
}

/// Over heads, stalls and rails, and nobody on its way is touched.
#[test]
fn nothing_is_in_its_way() {
    let (mut s, lobber, arm) = staged(3, 8.0, Phase::Flies);
    let c = ring(&s, arm).unwrap();
    let from = find(&s, arm).pos;
    // One who swings right under it all the time, and one who stands there. Outside the circle.
    let mut num = 0;
    while s.world().tick < c.lands {
        num += 1;
        let share = 0.35;
        for k in [1, 2] {
            let p = &mut s.world_mut().players[k];
            (p.pos, p.vel) = (from.lerp(TOP, share + 0.2 * k as f32), Vec2::ZERO);
        }
        s.world_mut().players[0].pos = TOP + vec2(1.2, 0.0);
        let spin = act(Action::Spin { clockwise: true }, num);
        step(&mut s, &[lobber, arm], &[PlayerInput::default(), spin, PlayerInput::default()]);
        assert!(hurts(&s).is_empty() && find(&s, arm).parts == ARM);
    }
    assert!(s.events().iter().any(|e| matches!(e, Event::CameDown { .. })));
}

/// Leaving the middle of the circle at walking pace is always enough, in any direction and for everybody, a third of a second after it appears.
#[test]
fn walking_off_is_enough() {
    let jobs: Vec<(u8, u32)> = (1..=4).flat_map(|n| (0..16).map(move |d| (n, d))).collect();
    let left = side_by_side(&jobs, |(players, way)| {
        let (mut s, lobber, arm) = staged(players, 5.0, Phase::WindsUp);
        let c = ring(&s, arm).unwrap();
        for k in 1..players as usize {
            s.world_mut().players[k].pos = TOP;
        }
        let mv = geom::dir(way as f32 * std::f32::consts::TAU / 16.0) * WALK;
        let mut out = None;
        while s.world().tick < c.lands {
            let sees = s.world().tick >= c.lands - 114 + 21;
            let input = PlayerInput { mv: if sees { mv } else { Vec2::ZERO }, ..PlayerInput::default() };
            step(&mut s, &[lobber, arm], &vec![input; players as usize]);
            assert!(hurts(&s).is_empty(), "{players} going {mv}");
            if out.is_none() && s.world().players.iter().all(|p| p.pos.distance(c.at) > 0.9) {
                out = Some(c.lands - s.world().tick);
            }
        }
        out.expect("it was not left in time")
    });
    println!("ticks to spare: {} at the least of {}", left.iter().min().unwrap(), left.len());
}

/// Rule 5: a blow at any time before it lets go, and the arm falls where it is and the circle is gone in the same tick. In the air it flies on.
#[test]
fn a_blow_ends_it() {
    for phase in PHASES {
        for again in [0, 5, 40] {
            let (mut s, lobber, arm) = staged(1, 6.0, phase);
            for _ in 0..again {
                step(&mut s, &[lobber, arm], &[]);
            }
            let (at, c, was) = (find(&s, lobber).pos, ring(&s, arm), find(&s, arm).clone());
            let air = matches!(was.mind, Mind::Thrown { .. });
            // The samurai is suddenly right beside it.
            let away = if phase == Phase::Fetches { vec2(-1.4, 0.0) } else { vec2(0.0, 1.4) };
            s.world_mut().players[0].pos = at + away;
            s.world_mut().players[0].yaw = geom::yaw_of(-away);
            let mut hit = false;
            for n in 0..40 {
                let input = if n == 0 { act(Action::Slash(Swing::Left), 1) } else { PlayerInput::default() };
                let (circle, held) = (ring(&s, arm).is_some(), is_held(&s, arm));
                step(&mut s, &[lobber, arm], &[input]);
                hit = s.events().iter().any(|e| matches!(e, Event::Cut { kept, .. } if *kept == lobber));
                if hit {
                    if !air && !matches!(find(&s, arm).mind, Mind::Thrown { .. }) {
                        assert!(ring(&s, arm).is_none() && !is_held(&s, arm), "{phase:?} {again} {circle} {held}: {:?}", find(&s, arm));
                    }
                    break;
                }
            }
            assert!(hit, "{phase:?} {again}: the blade met nothing");
            assert_eq!(s.world().pieces.iter().filter(|p| p.id == arm).count(), 1);
            if let (true, Some(c)) = (air, c.filter(|c| c.lands > s.world().tick)) {
                assert_eq!(ring(&s, arm), Some(c));
                while s.world().tick < c.lands {
                    step(&mut s, &[lobber, arm], &[]);
                }
                assert!(find(&s, arm).pos.distance(c.at) < 0.01);
            } else if !air {
                for _ in 0..60 {
                    step(&mut s, &[arm], &[]);
                    assert!(ring(&s, arm).is_none() && !flies(&s, arm));
                }
                assert!(find(&s, arm).y < 0.01);
            }
        }
    }
}

/// The same when it falls into the water, and when a Rammer runs into it.
#[test]
fn water_and_a_rammer_end_it() {
    for phase in PHASES {
        let (mut s, lobber, arm) = staged(2, 6.0, phase);
        let c = ring(&s, arm);
        change(&mut s, lobber, |p| p.mind = Mind::Away { t: 0.0, total: 2.0 });
        step(&mut s, &[lobber, arm], &[]);
        assert_eq!((ring(&s, arm), flies(&s, arm), is_held(&s, arm)), (c.filter(|_| phase == Phase::Flies), phase == Phase::Flies, false));
    }
    let mut seen = [0; 4];
    for wait in (0..260).step_by(6) {
        let mut s = new(1);
        let at = TOP - vec2(0.0, 5.0);
        let rammer = awake(&mut s, Rammer, Parts::ALL, TOP - vec2(0.0, 8.5));
        change(&mut s, rammer, |p| p.mind = Mind::Tripped { t: 0.0, total: 0.02 + wait as f32 / 60.0 });
        let lobber = awake(&mut s, Lobber, Parts::ALL, at);
        let arm = lay(&mut s, ARM, at + vec2(1.4, 0.0));
        let mut before = None;
        for _ in 0..600 {
            let p = &mut s.world_mut().players[0];
            (p.pos, p.vel, p.shield, p.balance) = (TOP, Vec2::ZERO, 1.0, 3);
            let c = ring(&s, arm);
            step(&mut s, &[rammer, lobber, arm], &[]);
            if s.events().iter().any(|e| matches!(e, Event::Flung { piece, .. } if *piece == lobber)) {
                let now = (ring(&s, arm), flies(&s, arm), is_held(&s, arm));
                let n = match before {
                    Some(Mind::Held { .. }) if c.is_some() => 2,
                    Some(Mind::Held { .. }) => 1,
                    Some(Mind::Thrown { .. }) => 3,
                    _ => 0,
                };
                seen[n] += 1;
                if n == 3 {
                    assert!(now.0 == c.filter(|c| c.lands > s.world().tick), "{now:?}");
                } else {
                    assert!(now == (None, false, false) || flies(&s, arm), "{n}: {now:?}");
                }
                break;
            }
            before = Some(find(&s, arm).mind);
        }
    }
    println!("flung as it fetched, held, wound up, had thrown: {seen:?}");
    assert!(seen.iter().all(|n| *n > 0));
}

/// Rule 6: nearer than 3 m it steps back with its load, for 2 s at the most, then drops it and swats like a Shuffler.
#[test]
fn too_near_it_steps_back() {
    let (mut s, lobber, arm) = staged(1, 6.0, Phase::Holds);
    let (mut back, mut dropped, mut swats) = (0, None, None);
    for tick in 0..400 {
        let at = find(&s, lobber).pos;
        let p = &mut s.world_mut().players[0];
        // Always at its heels.
        (p.pos, p.vel, p.shield, p.balance) = (at + vec2(0.0, if dropped.is_none() { 2.0 } else { 1.2 }), Vec2::ZERO, 1.0, 3);
        step(&mut s, &[lobber, arm], &[]);
        back += (find(&s, lobber).pos.y < at.y - 1e-4 && dropped.is_none()) as u32;
        // What it does without a load is a Shuffler's.
        assert!(dropped.is_some() || find(&s, lobber).vel.length() < 1.701, "faster than it walks: {}", find(&s, lobber).vel.length());
        if dropped.is_none() && !is_held(&s, arm) {
            dropped = Some(tick);
        }
        match winds_up(find(&s, lobber)) {
            Some(AttackKind::Throw) => panic!("it threw from two metres"),
            Some(AttackKind::Swat) if swats.is_none() => swats = Some(tick),
            _ => {}
        }
    }
    let dropped = dropped.expect("it kept it");
    assert!((118..=124).contains(&dropped) && back > 60, "{dropped} {back}");
    assert!(swats.is_some_and(|t| t > dropped && t < dropped + 150), "{swats:?}");
}

/// Rule 6: with nothing about it walks up and swats. Rule 7: without arms and in small parts it is what a Shuffler is.
#[test]
fn else_it_is_a_shuffler() {
    for parts in
        [Parts::ALL, TORSO.without(ARM).without(ARM_R), Parts::LEGS, Parts::LEG_L, ARM, HAND, Parts::ALL.without(ARM).without(ARM_R)]
    {
        let film = |kind: ZombieKind| {
            let mut s = new(1);
            let id = awake(&mut s, kind, parts, TOP - vec2(0.0, 3.0));
            let mut attacks = Vec::new();
            for _ in 0..600 {
                let p = &mut s.world_mut().players[0];
                (p.pos, p.vel, p.shield, p.balance) = (TOP, Vec2::ZERO, 1.0, 3);
                step(&mut s, &[id], &[]);
                attacks.extend(s.events().iter().filter_map(|e| match e {
                    Event::WindUp { piece, attack } if *piece == id => Some((s.world().tick, *attack)),
                    _ => None,
                }));
            }
            attacks
        };
        let (lobber, shuffler) = (film(Lobber), film(Shuffler));
        assert!(!lobber.is_empty(), "{parts:?} does nothing");
        assert_eq!(lobber, shuffler, "{parts:?}");
    }
}

/// Rule 7: a torso with an arm throws as well.
#[test]
fn a_torso_throws_as_well() {
    for parts in [TORSO, TORSO.without(ARM), TORSO.without(ARM_R)] {
        let mut s = new(1);
        let at = TOP - vec2(0.0, 6.0);
        let lobber = awake(&mut s, Lobber, parts, at);
        let arm = lay(&mut s, HAND, at + vec2(2.0, 0.0));
        until(&mut s, &[lobber, arm], Phase::Flies, lobber, arm);
        let c = ring(&s, arm).unwrap();
        while s.world().tick < c.lands {
            step(&mut s, &[lobber, arm], &[]);
        }
        assert_eq!(hurts(&s), [0], "{parts:?}");
    }
}

/// Rule 8 and what was added to it: so many with a load, so many circles, and never two for the same samurai.
#[test]
fn how_many_at_once() {
    for (players, most) in [(1u8, 1), (2, 2), (3, 2), (4, 2)] {
        let mut s = new(players);
        let mut ours = Vec::new();
        for n in 0..4 {
            let at = TOP - vec2(4.5 - 3.0 * n as f32, 6.0);
            ours.push(awake(&mut s, Lobber, Parts::ALL, at));
            ours.push(lay(&mut s, ARM, at - vec2(0.0, 1.5)));
        }
        let (mut loads, mut circles) = (0, 0);
        for _ in 0..(20 * 60) {
            for (k, p) in s.world_mut().players.iter_mut().enumerate() {
                (p.pos, p.vel, p.shield, p.balance) = (TOP + vec2(k as f32 * 2.0 - 3.0, 0.0), Vec2::ZERO, 1.0, 3);
            }
            step(&mut s, &ours, &[]);
            let w = s.world();
            loads = loads.max(w.pieces.iter().filter(|p| matches!(p.mind, Mind::Held { .. })).count());
            circles = circles.max(w.circles.len());
            if let [a, b] = w.circles[..] {
                assert!(a.at.distance(b.at) > 1.0, "two for the same samurai");
            }
        }
        assert_eq!((loads, circles), (most, most), "with {players}");
    }
}

/// Its samurai goes down or leaves: whatever it was about, the arm is there once and nothing is stuck.
#[test]
fn its_samurai_is_gone() {
    for phase in PHASES {
        for (players, leaves) in [(1u8, false), (2, false), (2, true), (3, true)] {
            let (mut s, lobber, arm) = staged(players, 6.0, phase);
            let c = ring(&s, arm);
            if leaves {
                s.set_here(0, false);
            } else {
                s.world_mut().players[0].stance = Stance::Down { t: 0.0 };
                s.world_mut().players[0].balance = 0;
            }
            let mut came_down = false;
            for _ in 0..150 {
                step(&mut s, &[lobber, arm], &[]);
                assert_eq!(s.world().pieces.iter().filter(|p| p.id == arm).count(), 1);
                assert!(hurts(&s).is_empty());
                came_down |= s.events().iter().any(|e| matches!(e, Event::CameDown { .. }));
            }
            if phase == Phase::Flies {
                assert!(came_down && c.is_some(), "it flies on");
            }
            assert!(!flies(&s, arm) || players > 1, "{phase:?} {players} {leaves}");
        }
    }
}

/// Somebody cuts the arm it is after, and there is no other: it is a Shuffler then.
#[test]
fn what_it_is_after_is_cut() {
    let (mut s, lobber, arm) = staged(1, 6.0, Phase::Fetches);
    let at = find(&s, arm).pos;
    s.world_mut().players[0].pos = at + vec2(0.0, 1.2);
    s.world_mut().players[0].yaw = geom::yaw_of(vec2(0.0, -1.0));
    let mut num = 0;
    let mut met = false;
    for n in 0..90 {
        change(&mut s, lobber, |p| p.pos.x = p.pos.x.min(at.x - 1.6));
        num += (n % 30 == 0) as u32;
        let input = if n % 30 == 0 { act(Action::Slash(Swing::DownLeft), num) } else { PlayerInput::default() };
        step(&mut s, &[lobber, arm], &[input]);
        met |= s.events().iter().any(|e| matches!(e, Event::Cut { .. } | Event::Bat { .. }));
        assert!(s.world().pieces.iter().filter(|p| p.id == arm).count() <= 1);
        if met {
            break;
        }
    }
    assert!(met, "the blade met nothing");
}

/// Games by the scripted player with Lobbers in them: every part is there once in every tick, nothing is stuck, whatever happens to whoever throws, and
/// right through the end of a night. Players leave as well.
#[test]
fn nothing_is_lost_or_doubled() {
    let mut jobs = Vec::new();
    for place in [Place::Fair, Place::Bath] {
        for scenario in [Scenario::Run, Scenario::Night] {
            jobs.extend((1..=4u8).map(|players| (place, scenario, players)));
        }
    }
    let told = side_by_side(&jobs, |(place, scenario, players)| {
        let mut s = Sim::new(RunConfig { seed: 90 + players as u64, players, scenario, place, ..RunConfig::default() });
        let mut bots: Vec<Bot> = (0..players).map(|k| Bot::new(k as usize, 7 + k as u64, 12)).collect();
        let mut held = std::collections::HashMap::<PieceId, u32>::new();
        let (mut thrown, mut came_down, mut lobbers) = (0, 0, 0);
        for tick in 0..(5 * 60 * 60 + 600) {
            let inputs: Vec<PlayerInput> = bots.iter_mut().map(|b| b.input(s.world())).collect();
            // More of them than come by themselves: a Shuffler becomes one if there is none.
            let none = s.world().pieces.iter().all(|p| p.kind != Lobber || p.shape != Shape::Whole);
            if tick % 300 == 0 && none {
                let whole = |p: &&mut Piece| (p.parts, p.kind, p.mind) == (Parts::ALL, Shuffler, Mind::Roam);
                if let Some(p) = s.world_mut().pieces.iter_mut().find(whole) {
                    (p.kind, p.legs) = (Lobber, Lobber);
                }
            }
            if tick == 6000 && players > 2 {
                s.set_here(2, false);
            }
            for p in s.world_mut().players.iter_mut().filter(|p| p.balance > 0) {
                p.balance = 3;
            }
            s.step(&inputs);
            sound(&s);
            if tick % 7 == 0 {
                all_there(&s);
                check_world(&s);
            }
            for e in s.events() {
                match e {
                    Event::Thrown { .. } => thrown += 1,
                    Event::CameDown { .. } => came_down += 1,
                    Event::Arrive { kind: Lobber, .. } => lobbers += 1,
                    _ => {}
                }
            }
            for p in &s.world().pieces {
                let n = held.entry(p.id).or_default();
                *n = if matches!(p.mind, Mind::Held { .. }) { *n + 1 } else { 0 };
                assert!(*n < 40 * 60, "{} has been carried for 40 s", p.id);
            }
        }
        let air = s.world().pieces.iter().filter(|p| matches!(p.mind, Mind::Thrown { .. })).count();
        assert_eq!(thrown, came_down + air);
        println!("{place:?} {scenario:?} {players}: {lobbers} came, {thrown} thrown");
        thrown
    });
    assert!(told.iter().sum::<usize>() > 60, "{told:?}");
}

/// Rule 9: in Endless and the nights at the fair and in the Bathhouse, and nowhere else; the first 60 to 75 s in.
#[test]
fn where_and_when_they_come() {
    use Scenario::*;
    let mut jobs = Vec::new();
    for place in [Place::Fair, Place::Bath, Place::Snow] {
        for scenario in [Run, Night, Tryout, FirstMinute, Quiet, Stress] {
            if scenario != Tryout || place == Place::Fair {
                jobs.extend([1u64, 2].map(|seed| (place, scenario, seed)));
            }
        }
    }
    side_by_side(&jobs, |(place, scenario, seed)| {
        for kept_out in [false, true] {
            let mut s = Sim::new(RunConfig { seed, players: 1 + seed as u8 % 4, scenario, place, ..RunConfig::default() });
            if kept_out {
                s.keep_lobbers_out();
            }
            let mut first = None;
            for tick in 1..=(80 * 60u32) {
                s.world_mut().players.iter_mut().for_each(|p| (p.balance, p.shield) = (3, 1.0));
                s.step(&[]);
                if first.is_none() && s.events().iter().any(|e| matches!(e, Event::Arrive { kind: Lobber, .. })) {
                    first = Some(tick as f32 / 60.0);
                }
            }
            let come = !kept_out && place != Place::Snow && matches!(scenario, Run | Night);
            assert_eq!(first.is_some(), come, "{scenario:?} in {place:?}: {first:?}");
            assert!(first.is_none_or(|t| (60.0..=75.2).contains(&t)), "{first:?}");
        }
    });
}

/// Rule 9: then one in eight of those who come while there is room for one, and no more on their feet than there may be.
#[test]
fn one_in_eight() {
    for (players, most) in [(1u8, 1), (2, 2), (4, 2)] {
        let seeds: Vec<u64> = (0..12).collect();
        // First as they are, then with each a Shuffler as soon as it is in: there is room for the next one then.
        let jobs: Vec<(u64, bool)> = seeds.iter().flat_map(|&n| [(n, false), (n, true)]).collect();
        let counts = side_by_side(&jobs, |(seed, change)| {
            let place = if seed % 2 == 0 { Place::Fair } else { Place::Bath };
            let mut s = Sim::new(RunConfig { seed, players, scenario: Scenario::Run, place, ..RunConfig::default() });
            let (mut first, mut before, mut later, mut lobbers, mut ever) = (false, 0, 0, 0, 0);
            for tick in 1..=(240 * 60u32) {
                s.world_mut().players.iter_mut().for_each(|p| (p.balance, p.shield) = (3, 1.0));
                let spin = PlayerInput { mv: Vec2::ZERO, action: Some(Action::Spin { clockwise: true }), action_num: tick };
                s.step(&vec![spin; players as usize]);
                let up = s.world().pieces.iter().filter(|p| p.kind == Lobber && p.shape == Shape::Whole).count();
                assert!(up <= most, "{up} at once with {players}, seed {seed}");
                ever = ever.max(up);
                for e in s.events() {
                    if let Event::Arrive { kind, .. } = e {
                        if first && before < most {
                            (later, lobbers) = (later + 1, lobbers + (*kind == Lobber) as usize);
                        }
                        first |= *kind == Lobber;
                    }
                }
                if change {
                    for p in s.world_mut().pieces.iter_mut().filter(|p| p.kind == Lobber && p.mind == Mind::Roam) {
                        (p.kind, p.legs) = (Shuffler, Shuffler);
                    }
                }
                before = up;
            }
            (later, lobbers, ever)
        });
        let sum = counts.iter().fold((0, 0, 0), |a, c| (a.0 + c.0, a.1 + c.1, a.2.max(c.2)));
        println!("{players}: {} of {} were Lobbers, {} at once", sum.1, sum.0, sum.2);
        assert_eq!(sum.2, most);
        assert!((0.07..0.19).contains(&(sum.1 as f32 / sum.0 as f32)), "{sum:?}");
    }
}

/// Without a random number that is not its own: the same twice.
#[test]
fn the_same_run_twice() {
    let play = || {
        let mut s = Sim::new(RunConfig { seed: 3, players: 2, scenario: Scenario::Run, ..RunConfig::default() });
        let mut bots = [Bot::new(0, 1, 12), Bot::new(1, 2, 12)];
        for _ in 0..(150 * 60) {
            let inputs = bots.each_mut().map(|b| b.input(s.world()));
            s.world_mut().players.iter_mut().for_each(|p| p.balance = 3);
            s.step(&inputs);
        }
        format!("{:?}", s.world())
    };
    assert_eq!(play(), play());
}
