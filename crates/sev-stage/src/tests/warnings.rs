//! No attack comes unheard: what warns of each, and how much of it is left when the place is full.

use super::*;
use sev_audio::{Offline, SR};
use sev_sim::bot::Bot;

/// Everybody who is in a run or a night so far.
const IN_PLAY: [AttackKind; 15] = [
    AttackKind::Swat,
    AttackKind::Dash,
    AttackKind::LegCharge,
    AttackKind::Ram,
    AttackKind::Hop,
    AttackKind::Kick,
    AttackKind::Headbutt,
    AttackKind::ArmSwing,
    AttackKind::Trip,
    AttackKind::AnkleGrab,
    AttackKind::Mousetrap,
    AttackKind::Spring,
    AttackKind::Slam,
    AttackKind::GlovePunch,
    AttackKind::Throw,
];

/// The sounds as a phone has them in this place.
pub(super) fn phone_at(place: Place) -> Offline {
    Offline::at(match place {
        Place::Fair => sev_audio::Place::Fair,
        Place::Bath => sev_audio::Place::Bath,
        Place::Train => sev_audio::Place::Train,
        Place::Snow => sev_audio::Place::Snow,
    })
}

/// All that is asked for in so many seconds from `attack` on.
fn asked(attack: AttackKind) -> Vec<Sound> {
    if attack == AttackKind::Ram {
        // Told by what its piece is at, whole or a pair of legs.
        return [Parts::ALL, Parts::LEGS].into_iter().flat_map(asked_of_a_run).collect();
    }
    if attack == AttackKind::Throw {
        return asked_of_a_throw();
    }
    let mut cues = Cues::default();
    cues.begin(Vec3::ZERO, 0.0, DT);
    cues.wind_up(attack, Vec3::X);
    let mut all = cues.sounds.clone();
    for _ in 0..90 {
        cues.begin(Vec3::ZERO, 0.0, DT);
        all.extend(cues.sounds.iter().copied());
    }
    all
}

fn asked_of_a_run(parts: Parts) -> Vec<Sound> {
    let mut sim = quiet(1);
    become_(&mut sim, ZombieKind::Rammer, parts, Vec2::X);
    let total = if parts == Parts::ALL { tune::RAM.wind } else { tune::LEG_RAM.wind };
    let (mut cues, mut all) = (Cues::default(), Vec::new());
    for n in 0..(total / DT) as u32 {
        sim.world_mut().pieces[0].mind = Mind::WindUp { attack: AttackKind::Ram, t: n as f32 * DT, total };
        cues.begin(Vec3::ZERO, 0.0, DT);
        cues.runs(sim.world());
        all.extend(cues.sounds.iter().copied());
    }
    all
}

/// Told by what its piece is at as well.
fn asked_of_a_throw() -> Vec<Sound> {
    let mut sim = quiet(1);
    become_(&mut sim, ZombieKind::Lobber, Parts::ALL, Vec2::X);
    let (mut cues, mut all) = (Cues::default(), Vec::new());
    for n in 0..(tune::THROW.wind / DT) as u32 {
        sim.world_mut().pieces[0].mind = Mind::WindUp { attack: AttackKind::Throw, t: n as f32 * DT, total: tune::THROW.wind };
        cues.begin(Vec3::ZERO, 0.0, DT);
        cues.throws(sim.world());
        all.extend(cues.sounds.iter().copied());
    }
    all
}

#[test]
fn every_wind_up_warns_with_something_that_is_there() {
    for attack in IN_PLAY {
        let all = asked(attack);
        assert!(!all.is_empty() && all.iter().all(|s| s.warns), "{attack:?}: {all:?}");
        assert!(all.iter().all(|s| s.sfx != Sfx::StepSoft), "{attack:?} warns with a step");
        for place in [Place::Fair, Place::Bath] {
            let bank = phone_at(place);
            assert!(all.iter().all(|s| !bank.variants(s.sfx).is_empty()), "{attack:?} at {place:?}");
        }
    }
    // The blow of the slam as well.
    let mut cues = Cues::default();
    cues.begin(Vec3::ZERO, 0.0, DT);
    cues.strike(AttackKind::Slam, Vec3::X);
    assert!(cues.sounds.iter().any(|s| !phone_at(Place::Fair).variants(s.sfx).is_empty()));
}

/// Somebody else's groan just before, or four at once: each is heard.
#[test]
fn a_warning_waits_for_nobodys_groan() {
    let mut cues = Cues::default();
    cues.begin(Vec3::ZERO, 0.0, DT);
    cues.play(Sfx::Groan, 0.5, Vec3::X, 1.0);
    for k in 0..4 {
        cues.wind_up(AttackKind::Swat, Vec3::X * k as f32);
    }
    let warnings = cues.sounds.iter().filter(|s| s.warns).count();
    assert_eq!((cues.sounds.len(), warnings), (5, 4));
    // What is still to come leaves room for them too.
    for _ in 0..40 {
        cues.soon(0.1, Sfx::Yelp, 0.5, Vec3::X, 1.0);
    }
    cues.wind_up(AttackKind::Kick, Vec3::X);
    let mut second = 0;
    for _ in 0..20 {
        cues.begin(Vec3::ZERO, 0.0, DT);
        second += cues.sounds.iter().filter(|s| s.warns && s.sfx == Sfx::GloveTap).count();
    }
    assert_eq!(second, 1, "the second tap");
}

/// What lies above `f`.
pub(super) fn above(x: &[f32], f: f32) -> Vec<f32> {
    let w = (std::f32::consts::PI * f / SR).tan();
    let mut y = x.to_vec();
    // A Butterworth of the eighth order, as four of the second.
    for k in 0..4 {
        let q = 0.5 / (std::f32::consts::PI * (2 * k + 1) as f32 / 16.0).cos();
        let n = 1.0 / (1.0 + w / q + w * w);
        let (b0, b1) = (n, -2.0 * n);
        let (a1, a2) = (2.0 * (w * w - 1.0) * n, (1.0 - w / q + w * w) * n);
        let (mut x1, mut x2, mut y1, mut y2) = (0.0, 0.0, 0.0, 0.0);
        for s in &mut y {
            let out = b0 * *s + b1 * x1 + b0 * x2 - a1 * y1 - a2 * y2;
            (x2, x1, y2, y1) = (x1, *s, y1, out);
            *s = out;
        }
    }
    y
}

pub(super) fn energy(x: &[f32]) -> f64 {
    x.iter().map(|s| f64::from(*s) * f64::from(*s)).sum()
}

fn db(a: f64, b: f64) -> f64 {
    10.0 * (a.max(1e-12) / b.max(1e-12)).log10()
}

/// A phone's speaker gives little below 300 Hz: how much of each warning lies above it, in every version of it that may be drawn.
#[test]
fn how_much_of_each_warning_a_small_speaker_gives() {
    let bank = phone_at(Place::Fair);
    let mut poor = Vec::new();
    for attack in IN_PLAY {
        for s in asked(attack) {
            let shares: Vec<f64> = bank
                .warnings(s.sfx, s.pitch)
                .iter()
                .map(|d| {
                    // Played faster everything in it is higher.
                    let d: Vec<f32> = d.iter().copied().chain(std::iter::repeat_n(0.0, 4800)).collect();
                    energy(&above(&d, 300.0 / s.pitch)) / energy(&d)
                })
                .collect();
            let low = shares.iter().copied().fold(1.0, f64::min);
            let list: Vec<String> = shares.iter().map(|s| format!("{:.0}", s * 100.0)).collect();
            println!("{attack:?}: {:?} at {:.2}, above 300 Hz in 100: {}", s.sfx, s.pitch, list.join(" "));
            // A slam warns twice, never with the same recording: one of the two always has more.
            let least = match attack {
                AttackKind::Slam => 0.3,
                AttackKind::Swat | AttackKind::Headbutt => 0.4,
                _ => 0.5,
            };
            if low < least {
                poor.push((attack, s.sfx, low));
            }
        }
    }
    println!("too little: {poor:?}");
    let sure = |a| matches!(a, AttackKind::Kick | AttackKind::Slam | AttackKind::Swat | AttackKind::Headbutt);
    assert!(poor.iter().all(|p| !sure(p.0)), "{poor:?}");
}

/// Two of the five groans are too low for a phone's speaker. No swat is told by one of those, however often it is asked.
#[test]
fn no_low_groan_says_that_a_blow_is_coming() {
    let mut phone = phone_at(Place::Fair);
    phone.watch();
    // One after the other: of more at once than there is room for some are left out.
    for _ in 0..60 {
        phone.warn(Sfx::Groan, 0.8, 0.0, 1.0, 1.0);
        phone.render(0.4);
    }
    let begun = &phone.watched().begun;
    let drawn: BTreeSet<u16> = begun.iter().map(|b| b.sample).collect();
    assert_eq!((begun.len(), drawn.len()), (60, 3), "and not always the same one: {drawn:?}");
    assert!(begun.windows(2).all(|w| w[0].sample != w[1].sample));
    for b in begun {
        let one: Vec<f32> = phone.alone(b, 1.2).iter().map(|s| s[0]).collect();
        let share = energy(&above(&one, 300.0)) / energy(&one);
        assert!(share > 0.4, "{}: {share:.2} above 300 Hz", b.sample);
    }
    // Usual ones they still are.
    assert_eq!(phone.variants(Sfx::Groan).len(), 5);
}

/// A round that nobody arranged, as the first phone plays it: the first squeak of the only `attack` that begins in this tick. How many frames of it are heard, and it
/// by itself.
fn first_squeak(players: u8, seed: u64, tick: u32, attack: AttackKind) -> (usize, Vec<f32>) {
    let mut sim = Sim::new(RunConfig { players, scenario: Scenario::Run, seed, ..RunConfig::default() });
    // As the round was when it was met.
    sim.keep_lobbers_out();
    let late = 150 * TICK_HZ;
    (sim.world_mut().tick, sim.world_mut().score.ticks) = (late, late);
    let mut bots: Vec<Bot> = (0..players as usize).map(|k| Bot::new(k, seed * 7 + k as u64, 8)).collect();
    let (mut stage, mut phone) = (Stage::new(library()), phone_at(Place::Fair));
    phone.set_volumes(0.7, 0.9, 0.8);
    phone.watch();
    let mut those = Vec::new();
    // Until long after its end.
    while sim.world().tick < tick + 65 {
        sim.world_mut().players.iter_mut().for_each(|p| p.balance = 3);
        let inputs: Vec<PlayerInput> = bots.iter_mut().map(|b| b.input(sim.world())).collect();
        sim.step(&inputs);
        stage.frame(&view_of(sim.world()), sim.events(), DT, &StageOptions::default());
        phone.set_mood(stage.mood());
        let mine = |e: &&Event| matches!(e, Event::WindUp { attack: a, .. } if *a == attack);
        if sim.world().tick == tick {
            let asked = phone.watched().asked;
            let squeaks = stage.sounds().iter().filter(|s| s.warns).enumerate().filter(|(_, s)| s.sfx == Sfx::Squeak);
            those.extend(squeaks.map(|(n, _)| asked + n));
            assert_eq!((sim.events().iter().filter(mine).count(), those.len()), (1, 1), "in tick {tick}");
        }
        for s in stage.sounds() {
            if s.warns {
                phone.warn(s.sfx, s.gain, s.pan, s.pitch, s.due);
            } else {
                phone.play(s.sfx, s.gain, s.pan, s.pitch);
            }
        }
        phone.render(DT);
    }
    let w = phone.watched();
    let nth = w.begun.iter().position(|b| b.asked == those[0]).expect("it was left out");
    let b = &w.begun[nth];
    let one: Vec<f32> = phone.alone(b, phone.long(b)).iter().map(|s| s[0]).collect();
    assert!(b.at as usize + one.len() < w.all.len(), "it is over by now");
    let heard = w.cuts.iter().find(|c| c.which == nth).map_or(one.len(), |c| (c.at - b.at) as usize);
    println!("{:.3} of {:.3} s heard, {:.5} of its energy lost", heard as f32 / SR, phone.long(b), energy(&one[heard..]) / energy(&one));
    (heard, one)
}

/// Met in play: a pair of legs charges at the samurai from nine metres off, and squeaks once. Three hundredths of a second later somebody else's squeak used to
/// cut that off, and the legs hit. Not one sample of it is missing.
#[test]
fn the_only_squeak_of_a_charge_is_not_cut_off_by_somebody_elses() {
    let (heard, one) = first_squeak(1, 8, 13_635, AttackKind::LegCharge);
    assert_eq!(heard, one.len(), "{:.3} s of it are missing", (one.len() - heard) as f32 / SR);
}

/// And with two: a dash from three and a half metres off, whose first squeak once made room for the second one of a dash from farther away, though there were
/// places left.
#[test]
fn the_first_squeak_of_a_dash_from_near_by_is_not_cut_off_while_there_are_places() {
    let (heard, one) = first_squeak(2, 4, 13_345, AttackKind::Dash);
    assert_eq!(heard, one.len(), "{:.3} s of it are missing", (one.len() - heard) as f32 / SR);
}

#[derive(Default)]
struct Heard {
    wind_ups: usize,
    asked: usize,
    begun: usize,
    stolen: usize,
    left_out: usize,
    /// Against all the rest in the first 0.3 s, in dB: everything, and above 300 Hz. And how loud it is asked for.
    levels: Vec<(Sfx, f64, f64, f32)>,
}

/// A full place for a minute, as a phone plays it.
fn minute(place: Place, players: u8, seed: u64) -> Heard {
    let mut sim = Sim::new(RunConfig { players, scenario: Scenario::Run, seed, place, ..RunConfig::default() });
    let late = 150 * TICK_HZ;
    (sim.world_mut().tick, sim.world_mut().score.ticks) = (late, late);
    let mut bots: Vec<Bot> = (0..players as usize).map(|k| Bot::new(k, seed * 7 + k as u64, 8)).collect();
    let mut stage = Stage::new(library());
    let mut phone = phone_at(place);
    // As a new player has them.
    phone.set_volumes(0.7, 0.9, 0.8);
    phone.watch();
    let mut heard = Heard::default();
    let mut crowd = 0;
    // Twenty seconds for it to fill up.
    for n in 0..80 * TICK_HZ {
        sim.world_mut().players.iter_mut().for_each(|p| p.balance = 3);
        let inputs: Vec<PlayerInput> = bots.iter_mut().map(|b| b.input(sim.world())).collect();
        sim.step(&inputs);
        stage.frame(&view_of(sim.world()), sim.events(), DT, &StageOptions::default());
        phone.set_mood(stage.mood());
        let counts = n >= 20 * TICK_HZ;
        for s in stage.sounds() {
            if s.warns {
                heard.asked += counts as usize;
                phone.warn(s.sfx, s.gain, s.pan, s.pitch, s.due);
            } else {
                phone.play(s.sfx, s.gain, s.pan, s.pitch);
            }
        }
        if counts {
            heard.wind_ups += sim.events().iter().filter(|e| matches!(e, Event::WindUp { .. })).count();
            crowd += sim.world().pieces.len();
        }
        phone.render(DT);
    }
    let watch = phone.watched();
    let from = 20 * (SR as u64);
    let window = (0.3 * SR) as usize;
    let begun = watch.begun.iter().filter(|b| b.at >= from);
    heard.begun = begun.clone().count();
    heard.stolen = watch.stolen;
    heard.left_out = watch.left_out;
    for b in begun.filter(|b| b.at as usize + window <= watch.all.len()) {
        let alone = phone.alone(b, 0.3);
        let all = &watch.all[b.at as usize..][..window];
        let side = |k: usize| -> (Vec<f32>, Vec<f32>) {
            let one: Vec<f32> = alone.iter().map(|s| s[k]).collect();
            let rest = all.iter().zip(&one).map(|(a, o)| a[k] - o).collect();
            (one, rest)
        };
        let sides = [side(0), side(1)];
        let sum = |f: &dyn Fn(&[f32]) -> f64| sides.iter().fold((0.0, 0.0), |n, s| (n.0 + f(&s.0), n.1 + f(&s.1)));
        let (one, rest) = sum(&|x| energy(x));
        let (high, others) = sum(&|x| energy(&above(x, 300.0)));
        heard.levels.push((b.sfx, db(one, rest), db(high, others), b.left.hypot(b.right)));
    }
    println!("{place:?}, {players}, seed {seed}: {:.0} bodies and parts on average", crowd as f32 / (60 * TICK_HZ) as f32);
    heard
}

#[test]
fn how_many_warnings_play_in_a_full_place_and_how_loud() {
    let seeds = std::env::var("SEV_WARN_SEEDS").ok().and_then(|n| n.parse().ok()).unwrap_or(1);
    for place in [Place::Fair, Place::Bath] {
        for players in [1, 2] {
            let mut all = Heard::default();
            for seed in 1..=seeds {
                let one = minute(place, players, seed);
                all.wind_ups += one.wind_ups;
                all.asked += one.asked;
                all.begun += one.begun;
                all.stolen += one.stolen;
                all.left_out += one.left_out;
                all.levels.extend(one.levels);
            }
            println!(
                "## {place:?}, {players}: {} wind-ups, {} warnings asked for, {} played, {} cut off by another, {} left out as the least urgent of their kind",
                all.wind_ups, all.asked, all.begun, all.stolen, all.left_out
            );
            let kinds: BTreeSet<u8> = all.levels.iter().map(|l| l.0 as u8).collect();
            let tell = |name: String, those: Vec<(f64, f64)>| {
                let part = |mut x: Vec<f64>| {
                    x.sort_by(f64::total_cmp);
                    let at = |k: usize| x[(x.len() - 1) * k / 100];
                    let under = x.iter().filter(|l| **l < -12.0).count();
                    format!("middle {:.1} dB, 5th {:.1}, 95th {:.1}, {under} of {} under -12", at(50), at(5), at(95), x.len())
                };
                let (a, b) = those.into_iter().unzip();
                println!("{name}: {}; above 300 Hz: {}", part(a), part(b));
            };
            tell("all".into(), all.levels.iter().map(|l| (l.1, l.2)).collect());
            for k in kinds {
                let those: Vec<_> = all.levels.iter().filter(|l| l.0 as u8 == k).collect();
                tell(format!("{:?}", those[0].0), those.iter().map(|l| (l.1, l.2)).collect());
                // With two samurai many of them are for the other one, out of the picture.
                let most = those.iter().map(|l| l.3).fold(0.0, f32::max);
                let near = those.iter().filter(|l| l.3 > most * 0.5);
                tell(format!("{:?} from within some 9 m", those[0].0), near.map(|l| (l.1, l.2)).collect());
            }
            assert!(all.wind_ups > 20, "{}", all.wind_ups);
            assert_eq!(all.asked, all.begun, "every warning that is asked for plays");
        }
    }
}
