//! Whole runs of the Severending Try-out by scripted players, every tick of them looked at: nothing lost, every hit a touch, every line true, and
//! nothing ever at a standstill. `SEV_RUNS=300 … --test tryout_runs -- --nocapture --test-threads 1` prints the figures; without it there are fewer.
//! SEV_FROM=10000 starts at another seed.

mod common;
use common::{random_input, touch};
use glam::{vec2, Vec2};
use sev_sim::bot::Bot;
use sev_sim::cut::{radius_of, shape_of};
use sev_sim::rng::Rng;
use sev_sim::tune::{HIT_PAD, ROOM_MOST, SAMURAI_RADIUS, THROW_RADIUS};
use sev_sim::*;
use std::collections::{BTreeMap, BTreeSet};

/// How they play.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
enum Play {
    /// The capable one that the balance is measured with.
    Bot,
    /// Touches nothing.
    Still,
    /// Into the corner, and there it stays.
    Corner,
    /// The same, swinging at whatever comes.
    CornerSwing,
    /// Runs the round and never strikes.
    Runner,
    /// Always at the nearest one, always swinging.
    Swing,
    /// Random sticks and strokes.
    Sticks,
    /// Ten seconds of fighting, ten of running away.
    ComeAndGo,
}

struct Player {
    play: Play,
    bot: Bot,
    rng: Rng,
    input: PlayerInput,
}

impl Player {
    fn new(play: Play, seed: u64) -> Player {
        Player { play, bot: Bot::new(0, seed * 2, 20), rng: Rng::new(seed ^ 0x2222), input: PlayerInput::default() }
    }

    fn next(&mut self, w: &World) -> PlayerInput {
        const SWINGS: [Swing; 6] = [Swing::Left, Swing::Right, Swing::UpLeft, Swing::UpRight, Swing::DownLeft, Swing::DownRight];
        let me = &w.players[0];
        let there = w.pieces.iter().filter(|p| !matches!(p.mind, Mind::Arrive { .. }));
        let nearest = there.min_by(|a, b| a.pos.distance_squared(me.pos).total_cmp(&b.pos.distance_squared(me.pos)));
        let input = &mut self.input;
        let swing = |input: &mut PlayerInput, rng: &mut Rng| {
            input.action = None;
            if me.stance == Stance::Free {
                input.action_num += 1;
                let n = rng.below(8);
                input.action = Some(if n < 6 { Action::Slash(SWINGS[n]) } else { Action::Spin { clockwise: n == 6 } });
            }
        };
        let corner = (vec2(-30.0, 30.0) - me.pos).normalize_or_zero();
        match self.play {
            Play::Bot => *input = self.bot.input(w),
            Play::Still => {}
            Play::Corner => input.mv = corner,
            Play::CornerSwing => {
                input.mv = if me.pos.distance(vec2(-22.0, 15.0)) > 2.0 { corner } else { Vec2::ZERO };
                if nearest.is_some_and(|p| p.pos.distance(me.pos) < 3.0) {
                    swing(input, &mut self.rng);
                } else {
                    input.action = None;
                }
            }
            Play::Runner => *input = PlayerInput { mv: self.bot.input(w).mv, action: None, action_num: 0 },
            Play::Swing => {
                input.mv = nearest.map_or(Vec2::ZERO, |p| (p.pos - me.pos).clamp_length_max(1.0));
                swing(input, &mut self.rng);
            }
            Play::Sticks => {
                random_input(&mut self.rng, input);
            }
            Play::ComeAndGo => {
                if (w.score.ticks / (10 * TICK_HZ)).is_multiple_of(2) {
                    input.mv = nearest.map_or(Vec2::ZERO, |p| (p.pos - me.pos).clamp_length_max(1.0));
                    swing(input, &mut self.rng);
                } else {
                    (input.mv, input.action) = (self.bot.input(w).mv, None);
                }
            }
        }
        *input
    }
}

/// The longest of something, and where.
#[derive(Clone, Default, Debug)]
struct Most(f32, String);

impl Most {
    fn see(&mut self, v: f32, at: impl FnOnce() -> String) {
        if v > self.0 {
            *self = Most(v, at());
        }
    }
    fn with(&mut self, other: Most) {
        if other.0 > self.0 {
            *self = other;
        }
    }
}

/// What came of one run, or of many.
#[derive(Clone, Default, Debug)]
struct Told {
    runs: usize,
    secs: Vec<f32>,
    faults: Vec<String>,
    /// Hurts that would not have been any from where the blow began.
    elsewhere: usize,
    /// By what it was hurt or tripped.
    by: BTreeMap<String, usize>,
    ended_by: BTreeMap<String, usize>,
    crumbled: Vec<usize>,
    /// Pairs of legs cut in two, those that had been cut in two before, and pairs put together again.
    parted: usize,
    again: usize,
    paired: usize,
    joined_whole: usize,
    cuts: usize,
    bats: usize,
    /// Strokes that met something: cutting any of it, or none. Rows of ten and of twenty for nothing, and the longest.
    strokes: [usize; 2],
    rows: [usize; 2],
    longest_row: Most,
    /// Seconds until somebody whole was within 1.5 m, from when twenty loose parts lay within 5 m of the samurai and nobody whole was. Beside it
    /// how often that was never known: the run was over, or nobody stood any more.
    through: Vec<f32>,
    through_unknown: [usize; 2],
    /// Those later than 10 s: with somebody whole cut on the way before that, else with the heap left behind before that, else neither.
    through_late: [usize; 3],
    held: Most,
    slowest_through: Most,
    /// The same by the wording of 24 December, 22:10: whoever is cut on the way in has come through as well, and a heap that the samurai leaves
    /// first is counted apart: fewer than twenty about them, and 5 m from where they stood.
    heaps: Vec<f32>,
    heaps_left: usize,
    /// Parts on their way home: how many set out and arrived, how long that took, how many at once, how many came within 5 m of the samurai, and all
    /// their ticks.
    set_out: usize,
    arrived: Vec<f32>,
    out_most: usize,
    out_near: usize,
    out_ticks: usize,
    /// Ticks of whole ones, and of those without any arm, by minute.
    armless: [[usize; 2]; 10],
    /// Ticks at each limit, runs that ever got there, and all ticks: 12 up, 24 zombies, 40 small parts or more.
    at_limit: [usize; 3],
    ever: [usize; 3],
    ticks: usize,
    small_most: usize,
    pieces_most: usize,
    /// Crooked runs begun, how many bounced how often, how far from the line at most by number of bounces.
    runs_crooked: usize,
    bounced: [usize; 4],
    off_line: [f32; 4],
    broken_off: usize,
    /// Crooked runs that hurt, those of them after a bounce, and the seconds since the last bounce then.
    hits: usize,
    after_bounce: Vec<f32>,
    /// The least time from the first sight of a line until its runner hurt.
    soonest: Option<f32>,
    /// Standstills, in seconds.
    idle_blows: Most,
    /// The same while there was room for one more on their feet.
    idle_with_room: Most,
    bare: Most,
    rooted: Most,
    nobody_new: Most,
    nobody_new_with_room: Most,
    unattacked_early: Most,
    unattacked: Most,
    /// For each run the longest time without an attack begun, and how many of all such times were over 15 s.
    unattacked_by_run: Vec<f32>,
    /// The same with the first minute.
    unattacked_ever: Vec<f32>,
    /// When all 24 were there, how long each run went on from then, and the times between two getting up from then on.
    full_from: Vec<f32>,
    after_full: Vec<f32>,
    up_gaps: Vec<f32>,
    /// The Rammer's, by the marks of `rammer.md`.
    rammer: Rammed,
}

/// What Rammers did in one run, or in many.
#[derive(Clone, Default, Debug)]
struct Rammed {
    /// For each run: runs that whole ones began, all that was flung, slams that landed; and what hurt or tripped in all, and by a Rammer.
    charges: Vec<usize>,
    flung: Vec<usize>,
    slams: Vec<usize>,
    legs: usize,
    hurts: [usize; 2],
    /// What their runs ended against, and how much was flung in one, the most first.
    against: BTreeMap<String, usize>,
    at_once: [usize; 13],
    /// Metres off the line that stood, and the longest that one stood 4 to 11 m off with a clear way and did not begin.
    off_line: f32,
    idle: Most,
    idle_late: usize,
    /// Pushes by what flies, the furthest of them, and those cut short.
    pushes: usize,
    furthest: f32,
    short: usize,
    /// The furthest that they were put to where there is room, and moved beside that and their own step; and how far a line went past them besides.
    room: f32,
    besides: f32,
    past: f32,
    /// How many came, how many Rammers, and when the first did.
    came: [usize; 2],
    first: Vec<f32>,
    /// All that happened, as one number: to see whether the same runs play the same again.
    sum: u64,
}

impl Rammed {
    fn add(&mut self, o: Rammed) {
        self.charges.extend(o.charges);
        self.flung.extend(o.flung);
        self.slams.extend(o.slams);
        self.first.extend(o.first);
        o.against.into_iter().for_each(|(k, n)| *self.against.entry(k).or_default() += n);
        (0..13).for_each(|k| self.at_once[k] += o.at_once[k]);
        for k in 0..2 {
            self.hurts[k] += o.hurts[k];
            self.came[k] += o.came[k];
        }
        self.off_line = self.off_line.max(o.off_line);
        self.furthest = self.furthest.max(o.furthest);
        for (a, b) in [(&mut self.room, o.room), (&mut self.besides, o.besides), (&mut self.past, o.past)] {
            *a = a.max(b);
        }
        self.idle.with(o.idle);
        for (a, b) in
            [(&mut self.legs, o.legs), (&mut self.idle_late, o.idle_late), (&mut self.pushes, o.pushes), (&mut self.short, o.short)]
        {
            *a += b;
        }
        self.sum = self.sum.wrapping_add(o.sum);
    }

    fn tell(&mut self) {
        let share = |n: usize, of: usize| 100.0 * n as f32 / of.max(1) as f32;
        for v in [&mut self.charges, &mut self.flung, &mut self.slams] {
            v.sort_unstable();
        }
        self.first.sort_by(f32::total_cmp);
        let at = |v: &[usize], q: f32| v.get(((v.len().max(1) - 1) as f32 * q) as usize).copied().unwrap_or(0);
        let three = |v: &[usize]| format!("{} (a tenth {}, nine tenths {}, most {})", at(v, 0.5), at(v, 0.1), at(v, 0.9), at(v, 1.0));
        println!(
            "  RAMMER charges in the middle run {}, flung {}, slams {}; a slam in {} of {} runs; charges by legs {}",
            three(&self.charges),
            three(&self.flung),
            three(&self.slams),
            self.slams.iter().filter(|&&n| n > 0).count(),
            self.slams.len(),
            self.legs
        );
        println!(
            "  RAMMER hurt {} of {} times: {:.1} %; came {} of {}: {:.1} %, the first at {:.1} to {:.1} s",
            self.hurts[1],
            self.hurts[0],
            share(self.hurts[1], self.hurts[0]),
            self.came[1],
            self.came[0],
            share(self.came[1], self.came[0]),
            self.first.first().unwrap_or(&0.0),
            self.first.last().unwrap_or(&0.0)
        );
        println!(
            "  RAMMER off its line at most {:.5} m; ended {:?}; flung in one run {:?}; 4 to 11 m off and nothing done: {:.1} s ({}), over 12 s in {} runs",
            self.off_line, self.against, self.at_once, self.idle.0, self.idle.1, self.idle_late
        );
        println!(
            "  RAMMER pushes {}, {} of them cut short, {:.4} m at the most; the sum of all {:016x}",
            self.pushes, self.short, self.furthest, self.sum
        );
        println!(
            "  Put where there is room {:.2} m at the most in a tick, {:.2} m moved besides; a line past them by {:.2} m more than that",
            self.room, self.besides, self.past
        );
    }
}

fn winds_up(p: &Piece) -> bool {
    matches!(p.mind, Mind::WindUp { .. })
}

/// The bodies as they were, but these where they are now.
fn stepped_back<'a>(w: &World, before: &[Body], back: impl Iterator<Item = &'a Piece>) -> Vec<Body> {
    let mut bodies = before.to_vec();
    for now in back.filter_map(|p| Body::of(p, w.ground().arena)) {
        if let Some(b) = bodies.iter_mut().find(|b| b.id == now.id) {
            b.pos = now.pos;
        }
    }
    bodies
}

/// How far a samurai got in a tick that nothing accounts for, before room was made: from where the step accounts for, which is with whoever winds up
/// back where they had announced it if they have changed place, and as if alone if nobody has.
fn moved_besides(before_room: Vec2, accounted: Vec2) -> f32 {
    before_room.distance(accounted)
}

/// Whoever steps back pushes, and nobody else may: the same move is a fault with nobody there who steps back.
#[test]
fn only_whoever_steps_back_accounts_for_a_shove() {
    let (alone, pushed) = (vec2(0.0, 0.0), vec2(0.114, 0.0));
    assert!(moved_besides(pushed, vec2(0.1, 0.0)) < 0.1);
    // Nobody steps back, and somebody who steps the wrong way, however far.
    assert!(moved_besides(pushed, alone) > 0.1 && moved_besides(pushed, vec2(0.0, 0.114)) > 0.1);
    // Out by a push and back by making room: that they end where they would have alone excuses nothing.
    let (before_room, is) = (pushed, alone);
    assert!(before_room.distance(is) <= ROOM_MOST && moved_besides(before_room, alone) > 0.1);
}

/// Counts what Rammers do in a run, and says what they may not.
#[derive(Default)]
struct Watch {
    /// Everybody's line once it stands, and where they were on it last.
    lines: BTreeMap<PieceId, (ChargePath, Vec2)>,
    /// How much each has flung in the run it is in.
    flung: BTreeMap<PieceId, usize>,
    /// Ticks that each has stood there with a clear way.
    idle: BTreeMap<PieceId, u32>,
    /// How far the push under way has moved them, by way of how many ticks.
    push: Option<(f32, u32)>,
    last_push: Option<u32>,
}

impl Watch {
    /// After each step. `alone` is the samurai as the same step without anybody else would have left them. `accounted` is the same, but if whoever winds
    /// up has changed place in this tick, as it would have left them with those back in their place.
    fn see(
        &mut self,
        s: &Sim,
        (alone, accounted): (&Samurai, &Samurai),
        t: &mut Rammed,
        mut fault: impl FnMut(String),
        at: impl Fn(String) -> String,
    ) {
        let (w, ground, me) = (s.world(), s.world().ground(), &s.world().players[0]);
        let find = |id: PieceId| w.pieces.iter().find(|p| p.id == id);
        let up = w.pieces.iter().filter(|p| p.kind == ZombieKind::Rammer && p.shape == Shape::Whole).count();
        if up > 1 {
            fault(format!("{up} whole Rammers"));
        }
        if !geom::is_free(Arena::fair(), me.pos, 0.33) {
            fault(format!("the samurai is in a wall: {}", me.pos));
        }
        for e in s.events() {
            for b in format!("{e:?}{}", w.tick).bytes() {
                t.sum = (t.sum ^ b as u64).wrapping_mul(0x100000001b3);
            }
            match *e {
                Event::Arrive { kind, .. } => {
                    t.came[0] += 1;
                    t.came[1] += (kind == ZombieKind::Rammer) as usize;
                    if kind == ZombieKind::Rammer && t.first.is_empty() {
                        let when = w.tick as f32 * DT;
                        t.first.push(when);
                        if when < 35.0 {
                            fault(format!("the first Rammer after {when} s"));
                        }
                    }
                }
                Event::Strike { piece, attack: AttackKind::Ram } => {
                    let whole = find(piece).is_some_and(|p| p.shape == Shape::Whole);
                    t.charges[0] += whole as usize;
                    t.legs += !whole as usize;
                    self.flung.insert(piece, 0);
                }
                Event::Slammed { .. } => t.slams[0] += 1,
                Event::Flung { by, .. } => {
                    t.flung[0] += 1;
                    if let Some(n) = self.flung.get_mut(&by) {
                        *n += 1;
                    }
                }
                Event::RamOver { piece, against } => {
                    *t.against.entry(format!("{against:?}")).or_default() += 1;
                    let n = self.flung.remove(&piece).unwrap_or(0);
                    t.at_once[n.min(12)] += 1;
                    if n > 12 {
                        fault(format!("{n} flung in one run"));
                    }
                }
                Event::Shoved { .. } => {
                    t.pushes += 1;
                    if self.last_push.is_some_and(|l| w.tick - l < 30) {
                        fault("pushed twice within half a second".into());
                    }
                    self.last_push = Some(w.tick);
                }
                Event::Hurt { piece, .. } | Event::Tripped { piece, .. } => {
                    t.hurts[0] += 1;
                    let Some(p) = find(piece).filter(|p| p.kind == ZombieKind::Rammer) else { continue };
                    t.hurts[1] += 1;
                    let far = me.pos.distance(p.pos);
                    match p.mind {
                        Mind::Strike { attack: AttackKind::Ram, .. } => {
                            let wide = if p.shape == Shape::Whole { 0.9 } else { 0.8 };
                            if far > wide + 1e-3 || (me.pos - p.pos).dot(geom::dir(p.aim)) < -0.201 {
                                fault(format!("hurt by a run that did not touch, {far} m off"));
                            }
                        }
                        Mind::Strike { attack: AttackKind::Slam, .. } => {
                            let lands = s.events().iter().any(|e| matches!(e, Event::Slammed { piece, .. } if *piece == p.id));
                            if !lands || far > 2.5 || me.y > 0.0 {
                                fault(format!("hurt by a slam {far} m off, {} m up, landing: {lands}", me.y));
                            }
                        }
                        _ => {}
                    }
                }
                _ => {}
            }
        }
        // Moved by a push, tick by tick.
        let touches = |p: &Piece| {
            let big = matches!(p.shape, Shape::Whole | Shape::Upper | Shape::Legs);
            let reach = radius_of(p.shape) + SAMURAI_RADIUS + 0.2;
            big && p.pos.distance(me.pos).min(p.pos.distance(alone.pos)) < reach
        };
        // Whoever touches somebody, or would without that, is pushed by them as well: that is asked in `felt.rs`.
        let pressed = w.pieces.iter().any(touches);
        let moved = me.pos.distance(alone.pos);
        // But how far they are put where there is room has a limit, and what else moves them in a tick, a push and whoever steps aside, is little.
        let before_room = s.before_room()[0];
        let room = before_room.distance(me.pos);
        t.room = t.room.max(room);
        if room > ROOM_MOST + 1e-3 {
            fault(format!("moved {room} m to where there is room"));
        }
        let besides = moved_besides(before_room, accounted.pos);
        t.besides = t.besides.max(besides);
        if besides > 0.1 {
            fault(format!("moved {moved} m, {besides} m of it by nothing, and {room} m to where there is room"));
        }
        match &mut self.push {
            _ if pressed => {}
            Some((sum, ticks)) if moved > 1e-5 => {
                (*sum, *ticks) = (*sum + moved, *ticks + 1);
                if *sum > 0.6 + 1e-3 {
                    fault(format!("pushed {sum} m"));
                }
            }
            Some((sum, _)) => {
                (t.furthest, t.short) = (t.furthest.max(*sum), t.short + (*sum < 0.55) as usize);
                self.push = None;
            }
            None if moved > 1e-4 => fault(format!("moved {moved} m by nobody")),
            None => {}
        }
        if self.last_push == Some(w.tick) {
            self.push = Some((0.0, 0));
        }
        // Lines, and whoever stands about.
        let begun = w.score.seconds();
        let busy = w.pieces.iter().filter(|p| matches!(p.mind, Mind::WindUp { .. } | Mind::Strike { .. })).count();
        let taken = busy >= (2 + begun as usize / 90).min(4);
        for p in w.pieces.iter().filter(|p| p.kind == ZombieKind::Rammer) {
            let line = ram_of(p, ground);
            match (line, p.mind) {
                (Some(line), Mind::WindUp { .. }) if !line.stands => {
                    let to = (me.pos - p.pos).normalize_or_zero();
                    // It was pointed before room was made: by so much it may go past them since.
                    let past = geom::dir(p.aim).distance(to) * me.pos.distance(p.pos);
                    if geom::dir(p.aim).distance(to) > 0.01 && to != Vec2::ZERO {
                        t.past = t.past.max(past - room);
                        if !pressed || past > room + 0.01 {
                            fault(format!(
                                "its line points {} and not {to}, {past} m past them, who were moved {room} m",
                                geom::dir(p.aim)
                            ));
                        }
                    }
                }
                (Some(line), _) => {
                    let (shown, last) = self.lines.entry(p.id).or_insert((line.path, p.pos));
                    *last = p.pos;
                    let off = p.pos.distance(shown.at(line.gone).0);
                    t.off_line = t.off_line.max(off);
                    if off > 0.01 || *shown != line.path {
                        fault(format!("{off} m off its line, or another line: {p:?}"));
                    }
                }
                _ => {
                    if let (Some((shown, last)), Mind::Recover { t: 0.0, .. }) = (self.lines.get(&p.id), p.mind) {
                        // Over: at its end in the tick before, or a stall came in between.
                        let off = last.distance(shown.points()[1]);
                        let stall = s.events().contains(&Event::RamOver { piece: p.id, against: Against::Stall });
                        if off > 0.01 && !stall {
                            fault(format!("it stops {off} m before the end of its line"));
                        }
                    }
                    self.lines.remove(&p.id);
                }
            }
            let far = p.pos.distance(me.pos);
            let could = p.shape == Shape::Whole && p.mind == Mind::Roam && (4.0..=11.0).contains(&far) && ram_clear(p, me.pos, ground);
            let ticks = self.idle.entry(p.id).or_default();
            *ticks = if could { *ticks + !taken as u32 } else { 0 };
            let long = *ticks as f32 * DT;
            t.idle_late += (*ticks == 12 * TICK_HZ + 1) as usize;
            t.idle.see(long, || at(format!("{far:.1} m off")));
        }
    }
}

impl Told {
    fn add(&mut self, o: Told) {
        self.runs += o.runs;
        self.secs.extend(o.secs);
        self.faults.extend(o.faults);
        self.elsewhere += o.elsewhere;
        o.by.into_iter().for_each(|(k, n)| *self.by.entry(k).or_default() += n);
        o.ended_by.into_iter().for_each(|(k, n)| *self.ended_by.entry(k).or_default() += n);
        self.crumbled.extend(o.crumbled);
        for (a, b) in [
            (&mut self.parted, o.parted),
            (&mut self.again, o.again),
            (&mut self.paired, o.paired),
            (&mut self.joined_whole, o.joined_whole),
            (&mut self.cuts, o.cuts),
            (&mut self.bats, o.bats),
            (&mut self.ticks, o.ticks),
            (&mut self.runs_crooked, o.runs_crooked),
            (&mut self.broken_off, o.broken_off),
            (&mut self.hits, o.hits),
            (&mut self.heaps_left, o.heaps_left),
            (&mut self.set_out, o.set_out),
            (&mut self.out_near, o.out_near),
            (&mut self.out_ticks, o.out_ticks),
        ] {
            *a += b;
        }
        for k in 0..2 {
            self.strokes[k] += o.strokes[k];
            self.rows[k] += o.rows[k];
            self.through_unknown[k] += o.through_unknown[k];
        }
        for k in 0..3 {
            self.at_limit[k] += o.at_limit[k];
            self.ever[k] += o.ever[k];
        }
        for k in 0..4 {
            self.bounced[k] += o.bounced[k];
            self.off_line[k] = self.off_line[k].max(o.off_line[k]);
        }
        self.small_most = self.small_most.max(o.small_most);
        self.pieces_most = self.pieces_most.max(o.pieces_most);
        self.after_bounce.extend(o.after_bounce);
        self.soonest = [self.soonest, o.soonest].into_iter().flatten().reduce(f32::min);
        self.through.extend(o.through);
        self.heaps.extend(o.heaps);
        self.arrived.extend(o.arrived);
        self.out_most = self.out_most.max(o.out_most);
        for (a, b) in self.armless.iter_mut().zip(o.armless) {
            (a[0], a[1]) = (a[0] + b[0], a[1] + b[1]);
        }
        self.longest_row.with(o.longest_row);
        self.slowest_through.with(o.slowest_through);
        self.held.with(o.held);
        (0..3).for_each(|k| self.through_late[k] += o.through_late[k]);
        self.idle_blows.with(o.idle_blows);
        self.idle_with_room.with(o.idle_with_room);
        self.bare.with(o.bare);
        self.rooted.with(o.rooted);
        self.nobody_new.with(o.nobody_new);
        self.nobody_new_with_room.with(o.nobody_new_with_room);
        self.unattacked_early.with(o.unattacked_early);
        self.unattacked.with(o.unattacked);
        self.unattacked_by_run.extend(o.unattacked_by_run);
        self.unattacked_ever.extend(o.unattacked_ever);
        self.full_from.extend(o.full_from);
        self.after_full.extend(o.after_full);
        self.up_gaps.extend(o.up_gaps);
        self.rammer.add(o.rammer);
    }

    fn tell(&mut self, name: &str) {
        let share = |n: usize, of: usize| 100.0 * n as f32 / of.max(1) as f32;
        self.secs.sort_by(f32::total_cmp);
        self.after_bounce.sort_by(f32::total_cmp);
        let at = |v: &[f32], q: f32| v.get(((v.len().max(1) - 1) as f32 * q) as usize).copied().unwrap_or(0.0);
        println!("{name}: {} runs, {} hurts not from where the blow began", self.runs, self.elsewhere);
        let s = &self.secs;
        let (within, short) = (s.iter().filter(|&&t| (120.0..=240.0).contains(&t)).count(), s.iter().filter(|&&t| t < 60.0).count());
        println!(
            "  seconds: least {:.0}, a tenth {:.0}, a quarter {:.0}, median {:.0}, three quarters {:.0}, nine tenths {:.0}, most {:.0}; {within} within 2 to 4 minutes, {short} under one",
            at(s, 0.0), at(s, 0.1), at(s, 0.25), at(s, 0.5), at(s, 0.75), at(s, 0.9), at(s, 1.0)
        );
        let blows: usize = self.by.values().sum();
        let part = |what: &str| self.by.iter().filter(|(k, _)| k.contains(what)).map(|(_, n)| n).sum::<usize>();
        println!(
            "  hurt or tripped {blows} times: crooked legs {:.1} %, single legs {:.1} %; {:?}",
            share(part("LegCharge"), blows),
            share(part(" Leg "), blows),
            self.by
        );
        println!("  ended by {:?}", self.ended_by);
        let (some, all) = (self.crumbled.iter().filter(|&&n| n > 0).count(), self.crumbled.iter().sum::<usize>());
        let minutes = self.ticks as f32 * DT / 60.0;
        println!(
            "  crumbled {all} in {some} runs, {:.2} a minute, {} in one run at most",
            all as f32 / minutes,
            self.crumbled.iter().max().unwrap_or(&0)
        );
        for (k, what) in ["12 on their feet", "24 zombies", "40 small parts"].into_iter().enumerate() {
            println!("  {what}: ever in {} runs, {:.1} % of the time", self.ever[k], share(self.at_limit[k], self.ticks));
        }
        println!("  most pieces {}, most small parts {}", self.pieces_most, self.small_most);
        println!(
            "  cuts {}, blows that cut nothing {} ({:.0} %); pairs of legs cut in two {} ({:.2} a run), {} of them not for the first time; pairs put together again {}, got up {}",
            self.cuts, self.bats, share(self.bats, self.cuts + self.bats), self.parted, self.parted as f32 / self.runs.max(1) as f32, self.again, self.paired, self.joined_whole
        );
        println!(
            "  crooked runs {}, with 0, 1, 2, 3 bounces or more {:?}, off the line shown at most {:?} m, broken off {}",
            self.runs_crooked, self.bounced, self.off_line, self.broken_off
        );
        println!(
            "  of them {} hit ({:.1} %), {} after a bounce ({:.1} % of the hits), {:.2} s after it at the soonest, {:.2} in the middle; soonest hit {:.2} s after the line showed",
            self.hits, share(self.hits, self.runs_crooked), self.after_bounce.len(), share(self.after_bounce.len(), self.hits), at(&self.after_bounce, 0.0), at(&self.after_bounce, 0.5), self.soonest.unwrap_or(0.0)
        );
        println!(
            "  strokes that met something {}, for nothing {:.1} %; rows of ten for nothing {}, of twenty {}, longest {:.0} ({}); {:.0} minutes in all",
            self.strokes[0] + self.strokes[1], share(self.strokes[1], self.strokes[0] + self.strokes[1]), self.rows[0], self.rows[1], self.longest_row.0, self.longest_row.1, minutes
        );
        self.through.sort_by(f32::total_cmp);
        let h = &self.through;
        let late = |t: f32| h.iter().filter(|&&x| x > t).count();
        println!(
            "  twenty loose parts about and nobody whole near: {} times, somebody whole there within 10 s in {:.1} %, {} times later than 20 s; median {:.1}, slowest {:.1} s ({}); not known: {} at the end of the run, {} with nobody up",
            h.len(), share(h.len() - late(10.0), h.len()), late(20.0), at(h, 0.5), self.slowest_through.0, self.slowest_through.1, self.through_unknown[0], self.through_unknown[1]
        );
        let late = |t: f32| self.heaps.iter().filter(|&&x| x > t).count();
        println!(
            "  the same, cut on the way in counted as there: {} times, within 10 s in {:.2} %, {} later than 20 s; left before that {}",
            self.heaps.len(),
            share(self.heaps.len() - late(10.0), self.heaps.len()),
            late(20.0),
            self.heaps_left
        );
        self.arrived.sort_by(f32::total_cmp);
        println!(
            "  set out for home {:.1} a minute, arrived {:.1}, after {:.1} s in the middle, {:.1} at the latest; at once {} at the most, {:.2} on average; within 5 m of the samurai {:.0} % of them",
            self.set_out as f32 / minutes, self.arrived.len() as f32 / minutes, at(&self.arrived, 0.5), at(&self.arrived, 1.0), self.out_most, self.out_ticks as f32 / self.ticks.max(1) as f32, share(self.out_near, self.set_out)
        );
        println!("  whole ones without any arm, by minute: {:.1?} %", self.armless.map(|a| share(a[1], a[0])));
        let l = self.through_late;
        println!(
            "  of those later than 10 s: {} with a whole one cut on the way in, {} with the heap left behind, {} neither: {:.1} s ({})",
            l[0], l[1], l[2], self.held.0, self.held.1
        );
        for (what, m) in [
            ("blows land and nothing changes", &self.idle_blows),
            ("blows in vain with room for one", &self.idle_with_room),
            ("nobody on their feet", &self.bare),
            ("on one spot with nobody near", &self.rooted),
            ("nobody new or got up", &self.nobody_new),
            ("the same with room for one", &self.nobody_new_with_room),
            ("no attack begun in the first minute", &self.unattacked_early),
            ("no attack begun after that", &self.unattacked),
        ] {
            println!("  longest {what}: {:.1} s ({})", m.0, m.1);
        }
        for v in [&mut self.unattacked_by_run, &mut self.unattacked_ever, &mut self.full_from, &mut self.after_full, &mut self.up_gaps] {
            v.sort_by(f32::total_cmp);
        }
        let (u, e, g) = (&self.unattacked_by_run, &self.unattacked_ever, &self.up_gaps);
        println!(
            "  longest without an attack begun after the first minute, by run: median {:.1}, nine tenths {:.1}, most {:.1} s; over 15 s in {} runs; with the first minute: median {:.1}, most {:.1} s",
            at(u, 0.5),
            at(u, 0.9),
            at(u, 1.0),
            u.iter().filter(|&&t| t > 15.0).count(),
            at(e, 0.5),
            at(e, 1.0)
        );
        println!(
            "  all 24 there in {} runs, from {:.0} s (median; soonest {:.0}), and {:.0} s to play from then; somebody gets up every {:.1} s then (median), nine tenths within {:.1}, longest {:.1}, {} times over 20",
            self.full_from.len(), at(&self.full_from, 0.5), at(&self.full_from, 0.0), at(&self.after_full, 0.5), at(g, 0.5), at(g, 0.9), at(g, 1.0), g.iter().filter(|&&t| t > 20.0).count()
        );
        self.rammer.tell();
        for f in self.faults.iter().take(5) {
            println!("  FAULT {f}");
        }
    }
}

/// A crooked run as it was first shown.
struct Shown {
    path: ChargePath,
    since: u32,
    struck: bool,
    last_bounce: u32,
    bounces: usize,
    ran: bool,
}

/// One run. With `immortal` nobody ever falls, for `most` seconds.
fn play(how: Play, seed: u64, immortal: bool, most: u32) -> Told {
    let mut s = Sim::new(RunConfig { seed, scenario: Scenario::Run, ..RunConfig::default() });
    let mut player = Player::new(how, seed);
    let mut t = Told { runs: 1, crumbled: vec![0], ..Told::default() };
    (t.rammer.charges, t.rammer.flung, t.rammer.slams) = (vec![0], vec![0], vec![0]);
    let mut watch = Watch::default();
    let mut shown: BTreeMap<PieceId, Shown> = BTreeMap::new();
    let mut spots: BTreeMap<PieceId, (Vec2, u32)> = BTreeMap::new();
    let mut parted: BTreeSet<PieceId> = BTreeSet::new();
    let (mut came, mut before) = (0usize, BTreeMap::<PieceId, Piece>::new());
    // The stroke under way: what it has cut and what it has only knocked away; and how many in a row were for nothing.
    let (mut stroke, mut row) = ((0usize, 0usize), 0usize);
    // Since when, and whether in the first 10 s a whole one was cut or there was no heap any more.
    let mut heap: Option<(u32, bool, bool)> = None;
    let mut longest_ever = 0.0f32;
    // By the wording of 22:10: since when, and where the samurai stood. Those on their way home: since when, and whether they came near. When a blade
    // or a stall last went at a piece.
    let mut heaped: Option<(u32, Vec2)> = None;
    let mut out: BTreeMap<PieceId, (u32, PieceId, bool)> = BTreeMap::new();
    // And when they stopped.
    let mut stopped: BTreeMap<PieceId, u32> = BTreeMap::new();
    let (mut struck, mut cut_at) = (BTreeMap::<PieceId, u32>::new(), BTreeMap::<PieceId, u32>::new());
    let (mut attacked, mut longest, mut full, mut got_up) = (0u32, 0.0f32, None::<u32>, 0u32);
    // When something last changed, and the first blow since; when anybody last stood, came or got up, or there was no room for it.
    let (mut changed, mut first_blow, mut stood, mut fresh, mut roomless) = (0u32, None::<u32>, 0u32, 0u32, 0u32);
    // To look at one: SEV_TRACE="Bot 6 200 240", from one second to another.
    let trace = std::env::var("SEV_TRACE").ok().and_then(|t| {
        let t: Vec<&str> = t.split(' ').collect();
        let at = |k: usize| t.get(k).and_then(|n| n.parse::<u32>().ok()).unwrap_or(0) * TICK_HZ;
        (t[0] == format!("{how:?}") && t.get(1).is_some_and(|n| n.parse() == Ok(seed))).then(|| (at(2), at(3)))
    });
    while s.world().over.is_none() && s.world().tick < most * TICK_HZ {
        if immortal {
            s.world_mut().players[0].balance = 3;
        }
        let input = player.next(s.world());
        let mut alone = s.world().players[0].clone();
        let bodies_before: Vec<Body> = s.world().pieces.iter().filter_map(|p| Body::of(p, s.world().ground().arena)).collect();
        let mut bodies = bodies_before.clone();
        let (mut beside, ground) = (alone.clone(), s.world().ground());
        step_among(&mut alone, &input, ground, &mut bodies, &mut Vec::new(), 0);
        let wound_up: Vec<(PieceId, Vec2)> = s.world().pieces.iter().filter(|p| winds_up(p)).map(|p| (p.id, p.pos)).collect();
        s.step(&[input]);
        // The same, but whoever winds up is back where they announced it already: they go there before the samurai moves, and push them on their way.
        let back = s.world().pieces.iter().filter(|p| winds_up(p) && wound_up.iter().any(|o| o.0 == p.id));
        let stepped = back.clone().any(|p| wound_up.iter().any(|o| o.0 == p.id && o.1.distance(p.pos) > 1e-5));
        let mut bodies = stepped_back(s.world(), &bodies_before, back);
        step_among(&mut beside, &input, ground, &mut bodies, &mut Vec::new(), 0);
        let w = s.world();
        let tick = w.tick;
        let at = |what: String| format!("{how:?} seed {seed} at {:.1} s: {what}", tick as f32 * DT);
        let accounted = if stepped { &beside } else { &alone };
        watch.see(&s, (&alone, accounted), &mut t.rammer, |what| t.faults.push(at(what)), at);
        let me = &w.players[0];

        if trace.is_some_and(|(from, to)| (from..to).contains(&tick)) && tick.is_multiple_of(TICK_HZ) {
            let count = |shape| w.pieces.iter().filter(|p| p.shape == shape).count();
            let far = |shape: Shape| {
                let mut d: Vec<f32> = w.pieces.iter().filter(|p| p.shape == shape).map(|p| p.pos.distance(me.pos)).collect();
                d.sort_by(f32::total_cmp);
                d.iter().map(|d| format!("{d:.0}")).collect::<Vec<_>>().join(" ")
            };
            let bats = s.events().iter().filter(|e| matches!(e, Event::Bat { .. })).count();
            println!(
                "{:.0} s: {up_now} up, torsos {}, pairs {}, legs {}, off to mend {:?}; torsos at {}; pairs at {}; legs at {}; {bats}",
                tick as f32 * DT,
                count(Shape::Upper),
                count(Shape::Legs),
                count(Shape::Leg),
                s.backing_off().map(|b| b.1 as u8).collect::<Vec<_>>(),
                far(Shape::Upper),
                far(Shape::Legs),
                far(Shape::Leg),
                up_now = count(Shape::Whole),
            );
        }

        // What there is of each zombie, and what has crumbled of it, make one whole; and there are as many heads as have come.
        let mut sum: BTreeMap<PieceId, u16> = BTreeMap::new();
        for p in &w.pieces {
            let mask = sum.entry(p.origin).or_default();
            if *mask & p.parts.singly().0 != 0 {
                t.faults.push(at(format!("a part twice: {p:?}")));
            }
            *mask |= p.parts.singly().0;
            if p.parts != p.parts.tidy() || p.shape != shape_of(p.parts) || p.parts == Parts::default() {
                t.faults.push(at(format!("not written as it should be: {p:?}")));
            }
            let r = radius_of(p.shape);
            // What a Lobber has thrown is over everything.
            let inside = geom::is_free(Arena::fair(), p.pos, r - 0.02) || matches!(p.mind, Mind::Thrown { .. });
            if !inside || !p.pos.is_finite() || !p.vel.is_finite() || !p.yaw.is_finite() {
                t.faults.push(at(format!("in a wall: {p:?}")));
            }
        }
        came += s.events().iter().filter(|e| matches!(e, Event::Arrive { .. })).count();
        let heads = w.pieces.iter().filter(|p| p.parts.has(Parts::HEAD_TORSO)).count();
        if heads != came || sum.len() != came {
            t.faults.push(at(format!("{heads} heads, {} zombies, {came} came", sum.len())));
        }
        for (&origin, &mask) in &sum {
            let gone = s.crumbled(origin).0;
            if mask & gone != 0
                || mask | gone != Parts::ALL.singly().0
                || Parts(gone).singly().any(Parts::HEAD_TORSO.with(Parts::LEGS).singly())
            {
                t.faults.push(at(format!("zombie {origin}: {mask:b} here, {gone:b} crumbled")));
            }
        }

        // Legs are never changed for another kind's, so no pair is ever of two.
        for p in w.pieces.iter().filter(|p| p.parts.singly().any(Parts::LEGS.singly()) && p.shape != Shape::Whole) {
            let head = w.pieces.iter().find(|h| h.origin == p.origin && h.parts.has(Parts::HEAD_TORSO));
            if head.is_none_or(|h| h.kind != p.kind) {
                t.faults.push(at(format!("legs of another kind: {p:?} of {head:?}")));
            }
        }

        // The limits.
        let up = w.pieces.iter().filter(|p| p.shape == Shape::Whole).count();
        let small: Vec<&Piece> = w.pieces.iter().filter(|p| !matches!(p.shape, Shape::Whole | Shape::Upper | Shape::Legs)).collect();
        let crooked = w.pieces.iter().filter(|p| charge_of(p, w.ground()).is_some()).count();
        // Crumbling comes before thinking: whatever was attacking then may have ended it in the same tick.
        let busy = |p: &Piece| matches!(p.mind, Mind::WindUp { .. } | Mind::Strike { .. });
        let homeward: Vec<(PieceId, PieceId)> = s.homeward().collect();
        for e in s.events() {
            match *e {
                Event::Cut { kept, loose, .. } => {
                    struck.extend([(kept, tick), (loose, tick)]);
                    cut_at.extend([(kept, tick), (loose, tick)]);
                }
                Event::Bat { piece, .. } | Event::Flung { piece, .. } => _ = struck.insert(piece, tick),
                Event::StallDown { .. } => struck.extend(w.pieces.iter().map(|p| (p.id, tick))),
                _ => {}
            }
        }
        // Whoever has stopped being on its way, for whatever reason, has lain since then: for two seconds nothing may take it.
        stopped.extend(out.keys().filter(|id| !homeward.iter().any(|h| h.0 == **id)).map(|&id| (id, tick)));
        // The same for what a Lobber is after, has or has thrown, until two seconds after that is down.
        stopped.extend(s.loads().map(|l| (l.1, tick)));
        stopped.extend(w.pieces.iter().filter(|p| matches!(p.mind, Mind::Thrown { .. })).map(|p| (p.id, tick)));
        // Nobody knows from outside which were struck on their way: so only what nothing has gone at for a while.
        let long = |t: Option<&u32>| t.is_none_or(|t| tick - t > 2 * TICK_HZ);
        let lies = |p: &Piece| long(struck.get(&p.id)) && long(stopped.get(&p.id)) && !homeward.iter().any(|h| h.0 == p.id);
        let takeable = small.iter().any(|p| p.shape != Shape::Leg && !busy(p) && !before.get(&p.id).is_some_and(busy) && lies(p));
        if up > 12 || heads > 24 || crooked > 2 || small.len() > 56 && takeable || w.pieces.len() > 180 {
            t.faults.push(at(format!("{up} up, {heads} zombies, {crooked} crooked, {} small", small.len())));
        }
        // On their way home.
        t.out_most = t.out_most.max(homeward.len());
        t.out_ticks += homeward.len();
        out.retain(|id, (since, home, near)| {
            if homeward.iter().any(|h| h.0 == *id) {
                return true;
            }
            t.set_out += 1;
            t.out_near += *near as usize;
            if !w.pieces.iter().any(|p| p.id == *id) && s.events().contains(&Event::Joined { piece: *home }) {
                t.arrived.push((tick - *since) as f32 * DT);
            }
            false
        });
        for &(id, home) in &homeward {
            let Some(p) = small.iter().find(|p| p.id == id).filter(|p| !busy(p)) else {
                t.faults.push(at(format!("{id} is on its way home, and is not there or attacks")));
                continue;
            };
            let way = out.entry(id).or_insert((tick, home, false));
            way.1 = home;
            way.2 |= p.pos.distance(me.pos) < 5.0;
        }
        for p in w.pieces.iter().filter(|p| p.shape == Shape::Whole) {
            let minute = &mut t.armless[(tick / (60 * TICK_HZ)).min(9) as usize];
            minute[0] += 1;
            minute[1] += !p.parts.any(Parts::ARM_L.with(Parts::ARM_R)) as usize;
        }
        for (k, there) in [up >= 12, heads >= 24, small.len() >= 40].into_iter().enumerate() {
            t.at_limit[k] += there as usize;
            t.ever[k] |= there as usize;
        }
        (t.small_most, t.pieces_most) = (t.small_most.max(small.len()), t.pieces_most.max(w.pieces.len()));
        t.ticks += 1;
        if heads >= 24 && full.is_none() {
            (full, got_up) = (Some(tick), tick);
            t.full_from.push(tick as f32 * DT);
        }
        if came == 0 || s.events().iter().any(|e| matches!(e, Event::WindUp { .. })) {
            attacked = tick;
        }
        longest_ever = longest_ever.max((tick - attacked) as f32 * DT);
        if tick < 60 * TICK_HZ {
            t.unattacked_early.see((tick - attacked) as f32 * DT, || at(format!("{up} up, {heads} zombies")));
        } else {
            longest = longest.max((tick - attacked) as f32 * DT);
            t.unattacked.see((tick - attacked) as f32 * DT, || at(format!("{up} up, {heads} zombies")));
        }

        // Lines as they are shown and ways as they are run.
        for p in &w.pieces {
            let Some(charge) = charge_of(p, w.ground()) else { continue };
            if matches!(p.mind, Mind::WindUp { t, .. } if t == 0.0) {
                shown.insert(p.id, Shown { path: charge.path, since: tick, struck: false, last_bounce: 0, bounces: 0, ran: false });
                t.runs_crooked += 1;
                continue;
            }
            let Some(run) = shown.get_mut(&p.id) else {
                t.faults.push(at(format!("a crooked run that nobody saw begin: {p:?}")));
                continue;
            };
            if run.path != charge.path {
                t.faults.push(at(format!("the line has changed: {p:?}")));
            }
            let (mut passed, mut long) = (0, 0.0);
            for w in run.path.points().windows(2) {
                long += w[0].distance(w[1]);
                passed += (long <= charge.gone) as usize;
            }
            let passed = passed.min(run.path.points().len() - 2);
            if passed > run.bounces {
                (run.bounces, run.last_bounce) = (passed, tick);
            }
            run.ran |= charge.gone > 0.0;
            let off = p.pos.distance(run.path.at(charge.gone).0);
            t.off_line[passed.min(3)] = t.off_line[passed.min(3)].max(off);
        }
        // Over: where the line ends, unless something came in between.
        shown.retain(|id, run| {
            let now = w.pieces.iter().find(|p| p.id == *id);
            if now.is_some_and(|p| charge_of(p, w.ground()).is_some()) {
                return true;
            }
            t.bounced[run.bounces.min(3)] += run.ran as usize;
            match now {
                Some(p) if run.ran && matches!(p.mind, Mind::Recover { .. }) => {
                    let off = p.pos.distance(*run.path.points().last().unwrap());
                    if off > 0.05 {
                        t.broken_off += 1;
                    }
                }
                _ => t.broken_off += 1,
            }
            false
        });

        // Blows, cuts and joins.
        let mut any = false;
        for e in s.events() {
            match *e {
                Event::Cut { seam, kept, loose, .. } => {
                    any = true;
                    t.cuts += 1;
                    if seam == Seam::Hips {
                        t.parted += 1;
                        t.again += !parted.insert(kept) as usize;
                    } else if seam == Seam::Waist && parted.remove(&kept) {
                        parted.insert(loose);
                    }
                }
                Event::Bat { .. } => {
                    t.bats += 1;
                    first_blow = first_blow.or(Some(tick));
                }
                Event::Joined { piece } => {
                    any = true;
                    let shape = w.pieces.iter().find(|p| p.id == piece).map(|p| p.shape);
                    t.paired += (shape == Some(Shape::Legs)) as usize;
                    let kind = w.pieces.iter().find(|p| p.id == piece).map(|p| p.kind);
                    let legs = |p: &&Piece| p.parts.singly().any(Parts::LEGS.singly()) && p.shape != Shape::Whole;
                    let part = before.values().filter(legs).find(|q| q.id != piece && !w.pieces.iter().any(|p| p.id == q.id));
                    let joins = s.events().iter().filter(|e| matches!(e, Event::Joined { .. })).count();
                    if joins == 1 && part.is_some_and(|q| Some(q.kind) != kind) {
                        t.faults.push(at(format!("{part:?} on a {kind:?}")));
                    }
                    // Whoever was whole already has only been given an arm.
                    if shape == Some(Shape::Whole) && before.get(&piece).is_none_or(|p| p.shape != Shape::Whole) {
                        t.joined_whole += 1;
                        fresh = tick;
                        if full.is_some() {
                            t.up_gaps.push((tick - got_up) as f32 * DT);
                            got_up = tick;
                        }
                        // Its legs, whichever pair that was.
                        let gone = before.values().find(|q| q.shape == Shape::Legs && !w.pieces.iter().any(|p| p.id == q.id));
                        if gone.is_some_and(|q| parted.remove(&q.id)) {
                            parted.insert(piece);
                        }
                    }
                }
                Event::Arrive { .. } => (any, fresh) = (true, tick),
                Event::Crumbled { piece, .. } => {
                    any = true;
                    t.crumbled[0] += 1;
                    if !before.get(&piece).is_none_or(|p| matches!(p.shape, Shape::Arm | Shape::Hand | Shape::Sleeve)) {
                        t.faults.push(at(format!("crumbled: {:?}", before.get(&piece))));
                    }
                    if cut_at.get(&piece).is_some_and(|t| tick - t < 2 * TICK_HZ) {
                        t.faults.push(at("crumbled within 2 s of a cut".into()));
                    }
                }
                Event::Hurt { piece, .. } | Event::Tripped { piece, .. } => {
                    let Some(p) = w.pieces.iter().find(|p| p.id == piece) else {
                        t.faults.push(at("hurt by nobody".into()));
                        continue;
                    };
                    // What a Lobber threw has come down in this very tick: on whoever is in its circle.
                    let fell = s.events().iter().find_map(|e| match e {
                        Event::CameDown { piece: p, pos } if *p == piece => Some(*pos),
                        _ => None,
                    });
                    if let Some(fell) = fell {
                        if me.pos.distance(fell) > THROW_RADIUS + 1e-2 {
                            t.faults.push(at(format!("hurt outside its circle: {p:?}")));
                        }
                        continue;
                    }
                    let Mind::Strike { attack, .. } = p.mind else {
                        t.faults.push(at(format!("hurt by somebody at rest: {p:?}")));
                        continue;
                    };
                    *t.by.entry(format!("{:?} {:?} {attack:?}", p.kind, p.shape)).or_default() += 1;
                    if homeward.iter().any(|h| h.0 == piece) {
                        t.faults.push(at(format!("hurt by one on its way home: {p:?}")));
                    }
                    let d = me.pos - p.pos;
                    let ahead = d.dot(geom::dir(p.yaw)) >= -HIT_PAD - 1e-3;
                    if is_charge(attack) && attack != AttackKind::Ram && (d.length() > radius_of(p.shape) + SAMURAI_RADIUS + 1e-3 || !ahead)
                    {
                        t.faults.push(at(format!("hurt by a charge that did not touch: {p:?}")));
                    }
                    if attack == AttackKind::Swat && !p.parts.any(Parts::ARM_L.with(Parts::ARM_R)) {
                        t.faults.push(at(format!("hurt by a swat without an arm: {p:?}")));
                    }
                    let whole_head = attack == AttackKind::Headbutt && p.shape == Shape::Whole;
                    if whole_head && d.length() > radius_of(p.shape) + SAMURAI_RADIUS + 1e-3 {
                        t.faults.push(at(format!("hurt by a head that did not touch: {p:?}")));
                    }
                    if !is_charge(attack) && attack != AttackKind::Slam {
                        // Where the body and its arm are drawn. Until 27 December 2026 it was asked from where the blow began.
                        if !touch::touches(p, w, touch::drawn_from(p), me.pos) {
                            t.faults.push(at(format!("hurt by a blow that did not touch: {p:?}")));
                        }
                        let shape = attack_shape(attack, p.kind).1;
                        t.elsewhere += !mind::footprint_hits(shape, vec2(p.timer, p.timer2), p.aim, me.pos, f32::MAX) as usize;
                    }
                    if let Some(run) = shown.get_mut(&piece) {
                        if run.struck {
                            t.faults.push(at(format!("hurt twice by one charge: {p:?}")));
                        }
                        run.struck = true;
                        t.hits += 1;
                        let after = (tick - run.since) as f32 * DT;
                        t.soonest = Some(t.soonest.map_or(after, |s| s.min(after)));
                        if after < 0.9 {
                            t.faults.push(at(format!("hurt {after} s after the line showed")));
                        }
                        if run.bounces > 0 {
                            t.after_bounce.push((tick - run.last_bounce) as f32 * DT);
                        }
                    }
                }
                _ => {}
            }
        }

        // Strokes for nothing: those that meet something and cut nothing. One that meets nothing counts neither way.
        for e in s.events() {
            match e {
                Event::SwingStart { .. } => {
                    match stroke {
                        (0, 0) => {}
                        (0, _) => {
                            (row, t.strokes[1]) = (row + 1, t.strokes[1] + 1);
                            t.rows[0] += (row == 10) as usize;
                            t.rows[1] += (row == 20) as usize;
                            t.longest_row.see(row as f32, || at(String::new()));
                        }
                        _ => (row, t.strokes[0]) = (0, t.strokes[0] + 1),
                    }
                    stroke = (0, 0);
                }
                Event::Cut { .. } => stroke.0 += 1,
                Event::Bat { .. } => stroke.1 += 1,
                _ => {}
            }
        }
        // Whole ones get through a heap.
        let near = |far: f32, whole: bool| {
            let of = w.pieces.iter().filter(|p| (p.shape == Shape::Whole) == whole && !matches!(p.mind, Mind::Arrive { .. }));
            of.filter(|p| p.pos.distance(me.pos) <= far).count()
        };
        let hewn = |e: &Event| matches!(e, Event::Cut { kept, .. } if before.get(kept).is_some_and(|p| p.shape == Shape::Whole));
        if let Some((_, cut, left)) = heap.as_mut().filter(|h| tick - h.0 <= 10 * TICK_HZ) {
            *cut |= s.events().iter().any(hewn);
            *left |= near(5.0, false) < 20;
        }
        if near(1.5, true) > 0 {
            if let Some((since, cut, left)) = heap.take() {
                let took = (tick - since) as f32 * DT;
                t.through.push(took);
                t.slowest_through.see(took, || at(format!("{up} up")));
                if took > 10.0 {
                    t.through_late[if cut { 0 } else { 2 - left as usize }] += 1;
                    if !cut && !left {
                        t.held.see(took, || at(format!("{up} up")));
                    }
                }
            }
        } else if heap.is_some() && near(f32::MAX, true) == 0 {
            heap = None;
            t.through_unknown[1] += 1;
        } else if heap.is_none() && near(5.0, false) >= 20 && near(f32::MAX, true) > 0 {
            heap = Some((tick, false, false));
        }

        let hewn = s.events().iter().any(hewn);
        if let Some((since, from)) = heaped {
            if near(1.5, true) > 0 || hewn {
                t.heaps.push((tick - since) as f32 * DT);
                heaped = None;
            } else if near(5.0, false) < 20 && me.pos.distance(from) > 5.0 || near(f32::MAX, true) == 0 {
                t.heaps_left += (near(f32::MAX, true) > 0) as usize;
                heaped = None;
            }
        } else if near(5.0, false) >= 20 && near(1.5, true) == 0 && near(f32::MAX, true) > 0 {
            heaped = Some((tick, me.pos));
        }

        // Standstills.
        if any {
            (changed, first_blow) = (tick, None);
        }
        if let Some(first) = first_blow.filter(|_| s.events().iter().any(|e| matches!(e, Event::Bat { .. }))) {
            t.idle_blows.see((tick - first.max(changed)) as f32 * DT, || at(format!("{up} up, {heads} zombies")));
            t.idle_with_room.see((tick - first.max(changed).max(roomless)) as f32 * DT, || at(format!("{up} up, {heads} zombies")));
        }
        if up > 0 || came == 0 {
            stood = tick;
        }
        if came == 0 {
            fresh = tick;
        }
        if up >= 12 {
            roomless = tick;
        }
        t.bare.see((tick - stood) as f32 * DT, || at(format!("{} pieces", w.pieces.len())));
        t.nobody_new.see((tick - fresh) as f32 * DT, || at(format!("{up} up, {heads} zombies")));
        t.nobody_new_with_room.see((tick - fresh.max(roomless)) as f32 * DT, || at(format!("{up} up, {heads} zombies")));
        for p in &w.pieces {
            let spot = spots.entry(p.id).or_insert((p.pos, tick));
            // With the samurai beside it there is a reason to stay.
            if p.pos.distance(spot.0) > 0.5 || p.pos.distance(me.pos) < 5.0 {
                *spot = (p.pos, tick);
            }
            t.rooted.see((tick - spot.1) as f32 * DT, || at(format!("{p:?}")));
        }
        spots.retain(|id, _| w.pieces.iter().any(|p| p.id == *id));
        before = w.pieces.iter().map(|p| (p.id, p.clone())).collect();
        if t.faults.len() > 20 {
            break;
        }
    }
    t.secs.push(s.world().tick as f32 * DT);
    t.unattacked_by_run.push(longest);
    t.unattacked_ever.push(longest_ever);
    if let Some(took) = heaped.map(|h| (s.world().tick - h.0) as f32 * DT).filter(|t| *t > 10.0) {
        t.heaps.push(took);
    }
    if let Some((since, cut, left)) = heap {
        // Long enough to know that it was too long.
        let took = (s.world().tick - since) as f32 * DT;
        if took > 10.0 {
            t.through.push(took);
            t.slowest_through.see(took, || format!("{how:?} seed {seed}, still not at the end"));
            t.through_late[if cut { 0 } else { 2 - left as usize }] += 1;
        } else {
            t.through_unknown[0] += 1;
        }
    }
    if let Some(full) = full {
        t.after_full.push((s.world().tick - full) as f32 * DT);
        t.up_gaps.push((s.world().tick - got_up) as f32 * DT);
    }
    if let Some(End::Fell(b)) = s.world().over {
        *t.ended_by.entry(format!("{:?} {:?} {:?}", b.kind, b.shape, b.attack)).or_default() += 1;
    }
    t
}

/// Two at a time, as this machine has others to serve, or SEV_HANDS.
fn many(how: Play, seeds: u64, immortal: bool, most: u32) -> Told {
    let hands = std::env::var("SEV_HANDS").ok().and_then(|n| n.parse().ok()).unwrap_or(2).max(1);
    let parts: Vec<Told> = std::thread::scope(|scope| {
        let from = std::env::var("SEV_FROM").ok().and_then(|n| n.parse().ok()).unwrap_or(0);
        let hand =
            |k: u64| move || (from..from + seeds).filter(|s| s % hands == k).map(|s| play(how, s, immortal, most)).collect::<Vec<_>>();
        let hands: Vec<_> = (0..hands).map(|k| scope.spawn(hand(k))).collect();
        hands.into_iter().flat_map(|h| h.join().unwrap()).collect()
    });
    let mut all = Told::default();
    parts.into_iter().for_each(|p| all.add(p));
    all
}

fn seeds(few: u64) -> u64 {
    std::env::var("SEV_RUNS").ok().and_then(|n| n.parse().ok()).unwrap_or(few)
}

/// As it is played to last: for ten minutes at most.
#[test]
fn runs_as_they_are_played() {
    let mut all = many(Play::Bot, seeds(40), false, 600);
    all.tell("the scripted player");
    assert!(all.faults.is_empty(), "{:#?}", all.faults);
    assert!(all.rows[0] <= 1 && all.rows[1] == 0, "rows of strokes for nothing: {:?}", all.rows);
    // The marks of `home.md` that so few runs can tell.
    let [whole, armless] = all.armless[3];
    assert!(armless * 100 < whole * 15, "whole ones without any arm in the fourth minute: {armless} of {whole}");
    assert!(all.at_limit[0] * 100 <= all.ticks * 34, "twelve on their feet for {} of {} ticks", all.at_limit[0], all.ticks);
    assert!(all.pieces_most <= 104, "{} pieces", all.pieces_most);
    assert!(all.heaps.iter().all(|&t| t <= 20.0), "somebody whole not through a heap in 20 s");
}

/// Five minutes each, and nobody can fall.
#[test]
fn nothing_ever_stands_still() {
    use Play::*;
    // SEV_PLAY="Runner Still" plays only these.
    let only = std::env::var("SEV_PLAY").ok();
    let wanted = |how: &Play| only.as_ref().is_none_or(|o| o.split(' ').any(|o| o == format!("{how:?}")));
    for how in [Bot, Still, Corner, CornerSwing, Runner, Swing, Sticks, ComeAndGo].into_iter().filter(wanted) {
        let mut all = many(how, seeds(8), true, 300);
        all.tell(&format!("{how:?}, who cannot fall"));
        assert!(all.faults.is_empty(), "{how:?}: {:#?}", all.faults);
        // While there is room for one more on their feet; with twelve up nobody can come or get up.
        assert!(all.idle_with_room.0 <= 10.0, "{how:?}: blows in vain for {:.1} s", all.idle_with_room.0);
        assert!(all.nobody_new_with_room.0 <= 20.0, "{how:?}: nobody new for {:.1} s", all.nobody_new_with_room.0);
        assert!(all.bare.0 <= 20.0, "{how:?}: nobody up for {:.1} s", all.bare.0);
    }
}
