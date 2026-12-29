//! Which rule for longer wind-ups is fairest to a partner on a poor link, and what it costs everybody else.
//!
//! The same staged attacks as in the tables beside this, over the same links and over some like the internet's, by each [`Pace`]. An attack counts as
//! fair if it hurts whoever stands still, and if somebody who sets off [`ANSWER`] after it shows on their own screen, or later, still gets away.
//!
//! `SEV_NET_SEEDS=60 cargo test --release -p sev-net fair:: -- --nocapture --test-threads=1` prints the tables.

use super::*;
use crate::eyes::Eyes;
use crate::late::Late;
use sev_sim::bot::Bot;
use sev_sim::tune::{Patience, LATE_MOST, NEED};
use sev_sim::TICK_HZ;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;

/// Seconds from the first picture of an attack to the thumb going down: what `docs/network-fairness.md` asks for.
const ANSWER: f64 = 0.330;

/// The rules that are compared: the released one first. `SEV_RULES` names others instead, apart by spaces: `flat`, or `most,most_short,latest` and then any
/// of `m` for going by the mean alone, `c` for whoever comes near later, `j5` for five tenths of the unevenness.
fn rules() -> Vec<(Pace, String)> {
    let names = std::env::var("SEV_RULES");
    let names = names.as_deref().unwrap_or("flat 17,17,99 17,24,26,c,j5");
    names
        .split_whitespace()
        .map(|n| (rule(n), n.to_string()))
        .collect()
}

fn rule(name: &str) -> Pace {
    if name == "flat" {
        return Pace::Flat;
    }
    let mut parts = name.split(',');
    let mut number = || {
        parts
            .next()
            .and_then(|n| n.parse().ok())
            .expect("three numbers")
    };
    let (most, most_short, latest) = (number(), number(), number());
    let mut waits = Patience {
        most,
        most_short,
        latest,
        ..Pace::FIRST
    };
    for part in parts {
        match part.split_at(1) {
            ("m", _) => waits.until_seen = false,
            ("c", _) => waits.comers = true,
            ("j", n) => waits.spare = n.parse().expect("a number"),
            _ => panic!("no such rule: {name}"),
        }
    }
    Pace::Needed(waits)
}

const fn internet(name: &'static str, way: f64, jitter: f64, loss: f64) -> Radio {
    Radio {
        name,
        weather: Weather {
            latency: way,
            jitter,
            loss,
            twice: 0.0,
            rate: 0.0,
        },
        ..GOOD_WIFI
    }
}

const NET_80: Radio = internet("internet, 80 ms round trip", 0.04, 0.01, 0.005);
const NET_150: Radio = internet("internet, 150 ms", 0.075, 0.02, 0.01);
const NET_220: Radio = internet("internet, 220 ms", 0.11, 0.03, 0.02);
const NET_300: Radio = internet("internet, 300 ms", 0.15, 0.04, 0.02);
/// Of 100 ms more one way than the other the host knows nothing: all it can tell is how long both take.
const SLOW_UP: Radio = Radio {
    name: "internet, 150 ms, 125 of them to the host",
    twist: Twist {
        uphill: 0.1,
        ..NET_150.twist
    },
    ..NET_150
};
const SLOW_DOWN: Radio = Radio {
    name: "internet, 150 ms, 125 of them to the partner",
    twist: Twist {
        uphill: -0.1,
        ..NET_150.twist
    },
    ..NET_150
};
/// One packet in fifty is the first of a tenth of a second that is lost.
const GAPPY: Radio = Radio {
    name: "internet, 80 ms, with gaps of 100 ms",
    twist: Twist {
        uphill: 0.0,
        gaps: (0.02, 0.1),
    },
    ..NET_80
};

/// The rules were tried out on the seeds from 1 and from 1001 on. What is printed is measured on others.
const FIRST: u64 = 2001;

fn first() -> u64 {
    std::env::var("SEV_NET_FIRST")
        .ok()
        .and_then(|n| n.parse().ok())
        .unwrap_or(FIRST)
}

/// One attack over one link by one rule. Times are in seconds, from the first picture of it to the last moment to set off.
struct Case {
    host: f64,
    /// `None` if no input at all would have been in time.
    partner: Option<f64>,
    /// Ticks that it wound up longer.
    more: u32,
}

impl Case {
    fn fair(&self) -> bool {
        self.partner.is_some_and(|p| p >= ANSWER - 1e-3)
    }
}

/// `fade`: nothing gets through for so many seconds, from some moment in the fifth of a second before the wind-up to the fifth after it began.
fn case(radio: &Radio, who: &Attacker, seed: u64, pace: Pace, fade: f64) -> Case {
    let plan = Plan::new(who, seed, 0);
    PACE.set(pace);
    let from = plan.tick + 1 + Dice(seed ^ 0xfade).below(25) as u32 - 12;
    FADE.set((fade > 0.0).then_some((from, fade)));
    let alone = played(&plan, None);
    let still = watched(radio, &plan, None, true);
    let (log, looks) = (&still.log, &still.looks);
    let what = || format!("{}, {}, {pace:?}, seed {seed}", radio.name, who.name);
    assert!(alone.hurt.is_some(), "{}: nobody is hurt", what());
    let hurt = log.hurt.unwrap_or_else(|| panic!("{}: spared", what()));
    assert_eq!(log.wound, Some(plan.tick + 1));
    let wind = |log: &Log| log.struck.unwrap() - log.wound.unwrap();
    let more = wind(log).checked_sub(wind(&alone)).expect("never shorter");
    let most = match pace {
        Pace::Needed(w) => w.most.max(w.most_short),
        Pace::FlatShort(most) => most,
        Pace::Flat => LATE_MOST as u32,
    };
    assert!(more <= most, "{}: {more} ticks", what());
    let ways = WAYS.into_iter().filter(|w| w.is_one(&plan));
    let host = ways
        .clone()
        .filter_map(|way| host_warning(&plan, &alone, way));
    let host = host.max().map_or(0.0, |k| (k as f32 * DT) as f64);
    let shown = still.shown.map(|n| looks[n].time);
    let first = looks.iter().position(|l| l.counts > plan.tick + 4);
    let last = looks.iter().position(|l| l.counts > hurt);
    let partner = shown.zip(first.zip(last)).and_then(|(shown, (lo, hi))| {
        let latest = ways.filter_map(|way| {
            let safe = |i: usize| {
                let run = watched(radio, &plan, Some((still.first + i, way)), false);
                run.log.hurt.is_none()
            };
            last_safe(way != Way::Jump, lo, hi, safe)
        });
        latest.max().map(|i| looks[i].time - shown)
    });
    FADE.set(None);
    PACE.set(sev_sim::tune::PACE);
    Case {
        host,
        partner,
        more,
    }
}

/// All of `jobs`, on as many threads as there are cores, in order.
fn spread_out<J: Sync, R: Send>(jobs: &[J], one: impl Fn(&J) -> R + Sync) -> Vec<R> {
    let (next, done) = (AtomicUsize::new(0), Mutex::new(Vec::new()));
    let cores = std::thread::available_parallelism().map_or(4, |n| n.get());
    std::thread::scope(|s| {
        for _ in 0..cores.min(jobs.len()) {
            s.spawn(|| loop {
                let n = next.fetch_add(1, Ordering::Relaxed);
                let Some(job) = jobs.get(n) else { break };
                let found = one(job);
                done.lock().unwrap().push((n, found));
            });
        }
    });
    let mut done = done.into_inner().unwrap();
    done.sort_by_key(|d| d.0);
    done.into_iter().map(|d| d.1).collect()
}

/// What one rule does over one link.
struct Row {
    fair: f64,
    more: f64,
    /// Of each of [`ATTACKERS`], how many were fair.
    kinds: Vec<usize>,
}

/// Every rule over these links, each with a fade as long as that. By link and by rule, in the order of [`rules`].
fn compare(links: &[(Radio, f64)]) -> Vec<Vec<Row>> {
    let seeds = seeds(first());
    let raw = std::env::var("SEV_WARNING_RAW").is_ok();
    let rules = rules();
    let mut jobs = Vec::new();
    for link in links {
        for (pace, _) in &rules {
            for who in &ATTACKERS {
                jobs.extend(seeds.clone().map(|seed| (link, *pace, who, seed)));
            }
        }
    }
    let cases = spread_out(&jobs, |((radio, fade), pace, who, seed)| {
        case(radio, who, *seed, *pace, *fade)
    });
    let each = seeds.count();
    let mut cases = cases.chunks(each * ATTACKERS.len());
    let mut rows = Vec::new();
    for (radio, fade) in links {
        let name = match fade {
            0.0 => radio.name.to_string(),
            _ => format!("{}, {:.0} ms without a word", radio.name, fade * 1000.0),
        };
        println!("\n## {name}: {each} of each");
        let mut columns = vec![
            "Rule",
            "Fair, of 100",
            "Least warning, s",
            "Longer by, ticks: mean",
            "most",
        ];
        columns.extend(ATTACKERS.iter().map(|who| who.name));
        head(&columns);
        let mut of_link = Vec::new();
        for (pace, rule) in &rules {
            let all = cases.next().unwrap();
            // Where the host itself has no time for it, a partner is owed none.
            let share = |some: &[Case]| {
                let could = some.iter().filter(|c| c.host >= ANSWER - 1e-3);
                hundredth(could.clone().filter(|c| c.fair()).count(), could.count())
            };
            let mean =
                |some: &[Case]| some.iter().map(|c| c.more as f64).sum::<f64>() / some.len() as f64;
            let least = all.iter().map(|c| c.partner.unwrap_or(0.0));
            let least = least.fold(f64::MAX, f64::min);
            let most = all.iter().map(|c| c.more).max().unwrap();
            let by_kind = all.chunks(each);
            let kinds: Vec<_> = by_kind
                .map(|some| format!("{:.0} (+{:.1})", share(some), mean(some)))
                .collect();
            println!(
                "| {rule} | {:.1} | {least:.3} | {:.1} | {most} | {} |",
                share(all),
                mean(all),
                kinds.join(" | ")
            );
            if raw {
                for (n, c) in all.iter().enumerate() {
                    let who = ATTACKERS[n / each].name;
                    println!(
                        "raw|{name}|{pace:?}|{who}|{}|{:.3}|{:?}|{}",
                        n % each + 1,
                        c.host,
                        c.partner,
                        c.more
                    );
                }
            }
            of_link.push(Row {
                fair: share(all),
                more: mean(all),
                kinds: all
                    .chunks(each)
                    .map(|some| some.iter().filter(|c| c.fair()).count())
                    .collect(),
            });
        }
        rows.push(of_link);
    }
    rows
}

/// Waiting until it is seen is no less fair than the released rule. It winds up less on average wherever that one leaves enough time, and by less than
/// two ticks more where it does not. Nor does an average hide an attack that is worse for it: of none of them does it lose more than one in twenty.
fn holds(rows: &[Vec<Row>]) {
    let few = (seeds(first()).count() / 20).max(1);
    for (n, row) in rows.iter().enumerate() {
        let (now, Some(new)) = (&row[0], row.last()) else {
            continue;
        };
        assert!(new.fair >= now.fair, "link {n}: {} of 100", new.fair);
        let most = now.more + if now.fair < 95.0 { 2.0 } else { 0.0 };
        assert!(new.more < most, "link {n}: {} ticks", new.more);
        for (who, (now, new)) in ATTACKERS.iter().zip(now.kinds.iter().zip(&new.kinds)) {
            assert!(new + few >= *now, "link {n}, {}: {new}, {now}", who.name);
        }
    }
}

#[test]
fn fair_over_the_links_there_are() {
    holds(&compare(
        &[GOOD_WIFI, BLUETOOTH, BAD_WIFI, POOR_BLUETOOTH].map(|r| (r, 0.0)),
    ));
}

#[test]
fn fair_over_links_like_the_internets() {
    holds(&compare(
        &[NET_80, NET_150, NET_220, NET_300].map(|r| (r, 0.0)),
    ));
}

/// Uneven in ways that a mean hides.
#[test]
fn fair_over_lopsided_links() {
    holds(&compare(&[SLOW_UP, SLOW_DOWN, GAPPY].map(|r| (r, 0.0))));
}

/// A link that is good but for a moment.
#[test]
fn fair_through_a_short_silence() {
    holds(&compare(&[
        (GOOD_WIFI, 0.1),
        (GOOD_WIFI, 0.2),
        (NET_80, 0.2),
    ]));
}

/// How many ticks before the strike somebody has to set off, by the best way out: on the host, with nobody late.
#[test]
fn what_it_takes_to_get_away() {
    head(&[
        "Attack",
        "Wind-up, ticks",
        "Set off so many ticks before the strike: median / nine in ten / most",
    ]);
    for who in ATTACKERS.iter().chain(&HOST_ONLY) {
        let mut wind = 0;
        let before = seeds(first()).filter_map(|seed| {
            let plan = Plan::new(who, seed, 0);
            let alone = played(&plan, None);
            wind = alone.struck? - alone.wound?;
            let ways = WAYS.into_iter().filter(|w| w.is_one(&plan));
            let best = ways.filter_map(|way| host_warning(&plan, &alone, way));
            Some(wind as f64 - best.max()? as f64)
        });
        let before = cell(spread(before), 0);
        println!("| {} | {wind} | {before} |", who.name);
    }
}

/// What a phone confirms, tick by tick.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Habit {
    /// Everything, so many ticks after it left.
    Honest(u32),
    /// Nothing any more.
    Silent,
    /// These all see what an honest one eight ticks late sees, and say something else. Everything 50 ticks late.
    AlwaysLate,
    /// Nothing from an ankle grab or a sleeve's trip that can reach it, until it is over.
    HidesShort,
    /// Nothing from any attack that can reach it, until it is over.
    HidesAll,
    /// Nothing for as long as it is believed to be there, then everything at once, and so on.
    Hovers,
    /// Nothing for a second, then everything for a second, and so on.
    ComesAndGoes,
}

/// How late a cheat really is.
const REALLY: u32 = 8;

impl Habit {
    /// How many ticks late its player really sees things.
    fn late(self) -> u32 {
        match self {
            Habit::Honest(late) => late,
            Habit::Silent => 30,
            _ => REALLY,
        }
    }

    /// The newest snapshot, of one every second tick, that the host is sure of before this tick. `said` is what it was sure of before.
    fn says(self, tick: u32, said: Option<u32>, world: &World, me: usize) -> Option<u32> {
        let by = |late: u32| tick.checked_sub(late).map(|t| t / 2 * 2);
        let has = by(self.late());
        let hides = |short: bool| {
            world.pieces.iter().any(|p| {
                let (Mind::WindUp { attack, .. } | Mind::Strike { attack, .. }) = p.mind else {
                    return false;
                };
                let is_short = attack == AttackKind::AnkleGrab
                    || attack == AttackKind::Trip && p.shape == Shape::Sleeve;
                let near = p.pos.distance(world.players[me].pos) < 2.5;
                (is_short || !short) && (p.target as usize == me || near)
            })
        };
        let keeps = match self {
            Habit::Honest(_) => false,
            Habit::Silent => return None,
            Habit::AlwaysLate => return by(50),
            Habit::HidesShort => hides(true),
            Habit::HidesAll => hides(false),
            Habit::Hovers => said.is_some_and(|s| tick - s < 36),
            Habit::ComesAndGoes => tick / 60 % 2 == 1,
        };
        if keeps && said.is_some() {
            said
        } else {
            has
        }
    }
}

/// How many attacks there were in one night and by how many ticks they were longer in all: on the player who is late, and on the three others. And how
/// many blows landed on the one and on the others, and how many of those came sooner than [`NEED`] ticks after whom they hit could answer them.
#[derive(Default)]
struct Cost {
    on: [(u32, u32); 2],
    /// The same of ankle grabs and sleeves' trips alone.
    short: [(u32, u32); 2],
    blows: [(u32, u32); 2],
    unknown: u32,
}

/// A minute of four thumbs in a crowd. One plays on the host, two are `near` ticks late and one has a phone like that.
fn night(seed: u64, pace: Pace, near: u32, phone: Habit, usual: &Usual) -> Cost {
    let mut sim = Sim::new(RunConfig {
        seed,
        players: 4,
        ..config(Scenario::Stress)
    });
    sim.set_pace(pace);
    let mut thumbs: Vec<_> = (0..4).map(|k| Bot::new(k, seed + k as u64, 3)).collect();
    let phones = [Habit::Honest(near), Habit::Honest(near), phone];
    let mut minds: [(Late, Eyes, Option<u32>); 3] = Default::default();
    let mut cost = Cost::default();
    let mut wound: std::collections::BTreeMap<PieceId, (u32, u32, u8)> = Default::default();
    let mut began: std::collections::BTreeMap<PieceId, u32> = Default::default();
    for _ in 0..60 * TICK_HZ {
        let tick = sim.world().tick + 1;
        for (k, (phone, (late, eyes, said))) in phones.iter().zip(&mut minds).enumerate() {
            *said = phone.says(tick, *said, sim.world(), k + 1);
            // Whoever is silent has been for long: the released rule takes them to be as late as it takes anybody.
            let all = match phone {
                Habit::Silent => 30,
                _ => late.all(*said, tick),
            };
            sim.set_late(k + 1, all);
            sim.set_sight(k + 1, all, eyes.next(*said, tick));
        }
        let inputs: Vec<_> = thumbs.iter_mut().map(|b| b.input(sim.world())).collect();
        for p in &mut sim.world_mut().players {
            p.balance = p.balance.max(2);
        }
        sim.step(&inputs);
        for e in sim.events() {
            let (Event::Hurt { player, piece, .. } | Event::Tripped { player, piece }) = *e else {
                continue;
            };
            let late = match player {
                0 => 0,
                k => phones[k as usize - 1].late(),
            };
            let Some(began) = began.get(&piece) else {
                continue;
            };
            let blows = &mut cost.blows[(player != 3) as usize];
            (blows.0, blows.1) = (blows.0 + 1, blows.1 + (tick < began + late + NEED) as u32);
        }
        for p in &sim.world().pieces {
            match p.mind {
                Mind::WindUp { t, total, .. } => {
                    let all = (total * TICK_HZ as f32).round() as u32;
                    wound.insert(p.id, (tick, all, p.target));
                    began.insert(p.id, tick - (t * TICK_HZ as f32).round() as u32);
                }
                Mind::Strike { attack, t: 0.0, .. } => {
                    let Some((_, took, target)) = wound.remove(&p.id) else {
                        continue;
                    };
                    let kind = format!("{:?}", (attack, p.kind, p.shape));
                    let Some(usual) = usual.get(&kind) else {
                        cost.unknown += 1;
                        continue;
                    };
                    let (more, who) = (took - *usual as u32, (target != 3) as usize);
                    let on = &mut cost.on[who];
                    (on.0, on.1) = (on.0 + 1, on.1 + more);
                    if *usual == 27 {
                        let on = &mut cost.short[who];
                        (on.0, on.1) = (on.0 + 1, on.1 + more);
                    }
                }
                _ => {
                    wound.remove(&p.id);
                }
            }
        }
    }
    cost
}

/// The nights of every rule with such phones, and a table of them. What the others pay by each rule, in ticks an attack.
fn nights(near: u32, phone: Habit, usual: &Usual) -> Vec<f64> {
    head(&[
        "Rule",
        "Attacks on that one: longer by, ticks",
        "of these grabs and trips",
        "On the others",
        "of these grabs and trips",
        "Blows too soon, of 100: on that one",
        "on the others",
    ]);
    let (rules, seeds) = (rules(), seeds(first()));
    let jobs: Vec<_> = rules
        .iter()
        .flat_map(|p| seeds.clone().map(move |seed| (p.0, seed)))
        .collect();
    let all = spread_out(&jobs, |(pace, seed)| {
        night(*seed, *pace, near, phone, usual)
    });
    let mut others = Vec::new();
    for (some, (_, rule)) in all.chunks(seeds.count()).zip(&rules) {
        let sum = |of: &dyn Fn(&Cost) -> (u32, u32)| {
            let all = some.iter().map(of);
            all.fold((0, 0), |a, c| (a.0 + c.0, a.1 + c.1))
        };
        let mean = |(n, more): (u32, u32)| format!("{:.1} ({n})", more as f64 / n.max(1) as f64);
        let share = |(n, soon): (u32, u32)| {
            format!("{:.1} ({n})", hundredth(soon as usize, n.max(1) as usize))
        };
        let (on, rest) = (sum(&|c| c.on[0]), sum(&|c| c.on[1]));
        let unknown: u32 = some.iter().map(|c| c.unknown).sum();
        assert!(
            unknown * 20 < on.0 + rest.0,
            "{unknown} of a kind not known"
        );
        println!(
            "| {rule} | {} | {} | {} | {} | {} | {} |",
            mean(on),
            mean(sum(&|c| c.short[0])),
            mean(rest),
            mean(sum(&|c| c.short[1])),
            share(sum(&|c| c.blows[0])),
            share(sum(&|c| c.blows[1])),
        );
        others.push(rest.1 as f64 / rest.0 as f64);
    }
    others
}

type Usual = std::collections::BTreeMap<String, i32>;

/// What everybody else pays for one friend on a poor link: by the rules alone, with four in a crowd. At 15 all three are far away.
#[test]
fn what_a_poor_link_costs_the_others() {
    let usual = super::super::late::winds();
    for near in [4, 8, 15] {
        let lates = [near, 12, 17, 22].into_iter().filter(|l| *l >= near);
        let phones = lates.map(Habit::Honest).chain([Habit::Silent]);
        for phone in phones {
            println!("\n## one {phone:?}, two {near} ticks late, one on the host");
            let others = nights(near, phone, &usual);
            assert!(others.last() <= others.first());
        }
    }
}

/// What somebody gains who lies about what they have seen, and what that costs the others. An honest phone as late as theirs really is comes first.
#[test]
fn what_a_cheat_gains() {
    use Habit::*;
    let usual = super::super::late::winds();
    let honest = [Honest(REALLY), Honest(22)];
    let cheats = [AlwaysLate, HidesShort, HidesAll, Hovers, ComesAndGoes];
    for phone in honest.into_iter().chain(cheats) {
        println!("\n## one {phone:?}, two 4 ticks late, one on the host");
        let others = nights(4, phone, &usual);
        assert!(others.last() <= others.first());
    }
}

/// What a partner sees of a wind-up that goes on growing: by how many ticks its strike is put off once it is on their screen, how far what is drawn of it
/// ever goes back, in hundredths of the whole, and whether it was seen to strike and then to wind up again.
#[test]
fn what_it_looks_like_to_a_partner() {
    let links = [
        (GOOD_WIFI, 0.0),
        (BLUETOOTH, 0.0),
        (BAD_WIFI, 0.0),
        (POOR_BLUETOOTH, 0.0),
        (NET_80, 0.0),
        (NET_150, 0.0),
        (NET_220, 0.0),
        (NET_300, 0.0),
        (GAPPY, 0.0),
        (GOOD_WIFI, 0.2),
    ];
    for (pace, rule) in rules() {
        println!("\n## {rule}");
        head(&[
            "Link",
            "Put off once seen, of 100",
            "By, ticks: median / nine in ten / most",
            "By more than 3 ticks, of 100",
            "Nearly stands still for, ticks",
            "Goes back by more than 1 of 100, of 100",
            "most",
            "Struck too soon, of 100",
            "On the host it grows after its first tick, of 100",
            "by, ticks",
        ]);
        for (radio, fade) in &links {
            let jobs: Vec<_> = ATTACKERS
                .iter()
                .flat_map(|who| seeds(first()).map(move |seed| (who, seed)))
                .collect();
            let seen = spread_out(&jobs, |(who, seed)| {
                let plan = Plan::new(who, *seed, 0);
                PACE.set(pace);
                let from = plan.tick + 1 + Dice(*seed ^ 0xfade).below(25) as u32 - 12;
                FADE.set((*fade > 0.0).then_some((from, *fade)));
                let still = watched(radio, &plan, None, true);
                FADE.set(None);
                PACE.set(sev_sim::tune::PACE);
                let from = still.shown.unwrap_or(still.looks.len());
                // When it was to strike by the picture before, how fast it went at first, and for how many ticks it has gone at less than a third of that.
                let (mut before, mut fast, mut slow) = (None::<(f64, f64, f32)>, 0.0, 0.0);
                let (mut off, mut held, mut far) = (0.0, 0.0_f64, 0.0_f32);
                let (mut back, mut struck, mut soon) = (0.0_f32, false, false);
                for look in &still.looks[from..] {
                    match look.attacker.as_ref().map(|p| p.mind) {
                        Some(Mind::WindUp { t, total, .. }) => {
                            let due = look.time + (total - t) as f64;
                            if let Some((time, was_due, share)) = before {
                                // What the phone's own clock is put right by is less.
                                let later = (due - was_due) * TICK_HZ as f64;
                                off += if later > 0.5 { later } else { 0.0 };
                                let ran = look.time - time;
                                let speed = (t / total - share) as f64 / ran;
                                if fast == 0.0 {
                                    fast = speed;
                                }
                                let is_slow = speed < fast / 3.0;
                                slow = if is_slow {
                                    slow + ran * TICK_HZ as f64
                                } else {
                                    0.0
                                };
                                held = held.max(slow);
                            }
                            before = Some((look.time, due, t / total));
                            back = back.max(far - t / total);
                            far = far.max(t / total);
                            soon |= struck;
                        }
                        Some(Mind::Strike { .. }) => struck = true,
                        _ if struck => break,
                        _ => {}
                    }
                }
                let long = |tick: u32| match still.log.piece(tick).mind {
                    Mind::WindUp { total, .. } => (total / DT).round() as f64,
                    _ => 0.0,
                };
                let (wound, struck) = (still.log.wound.unwrap(), still.log.struck.unwrap());
                let grown = long(struck - 1) - long(wound);
                (off.round(), back as f64 * 100.0, soon, grown, held)
            });
            let put_off = seen.iter().filter(|s| s.0 > 0.0).count();
            let back = seen.iter().map(|s| s.1).fold(0.0, f64::max);
            let often = seen.iter().filter(|s| s.1 > 1.0).count();
            assert_eq!(often, 0, "{rule}, {}: it goes back", radio.name);
            println!(
                "| {}{} | {:.0} | {} | {:.0} | {} | {:.1} | {back:.1} | {:.1} | {:.0} | {} |",
                radio.name,
                if *fade > 0.0 {
                    ", 200 ms without a word"
                } else {
                    ""
                },
                hundredth(put_off, seen.len()),
                cell(spread(seen.iter().map(|s| s.0)), 0),
                hundredth(seen.iter().filter(|s| s.0 > 3.0).count(), seen.len()),
                cell(spread(seen.iter().map(|s| s.4)), 0),
                hundredth(often, seen.len()),
                hundredth(seen.iter().filter(|s| s.2).count(), seen.len()),
                hundredth(seen.iter().filter(|s| s.3 > 0.0).count(), seen.len()),
                cell(spread(seen.iter().map(|s| s.3)), 0),
            );
        }
    }
}
