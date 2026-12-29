//! On a full floor small parts run home instead of crumbling. Every rule of it, with its numbers written out.

mod common;
use common::{all_there, at_the_nearest, fair, free, in_pieces, put, spot, still, strike};
use glam::{vec2, Vec2};
use sev_sim::rng::Rng;
use sev_sim::*;
use std::collections::{BTreeMap, BTreeSet};

const ARM: Parts = Parts::ARM_L.with(HAND);
const HAND: Parts = Parts::PALM_L.with(Parts::FINGERS_L);
const ARM_R: Parts = Parts::ARM_R.with(HAND_R);
const HAND_R: Parts = Parts::PALM_R.with(Parts::FINGERS_R);
const ME: Vec2 = vec2(0.0, 13.0);
/// So many small parts may lie about, and with those on their way or waiting for a home there are no more than so many.
const FLOOR: usize = 40;
const FULL: usize = 56;
/// Furthest from there, and out of everybody's way.
const FAR: Vec2 = vec2(-21.0, -13.0);

fn new(seed: u64, me: Vec2) -> Sim {
    let mut s = Sim::new(RunConfig { seed, scenario: Scenario::Run, ..RunConfig::default() });
    s.world_mut().players[0].pos = me;
    s
}

/// So many small parts that count and do nothing else: left legs of Boxers, for which there is no right one anywhere.
fn fill(s: &mut Sim, n: usize) {
    for k in 0..n {
        let at = vec2(20.0 + (k % 6) as f32 * 0.5, -14.5 + (k / 6) as f32 * 0.5);
        let i = put(s, ZombieKind::Boxer, Parts::LEG_L, at);
        still(s, i);
    }
}

/// One more piece that lies still. Returns its name.
fn lay(s: &mut Sim, kind: ZombieKind, parts: Parts, at: Vec2) -> PieceId {
    let i = put(s, kind, parts, at);
    still(s, i);
    s.world().pieces[i].id
}

/// One tick with the samurai standing at `me`, whom nobody can hurt.
fn wait(s: &mut Sim, me: Vec2) {
    let p = &mut s.world_mut().players[0];
    (p.pos, p.vel, p.balance, p.shield) = (me, Vec2::ZERO, 3, 1.0);
    s.step(&[]);
}

fn find(s: &Sim, id: PieceId) -> Option<&Piece> {
    s.world().pieces.iter().find(|p| p.id == id)
}

fn free_to_go(s: &mut Sim, id: PieceId) {
    s.world_mut().pieces.iter_mut().find(|p| p.id == id).unwrap().mind = Mind::Roam;
}

/// Everybody on the way, and to whom.
fn going(s: &Sim) -> Vec<(PieceId, PieceId)> {
    s.homeward().collect()
}

fn is_small(p: &Piece) -> bool {
    !matches!(p.shape, Shape::Whole | Shape::Upper | Shape::Legs)
}

fn small(s: &Sim) -> usize {
    s.world().pieces.iter().filter(|p| is_small(p)).count()
}

/// Rule 1: What a cut goes through lies there for 2 s, both halves of it: it neither leaves nor crumbles, however full the floor is.
#[test]
fn what_is_cut_lies_for_two_seconds() {
    use Parts as P;
    // What is struck, how, how many small parts there are besides, whether there is a home, and how many of the two halves are off then.
    for (parts, action, others, home, off) in [
        (P::ALL, Action::Slash(Swing::UpLeft), FLOOR, true, 1),
        (P::ALL, Action::Slash(Swing::UpLeft), FULL, false, 1),
        (P::LEGS, Action::Slash(Swing::Left), FLOOR - 1, true, 1),
        (P::LEGS, Action::Slash(Swing::Left), FLOOR, true, 2),
        (ARM, Action::Slash(Swing::Left), FLOOR, true, 2),
        (ARM, Action::Slash(Swing::Left), FULL - 1, false, 1),
    ] {
        let mut s = new(1, ME);
        // Homes for whatever comes of it: bodies and bare arms, and legs that are busy for good and so stay where they are.
        let mut homes = 0;
        if home {
            for lacks in [ARM, ARM_R] {
                lay(&mut s, ZombieKind::Sprinter, P::HEAD_TORSO.with(ARM).with(ARM_R).without(lacks), FAR);
                lay(&mut s, ZombieKind::Sprinter, P::ALL.without(lacks).with(Parts(lacks.0 & P::ARM_L.with(P::ARM_R).0)), FAR);
            }
            if parts == P::LEGS {
                for leg in [P::LEG_L, P::LEG_R] {
                    let i = put(&mut s, ZombieKind::Shuffler, leg, FAR);
                    s.world_mut().pieces[i].mind = Mind::WindUp { attack: AttackKind::Trip, t: 0.0, total: 1e9 };
                    homes += 1;
                }
            }
        }
        fill(&mut s, others - homes);
        put(&mut s, ZombieKind::Shuffler, parts, ME + vec2(0.0, -1.7));
        let Event::Cut { kept, loose, .. } = strike(&mut s, action) else { panic!("{parts:?} is not cut") };
        let when = s.world().tick;
        // They stay down: whoever gets up attacks, and then it stays for longer.
        for i in 0..s.world().pieces.len() {
            if [kept, loose].contains(&s.world().pieces[i].id) {
                still(&mut s, i);
            }
        }
        let mut gone = BTreeSet::new();
        for _ in 0..200 {
            let after = s.world().tick - when;
            let dust = s.events().iter().filter_map(|e| if let Event::Crumbled { piece, .. } = e { Some(*piece) } else { None });
            for id in dust.chain(going(&s).into_iter().map(|g| g.0)) {
                if gone.insert(id) {
                    assert!(id == kept || id == loose, "{id} of {parts:?} has gone");
                    assert!((120..=121).contains(&after), "{parts:?} with {others} others: gone after {after} ticks");
                }
            }
            wait(&mut s, ME);
        }
        assert_eq!(gone.len(), off, "{parts:?} with {others} others");
    }
}

/// Rule 2: With more than forty small parts about, the one that has lain longest goes, then the next, one a tick, until forty are left that are not on
/// their way: legs like all others, but none that is attacking and none that is in a couple.
#[test]
fn beyond_the_limit_the_longest_lying_goes() {
    use Parts as P;
    use ZombieKind::{Shuffler, Sprinter};
    let homes = |s: &mut Sim, n: usize| {
        for k in 0..n {
            lay(s, Sprinter, P::ALL.without(ARM), FAR + vec2(k as f32 * 0.9, 0.0));
        }
    };
    let near = |k: usize| vec2(8.0 + k as f32 * 0.8, 14.0);
    // Forty and no more: nobody goes. Then four too many, which go one a tick, in the order in which they came to lie there.
    for (many, off) in [(4, 0), (8, 4)] {
        let mut s = new(1, ME);
        homes(&mut s, 8);
        let arms: Vec<PieceId> = (0..many).map(|k| lay(&mut s, Shuffler, ARM, near(k))).collect();
        fill(&mut s, FLOOR - 4);
        for k in 0..60 {
            wait(&mut s, ME);
            let gone: Vec<PieceId> = going(&s).iter().map(|g| g.0).collect();
            assert_eq!(gone, arms[..off.min(k + 1)], "after {} ticks", k + 1);
        }
        assert_eq!(small(&s) - going(&s).len(), FLOOR);
    }
    // One of them winds up, one strikes: the next two go in their place. And a leg goes like all others, to its mate.
    let mut s = new(1, ME);
    homes(&mut s, 6);
    let ids: Vec<PieceId> = [ARM, HAND, ARM, P::LEG_L, ARM].iter().enumerate().map(|(k, &p)| lay(&mut s, Shuffler, p, near(k))).collect();
    let mate = lay(&mut s, Shuffler, P::LEG_R, FAR);
    lay(&mut s, Shuffler, P::ALL.without(HAND), FAR);
    fill(&mut s, FLOOR - 4);
    for (id, mind) in [
        (ids[0], Mind::WindUp { attack: AttackKind::ArmSwing, t: 0.0, total: 1e9 }),
        (ids[1], Mind::Strike { attack: AttackKind::AnkleGrab, t: 0.0, total: 1e9 }),
    ] {
        s.world_mut().pieces.iter_mut().find(|p| p.id == id).unwrap().mind = mind;
    }
    (0..20).for_each(|_| wait(&mut s, ME));
    assert_eq!(going(&s).iter().map(|g| g.0).collect::<Vec<_>>(), [ids[2], ids[3]]);
    assert_eq!(going(&s)[1].1, mate);
    // Its mate is waited for, so it stays, though it has lain longest now and another left one lies about.
    let mut s = new(1, ME);
    let legs = [(P::LEG_L, near(0)), (P::LEG_R, FAR), (P::LEG_L, FAR + vec2(3.0, 0.0))].map(|(p, at)| lay(&mut s, Shuffler, p, at));
    fill(&mut s, FLOOR - 1);
    (0..20).for_each(|_| wait(&mut s, ME));
    assert_eq!(going(&s), [(legs[0], legs[1])]);
}

/// Rule 2: What counts is since when it has lain there, not its number: a leg cut from its pair just now comes after an arm that has lain there longer.
#[test]
fn it_has_lain_there_since_the_last_cut() {
    use Parts as P;
    let mut s = new(1, ME);
    let pair = put(&mut s, ZombieKind::Shuffler, P::LEGS, ME + vec2(0.0, -1.7));
    let pair = s.world().pieces[pair].id;
    lay(&mut s, ZombieKind::Shuffler, P::HEAD_TORSO.with(ARM_R), FAR);
    for leg in [P::LEG_L, P::LEG_R] {
        let i = put(&mut s, ZombieKind::Shuffler, leg, FAR);
        s.world_mut().pieces[i].mind = Mind::WindUp { attack: AttackKind::Trip, t: 0.0, total: 1e9 };
    }
    fill(&mut s, FLOOR - 4);
    let Event::Cut { kept, loose, .. } = strike(&mut s, Action::Slash(Swing::Left)) else { panic!("not cut") };
    assert_eq!(kept, pair);
    // An arm cut off a second later.
    (0..60).for_each(|_| wait(&mut s, ME));
    for id in [kept, loose] {
        s.world_mut().pieces.iter_mut().find(|p| p.id == id).unwrap().pos = ME + vec2(8.0, 1.0);
    }
    put(&mut s, ZombieKind::Shuffler, P::HEAD_TORSO.with(ARM), ME + vec2(0.0, -1.7));
    let Event::Cut { loose: arm, .. } = strike(&mut s, Action::Slash(Swing::UpLeft)) else { panic!("not cut") };
    // One more than forty now: one goes, once it has lain 2 s, and that is a leg. Then a second one is too many, and after that the arm.
    let mut order = Vec::new();
    for t in 0..400 {
        if t == 100 || t == 260 {
            fill(&mut s, 1);
        }
        wait(&mut s, ME);
        for (id, _) in going(&s) {
            if !order.contains(&id) {
                order.push(id);
            }
        }
    }
    assert_eq!(order, [kept, loose, arm]);
}

/// Rule 2: Two that are already on their way to each other as ever are left to it.
#[test]
fn a_couple_is_left_alone() {
    use Parts as P;
    let mut s = new(1, vec2(-21.0, 12.0));
    let me = vec2(-21.0, 12.0);
    // Next to each other, and too far from the samurai for anybody to mind.
    let at = vec2(18.0, 14.0);
    let body = put(&mut s, ZombieKind::Shuffler, P::HEAD_TORSO.with(ARM_R), at);
    let arm = put(&mut s, ZombieKind::Shuffler, ARM, at + vec2(6.0, 0.0));
    let (body, arm) = (s.world().pieces[body].id, s.world().pieces[arm].id);
    lay(&mut s, ZombieKind::Shuffler, P::HEAD_TORSO.with(ARM_R), vec2(0.0, -14.0));
    fill(&mut s, FLOOR - 1);
    free_to_go(&mut s, body);
    free_to_go(&mut s, arm);
    (0..12).for_each(|_| wait(&mut s, me));
    fill(&mut s, 1);
    let mut joined = false;
    for _ in 0..15 * 60 {
        wait(&mut s, me);
        assert_eq!(going(&s), []);
        joined |= s.events().contains(&Event::Joined { piece: body });
        if joined {
            break;
        }
    }
    assert!(joined);
}

/// Rule 3: What is a home for what: an arm goes to a torso or a whole one without an arm on that side, a hand to a bare arm or a body with one, a single leg
/// to the other one of its kind. Arms and hands go with any kind, legs with their own.
#[test]
fn a_home_is_a_body_that_lacks_just_that() {
    use Parts as P;
    use ZombieKind::{Shuffler, Sprinter};
    let torso = P::HEAD_TORSO.with(ARM).with(ARM_R);
    for (part, body, same, other) in [
        (ARM, torso.without(ARM), true, true),
        (P::ARM_L, torso.without(ARM), true, true),
        (ARM, P::ALL.without(ARM), true, true),
        (P::ARM_L, P::ALL.without(ARM).without(ARM_R), true, true),
        (ARM_R, P::ALL.without(ARM), false, false),
        (ARM, torso, false, false),
        (ARM, P::ALL, false, false),
        (ARM, torso.without(HAND), false, false),
        (HAND, P::ARM_L, true, true),
        (HAND, torso.without(HAND), true, true),
        (HAND, P::ALL.without(HAND), true, true),
        (HAND, P::ALL.without(ARM), false, false),
        (HAND, ARM_R.without(HAND_R), false, false),
        (HAND, torso.without(HAND_R), false, false),
        (P::LEG_L, P::LEG_R, true, false),
        (P::LEG_R, P::LEG_L, true, false),
        (P::LEG_L, P::LEG_L, false, false),
        (P::LEG_L, torso, false, false),
        (P::LEG_R, P::LEGS, false, false),
    ] {
        for (one, two) in [(Shuffler, Shuffler), (Sprinter, Sprinter), (Shuffler, Sprinter), (Sprinter, Shuffler)] {
            let mut s = new(1, ME);
            let id = lay(&mut s, one, part, vec2(10.0, 14.0));
            let home = lay(&mut s, two, body, FAR);
            let others = FLOOR + 1 - small(&s);
            fill(&mut s, others);
            (0..3).for_each(|_| wait(&mut s, ME));
            let wanted = if one == two { same } else { other };
            // The other leg, or the bare arm, may be the one to go: only one does.
            let want: Vec<_> = if wanted { vec![(id, home)] } else { vec![] };
            assert_eq!(going(&s), want, "{part:?} of a {one:?} and {body:?} of a {two:?}");
        }
    }
}

/// Rule 3: Which one: the furthest from the samurai. None with the samurai within 5 m: then it waits above the forty until there is one. A place on a body
/// is promised once, and its other side is another place.
#[test]
fn the_furthest_home_and_none_beside_the_samurai() {
    use Parts as P;
    let me = vec2(0.0, 13.0);
    let lacks = P::ALL.without(ARM);
    for (homes, which) in [
        (vec![vec2(12.0, 14.0), vec2(20.0, 14.0), vec2(-10.0, 13.5)], Some(1)),
        (vec![vec2(4.0, 14.0), vec2(9.5, 14.0), vec2(6.0, 14.0)], Some(1)),
        (vec![vec2(5.2, 13.0), vec2(-6.5, 13.5), vec2(3.0, 14.0)], Some(1)),
        (vec![vec2(4.8, 13.0), vec2(-3.0, 14.0)], None),
    ] {
        let mut s = new(1, me);
        let arm = lay(&mut s, ZombieKind::Shuffler, ARM, vec2(1.0, 15.5));
        let ids: Vec<PieceId> = homes.iter().map(|&at| lay(&mut s, ZombieKind::Sprinter, lacks, at)).collect();
        fill(&mut s, FLOOR);
        for _ in 0..30 {
            wait(&mut s, me);
            assert_eq!(going(&s), which.map(|w: usize| (arm, ids[w])).into_iter().collect::<Vec<_>>(), "{homes:?}");
        }
        assert_eq!(small(&s), FLOOR + 1, "waiting is not crumbling");
        if which.is_none() {
            // The samurai goes away, and so does the arm.
            wait(&mut s, vec2(0.0, -14.0));
            assert_eq!(going(&s).len(), 1);
        }
    }
    // Three left arms and a right one, and two bodies: one lacks its left arm, the other, nearer, both.
    let mut s = new(1, me);
    let arms = [ARM, ARM, ARM, ARM_R].map(|p| lay(&mut s, ZombieKind::Shuffler, p, vec2(1.0, 15.5)));
    let bodies = [(lacks, FAR), (lacks.without(ARM_R), vec2(-20.0, 0.0))].map(|(p, at)| lay(&mut s, ZombieKind::Sprinter, p, at));
    fill(&mut s, FLOOR);
    (0..30).for_each(|_| wait(&mut s, me));
    assert_eq!(going(&s), [(arms[0], bodies[0]), (arms[1], bodies[1]), (arms[3], bodies[1])]);
}

/// What came of one run home, looked at in every tick: how long it took, how fast it was at the most, how near the samurai at the least.
struct Way {
    took: Option<f32>,
    fastest: f32,
    went: f32,
    nearest: f32,
}

fn follow(s: &mut Sim, id: PieceId, home: PieceId, me: Vec2, most: u32) -> Way {
    let mut w = Way { took: None, fastest: 0.0, went: 0.0, nearest: f32::MAX };
    let mut at = find(s, id).unwrap().pos;
    for t in 1..=most {
        wait(s, me);
        let Some(p) = find(s, id) else {
            assert!(s.events().contains(&Event::Joined { piece: home }), "it is gone, and not joined to its home");
            w.took = Some(t as f32 / 60.0);
            break;
        };
        w.fastest = w.fastest.max(p.vel.length());
        w.went += p.pos.distance(at);
        at = p.pos;
        w.nearest = w.nearest.min(at.distance(me));
        assert!(!matches!(p.mind, Mind::WindUp { .. } | Mind::Strike { .. }), "it attacks on its way: {p:?}");
        assert!(free(fair(if matches!(p.shape, Shape::Leg) { s.world().fallen_stalls() } else { 0 }), at, 0.15), "in a wall at {at}");
    }
    w
}

/// Rule 4: It runs at 6 m/s round whatever stands in the way, a leg round fallen stalls as well, and keeps 3 m from the samurai. From anywhere to anywhere.
#[test]
fn it_runs_round_what_is_in_the_way() {
    use Parts as P;
    let mut rng = Rng::new(5);
    let (mut told, mut slow, mut near, mut pace, mut late) = (0, 0, Vec::new(), Vec::new(), 0);
    while told < 300 {
        let fallen = if told % 2 == 0 { 0 } else { rng.below(16) as u8 };
        let (from, to, me) = (spot(&mut rng, fair(15), 0.45), spot(&mut rng, fair(15), 0.45), spot(&mut rng, fair(15), 0.45));
        // Out of the corner where the others lie.
        if to.distance(me) < 9.5
            || from.distance(me) < 4.0
            || from.distance(to) < 6.0
            || [from, to].iter().any(|p| p.distance(vec2(21.0, -13.5)) < 5.0)
        {
            continue;
        }
        let mut s = new(told as u64, me);
        for (k, stall) in s.world_mut().stalls.iter_mut().enumerate() {
            if fallen >> k & 1 == 1 {
                *stall = Stall::Down { left: 1e6 };
            }
        }
        let (part, body) = [(ARM, P::ALL.without(ARM)), (P::LEG_L, P::LEG_R), (HAND, P::ARM_L), (P::ARM_R, P::HEAD_TORSO)][told % 4];
        let id = lay(&mut s, ZombieKind::Shuffler, part, from);
        let home = lay(&mut s, ZombieKind::Shuffler, body, to);
        let others = FLOOR + 1 - small(&s);
        fill(&mut s, others);
        free_to_go(&mut s, id);
        // It lies there on its feet, so to say: nothing is to hold up the join, and it goes nowhere.
        let i = s.world().pieces.iter().position(|p| p.id == home).unwrap();
        let mut w = Way { took: None, fastest: 0.0, went: 0.0, nearest: f32::MAX };
        for _ in 0..12 * 60 {
            if let Some(p) = s.world_mut().pieces.get_mut(i).filter(|p| p.id == home) {
                (p.mind, p.pos, p.vel) = (Mind::Roam, to, Vec2::ZERO);
            }
            let one = follow(&mut s, id, home, me, 1);
            (w.fastest, w.went, w.nearest) = (w.fastest.max(one.fastest), w.went + one.went, w.nearest.min(one.nearest));
            if one.took.is_some() {
                w.took = Some(s.world().tick as f32 / 60.0);
                break;
            }
        }
        told += 1;
        assert!(w.fastest <= 6.01, "{} m/s", w.fastest);
        let Some(took) = w.took else {
            late += 1;
            println!("{part:?} from {from} to {to}, samurai at {me}, stalls {fallen:04b}: not there after 12 s, {:.1} m gone", w.went);
            continue;
        };
        pace.push(w.went / took);
        slow += (w.went / took < 5.0) as usize;
        if w.nearest < 2.99 {
            println!("{part:?} from {from} to {to}, stalls {fallen:04b}: {:.2} m from the samurai at {me}", w.nearest);
            near.push(w.nearest);
        }
    }
    pace.sort_by(f32::total_cmp);
    println!(
        "{told} ways: {late} not there in 12 s, pace {:.2} m/s in the middle, {:.2} at the least; within 3 m of the samurai {}",
        pace[pace.len() / 2],
        pace[0],
        near.len()
    );
    assert!(late <= 3 && slow <= 15 && pace[pace.len() / 2] > 5.6, "{late} late, {slow} slow");
    assert!(near.len() <= 9, "{near:?}");
}

/// Rule 4: The samurai walks into its way, sooner or later, and stays there: it goes round, does not turn back, and gets home.
#[test]
fn the_samurai_steps_into_its_way() {
    let mut least = f32::MAX;
    for part in [ARM, HAND_R, Parts::LEG_L] {
        for late in 0..12 {
            let (stand, from) = (vec2(0.0, 13.0), vec2(0.0, 4.0));
            let mut s = new(3, from);
            let body = if part == Parts::LEG_L { Parts::LEG_R } else { Parts::ALL.without(Parts::LEGS).without(part) };
            // Of two legs either is a home for the other: the first one goes.
            let id = lay(&mut s, ZombieKind::Shuffler, part, vec2(-18.0, 13.0));
            let home = lay(&mut s, ZombieKind::Shuffler, body, vec2(20.0, 13.0));
            free_to_go(&mut s, id);
            let others = FLOOR + 1 - small(&s);
            fill(&mut s, others);
            let mut there = None;
            for t in 0..12 * 60 {
                // At 3 m/s, over 3 s, and it is off at a time of its own.
                let me = from + (stand - from).clamp_length_max((t as f32 / 60.0 - late as f32 * 0.25).max(0.0) * 3.0);
                wait(&mut s, me);
                let Some(p) = find(&s, id) else { break };
                least = least.min(p.pos.distance(me));
                if p.pos.distance(vec2(20.0, 13.0)) < 1.2 {
                    there = there.or(Some(t as f32 / 60.0));
                    free_to_go(&mut s, home);
                }
            }
            assert!(find(&s, id).is_none(), "{part:?}, {late}: not home");
            assert!(there.is_some_and(|t| t < 8.5), "{part:?}, {late}: there after {there:?} s");
        }
    }
    println!("the samurai in the way: {least:.2} m off at the least");
    assert!(least >= 2.5, "{least} m from the samurai");
}

/// Rule 4: Where there is no room to keep 3 m away it runs past all the same: a leg in the Market Lane with a stall down behind it and one in the gap beside
/// it, and the samurai in the middle of the lane. An arm goes under the stalls and keeps away.
#[test]
fn where_there_is_no_room_it_runs_past() {
    use Parts as P;
    for (part, body, past) in [(P::LEG_L, P::LEG_R, true), (ARM, P::ALL.without(ARM), false)] {
        let me = vec2(-13.0, 0.3);
        let mut s = new(3, me);
        for k in [0, 3] {
            s.world_mut().stalls[k] = Stall::Down { left: 1e6 };
        }
        let id = lay(&mut s, ZombieKind::Shuffler, part, vec2(-8.2, 0.0));
        let to = vec2(-21.8, 3.5);
        let home = lay(&mut s, ZombieKind::Shuffler, body, to);
        let others = FLOOR + 1 - small(&s);
        fill(&mut s, others);
        free_to_go(&mut s, id);
        let (mut nearest, mut there) = (f32::MAX, false);
        for _ in 0..12 * 60 {
            if let Some(p) = s.world_mut().pieces.iter_mut().find(|p| p.id == home) {
                (p.mind, p.pos, p.vel) = (Mind::Roam, to, Vec2::ZERO);
            }
            let w = follow(&mut s, id, home, me, 1);
            nearest = nearest.min(w.nearest);
            if w.took.is_some() {
                there = true;
                break;
            }
        }
        assert!(there, "{part:?} never got there");
        assert_eq!(nearest < 2.9, past, "{part:?} came within {nearest} m");
    }
}

/// One tick with every samurai standing where they are to, whom nobody can hurt.
fn all_wait(s: &mut Sim, at: &[Vec2]) {
    for (p, at) in s.world_mut().players.iter_mut().zip(at) {
        (p.pos, p.vel, p.balance, p.shield) = (*at, Vec2::ZERO, 3, 1.0);
    }
    s.step(&[]);
}

/// So many samurai at these places, in endless.
fn crew(seed: u64, at: &[Vec2]) -> Sim {
    let mut s = Sim::new(RunConfig { seed, players: at.len() as u8, scenario: Scenario::Run, ..RunConfig::default() });
    for (p, at) in s.world_mut().players.iter_mut().zip(at) {
        p.pos = *at;
    }
    s
}

/// Rule 4 with several samurai: a part between one in the north and one in the south neither turns round and round there nor waits for its time to be up.
/// It gets away to the side and home, wherever that is.
#[test]
fn between_two_samurai_it_gets_away() {
    let (middle, mut slowest) = (vec2(0.0, 1.5), 0.0f32);
    for far in [1.2, 1.6, 2.0, 2.4, 2.8, 3.2, 3.6] {
        for (turn, home) in
            [(0.0, vec2(0.0, 14.0)), (0.0, vec2(0.0, -14.0)), (0.0, vec2(20.0, 13.0)), (1.57, vec2(-20.0, 1.0)), (0.8, vec2(20.0, 13.0))]
        {
            for part in [ARM, HAND_R, Parts::LEG_L] {
                let at = [middle + geom::dir(turn) * far, middle - geom::dir(turn) * far];
                let mut s = crew(3, &at);
                let body = match part {
                    ARM => Parts::ALL.without(Parts::LEGS).without(ARM),
                    HAND_R => Parts::ARM_R,
                    _ => Parts::LEG_R,
                };
                let id = lay(&mut s, ZombieKind::Shuffler, part, middle);
                lay(&mut s, ZombieKind::Shuffler, body, home);
                let others = FLOOR + 1 - small(&s);
                fill(&mut s, others);
                free_to_go(&mut s, id);
                let mut there = None;
                for t in 0..12 * 60 {
                    all_wait(&mut s, &at);
                    if find(&s, id).is_some_and(|p| p.pos.distance(home) < 1.2) {
                        there = Some(t as f32 / 60.0);
                        break;
                    }
                }
                let took = there.unwrap_or_else(|| panic!("{part:?} between two {far} m off, home at {home}: never there"));
                slowest = slowest.max(took);
                assert!(took < 8.0, "{part:?} between two {far} m off, home at {home}: {took} s");
            }
        }
    }
    println!("the slowest took {slowest:.1} s");
}

/// Two samurai side by side before it, too close together to pass between them: whoever looks at the nearest only goes round one of them, finds itself by
/// the other, turns, and so on. It goes round both, and keeps 3 m from each.
#[test]
fn before_two_side_by_side_it_goes_round_both() {
    let from = vec2(0.0, 1.0);
    let (mut slowest, mut nearest) = (0.0f32, f32::MAX);
    for (apart, skew) in [1.2, 1.6, 2.0, 2.4, 2.8].into_iter().flat_map(|a| [-0.4, 0.0, 0.4].map(|s| (a, s))) {
        for south in [false, true] {
            for part in [ARM, HAND_R, Parts::LEG_L] {
                let side = if south { -1.0 } else { 1.0 };
                let at = [vec2(-apart, 1.0 + side * (3.4 + skew)), vec2(apart, 1.0 + side * (3.4 - skew))];
                let home = vec2(0.0, 1.0 + side * 12.8);
                let body = match part {
                    ARM => Parts::ALL.without(Parts::LEGS).without(ARM),
                    HAND_R => Parts::ARM_R,
                    _ => Parts::LEG_R,
                };
                let mut s = crew(3, &at);
                let id = lay(&mut s, ZombieKind::Shuffler, part, from);
                lay(&mut s, ZombieKind::Shuffler, body, home);
                let others = FLOOR + 1 - small(&s);
                fill(&mut s, others);
                free_to_go(&mut s, id);
                let who = format!("{part:?} past {at:?} to {home}");
                let mut there = None;
                for t in 0..12 * 60 {
                    all_wait(&mut s, &at);
                    let Some(p) = find(&s, id).filter(|p| p.pos.distance(home) >= 1.2) else {
                        there = Some(t as f32 / 60.0);
                        break;
                    };
                    nearest = at.iter().map(|s| s.distance(p.pos)).fold(nearest, f32::min);
                }
                let took = there.unwrap_or_else(|| panic!("{who}: never there, {nearest:.2} m from somebody"));
                slowest = slowest.max(took);
                assert!(took < 10.0 && nearest > 2.9, "{who}: {took} s, {nearest:.2} m from somebody");
            }
        }
    }
    println!("the slowest took {slowest:.1} s, {nearest:.2} m from somebody at the nearest");
}

/// Rule 4 with two, three and four samurai anywhere: it gets home, and keeps 3 m from every one of them.
#[test]
fn it_keeps_clear_of_every_samurai() {
    let mut rng = Rng::new(15);
    let (mut told, mut late, mut near) = (0, 0, Vec::new());
    while told < 240 {
        let at: Vec<Vec2> = (0..2 + told % 3).map(|_| spot(&mut rng, fair(15), 0.45)).collect();
        let (from, to) = (spot(&mut rng, fair(15), 0.45), spot(&mut rng, fair(15), 0.45));
        let least = |p: Vec2| at.iter().map(|s| s.distance(p)).fold(f32::MAX, f32::min);
        if least(to) < 9.5 || least(from) < 4.0 || from.distance(to) < 6.0 || [from, to].iter().any(|p| p.distance(vec2(21.0, -13.5)) < 5.0)
        {
            continue;
        }
        let mut s = crew(told as u64, &at);
        let id = lay(&mut s, ZombieKind::Shuffler, ARM, from);
        let home = lay(&mut s, ZombieKind::Shuffler, Parts::ALL.without(ARM), to);
        let others = FLOOR + 1 - small(&s);
        fill(&mut s, others);
        free_to_go(&mut s, id);
        let (mut nearest, mut there) = (f32::MAX, false);
        for _ in 0..12 * 60 {
            if let Some(p) = s.world_mut().pieces.iter_mut().find(|p| p.id == home) {
                (p.mind, p.pos, p.vel) = (Mind::Roam, to, Vec2::ZERO);
            }
            all_wait(&mut s, &at);
            let Some(p) = find(&s, id) else {
                there = true;
                break;
            };
            nearest = nearest.min(least(p.pos));
        }
        told += 1;
        late += !there as usize;
        if nearest < 2.99 {
            println!("from {from} to {to}: {nearest:.2} m from one of {at:?}, there: {there}");
            near.push(nearest);
        }
    }
    println!("{told} ways: {late} not there in 12 s, {} within 3 m of somebody", near.len());
    assert!(late <= 5 && near.len() <= 12, "{late} late, {near:?}");
}

/// The way home is measured from the nearest who stands: of two homes it takes the one that is further from everybody, and none within 5 m of anybody. One
/// who is down, or away, keeps nobody from anything.
#[test]
fn the_home_is_far_from_every_samurai() {
    let (a, b) = (vec2(-20.0, 13.0), vec2(20.0, 13.0));
    let arm_from = vec2(0.0, 13.0);
    // The second one at the first home, at the second, and there but down or gone.
    for (friend, state, expect) in [(a, 0, Some(1)), (b, 0, Some(0)), (b, 1, None), (b, 2, None)] {
        let at = [vec2(0.0, 2.0), friend + vec2(0.0, -4.0), vec2(0.0, 1.0)];
        let mut s = crew(1, &at);
        let homes = [a, b].map(|p| lay(&mut s, ZombieKind::Shuffler, Parts::ALL.without(ARM), p));
        let arm = lay(&mut s, ZombieKind::Shuffler, ARM, arm_from);
        fill(&mut s, FLOOR);
        for _ in 0..3 {
            all_wait(&mut s, &at);
            match state {
                1 => (s.world_mut().players[1].balance, s.world_mut().players[1].stance) = (0, Stance::Down { t: 0.0 }),
                2 => s.set_here(1, false),
                _ => {}
            }
        }
        let to = s.homeward().find(|h| h.0 == arm).map(|h| h.1);
        match expect {
            Some(k) => assert_eq!(to, Some(homes[k]), "friend at {friend}"),
            // Both are as good.
            None => assert!(to.is_some(), "friend at {friend}, state {state}"),
        }
    }
}

/// Rule 4: On its way it attacks nobody, however near it is to begin with. The same part with room on the floor does.
#[test]
fn on_its_way_it_attacks_nobody() {
    use Parts as P;
    use ZombieKind::{Shuffler, Sprinter};
    for (kind, part, body) in [
        (Shuffler, ARM, P::ALL.without(ARM)),
        (Shuffler, P::ARM_L, P::ALL.without(ARM)),
        (Sprinter, HAND, P::ARM_L),
        (Shuffler, P::LEG_L, P::LEG_R),
        (Sprinter, P::LEG_L, P::LEG_R),
    ] {
        let me = vec2(0.0, 2.0);
        for (others, runs) in [(FLOOR + 1, true), (FLOOR - 1, false)] {
            let mut s = new(9, me);
            let i = put(&mut s, kind, part, me + vec2(0.7, 0.3));
            s.world_mut().pieces[i].mind = Mind::Roam;
            let id = s.world().pieces[i].id;
            let to = vec2(-21.0, 13.0);
            lay(&mut s, kind, body, to);
            // Its home lies there and never gets up, so that it is on its way for all this time.
            let more = others - small(&s);
            fill(&mut s, more);
            let (mut wound_up, mut hurt) = (false, false);
            for _ in 0..8 * 60 {
                let p = &mut s.world_mut().players[0];
                (p.pos, p.vel, p.balance, p.shield) = (me, Vec2::ZERO, 3, 0.0);
                s.step(&[]);
                wound_up |= s.events().iter().any(|e| matches!(e, Event::WindUp { piece, .. } if *piece == id));
                hurt |= s.events().iter().any(|e| matches!(e, Event::Hurt { .. } | Event::Tripped { .. }));
                if runs {
                    assert_eq!(going(&s).first().map(|g| g.0), Some(id), "{kind:?} {part:?}");
                }
            }
            assert_eq!((wound_up, hurt), (!runs, !runs), "{kind:?} {part:?} with {others}");
        }
    }
}

/// Rules 4 and 6: A home that walks is followed, and whoever is whole takes its arm without stopping: it does not fall, and nothing else about it changes. With
/// twelve on their feet, too.
#[test]
fn a_walking_home_takes_it_as_it_walks() {
    use Parts as P;
    for (part, lacks, kind) in [(ARM, ARM, ZombieKind::Shuffler), (HAND, HAND, ZombieKind::Sprinter), (P::ARM_L, ARM, ZombieKind::Sprinter)]
    {
        let me = vec2(-22.0, 14.5);
        let mut s = new(2, me);
        for k in 0..11 {
            lay(&mut s, ZombieKind::Boxer, P::ALL, vec2(-9.0 + k as f32 * 1.5, -14.5));
        }
        let home = put(&mut s, kind, P::ALL.without(lacks), vec2(21.0, 14.0));
        s.world_mut().pieces[home].mind = Mind::Roam;
        let home = s.world().pieces[home].id;
        let i = put(&mut s, ZombieKind::Shuffler, part, vec2(8.0, 14.0));
        s.world_mut().pieces[i].mind = Mind::Roam;
        let id = s.world().pieces[i].id;
        fill(&mut s, FLOOR);
        let mut joined = 0;
        for _ in 0..12 * 60 {
            let before = find(&s, home).unwrap().clone();
            wait(&mut s, me);
            let now = find(&s, home).unwrap();
            assert_eq!((now.shape, now.kind), (Shape::Whole, kind));
            if s.world().tick > 60 {
                assert_eq!(now.mind, Mind::Roam);
                let step = now.pos.distance(before.pos) * 60.0;
                assert!((1.0..=2.6).contains(&step), "{step} m/s at tick {}", s.world().tick);
            }
            if s.events().contains(&Event::Joined { piece: home }) {
                joined += 1;
                assert_eq!(now.parts, before.parts.with(part));
                assert!(now.pos.distance(me) > 5.0 && find(&s, id).is_none());
            }
        }
        assert_eq!(joined, 1, "{part:?}");
        assert_eq!(s.world().pieces.iter().filter(|p| p.shape == Shape::Whole).count(), 12);
    }
}

/// Rule 4: It runs to where its home is by now: one that walks off to the side is caught up with, by an arm that sees it all the way.
#[test]
fn it_follows_its_home() {
    for side in [1.0, -1.0] {
        let me = vec2(-23.0, 14.0);
        let mut s = new(4, me);
        let id = lay(&mut s, ZombieKind::Shuffler, ARM, vec2(2.0, 13.0));
        free_to_go(&mut s, id);
        let home = put(&mut s, ZombieKind::Sprinter, Parts::ALL.without(ARM), Vec2::ZERO);
        let home = s.world().pieces[home].id;
        fill(&mut s, FLOOR);
        let mut took = None;
        for t in 0..8 * 60 {
            let p = s.world_mut().pieces.iter_mut().find(|p| p.id == home).unwrap();
            (p.mind, p.vel) = (Mind::Roam, Vec2::ZERO);
            p.pos = vec2(20.0, 13.0 - side * 3.0 + side * 1.7 * t as f32 / 60.0);
            wait(&mut s, me);
            if find(&s, id).is_none() {
                took = Some(t as f32 / 60.0);
                break;
            }
        }
        assert!(took.is_some_and(|t| t < 4.5), "to one side by {side}: {took:?}");
        assert!(find(&s, home).unwrap().parts.has(ARM));
    }
}

/// Rule 4: With the samurai within 5 m of its home it looks for another, and if there is none it is an ordinary part again that waits.
#[test]
fn no_home_beside_the_samurai() {
    let me = vec2(0.0, 13.0);
    for other in [true, false] {
        let mut s = new(1, me);
        let arm = lay(&mut s, ZombieKind::Shuffler, ARM, vec2(4.0, 14.5));
        let lacks = Parts::ALL.without(ARM);
        let first = lay(&mut s, ZombieKind::Shuffler, lacks, vec2(20.0, 14.0));
        let second = lay(&mut s, ZombieKind::Shuffler, if other { lacks } else { Parts::ALL }, vec2(-12.0, 13.5));
        fill(&mut s, FLOOR);
        wait(&mut s, me);
        assert_eq!(going(&s), [(arm, first)]);
        // Beside the first one: that is a home no longer.
        wait(&mut s, vec2(15.2, 14.0));
        assert_eq!(going(&s), if other { vec![(arm, second)] } else { vec![] });
        assert_eq!(small(&s), FLOOR + 1);
        // Away again: the first is the furthest once more, for whoever has lain the 2 s since it stopped.
        wait(&mut s, me);
        assert_eq!(going(&s), if other { vec![(arm, second)] } else { vec![] });
        (0..119).for_each(|_| wait(&mut s, me));
        assert_eq!(going(&s), [(arm, if other { second } else { first })]);
    }
}

/// Rule 4: Struck on its way it is an ordinary part again: knocked clear like any, and it has lain there since. So it stays for 2 s, and others go before it.
#[test]
fn a_blow_ends_the_way_home() {
    for (part, action, cut) in [
        (HAND, Action::Slash(Swing::Left), false),
        (Parts::LEG_L, Action::Slash(Swing::Right), false),
        (ARM, Action::Slash(Swing::Left), true),
    ] {
        let me = vec2(0.0, 2.0);
        let mut s = new(4, me);
        let i = put(&mut s, ZombieKind::Shuffler, part, me + vec2(0.0, -1.7));
        let id = s.world().pieces[i].id;
        let body = if part == HAND {
            Parts::ARM_L
        } else if part == ARM {
            Parts::ALL.without(ARM)
        } else {
            Parts::LEG_R
        };
        lay(&mut s, ZombieKind::Shuffler, body, FAR);
        if body == Parts::LEG_R {
            // Or it would come to meet it.
            let mate = s.world().pieces.len() - 1;
            s.world_mut().pieces[mate].mind = Mind::WindUp { attack: AttackKind::Trip, t: 0.0, total: 1e9 };
        }
        let others = FLOOR + 2 - small(&s);
        fill(&mut s, others);
        // Held on the spot, but on its way.
        still(&mut s, i);
        wait(&mut s, me);
        assert_eq!(going(&s).first().map(|g| g.0), Some(id));
        s.world_mut().players[0].yaw = std::f32::consts::PI;
        let hit = strike(&mut s, action);
        assert_eq!(matches!(hit, Event::Cut { .. }), cut, "{hit:?}");
        let when = s.world().tick;
        assert!(matches!(find(&s, id).unwrap().mind, Mind::Tumble { .. }));
        assert!(!going(&s).iter().any(|g| g.0 == id), "still on its way");
        let from = find(&s, id).unwrap().pos;
        let mut again = None;
        let mut far = 0.0f32;
        for _ in 0..200 {
            wait(&mut s, me);
            if let Some(p) = find(&s, id).filter(|_| again.is_none()) {
                far = far.max(p.pos.distance(from));
            }
            if going(&s).iter().any(|g| g.0 == id) {
                again = again.or(Some(s.world().tick - when));
            }
        }
        assert_eq!(again, Some(120), "{part:?}");
        assert!(cut || far > 5.4, "knocked only {far} m");
    }
    // Two of them, and the first is struck: the other one goes in its place, though its number is higher.
    let me = vec2(0.0, 2.0);
    let mut s = new(4, me);
    let near = put(&mut s, ZombieKind::Shuffler, HAND, me + vec2(0.0, -1.7));
    still(&mut s, near);
    let near = s.world().pieces[near].id;
    let other = lay(&mut s, ZombieKind::Shuffler, HAND, vec2(0.0, 14.0));
    for x in [0.0, 1.5] {
        lay(&mut s, ZombieKind::Shuffler, Parts::ALL.without(HAND), FAR + vec2(x, 0.0));
    }
    fill(&mut s, FLOOR - 1);
    wait(&mut s, me);
    assert_eq!(going(&s).iter().map(|g| g.0).collect::<Vec<_>>(), [near]);
    s.world_mut().players[0].yaw = std::f32::consts::PI;
    strike(&mut s, Action::Slash(Swing::Left));
    (0..150).for_each(|_| wait(&mut s, me));
    assert_eq!(going(&s).iter().map(|g| g.0).collect::<Vec<_>>(), [other]);
}

/// Whoever cannot be put on for 12 s is given up: it looks for another home, and does not come back to the first for another 12 s.
#[test]
fn after_twelve_seconds_it_looks_for_another() {
    let me = vec2(0.0, 13.0);
    let lacks = Parts::ALL.without(ARM);
    for other in [true, false] {
        let mut s = new(1, me);
        let i = put(&mut s, ZombieKind::Shuffler, ARM, vec2(-14.0, -14.0));
        s.world_mut().pieces[i].mind = Mind::Roam;
        let arm = s.world().pieces[i].id;
        // It lies there and never gets up: the arm stands beside it.
        let first = lay(&mut s, ZombieKind::Shuffler, lacks, FAR);
        let second = lay(&mut s, ZombieKind::Shuffler, if other { lacks } else { Parts::ALL }, vec2(-22.0, 0.0));
        fill(&mut s, FLOOR);
        let mut seen: Vec<(Option<PieceId>, u32)> = Vec::new();
        for _ in 0..30 * 60 {
            wait(&mut s, me);
            let to = going(&s).first().map(|g| g.1);
            if seen.last().is_none_or(|l| l.0 != to) {
                seen.push((to, s.world().tick));
            }
            if s.world().tick == 11 * 60 {
                let gap = find(&s, arm).unwrap().pos.distance(find(&s, first).unwrap().pos);
                assert!(gap < 1.1, "it waits {gap} m off");
            }
        }
        let next = if other { Some(second) } else { None };
        assert_eq!(seen, [(Some(first), 1), (next, 721), (Some(first), 1441)], "with another home: {other}");
        assert_eq!(small(&s), FLOOR + 1);
    }
}

/// Whoever stops being on its way for want of a home has lain since then, though never struck: for 2 s it neither crumbles nor sets out again.
#[test]
fn what_stops_on_its_way_has_lain_since_then() {
    let me = vec2(0.0, 13.0);
    // Whether its home is lost by the samurai coming beside it, or given up after 12 s; and whether the floor is so full that it would crumble.
    for (late, full) in [(false, true), (true, true), (false, false)] {
        let mut s = new(1, me);
        // It stands beside its home, which lies there.
        let arm = lay(&mut s, ZombieKind::Shuffler, ARM, vec2(-14.0, -14.0));
        let home = vec2(-20.0, 14.0);
        lay(&mut s, ZombieKind::Shuffler, Parts::ALL.without(ARM), home);
        fill(&mut s, if full { FULL } else { FLOOR });
        wait(&mut s, me);
        assert_eq!(going(&s).first().map(|g| g.0), Some(arm));
        let near = if late { me } else { home + vec2(3.0, 0.0) };
        while !going(&s).is_empty() {
            assert!(s.world().tick <= 721, "still on its way");
            wait(&mut s, near);
        }
        let stopped = s.world().tick;
        let (mut gone, mut again) = (None, None);
        for _ in 0..200 {
            if find(&s, arm).is_none() {
                gone = gone.or(Some(s.world().tick - stopped));
            } else if !going(&s).is_empty() {
                again = again.or(Some(s.world().tick - stopped));
            }
            // With a full floor the samurai stays where they are, so that there is no home for it.
            wait(&mut s, if full { near } else { me });
        }
        let want = match (late, full) {
            (_, true) => (Some(120), None),
            (_, false) => (None, Some(120)),
        };
        assert_eq!((gone, again), want, "late {late}, full {full}");
    }
}

/// Whatever becomes of its home on the way: cut in two it is still one; joined to something else, crumbled or put right by another it is none, and
/// there is another or it waits. Nothing is lost.
#[test]
fn what_becomes_of_the_home() {
    use Parts as P;
    let me = vec2(0.0, 13.0);
    // Cut in two at the waist: it lacks its arm as before.
    let mut s = new(1, ME);
    let arm = lay(&mut s, ZombieKind::Shuffler, ARM, vec2(8.0, 14.0));
    let home = lay(&mut s, ZombieKind::Shuffler, P::ALL.without(ARM), vec2(-20.0, 14.0));
    fill(&mut s, FLOOR);
    wait(&mut s, me);
    assert_eq!(going(&s), [(arm, home)]);
    let i = s.world().pieces.iter().position(|p| p.id == home).unwrap();
    let p = &mut s.world_mut().pieces[i];
    (p.parts, p.shape) = (p.parts.without(P::LEGS), Shape::Upper);
    wait(&mut s, me);
    assert_eq!(going(&s), [(arm, home)]);
    // It has an arm by now: no home any more, and there is another.
    let next = lay(&mut s, ZombieKind::Shuffler, P::ALL.without(ARM), vec2(-20.0, 0.0));
    let p = &mut s.world_mut().pieces[i];
    p.parts = p.parts.with(ARM);
    wait(&mut s, me);
    assert_eq!(going(&s), [(arm, next)]);
    // A bare arm that a hand is on its way to crumbles, as too much lies about: the hand then goes to a body, or waits.
    for body in [true, false] {
        let mut s = new(1, me);
        let hand = lay(&mut s, ZombieKind::Shuffler, HAND, vec2(8.0, 14.0));
        let bare = lay(&mut s, ZombieKind::Shuffler, P::ARM_L, FAR);
        let next = lay(&mut s, ZombieKind::Sprinter, if body { P::ALL.without(HAND) } else { P::ALL }, vec2(12.0, -14.0));
        fill(&mut s, FLOOR - 1);
        wait(&mut s, me);
        assert_eq!(going(&s), [(hand, bare)]);
        fill(&mut s, 16);
        wait(&mut s, me);
        assert!(find(&s, bare).is_none(), "it has not crumbled");
        wait(&mut s, me);
        assert_eq!(going(&s), if body { vec![(hand, next)] } else { vec![] });
        assert!(find(&s, hand).is_some());
    }
}

/// Rule 5: Only with sixteen waiting or on their way above the forty the arm or hand that has lain longest crumbles: none that is on its way or attacking, none
/// within 3 m of the samurai if there is another. Legs never. It is noted as missing.
#[test]
fn only_on_a_full_floor_anything_crumbles() {
    let me = vec2(0.0, 13.0);
    let at = |k: usize| vec2(-7.0 + (k % 8) as f32 * 1.6, -15.0 + (k / 8) as f32 * 1.2);
    // Three arms, of which the first is on its way if there is a home, and as many legs as it takes.
    for (all, home, near, busy, dust) in [
        (FULL, false, false, false, vec![]),
        (FULL + 1, false, false, false, vec![0]),
        (FULL + 2, false, false, false, vec![0, 1]),
        (FULL, true, false, false, vec![]),
        (FULL + 1, true, false, false, vec![1]),
        (FULL + 1, false, true, false, vec![1]),
        (FULL + 1, false, false, true, vec![1]),
        (FULL + 14, false, true, false, vec![1, 2, 0]),
    ] {
        let mut s = new(1, me);
        let arms: Vec<PieceId> = (0..3).map(|k| lay(&mut s, ZombieKind::Shuffler, ARM, at(k))).collect();
        if home {
            lay(&mut s, ZombieKind::Shuffler, Parts::ALL.without(ARM), FAR);
        }
        if near {
            s.world_mut().pieces[0].pos = me + vec2(2.0, 1.0);
        }
        if busy {
            s.world_mut().pieces[0].mind = Mind::WindUp { attack: AttackKind::ArmSwing, t: 0.0, total: 1e9 };
        }
        fill(&mut s, all - 3);
        let mut gone = Vec::new();
        for _ in 0..30 {
            wait(&mut s, me);
            gone.extend(s.events().iter().filter_map(|e| if let Event::Crumbled { piece, .. } = e { Some(*piece) } else { None }));
        }
        assert_eq!(gone, dust.iter().map(|&k| arms[k]).collect::<Vec<_>>(), "{all} of them, home {home}, near {near}, busy {busy}");
        assert_eq!(small(&s), all - dust.len());
        assert!(gone.iter().all(|&id| s.crumbled(id) == ARM), "it is not noted");
    }
}

/// How many small parts may wait above the forty goes by the number of samurai: 16, 20, 28 and 28. One more, and one goes to dust.
#[test]
fn how_many_may_wait_goes_by_the_number_of_samurai() {
    for (players, above) in [(1, 16), (2, 20), (3, 28), (4, 28)] {
        let at: Vec<Vec2> = (0..players).map(|k| vec2(k as f32 * 1.5, 13.0)).collect();
        for more in [0, 1] {
            let mut s = crew(1, &at);
            for k in 0..3 {
                lay(&mut s, ZombieKind::Shuffler, ARM, vec2(-7.0 + k as f32 * 1.6, -15.0));
            }
            fill(&mut s, FLOOR + above + more - 3);
            for _ in 0..30 {
                all_wait(&mut s, &at);
            }
            assert_eq!(small(&s), FLOOR + above, "{players} samurai, {more} more than there may be");
        }
    }
}

/// Rules 1 and 5: A cut is made however full the floor is, and what crumbles for it is the arm that has lain longest, not the one just cut off. With nothing but
/// legs nobody crumbles, however many there are.
#[test]
fn a_cut_is_always_a_cut() {
    let mut s = new(1, ME);
    let old = lay(&mut s, ZombieKind::Shuffler, HAND_R, vec2(-7.0, -15.0));
    fill(&mut s, FULL - 1);
    put(&mut s, ZombieKind::Sprinter, Parts::ALL, ME + vec2(0.0, -1.7));
    let Event::Cut { loose, .. } = strike(&mut s, Action::Slash(Swing::UpLeft)) else { panic!("not cut") };
    assert!(s.events().iter().any(|e| matches!(e, Event::Crumbled { piece, .. } if *piece == old)));
    assert!(find(&s, loose).is_some() && small(&s) == FULL);
    let mut s = new(1, ME);
    fill(&mut s, 70);
    (0..300).for_each(|_| wait(&mut s, ME));
    assert_eq!(small(&s), 70);
}

/// A zombie of this kind in all of its seven pieces, each where the next of these places is.
fn all_apart(s: &mut Sim, kind: ZombieKind, spot: &mut impl FnMut() -> Vec2) {
    let seven = [Parts::HEAD_TORSO, Parts::LEG_L, Parts::LEG_R, Parts::ARM_L, Parts::ARM_R, HAND, HAND_R].map(|p| (p, spot()));
    in_pieces(s, kind, &seven);
}

/// There are never more than 180 pieces. The place filled up to that stays as it is; with one more an arm or hand goes to dust, in the same tick, and
/// so on for as many as there are too many: here from among those who are about to strike, whom nothing else makes crumble. Everything goes on, a night
/// with four included, and the same way twice.
#[test]
fn no_more_pieces_than_there_is_room_for() {
    let play = |scenario: Scenario, players: u8, seed: u64, zombies: usize| {
        let mut s = Sim::new(RunConfig { seed, players, scenario, ..RunConfig::default() });
        let mut rng = Rng::new(seed);
        for k in 0..zombies {
            all_apart(&mut s, [ZombieKind::Shuffler, ZombieKind::Sprinter][k % 2], &mut || spot(&mut rng, fair(0), 0.45));
        }
        let strikes = Mind::WindUp { attack: AttackKind::Trip, t: 0.0, total: 3.0 };
        s.world_mut().pieces.iter_mut().filter(|p| is_small(p)).for_each(|p| p.mind = strikes);
        let before = s.world().pieces.len();
        s.step(&[]);
        assert_eq!(s.world().pieces.len(), before.min(180), "{scenario:?}, {before} pieces");
        let dust = s.events().iter().filter(|e| matches!(e, Event::Crumbled { .. })).count();
        assert_eq!(dust, before.saturating_sub(180));
        for _ in 0..30 * 60 {
            wait(&mut s, ME);
            assert!(s.world().pieces.len() <= 180);
        }
        all_there(&s);
        format!("{:?}", s.world().pieces)
    };
    for seed in 0..3 {
        for zombies in [25, 26, 32] {
            for (scenario, players) in [(Scenario::Run, 1), (Scenario::Night, 4)] {
                assert_eq!(play(scenario, players, seed, zombies), play(scenario, players, seed, zombies));
            }
        }
    }
}

/// Who goes at the ceiling: the arm or hand that has lain longest, however short that is. A torso or a leg never.
#[test]
fn at_the_ceiling_the_longest_lying_arm_goes() {
    let mut s = new(1, ME);
    // Too near for an arm and its hand to look for each other, which would keep both.
    let away = [vec2(-7.0, 13.0), vec2(-7.5, 13.0), vec2(-8.0, 13.0)];
    let mut n = 0;
    while s.world().pieces.len() < 175 {
        let at = vec2(-21.0 + (n % 60) as f32 * 0.7, -14.5 + (n / 60) as f32);
        // None of them lacks anything that is there, and none is small: nothing goes home, and nothing to dust but at the ceiling.
        let (kind, parts) = [(ZombieKind::Boxer, Parts::LEGS), (ZombieKind::Sprinter, Parts::ALL.without(Parts::LEGS))][n % 2];
        lay(&mut s, kind, parts, at);
        n += 1;
    }
    let arms = away.map(|at| {
        // One after the other laid at their feet to be cut, and out of the way again.
        s.world_mut().pieces.iter_mut().filter(|p| p.kind == ZombieKind::Shuffler).for_each(|p| p.pos = at);
        let id = lay(&mut s, ZombieKind::Shuffler, ARM, ME + vec2(0.0, -1.5));
        (s.world_mut().players[0].stance, s.world_mut().players[0].pos) = (Stance::Free, ME);
        strike(&mut s, Action::Slash(Swing::Left));
        assert!(s.world().pieces.len() <= 180);
        id
    });
    // The last of the three cuts was one too many, and all of them less than 2 s ago: the first arm has gone.
    let left: Vec<PieceId> =
        s.world().pieces.iter().filter(|p| p.kind == ZombieKind::Shuffler && p.shape == Shape::Sleeve).map(|p| p.id).collect();
    assert_eq!((s.world().pieces.len(), left), (180, arms[1..].to_vec()));
    assert_eq!(s.world().pieces.iter().filter(|p| p.kind != ZombieKind::Shuffler).count(), n);
}

/// All who may are looked at, however many come before them in the list: who leaves, who mends, and who backs off.
#[test]
fn nobody_is_overlooked_at_the_end_of_the_list() {
    let crowd = |s: &mut Sim| {
        (0..150).for_each(|k| {
            let at = vec2(-21.0 + (k % 50) as f32 * 0.8, -14.5 + (k / 50) as f32 * 0.6);
            let i = put(s, ZombieKind::Boxer, Parts::LEG_L, at);
            // Free to go or to mend, had it only somebody to go to.
            s.world_mut().pieces[i].mind = Mind::Recover { t: 0.0, total: 1e9 };
        })
    };
    let mut s = new(1, ME);
    crowd(&mut s);
    let torso = lay(&mut s, ZombieKind::Shuffler, Parts::HEAD_TORSO, vec2(-10.0, 0.0));
    let arm = lay(&mut s, ZombieKind::Shuffler, ARM, vec2(10.0, 0.0));
    wait(&mut s, ME);
    assert_eq!(going(&s), [(arm, torso)]);

    // Two halves nobody is near get up, and two that somebody is near go away for it. Somebody stands, or 6 m would do.
    for (at, near) in [(vec2(12.0, 0.0), false), (vec2(0.0, 5.5), true)] {
        let mut s = new(1, ME);
        crowd(&mut s);
        let body = in_pieces(&mut s, ZombieKind::Shuffler, &[(Parts::ALL.without(Parts::LEGS), at), (Parts::LEGS, at + vec2(1.0, 0.0))]);
        lay(&mut s, ZombieKind::Boxer, Parts::ALL, vec2(20.0, 13.0));
        // Not on their way to the samurai before anybody backs off: 4 s after the first has come.
        s.world_mut().pieces.iter_mut().filter(|p| p.origin == body).for_each(|p| p.mind = Mind::Recover { t: 0.0, total: 7.0 });
        let mut aside = 0;
        for _ in 0..20 * 60 {
            wait(&mut s, ME);
            aside = aside.max(s.backing_off().count());
        }
        assert!(find(&s, body).is_some_and(|p| p.shape == Shape::Whole), "at {at}: it lies there still");
        assert_eq!(aside > 0, near, "at {at}: {aside} backed off");
    }
}

/// The note stays: whoever goes to a body whose own arm has crumbled leaves its old zombie with the note.
#[test]
fn what_has_crumbled_stays_noted() {
    use Parts as P;
    let me = vec2(-21.0, -13.0);
    let mut s = new(1, me);
    // Its arm is the first of 57 and goes to dust.
    let body = in_pieces(&mut s, ZombieKind::Shuffler, &[(P::ALL.without(ARM), vec2(20.0, 13.0)), (ARM, vec2(0.0, 14.0))]);
    let other = in_pieces(&mut s, ZombieKind::Sprinter, &[(P::ALL.without(ARM), vec2(0.0, -14.0)), (ARM, vec2(4.0, 14.0))]);
    (0..4).for_each(|i| still(&mut s, i));
    // Nobody lacks an arm for now but these two, and the samurai stands between them and it.
    let boxer = s.world().pieces.len();
    fill(&mut s, FULL - 1);
    // Only what lies there is looked at, so the first arm must find no home: the samurai is beside both bodies in turn.
    s.world_mut().pieces[0].pos = me + vec2(1.5, 0.0);
    s.world_mut().pieces[2].pos = me + vec2(-1.5, 0.0);
    wait(&mut s, me);
    assert_eq!(s.crumbled(body), ARM);
    assert_eq!(s.world().pieces.len(), boxer + FULL - 2);
    // Now the first body stands far off and walks: the second one's arm goes there.
    let i = s.world().pieces.iter().position(|p| p.id == body).unwrap();
    let p = &mut s.world_mut().pieces[i];
    (p.pos, p.mind) = (vec2(20.0, 13.0), Mind::Roam);
    let i = s.world().pieces.iter().position(|p| p.parts == ARM).unwrap();
    s.world_mut().pieces[i].mind = Mind::Roam;
    for _ in 0..10 * 60 {
        wait(&mut s, me);
        if s.crumbled(body) == P::default() {
            break;
        }
    }
    assert_eq!((s.crumbled(body), s.crumbled(other)), (P::default(), ARM), "the note has not changed hands");
    assert_eq!(find(&s, body).unwrap().parts, P::ALL);
    let theirs = s.world().pieces.iter().filter(|p| p.origin == other).fold(0, |m, p| m | p.parts.singly().0);
    assert_eq!(theirs | ARM.0, P::ALL.singly().0);
}

/// Rule 7: It is told once, as it starts to run, and not while it still lies there.
#[test]
fn it_is_told_as_it_sets_out() {
    let me = vec2(0.0, 13.0);
    let mut s = new(1, me);
    let i = put(&mut s, ZombieKind::Shuffler, ARM, vec2(9.0, 14.0));
    s.world_mut().pieces[i].mind = Mind::Tumble { t: 0.0, total: 0.5 };
    let arm = s.world().pieces[i].id;
    let home = lay(&mut s, ZombieKind::Shuffler, Parts::ALL.without(ARM), FAR);
    fill(&mut s, FLOOR);
    let mut told = Vec::new();
    for _ in 0..5 * 60 {
        wait(&mut s, me);
        assert_eq!(going(&s), [(arm, home)]);
        told.extend(s.events().iter().filter(|e| matches!(e, Event::Homeward { .. })).map(|e| (s.world().tick, *e)));
    }
    assert!(matches!(told[..], [(30..=32, Event::Homeward { piece, home: to })] if piece == arm && to == home), "{told:?}");
}

/// In every mode, in both places and with one to four samurai: with more than 40 small parts lying about they run home.
#[test]
fn they_run_home_in_every_game() {
    for scenario in [Scenario::Run, Scenario::Night] {
        for place in [Place::Fair, Place::Bath] {
            for players in 1..=4u8 {
                let mut s = Sim::new(RunConfig { seed: 3, players, place, scenario, ..RunConfig::default() });
                let mut rng = sev_sim::rng::Rng::new(6);
                let mut inputs = vec![PlayerInput::default(); players as usize];
                let who = format!("{scenario:?} in {place:?} with {players}");
                // Since when each has been on its way: it is chosen while it lies there, and told of as it gets up.
                let mut chosen: BTreeMap<PieceId, u32> = BTreeMap::new();
                let (mut off, mut longest) = (0, 0);
                while s.world().tick < 280 * 60 && s.world().over.is_none() {
                    s.world_mut().players.iter_mut().for_each(|p| p.balance = 3);
                    // They go after whatever is nearest and strike it in every way there is.
                    inputs.iter_mut().enumerate().for_each(|(k, i)| at_the_nearest(s.world(), k, &mut rng, i));
                    let before = small(&s);
                    s.step(&inputs);
                    let (tick, on) = (s.world().tick, going(&s));
                    chosen.retain(|id, _| on.iter().any(|g| g.0 == *id));
                    let cuts = s.events().iter().filter(|e| matches!(e, Event::Cut { .. })).count();
                    for (id, _) in &on {
                        if !chosen.contains_key(id) {
                            chosen.insert(*id, tick);
                            // One a tick, and only with more than 40 that are not on their way. A cut makes two of them at the most.
                            let others = on.len() - 1;
                            assert!(
                                before + 2 * cuts > FLOOR + others,
                                "{who}: chosen at {tick} with {before} small parts, {others} on their way"
                            );
                        }
                    }
                    for e in s.events() {
                        let Event::Homeward { piece, .. } = e else { continue };
                        off += 1;
                        let Some(since) = chosen.get(piece) else {
                            // It set out and was bowled over by a Rammer in the same tick: only then it is no longer on its way.
                            let flung = |e: &Event| matches!(e, Event::Flung { piece: p, .. } if p == piece);
                            assert!(s.events().iter().any(flung), "{who}: told of at {tick} and not on its way");
                            continue;
                        };
                        longest = longest.max(tick - since);
                    }
                }
                println!("{who}: {off} set out, up to {:.1} s after they were chosen", longest as f32 / 60.0);
                assert!(off > 3, "{who}: {off} set out");
            }
        }
    }
}

/// Whole runs: whatever is on its way is there, is small, attacks nobody, and is promised a place that nobody else is; no more than 56 small parts but for
/// legs, what attacks and what was just cut, struck or on its way; and every zombie is all there.
#[test]
fn whole_runs_of_it() {
    let (mut off, mut home, mut most, mut full) = (0, 0, 0, 0);
    for seed in 0..12 {
        let mut s = new(seed, vec2(-1.3, 3.0));
        let mut bot = bot::Bot::new(0, seed * 2, 20);
        // When something last happened to each.
        let mut touched: BTreeMap<PieceId, u32> = BTreeMap::new();
        while s.world().tick < 300 * 60 {
            s.world_mut().players[0].balance = 3;
            let input = bot.input(s.world());
            s.step(&[input]);
            let on = going(&s);
            let tick = s.world().tick;
            touched.extend(on.iter().map(|o| (o.0, tick)));
            // What a Lobber lets go of has lain there since then.
            touched.extend(s.loads().map(|l| (l.1, tick)));
            for e in s.events() {
                match *e {
                    Event::Cut { kept, loose, .. } => touched.extend([(kept, tick), (loose, tick)]),
                    Event::Bat { piece, .. } | Event::Flung { piece, .. } | Event::Joined { piece } | Event::CameDown { piece, .. } => {
                        touched.extend([(piece, tick)])
                    }
                    _ => {}
                }
            }
            let excused = |p: &Piece| {
                matches!(p.shape, Shape::Leg)
                    // What a Lobber is after does not crumble.
                    || s.loads().any(|l| l.1 == p.id)
                    || matches!(p.mind, Mind::WindUp { .. } | Mind::Strike { .. } | Mind::Held { .. } | Mind::Thrown { .. })
                    || touched.get(&p.id).is_some_and(|t| tick - t <= 121)
            };
            let lie = s.world().pieces.iter().filter(|p| is_small(p));
            assert!(small(&s) <= FULL || lie.clone().all(excused), "{} small parts, seed {seed} tick {tick}", small(&s));
            full += (small(&s) >= FULL) as usize;
            off += s.events().iter().filter(|e| matches!(e, Event::Homeward { .. })).count();
            most = most.max(on.len());
            let mut places = BTreeSet::new();
            for &(id, to) in &on {
                let p = find(&s, id).expect("on its way and not there");
                assert!(is_small(p) && !matches!(p.mind, Mind::WindUp { .. } | Mind::Strike { .. }), "{p:?}");
                assert!(places.insert((to, p.parts.0 & (p.parts.0).wrapping_neg())), "two of them to one place on {to}");
                assert!(!on.iter().any(|o| o.0 == to), "to one that is on its way itself");
            }
            home += on.len();
            if s.world().tick.is_multiple_of(20) {
                all_there(&s);
            }
        }
    }
    println!("{off} set out, {most} on their way at once at the most, {} s of it; {full} ticks with 56 small parts or more", home / 60);
    assert!(off > 100 && most >= 3 && full > 0, "{off} {most} {full}");
}

/// The same run twice is the same to the last digit.
#[test]
fn the_same_again() {
    let play = || {
        let mut s = new(5, vec2(-1.3, 3.0));
        let mut bot = bot::Bot::new(0, 10, 20);
        for _ in 0..240 * 60 {
            s.world_mut().players[0].balance = 3;
            let input = bot.input(s.world());
            s.step(&[input]);
        }
        format!("{:?} {:?}", s.world(), going(&s))
    };
    assert_eq!(play(), play());
}
