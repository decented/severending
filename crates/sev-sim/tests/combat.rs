mod common;
use common::*;
use glam::{vec2, Vec2};
use sev_sim::tune::DASH_TIME;
use sev_sim::*;

/// Puts the frozen duel zombie into a strike at the samurai and runs it, having started `action` `lead` ticks earlier.
fn struck(attack: AttackKind, action: Option<Action>, lead: u32) -> (u8, Vec<Event>) {
    let mut s = duel(ZombieKind::Shuffler);
    s.world_mut().players[0].pos = vec2(0.0, 1.0);
    if let Some(a) = action {
        s.step(&[act(a, 1)]);
        run(&mut s, lead);
    }
    let at = s.world().players[0].pos;
    let p = &mut s.world_mut().pieces[0];
    p.pos = at - vec2(0.0, 0.6);
    p.aim = 0.0;
    p.timer = p.pos.x;
    p.timer2 = p.pos.y;
    // Whoever runs down a line does so in the time it has.
    p.mind = Mind::Strike { attack, t: 0.0, total: if attack == AttackKind::Dash { DASH_TIME } else { 0.15 } };
    let events = run(&mut s, 3);
    (s.world().players[0].balance, events)
}

#[test]
fn jump_beats_low_roll_beats_high_neither_beats_all() {
    let low = AttackKind::Kick;
    let high = AttackKind::Swat;
    let all = AttackKind::Dash;
    assert_eq!(attack_shape(low, ZombieKind::Shuffler).0, Band::Low);
    assert_eq!(attack_shape(high, ZombieKind::Shuffler).0, Band::High);
    assert_eq!(attack_shape(all, ZombieKind::Shuffler).0, Band::All);
    assert_eq!(struck(low, None, 0).0, 2);
    assert_eq!(struck(high, None, 0).0, 2);
    assert_eq!(struck(low, Some(Action::Jump), 15).0, 3);
    assert_eq!(struck(high, Some(Action::Jump), 15).0, 2);
    // A roll carries the samurai along, so it is measured from where they are.
    assert_eq!(struck(high, Some(Action::Roll), 2).0, 3);
    assert_eq!(struck(low, Some(Action::Roll), 0).0, 2);
    assert_eq!(struck(all, Some(Action::Jump), 15).0, 2);
    assert_eq!(struck(all, Some(Action::Roll), 0).0, 2);
    assert_eq!(struck(AttackKind::Trip, None, 0).0, 3);
    assert!(struck(AttackKind::Trip, None, 0).1.iter().any(|e| matches!(e, Event::Tripped { .. })));
}

#[test]
fn a_hit_gives_protection() {
    let mut s = duel(ZombieKind::Shuffler);
    let mut hurts = Vec::new();
    for tick in 0..150u32 {
        let at = s.world().players[0].pos;
        let p = &mut s.world_mut().pieces[0];
        p.pos = at - vec2(0.0, 1.0);
        p.aim = 0.0;
        p.timer = p.pos.x;
        p.timer2 = p.pos.y;
        // A fresh strike every ten ticks.
        if tick % 10 == 0 {
            p.mind = Mind::Recover { t: 0.0, total: 1e9 };
            s.step(&[]);
            s.world_mut().pieces[0].mind = Mind::Strike { attack: AttackKind::Kick, t: 0.0, total: 0.1 };
        }
        s.step(&[]);
        if s.events().iter().any(|e| matches!(e, Event::Hurt { .. })) {
            hurts.push(s.world().tick);
        }
    }
    assert!(hurts.len() >= 2, "{hurts:?}");
    assert!(hurts.windows(2).all(|w| (w[1] - w[0]) as f32 * DT >= 1.2), "{hurts:?}");
}

fn fallen_pair() -> Sim {
    let mut s = sim(2, Scenario::Quiet, 3);
    let w = s.world_mut();
    w.pieces[0].pos = vec2(20.0, -14.0);
    w.players[0].pos = vec2(0.0, 3.0);
    w.players[1].pos = vec2(2.0, 3.0);
    w.players[1].stance = Stance::Down { t: 0.0 };
    w.players[1].balance = 0;
    freeze(&mut s, 0);
    s
}

/// Three seconds more with the helper of `fallen_pair` kept out of reach: whoever is down stays down.
fn left_lying(s: &mut Sim) {
    for _ in 0..3 * TICK_HZ {
        let away = vec2(-3.0, 3.0);
        assert!(away.distance(s.world().players[1].pos) > tune::RESCUE_RANGE);
        s.world_mut().players[0].pos = away;
        s.step(&[]);
        assert!(!s.events().iter().any(|e| matches!(e, Event::Rescued { .. })));
        assert!(matches!(s.world().players[1].stance, Stance::Down { .. }));
    }
}

#[test]
fn rescue_takes_a_second_and_a_half_and_resets() {
    let mut s = fallen_pair();
    let events = run(&mut s, 89);
    assert!(events.iter().any(|e| matches!(e, Event::RescueStart { fallen: 1, by: 0 })));
    assert!(matches!(s.world().players[1].stance, Stance::Down { .. }));
    run(&mut s, 1);
    let p = &s.world().players[1];
    assert!(matches!(p.stance, Stance::Rising { .. }) && p.balance == 1 && p.shield > 1.9);

    // Out of reach empties the ring.
    let mut s = fallen_pair();
    run(&mut s, 60);
    s.world_mut().players[0].pos = vec2(-3.0, 3.0);
    let events = run(&mut s, 1);
    assert!(events.iter().any(|e| matches!(e, Event::RescueBroken { fallen: 1 })));
    assert_eq!(s.world().players[1].rescue, 0.0);
    left_lying(&mut s);

    // So does being hit.
    let mut s = fallen_pair();
    run(&mut s, 60);
    let p = &mut s.world_mut().pieces[0];
    p.pos = vec2(0.0, 2.0);
    p.timer = 0.0;
    p.timer2 = 2.0;
    p.aim = 0.0;
    p.mind = Mind::Strike { attack: AttackKind::Kick, t: 0.0, total: 0.15 };
    run(&mut s, 1);
    assert_eq!(s.world().players[0].balance, 2);
    assert_eq!(s.world().players[1].rescue, 0.0);
    // Still again, or what hit them goes on to attack.
    freeze(&mut s, 0);
    left_lying(&mut s);
}

#[test]
fn a_fallen_samurai_crawls_and_pings() {
    let mut s = fallen_pair();
    s.world_mut().players[0].pos = vec2(-6.0, 3.0);
    let start = s.world().players[1].pos;
    for n in 0..60 {
        s.step(&[PlayerInput::default(), PlayerInput { mv: Vec2::X, action: Some(Action::Jump), action_num: n / 60 + 1 }]);
    }
    assert!((s.world().players[1].pos.distance(start) - 0.8).abs() < 0.05);
    assert_eq!(s.world().players[1].y, 0.0);
}

#[test]
fn the_run_ends_the_tick_nobody_stands() {
    let mut s = fallen_pair();
    s.world_mut().players[0].balance = 1;
    s.world_mut().players[0].pos = vec2(-6.0, 3.0);
    let p = &mut s.world_mut().pieces[0];
    p.pos = vec2(-6.0, 2.0);
    p.timer = -6.0;
    p.timer2 = 2.0;
    p.aim = 0.0;
    p.mind = Mind::Strike { attack: AttackKind::Kick, t: 0.0, total: 0.15 };
    s.step(&[]);
    let Some(End::Fell(over)) = s.world().over else { panic!("over on the same tick") };
    assert_eq!((over.player, over.attack, over.kind), (0, AttackKind::Kick, ZombieKind::Shuffler));
    assert!(s.events().contains(&Event::RunOver));
    let ticks = s.world().score.ticks;
    s.step(&[]);
    assert_eq!(s.world().score.ticks, ticks);
    assert!(s.events().is_empty());
}

#[test]
fn a_missing_phone_is_not_hurt() {
    let mut s = duel(ZombieKind::Shuffler);
    s.world_mut().players[0].connected = false;
    s.world_mut().pieces[0].mind = Mind::Roam;
    let events = run(&mut s, 600);
    assert!(!events.iter().any(|e| matches!(e, Event::Hurt { .. } | Event::WindUp { .. })));
}

#[test]
fn old_action_numbers_do_nothing() {
    let mut s = duel(ZombieKind::Shuffler);
    s.world_mut().players[0].pos = vec2(10.0, 3.0);
    s.step(&[act(Action::Jump, 5)]);
    run(&mut s, 60);
    for num in [5, 4, 1] {
        s.step(&[act(Action::Roll, num)]);
        assert_eq!(s.world().players[0].stance, Stance::Free);
        assert!(s.events().is_empty());
    }
    // An action too early to buffer is spent, not saved for later.
    s.step(&[act(Action::Jump, 6)]);
    s.step(&[act(Action::Roll, 7)]);
    let events = run(&mut s, 90);
    assert!(!events.iter().any(|e| matches!(e, Event::Roll { .. })));
    // One inside the last 0.15 s runs straight after.
    s.step(&[act(Action::Jump, 8)]);
    run(&mut s, 36);
    s.step(&[act(Action::Roll, 9)]);
    let events = run(&mut s, 20);
    assert!(events.iter().any(|e| matches!(e, Event::Roll { .. })));
}

#[test]
fn barriers_need_a_jump() {
    let arena = Arena::fair();
    let mut walk = Samurai::at(vec2(0.0, 8.0));
    let mut events = Vec::new();
    let input = PlayerInput { mv: vec2(0.0, 1.0), ..Default::default() };
    for _ in 0..60 {
        step_samurai(&mut walk, &input, sev_sim::Ground::clear(arena), &mut events, 0);
    }
    assert!(walk.pos.y < 9.0);
    assert_eq!(events.iter().filter(|e| matches!(e, Event::Snag { .. })).count(), 1);
    let mut jump = walk.clone();
    jump.pos = vec2(0.0, 8.5);
    for n in 0..60 {
        let action = (n == 0).then_some(Action::Jump);
        step_samurai(&mut jump, &PlayerInput { mv: vec2(0.0, 1.0), action, action_num: 1 }, sev_sim::Ground::clear(arena), &mut events, 0);
    }
    assert!(jump.pos.y > 10.2, "{}", jump.pos);
}

/// Sends the duel's zombie along +Z, at `speed` or down its line, in the middle of its strike and moves the samurai with `at(where the zombie is)`. Gives the
/// distance between the two at the moment of the blow, if there was one.
fn charged(parts: Parts, shape: Shape, attack: AttackKind, speed: f32, at: &dyn Fn(Vec2) -> Vec2) -> Option<f32> {
    let mut s = duel(ZombieKind::Sprinter);
    let from = vec2(0.0, -5.0);
    let ticks = 60;
    for tick in 0..ticks {
        let w = s.world_mut();
        let p = &mut w.pieces[0];
        // Whoever runs down a line does that by itself.
        let runs = matches!(attack, AttackKind::Dash | AttackKind::LegCharge);
        if !runs || tick == 0 {
            (p.parts, p.shape, p.pos, p.aim, p.yaw) = (parts, shape, from + vec2(0.0, speed * tick as f32 * DT), 0.0, 0.0);
            (p.timer, p.timer2) = (from.x, from.y);
            p.mind = Mind::Strike { attack, t: tick as f32 * DT, total: if runs { DASH_TIME } else { ticks as f32 * DT + 1.0 } };
        }
        let zombie = p.pos;
        w.players[0].pos = at(zombie);
        s.step(&[]);
        if s.events().iter().any(|e| matches!(e, Event::Hurt { .. })) {
            return Some(s.world().pieces[0].pos.distance(at(zombie)));
        }
    }
    None
}

/// The line on the floor says where it is going to run. Only the runner itself hurts.
#[test]
fn a_charge_hurts_whom_it_touches_and_nobody_else_on_its_line() {
    let whole = (Parts::ALL, Shape::Whole, AttackKind::Dash, 10.0);
    let legs = (Parts::LEGS, Shape::Legs, AttackKind::LegCharge, 8.0);
    let fingers = (Parts::FINGERS_L, Shape::Fingers, AttackKind::Spring, 7.0);
    for (parts, shape, attack, speed) in [whole, legs, fingers] {
        let go = |at: &dyn Fn(Vec2) -> Vec2| charged(parts, shape, attack, speed, at);
        let ahead = if shape == Shape::Fingers { -3.0 } else { -1.0 };
        // In its way: hit, and only once it is there.
        let gap = go(&|_| vec2(0.0, ahead)).unwrap_or_else(|| panic!("{attack:?} went through somebody"));
        assert!(gap < 0.95, "{attack:?} hurt from {gap} m away");
        // Beside its line, close enough to feel the wind but not touched.
        assert_eq!(go(&|_| vec2(0.86, ahead)), None, "{attack:?} hurt somebody beside it");
        // Stepping on to the line once it has gone by, and following it.
        assert_eq!(go(&|z| vec2(0.0, z.y - 1.2)), None, "{attack:?} hurt somebody behind it");
        // Further down the line than it has got.
        assert_eq!(go(&|z| vec2(0.0, z.y + 1.6)), None, "{attack:?} hurt somebody it had not reached");
    }
}

/// Punches and headbutts reach out in front. Whoever runs along behind the one that lunges is left alone.
#[test]
fn a_lunge_hurts_nobody_behind_it() {
    let glove = Parts(Parts::PALM_L.0 | Parts::FINGERS_L.0);
    let arm = Parts(Parts::ARM_L.0 | glove.0);
    let lunges = [
        (Parts::ALL, Shape::Whole, AttackKind::Jab, tune::JAB),
        (Parts::ALL, Shape::Whole, AttackKind::Headbutt, tune::HEADBUTT),
        (arm, Shape::Arm, AttackKind::ArmSwing, tune::BOXER_ARM_PUNCH),
        (glove, Shape::Hand, AttackKind::GlovePunch, tune::GLOVE_PUNCH),
    ];
    for (parts, shape, attack, timing) in lunges {
        let (ticks, mut worst) = ((timing.active / DT).round() as usize, 0.0f32);
        for back in 1..30 {
            let back = back as f32 * 0.1;
            let mut s = duel(ZombieKind::Boxer);
            let from = vec2(0.0, -5.0);
            for tick in 0..ticks {
                let zombie = from + vec2(0.0, timing.travel * tick as f32 / ticks as f32);
                let w = s.world_mut();
                let p = &mut w.pieces[0];
                (p.parts, p.shape, p.pos, p.aim, p.yaw) = (parts, shape, zombie, 0.0, 0.0);
                (p.timer, p.timer2) = (from.x, from.y);
                p.mind = Mind::Strike { attack, t: tick as f32 * DT, total: timing.active };
                w.players[0].pos = zombie - vec2(0.0, back);
                s.step(&[]);
                if s.events().iter().any(|e| matches!(e, Event::Hurt { .. })) {
                    worst = worst.max(back);
                    break;
                }
            }
        }
        assert!(worst <= 0.21, "{attack:?} hurt somebody {worst} m behind it");
    }
}
