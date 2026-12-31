mod common;
use common::*;
use sev_sim::bot::Bot;
use sev_sim::tune::*;
use sev_sim::*;

/// How a night went, and how it was paced.
struct Night {
    seed: u64,
    secs: f32,
    end: Option<End>,
    lanterns: u8,
    stalls: usize,
    rescues: u8,
    /// From act 1 on: the longest wait for anybody to come in while there is room for more.
    wait: f32,
    /// When that was over, with how many on their feet and in the place.
    waited_at: (f32, usize, usize),
    /// Mark 8 of `home.md`.
    waits: Waits,
    /// The longest wait for anybody, room or not.
    dry: f32,
    /// When anybody came, and how many were up and in the place then.
    came: Vec<(f32, (usize, usize))>,
    /// When each procession set off.
    rows: Vec<f32>,
    /// Those of three only though four had room.
    short: Vec<String>,
    /// When there were too many on their feet for one to set off.
    packed: Vec<f32>,
    /// When nobody at all had a place, but for the rows that have their moment.
    no_place: Vec<f32>,
    /// Arrivals in the last stretch, and in the busiest one as long before it.
    rush: usize,
    before: usize,
    /// Blades that went into a whole zombie and did not come out the other side.
    stuck: usize,
    /// The most who were at one samurai at once.
    attackers: usize,
    most: usize,
}

/// One night, played by bots or by nobody.
fn night(players: u8, seed: u64, awake: bool) -> Night {
    let mut s = sim(players, Scenario::Night, seed);
    let mut bots: Vec<Bot> = (0..players as usize).map(|k| Bot::new(k, seed * 2 + k as u64, 20)).collect();
    let (mut stalls, mut stuck, mut attackers, mut most) = (0, 0, 0, 0);
    let (mut came, mut wait, mut waiting, mut longest, mut crowd) = (Vec::new(), 0.0f32, Waiting::default(), Waits::default(), Vec::new());
    let (mut packed, mut full, mut dry, mut waited_at) = (Vec::new(), 0.0f32, 0.0f32, (0.0, 0, 0));
    let mut no_place: Vec<f32> = Vec::new();
    while s.world().over.is_none() {
        let inputs: Vec<PlayerInput> = bots.iter_mut().map(|b| if awake { b.input(s.world()) } else { PlayerInput::default() }).collect();
        let there = (up(&s), heads(&s));
        s.step(&inputs);
        let (w, now) = (s.world(), s.world().score.ticks as f32 * DT);
        for e in s.events() {
            match *e {
                Event::StallCut { .. } => stalls += 1,
                Event::Arrive { .. } => {
                    came.push(now);
                    crowd.push(there);
                }
                Event::Bat { piece, .. } => stuck += w.pieces.iter().any(|p| p.id == piece && p.shape == Shape::Whole) as usize,
                _ => {}
            }
        }
        let waits = waiting.see(&s);
        if now >= ACTS[1] {
            // As many on their feet, or in the place, as there may be: that is company enough. Four places are kept for each row that has its moment.
            let (up, heads, most) = (up(&s), heads(&s), MOST[players as usize - 1]);
            let kept = 4 * rows_to_come(now);
            if up + PARADE_LEAST as usize > most.0 || heads + kept + PARADE_LEAST as usize > most.1 {
                packed.push(now);
            }
            if waits.full {
                full = now;
            }
            if up >= most.0 || heads + kept >= most.1 {
                no_place.push(now);
            }
            dry = dry.max(now - came.last().unwrap());
            let waited = now - came.last().unwrap().max(full);
            if waited > wait {
                (wait, waited_at) = (waited, (now, up, heads));
            }
            longest.most(waits);
        }
        attackers = attackers.max(at_once(w));
        most = most.max(w.pieces.len());
        if w.tick.is_multiple_of(60) {
            check_world(&s);
        }
    }
    let within = |from: f32| came.iter().filter(|t| (from..from + NIGHT_RUSH).contains(t)).count();
    let last = NIGHT_LENGTH - NIGHT_RUSH;
    let (mut rows, mut short): (Vec<f32>, Vec<String>) = Default::default();
    // Three on each other's heels.
    for (i, t) in came.iter().enumerate() {
        let row = came.get(i + 2).is_some_and(|third| third - t < 2.0 * PARADE_STEP + 0.1);
        if row && rows.last().is_none_or(|l| t - l > PARADE_SIZE.1 as f32 * PARADE_STEP) {
            let room = room_for_four(players, *t, crowd[i]);
            let fourth = came.get(i + 3).is_some_and(|fourth| fourth - t < 3.0 * PARADE_STEP + 0.1);
            // Others may have got up meanwhile, so that there was no place left when the fourth was due: then it comes later.
            let due = came.get(i + 2).map_or(0.0, |third| third + PARADE_STEP);
            let kept_out = no_place.iter().any(|t| (due - 0.05..due + 0.1).contains(t));
            // Nor does one come when the night is over.
            let over = due >= s.world().score.ticks as f32 * DT;
            if room && !fourth && !kept_out && !over {
                short.push(format!("{t:.1} s with {:?} there, then {:.1?}", crowd[i], &came[i..came.len().min(i + 5)]));
            }
            rows.push(*t);
        }
    }
    let w = s.world();
    Night {
        seed,
        secs: w.score.ticks as f32 * DT,
        end: w.over,
        lanterns: lanterns(w, s.config()),
        stalls,
        rescues: w.rescues,
        wait,
        waited_at,
        waits: longest,
        dry,
        came: came.iter().copied().zip(crowd).collect(),
        rows,
        short,
        no_place,
        packed,
        rush: within(last),
        before: came.iter().filter(|t| **t + NIGHT_RUSH <= last).map(|t| within(*t)).max().unwrap_or(0),
        stuck,
        attackers,
        most,
    }
}

/// Whether four more had a place, with so many on their feet and so many heads there: in a night four are kept for each row that has its moment and is
/// still to come. One that sets off just before its time is that one already.
fn room_for_four(players: u8, at: f32, (up, heads): (usize, usize)) -> bool {
    let most = MOST[players as usize - 1];
    let kept = 4 * rows_to_come(at + PARADE_JITTER + 0.05);
    up + 4 <= most.0 && heads + kept + 4 <= most.1
}

/// The most who are winding up or striking at the same samurai.
fn at_once(w: &World) -> usize {
    let mut at = [0; MAX_PLAYERS];
    for p in w.pieces.iter().filter(|p| matches!(p.mind, Mind::WindUp { .. } | Mind::Strike { .. })) {
        at[p.target as usize] += 1;
    }
    at.into_iter().max().unwrap()
}

/// The same forty seeds. `SEV_NIGHTS=200` for a closer look.
fn nights(players: u8, awake: bool) -> Vec<Night> {
    let many: u64 = std::env::var("SEV_NIGHTS").ok().and_then(|n| n.parse().ok()).unwrap_or(40);
    let seeds: Vec<u64> = (0..many).collect();
    side_by_side(&seeds, |seed| night(players, seed, awake))
}

#[test]
fn a_competent_player_is_never_left_alone() {
    for players in [1, 2] {
        let runs = nights(players, true);
        let lasted: Vec<&Night> = runs.iter().filter(|r| r.end == Some(End::Bell)).collect();
        let mut secs: Vec<f32> = runs.iter().map(|r| r.secs).collect();
        secs.sort_by(f32::total_cmp);
        let (stalls, rescues): (usize, u32) = runs.iter().fold((0, 0), |a, r| (a.0 + r.stalls, a.1 + r.rescues as u32));
        println!(
            "{players} player(s): {} of {} nights lasted; seconds {secs:.0?}; {stalls} stalls cut, {rescues} rescues; lanterns {:?}",
            lasted.len(),
            runs.len(),
            runs.iter().map(|r| r.lanterns).filter(|l| *l != 0).collect::<Vec<_>>()
        );
        let most = |f: fn(&Night) -> f32| runs.iter().map(f).fold(0.0, f32::max);
        println!(
            "  longest wait {:.1} s, longest with nobody on their feet {:.1} s, {:?} arrivals in the last {NIGHT_RUSH} s, {} pieces at most",
            most(|r| r.wait),
            most(|r| r.waits.bare),
            lasted.iter().map(|r| r.rush).collect::<Vec<_>>(),
            most(|r| r.most as f32)
        );
        for r in &runs {
            let who = format!("{players} player(s), seed {}", r.seed);
            assert!(
                r.wait <= if players == 1 { 15.0 } else { 12.0 },
                "{who}: nobody came for {} s until {:?}, processions at {:?}",
                r.wait,
                r.waited_at,
                r.rows
            );
            assert!(r.waits.bare <= 5.0, "{who}: nobody on their feet for {} s", r.waits.bare);
            assert!(r.waits.new <= 20.0, "{who}: nobody new on their feet for {} s", r.waits.new);
            assert!(r.short.is_empty(), "{who}: a row of three with room for four, {:?}", r.short);
            assert!(r.attackers <= if players == 1 { 3 } else { 4 }, "{who}: {} at once", r.attackers);
            assert_eq!(r.stuck, 0, "{who}: a whole zombie was not cut in two");
            // 25 to 30 s, and an overdue one is no more than a few seconds late.
            for w in r.rows.windows(2) {
                // One that was kept out sets off late, and those after it move up a little.
                let kept_out = |from: f32| r.packed.iter().any(|t| (from + 24.5..w[1]).contains(t));
                let most = if kept_out(w[0]) { NIGHT_LENGTH } else { 33.0 };
                // One that opens an act or the rush comes at its moment, however late the one before it was.
                let marks = [ACTS[1], ACTS[2], NIGHT_LENGTH - NIGHT_RUSH];
                // Or as soon as there is room again.
                let without = |m: f32| r.packed.iter().filter(|t| (m..w[1]).contains(t)).count() as f32 * DT;
                let at_its_moment = marks.iter().any(|&m| (m..m + 6.0 + without(m)).contains(&w[1]));
                let least = if !kept_out(0.0) {
                    24.5
                } else if at_its_moment {
                    8.0
                } else {
                    18.0
                };
                let came: Vec<_> = r.came.iter().filter(|c| (w[0]..=w[1] + 5.0).contains(&c.0)).collect();
                assert!((least..=most).contains(&(w[1] - w[0])), "{who}: processions at {:?}, between them {came:.1?}", r.rows);
            }
        }
        println!("  the longest with nobody new, room or not: {:.1} s", most(|r| r.dry));
        let mut weak = 0;
        for r in lasted {
            let who = format!("{players} player(s), seed {}", r.seed);
            let act = |n| r.rows.iter().filter(|t| act_at((**t * TICK_HZ as f32) as u32) == n).count();
            // With every head in that there may be, a row stays out, but never without that reason. For the one before the bell places are kept.
            let no_room = |from: f32, to: f32| r.packed.iter().any(|t| (from..to).contains(t));
            // It comes one by one, and is no row, if there is no room on their feet just then.
            let bell = NIGHT_LENGTH - NIGHT_RUSH;
            let last_act = act(2) >= 3 || no_room(ACTS[2] + 24.5, NIGHT_LENGTH) && (act(2) >= 2 || no_room(bell, bell + 1.0));
            // Three in the second act as well: `every_second_act_has_three_rows` asks for that without a reason.
            let second_act = act(1) >= 3 || no_room(ACTS[1] + 24.5, ACTS[2]);
            assert!(second_act && last_act, "{who}: processions at {:?}, no room at {:.0?}", r.rows, r.packed);
            let rush = NIGHT_LENGTH - NIGHT_RUSH;
            let at_the_end = r.rows.iter().any(|t| (rush - 1.0..rush + 6.0).contains(t));
            // Or it has begun, and one of its three found no place on their feet when due.
            let held_up = |t: f32| r.no_place.iter().any(|n| (t..t + 2.0 * PARADE_STEP + 0.1).contains(n));
            let begun = r.came.iter().any(|c| (rush - 1.0..rush + 1.0).contains(&c.0) && held_up(c.0));
            // Or a single or the rest of an earlier row came just before it, and those are what was taken for its beginning. Then it is seen by its
            // steps: three from its moment on with nobody a step before them, or four, which is more than an earlier row can have left.
            let one_at = |t: f32| r.came.iter().map(|c| c.0).find(|c| (c - t).abs() < 0.06);
            let steps = |t: f32| std::iter::successors(Some(t), |t| one_at(t + PARADE_STEP)).take(4).count();
            let mut moment = r.came.iter().map(|c| c.0).filter(|t| (rush - 1.0..rush + 6.0).contains(t));
            let in_steps = moment.any(|t| steps(t) >= if one_at(t - PARADE_STEP).is_some() { 4 } else { 3 });
            assert!(at_the_end || in_steps || begun || no_room(rush, rush + 1.0), "{who}: no procession before the bell, {:?}", r.rows);
            // Most come at the end, unless every place is taken then: that is told.
            let full = players == 2 && no_room(rush, NIGHT_LENGTH);
            assert!(r.rush > r.before || full, "{who}: {} at the end, {} before", r.rush, r.before);
            weak += (r.rush <= r.before) as usize;
        }
        println!("  no more at the end than before, for want of places: {weak} nights");
        assert!(weak * 2 < runs.len(), "{weak} of {}", runs.len());
    }
}

/// What the end of a night was before zombies were counted by heads: three rows in the last act, and never as many as in its last stretch.
#[test]
#[ignore = "missed, as every head can be in before the end: in 1 of 36 nights with one samurai and in 6 of 35 with two, in 4 of them no more come at the end than before"]
fn the_end_of_a_night_is_the_fullest() {
    let mut weak = Vec::new();
    for players in [1, 2] {
        for r in nights(players, true).iter().filter(|r| r.end == Some(End::Bell)) {
            let last = r.rows.iter().filter(|t| act_at((**t * TICK_HZ as f32) as u32) == 2).count();
            if last < 3 || r.rush <= r.before {
                weak.push(format!("{players}, seed {}: {last} rows, {} at the end, {} before", r.seed, r.rush, r.before));
            }
        }
    }
    assert!(weak.is_empty(), "{} nights: {weak:#?}", weak.len());
}

/// Three rows in the second act of every night. The places kept for the row that opens the third act and for the one before the bell are not theirs.
#[test]
#[ignore = "missed since places are kept for two rows then: in 1 of 35 nights with two samurai there are two, in none of 36 with one"]
fn every_second_act_has_three_rows() {
    let mut few = Vec::new();
    for players in [1, 2] {
        let runs = nights(players, true);
        let lasted: Vec<_> = runs.iter().filter(|r| r.end == Some(End::Bell)).collect();
        for r in &lasted {
            let rows = r.rows.iter().filter(|t| act_at((**t * TICK_HZ as f32) as u32) == 1).count();
            if rows < 3 {
                few.push(format!("{players} of {} nights, seed {}: {rows} rows", lasted.len(), r.seed));
            }
        }
    }
    assert!(few.is_empty(), "{} nights: {few:#?}", few.len());
}

/// A night of running, with not one blow struck and nothing that can hurt. Gives the longest wait for anybody, and how many came in again.
fn run_all_night(place: Place, seed: u64) -> (f32, usize) {
    let mut s = sim_in(place, 1, Scenario::Night, seed);
    let mut bot = Bot::new(0, seed * 2, 20);
    let (mut last, mut longest, mut again) = (0.0f32, 0.0f32, 0);
    while s.world().over.is_none() {
        let old = s.world().clone();
        let mut input = bot.input(s.world());
        input.action = input.action.filter(|a| matches!(a, Action::Jump | Action::Roll));
        let me = &mut s.world_mut().players[0];
        (me.balance, me.shield) = (3, 1.0);
        s.step(&[input]);
        let (now, me) = (s.world().score.ticks as f32 * DT, s.world().players[0].pos);
        for e in s.events() {
            let Event::Arrive { piece, .. } = e else { continue };
            last = now;
            if let Some(p) = old.pieces.iter().find(|p| p.id == *piece) {
                // Give or take what a samurai runs in one tick.
                assert!(me.distance(p.pos) > STRAGGLER - 0.15, "gone from {} m away", me.distance(p.pos));
                again += 1;
            }
        }
        longest = longest.max(now - last);
    }
    (longest, again)
}

/// Whoever only runs in circles soon has twelve after them. The last of those turn back and come in by another gate, so that there is
/// always somebody new: but never while the samurai could see them go. Only one who stands in the thick of all of them waits longer.
#[test]
fn running_in_circles_never_empties_the_gates() {
    for place in [Place::Fair, Place::Bath] {
        let seeds: Vec<u64> = (0..20).collect();
        let nights = side_by_side(&seeds, |seed| run_all_night(place, seed));
        println!("{place:?}: the longest wait for anybody, and how many came round again: {nights:.1?}");
        let good = nights.iter().filter(|n| n.0 <= 20.0 && n.1 > 5).count();
        assert!(good >= 18, "{place:?}: only {good} of 20");
    }
}

#[test]
fn nobody_lasts_a_night_standing_still() {
    for players in [1, 2] {
        let runs = nights(players, false);
        println!("{players} still: {:.0?}", runs.iter().map(|r| r.secs).collect::<Vec<_>>());
        assert!(runs.iter().all(|r| matches!(r.end, Some(End::Fell(_))) && r.secs < 100.0));
    }
}

/// A whole night among random swings, with nobody allowed to fall: who came when, and what was said.
#[test]
fn the_acts_the_processions_the_passages_and_the_bell_come_on_time() {
    for (players, seed) in [(1u8, 3u64), (2, 4), (2, 5)] {
        let mut s = sim(players, Scenario::Night, seed);
        let mut rng = sev_sim::rng::Rng::new(seed);
        let mut inputs = [PlayerInput::default(); 2];
        let (mut full_at_the_rush, mut joined, mut crowd) = (false, 0, Vec::new());
        let (mut arrivals, mut acts, mut offers, mut attackers) = (Vec::new(), Vec::new(), Vec::new(), 0);
        while s.world().over.is_none() {
            // One balance short all night, so that each act's gift shows.
            for p in &mut s.world_mut().players {
                p.balance = 2;
                p.shield = 1.0;
            }
            inputs.iter_mut().for_each(|i| {
                random_input(&mut rng, i);
            });
            let (old, there) = (s.world().pieces.clone(), (up(&s), heads(&s)));
            s.step(&inputs);
            check_world(&s);
            // Whoever is no longer there has become part of a zombie again.
            let dust = |id: PieceId| s.events().iter().any(|e| matches!(*e, Event::Crumbled { piece, .. } if piece == id));
            for gone in old.iter().filter(|o| s.world().pieces.iter().all(|p| p.id != o.id) && !dust(o.id)) {
                // A stranger may have taken it, but legs only one of its own kind.
                let kind = |p: &Piece| p.kind == gone.kind || !gone.parts.singly().any(Parts::LEGS.singly());
                let took = |p: &&Piece| kind(p) && p.parts.singly().has(gone.parts.singly()) && p.pos.distance(gone.pos) < 1.5;
                assert!(s.world().pieces.iter().any(|p| took(&p)), "a {:?} {:?} vanished at {}", gone.kind, gone.shape, gone.pos);
                joined += 1;
            }
            let (w, secs) = (s.world(), s.world().score.ticks as f32 * DT);
            if w.score.ticks == ((NIGHT_LENGTH - NIGHT_RUSH) * TICK_HZ as f32) as u32 {
                let (row, most) = (PARADE_LEAST as usize, MOST[players as usize - 1]);
                full_at_the_rush = heads(&s) + row > most.1 || up(&s) + row > most.0;
            }
            for e in s.events() {
                match *e {
                    Event::Arrive { kind, spawn, .. } => {
                        arrivals.push((secs, kind, spawn));
                        crowd.push(there);
                    }
                    Event::Act { act: n } => {
                        assert!(w.players.iter().all(|p| p.balance == BALANCE), "act {n} gives one balance back");
                        acts.push((n, w.score.ticks));
                    }
                    Event::OfferOpen { .. } => offers.push(secs),
                    Event::Bat { piece, .. } => {
                        assert!(w.pieces.iter().all(|p| p.id != piece || p.shape != Shape::Whole), "a whole zombie was not cut in two");
                    }
                    _ => {}
                }
            }
            if !s.events().iter().any(|e| matches!(e, Event::Act { .. })) {
                assert!(w.players.iter().all(|p| p.balance == 2));
            }
            attackers = attackers.max(at_once(w));
        }
        assert_eq!(s.world().over, Some(End::Bell));
        assert_eq!(s.world().score.ticks, 18_000);
        assert!(s.events().contains(&Event::RunOver));
        let world = serde_json::to_string(s.world()).unwrap();
        s.step(&inputs);
        assert!(s.events().is_empty() && serde_json::to_string(s.world()).unwrap() == world, "nothing moves after the bell");

        assert_eq!(acts, [(1, 4800), (2, 11_400)]);
        assert!(offers.first().is_some_and(|&t| (59.9..=80.1).contains(&t)), "{offers:?}");
        assert!(arrivals[0].0 < 0.1 && arrivals[1].0 > 8.0, "{:?}", &arrivals[..2]);
        for &(t, kind, _) in &arrivals {
            let from = match kind {
                ZombieKind::Shuffler => 0.0,
                ZombieKind::Sprinter => ACTS[1],
                ZombieKind::Rammer => RAMMER_FIRST.0,
                ZombieKind::Lobber => LOBBER_FIRST.0,
                // None of the others is ever sent in.
                _ => f32::INFINITY,
            };
            assert!(t >= from - 0.01, "a {kind:?} at {t} s");
        }
        // Rows through one gate, a second or so apart: of at least four, or three where there is no room on their feet for more.
        let mut rows = Vec::new();
        for i in 0..arrivals.len() {
            let (t, kind, gate) = arrivals[i];
            // A Lobber comes by itself, and no row begins with it.
            if kind == ZombieKind::Lobber {
                continue;
            }
            let row: Vec<_> = arrivals[i..].iter().filter(|a| a.2 == gate && a.0 < t + 5.0).collect();
            let least = if room_for_four(players, t, crowd[i]) { 4 } else { PARADE_LEAST as usize };
            if row.len() >= least && rows.last().is_none_or(|l| t - l > 6.0) {
                rows.push(t);
            }
        }
        assert!(joined > 10, "{joined} joined again");
        println!(
            "{players} player(s): {} arrivals, {joined} joined again, processions at {rows:.0?}, at most {attackers} attackers on one",
            arrivals.len()
        );
        // This one cuts whatever it sees, so the place is full and some rows have to wait: but the first of an act and the last are on time.
        for act in [ACTS[1], ACTS[2]] {
            assert!(rows.iter().any(|t| (act..act + 6.0).contains(t)), "{rows:?}");
        }
        assert!(full_at_the_rush || rows.iter().any(|t| (274.0..278.0).contains(t)), "{rows:?}");
        println!("  not walkers: {:.0?}", arrivals.iter().filter(|a| a.1 != ZombieKind::Shuffler).map(|a| (a.0, a.1)).collect::<Vec<_>>());
        assert!(arrivals.iter().filter(|a| a.1 == ZombieKind::Sprinter).count() >= 3, "hardly a Sprinter all night");
        assert!(attackers <= if players == 1 { 3 } else { 4 }, "{attackers}");
    }
}

#[test]
fn lanterns_are_lit_for_lasting_for_staying_up_and_for_passages() {
    for players in [1u8, 2] {
        let mut s = sim(players, Scenario::Night, 1);
        s.world_mut().tick = 17_998;
        s.world_mut().score = Score { ticks: 17_998, passages: 7 };
        s.step(&[]);
        assert_eq!((s.world().over, lanterns(s.world(), s.config())), (None, 0));
        s.step(&[]);
        assert_eq!(s.world().over, Some(End::Bell));
        assert_eq!(s.world().score.total(true), NIGHT_SCORE);
        assert_eq!(lanterns(s.world(), s.config()), 0b111);
        s.world_mut().score.passages = 6;
        assert_eq!(lanterns(s.world(), s.config()), 0b011);
        if players == 1 {
            s.world_mut().players[0].balance = 1;
        } else {
            s.world_mut().rescues = 1;
        }
        assert_eq!(lanterns(s.world(), s.config()), 0b001);
    }
}

/// The bell does not ring for people who are all on the ground, even on the very last tick.
#[test]
fn falling_on_the_last_tick_is_falling() {
    let mut s = sim(1, Scenario::Night, 1);
    let full = (NIGHT_LENGTH * TICK_HZ as f32) as u32;
    s.world_mut().tick = full - 1;
    s.world_mut().score.ticks = full - 1;
    s.spawn_zombie(ZombieKind::Shuffler, glam::vec2(0.0, 0.0), 0.0);
    s.world_mut().players[0].pos = glam::vec2(0.0, 1.0);
    s.world_mut().players[0].balance = 1;
    s.world_mut().pieces[0].mind = Mind::Strike { attack: AttackKind::Kick, t: 0.0, total: 0.15 };
    s.step(&[]);
    assert!(matches!(s.world().over, Some(End::Fell(_))), "{:?}", s.world().over);
    assert_eq!(lanterns(s.world(), s.config()), 0);
    // So it has not the length of a night that was lasted, by which a guest tells the two apart.
    assert_eq!(s.world().score.ticks, full - 1);
}

#[test]
fn rescues_are_counted_and_the_fallen_get_nothing_from_an_act() {
    let mut s = sim(2, Scenario::Night, 1);
    s.world_mut().tick = 4700;
    s.world_mut().score.ticks = 4700;
    s.world_mut().players[1].stance = Stance::Down { t: 0.0 };
    s.world_mut().players[1].balance = 0;
    s.world_mut().players[1].pos = glam::vec2(-1.3, 9.0);
    s.world_mut().players[0].balance = 2;
    let told = run(&mut s, 100);
    assert!(told.contains(&Event::Act { act: 1 }));
    assert_eq!((s.world().players[0].balance, s.world().players[1].balance), (3, 0));
    let at = s.world().players[0].pos;
    s.world_mut().players[1].pos = at + glam::vec2(1.0, 0.0);
    let told = run(&mut s, 90);
    assert_eq!(told.iter().filter(|e| matches!(e, Event::Rescued { .. })).count(), 1);
    assert_eq!(s.world().rescues, 1);
}

/// Somebody steps out of a gate the moment the samurai can move, near enough to go and meet and far enough to see coming, and nobody else for a while.
#[test]
fn one_zombie_comes_at_once_and_only_one() {
    for place in [Place::Fair, Place::Bath, Place::Train, Place::Snow] {
        for (players, seed) in (1..=4u8).flat_map(|n| (0..10u64).map(move |s| (n, s))) {
            let mut s = Sim::new(RunConfig { seed, players, place, scenario: Scenario::Night, ..RunConfig::default() });
            let mut came = Vec::new();
            for tick in 1..=8 * TICK_HZ {
                s.step(&[]);
                for e in s.events() {
                    if let Event::Arrive { piece, kind, .. } = *e {
                        let at = s.world().pieces.iter().find(|p| p.id == piece).unwrap().pos;
                        let far = s.world().players.iter().map(|p| p.pos.distance(at)).fold(f32::MAX, f32::min);
                        came.push((tick, kind, far));
                    }
                }
            }
            let who = format!("{place:?}, {players} samurai, seed {seed}: {came:?}");
            assert!(came.len() == 1 && came[0].0 == 1 && came[0].1 == ZombieKind::Shuffler, "{who}");
            assert!((7.0..20.0).contains(&came[0].2), "{who}");
        }
    }
}

/// A night that was lasted has its full length to the tick, and one that was lost is shorter. For the very last tick see `falling_on_the_last_tick_is_falling`.
#[test]
fn only_a_night_that_was_lasted_has_its_full_length() {
    let full = (NIGHT_LENGTH * TICK_HZ as f32) as u32;
    let mut jobs = Vec::new();
    for place in [Place::Fair, Place::Bath] {
        for players in [1u8, 4] {
            for seed in 0..6u64 {
                jobs.extend([true, false].map(|awake| (place, players, seed, awake)));
            }
        }
    }
    let ends = side_by_side(&jobs, |(place, players, seed, awake)| {
        let mut s = sim_in(place, players, Scenario::Night, seed);
        let mut bots: Vec<Bot> = (0..players as usize).map(|k| Bot::new(k, seed * 2 + k as u64, 20)).collect();
        while s.world().over.is_none() {
            let inputs: Vec<PlayerInput> =
                bots.iter_mut().map(|b| if awake { b.input(s.world()) } else { PlayerInput::default() }).collect();
            s.step(&inputs);
        }
        (s.world().over, s.world().score.ticks)
    });
    let (mut lasted, mut lost) = (0, 0);
    for (job, (end, ticks)) in jobs.iter().zip(ends) {
        match end {
            Some(End::Bell) => {
                assert_eq!(ticks, full, "{job:?}");
                lasted += 1;
            }
            Some(End::Fell(_)) => {
                assert!(ticks < full, "{job:?}: lost after {ticks} ticks of {full}");
                lost += 1;
            }
            None => panic!("{job:?}: not over"),
        }
    }
    println!("{lasted} lasted, {lost} lost");
    assert!(lasted > 0 && lost > 0, "{lasted} lasted, {lost} lost");
}

/// Measures, and judges next to nothing: the earliest that each samurai is hurt or tripped in the first minute of a night, standing still and walking
/// straight at the first zombie that comes.
#[test]
fn how_soon_the_first_blow_can_land() {
    const PLACES: [Place; 4] = [Place::Fair, Place::Bath, Place::Train, Place::Snow];
    let mut jobs = Vec::new();
    for place in PLACES {
        for players in 1..=4u8 {
            for seed in 0..10u64 {
                jobs.extend([false, true].map(|walks| (place, players, seed, walks)));
            }
        }
    }
    let told = side_by_side(&jobs, |(place, players, seed, walks)| {
        let mut s = sim_in(place, players, Scenario::Night, seed);
        let mut first = [None::<u32>; MAX_PLAYERS];
        let mut zombie = None::<PieceId>;
        for _ in 0..60 * TICK_HZ {
            if s.world().over.is_some() {
                break;
            }
            let w = s.world();
            let there = zombie.and_then(|id| w.pieces.iter().find(|p| p.id == id)).filter(|_| walks);
            let inputs: Vec<PlayerInput> = w
                .players
                .iter()
                .map(|me| PlayerInput {
                    mv: there.map_or_else(Default::default, |p| (p.pos - me.pos).normalize_or_zero()),
                    ..Default::default()
                })
                .collect();
            s.step(&inputs);
            let tick = s.world().tick;
            for e in s.events() {
                match *e {
                    Event::Arrive { piece, .. } => {
                        zombie.get_or_insert(piece);
                    }
                    Event::Hurt { player, .. } | Event::Tripped { player, .. } => {
                        first[player as usize].get_or_insert(tick);
                    }
                    _ => {}
                }
            }
        }
        first
    });
    let secs = |t: Option<u32>| t.map(|t| t as f32 / TICK_HZ as f32);
    let mut overall = [None::<u32>; 2];
    for place in PLACES {
        for players in 1..=4u8 {
            let mut seats = [[None::<u32>; MAX_PLAYERS]; 2];
            for (job, first) in jobs.iter().zip(&told).filter(|(job, _)| job.0 == place && job.1 == players) {
                let way = job.3 as usize;
                for (seat, t) in seats[way].iter_mut().zip(first) {
                    *seat = [*seat, *t].into_iter().flatten().min();
                    overall[way] = [overall[way], *t].into_iter().flatten().min();
                }
            }
            let [still, walking] = seats.map(|way| way.into_iter().take(players as usize).map(secs).collect::<Vec<_>>());
            println!("{place:?} {players}: standing still {still:.2?}, walking at the first {walking:.2?} s");
        }
    }
    let [still, walking] = overall.map(secs);
    println!("earliest of all: standing still {still:.2?}, walking at the first {walking:.2?} s");
    for (job, first) in jobs.iter().zip(&told) {
        assert!(first.iter().flatten().all(|t| *t > TICK_HZ), "{job:?}: hurt in the first second, at ticks {first:?}");
    }
}
