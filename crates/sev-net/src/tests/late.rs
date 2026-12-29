//! How late the host takes each phone to be, by itself.

use super::net::*;
use super::warning::off_way;
use crate::wire::Inputs;
use crate::{Carrier, Phase};
use sev_sim::tune::{LATE_MOST, LATE_REACH};
use sev_sim::{
    attack_shape, AttackKind, Footprint, Mind, RunConfig, Scenario, Shape, Sim, ZombieKind, TICK_HZ,
};
use std::collections::BTreeMap;

/// The links that the marks are for. "Bluetooth" is the one with 30 ms each way.
pub const LINKS: [(Carrier, Weather, &str); 4] = [
    (Carrier::Wifi, CALM, "good Wi-Fi"),
    (Carrier::Wifi, ROUGH, "bad Wi-Fi"),
    (Carrier::Bluetooth, CALM, "calm Bluetooth"),
    (Carrier::Bluetooth, RADIO, "Bluetooth"),
];

/// The rules are told how late a partner is: about what an answer takes to get there, no more than there is, and not another number every moment.
#[test]
fn the_rules_are_told_how_late_a_partner_is() {
    let mut told = Vec::new();
    for (carrier, weather, name) in LINKS {
        script(|s| {
            *s = Script {
                harmless: true,
                ..Default::default()
            }
        });
        let mut duo = Duo::new(5, weather, carrier, config(Scenario::Quiet));
        duo.play();
        duo.pass(3.0);
        let mut seen = Vec::new();
        for _ in 0..100 {
            duo.pass(0.1);
            seen.push(script(|s| s.late[1]));
        }
        let changes = seen.windows(2).filter(|w| w[0] != w[1]).count();
        println!("{name}: {seen:?}");
        assert_eq!(
            script(|s| s.late[0]),
            0,
            "the host's own player is never late"
        );
        assert!(changes <= 6, "{name}: {changes} changes in ten seconds");
        assert!(seen.iter().all(|n| *n <= LATE_MOST));
        told.push(seen[99]);
    }
    assert!((3..=7).contains(&told[0]) && told[1] >= 10, "{told:?}");
    assert!(told[3] > told[2] && told[3] <= 11, "{told:?}");
}

type Kind = (AttackKind, ZombieKind, Shape);

fn kind_and_wind(b: &Begun) -> (Kind, i32) {
    let Mind::WindUp { attack, total, .. } = b.piece.mind else {
        panic!("it is winding up")
    };
    let kind = (attack, b.piece.kind, b.piece.shape);
    (kind, (total * TICK_HZ as f32).round() as i32)
}

/// How many ticks each attack winds up while nobody is late: by the rules alone.
pub fn winds() -> BTreeMap<String, i32> {
    let mut winds = BTreeMap::new();
    for seed in 0..12 {
        let mut sim = Sim::new(RunConfig {
            seed,
            players: 4,
            ..config(Scenario::Stress)
        });
        let mut thumbs: Vec<_> = (0..4)
            .map(|k| sev_sim::bot::Bot::new(k, seed + k as u64, 3))
            .collect();
        for _ in 0..60 * TICK_HZ {
            let inputs: Vec<_> = thumbs.iter_mut().map(|b| b.input(sim.world())).collect();
            for p in &mut sim.world_mut().players {
                p.balance = p.balance.max(2);
            }
            sim.step(&inputs);
            for p in &sim.world().pieces {
                if matches!(p.mind, Mind::WindUp { t: 0.0, .. }) {
                    let begun = Begun {
                        piece: p.clone(),
                        way: None,
                        players: Vec::new(),
                        late: [0; 4],
                    };
                    let (kind, wind) = kind_and_wind(&begun);
                    let known = *winds.entry(format!("{kind:?}")).or_insert(wind);
                    assert_eq!(known, wind, "{kind:?}");
                }
            }
        }
    }
    winds
}

/// By the real rules, with four of whom one stops confirming anything: wind-ups that can reach that one are twelve ticks longer, and never more. All
/// others get what they had, and so does everybody whom an attack on that one cannot reach. None is ever shorter than by the rules alone.
#[test]
fn whoever_confirms_nothing_gains_longer_wind_ups_and_no_more() {
    let winds = winds();
    script(|s| {
        *s = Script {
            no_knockdowns: true,
            ..Default::default()
        }
    });
    let mut party = Party::new(2, 31, CALM, config(Scenario::Stress));
    let mut crows: Vec<Crow> = [80, 81].map(|join| Crow::joins(&mut party, join)).into();
    party.all_ready();
    for _ in 0..240 {
        crows.iter_mut().for_each(Crow::hears);
        party.pass(0.02);
    }
    assert!(party.all(|p| *p == Phase::Playing));
    let mut told = Vec::new();
    for silent in [false, true] {
        script(|s| s.begun.clear());
        let mut late = Vec::new();
        for frame in 0..60 * 60 {
            let (tick, now) = (party.phones[0].world().tick, party.wire.net().now);
            for (i, crow) in crows.iter_mut().enumerate() {
                // The second reads and confirms nothing more.
                if !silent || i == 0 {
                    crow.hears();
                }
                let inputs = Inputs {
                    epoch: 1,
                    newest: (now * 60.0) as u32,
                    mvs: vec![[0; 2]; 10],
                    actions: Vec::new(),
                    have: Some(tick.saturating_sub(6) as u16),
                };
                let payload = vec![(inputs.write(), None)];
                for packet in crow.channel.packets(now, payload, true) {
                    crow.link.send(&packet);
                }
            }
            party.pass(1.0 / 60.0);
            if frame >= 300 {
                late.push(script(|s| s.late));
            }
        }
        assert!(party.all(|p| *p == Phase::Playing));
        let most = |k: usize| late.iter().map(|l| l[k]).max().unwrap();
        let most = [0, 1, 2, 3].map(most);
        // Longer by so many ticks: by whom it is meant for.
        let mut longer: [Vec<i32>; 4] = Default::default();
        let (mut unknown, mut by_the_silent) = (0, 0);
        for b in script(|s| std::mem::take(&mut s.begun)) {
            let (kind, wind) = kind_and_wind(&b);
            let Some(usual) = winds.get(&format!("{kind:?}")) else {
                unknown += 1;
                continue;
            };
            let more = wind - usual;
            let target = b.piece.target as usize;
            assert!((0..=LATE_MOST as i32).contains(&more), "{more}: {b:?}");
            assert!(more >= b.late[target] as i32, "{more}: {b:?}");
            // Longer than its target needs it: then somebody else is within a step of where it will hurt.
            let reach = match attack_shape(kind.0, kind.1).1 {
                Footprint::Lane { length: r, .. }
                | Footprint::Arc { radius: r, .. }
                | Footprint::Circle { radius: r } => r,
            };
            let near = |k: &usize| {
                let at = b.players[*k];
                let far = b.piece.pos.distance(at) - reach;
                // While a Rammer turns, where its line will be is not known yet.
                let off = b.way.map_or(far, |w| (off_way(&w, at) - w.half).min(far));
                *k == target || off <= LATE_REACH + 0.05
            };
            let latest = (0..4).filter(near).map(|k| b.late[k] as i32).max();
            assert!(more <= latest.unwrap(), "{more}, {latest:?}: {b:?}");
            by_the_silent += (target != 3 && more > b.late[target] as i32) as usize;
            longer[target].push(more);
        }
        let shown = longer.each_ref().map(|l| {
            let sum: i32 = l.iter().sum();
            let mean = sum as f64 / l.len().max(1) as f64;
            (
                l.len(),
                (mean * 10.0).round() / 10.0,
                l.iter().max().copied(),
            )
        });
        println!(
            "silent: {silent}; how late at most: {most:?}; attacks on each, by how many ticks longer on average and at most: {shown:?}; \
             {by_the_silent} on somebody else longer for a friend's sake; {unknown} of a kind not seen without a network"
        );
        assert!(shown.iter().all(|s| s.0 > 0) && unknown < 20, "{shown:?}");
        told.push((most, shown));
    }
    let (calm, silent) = (&told[0].0, &told[1].0);
    assert!(calm[..3] == silent[..3] && calm[3] < 8 && silent[3] == LATE_MOST);
}
