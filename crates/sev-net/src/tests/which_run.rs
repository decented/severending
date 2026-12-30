//! Whose settings stand beside a result, for a phone that was away while one run ended and another was played.

use super::net::*;
use crate::snapshot::{encode_since, InputReport, Shelf};
use crate::wire::{control, snapshot_message, SeatInfo, Stage, ToGuest};
use crate::{Carrier, Phase};
use sev_sim::{Place, RunConfig, Scenario, Score, Sim};

/// What the host says to a phone that comes back to it: what it has chosen, a world, and that the run is over.
fn comes_back(duo: &mut Duo, chosen: RunConfig, run: u8, score: Score, stage: Stage) {
    told_the_world(duo, chosen, run, score);
    told_the_stage(duo, score, stage);
}

fn told_the_world(duo: &mut Duo, chosen: RunConfig, run: u8, score: Score) {
    let seats = duo.guest.session.view().seats.clone();
    let seats = seats.into_iter().map(|s| SeatInfo {
        guest: s.guest,
        ready: true,
        again: false,
        connected: true,
        gone: false,
    });
    let room = control(&ToGuest::Room {
        seats: seats.collect(),
        you: 1,
        config: chosen,
    });
    let mut world = Sim::new(RunConfig {
        players: 2,
        ..chosen
    })
    .world()
    .clone();
    (world.tick, world.score) = (score.ticks, score);
    let mut shelf = Shelf::default();
    shelf.put(&world, run);
    let parts = encode_since(&shelf, &world, None, InputReport::default(), 60_000);
    let host = duo.host.session.host_mut_for_tests();
    host.says_for_tests(&room);
    for (i, part) in parts.iter().enumerate() {
        host.says_for_tests(&snapshot_message(i == 0, part));
    }
}

fn told_the_stage(duo: &mut Duo, score: Score, stage: Stage) {
    let host = duo.host.session.host_mut_for_tests();
    host.says_for_tests(&control(&ToGuest::Stage {
        stage,
        epoch: 9,
        tick: score.ticks,
        agreed: score,
    }));
}

/// A phone in the middle of a night, and the settings of that night.
fn in_a_night(seed: u64) -> (Duo, RunConfig) {
    script(|s| (s.no_knockdowns, s.harmless) = (true, true));
    let night = RunConfig {
        seed,
        ..config(Scenario::Night)
    };
    let mut duo = Duo::new(seed, CALM, Carrier::Wifi, night);
    duo.play();
    duo.pass(1.0);
    let night = duo.guest.session.view().config;
    assert_eq!(night, duo.host.session.view().config);
    (duo, night)
}

const ENDS: [(Stage, Phase); 2] = [
    (Stage::Results, Phase::Results),
    (Stage::Interrupted, Phase::Interrupted),
];

/// It hears of the next run only when that is over: the result stands beside the settings of that run and not beside those of the night it was in, in the
/// same place and in another. What the host chooses after that changes nothing about it.
#[test]
fn the_result_of_a_run_that_was_missed_has_its_own_settings() {
    let score = Score {
        ticks: 1907,
        passages: 0,
    };
    let mut wrong = Vec::new();
    for (k, place) in [Place::Fair, Place::Bath].into_iter().enumerate() {
        for (stage, phase) in ENDS {
            let (mut duo, night) = in_a_night(9800 + k as u64);
            let next = RunConfig {
                scenario: Scenario::Run,
                seed: 77,
                place,
                ..night
            };
            comes_back(&mut duo, next, 2, score, stage);
            // In no picture on the way there either, and it is never shown as playing in the run it missed.
            let mixed = |d: &Duo| {
                let v = d.guest.session.view();
                v.phase == phase && v.config != next
                    || v.phase == Phase::Playing && v.config == next
            };
            let was_mixed = duo.pass_until(1.5, mixed);
            if was_mixed {
                let v = duo.guest.session.view();
                println!(
                    "{place:?} {phase:?}: mixed, {:?} by {:?} {}",
                    v.phase, v.config.scenario, v.config.seed
                );
                wrong.push((place, phase, v.config.scenario, v.config.seed));
                continue;
            }
            let v = duo.guest.session.view();
            assert_eq!((v.phase, v.world.score), (phase, score));
            println!(
                "{place:?} {phase:?}: {:?} {:?}",
                v.config.scenario, v.world.place
            );
            if v.config != next || v.world.place != place {
                wrong.push((place, phase, v.config.scenario, v.config.seed));
                continue;
            }
            let after = RunConfig { seed: 78, ..night };
            let seats = duo.guest.session.view().seats.len();
            comes_back(&mut duo, after, 2, score, stage);
            duo.pass(0.5);
            let v = duo.guest.session.view();
            assert_eq!((v.phase, v.config, v.seats.len()), (phase, next, seats));
        }
    }
    assert!(wrong.is_empty(), "{wrong:?}");
}

/// Back in the run it was in, which is over by now, with the host's choice for the next one already made: it stays that run, with its own settings.
#[test]
fn the_result_of_the_same_run_keeps_its_settings_whatever_is_chosen_next() {
    let score = Score {
        ticks: 18_000,
        passages: 2,
    };
    for (stage, phase) in ENDS {
        let (mut duo, night) = in_a_night(9810);
        let next = RunConfig {
            scenario: Scenario::Run,
            seed: 77,
            place: Place::Bath,
            ..night
        };
        comes_back(&mut duo, next, 1, score, stage);
        duo.pass(0.5);
        let v = duo.guest.session.view();
        assert_eq!((v.phase, v.world.score), (phase, score));
        assert_eq!((v.config, v.world.place), (night, night.place));
    }
}

/// If the host has chosen once more before it is back, the settings of the run it missed are not told any more. Then it has the newest, and still not those
/// of the night it was in.
#[test]
fn the_result_of_a_run_that_was_missed_never_has_the_settings_of_the_one_before() {
    let score = Score {
        ticks: 1907,
        passages: 0,
    };
    let (mut duo, night) = in_a_night(9820);
    let newest = RunConfig { seed: 79, ..night };
    comes_back(&mut duo, newest, 3, score, Stage::Results);
    duo.pass(0.5);
    let v = duo.guest.session.view();
    assert_eq!((v.phase, v.world.score), (Phase::Results, score));
    assert_eq!(v.config, newest);
}

/// The word of how far the other run is may come later than its world, as each is sent until it is confirmed. As long as only the world is there, this phone is
/// still where it was, by its settings as well: it must not look as if it were in a run that it is only about to hear of.
#[test]
fn between_the_world_and_the_word_it_is_still_the_run_before() {
    let score = Score {
        ticks: 1907,
        passages: 0,
    };
    for (stage, phase) in ENDS {
        let (mut duo, night) = in_a_night(9830);
        let next = RunConfig {
            scenario: Scenario::Run,
            seed: 77,
            place: Place::Bath,
            ..night
        };
        told_the_world(&mut duo, next, 2, score);
        let moved = duo.pass_until(0.3, |d| d.guest.session.view().config != night);
        let v = duo.guest.session.view();
        assert!(!moved, "{:?} {:?}", v.phase, v.config);
        assert_eq!(v.phase, Phase::Playing);
        told_the_stage(&mut duo, score, stage);
        let early = duo.pass_until(1.5, |d| {
            let v = d.guest.session.view();
            v.phase == Phase::Playing && v.config == next
        });
        let v = duo.guest.session.view();
        assert!(!early, "it looks as if it played there");
        assert_eq!((v.phase, v.config, v.world.score), (phase, next, score));
    }
}
