//! Nights from the first zombie to their end, in every place and with every number of players: played well they can be won, with nobody at the
//! controls they are lost, and either way they end as they should.

mod common;
use common::*;
use sev_sim::bot::Bot;
use sev_sim::*;

/// Plays one to its end, by capable players or by nobody.
fn night(place: Place, players: u8, seed: u64, played: bool) -> Sim {
    let mut s = sim_in(place, players, Scenario::Night, seed);
    let mut bots: Vec<Bot> = (0..players as usize).map(|k| Bot::new(k, seed * 7 + k as u64, 20)).collect();
    let who = format!("{place:?}, {players} samurai, seed {seed}, played {played}");
    let mut quiet = 0;
    while s.world().over.is_none() {
        let before: Vec<_> = s.world().pieces.iter().map(|p| (p.id, p.pos, p.shape)).collect();
        let inputs: Vec<PlayerInput> = if played { bots.iter_mut().map(|b| b.input(s.world())).collect() } else { Vec::new() };
        s.step(&inputs);
        let (w, most) = (s.world(), MOST[players as usize - 1]);
        assert!(w.tick <= 300 * TICK_HZ, "{who}: it goes on after dawn");
        assert!(up(&s) <= most.0 && heads(&s) <= most.1, "{who}, tick {}: {} up, {} in all", w.tick, up(&s), heads(&s));
        if w.tick.is_multiple_of(TICK_HZ) {
            check_world(&s);
        }
        let moved = |p: &Piece| before.iter().any(|b| b.0 == p.id && b.1 != p.pos) || !before.iter().any(|b| b.0 == p.id);
        quiet = if w.pieces.iter().any(moved) { 0 } else { quiet + 1 };
        assert!(quiet < 5 * TICK_HZ, "{who}, tick {}: nothing has moved for five seconds", w.tick);
    }
    let w = s.world();
    match w.over {
        Some(End::Bell) => assert!(w.score.ticks == 300 * TICK_HZ && w.players.iter().any(standing), "{who}: {:?}", w.score),
        _ => assert!(w.score.ticks < 300 * TICK_HZ && !w.players.iter().any(standing), "{who}: {:?}", w.score),
    }
    // Nothing goes on after it.
    let (end, score) = (w.over, w.score);
    run(&mut s, 2 * TICK_HZ);
    assert!(s.world().over == end && s.world().score == score, "{who}");
    s
}

#[test]
fn a_night_can_be_won_and_lost_everywhere_by_any_number() {
    for place in [Place::Fair, Place::Bath, Place::Train, Place::Snow] {
        for players in 1..=4u8 {
            let won = (0..6).filter(|&seed| night(place, players, seed, true).world().over == Some(End::Bell)).count();
            let secs: Vec<u32> = (0..3)
                .map(|seed| {
                    let s = night(place, players, seed, false);
                    assert_ne!(s.world().over, Some(End::Bell), "{place:?}, {players} samurai: won with nobody playing");
                    s.world().score.seconds()
                })
                .collect();
            println!("{place:?}, {players} samurai: won {won} of 6 played; with nobody playing over after {secs:?} s");
            assert!(won > 0, "{place:?}, {players} samurai: none of six lasted until dawn");
        }
    }
}
