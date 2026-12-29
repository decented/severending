//! A Rammer's run is told by sounds of its own and by a mark on its line. The wind-ups here are set by hand: they show what is asked for and what is
//! drawn, not what a fight sounds like.

use super::warnings::{above, energy, phone_at};
use super::*;
use sev_sim::bot::Bot;
use sev_sim::Way;

const AT: Vec2 = vec2(-3.0, 4.0);

/// A Rammer, or what is left of one, winding up its run towards the samurai, `t` seconds in, with the line that the rules announce for it.
pub fn winding(parts: Parts, t: f32) -> View {
    let whole = parts == Parts::ALL;
    let total = if whole { tune::RAM.wind } else { tune::LEG_RAM.wind };
    posed(parts, Mind::WindUp { attack: AttackKind::Ram, t, total })
}

fn posed(parts: Parts, mind: Mind) -> View {
    let mut sim = quiet(1);
    become_(&mut sim, ZombieKind::Rammer, parts, AT);
    let w = sim.world_mut();
    w.pieces.truncate(1);
    w.players[0].pos = vec2(0.0, 7.0);
    let p = &mut w.pieces[0];
    let aim = 0.8;
    (p.mind, p.aim, p.yaw, p.timer, p.timer2) = (mind, aim, aim, AT.x, AT.y);
    let piece = p.id;
    let mut view = view_of(w);
    view.world.tick = 1000;
    if let Some(ram) = ram_of(&view.world.pieces[0], view.world.ground()) {
        let mut points = [Vec2::ZERO; 5];
        points[..2].copy_from_slice(&ram.path.points()[..2]);
        let from = if matches!(mind, Mind::Strike { .. }) { 1000 - (ram.gone / ram.path.length() * 80.0) as u32 } else { 1040 };
        view.world.ways = vec![Way { piece, points, count: 2, half: ram.half_width, from, ticks: 80 }];
    }
    view
}

fn stands(view: &View) -> bool {
    ram_of(&view.world.pieces[0], view.world.ground()).is_some_and(|r| r.stands)
}

/// Every warning from the first tick of a wind-up on, and in which it came; and the tick from which the line stood.
fn warnings_of(parts: Parts, until: u32) -> (Vec<(u32, Sound)>, Option<u32>) {
    let mut stage = Stage::new(library());
    let (mut all, mut stood) = (Vec::new(), None);
    for n in 0..150 {
        let t = n as f32 * DT;
        let view = if n < until { winding(parts, t) } else { posed(parts, Mind::Tripped { t: 0.0, total: 1.0 }) };
        let begins = Event::WindUp { piece: view.world.pieces[0].id, attack: AttackKind::Ram };
        let events = if n == 0 { vec![begins] } else { Vec::new() };
        stage.frame(&view, &events, DT, &StageOptions::default());
        all.extend(stage.sounds().iter().filter(|s| s.warns).map(|s| (n, *s)));
        if stands(&view) {
            stood = stood.or(Some(n));
        }
    }
    (all, stood)
}

fn ticks_of(seconds: f32) -> u32 {
    (seconds / DT).round() as u32
}

const WHOLE: u32 = 84;
const LEGS: u32 = 60;
/// How high the call of a run is asked for.
const CALL_AT: f32 = 1.12;

/// From a Sprinter's charge one may jump away, from a run neither jump nor roll helps: they must not sound alike.
#[test]
fn a_run_is_warned_of_by_other_sounds_than_whatever_can_be_jumped() {
    let mut others = BTreeSet::new();
    for attack in [AttackKind::Dash, AttackKind::LegCharge, AttackKind::Hop] {
        let mut cues = Cues::default();
        cues.begin(Vec3::ZERO, 0.0, DT);
        cues.wind_up(attack, Vec3::X);
        cues.strike(attack, Vec3::X);
        let mut all = cues.sounds.clone();
        for _ in 0..90 {
            cues.begin(Vec3::ZERO, 0.0, DT);
            all.extend(cues.sounds.iter().copied());
        }
        others.extend(all.iter().map(|s| s.sfx as u8));
    }
    for (parts, until) in [(Parts::ALL, WHOLE), (Parts::LEGS, LEGS)] {
        let (all, _) = warnings_of(parts, until);
        assert!(!all.is_empty());
        assert!(all.iter().all(|(_, s)| !others.contains(&(s.sfx as u8))), "{parts:?}: {all:?}");
    }
    let mut cues = Cues::default();
    cues.begin(Vec3::ZERO, 0.0, DT);
    cues.strike(AttackKind::Ram, Vec3::X);
    assert!(!cues.sounds.is_empty() && cues.sounds.iter().all(|s| !others.contains(&(s.sfx as u8))), "{:?}", cues.sounds);
}

/// It stamps, and calls in the picture in which its line stops turning.
#[test]
fn it_stamps_and_calls_as_its_line_stops_turning() {
    for (parts, until) in [(Parts::ALL, WHOLE), (Parts::LEGS, LEGS)] {
        let (all, stood) = warnings_of(parts, until);
        let stood = stood.expect("a line that stands");
        let calls: Vec<u32> = all.iter().filter(|(_, s)| s.sfx == Sfx::DrumHup).map(|a| a.0).collect();
        assert!(calls.len() == 1 && calls[0].abs_diff(stood) <= 1, "{parts:?}: it calls in {calls:?}, the line stands from {stood}");
        let stamps: Vec<&(u32, Sound)> = all.iter().filter(|(_, s)| s.sfx != Sfx::DrumHup).collect();
        // The line of a pair of legs stands from the first, and their call is in place of the first stamp.
        let due: &[f32] = if parts == Parts::ALL { &[0.0, 0.30, 0.60] } else { &[0.30, 0.60] };
        assert_eq!(stamps.len(), due.len(), "{parts:?}: {all:?}");
        for (stamp, due) in stamps.iter().zip(due) {
            assert!(stamp.0.abs_diff(ticks_of(*due)) <= 1, "{parts:?}: a stamp in {}, due after {due} s", stamp.0);
        }
        assert!(stamps.windows(2).all(|w| w[0].1.gain < w[1].1.gain && w[0].1.sfx == w[1].1.sfx), "each a little louder: {stamps:?}");
    }
}

/// Cut or put off in the middle of it, it neither stamps nor calls any more.
#[test]
fn whoever_is_cut_before_its_line_stands_does_not_call() {
    let (all, stood) = warnings_of(Parts::ALL, ticks_of(0.45));
    assert_eq!((stood, all.len()), (None, 2), "{all:?}");
    let (all, _) = warnings_of(Parts::LEGS, ticks_of(0.45));
    assert_eq!(all.len(), 2, "{all:?}");
}

/// What a phone may be shown: a picture that is held, a wind-up of which the beginning was missed, one that jumps ahead, and a second one.
#[test]
fn nothing_is_said_twice_and_what_was_missed_is_not_made_up_for() {
    let mut stage = Stage::new(library());
    let mut heard = |view: &View, dt: f32| -> Vec<Sfx> {
        stage.frame(view, &[], dt, &StageOptions::default());
        stage.sounds().iter().filter(|s| s.warns).map(|s| s.sfx).collect()
    };
    assert_eq!(heard(&winding(Parts::ALL, 0.31), DT).len(), 1, "one stamp, not the two that were due");
    for _ in 0..30 {
        assert!(heard(&winding(Parts::ALL, 0.31), 0.0).is_empty(), "a held picture");
    }
    assert_eq!(heard(&winding(Parts::ALL, 1.1), DT), [Sfx::DrumHup], "the call goes before the stamp that is due as well");
    assert!(heard(&winding(Parts::ALL, 1.2), DT).is_empty());
    let runs = Mind::Strike { attack: AttackKind::Ram, t: 0.1, total: 1.5 };
    assert!(heard(&posed(Parts::ALL, runs), DT).is_empty());
    assert_eq!(heard(&winding(Parts::ALL, 0.0), DT).len(), 1, "the next one is told as well");
}

/// The warnings of a wind-up by itself: in which tick of it, and what.
fn told_alone(parts: Parts, until: u32) -> Vec<(u32, Sfx)> {
    warnings_of(parts, until).0.iter().map(|(n, s)| (*n, s.sfx)).collect()
}

/// Whoever is put off winds up again in the very next tick, and a phone may draw no picture in between: the second is told like any other.
#[test]
fn a_second_wind_up_is_told_like_the_first_with_no_picture_between_them() {
    let mut wrong = Vec::new();
    for (parts, whole_time) in [(Parts::ALL, WHOLE), (Parts::LEGS, LEGS)] {
        let alone = told_alone(parts, whole_time);
        for broken_off in [0.5, 1.0] {
            let first = ticks_of(broken_off).min(whole_time - 1);
            let mut stage = Stage::new(library());
            let mut told = [Vec::new(), Vec::new()];
            for n in 0..first + whole_time {
                let (which, t) = if n < first { (0, n) } else { (1, n - first) };
                let mut view = winding(parts, t as f32 * DT);
                view.world.tick += n;
                stage.frame(&view, &[], DT, &StageOptions::default());
                told[which].extend(stage.sounds().iter().filter(|s| s.warns).map(|s| (t, s.sfx)));
            }
            println!("{parts:?}, put off after {broken_off} s: first {:?}, second {:?}, by itself {alone:?}", told[0], told[1]);
            if told[1] != alone {
                wrong.push(format!("{parts:?} after {broken_off} s: {:?}", told[1]));
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// A joining phone shows a wind-up ahead of the rest. If the game stands still in the middle of it, it falls back to the rest and goes on from there: that
/// is still the same one.
#[test]
fn a_wind_up_that_falls_back_as_the_game_stands_still_is_not_told_again() {
    for (parts, whole_time) in [(Parts::ALL, WHOLE), (Parts::LEGS, LEGS)] {
        let alone: Vec<Sfx> = told_alone(parts, whole_time).iter().map(|a| a.1).collect();
        for (stops, back) in [(20, 9), (38, 15), (57, 18)] {
            let mut stage = Stage::new(library());
            let mut told = Vec::new();
            let mut show = |t: u32, tick: u32, dt: f32| {
                let mut view = winding(parts, t as f32 * DT);
                view.world.tick += tick;
                stage.frame(&view, &[], dt, &StageOptions::default());
                told.extend(stage.sounds().iter().filter(|s| s.warns).map(|s| s.sfx));
            };
            (0..stops).for_each(|t| show(t, t, DT));
            // It stands still for half a second.
            (0..30).for_each(|_| show(stops - back, stops, 0.0));
            (stops - back..whole_time).for_each(|t| show(t, t + back, DT));
            assert_eq!(told, alone, "{parts:?}, held after {stops} ticks and {back} back");
        }
    }
}

/// In play that nobody has arranged: each run that begins by the rules is told by what is due in each picture of it, nothing more and nothing twice.
#[test]
fn in_ordinary_play_every_run_is_told_once() {
    let (mut runs, mut warnings) = (0, 0);
    for place in [Place::Fair, Place::Bath] {
        for seed in 1..=3 {
            let mut sim = Sim::new(RunConfig { players: 1, scenario: Scenario::Run, seed, place, ..RunConfig::default() });
            // Late, when there are Rammers.
            let late = 150 * TICK_HZ;
            (sim.world_mut().tick, sim.world_mut().score.ticks) = (late, late);
            let mut bot = Bot::new(0, seed * 7, 8);
            let mut stage = Stage::new(library());
            // Who winds up by the rules' own word: how many stamps are behind it, and whether it has called.
            let mut open: Vec<(PieceId, usize, bool)> = Vec::new();
            for _ in 0..80 * TICK_HZ {
                sim.world_mut().players[0].balance = 3;
                let input = bot.input(sim.world());
                sim.step(&[input]);
                let w = sim.world();
                for e in sim.events() {
                    if let Event::WindUp { piece, attack: AttackKind::Ram } = *e {
                        open.retain(|o| o.0 != piece);
                        open.push((piece, 0, false));
                        runs += 1;
                    }
                }
                let ear = stage.scene().camera.target;
                let mut due = Vec::new();
                for p in &w.pieces {
                    let Mind::WindUp { attack: AttackKind::Ram, t, .. } = p.mind else { continue };
                    let Some(o) = open.iter_mut().find(|o| o.0 == p.id) else { panic!("{} winds up unannounced", p.id) };
                    let stands = ram_of(p, w.ground()).is_some_and(|r| r.stands);
                    let stamps = [0.0, 0.30, 0.60].iter().filter(|x| t > **x - 0.5 * DT).count();
                    let (call, stamp) = (stands && !o.2, stamps > o.1);
                    (o.1, o.2) = (stamps, o.2 || stands);
                    let far = (Vec3::new(p.pos.x, 0.4, p.pos.y) - ear).length();
                    let gain = if call { 1.7 } else { 1.2 } / (1.0 + (far / 9.0).powi(2)) * (1.0 - ((far - 18.0) / 12.0).clamp(0.0, 1.0));
                    // The faintest are not asked for, the slam has the same recording: near enough to tell.
                    if (call || stamp) && gain > 0.05 {
                        due.push(if call { "call" } else { "stamp" });
                    } else if call || stamp {
                        due.push("faint");
                    }
                }
                stage.frame(&view_of(w), sim.events(), DT, &StageOptions::default());
                let of_a_run = |s: &&Sound| s.warns && (s.sfx == Sfx::Kick || s.sfx == Sfx::DrumHup && s.pitch < 1.2);
                let heard: Vec<&str> =
                    stage.sounds().iter().filter(of_a_run).map(|s| if s.sfx == Sfx::Kick { "stamp" } else { "call" }).collect();
                if !heard.is_empty() || !due.is_empty() {
                    println!("{place:?} {seed} tick {}: {heard:?}", w.tick);
                }
                let count = |all: &[&str], what: &str| all.iter().filter(|x| **x == what).count();
                let faint = count(&due, "faint");
                let more = heard.len() as i32 - (due.len() - faint) as i32;
                assert!((0..=faint as i32).contains(&more), "{place:?} {seed} tick {}: {heard:?} for {due:?}", w.tick);
                assert!(faint > 0 || ["call", "stamp"].iter().all(|x| count(&heard, x) == count(&due, x)), "{heard:?} for {due:?}");
                warnings += heard.len();
            }
        }
    }
    println!("{runs} runs, {warnings} stamps and calls");
    assert!(runs >= 12 && warnings >= 3 * runs, "{runs} runs, {warnings} stamps and calls");
}

/// A phone's speaker gives little below 300 Hz.
#[test]
fn a_small_speaker_gives_enough_of_every_stamp_and_call() {
    for place in [Place::Fair, Place::Bath] {
        let bank = phone_at(place);
        for (parts, until) in [(Parts::ALL, WHOLE), (Parts::LEGS, LEGS)] {
            for (_, s) in warnings_of(parts, until).0 {
                let versions = bank.warnings(s.sfx, s.pitch);
                assert!(versions.len() > 1, "never the same one again");
                // As low as it may come out.
                for pitch in [s.pitch, 0.92, 1.0] {
                    for d in &versions {
                        let d: Vec<f32> = d.iter().copied().chain(std::iter::repeat_n(0.0, 4800)).collect();
                        let share = energy(&above(&d, 300.0 / pitch)) / energy(&d);
                        assert!(share >= 0.4, "{:?} at {pitch:.2}: {share:.2} above 300 Hz", s.sfx);
                    }
                }
            }
        }
    }
}

/// How loud a warning is above 300 Hz in its first 0.3 s, in dB, in the middle of forty: by itself, as a new player's phone has it.
pub(super) fn loud(place: Place, sfx: Sfx, gain: f32, pitch: f32) -> f64 {
    let mut phone = phone_at(place);
    phone.set_volumes(0.7, 0.9, 0.8);
    phone.watch();
    // The volumes come up at first.
    phone.render(1.0);
    for _ in 0..40 {
        phone.warn(sfx, gain, 0.0, pitch, 1.0);
        phone.render(0.6);
    }
    let one = |b| energy(&above(&phone.alone(b, 0.3).iter().map(|s| s[0]).collect::<Vec<f32>>(), 300.0));
    let mut all: Vec<f64> = phone.watched().begun.iter().map(one).collect();
    assert_eq!(all.len(), 40);
    all.sort_by(f64::total_cmp);
    10.0 * all[20].log10()
}

/// It used to squeak once, as it began. Whoever does not see it must be told as early and as loudly as then: by the first of them, not only by the call.
#[test]
fn it_is_as_loud_as_its_squeak_was_from_the_first_stamp_on() {
    for place in [Place::Fair, Place::Bath] {
        let squeak = loud(place, Sfx::Squeak, 0.8, 1.2);
        for (parts, until) in [(Parts::ALL, WHOLE), (Parts::LEGS, LEGS)] {
            // As asked for on the spot: how far off it is makes the same difference to all of them.
            let far = |s: &Sound| s.gain / near_of(parts);
            let all: Vec<(Sfx, f64)> =
                warnings_of(parts, until).0.iter().map(|(_, s)| (s.sfx, loud(place, s.sfx, far(s), s.pitch))).collect();
            println!("{place:?} {parts:?}: squeak {squeak:.1}, {all:.1?}");
            assert!(all[0].1 >= squeak, "{place:?} {parts:?}: {:.1} dB under the squeak", squeak - all[0].1);
            let stamps: Vec<f64> = all.iter().filter(|s| s.0 != Sfx::DrumHup).map(|s| s.1).collect();
            assert!(stamps.iter().all(|s| *s >= stamps[0] - 0.5), "{stamps:?}");
        }
    }
}

/// What distance leaves of a warning that a Rammer asks for here.
fn near_of(parts: Parts) -> f32 {
    let mut stage = Stage::new(library());
    let view = winding(parts, 0.0);
    let ear = stage.scene().camera.target;
    stage.frame(&view, &[], DT, &StageOptions::default());
    let p = &view.world.pieces[0];
    let far = (Vec3::new(p.pos.x, 0.4, p.pos.y) - ear).length();
    1.0 / (1.0 + (far / 9.0).powi(2))
}

/// The Drummer calls as he always has, with all six recordings: what is too low is left out for whoever is about to run, and nobody else's call changes.
#[test]
fn only_the_call_of_a_run_leaves_the_low_ones_out() {
    let bank = phone_at(Place::Fair);
    let pitches = |attack: AttackKind| -> Vec<f32> {
        let mut cues = Cues::default();
        let mut all = Vec::new();
        for n in 0..600 {
            cues.begin(Vec3::ZERO, 0.0, DT);
            if n % 60 == 0 {
                cues.wind_up(attack, Vec3::X);
            }
            all.extend(cues.sounds.iter().filter(|s| s.sfx == Sfx::DrumHup).map(|s| s.pitch));
        }
        assert!(all.len() >= 10);
        all
    };
    for attack in [AttackKind::Thump, AttackKind::Slam] {
        for pitch in pitches(attack) {
            assert_eq!(bank.warnings(Sfx::DrumHup, pitch).len(), 6, "{attack:?} at {pitch:.2}");
        }
    }
    for (parts, until) in [(Parts::ALL, WHOLE), (Parts::LEGS, LEGS)] {
        for (_, s) in warnings_of(parts, until).0.iter().filter(|s| s.1.sfx == Sfx::DrumHup) {
            // It comes out up to a twentieth higher or lower than it is asked for.
            for pitch in [s.pitch, CALL_AT * 0.95, CALL_AT * 1.05] {
                assert!(bank.warnings(Sfx::DrumHup, pitch).len() == 3, "{pitch:.2}");
            }
        }
    }
}

struct Line {
    lanes: Vec<Decal>,
    heads: Vec<Decal>,
}

fn line_of(view: &View, second_palette: bool, reduced_motion: bool) -> Line {
    let mut stage = Stage::new(library());
    stage.frame(view, &[], DT, &StageOptions { second_palette, reduced_motion, ..StageOptions::default() });
    let id = view.world.pieces[0].id;
    let all: Vec<Decal> = stage.signs().filter(|s| s.0 == id).flat_map(|s| s.1.iter().copied()).collect();
    let (heads, lanes) = all.into_iter().partition(|d| d.shape == DecalShape::Arrow);
    Line { lanes, heads }
}

/// Solid arrowheads on the line say that it stands: a shape, for whoever does not tell the colours apart.
#[test]
fn a_line_that_no_longer_turns_is_marked() {
    let turning = |t: f32| winding(Parts::ALL, t);
    for second in [false, true] {
        for t in [0.05, 0.5, 0.85] {
            assert!(!stands(&turning(t)) && line_of(&turning(t), second, false).heads.is_empty(), "{t}: it still turns");
        }
        let runs = |parts, t| posed(parts, Mind::Strike { attack: AttackKind::Ram, t, total: 1.5 });
        let standing = [
            turning(0.92),
            turning(1.35),
            winding(Parts::LEGS, 0.0),
            winding(Parts::LEGS, 0.9),
            runs(Parts::ALL, 0.0),
            runs(Parts::ALL, 0.5),
            runs(Parts::LEGS, 0.3),
        ];
        for view in standing {
            let what = format!("{:?}, {:?}", view.world.pieces[0].parts, view.world.pieces[0].mind);
            assert!(stands(&view), "{what}");
            let line = line_of(&view, second, false);
            let way = view.world.ways[0];
            let (from, to) = (way.points[0], way.points[1]);
            let (dir, long) = ((to - from).normalize(), from.distance(to));
            let gone = crate::signs::run(&way, view.world.tick).unwrap_or(0.0);
            assert!(line.heads.len() >= 2, "{what}: {} heads", line.heads.len());
            for h in &line.heads {
                let d = vec2(h.pos.x, h.pos.z) - from;
                assert!(d.perp_dot(dir).abs() < 1e-3, "{what}: beside the line");
                assert!(d.dot(dir) - h.size.x > gone - 0.01 && d.dot(dir) + h.size.x < long + 0.01, "{what}: {} of {long}", d.dot(dir));
                assert!(vec2(h.yaw.sin(), h.yaw.cos()).dot(dir) > 0.999 && h.size.x < way.half, "{what}: {h:?}");
                assert!(h.color[3] > 0.7, "{what}: faint");
            }
        }
    }
}

/// Where the line lies, how long and how wide it is does not change with the mark. It is stronger, flashes once, and that not with reduced motion.
#[test]
fn a_line_that_stands_is_stronger_and_flashes_once() {
    let place = |l: &[Decal]| -> Vec<(Vec3, f32, Vec2)> { l.iter().map(|d| (d.pos, d.yaw, d.size)).collect() };
    let strong = |l: &[Decal]| l.iter().map(|d| d.color[3]).fold(0.0, f32::max);
    for second in [false, true] {
        let before = line_of(&winding(Parts::ALL, 0.85), second, false).lanes;
        for reduced in [false, true] {
            let flash = line_of(&winding(Parts::ALL, 0.92), second, reduced).lanes;
            let after = line_of(&winding(Parts::ALL, 1.35), second, reduced).lanes;
            assert_eq!(place(&after), place(&before));
            assert!(strong(&after) > strong(&before) + 0.1, "{} {}", strong(&before), strong(&after));
            assert_eq!(flash.len() > after.len(), !reduced, "a flash, but not with reduced motion");
            // The flash too lies on the line and nowhere else.
            let lane = |d: &Decal| d.shape == DecalShape::Lane && d.size.y == before[0].size.y && d.size.x <= before[0].size.x * 2.0 + 1e-3;
            assert!(flash.iter().all(lane), "{flash:?}");
        }
    }
    // Once: a tenth of a second or two, and it is gone.
    let lit = |t: f32| line_of(&winding(Parts::ALL, t), false, false).lanes.len() > 2;
    let lights: Vec<bool> = (0..WHOLE).map(|n| lit(n as f32 * DT)).collect();
    let on = lights.iter().filter(|l| **l).count();
    let changes = lights.windows(2).filter(|w| w[0] != w[1]).count();
    assert!((6..=18).contains(&on) && changes == 2, "{on} pictures, {changes} changes");
}
