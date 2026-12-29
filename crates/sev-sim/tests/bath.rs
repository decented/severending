//! The Bathhouse's wet floor, pool and steam, and the huggers.

mod common;
use common::*;
use glam::{vec2, Vec2};
use sev_sim::place::steam_at;
use sev_sim::tune::*;
use sev_sim::*;

/// The quiet scene with its one shuffler frozen out of the way, and the samurai at `at`.
fn quiet(place: Place, at: Vec2) -> Sim {
    let mut s = sim_in(place, 1, Scenario::Quiet, 3);
    freeze(&mut s, 0);
    s.world_mut().pieces[0].pos = vec2(-19.0, 12.0);
    s.world_mut().players[0].pos = at;
    s
}

fn east(num: u32, action: Option<Action>) -> PlayerInput {
    PlayerInput { mv: Vec2::X, action, action_num: num }
}

#[test]
fn a_roll_on_the_wet_floor_goes_further_and_is_immune_throughout() {
    let roll = |place| {
        let mut s = quiet(place, vec2(-6.0, 7.0));
        s.world_mut().players[0].yaw = std::f32::consts::FRAC_PI_2;
        s.step(&[east(1, Some(Action::Roll))]);
        let from = s.world().players[0].pos.x;
        while matches!(s.world().players[0].stance, Stance::Roll { t, .. } if t < roll_time(place) + roll_slide(place)) {
            s.step(&[east(1, None)]);
        }
        s.world().players[0].pos.x - from
    };
    let (dry, wet) = (roll(Place::Fair), roll(Place::Bath));
    assert!(wet > dry + 3.0, "{dry} and {wet}");
    // Something High comes down on them at every moment of it, along the way measured above, where the floor is open. The same blow at somebody who
    // stands on that spot hurts, or it would show nothing.
    for after in 0..66u32 {
        let mut s = quiet(Place::Bath, vec2(-6.0, 7.0));
        s.world_mut().players[0].yaw = std::f32::consts::FRAC_PI_2;
        s.step(&[east(1, Some(Action::Roll))]);
        for _ in 0..after {
            s.step(&[east(1, None)]);
        }
        let at = s.world().players[0].pos;
        let struck = |s: &mut Sim| {
            let p = &mut s.world_mut().pieces[0];
            p.pos = at + vec2(0.0, -1.0);
            p.mind = Mind::Strike { attack: AttackKind::Swat, t: 0.0, total: 0.15 };
            (p.aim, p.timer, p.timer2) = (0.0, p.pos.x, p.pos.y);
            s.step(&[]);
            s.events().iter().any(|e| matches!(e, Event::Hurt { .. }))
        };
        assert!(struck(&mut quiet(Place::Bath, at)), "{after} ticks in, at {at}: it misses somebody who stands there");
        let rolling = (after + 1) as f32 * DT < WET_ROLL_TIME + WET_ROLL_SLIDE;
        assert_eq!(struck(&mut s), !rolling, "{after} ticks in");
    }
}

#[test]
fn a_cut_half_slides_further_in_the_bathhouse() {
    let far = |place| {
        // Open floor in both places.
        let spot = vec2(-1.3, 6.5);
        let mut s = quiet(place, spot + vec2(0.0, 2.0));
        s.world_mut().pieces[0].pos = spot;
        freeze(&mut s, 0);
        slash(&mut s, Action::Slash(Swing::Left));
        let legs = s.world().pieces.iter().find(|p| p.shape == Shape::Upper).expect("cut in two");
        legs.pos.distance(spot)
    };
    let (dry, wet) = (far(Place::Fair), far(Place::Bath));
    assert!(wet > dry * 1.3, "{dry} and {wet}");
}

#[test]
fn what_lands_in_the_pool_floats_to_an_edge_and_climbs_out() {
    let mut s = quiet(Place::Bath, vec2(0.0, 11.0));
    let p = &mut s.world_mut().pieces[0];
    (p.parts, p.shape) = (Parts::LEGS, Shape::Legs);
    (p.pos, p.vel, p.vy) = (vec2(0.0, 5.6), vec2(0.0, -9.0), 3.0);
    p.mind = Mind::Tumble { t: 0.0, total: 0.75 };
    let mut floated = 0;
    for _ in 0..8 * TICK_HZ {
        s.step(&[]);
        floated += matches!(s.world().pieces[0].mind, Mind::Away { .. }) as u32;
        if floated > 0 && !matches!(s.world().pieces[0].mind, Mind::Away { .. }) {
            break;
        }
    }
    let p = &s.world().pieces[0];
    let arena = arena::Arena::of(Place::Bath);
    let off = arena.pools.iter().map(|o| p.pos.distance(p.pos.clamp(o.min, o.max))).fold(f32::MAX, f32::min);
    assert!(floated as f32 * DT > CLIMB_TIME, "{floated}");
    assert!(off > 0.3 && off < 0.6 && geom::is_free(arena, p.pos, 0.33), "{} is {off} m from the water", p.pos);
}

/// Wherever it went in, it comes up where there is room, and not through the foot of a bridge's post.
#[test]
fn nobody_climbs_out_through_a_post() {
    let arena = arena::Arena::of(Place::Bath);
    let r = cut::radius_of(Shape::Legs);
    for pool in &arena.pools {
        let size = pool.max - pool.min;
        for n in 0..400 {
            let mut s = quiet(Place::Bath, vec2(0.0, 11.0));
            let p = &mut s.world_mut().pieces[0];
            (p.parts, p.shape) = (Parts::LEGS, Shape::Legs);
            let at = pool.min + size * vec2((n % 20) as f32 + 0.5, (n / 20) as f32 + 0.5) / 20.0;
            (p.pos, p.y, p.mind) = (at, 0.01, Mind::Tumble { t: 0.0, total: 0.75 });
            let mut climbed = false;
            for _ in 0..10 * TICK_HZ {
                s.step(&[]);
                let p = &s.world().pieces[0];
                match p.mind {
                    Mind::Away { t, total } if t > total - CLIMB_TIME => {
                        climbed = true;
                        let post = arena.posts.iter().find(|o| p.pos.distance(o.pos) < r + o.radius - 0.02);
                        assert!(post.is_none(), "in at {at}, out at {} through {post:?}", p.pos);
                    }
                    _ if climbed => break,
                    _ => {}
                }
            }
            assert!(climbed, "in at {at} and never out");
        }
    }
}

#[test]
fn a_whole_one_is_kept_out_of_the_pool() {
    let mut s = quiet(Place::Bath, vec2(0.0, 11.0));
    let p = &mut s.world_mut().pieces[0];
    (p.pos, p.vel) = (vec2(0.0, 5.6), vec2(0.0, -9.0));
    p.mind = Mind::Tripped { t: 0.0, total: 0.75 };
    for _ in 0..TICK_HZ {
        s.step(&[]);
        assert!(s.world().pieces[0].pos.y >= 5.3);
    }
}

#[test]
fn nobody_dashes_at_somebody_in_steam_or_from_it() {
    let (west, east_of) = (vec2(-4.5, -7.2), vec2(4.5, -7.2));
    let full = 25 * TICK_HZ;
    assert!(steam_at(full, west) == 1.0 && steam_at(full, east_of) == 0.0);
    assert_eq!(steam_at(full, vec2(-4.0, 0.0)), 0.0, "there is none over the pool");
    let dashes = |sprinter: Vec2, samurai: Vec2, ticks: u32| {
        let mut s = quiet(Place::Bath, samurai);
        s.world_mut().score.ticks = ticks;
        s.spawn_zombie(ZombieKind::Sprinter, sprinter, 0.0);
        run(&mut s, 60).iter().any(|e| matches!(e, Event::WindUp { attack: AttackKind::Dash, .. }))
    };
    assert!(dashes(east_of, west, 0) && dashes(west, east_of, 0));
    assert!(!dashes(east_of, west, full), "at somebody in steam");
    assert!(!dashes(west, east_of, full), "from steam");
}

/// Nor does a leg leap or a Rammer run there: whatever comes fast is seen to begin. Steam, and no steam, near enough for a leap.
#[test]
fn nobody_leaps_or_rams_at_somebody_in_steam_or_from_it() {
    let full = 25 * TICK_HZ;
    let (thick, clear) = (0..60)
        .map(|n| (vec2(-6.0 + n as f32 * 0.1, -7.2), vec2(-1.6 + n as f32 * 0.1, -7.2)))
        .find(|&(a, b)| steam_at(full, a) > STEAM_HIDES + 0.1 && steam_at(full, b) < STEAM_HIDES - 0.1)
        .expect("an edge of the steam");
    let begins = |kind: ZombieKind, parts: Parts, from: Vec2, samurai: Vec2, ticks: u32| {
        let mut s = quiet(Place::Bath, samurai);
        s.world_mut().score.ticks = ticks;
        s.spawn_zombie(kind, from, 0.0);
        let p = s.world_mut().pieces.last_mut().unwrap();
        (p.parts, p.shape) = (parts, cut::shape_of(parts));
        run(&mut s, 30).iter().any(|e| matches!(e, Event::WindUp { attack: AttackKind::Hop | AttackKind::Ram, .. }))
    };
    for (kind, parts) in [(ZombieKind::Sprinter, Parts::LEG_L), (ZombieKind::Sprinter, Parts::LEG_R), (ZombieKind::Rammer, Parts::ALL)] {
        assert!(begins(kind, parts, clear, thick, 0) && begins(kind, parts, thick, clear, 0), "{kind:?} {parts:?} without steam");
        assert!(!begins(kind, parts, clear, thick, full), "{kind:?} {parts:?} at somebody in steam");
        assert!(!begins(kind, parts, thick, clear, full), "{kind:?} {parts:?} from steam");
    }
}

/// The same goes for every charge and for a Rammer's run, from one side of the room to the other.
#[test]
fn nobody_begins_a_run_or_a_leap_in_steam() {
    let (west, east_of) = (vec2(-4.5, -7.2), vec2(4.5, -7.2));
    let full = 25 * TICK_HZ;
    for (kind, parts, attack) in
        [(ZombieKind::Sprinter, Parts::LEGS, AttackKind::LegCharge), (ZombieKind::Rammer, Parts::ALL, AttackKind::Ram)]
    {
        let begins = |from: Vec2, to: Vec2, ticks: u32| {
            let mut s = quiet(Place::Bath, to);
            s.world_mut().score.ticks = ticks;
            let i = put(&mut s, kind, parts, from);
            s.world_mut().pieces[i].mind = Mind::Roam;
            (0..60).any(|_| {
                s.world_mut().players[0].pos = to;
                s.step(&[]);
                s.events().iter().any(|e| matches!(e, Event::WindUp { attack: a, .. } if *a == attack))
            })
        };
        assert!(begins(east_of, west, 0) && begins(west, east_of, 0), "{attack:?}");
        assert!(!begins(east_of, west, full), "{attack:?} at somebody in steam");
        assert!(!begins(west, east_of, full), "{attack:?} from steam");
    }
}

/// How far a body of this radius reaches into the water, from outside it.
fn in_the_pool(at: Vec2, r: f32) -> f32 {
    let arena = arena::Arena::of(Place::Bath);
    arena.pools.iter().map(|o| r - at.distance(at.clamp(o.min, o.max))).fold(0.0, f32::max)
}

/// The pool is hard for whoever runs down a line, crooked or straight: the line bends or ends at its edge, and so does the run, whoever stands beyond.
#[test]
fn no_run_goes_into_the_pool() {
    let arena = arena::Arena::of(Place::Bath);
    let mut rng = sev_sim::rng::Rng::new(41);
    let mut at_the_edge = [0; 4];
    let what = [
        (ZombieKind::Sprinter, Parts::LEGS, AttackKind::LegCharge, 0.35),
        (ZombieKind::Sprinter, Parts::LEG_L, AttackKind::Hop, 0.25),
        (ZombieKind::Rammer, Parts::ALL, AttackKind::Ram, RAM_GIRTH),
        (ZombieKind::Rammer, Parts::LEGS, AttackKind::Ram, LEG_RAM_GIRTH),
    ];
    let mut told = 0;
    while told < 800 {
        let (kind, parts, attack, r) = what[told % 4];
        let from = vec2(rng.range(-11.0, 11.0), rng.range(-8.0, 8.5));
        if !geom::is_free(arena, from, r + 0.05) {
            continue;
        }
        told += 1;
        // Towards the middle of the pool, more or less.
        let aim = geom::yaw_of(vec2(rng.range(-8.0, 8.0), rng.range(-4.0, 4.0)) - from);
        let mut s = quiet(Place::Bath, from + geom::dir(aim) * 9.0);
        let i = put(&mut s, kind, parts, from);
        let total = if attack == AttackKind::LegCharge {
            CROOKED_CHARGE.wind
        } else if attack == AttackKind::Hop {
            HOP.wind
        } else {
            RAM.wind
        };
        let p = &mut s.world_mut().pieces[i];
        // The line stands: it is about to run.
        (p.aim, p.yaw, p.timer, p.timer2) = (aim, aim, from.x, from.y);
        p.mind = Mind::WindUp { attack, t: total - 2.5 * DT, total };
        let mut ran = false;
        for _ in 0..150 {
            let me = &mut s.world_mut().players[0];
            (me.pos, me.balance, me.shield) = (vec2(0.0, 13.0), 3, 1.0);
            s.step(&[]);
            let p = &s.world().pieces[i];
            let runs = matches!(p.mind, Mind::Strike { .. });
            ran |= runs;
            if runs {
                let wet = in_the_pool(p.pos, r);
                assert!(wet < 0.03, "{attack:?} of {parts:?} from {from} along {aim}: {wet} m into the water at {}", p.pos);
                at_the_edge[(told - 1) % 4] += (in_the_pool(p.pos, r + 0.05) > 0.0) as usize;
            }
        }
        assert!(ran, "{attack:?} of {parts:?} never ran");
    }
    assert!(at_the_edge.iter().all(|&n| n > 20), "{at_the_edge:?}");
}

/// A part on its way home goes round the pool or over a bridge, whichever side its home is on.
#[test]
fn the_way_home_leads_round_the_pool() {
    let hand = Parts::PALM_L.with(Parts::FINGERS_L);
    let arm = Parts::ARM_L.with(hand);
    for (from, to) in [
        (vec2(-10.0, 0.0), vec2(10.5, 0.0)),
        (vec2(0.0, 6.5), vec2(0.0, -7.0)),
        (vec2(10.5, -2.0), vec2(-10.0, 2.0)),
        (vec2(6.5, 6.5), vec2(6.5, -7.0)),
        (vec2(-6.6, -7.0), vec2(0.0, 7.0)),
    ] {
        for part in [arm, hand, Parts::LEG_L] {
            let me = vec2(19.5, 13.8);
            let mut s = quiet(Place::Bath, me);
            let lay = |s: &mut Sim, kind, parts, at| {
                let i = put(s, kind, parts, at);
                still(s, i);
                s.world().pieces[i].id
            };
            let id = lay(&mut s, ZombieKind::Shuffler, part, from);
            let body = match part {
                _ if part == arm => Parts::ALL.without(Parts::LEGS).without(arm),
                _ if part == hand => Parts::ARM_L,
                _ => Parts::LEG_R,
            };
            lay(&mut s, ZombieKind::Shuffler, body, to);
            for k in 0..42 {
                lay(&mut s, ZombieKind::Boxer, Parts::LEG_L, vec2(-20.5 + (k % 7) as f32 * 0.5, -14.5 + (k / 7) as f32 * 0.5));
            }
            s.world_mut().pieces.iter_mut().find(|p| p.id == id).unwrap().mind = Mind::Roam;
            let mut there = false;
            for _ in 0..12 * TICK_HZ {
                let p = &mut s.world_mut().players[0];
                (p.pos, p.vel, p.balance, p.shield) = (me, Vec2::ZERO, 3, 1.0);
                s.step(&[]);
                let p = s.world().pieces.iter().find(|p| p.id == id).expect("still there");
                assert!(in_the_pool(p.pos, 0.0) == 0.0 && !matches!(p.mind, Mind::Away { .. }), "{part:?} is in the water at {}", p.pos);
                assert!(arena::Arena::of(Place::Bath).pools.iter().all(|o| p.pos.cmple(o.min).any() || p.pos.cmpge(o.max).any()));
                if p.pos.distance(to) < 1.2 {
                    there = true;
                    break;
                }
            }
            assert!(there, "{part:?} from {from} to {to}: never there");
        }
    }
}

/// What is in the water swims to the edge first: it is not chosen to run home before it is out, nor is a body in the water anybody's home.
#[test]
fn nobody_in_the_water_runs_home() {
    let hand = Parts::PALM_L.with(Parts::FINGERS_L);
    let arm = Parts::ARM_L.with(hand);
    for wet_home in [false, true] {
        let me = vec2(19.5, 13.8);
        let mut s = quiet(Place::Bath, me);
        let (part_at, home_at) = if wet_home { (vec2(-10.0, 0.0), vec2(0.0, 0.0)) } else { (vec2(0.0, 0.0), vec2(-12.0, 6.5)) };
        let arm_i = put(&mut s, ZombieKind::Shuffler, arm, part_at);
        let body_i = put(&mut s, ZombieKind::Shuffler, Parts::ALL.without(Parts::LEGS).without(arm), home_at);
        for k in 0..42 {
            let i = put(&mut s, ZombieKind::Boxer, Parts::LEG_L, vec2(-20.5 + (k % 7) as f32 * 0.5, -14.5 + (k / 7) as f32 * 0.5));
            still(&mut s, i);
        }
        let (dry, wet) = if wet_home { (arm_i, body_i) } else { (body_i, arm_i) };
        still(&mut s, dry);
        (s.world_mut().pieces[wet].y, s.world_mut().pieces[wet].mind) = (0.01, Mind::Tumble { t: 0.0, total: 0.2 });
        let id = s.world().pieces[arm_i].id;
        let (mut swam, mut off) = (0, false);
        for _ in 0..12 * TICK_HZ {
            let p = &mut s.world_mut().players[0];
            (p.pos, p.vel, p.balance, p.shield) = (me, Vec2::ZERO, 3, 1.0);
            let was = s.world().pieces[wet].mind;
            s.step(&[]);
            let on_its_way = s.homeward().any(|h| h.0 == id);
            let away = |m: Mind| matches!(m, Mind::Away { .. });
            swam += away(s.world().pieces[wet].mind) as usize;
            assert!(
                !on_its_way || !(away(was) && away(s.world().pieces[wet].mind)),
                "sent off with one of them in the water, home: {wet_home}"
            );
            off |= on_its_way;
        }
        assert!(swam > 30 && off, "swam for {swam} ticks, set off later: {off}, home: {wet_home}");
    }
}

/// On the wet floor a dash that meets nobody slides on, a crooked charge does not: it ends where its line does. And what is knocked clear goes as far
/// as at the fair.
#[test]
fn a_crooked_charge_does_not_slide() {
    let after = |kind, parts, attack: AttackKind, timing: Timing| {
        let from = vec2(-10.0, 7.0);
        let mut s = quiet(Place::Bath, vec2(0.0, -14.0));
        let i = put(&mut s, kind, parts, from);
        let aim = std::f32::consts::FRAC_PI_2;
        let p = &mut s.world_mut().pieces[i];
        (p.aim, p.yaw, p.timer, p.timer2) = (aim, aim, from.x, from.y);
        p.mind = Mind::WindUp { attack, t: 0.0, total: timing.wind };
        // As it would have been wound up by itself.
        let mut end = None;
        for _ in 0..240 {
            s.world_mut().players[0].shield = 1.0;
            s.step(&[]);
            let p = &s.world().pieces[i];
            if let (Mind::Recover { .. }, None) = (p.mind, end) {
                end = Some(p.pos);
            }
            if let (Some(end), Mind::Roam) = (end, p.mind) {
                return end.distance(p.pos);
            }
        }
        panic!("{attack:?} is never over");
    };
    let crooked = after(ZombieKind::Sprinter, Parts::LEGS, AttackKind::LegCharge, CROOKED_CHARGE);
    assert!(crooked < 0.05, "a crooked charge slides {crooked} m");
    let knocked = |place: Place| {
        let mut s = quiet(place, vec2(-7.0, 7.0));
        s.world_mut().players[0].yaw = std::f32::consts::FRAC_PI_2;
        let i = put(&mut s, ZombieKind::Shuffler, Parts::LEG_L, vec2(-5.8, 7.0));
        let from = s.world().pieces[i].pos;
        strike(&mut s, Action::Slash(Swing::Left));
        for _ in 0..110 {
            s.world_mut().players[0].shield = 1.0;
            s.step(&[]);
        }
        assert!(matches!(s.world().pieces[i].mind, Mind::Tumble { .. }), "{:?}", s.world().pieces[i].mind);
        s.world().pieces[i].pos.distance(from)
    };
    let (dry, wet) = (knocked(Place::Fair), knocked(Place::Bath));
    println!("knocked {dry:.2} m at the fair, {wet:.2} m in the Bathhouse");
    assert!((dry - wet).abs() < 0.5 && dry > 5.0, "{dry} and {wet}");
}

/// A part is on its way home, or one of a couple, or carried, or spoken for by whoever carries: never two of them. In runs with two huggers and a floor
/// full of small parts.
#[test]
fn nobody_has_two_errands() {
    let (mut both, mut carried, mut off) = (0, 0, 0);
    for seed in 0..6u64 {
        let mut s = sim_in(Place::Bath, 1 + (seed % 2) as u8, Scenario::Run, seed);
        for gate in &arena::Arena::of(Place::Bath).spawns[..2] {
            s.spawn_zombie(ZombieKind::Hugger, gate.pos + gate.facing, 0.0);
        }
        let mut bots: Vec<_> = (0..1 + seed as usize % 2).map(|k| sev_sim::bot::Bot::new(k, seed * 2 + k as u64, 20)).collect();
        while s.world().tick < 300 * TICK_HZ {
            for p in &mut s.world_mut().players {
                p.balance = 3;
            }
            let inputs: Vec<PlayerInput> = bots.iter_mut().map(|b| b.input(s.world())).collect();
            s.step(&inputs);
            for (id, home) in s.homeward() {
                for who in [id, home] {
                    let held = s.world().pieces.iter().any(|p| p.id == who && matches!(p.mind, Mind::Held { .. }));
                    assert!(!held, "{who} is carried and on its way, or somebody's home, seed {seed} tick {}", s.world().tick);
                }
                off += 1;
            }
            let held = s.world().pieces.iter().filter(|p| matches!(p.mind, Mind::Held { .. })).count();
            (carried, both) = (carried + held, both + (held > 0 && s.homeward().next().is_some()) as usize);
            if s.world().tick.is_multiple_of(30) {
                check_world(&s);
            }
        }
    }
    println!("{carried} ticks of carrying, {off} of running home, {both} with both going on");
    assert!(carried > 300 && off > 300 && both > 60, "{carried} {off} {both}");
}

/// A torso and its legs lying apart, and a hugger by them. Everything else is out of the way.
fn halves(others: usize) -> Sim {
    // Near enough that the halves do not set off by themselves, far enough not to be bothered.
    halves_in(quiet(Place::Bath, vec2(-6.0, 11.0)), others)
}

/// The same, given a sim with one shuffler in it.
fn halves_in(mut s: Sim, others: usize) -> Sim {
    let torso = &mut s.world_mut().pieces[0];
    (torso.parts, torso.shape, torso.pos) = (Parts::ALL.without(Parts::LEGS), Shape::Upper, vec2(-13.0, 6.0));
    let origin = torso.origin;
    s.spawn_zombie(ZombieKind::Shuffler, vec2(-8.0, 7.0), 0.0);
    let legs = &mut s.world_mut().pieces[1];
    (legs.parts, legs.shape, legs.origin) = (Parts::LEGS, Shape::Legs, origin);
    freeze(&mut s, 1);
    for i in 0..others {
        s.spawn_zombie(ZombieKind::Shuffler, vec2(8.0 + (i % 6) as f32 * 1.5, -8.0 + (i / 6) as f32 * 1.5), 0.0);
        freeze(&mut s, 2 + i);
    }
    s.spawn_zombie(ZombieKind::Hugger, vec2(-15.0, 7.0), 0.0);
    s
}

/// Steps until the event turns up, for at most `secs`.
fn until(s: &mut Sim, secs: u32, what: fn(&Event) -> bool) -> bool {
    (0..secs * TICK_HZ).any(|_| {
        s.step(&[]);
        check_world(s);
        s.events().iter().any(what)
    })
}

#[test]
fn a_hugger_picks_up_a_half_and_joins_it_to_the_other() {
    let mut s = halves(0);
    assert!(until(&mut s, 5, |e| matches!(e, Event::Picked { .. })));
    assert_eq!(s.world().pieces.iter().filter(|p| matches!(p.mind, Mind::Held { .. })).count(), 1);
    assert!(until(&mut s, 10, |e| matches!(e, Event::Joined { .. })));
    assert_eq!(s.world().pieces.len(), 2);
    assert!(s.world().pieces.iter().all(|p| p.shape == Shape::Whole && p.parts == Parts::ALL));
}

#[test]
fn a_hugger_drops_what_it_holds_when_hit() {
    let mut s = halves(0);
    assert!(until(&mut s, 5, |e| matches!(e, Event::Picked { .. })));
    run(&mut s, 40);
    let hugger = s.world().pieces.iter().find(|p| p.kind == ZombieKind::Hugger).unwrap().pos;
    let me = &mut s.world_mut().players[0];
    (me.pos, me.vel, me.yaw) = (hugger + vec2(0.0, 1.8), Vec2::ZERO, std::f32::consts::PI);
    let told = slash(&mut s, Action::Slash(Swing::Left));
    assert!(told.iter().any(|e| matches!(e, Event::Cut { .. })), "{told:?}");
    assert!(s.world().pieces.iter().all(|p| !matches!(p.mind, Mind::Held { .. })));
    check_world(&s);
}

/// It does not run after something for ever.
#[test]
fn a_hugger_lets_go_of_what_it_cannot_bring_home() {
    let mut s = halves(0);
    assert!(until(&mut s, 5, |e| matches!(e, Event::Picked { .. })));
    let held = |s: &Sim| s.world().pieces.iter().position(|p| matches!(p.mind, Mind::Held { .. }));
    let mut long = 0;
    while let Some(i) = held(&s) {
        // The other half is always somewhere else.
        let (carrier, spots) = (s.world().pieces[i].pos, [vec2(-13.0, 7.0), vec2(13.0, 7.0)]);
        let away = if carrier.distance(spots[0]) > carrier.distance(spots[1]) { spots[0] } else { spots[1] };
        s.world_mut().pieces.iter_mut().filter(|p| p.shape != Shape::Whole && !matches!(p.mind, Mind::Held { .. })).for_each(|p| {
            if p.pos.distance(carrier) < 4.0 {
                p.pos = away;
            }
        });
        s.step(&[]);
        long += 1;
        assert!(long < (HUG_PATIENCE as u32 + 2) * TICK_HZ, "it has carried its armful about for {} s", long / TICK_HZ);
    }
    assert!(long > (HUG_PATIENCE as u32 - 2) * TICK_HZ, "it gave up after {} s", long / TICK_HZ);
    assert_eq!(s.world().pieces.len(), 3);
}

#[test]
fn a_hugger_waits_rather_than_make_a_thirteenth() {
    // Eleven others and the hugger itself are twelve on their feet.
    let mut s = halves(11);
    assert!(until(&mut s, 5, |e| matches!(e, Event::Picked { .. })));
    assert!(!until(&mut s, 15, |e| matches!(e, Event::Joined { .. })));
    assert!(s.world().pieces.iter().any(|p| matches!(p.mind, Mind::Held { .. })), "still holding on");
    let gone = &mut s.world_mut().pieces[2];
    (gone.parts, gone.shape) = (Parts::LEGS, Shape::Legs);
    let joined = (0..10 * TICK_HZ).any(|_| {
        s.step(&[]);
        s.events().iter().any(|e| matches!(e, Event::Joined { .. }))
    });
    assert!(joined);
}

/// What it carries never follows it in one leap, nor hangs in the air behind it.
#[test]
fn an_armful_that_cannot_follow_slips_out_of_its_arms() {
    let mut s = halves(0);
    assert!(until(&mut s, 5, |e| matches!(e, Event::Picked { .. })));
    run(&mut s, 20);
    let held = |s: &Sim| s.world().pieces.iter().find(|p| matches!(p.mind, Mind::Held { .. })).map(|p| (p.id, p.pos));
    let (id, from) = held(&s).expect("still held");
    // All at once its carrier is on the other side of the room.
    s.world_mut().pieces.iter_mut().find(|p| p.kind == ZombieKind::Hugger).unwrap().pos = vec2(-14.0, 13.5);
    s.step(&[]);
    check_world(&s);
    let p = s.world().pieces.iter().find(|p| p.id == id).unwrap();
    assert!(held(&s).is_none() && p.pos.distance(from) < 0.2, "{from} to {} {:?}", p.pos, p.mind);
}

/// Something solid between what it carries and what that goes on to, near as they are: it is never put through, and let go of in a second.
#[test]
fn an_armful_is_not_put_down_through_a_wall() {
    let mast = vec2(-24.4, -2.6);
    assert!(arena::Arena::of(Place::Train).posts.iter().any(|o| o.pos == mast && o.radius == 0.2));
    // Near enough that the halves do not set off by themselves.
    let mut s = halves_in(quiet(Place::Train, vec2(-18.0, -2.6)), 0);
    for i in 0..2 {
        freeze(&mut s, i);
    }
    // The torso by the hugger, the legs on the far side of the mast. Whatever becomes of the torso, those two stay where they are.
    let (beside, beyond) = (mast - vec2(0.59, 0.0), mast + vec2(0.545, 0.0));
    let stay = |s: &mut Sim| {
        for p in &mut s.world_mut().pieces {
            match p.shape {
                Shape::Whole => (p.pos, p.vel, p.yaw) = (beside, Vec2::ZERO, std::f32::consts::FRAC_PI_2),
                Shape::Legs => p.pos = beyond,
                _ => {}
            }
        }
        s.step(&[]);
        check_world(s);
        assert!(!s.events().iter().any(|e| matches!(e, Event::Joined { .. })), "joined through the mast");
    };
    s.world_mut().pieces[0].pos = beside - vec2(0.5, 0.0);
    let held = |s: &Sim| s.world().pieces.iter().any(|p| matches!(p.mind, Mind::Held { .. }));
    let picked = (0..3 * TICK_HZ).any(|_| {
        stay(&mut s);
        held(&s)
    });
    assert!(picked, "never picked up");
    let ticks = (0..5 * TICK_HZ).take_while(|_| {
        stay(&mut s);
        held(&s)
    });
    let after = ticks.count() as f32 * DT - PICK_TIME;
    assert!((0.8..1.2).contains(&after), "let go {after} s after it had it");
    // It does not begin again at once.
    for _ in 0..2 * TICK_HZ {
        stay(&mut s);
        assert!(!held(&s));
    }
}

/// The halves of a third lie where they are, and no hugger fetches them, for as long as two are on their feet.
#[test]
fn a_third_hugger_stays_in_two_until_there_is_room_for_it() {
    let mut s = halves(0);
    s.world_mut().pieces[..2].iter_mut().for_each(|p| p.kind = ZombieKind::Hugger);
    let second = s.spawn_zombie(ZombieKind::Hugger, vec2(-16.0, 5.0), 0.0);
    let together = |s: &mut Sim| {
        (0..15 * TICK_HZ).any(|_| {
            // Nobody has time for anything once the samurai is down.
            (s.world_mut().players[0].balance, s.world_mut().players[0].shield) = (3, 1.0);
            s.step(&[]);
            check_world(s);
            s.events().iter().any(|e| matches!(e, Event::Joined { .. }))
        })
    };
    assert!(!together(&mut s));
    assert!(s.world().pieces.iter().all(|p| !matches!(p.mind, Mind::Held { .. })));
    s.world_mut().pieces.iter_mut().find(|p| p.id == second).unwrap().kind = ZombieKind::Shuffler;
    assert!(together(&mut s));
}

/// What has just been struck is neither picked up nor joined on to before it has come to rest.
#[test]
fn a_hugger_waits_for_a_piece_to_come_to_rest() {
    let mut s = halves(0);
    let tumbling = Mind::Tumble { t: 0.0, total: 0.75 };
    let mut wait = |down: &[Shape], what: fn(&Event) -> bool| {
        (0..10 * TICK_HZ).any(|_| {
            s.world_mut().pieces.iter_mut().filter(|p| down.contains(&p.shape)).for_each(|p| (p.mind, p.vel) = (tumbling, Vec2::ZERO));
            s.step(&[]);
            check_world(&s);
            s.events().iter().any(what)
        })
    };
    let (picked, joined) = (|e: &Event| matches!(e, Event::Picked { .. }), |e: &Event| matches!(e, Event::Joined { .. }));
    assert!(!wait(&[Shape::Upper, Shape::Legs], picked));
    assert!(wait(&[Shape::Legs], picked));
    assert!(!wait(&[Shape::Legs], joined));
    assert!(wait(&[], joined));
}

/// In a night the last place belongs to whoever is next at the gates, or nobody new would ever come once a hugger has filled the house.
#[test]
fn a_hugger_leaves_the_last_place_to_a_newcomer() {
    let mut s = sim_in(Place::Bath, 1, Scenario::Night, 1);
    s.spawn_zombie(ZombieKind::Shuffler, vec2(0.0, 0.0), 0.0);
    // Nine others and the hugger; the night's first walker makes eleven.
    let mut s = halves_in(s, 9);
    s.world_mut().players[0].pos = vec2(-6.0, 11.0);
    let mut came = 0;
    for _ in 0..20 * TICK_HZ {
        let me = &mut s.world_mut().players[0];
        (me.pos, me.balance, me.shield) = (vec2(-6.0, 11.0), 3, 1.0);
        s.step(&[]);
        assert!(!s.events().iter().any(|e| matches!(e, Event::Joined { .. })));
        came += s.events().iter().filter(|e| matches!(e, Event::Arrive { .. })).count();
    }
    assert_eq!(came, 2);
    assert!(s.world().pieces.iter().any(|p| matches!(p.mind, Mind::Held { .. })), "still holding on");
}

/// Neither Huggers nor Boxers come any more: Shufflers and, from the second act on, Sprinters, three to two, here as at the fair, and a Rammer now and
/// then (`rammer.rs`).
#[test]
fn only_shufflers_sprinters_and_rammers_come() {
    for (place, scenario) in [Place::Fair, Place::Bath].into_iter().flat_map(|p| [Scenario::Night, Scenario::Run].map(|s| (p, s))) {
        let (mut shufflers, mut all) = (0, 0);
        for seed in 0..12u64 {
            let mut s = sim_in(place, 1 + (seed % 4) as u8, scenario, seed);
            while s.world().over.is_none() && s.world().score.ticks < 280 * TICK_HZ {
                for p in &mut s.world_mut().players {
                    (p.balance, p.shield) = (3, 1.0);
                }
                s.step(&[]);
                let act = act_at(s.world().score.ticks);
                for e in s.events() {
                    let Event::Arrive { kind, .. } = *e else { continue };
                    // Rammers and Lobbers come by dice of their own.
                    if matches!(kind, ZombieKind::Rammer | ZombieKind::Lobber) {
                        continue;
                    }
                    assert!(matches!(kind, ZombieKind::Shuffler | ZombieKind::Sprinter), "{kind:?} in {place:?} {scenario:?}");
                    assert!(kind == ZombieKind::Shuffler || scenario == Scenario::Run || act > 0, "a Sprinter in the first act");
                    // The rows of a night have a rule of their own.
                    if scenario == Scenario::Run {
                        (all, shufflers) = (all + 1, shufflers + (kind == ZombieKind::Shuffler) as usize);
                    }
                }
            }
        }
        println!("{place:?} {scenario:?}: {shufflers} of {all}");
        assert!(scenario == Scenario::Night || (50..=70).contains(&(shufflers * 100 / all)), "{place:?}: {shufflers} of {all}");
    }
}

/// What comes down on the pool's edge when it is done tumbling is on dry floor that very tick, whichever way it was going.
#[test]
fn nothing_lies_on_the_edge_of_the_pool() {
    let arena = arena::Arena::of(Place::Bath);
    let shapes = [Parts::ALL.without(Parts::LEGS), Parts::LEGS, Parts::ARM_L, Parts::PALM_L, Parts::FINGERS_L];
    let mut landed = 0;
    for pool in &arena.pools {
        for parts in shapes {
            for n in 0..160 {
                let mut s = quiet(Place::Bath, vec2(0.0, 13.0));
                // Just inside each edge in turn, on its way out over it and nearly down.
                let (along, vy) = ((n / 4) as f32 / 40.0, if n % 8 < 4 { -1.4 } else { -0.3 });
                let at = pool.min + (pool.max - pool.min) * along;
                let (at, out) = match n % 4 {
                    0 => (vec2(pool.min.x + 0.01, at.y), Vec2::NEG_X),
                    1 => (vec2(pool.max.x - 0.01, at.y), Vec2::X),
                    2 => (vec2(at.x, pool.min.y + 0.01), Vec2::NEG_Y),
                    _ => (vec2(at.x, pool.max.y - 0.01), Vec2::Y),
                };
                let p = &mut s.world_mut().pieces[0];
                (p.parts, p.shape) = (parts, cut::shape_of(parts));
                (p.pos, p.vel, p.y, p.vy) = (at, out * 3.0, 0.002, vy);
                // Its last tick of tumbling is over the water; it comes down as it leaves it.
                p.mind = Mind::Tumble { t: 0.6, total: 0.6 };
                for _ in 0..30 {
                    s.step(&[]);
                    let p = &s.world().pieces[0];
                    let clear = geom::is_free(arena, p.pos, cut::radius_of(p.shape) - 0.02);
                    let up = p.y > 0.0 || matches!(p.mind, Mind::Tumble { .. } | Mind::Away { .. });
                    assert!(clear || up, "{parts:?} from {at}: {} {:?}", p.pos, p.mind);
                }
                landed += !matches!(s.world().pieces[0].mind, Mind::Away { .. }) as u32;
            }
        }
    }
    assert!(landed > 100, "{landed}");
}

/// What a blow has thrown over the pool is no load for a hugger, not even just above the water: it falls in and climbs out first.
#[test]
fn nothing_over_the_pool_is_picked_up() {
    let mut s = sim_in(Place::Bath, 1, Scenario::Run, 5001);
    let pool = &arena::Arena::of(Place::Bath).pools[0];
    let edge = vec2(pool.min.x, (pool.min.y + pool.max.y) * 0.5);
    let hugger = s.spawn_zombie(ZombieKind::Hugger, edge - vec2(0.6, 0.0), 0.0);
    let mut halves = [0; 2];
    for (n, (parts, at)) in
        [(Parts::LEGS, edge + vec2(0.15, 0.0)), (Parts::ALL.without(Parts::LEGS), edge - vec2(3.0, 0.0))].into_iter().enumerate()
    {
        halves[n] = s.spawn_zombie(ZombieKind::Shuffler, at, 0.0);
        let p = s.world_mut().pieces.last_mut().unwrap();
        (p.parts, p.shape, p.origin) = (parts, cut::shape_of(parts), halves[0]);
    }
    let mut picked = false;
    for tick in 0..6 * TICK_HZ {
        // For three seconds the legs are about to touch the water, then they lie at the edge.
        let over = tick < 3 * TICK_HZ;
        let w = s.world_mut();
        w.players[0].pos = pool.max + vec2(1.0, 1.0);
        for p in &mut w.pieces {
            if p.id == hugger && p.mind != Mind::Roam {
                p.mind = Mind::Roam;
            }
            if p.id == halves[0] && !matches!(p.mind, Mind::Held { .. }) {
                (p.pos, p.vel) = (edge + vec2(if over { 0.15 } else { -0.3 }, 0.0), Vec2::ZERO);
                (p.y, p.vy) = (if over { 0.03 } else { 0.0 }, 0.0);
                p.mind = Mind::Recover { t: 0.0, total: 9.0 };
            }
        }
        s.step(&[]);
        for e in s.events() {
            if let Event::Picked { piece, .. } = e {
                assert!(!over && *piece == halves[0], "{e:?} at tick {tick}");
                picked = true;
            }
        }
    }
    assert!(picked, "nor from the edge of it");
}
