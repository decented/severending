mod common;
use common::*;
use glam::Vec2;
use sev_sim::*;
use std::time::Instant;

/// How often somebody was rescued in the scene, how long a step took on average in ms, and what is wrong with it.
fn play(seed: u64, swings: bool) -> (usize, f64, Vec<String>) {
    let mut s = sim(2, Scenario::Stress, seed);
    assert_eq!(s.world().pieces.len(), 60);
    assert_eq!(s.world().pieces.iter().filter(|p| p.shape == Shape::Whole).count(), 20);
    assert!(s.world().offer.is_some());
    check_world(&s);
    let ticks = 3600u32;
    let start = Instant::now();
    let mut rescued = 0;
    for t in 0..ticks {
        let spin = PlayerInput { action: Some(Action::Spin { clockwise: t % 2 == 0 }), action_num: t / 64 + 1, ..Default::default() };
        // With nobody at the first one's controls and far off, nobody comes to help.
        if !swings {
            s.world_mut().players[0].pos = Vec2::new(-12.0, -8.0);
        }
        s.step(&[spin, spin]);
        rescued += s.events().iter().filter(|e| matches!(e, Event::Rescued { .. })).count();
    }
    let mean = start.elapsed().as_secs_f64() * 1000.0 / ticks as f64;
    check_world(&s);
    println!("stress {seed}: mean step {mean:.4} ms, {} pieces, {rescued} rescued", s.world().pieces.len());
    let wrong = s.world().over.map(|end| format!("seed {seed} is over: {end:?}"));
    (rescued, mean, wrong.into_iter().collect())
}

/// Whoever helps may be struck as they do, and be carried off by it: whether one scene has a rescue is chance. Most have.
#[test]
fn the_stress_scene_is_cheap() {
    let all: Vec<_> = (0..12).map(|seed| play(seed, true)).collect();
    // All of it is asked, so that none hides behind another.
    let mut red: Vec<String> = all.iter().flat_map(|a| a.2.clone()).collect();
    let with = all.iter().filter(|a| a.0 > 0).count();
    if with < 7 {
        red.push(format!("somebody was rescued in only {with} of 12"));
    }
    let slowest = all.iter().map(|a| a.1).fold(0.0, f64::max);
    if !cfg!(debug_assertions) && slowest >= 1.0 {
        red.push(format!("{slowest} ms"));
    }
    assert!(red.is_empty(), "{red:#?}");
    // And with the helper kept away nobody is, or this would tell nothing.
    assert_eq!((0..3).map(|seed| play(seed, false).0).sum::<usize>(), 0);
}
