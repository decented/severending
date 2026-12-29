//! Blows that a partner is shown and the host had cut short: their own clock is ahead, and somebody may cut the attacker down in the last moment before
//! it strikes. Two bots play the real game, each on what its own phone shows.

use super::late::LINKS;
use super::net::*;
use crate::Carrier;
use sev_sim::bot::Bot;
use sev_sim::{Event, Place, RunConfig, Scenario};

const SECONDS: u32 = 90;

/// Games in each place over a link that loses nothing, where about one in 60 is cut short: with four, one version in three is over one in fifty by luck
/// alone, with so many hardly one in a hundred.
const STEADY: u64 = 192;

/// Blows on the host, blows shown to the partner, and those of them that the host had cut short.
#[derive(Default)]
struct Blows {
    host: usize,
    shown: usize,
    cut: usize,
    /// Pieces at most, and kB a second to the partner in the busiest ten seconds.
    pieces: usize,
    traffic: f64,
}

fn play(seed: u64, carrier: Carrier, weather: Weather, place: Place, all: &mut Blows) {
    script(|s| {
        *s = Script {
            no_knockdowns: true,
            ..Default::default()
        }
    });
    let config = RunConfig {
        seed,
        place,
        ..config(Scenario::Run)
    };
    let mut duo = Duo::new(seed, weather, carrier, config);
    let mut bots = [Bot::new(0, seed, 20), Bot::new(1, seed + 50, 20)];
    duo.play();
    let mut sent = duo.host.session.stats().bytes_out;
    for frame in 1..=SECONDS * 60 {
        for (phone, bot) in [&mut duo.host, &mut duo.guest].into_iter().zip(&mut bots) {
            let input = bot.input(phone.world());
            phone.thumb.hold = Some(input.mv);
            phone.thumb.tap = phone.thumb.tap.or(input.action);
        }
        duo.pass(1.0 / 60.0);
        all.pieces = all.pieces.max(duo.host.world().pieces.len());
        if frame % 600 == 0 {
            let now = duo.host.session.stats().bytes_out;
            all.traffic = all.traffic.max((now - sent) as f64 / 10_000.0);
            sent = now;
        }
    }
    // Nobody does anything more, and all that is on its way arrives.
    for phone in [&mut duo.host, &mut duo.guest] {
        (phone.thumb.hold, phone.thumb.idle) = (None, true);
    }
    duo.pass(1.0);
    let blows = |events: &[Event]| {
        let blow = |e: &&Event| matches!(e, Event::Strike { .. });
        events.iter().filter(blow).count()
    };
    all.host += blows(&duo.host.events);
    all.shown += blows(&duo.guest.events);
    let ahead = &duo.guest.session.guest_for_tests().replica.ahead;
    let mut cut: Vec<_> = Vec::new();
    for blow in &ahead.taken_back {
        let same = |p, a, t: f64| (p, a) == (blow.0, blow.1) && (t - blow.2).abs() < 4.0;
        let was_one = ahead.heard.iter().any(|h| same(h.0, h.1, h.2 as f64));
        if !was_one && !cut.iter().any(|c: &(_, _, f64)| same(c.0, c.1, c.2)) {
            cut.push(*blow);
        }
    }
    all.cut += cut.len();
}

fn play_all(seeds: std::ops::Range<u64>, link: (Carrier, Weather), place: Place) -> Blows {
    let games = |first: u64| {
        let mut all = Blows::default();
        for seed in seeds.clone().skip(first as usize).step_by(4) {
            play(seed, link.0, link.1, place, &mut all);
        }
        all
    };
    let games = &games;
    let each = std::thread::scope(|s| {
        let four = [0, 1, 2, 3].map(|first| s.spawn(move || games(first)));
        four.map(|t| t.join().expect("it was played"))
    });
    each.into_iter().fold(Blows::default(), |a, b| Blows {
        host: a.host + b.host,
        shown: a.shown + b.shown,
        cut: a.cut + b.cut,
        pieces: a.pieces.max(b.pieces),
        traffic: a.traffic.max(b.traffic),
    })
}

/// At most one in fifty of those shown, on good Wi-Fi and on Bluetooth. The others are told.
#[test]
fn few_blows_are_shown_that_the_host_had_cut_short() {
    let mut bad = Vec::new();
    let links = LINKS
        .into_iter()
        .chain([(Carrier::Bluetooth, POOR, "poor Bluetooth")]);
    for (carrier, weather, name) in links {
        let mut sum = Blows::default();
        for place in [Place::Fair, Place::Bath] {
            let mut games = seeds(1);
            if weather.loss == 0.0 {
                games.end = games.end.max(games.start + STEADY);
            }
            let all = play_all(games, (carrier, weather), place);
            println!(
                "{name}, {place:?}: {} blows on the host, {} shown, {} of them had been cut short; {} pieces at most, {:.1} kB/s in the busiest ten seconds",
                all.host, all.shown, all.cut, all.pieces, all.traffic
            );
            sum.host += all.host;
            sum.shown += all.shown;
            sum.cut += all.cut;
        }
        println!(
            "{name}: {} of {} shown had been cut short, one in {:.0}",
            sum.cut,
            sum.shown,
            sum.shown as f64 / sum.cut.max(1) as f64
        );
        assert!(sum.shown > 50, "{name}: only {}", sum.shown);
        if weather.loss == 0.0 && sum.cut * 50 > sum.shown {
            bad.push(format!("{name}: {} of {}", sum.cut, sum.shown));
        }
    }
    assert!(bad.is_empty(), "more than one in fifty: {bad:?}");
}
