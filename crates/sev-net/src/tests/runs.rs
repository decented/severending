//! Playing: agreement, prediction, traffic.

use super::net::*;
use crate::blend::turn;
use crate::link::MAX_PACKET;
use crate::{Carrier, Phase};
use glam::Vec2;
use sev_sim::cut::radius_of;
use sev_sim::tune::SAMURAI_RADIUS;
use sev_sim::{
    Action, AttackKind, Event, Mind, RunConfig, Scenario, Shape, Sim, Stance, Swing, Way, World,
    ZombieKind,
};
use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet};

/// Every zombie of the run is on screen with as much of it as the host has, however it has been cut up.
pub fn whole_zombies(world: &World) {
    let odd = odd_zombies(world);
    assert!(odd.is_empty(), "at tick {}: {odd:?}", world.tick);
}

pub fn pieces(world: &World) -> Vec<(u32, u32, String, u16)> {
    let mut all: Vec<_> = world
        .pieces
        .iter()
        .map(|p| {
            (
                p.id,
                p.origin,
                format!("{:?} {:?}", p.kind, p.shape),
                p.parts.0,
            )
        })
        .collect();
    all.sort();
    all
}

fn is_mine(event: &Event) -> bool {
    matches!(
        event,
        Event::SwingStart { player: 1, .. } | Event::Jump { player: 1 } | Event::Roll { player: 1 }
    )
}

/// Its own samurai's bumps a phone tells by its own reckoning, as they are drawn, and never by the host's: `bumps.rs` counts those.
pub fn is_own_bump(event: &Event, me: u8) -> bool {
    matches!(event, Event::Bumped { player, .. } if *player == me)
}

/// Every event of the host's has come to this phone once, and none besides, but for the blows it saw fall on its own clock just before the host's
/// word that they had been cut short. One that the host had all the same must not be there twice.
pub fn agree_on_events(host: Vec<String>, phone: Vec<String>, taken_back: &[Event]) {
    let mut more = phone;
    for event in &host {
        let same = more.iter().position(|e| e == event);
        let kind = event.split([' ', '{']).next().unwrap_or_default();
        let alike = || {
            more.iter()
                .filter(|e| e.starts_with(kind))
                .collect::<Vec<_>>()
        };
        more.remove(same.unwrap_or_else(|| panic!("never came: {event}, of {:?}", alike())));
    }
    let blows = |all: &[String]| all.iter().filter(|e| e.starts_with("Strike")).count();
    let (blows, drawn) = (blows(&host), more.len());
    let mut cut: Vec<String> = taken_back.iter().map(|e| format!("{e:?}")).collect();
    for event in more {
        assert!(!host.contains(&event), "there twice: {event}");
        let same = cut.iter().position(|e| *e == event);
        cut.remove(same.unwrap_or_else(|| panic!("the host knows nothing of {event}")));
    }
    // The bots cut down whoever is about to strike. Over a bad link a fifth of a second lies between the two, a quarter of a wind-up.
    assert!(drawn * 4 < blows, "{drawn} of {blows}");
}

/// The same for everything that this phone has heard and that is to be compared. A zombie that was cut short may have struck in earnest before or
/// after: by the ticks of the two it is told which is which. Returns how many blows were drawn that the host had cut short, and how many it had.
pub fn agree_with(host: &[Event], phone: &Phone, keep: impl Fn(&Event) -> bool) -> (usize, usize) {
    let ahead = &phone.session.guest_for_tests().replica.ahead;
    let mut seen = phone.events.clone();
    let (mut cut, mut had): (Vec<_>, Vec<_>) = Default::default();
    for &(piece, attack, at) in &ahead.taken_back {
        let same = |p, a, t: f64| (p, a) == (piece, attack) && (t - at).abs() < 4.0;
        let event = Event::Strike { piece, attack };
        if ahead.heard.iter().any(|h| same(h.0, h.1, h.2 as f64)) {
            had.push(event);
        } else if !cut.iter().any(|c: &(_, _, f64)| same(c.0, c.1, c.2)) {
            cut.push((piece, attack, at));
            let given = seen.iter().position(|e| *e == event);
            seen.remove(given.expect("what was taken back had been given"));
        }
    }
    // Where a slam lands the phone has from the circle on the floor, which is told in finer steps than the event: the same place to the centimetre.
    for e in &mut seen {
        let Event::Slammed { piece, pos } = *e else {
            continue;
        };
        let same = |h: &&Event| matches!(h, Event::Slammed { piece: p, pos: at } if *p == piece && at.distance(pos) < 0.015);
        if let Some(told) = host.iter().find(same) {
            *e = *told;
        }
    }
    let strikes = |e: &&Event| matches!(e, Event::Strike { .. });
    let (blows, cut) = (host.iter().filter(strikes).count(), cut.len());
    println!("{blows} blows, and {cut} more were drawn that the host had cut short; {} taken back that it had", had.len());
    agree_on_events(sorted(host, &keep), sorted(&seen, &keep), &had);
    (cut, blows)
}

/// The bots cut down whoever is about to strike. Over a bad link a fifth of a second lies between the two, a quarter of a wind-up.
pub fn few_are_cut_short(games: impl IntoIterator<Item = (usize, usize)>) {
    let (cut, blows) = games
        .into_iter()
        .fold((0, 0), |a, b| (a.0 + b.0, a.1 + b.1));
    println!("{cut} of {blows} blows drawn that the host had cut short");
    assert!(cut * 4 < blows, "{cut} of {blows}");
}

pub fn sorted(events: &[Event], keep: impl Fn(&Event) -> bool) -> Vec<String> {
    let mut all: Vec<String> = events
        .iter()
        .filter(|e| keep(e))
        .map(|e| format!("{e:?}"))
        .collect();
    all.sort();
    all
}

/// A minute of random play in bad weather, then compare everything.
fn a_long_minute(carrier: Carrier, seed: u64, host_frame: f64) -> (usize, usize) {
    script(|s| {
        *s = Script {
            no_knockdowns: true,
            keeps_zombies: true,
            // Not in the very moment in which a blow has been drawn and the host's last word on it is still under way.
            end_at: Some(3630),
            ..Default::default()
        }
    });
    let mut duo = Duo::new(
        seed,
        ROUGH,
        carrier,
        RunConfig {
            seed,
            ..config(Scenario::Run)
        },
    );
    duo.host.frame = host_frame;
    duo.check = whole_zombies;
    duo.play();
    // Whatever is tapped more than a second before the end has every chance of being used.
    assert!(duo.pass_until(75.0, |d| d.host.world().tick >= 3570));
    let in_time = [duo.host.thumb.taps, duo.guest.thumb.taps];
    assert!(
        duo.pass_until(75.0, |d| d.both(|p| *p == Phase::Results)),
        "{:?} {:?}",
        duo.host.phase(),
        duo.guest.phase()
    );
    duo.pass(1.0);

    let (host, guest) = (duo.host.world().clone(), duo.guest.world().clone());
    assert!(
        host.pieces.len() > 12,
        "only {} pieces: not much of a test",
        host.pieces.len()
    );
    assert_eq!(pieces(&host), pieces(&guest));
    assert_eq!(
        (host.tick, host.score, host.over),
        (guest.tick, guest.score, guest.over)
    );
    assert!(host.over.is_some());
    for (a, b) in host.players.iter().zip(&guest.players) {
        assert!(a.pos.distance(b.pos) < 0.01, "{} {}", a.pos, b.pos);
        assert_eq!(
            (a.balance, a.last_action_num),
            (b.balance, b.last_action_num)
        );
    }

    // Every action, once, in order.
    for player in 0..2u8 {
        let used: Vec<u32> = script(|s| {
            s.actions
                .iter()
                .filter(|a| a.1 == player)
                .map(|a| a.2)
                .collect()
        });
        assert!(
            used.windows(2).all(|w| w[1] == w[0] + 1),
            "player {player}: {used:?}"
        );
        let taps = if player == 0 {
            duo.host.thumb.taps
        } else {
            duo.guest.thumb.taps
        } as usize;
        assert!(
            used.first() == Some(&1) && used.len() <= taps,
            "{} of {taps}",
            used.len()
        );
        assert!(
            used.len() >= in_time[player as usize] as usize,
            "{} of {in_time:?}",
            used.len()
        );
    }

    // Every event of the host's reaches the guest once. Its own moves it has already seen, as predicted.
    let others = |e: &Event| !is_mine(e) && !is_own_bump(e, 1);
    let cut_short = agree_with(&duo.host.events, &duo.guest, others);
    let (true_moves, shown_moves) = (
        sorted(&duo.host.events, is_mine).len(),
        sorted(&duo.guest.events, is_mine).len(),
    );
    // A move made in the moment before the guest learns that it has been hit shows there and never happens here.
    assert!(
        true_moves.abs_diff(shown_moves) <= 3 + true_moves / 6,
        "{true_moves} moves, {shown_moves} shown"
    );

    let drift = duo.guest.session.drift().unwrap();
    let mean = drift.sum / drift.checks as f32;
    println!(
        "{carrier:?}, host at {:.0} fps: {} pieces, {true_moves} own moves; prediction off by {:.1} mm on average, {:.2} m at worst, {} checks",
        1.0 / host_frame,
        host.pieces.len(),
        mean * 1000.0,
        drift.worst,
        drift.checks
    );
    assert!(mean < 0.05, "{mean}");
    for phone in [&duo.host, &duo.guest] {
        let rtt = phone.session.view().rtt_ms.unwrap();
        assert!((130..200).contains(&rtt), "{rtt}");
    }
    cut_short
}

#[test]
fn both_phones_agree_after_a_rough_minute_on_wifi() {
    seeds(1000)
        .for_each(|seed| few_are_cut_short([a_long_minute(Carrier::Wifi, seed, 1.0 / 60.0)]));
}

/// In one game a dozen blows fall, and four of them cut short is bad luck: so many games are asked together.
#[test]
fn both_phones_agree_after_a_rough_minute_on_bluetooth() {
    let mut games = seeds(2000);
    games.end = games.end.max(games.start + 24);
    few_are_cut_short(games.map(|seed| a_long_minute(Carrier::Bluetooth, seed, 1.0 / 60.0)));
}

#[test]
fn a_slow_host_and_a_fast_guest_agree_too() {
    seeds(3000)
        .for_each(|seed| few_are_cut_short([a_long_minute(Carrier::Wifi, seed, 1.0 / 30.0)]));
}

/// With nothing around to hit the samurai, prediction should only be wrong when the network is late.
#[test]
fn prediction_is_exact_when_nothing_interferes_and_settles_when_idle() {
    script(|s| s.harmless = true);
    let mut duo = Duo::new(40, ROUGH, Carrier::Wifi, config(Scenario::Quiet));
    duo.play();
    duo.pass(3.0);
    let start = duo.guest.session.drift().unwrap();
    let (mut walked, mut last) = (0.0, duo.guest.world().players[1].pos);
    for _ in 0..300 {
        duo.pass(0.1);
        let pos = duo.guest.world().players[1].pos;
        walked += pos.distance(last);
        last = pos;
    }
    assert!(
        walked > 60.0 && duo.guest.thumb.taps > 20,
        "a guest that hardly moves proves nothing: {walked} m"
    );
    let end = duo.guest.session.drift().unwrap();
    let mean = (end.sum - start.sum) / (end.checks - start.checks) as f32;
    println!(
        "quiet arena: prediction off by {:.2} mm on average, {:.2} m at worst, over {walked:.0} m",
        mean * 1000.0,
        end.worst
    );
    assert!(mean < 0.005 && end.worst < 0.5, "{end:?}");

    duo.guest.thumb.idle = true;
    duo.host.thumb.idle = true;
    duo.pass(3.0);
    let (host, guest) = (
        duo.host.world().players[1].clone(),
        duo.guest.world().players[1].clone(),
    );
    assert!(duo.guest.session.drift().unwrap().last < 1e-4);
    assert!(
        host.pos.distance(guest.pos) < 1e-3,
        "{} {}",
        host.pos,
        guest.pos
    );
    // Nothing got in the way, so every move shown is a move made, once each.
    assert_eq!(
        sorted(&duo.host.events, is_mine).len(),
        sorted(&duo.guest.events, is_mine).len()
    );
}

/// Slash once with an attacker behind. Gives what the guest saw of its own slash, frame by frame, and where the host aimed it.
fn slash_with_an_attacker_behind(latency: f64, seed: u64) -> (Vec<(f32, f32, f32)>, f32) {
    script(|s| {
        *s = Script {
            no_knockdowns: true,
            attacker_at: Some(-1.0),
            ..Default::default()
        }
    });
    let mut duo = Duo::new(
        seed,
        Weather { latency, ..CALM },
        Carrier::Wifi,
        config(Scenario::Quiet),
    );
    (duo.host.thumb.idle, duo.guest.thumb.idle) = (true, true);
    duo.play();
    duo.pass(3.0);
    duo.guest.events.clear();
    duo.host.events.clear();
    duo.guest.thumb.tap = Some(Action::Slash(Swing::Left));
    let mut seen = Vec::new();
    let mut turned: f32 = 0.0;
    let mut yaw = duo.guest.world().players[1].yaw;
    for _ in 0..90 {
        duo.pass(1.0 / 60.0);
        let me = &duo.guest.world().players[1];
        turned = turned.max(turn(yaw, me.yaw).abs());
        yaw = me.yaw;
        if let Stance::Slash { t, centre, .. } = me.stance {
            seen.push((t, centre, me.yaw));
        }
    }
    let starts = |events: &[Event]| -> Vec<f32> {
        let mine = |e: &Event| {
            if let Event::SwingStart {
                player: 1, centre, ..
            } = e
            {
                Some(*centre)
            } else {
                None
            }
        };
        events.iter().filter_map(mine).collect()
    };
    assert_eq!(starts(&duo.guest.events).len(), 1, "one slash, shown once");
    assert!(
        seen.windows(2).all(|w| w[1].0 >= w[0].0) && seen.len() > 20,
        "it runs through once, never back: {seen:?}"
    );
    assert!(turned < 0.6, "the body turned {turned} in one frame");
    (seen, starts(&duo.host.events)[0])
}

#[test]
fn a_slash_the_host_aims_elsewhere_turns_there_if_there_is_time() {
    let mut red = Red::default();
    for seed in seeds(90) {
        let (seen, aimed) = slash_with_an_attacker_behind(0.003, seed);
        let first = seen[0].1;
        assert!(
            turn(first, aimed).abs() > 1.5,
            "aim assist did turn it: {first} {aimed}"
        );
        let last = seen.last().unwrap();
        red.ask(
            turn(last.1, aimed).abs() < 0.01,
            format!(
                "seed {seed}: ends at {} and not at {aimed}, where the host aimed it",
                last.1
            ),
        );
        let between: Vec<f32> = seen
            .iter()
            .filter(|s| turn(s.1, first).abs() > 0.01 && turn(s.1, aimed).abs() > 0.01)
            .map(|s| s.0)
            .collect();
        red.ask(
            (2..=5).contains(&between.len()),
            format!("seed {seed}: about 60 ms on the way, not a snap: {between:?}"),
        );
    }
    for latency in [0.005, 0.01, 0.02, 0.03] {
        let runs = (100..120).map(|seed| slash_with_an_attacker_behind(latency, seed));
        let turned = runs
            .filter(|(seen, aimed)| turn(seen.last().unwrap().1, *aimed).abs() < 0.01)
            .count();
        println!(
            "aim assist, {:.0} ms each way: {turned} of 20 slashes heard of it in time to turn",
            latency * 1000.0
        );
    }
    for seed in seeds(95) {
        let (seen, aimed) = slash_with_an_attacker_behind(0.08, seed);
        assert!(turn(seen[0].1, aimed).abs() > 1.5);
        red.ask(
            seen.iter().all(|s| turn(s.1, seen[0].1).abs() < 0.01),
            format!("seed {seed}: too late to turn, but not finished as drawn, {seen:?}"),
        );
    }
    red.tell();
}

/// What the player sees never jumps, even though the truth under it does.
#[test]
fn the_guests_samurai_and_everything_else_move_smoothly() {
    script(|s| s.no_knockdowns = true);
    let mut duo = Duo::new(50, ROUGH, Carrier::Wifi, config(Scenario::Run));
    duo.play();
    duo.pass(4.0);
    let mut last: Option<World> = None;
    let mut jumps = 0;
    for _ in 0..1800 {
        duo.pass(1.0 / 60.0);
        let world = duo.guest.world().clone();
        if let Some(last) = &last {
            for (a, b) in last.players.iter().zip(&world.players) {
                // Running is 0.10 m a frame, a roll 0.13; hidden corrections may add some.
                jumps += (a.pos.distance(b.pos) > 0.45) as u32;
            }
            for b in &world.pieces {
                if let Some(a) = last.pieces.iter().find(|a| a.id == b.id) {
                    jumps += (a.pos.distance(b.pos) > 0.6) as u32;
                }
            }
            assert!(world.tick >= last.tick && world.score.ticks >= last.score.ticks);
        }
        last = Some(world);
    }
    assert!(jumps <= 2, "{jumps} jumps");
}

/// An arena with this many pieces, and both players flailing.
fn stress(carrier: Carrier, weather: Weather, fill_to: usize) -> (f64, f64) {
    script(|s| (s.no_knockdowns, s.fill_to) = (true, fill_to));
    let mut duo = Duo::new(60, weather, carrier, config(Scenario::Stress));
    duo.play();
    assert!(duo.host.world().pieces.len() >= fill_to);
    duo.pass(2.0);
    let (host, guest) = (duo.host.session.stats(), duo.guest.session.stats());
    duo.pass(20.0);
    as_many_as_the_host(duo.guest.world());
    let rate = |now: u64, then: u64| (now - then) as f64 / 20.0 / 1000.0;
    let down = duo.host.session.stats();
    let up = duo.guest.session.stats();
    let out = (
        rate(down.bytes_out, host.bytes_out),
        rate(up.bytes_out, guest.bytes_out),
    );
    println!(
        "{carrier:?}, {} pieces: host sends {:.1} kB/s in {:.0} packets/s, guest {:.1} kB/s in {:.0} packets/s, largest packet {}",
        duo.host.world().pieces.len(),
        out.0,
        (down.packets_out - host.packets_out) as f64 / 20.0,
        out.1,
        (up.packets_out - guest.packets_out) as f64 / 20.0,
        duo.wire.net().largest
    );
    assert!(duo.wire.net().largest <= MAX_PACKET);
    out
}

/// As many pieces as there are for long, and then more of them, for as long as this takes: the same limits hold. (The most that the rules
/// ever allow are 180: `bytes.rs` asks for those.)
#[test]
fn a_full_arena_fits_the_air() {
    let mut red = Red::default();
    for pieces in [96, 112] {
        for weather in [CALM, ROUGH] {
            let wifi = stress(Carrier::Wifi, weather, pieces);
            let bluetooth = stress(Carrier::Bluetooth, weather, pieces);
            red.ask(
                wifi.0 < 45.0 && bluetooth.0 < 25.0 && wifi.1 < 5.0,
                format!("{pieces} pieces: {wifi:?} {bluetooth:?}"),
            );
        }
    }
    red.tell();
}

fn narrow(rate: f64) -> Duo {
    script(|s| (s.no_knockdowns, s.fill_to) = (true, 96));
    let weather = Weather {
        latency: 0.03,
        rate,
        ..CALM
    };
    let mut duo = Duo::new(61, weather, Carrier::Bluetooth, config(Scenario::Stress));
    duo.play();
    duo
}

/// A radio that carries less than a full arena asks for, and then nothing at all for a second. Android goes on taking packets the whole time, so
/// only our own restraint keeps the partner from seeing the past. The last one needs 0.7 s for a single snapshot: play
/// is poor there, but the delay must not grow.
/// `SEV_NET_SECONDS=600` looks for slow growth.
#[test]
fn a_narrow_radio_never_falls_far_behind() {
    let mut red = Red::default();
    for (rate, most_ms, most_ticks) in [
        (30_000.0, 200, 20),
        (18_000.0, 250, 24),
        (10_000.0, 300, 30),
        (2_000.0, 1500, 180),
    ] {
        let mut duo = narrow(rate);
        let mut worst = (0, 0);
        let seconds = std::env::var("SEV_NET_SECONDS").map_or(60, |s| s.parse().unwrap());
        for second in 0..seconds {
            if second == 6 {
                let mut net = duo.wire.net();
                net.stuck_until = net.now + 1.0;
            }
            duo.pass(1.0);
            assert!(duo.both(|p| *p == Phase::Playing), "at {rate} B/s");
            if (3..6).contains(&second) || second >= 9 {
                let rtt = [&duo.host, &duo.guest].map(|p| p.session.view().rtt_ms.unwrap());
                let lag = duo.host.world().tick as i64 - duo.guest.world().tick as i64;
                worst = (worst.0.max(rtt[0]).max(rtt[1]), worst.1.max(lag));
            }
        }
        println!(
            "{rate} B/s: round trip at most {} ms, {} ticks behind",
            worst.0, worst.1
        );
        red.ask(
            worst.0 <= most_ms && worst.1 <= most_ticks,
            format!("at {rate} B/s: {worst:?}"),
        );
    }
    red.tell();
}

/// Where the way is too narrow for all of them at once the pieces take turns: nobody waits for ever, and nobody new is left out.
#[test]
fn on_the_narrowest_radio_every_piece_has_its_turn() {
    let mut duo = narrow(2_000.0);
    duo.pass(10.0);
    let mut since: BTreeMap<u32, u32> = BTreeMap::new();
    let (mut oldest, mut unknown) = (0, 0);
    for _ in 0..40 {
        duo.pass(0.5);
        let host = duo.host.world();
        let here: BTreeSet<u32> = host.pieces.iter().map(|p| p.id).collect();
        since.retain(|id, _| here.contains(id));
        let tracks = &duo.guest.session.guest_for_tests().replica.tracks;
        for id in here {
            let from = *since.entry(id).or_insert(host.tick);
            match tracks.get(&id).and_then(|t| t.last.as_ref()) {
                Some((tick, _)) => oldest = oldest.max(host.tick - tick),
                None => unknown = unknown.max(host.tick - from),
            }
        }
    }
    println!("the oldest word of a piece is {oldest} ticks old, one is unknown for {unknown} ticks at the most");
    assert!(oldest < 300 && unknown < 300, "{oldest}, {unknown}");
}

/// Holding the big snapshots back must not hold up the guest's thumb.
#[test]
fn a_press_is_prompt_on_a_narrow_radio() {
    let mut red = Red::default();
    for rate in [18_000.0, 10_000.0] {
        let mut duo = narrow(rate);
        duo.guest.thumb.idle = true;
        duo.pass(2.0);
        let used = || script(|s| s.actions.iter().filter(|a| a.1 == 1).count());
        let mut worst = 0.0f64;
        for i in 0..80 {
            duo.pass(0.6 + (i % 7) as f64 * 0.031);
            let (before, pressed) = (used(), duo.wire.net().now);
            duo.guest.thumb.tap = Some(Action::Jump);
            assert!(
                duo.pass_until(1.0, |_| used() > before),
                "press {i} is lost"
            );
            worst = worst.max(duo.wire.net().now - pressed);
        }
        println!("{rate} B/s: a press takes at most {:.0} ms", worst * 1000.0);
        red.ask(worst < 0.16, format!("at {rate} B/s: {worst} s"));
    }
    red.tell();
}

/// Restraint is for links that need it: one with room to spare carries every snapshot, and one that is nearly enough is not left half empty.
#[test]
fn a_radio_is_used_for_what_it_can_carry() {
    let mut red = Red::default();
    for (rate, least) in [(90_000.0, 11.0), (12_000.0, 9.5), (8_000.0, 6.5)] {
        let weather = Weather {
            latency: 0.03,
            rate,
            ..CALM
        };
        let (down, _) = stress(Carrier::Bluetooth, weather, 96);
        red.ask(down > least, format!("only {down} kB/s of {rate} B/s"));
    }
    red.tell();
}

/// A quarter of a second without a frame on one phone does not leave the other one lagging.
#[test]
fn stalls_are_caught_up() {
    let mut red = Red::default();
    script(|s| s.harmless = true);
    let mut duo = Duo::new(70, CALM, Carrier::Wifi, config(Scenario::Quiet));
    duo.play();
    duo.pass(2.0);
    for guest_stalls in [true, false] {
        for _ in 0..3 {
            let phone = if guest_stalls {
                &mut duo.guest
            } else {
                &mut duo.host
            };
            let frame = std::mem::replace(&mut phone.frame, 0.7);
            duo.pass(1.0);
            let phone = if guest_stalls {
                &mut duo.guest
            } else {
                &mut duo.host
            };
            phone.frame = frame;
            duo.pass(2.0);
            // Back to a moment behind the host: no lasting lag, and not living off guesses either.
            let lag = duo.host.world().tick as i64 - duo.guest.world().tick as i64;
            red.ask(
                (2..=14).contains(&lag),
                format!("guest stalls: {guest_stalls}; the guest is {lag} ticks behind"),
            );
        }
        assert!(duo.both(|p| *p == Phase::Playing));
        let drift = duo.guest.session.drift().unwrap();
        red.ask(drift.last < 0.25, format!("{drift:?}"));
    }
    red.tell();
}

#[test]
fn the_view_blends_between_ticks() {
    let mut red = Red::default();
    let mut duo = Duo::new(80, CALM, Carrier::Wifi, config(Scenario::Quiet));
    duo.host.frame = 1.0 / 240.0;
    duo.guest.frame = 1.0 / 240.0;
    duo.play();
    duo.pass(2.0);
    for me in 0..2 {
        let mut seen: Vec<Vec2> = Vec::new();
        for _ in 0..400 {
            duo.pass(1.0 / 240.0);
            let phone = if me == 0 { &duo.host } else { &duo.guest };
            seen.push(phone.world().players[me].pos);
        }
        let moved = seen
            .windows(2)
            .filter(|w| w[0].distance(w[1]) > 0.0005)
            .count();
        red.ask(
            moved > 150,
            format!("phone {me} moved its samurai on only {moved} of 400 frames"),
        );
        let steps = seen.windows(2).map(|w| w[0].distance(w[1]));
        let most = steps.fold(0.0, f32::max);
        red.ask(most < 0.12, format!("phone {me}: {most} m in a frame"));
    }
    red.tell();
}

/// Zombies that are not on screen as the host had them: those short of something, and those that have something twice or that is gone.
fn broken_zombies(world: &World) -> (BTreeSet<u32>, BTreeSet<u32>) {
    let odd = odd_zombies(world);
    let which = |f: fn(&Sum) -> bool| {
        let bad = odd.iter().filter(|(_, sum)| f(sum));
        bad.map(|(origin, _)| *origin).collect()
    };
    (
        which(|s| s.0 != WHOLE.0),
        which(|s| s.1 != s.0 as u32 || *s == WHOLE),
    )
}

/// One packet lost in four. Whatever is missing from what has arrived, a zombie is shown with every limb it has, and each of them once.
#[test]
fn no_limb_goes_missing_at_one_packet_lost_in_four() {
    let (mut frames, mut cuts, mut short, mut twice, mut longest) = (0, 0, 0, 0, 0);
    let (mut swaps, mut first) = (0, None);
    const STRANGERS: [u32; 2] = [1230, 3030];
    let fights = seeds(1100).end + 4;
    for seed in 1100..fights + 4 {
        script(|s| {
            *s = Script {
                no_knockdowns: true,
                keeps_zombies: true,
                strangers: if seed >= fights {
                    STRANGERS.into()
                } else {
                    Vec::new()
                },
                ..Default::default()
            }
        });
        let weather = Weather {
            loss: 0.25,
            ..ROUGH
        };
        let mut duo = Duo::new(
            seed,
            weather,
            Carrier::Wifi,
            RunConfig {
                seed,
                ..config(Scenario::Run)
            },
        );
        duo.play();
        let mut since: BTreeMap<u32, u32> = BTreeMap::new();
        let mut owners: BTreeMap<u32, u32> = BTreeMap::new();
        for frame in 0..60 * 60 {
            // In the last four runs they stay away now and then, and bodies lie about with somebody else's legs beside them.
            for phone in [&mut duo.host, &mut duo.guest] {
                let away = seed >= fights && frame % 1800 > 1200;
                phone.thumb.hold = away.then_some(Vec2::new(-1.0, -1.0));
            }
            duo.pass(1.0 / 60.0);
            for p in &duo.guest.world().pieces {
                let before = owners.insert(p.id, p.origin);
                swaps += before.is_some_and(|b| b != p.origin) as u32;
            }
            let tick = duo.guest.world().tick;
            if seed >= fights && STRANGERS.iter().any(|t| (tick + 2).wrapping_sub(*t) < 12) {
                // They appear in halves, twenty pieces at once, and may be seen a tick before. Nobody comes into the arena like that.
                continue;
            }
            let odd = odd_zombies(duo.guest.world());
            if !odd.is_empty() {
                first.get_or_insert((seed, tick, odd));
            }
            let (less, more) = broken_zombies(duo.guest.world());
            let bad: BTreeSet<u32> = less.union(&more).copied().collect();
            since.retain(|origin, _| bad.contains(origin));
            for origin in bad {
                let n = since.entry(origin).or_default();
                *n += 1;
                longest = longest.max(*n);
            }
            frames += 1;
            short += !less.is_empty() as u32;
            twice += !more.is_empty() as u32;
        }
        cuts += duo
            .guest
            .events
            .iter()
            .filter(|e| matches!(e, Event::Cut { .. }))
            .count();
    }
    println!("{frames} frames, {cuts} cuts, {swaps} parts changed hands: a limb short in {short}, twice in {twice}, for {longest} frames at the longest");
    assert!(cuts > 100 && swaps > 20, "only {cuts} cuts, {swaps} swaps");
    assert_eq!((short, twice), (0, 0), "the first: {first:?}");
}

/// What the guest saw of a runner going by, all on the guest's own screen. Ticks count from when the two were first drawn touching.
struct Passed {
    /// The nearest it came.
    nearest: f32,
    /// If the guest was hurt: how near it had come until then, and how many ticks after the touch. Nought if they had not touched.
    blow: Option<(f32, f64)>,
    /// When there was word of a hurt at all, even if the runner had ended its run by then: `blow` has none of those.
    word: Option<f64>,
    /// Whether there was that word before the two had been drawn touching.
    untouched: bool,
    /// Then how far apart the two were drawn as it came, and how many ticks later they were first drawn touching. The host has a hurt as the tick is worked
    /// out in which they touch, and draws the way there in the next sixtieth of a second.
    apart: f32,
    touched_after: Option<f64>,
    /// Whether it was still drawn running then.
    strikes: bool,
    /// When it was drawn no further from the middle of the samurai than the two are wide.
    at_reach: Option<f64>,
    /// When it had gone as far on as the middle of the samurai was at the touch.
    at_middle: Option<f64>,
    /// When it was drawn nearest.
    at_nearest: Option<f64>,
}

fn runner_goes_by(seed: u64, weather: Weather, carrier: Carrier, side: f32) -> Passed {
    runner_goes_by_seat(seed, weather, carrier, side, 1)
}

/// The same for the samurai in this seat, on its own phone: 0 is the host.
fn runner_goes_by_seat(
    seed: u64,
    weather: Weather,
    carrier: Carrier,
    side: f32,
    seat: usize,
) -> Passed {
    script(|s| {
        *s = Script {
            harmless: true,
            place_guest: Some(Vec2::ZERO),
            runner: Some((150, side, seat)),
            ..Default::default()
        }
    });
    let mut duo = Duo::new(seed, weather, carrier, config(Scenario::Quiet));
    (duo.host.thumb.idle, duo.guest.thumb.idle) = (true, true);
    duo.play();
    let (mut nearest, mut since, mut blow) = (f32::MAX, None::<f64>, None);
    let mut word = None;
    let (mut untouched, mut strikes) = (false, false);
    let (mut apart, mut waits, mut touched_after) = (0.0, 0.0, None::<f64>);
    let (mut touched_at, mut at_reach, mut at_middle, mut at_nearest) = (None, None, None, None);
    let touching = radius_of(Shape::Whole) + SAMURAI_RADIUS;
    for _ in 0..4500 {
        duo.pass(0.001);
        since = since.map(|ticks| ticks + 0.06);
        let hurt = |e: &Event| matches!(e, Event::Hurt { player, .. } if *player as usize == seat);
        let phone = if seat == 0 { &duo.host } else { &duo.guest };
        let is_hurt = phone.events.iter().any(hurt);
        let world = phone.world();
        if word.is_none() && is_hurt {
            word = Some(since.unwrap_or(0.0));
            untouched = since.is_none();
            strikes = matches!(world.pieces[0].mind, Mind::Strike { .. });
            apart = world.pieces[0].pos.distance(world.players[seat].pos) - touching;
        }
        if untouched && touched_after.is_none() {
            waits += 0.06;
            let gap = world.pieces[0].pos.distance(world.players[seat].pos);
            touched_after = (gap < touching).then_some(waits);
        }
        if !matches!(world.pieces[0].mind, Mind::Strike { .. }) {
            continue;
        }
        let gap = world.pieces[0].pos.distance(world.players[seat].pos);
        let nearer = gap < nearest;
        nearest = nearest.min(gap);
        // From then on the runner pushes them before it, and is as near for a while.
        if gap < touching {
            since = since.or(Some(0.0));
        }
        if since.is_some() {
            let at = world.pieces[0].pos;
            let from = *touched_at.get_or_insert(at);
            at_reach = at_reach.or(since.filter(|_| gap <= 0.75));
            at_middle = at_middle.or(since.filter(|_| at.distance(from) >= touching));
            if nearer {
                at_nearest = since;
            }
        }
        if blow.is_none() && is_hurt {
            blow = Some((nearest, since.unwrap_or(0.0)));
        }
    }
    Passed {
        nearest,
        blow,
        word,
        untouched,
        apart,
        touched_after,
        strikes,
        at_reach,
        at_middle,
        at_nearest,
    }
}

/// How much earlier the touch is than what the count began with before there were bodies. Nothing is lost on the way here, so that no late word is in it.
/// Only told: what follows from it is `LATEST_AGAIN`.
#[test]
fn how_long_after_the_touch_a_runner_is_at_the_middle() {
    let dry = Weather { loss: 0.0, ..POOR };
    let middle = |mut all: Vec<f64>| {
        all.sort_by(f64::total_cmp);
        all.get(all.len() / 2).copied()
    };
    let mut both = [Vec::new(), Vec::new(), Vec::new()];
    for (first, weather, carrier) in [(900, CALM, Carrier::Wifi), (920, dry, Carrier::Bluetooth)] {
        let mut here = [Vec::new(), Vec::new(), Vec::new()];
        for seed in seeds(first) {
            let p = runner_goes_by(seed, weather, carrier, 0.0);
            println!(
                "{carrier:?} {seed}: ticks from the first touch to 0.75 m from the middle {:.2?}, to where the middle was {:.2?}, to the nearest ({:.3} m) {:.2?}, to the hurt {:.2?}",
                p.at_reach, p.at_middle, p.nearest, p.at_nearest, p.blow.map(|b| b.1)
            );
            for (n, t) in [p.at_reach, p.at_middle, p.at_nearest]
                .into_iter()
                .enumerate()
            {
                here[n].extend(t);
                both[n].extend(t);
            }
        }
        println!("{carrier:?}: in the middle {:.2?}", here.map(middle));
    }
    println!(
        "both: of {:?} games, in the middle {:.2?}",
        both.each_ref().map(Vec::len),
        both.map(middle)
    );
}

/// How late a hurt is told by how much gets lost, for the samurai of whoever joined and for the host's own, each on its own phone.
/// `SEV_NET_SEEDS=100` gives the hundred games of `a_runner_going_by_hurts_the_guest_only_if_it_touches`.
#[test]
fn how_late_a_hurt_is_told_by_how_much_is_lost() {
    let mut red = Red::default();
    for (name, weather, carrier) in [
        ("Bluetooth", POOR, Carrier::Bluetooth),
        ("good Wi-Fi", CALM, Carrier::Wifi),
    ] {
        for (loss, seat) in [0.0, 0.02, 0.04, 0.08]
            .into_iter()
            .flat_map(|loss| [(loss, 1), (loss, 0)])
        {
            let weather = Weather { loss, ..weather };
            let (mut late, mut never, mut untouched, mut past) = (Vec::new(), 0, 0, 0);
            let (mut sooner, mut furthest) = (Vec::new(), 0.0f32);
            for seed in seeds(930) {
                let p = runner_goes_by_seat(seed, weather, carrier, 0.0, seat);
                never += p.word.is_none() as u32;
                // Drawn touching within the tick that is on its way to the screen is a touch: nobody has seen a frame in between.
                untouched += (p.untouched && p.touched_after.is_none_or(|t| t > 1.1)) as u32;
                if p.untouched {
                    sooner.extend(p.touched_after);
                    furthest = furthest.max(p.apart);
                }
                past += p.word.is_some_and(|t| t > LATEST_AGAIN && !p.strikes) as u32;
                late.extend(p.word);
            }
            late.sort_by(f64::total_cmp);
            let over = late.iter().filter(|t| **t > LATEST_AGAIN).count();
            let who = ["the host's own", "whoever joined"][seat];
            println!(
                "{name}, {:.0} of 100 lost, {who}: {} hurt, {over} over {LATEST_AGAIN} ticks after the touch, of them {past} when it was no longer drawn running; in the middle {:.1?}, the latest {:.1?}; {never} never hurt, {untouched} without a touch; {} told before the touch was drawn, by {:.2} ticks and {furthest:.2} m at the most",
                loss * 100.0,
                late.len(),
                late.get(late.len() / 2),
                late.last(),
                sooner.len(),
                sooner.iter().copied().fold(0.0, f64::max)
            );
            red.ask(
                untouched == 0,
                format!("{name}, {loss}, {who}: {untouched} without a touch"),
            );
            red.ask(
                never == 0,
                format!("{name}, {loss}, {who}: {never} never hurt"),
            );
            red.ask(
                loss > 0.0 || over == 0,
                format!("{name}, nothing lost, {who}: {over} late"),
            );
        }
    }
    red.tell();
}

/// Ticks after which a hurt no longer goes with the runner that was drawn touching before it: 18 from where it was drawn nearest, and a runner is that
/// near some four ticks after the first touch, from which this counts.
const LATEST: f64 = 22.0;
/// The same for the few whose word was lost and said again. It is not moved with the zero: `how_long_after_the_touch_a_runner_is_at_the_middle` measures by
/// how much that would be.
const LATEST_AGAIN: f64 = 24.0;

/// Positions differ a little between the phones. Still, on the guest's own screen: no touch, no harm, and the blow is shown as the runner
/// arrives. Bluetooth sends seldom, so there a lost packet with the blow in it is one runner gone past before the next: that happens about as
/// often as packets are lost, and never without.
#[test]
fn a_runner_going_by_hurts_the_guest_only_if_it_touches() {
    let mut red = Red::default();
    let dry = Weather { loss: 0.0, ..POOR };
    let weathers = [
        (CALM, Carrier::Wifi),
        (ROUGH, Carrier::Wifi),
        (dry, Carrier::Bluetooth),
        (POOR, Carrier::Bluetooth),
    ];
    for (n, (weather, carrier)) in weathers.into_iter().enumerate() {
        let seeds = seeds(900 + 10 * n as u64);
        let mut late = Vec::new();
        for seed in seeds.clone() {
            for side in [-0.86, 0.86] {
                let Passed {
                    nearest,
                    blow,
                    word,
                    ..
                } = runner_goes_by(seed, weather, carrier, side);
                let who = format!("{carrier:?}, seed {seed}, beside by {side}");
                red.ask(
                    (0.8..0.95).contains(&nearest),
                    format!("{who}: drawn {nearest} m away"),
                );
                red.ask(
                    blow.is_none(),
                    format!("{who}: hurt without a touch, {blow:?}"),
                );
                // Nor is there word of it once the runner has gone.
                red.ask(
                    word.is_none(),
                    format!("{who}: word of a hurt without a touch, {word:?}"),
                );
            }
            if n < 3 {
                let Passed { blow, .. } = runner_goes_by(seed, weather, carrier, 0.0);
                let who = format!("{carrier:?}, seed {seed}");
                let Some((gap, after)) = blow else {
                    red.ask(false, format!("{who}: it went through the guest"));
                    continue;
                };
                red.ask(
                    gap < 0.8,
                    format!("{who}: hurt when the runner had been drawn no nearer than {gap} m"),
                );
                late.push(after);
            }
        }
        println!("{carrier:?}: hurt so many ticks after it was first drawn touching: {late:.1?}");
        let far = late.iter().filter(|t| **t > LATEST).count();
        red.ask(
            far == 0,
            format!("{carrier:?}: {far} later than {LATEST} ticks: {late:.1?}"),
        );
    }
    let (mut late, mut missed, mut from_afar) = (Vec::new(), 0, Vec::new());
    let mut after_it = Vec::new();
    let mut untouched = Vec::new();
    let unseen = (930..1030).filter(|seed| {
        let passed = runner_goes_by(*seed, POOR, Carrier::Bluetooth, 0.0);
        let Passed { blow, word, .. } = passed;
        untouched.extend(passed.untouched.then_some(*seed));
        // Whether or not the runner was still running by then.
        late.extend(word);
        missed += blow.is_none() as u32;
        if blow.is_none() {
            after_it.push(word);
        }
        from_afar.extend(blow.map(|b| b.0).filter(|gap| *gap > 0.75));
        blow.is_none_or(|(gap, _)| gap > 0.8)
    });
    let unseen = unseen.count();
    late.sort_by(f64::total_cmp);
    let after = |least: f64| late.iter().filter(|t| **t > least).count();
    println!(
        "{} hurt, so many ticks after it was first drawn touching: {late:.1?}",
        late.len()
    );
    println!(
        "over 18: {}, over 22: {}, over 24: {}, over {LATEST_AGAIN}: {}",
        after(18.0),
        after(22.0),
        after(24.0),
        after(LATEST_AGAIN)
    );
    println!("not hurt while it ran: {missed}, of whom word of a hurt came so many ticks after the touch: {after_it:.1?}; hurt by one not yet drawn touching, so near it had come, m: {from_afar:.3?}");
    println!("not hurt, or from over 0.8 m, {unseen} times in 100, with 8 packets in 100 lost");
    // A hurt before any touch would be entered as nought ticks late, and one of which there never is word not at all.
    red.ask(
        untouched.is_empty(),
        format!("hurt with no touch drawn yet: {untouched:?}"),
    );
    red.ask(
        late.len() == 100,
        format!("of a hundred touched {} were hurt", late.len()),
    );
    // This one runs without ever winding up, which nobody in the rules does.
    red.ask(
        unseen <= 15,
        format!("{unseen} not hurt, or from over 0.8 m"),
    );
    red.ask(
        from_afar.iter().all(|gap| *gap <= 0.8),
        format!("from afar: {from_afar:?}"),
    );
    // If the word of it is lost, it is said again: mostly that comes within 0.4 s of the touch.
    let long = after(LATEST_AGAIN);
    red.ask(long <= 2, format!("{long} later than {LATEST_AGAIN} ticks"));
    red.tell();
}

/// Whom a Rammer is after, and its line.
type Aim = (Option<u8>, Option<Way>);

thread_local! {
    /// How many are at the second samurai already, and the tick in which the Rammer began to wind up.
    static AT_THEM: Cell<usize> = const { Cell::new(0) };
    static BEGAN: Cell<u32> = const { Cell::new(0) };
    /// Whom it was after in each tick, and its line.
    static LINES: RefCell<BTreeMap<u32, Aim>> = const { RefCell::new(BTreeMap::new()) };
}

const RAMMER_AT: Vec2 = Vec2::new(0.0, 15.0);

/// A Rammer that runs at the third samurai, with four who are at the first already and some at the second: more than four are at nobody.
fn one_rammer(sim: &mut Sim) {
    let at = [
        RAMMER_AT + Vec2::new(3.0, -9.0),
        RAMMER_AT + Vec2::new(-3.0, -7.0),
        RAMMER_AT + Vec2::new(0.0, -6.0),
    ];
    let is_there = |w: &World| w.pieces.iter().any(|p| p.kind == ZombieKind::Rammer);
    if !is_there(sim.world()) {
        sim.world_mut().pieces.clear();
        sim.spawn_zombie(ZombieKind::Rammer, RAMMER_AT, std::f32::consts::PI);
        for (k, many) in [4, AT_THEM.get()].into_iter().enumerate() {
            for n in 0..many {
                let place = at[k] + Vec2::from_angle(n as f32 * 1.57) * 1.3;
                sim.spawn_zombie(ZombieKind::Shuffler, place, 0.0);
                sim.world_mut().pieces.last_mut().unwrap().target = k as u8;
            }
        }
    }
    let begins = sim.world().tick == 300 * 60 + 90;
    let w = sim.world_mut();
    for (s, at) in w.players.iter_mut().zip(at) {
        (s.pos, s.vel) = (at, Vec2::ZERO);
    }
    let still = Mind::Tripped { t: 0.0, total: 1e3 };
    for p in w.pieces.iter_mut() {
        let one = (p.kind, p.mind);
        p.mind = match one {
            (ZombieKind::Rammer, _) if begins => Mind::Roam,
            (ZombieKind::Rammer, Mind::Arrive { .. }) => still,
            (ZombieKind::Shuffler, Mind::WindUp { .. }) => p.mind,
            (ZombieKind::Shuffler, _) => Mind::WindUp {
                attack: AttackKind::Swat,
                t: 0.0,
                total: 50.0,
            },
            _ => p.mind,
        };
    }
}

fn note_line(w: &World, _: &[Event]) {
    let Some(p) = w.pieces.iter().find(|p| p.kind == ZombieKind::Rammer) else {
        return;
    };
    let winds = is_running(&p.mind);
    if winds && BEGAN.get() == 0 {
        BEGAN.set(w.tick);
    }
    let way = w.ways.iter().find(|w| w.piece == p.id).copied();
    LINES.with_borrow_mut(|all| all.insert(w.tick, (winds.then_some(p.target), way)));
}

fn is_running(mind: &Mind) -> bool {
    matches!(
        mind,
        Mind::WindUp {
            attack: AttackKind::Ram,
            ..
        } | Mind::Strike {
            attack: AttackKind::Ram,
            ..
        }
    )
}

/// The one a Rammer is about to run at says goodbye. With no place free at the others it leaves off, and with the word of that its line and its wind-up are
/// gone on the phone that goes on as well, so that there is nothing to stamp, to call or to warn of. With one free it turns to that one, on both.
#[test]
fn a_rammer_whose_samurai_says_goodbye() {
    let mut red = Red::default();
    for (weather, link) in [(CALM, "calm"), (POOR, "poor")] {
        for (at_them, next) in [(4, None), (3, Some(1))] {
            let who = format!("{link}, {at_them} at the second");
            AT_THEM.set(at_them);
            BEGAN.set(0);
            LINES.take();
            script(|s| {
                *s = Script {
                    no_knockdowns: true,
                    shielded: true,
                    skip_to: 300,
                    stage: Some(one_rammer),
                    each_tick: Some(note_line),
                    ..Default::default()
                }
            });
            let run = RunConfig {
                players: 3,
                ..config(Scenario::Quiet)
            };
            let mut party = Party::new(3, 90 + at_them as u64, weather, run);
            party.phones.iter_mut().for_each(|p| p.thumb.idle = true);
            party.play();
            let mut gone = false;
            let (mut with_line, mut without) = (0, 0);
            for _ in 0..400 {
                party.pass(1.0 / 60.0);
                let began = BEGAN.get();
                if !gone && began > 0 && party.phones[0].world().tick >= began + 20 {
                    party.phones[2].session.leave();
                    gone = true;
                }
                let newest = party.phones[1].session.guest_for_tests().replica.newest;
                let Some((after, line)) = LINES.with_borrow(|all| all.get(&newest).copied()) else {
                    continue;
                };
                let w = party.phones[1].world();
                let Some(p) = w.pieces.iter().find(|p| p.kind == ZombieKind::Rammer) else {
                    continue;
                };
                let shown = w.ways.iter().find(|w| w.piece == p.id);
                let left = script(|s| s.here.iter().any(|h| h.1 == 2 && !h.2 && h.0 < newest));
                if after.is_none() && left {
                    without += 1;
                    red.ask(
                        shown.is_none() && !is_running(&p.mind),
                        format!("{who}: {:?} with word to {newest}, {shown:?}", p.mind),
                    );
                }
                if let (Some(shown), Some(line)) = (shown, line) {
                    with_line += 1;
                    let off = shown.points[1].distance(line.points[1]);
                    red.ask(
                        off < 0.02,
                        format!("{who}: the line ends {off:.2} m from where the host has it"),
                    );
                }
            }
            let left = script(|s| s.here.iter().find(|h| h.1 == 2 && !h.2).map(|h| h.0))
                .expect("somebody left");
            let then = LINES.with_borrow(|all| all[&(left + 1)].0);
            println!("{who}: began {}, left {left}, then after {then:?}; {with_line} pictures with a line, {without} without one after it", BEGAN.get());
            red.ask(
                then == next,
                format!("{who}: after {then:?} and not {next:?}"),
            );
            red.ask(
                with_line > 10 && without > 60,
                format!("{who}: {with_line} and {without} pictures"),
            );
        }
    }
    red.tell();
}
