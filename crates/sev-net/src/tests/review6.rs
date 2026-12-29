//! What an independent reading of version 6 has tried. Thirteen of these failed then, and what they showed has been put right since. What was found
//! while doing that is in `repairs.rs`.

use super::made::Crowd;
use super::net::*;
use crate::numbers::State;
use crate::record::{records, Record};
use crate::replica::Replica;
use crate::rules::{Rules, Run, REAL};
use crate::session::Session;
use crate::snapshot::tests::{busy_world, without_globals};
use crate::snapshot::{encode_since, read, InputReport, Shelf, PART};
use crate::wire::{event_messages, Header, Inputs};
use crate::{Carrier, Phase};
use glam::Vec2;
use sev_sim::cut::shape_of;
use sev_sim::tune::LATE_MOST;
use sev_sim::{
    AttackKind, Event, Mind, Parts, PlayerInput, RunConfig, Samurai, Scenario, Sight, Sim, World,
    DT,
};
use std::cell::RefCell;

/// A guest's frame on this computer. A phone takes three to five times as long, and has 16 ms for everything, drawing included.
pub const GUEST_FRAME: f64 = 0.004;

// ---------------------------------------------------------------------------------------------- somebody who hears the air and speaks for the host

/// What a packet starts with and its lossy payload.
fn opened(packet: &[u8]) -> Option<(Header, &[u8])> {
    let (head, mut rest) = Header::read(packet)?;
    for _ in 0..head.messages {
        let len = u16::from_le_bytes([rest[2], rest[3]]) as usize;
        rest = &rest[4 + len..];
    }
    Some((head, rest))
}

/// The host's voice, as anybody can put it on who has heard one packet of its.
pub struct Voice {
    session: u32,
    seq: u16,
    pub run: u8,
    /// Of the last snapshot sent.
    pub tick: u32,
}

impl Voice {
    pub fn hear(duo: &mut Duo) -> Voice {
        duo.wire.net().tape = Some(Vec::new());
        duo.pass(0.2);
        let tape = duo.wire.net().tape.take().unwrap();
        let mut told = tape.iter().rev().filter_map(|p| opened(p));
        let (head, part) = told
            .find(|(h, rest)| h.from_host && rest.len() > 14)
            .expect("the host tells its guest something");
        Voice {
            session: head.session,
            seq: head.seq,
            run: part[0],
            tick: u32::from_le_bytes([part[2], part[3], part[4], part[5]]),
        }
    }

    /// Forty packets on: the host's own next ones are still let in.
    pub fn says(&mut self, payload: &[u8]) -> Vec<u8> {
        self.seq = self.seq.wrapping_add(1);
        let mut packet = Vec::new();
        Header {
            session: self.session,
            seq: self.seq.wrapping_add(40),
            ack: None,
            ack_delay: 0,
            from_host: true,
            messages: 0,
            lossy: true,
        }
        .write(&mut packet);
        packet.extend_from_slice(payload);
        packet
    }

    /// This world, in full.
    pub fn tells(&mut self, world: &World) -> Vec<Vec<u8>> {
        let mut shelf = Shelf::default();
        shelf.put(world, self.run);
        let parts = encode_since(&shelf, world, None, InputReport::default(), PART);
        parts.iter().map(|p| self.says(p)).collect()
    }
}

/// A run among forty zombies that stand about.
pub fn among_standing_ones() -> Duo {
    script(|s| {
        *s = Script {
            harmless: true,
            fill_to: 40,
            ..Default::default()
        }
    });
    let mut duo = Duo::new(3, CALM, Carrier::Wifi, config(Scenario::Quiet));
    (duo.host.thumb.idle, duo.guest.thumb.idle) = (true, true);
    duo.play();
    duo.pass(3.0);
    duo
}

pub fn furthest(duo: &Duo) -> f32 {
    let (host, guest) = (duo.host.world(), duo.guest.world());
    let off = |p: &sev_sim::Piece| {
        let same = guest.pieces.iter().find(|q| q.id == p.id);
        same.map_or(f32::INFINITY, |q| q.pos.distance(p.pos))
    };
    host.pieces.iter().map(off).fold(0.0, f32::max)
}

/// One packet with the host's name on it, for the tick that the host tells next, moves one zombie by five metres. Before version 6 the next
/// snapshot put that right. Now the next ones are told as changes to it.
#[test]
fn one_false_snapshot_is_put_right_by_those_that_follow() {
    let mut off = Vec::new();
    // Which of the next ticks is told is not known to whoever forges it: a few guesses.
    for ahead in 1..=8 {
        let mut duo = among_standing_ones();
        assert!(furthest(&duo) < 0.1, "{}", furthest(&duo));
        let mut voice = Voice::hear(&mut duo);
        let mut world = duo.host.world().clone();
        world.tick = voice.tick + ahead;
        let moved = &mut world.pieces[5];
        moved.pos.x += if moved.pos.x > 0.0 { -5.0 } else { 5.0 };
        let packets = voice.tells(&world);
        assert_eq!(packets.len(), 1);
        duo.wire.replay(&packets);
        let mut seen = Vec::new();
        for _ in 0..15 {
            duo.pass(2.0);
            seen.push(furthest(&duo));
        }
        assert!(duo.both(|p| *p == Phase::Playing));
        println!("{ahead} ticks ahead, off by, every two seconds: {seen:.2?}");
        off.push(seen[14]);
    }
    assert!(
        off.iter().all(|m| *m < 1.0),
        "after half a minute: {off:.2?}"
    );
}

/// The same without a network: the guest's shelf holds a false snapshot 100, and the host tells 200 more of a world that stands still.
#[test]
fn a_guest_notices_that_what_it_builds_on_is_false() {
    let mut world = busy_world(20);
    world.pieces.iter_mut().for_each(|p| {
        (p.vel, p.vy, p.y, p.mind) = (Vec2::ZERO, 0.0, 0.0, Mind::Roam);
    });
    let (mut host, mut guest) = (Shelf::default(), Shelf::default());
    world.tick = 100;
    host.put(&world, 1);
    let mut lie = world.clone();
    lie.pieces[5].pos.x += 5.0;
    for part in told(&lie).1 {
        guest.add(&read(&part, &guest).unwrap());
    }
    let mut last = None;
    for _ in 0..200 {
        world.tick += 2;
        host.put(&world, 1);
        let base = guest.newest_whole();
        for part in encode_since(&host, &world, base, InputReport::default(), PART) {
            // One that it cannot read it says nothing of, and is told in full once what it has is too old.
            if let Some(part) = read(&part, &guest) {
                guest.add(&part);
                last = part
                    .records
                    .iter()
                    .find(|r| r.id == world.pieces[5].id)
                    .cloned();
            }
        }
    }
    assert_eq!(guest.newest_whole(), Some(500));
    let off = last.unwrap().piece(500).pos.distance(world.pieces[5].pos);
    assert!(off < 0.1, "{off} m off after 200 snapshots");
}

/// One packet with the host's name on it and a tick of a minute from now.
#[test]
fn one_snapshot_of_the_future_does_not_shut_out_those_of_the_present() {
    let mut duo = among_standing_ones();
    let mut voice = Voice::hear(&mut duo);
    let mut world = duo.host.world().clone();
    world.tick = voice.tick + 3600;
    let packets = voice.tells(&world);
    duo.wire.replay(&packets);
    duo.pass(0.5);
    let checks = |duo: &Duo| duo.guest.session.drift().unwrap().checks;
    let have = |duo: &Duo| duo.guest.session.guest_for_tests().replica.have();
    let bytes = |duo: &Duo| duo.host.session.stats().bytes_out;
    let before = (checks(&duo), bytes(&duo));
    duo.pass(20.0);
    let told = checks(&duo) - before.0;
    println!(
        "in twenty seconds the own samurai was put right {told} times; it says it has {:?} at tick {}; {:.1} kB/s",
        have(&duo),
        duo.host.world().tick,
        (bytes(&duo) - before.1) as f64 / 20_000.0
    );
    assert!(duo.both(|p| *p == Phase::Playing));
    assert!(told > 300 && have(&duo).unwrap() <= duo.host.world().tick);
}

// ------------------------------------------------------------------------------------------------------------------------- a host that means harm

pub fn told(world: &World) -> (Shelf, Vec<Vec<u8>>) {
    let mut shelf = Shelf::default();
    shelf.put(world, 1);
    let parts = encode_since(&shelf, world, None, InputReport::default(), PART);
    (shelf, parts)
}

pub fn phone_with(world: &World) -> Replica {
    let mut replica = Replica::new();
    for (i, part) in told(world).1.iter().enumerate() {
        let part = replica.read(part).expect("it can be read");
        replica.insert(0.0, part, i == 0, true);
    }
    replica
}

/// Events wait for the picture to get to their tick, in the order in which they came. One of a tick that never comes stands in front of all others.
#[test]
fn one_event_of_the_far_future_does_not_hold_up_the_rest() {
    let hurt = Event::Tripped {
        player: 1,
        piece: 2,
    };
    let heard = [false, true].map(|far| heard_after(far, hurt));
    println!("without and with it: {heard:?}");
    assert!(heard[0].contains(&Event::TunnelIn) && heard[0].contains(&hurt));
    assert!(heard[1].contains(&Event::TunnelIn) && heard[1].contains(&hurt));
}

fn heard_after(far: bool, hurt: Event) -> Vec<Event> {
    let mut world = busy_world(3);
    world.tick = 100;
    let mut replica = phone_with(&world);
    if far {
        replica.push_events(4_000_000_000, vec![Event::Horn], 1);
        // As many wind-ups of nobody as may wait take the place of the word that this phone's own samurai was hurt.
        let nobody = Event::WindUp {
            piece: 4_000_000_000,
            attack: AttackKind::Swat,
        };
        (0..64).for_each(|_| replica.push_events(4_000_000_000, vec![nobody; 16], 1));
    }
    world.tick = 160;
    for part in told(&world).1 {
        let part = replica.read(&part).unwrap();
        replica.insert(1.0, part, false, true);
    }
    replica.push_events(101, vec![Event::TunnelIn, hurt], 1);
    let mut out = Vec::new();
    for _ in 0..600 {
        replica.advance(DT as f64, 0.0, 2, false);
        replica.show(&mut world);
        replica.take_events(&mut out);
    }
    assert!(replica.at() > 150.0);
    out
}

/// The same over the network, in a real run: one packet with the host's name on it, and no cut is heard any more.
#[test]
fn one_packet_does_not_silence_a_run() {
    let mut heard = Vec::new();
    for forged in [false, true] {
        script(|s| {
            *s = Script {
                no_knockdowns: true,
                ..Default::default()
            }
        });
        let mut duo = Duo::new(31, CALM, Carrier::Wifi, config(Scenario::Stress));
        duo.wire.net().tape = Some(Vec::new());
        duo.play();
        duo.pass(1.0);
        let tape = duo.wire.net().tape.take().unwrap();
        assert!(tape.len() < 4000, "all of it is on the tape");
        // The number of the last message that cannot be lost.
        let mut last = 0;
        for packet in tape.iter().filter(|p| from_host(p)) {
            let Some((head, mut rest)) = Header::read(packet) else {
                continue;
            };
            for _ in 0..head.messages {
                last = last.max(u16::from_le_bytes([rest[0], rest[1]]));
                rest = &rest[4 + u16::from_le_bytes([rest[2], rest[3]]) as usize..];
            }
        }
        let mut voice = Voice::hear(&mut duo);
        if forged {
            // Nobody knows how many there have been since: one packet holds the next thirty-one.
            let never = event_messages(4_000_000_000, &[Event::Horn]).remove(0);
            let mut packet = voice.says(&[]);
            let (mut head, _) = Header::read(&packet).unwrap();
            (head.messages, head.lossy) = (31, false);
            packet.clear();
            head.write(&mut packet);
            for ahead in 1..=31u16 {
                packet.extend_from_slice(&(last + ahead).to_le_bytes());
                packet.extend_from_slice(&(never.len() as u16).to_le_bytes());
                packet.extend_from_slice(&never);
            }
            duo.wire.replay(&[packet]);
        }
        duo.pass(3.0);
        let cuts = |phone: &Phone| {
            let is_cut = |e: &&Event| matches!(e, Event::Cut { .. });
            phone.events.iter().filter(is_cut).count()
        };
        let before = (cuts(&duo.host), cuts(&duo.guest));
        duo.pass(20.0);
        // Neither has noticed anything.
        assert!(duo.both(|p| *p == Phase::Playing));
        assert_eq!(duo.guest.phases.last(), Some(&Phase::Playing));
        println!("the guest's screens: {:?}", duo.guest.phases);
        heard.push((cuts(&duo.host) - before.0, cuts(&duo.guest) - before.1));
    }
    println!("cuts on the host and heard by the guest, without and with it: {heard:?}");
    assert!(heard[0].0 > 5 && heard[0].1 > 5);
    assert!(heard[1].0 > 5 && heard[1].1 > 5);
}

/// "Struck by this one, struck by that one": each of them is drawn later, and all that wait are looked through for each that comes.
#[test]
fn hurts_by_ever_new_pieces_do_not_pile_up() {
    let mut seconds = Vec::new();
    for many in [1000, 5000, 20_000u32] {
        let mut world = busy_world(3);
        world.tick = 100;
        let mut replica = phone_with(&world);
        let start = worked();
        for piece in 10..10 + many {
            let blow = Event::Strike {
                piece,
                attack: AttackKind::Swat,
            };
            let hurt = Event::Tripped { player: 1, piece };
            replica.push_events(100, vec![blow, hurt], 1);
        }
        seconds.push(worked() - start);
    }
    // An event of either kind takes three to seven bytes, so 20,000 pairs are some 200 packets: what a phone reads in one frame.
    println!("1,000, 5,000 and 20,000 in one frame: {seconds:.4?} s");
    assert!(seconds[2] < GUEST_FRAME, "{seconds:?}");
}

/// A small part told as changes to a full place, again and again: for each of them the whole place is copied and gone through, though this phone has
/// had all of that tick already.
#[test]
fn a_part_that_says_nothing_new_costs_next_to_nothing() {
    let mut duo = among_standing_ones();
    let mut voice = Voice::hear(&mut duo);
    // From here on nobody but the voice is heard.
    duo.host.stall(1000.0);
    duo.pass(0.1);
    let mut world = busy_world(512);
    world.players = duo.host.world().players.clone();
    world.pieces.iter_mut().for_each(|p| {
        (p.vel, p.vy, p.y, p.mind) = (Vec2::ZERO, 0.0, 0.0, Mind::Roam);
    });
    world.tick = voice.tick + 2;
    let mut shelf = Shelf::default();
    shelf.put(&world, voice.run);
    let parts = encode_since(&shelf, &world, None, InputReport::default(), PART);
    let packets: Vec<Vec<u8>> = parts.iter().map(|p| voice.says(p)).collect();
    duo.wire.replay(&packets);
    duo.pass(0.1);
    world.tick += 2;
    shelf.put(&world, voice.run);
    let base = Some(world.tick - 2);
    let small = encode_since(&shelf, &world, base, InputReport::default(), PART).remove(0);
    let small = without_globals(&small);
    assert!(read(&small, &shelf).is_some());
    let mut costs = Vec::new();
    for many in [0, 16, 64, 256] {
        duo.guest.cost = Some(Vec::new());
        for _ in 0..40 {
            let packets: Vec<Vec<u8>> = (0..many.max(1)).map(|_| voice.says(&small)).collect();
            duo.wire.replay(&packets);
            duo.pass(1.0 / 60.0);
        }
        assert_eq!(duo.guest.phase(), Phase::Playing);
        assert!(duo.guest.world().pieces.len() > 500);
        let (usual, high) = usual_and_high(duo.guest.cost.take().unwrap());
        println!(
            "{many} packets of {} bytes a frame, {:.0} kB/s: {:.2} ms a frame, 99 of 100 under {:.2}",
            small.len() + 16,
            many as f64 * 60.0 * (small.len() + 16) as f64 / 1000.0,
            usual * 1000.0,
            high * 1000.0
        );
        costs.push(usual);
    }
    assert!(costs[2] < costs[0] + GUEST_FRAME, "{costs:?}");
}

/// Five hundred that charge without a way, each worked out in many steps, twice, in every frame: one snapshot every second and a half is enough.
#[test]
fn whatever_is_announced_a_frame_stays_short() {
    let mut world = busy_world(512);
    world.tick = 500;
    world.pieces.iter_mut().for_each(|p| {
        (p.parts, p.shape) = (Parts::ALL, shape_of(Parts::ALL));
        p.origin = p.id;
        p.mind = Mind::Strike {
            attack: AttackKind::LegCharge,
            t: 0.0,
            total: 4.0,
        };
    });
    let mut costs = Vec::new();
    for ahead in [5.0, 48.0, 90.0] {
        let mut replica = phone_with(&world);
        let mut view = world.clone();
        let mut each = Vec::new();
        for frame in 0..60 {
            replica.own = Some(500.0 + ahead + frame as f64 / 4.0);
            let start = worked();
            replica.advance(DT as f64, 0.0, 2, false);
            replica.show(&mut view);
            each.push(worked() - start);
        }
        // As many as there are zombies in the rules, and no more.
        let shown = view.pieces.iter().filter(|p| replica.ahead.is_shown(p.id));
        assert_eq!(shown.count(), 32);
        costs.push(usual_and_high(each).0);
    }
    println!("5, 48 and 90 ticks ahead: {costs:.5?} s a frame");
    assert!(costs[2] < GUEST_FRAME, "{costs:?}");
}

/// A thousand loose legs, each of a zombie of its own that never adds up, and half a second later a thousand others.
#[test]
fn zombies_that_never_add_up_do_not_hold_up_a_frame() {
    let mut world = busy_world(512);
    world.tick = 500;
    let mut replica = phone_with(&world);
    let mut view = world.clone();
    let mut costs = Vec::new();
    for round in 1..6u32 {
        for half in 0..2 {
            let mut some = busy_world(512);
            some.tick = 500 + round * 24;
            for (i, p) in some.pieces.iter_mut().enumerate() {
                p.id = half * 512 + i as u32;
                p.origin = round * 10_000 + p.id;
                (p.parts, p.shape) = (Parts::LEG_L, shape_of(Parts::LEG_L));
                (p.mind, p.vel) = (Mind::Roam, Vec2::ZERO);
            }
            for (i, mut bytes) in told(&some).1.into_iter().enumerate() {
                // Every part speaks for its own ids and nobody for those above.
                if i == 0 && half == 1 {
                    bytes[6..10].copy_from_slice(&512u32.to_le_bytes());
                }
                if bytes[10..14] == [0xff; 4] {
                    bytes[10..14].copy_from_slice(&(half * 512 + 511).to_le_bytes());
                }
                if let Some(part) = replica.read(&bytes) {
                    replica.insert(0.0, part, false, true);
                }
            }
        }
        for _ in 0..24 {
            let start = worked();
            replica.advance(DT as f64, 0.0, 2, false);
            replica.show(&mut view);
            costs.push(worked() - start);
        }
    }
    let (usual, high) = usual_and_high(costs);
    println!(
        "{} pieces: {:.2} ms a frame, 99 of 100 under {:.2}",
        view.pieces.len(),
        usual * 1000.0,
        high * 1000.0
    );
    assert!(usual < GUEST_FRAME, "{usual}");
}

// ------------------------------------------------------------------------------------------------------------------------ a guest that means harm

/// Two of three guests behave for ten seconds. Then both say in every one of many packets that they have another snapshot, and the second reads and
/// confirms nothing more. The host's frame stays short and the third is told no more than before. The one that confirms nothing
/// new gets the longest wind-ups there are, as anybody on a poor link does, and the others get no more than they had.
#[test]
fn what_a_guest_says_it_has_costs_nobody_else_anything() {
    script(|s| {
        *s = Script {
            harmless: true,
            crowd: Some(Crowd::Worst),
            ..Default::default()
        }
    });
    let mut party = Party::new(2, 21, CALM, config(Scenario::Quiet));
    let mut bad: Vec<Crow> = [80, 81].map(|join| Crow::joins(&mut party, join)).into();
    party.all_ready();
    for _ in 0..240 {
        bad.iter_mut().for_each(Crow::hears);
        party.pass(0.02);
    }
    assert!(party.all(|p| *p == Phase::Playing));
    let mut dice = Dice(4);
    let mut found = Vec::new();
    for busy in [false, true] {
        let before = party.phones[1].session.stats().bytes_in;
        party.phones[0].cost = Some(Vec::new());
        for _ in 0..600 {
            let tick = party.phones[0].world().tick;
            let now = party.wire.net().now;
            for (i, crow) in bad.iter_mut().enumerate() {
                if !busy || i == 0 {
                    crow.hears();
                }
                for _ in 0..if busy { 20 } else { 1 } {
                    let back = if busy { dice.below(95) as u32 } else { 6 };
                    let inputs = Inputs {
                        epoch: 1,
                        // Sixty a second, like anybody else's.
                        newest: (now * 60.0) as u32,
                        mvs: vec![[0; 2]; 10],
                        actions: Vec::new(),
                        have: Some(tick.saturating_sub(back) as u16),
                    };
                    let payload = vec![(inputs.write(), None)];
                    for packet in crow.channel.packets(now, payload, true) {
                        crow.link.send(&packet);
                    }
                }
            }
            party.pass(1.0 / 60.0);
        }
        let bytes = party.phones[1].session.stats().bytes_in - before;
        let cost = usual_and_high(party.phones[0].cost.take().unwrap());
        let late = script(|s| s.late);
        println!("busy: {busy}; the host's frame {cost:.5?} s; late {late:?}; {bytes} bytes to the honest one");
        found.push((cost, late, bytes));
    }
    assert!(party.all(|p| *p == Phase::Playing));
    let (calm, busy) = (&found[0], &found[1]);
    assert!(busy.0 .1 < LONGEST_FRAME && busy.2 < calm.2 * 11 / 10);
    assert!(calm.1[1..].iter().all(|l| *l < 8), "{:?}", calm.1);
    assert!(
        busy.1[1] == calm.1[1] && busy.1[3] == LATE_MOST,
        "{:?}",
        busy.1
    );
}

// ------------------------------------------------------------------------------------------------------------------------------ do they still agree

/// The host stops the game and sends all of it, without a piece that has just gone. After that a straggler from before comes in: the piece is there
/// again, and stays for as long as the game stands still.
#[test]
fn a_late_packet_brings_nothing_back() {
    let mut world = busy_world(12);
    let mut packets = Vec::new();
    for tick in [100, 102, 104, 106] {
        world.tick = tick;
        if tick == 104 {
            world.pieces.pop();
        }
        packets.push(told(&world).1);
    }
    let mut replica = phone_with(&busy_world(1));
    let take = |replica: &mut Replica, i: usize, first: bool| {
        for part in &packets[i] {
            let part = replica.read(part).unwrap();
            replica.insert(0.0, part, first, true);
        }
    };
    for i in [0, 2, 3] {
        take(&mut replica, i, i == 0);
    }
    let mut view = world.clone();
    let mut wait = |replica: &mut Replica| {
        for _ in 0..600 {
            replica.advance(DT as f64, 0.0, 2, false);
            replica.show(&mut view);
        }
        view.pieces.len()
    };
    assert_eq!(wait(&mut replica), 11);
    take(&mut replica, 1, false);
    assert_eq!(wait(&mut replica), 11, "ten seconds after the straggler");
}

/// The tick in which the game stops is told twice: as one of many, and in full so that it cannot be lost. If parts of both come in turn, each of
/// them begins that snapshot anew, and it is never whole. A piece that went in that tick then waits for the rest, and the clock stands still.
#[test]
fn the_last_tick_told_in_two_ways_is_whole_in_the_end() {
    let mut world = busy_world(170);
    world.tick = 100;
    let mut replica = phone_with(&world);
    world.pieces.pop();
    world.tick = 102;
    let mut shelf = Shelf::default();
    shelf.put(&world, 1);
    let cut = |most: usize| encode_since(&shelf, &world, None, InputReport::default(), most);
    let (one, two) = (cut(PART), cut(PART * 5 / 4));
    assert!(one.len() > 2 && two.len() > 2);
    // The last of those that cannot be lost was lost once, and came after the last of the others.
    let (last, first) = two.split_last().unwrap();
    for part in first.iter().chain([one.last().unwrap(), last]) {
        let part = replica.read(part).unwrap();
        replica.insert(0.0, part, false, true);
    }
    let mut view = world.clone();
    for _ in 0..600 {
        replica.advance(DT as f64, 0.0, 2, false);
        replica.show(&mut view);
    }
    println!(
        "all of tick 102 has come; it has {:?} and shows {} pieces",
        replica.have(),
        view.pieces.len()
    );
    assert_eq!((replica.have(), view.pieces.len()), (Some(102), 169));
}

/// Everything about a world that stands still, on the host and on a guest.
fn same(host: &World, guest: &World) -> Result<(), String> {
    if (host.tick, host.pieces.len()) != (guest.tick, guest.pieces.len()) {
        let ids = |w: &World| w.pieces.iter().map(|p| p.id).collect::<Vec<_>>();
        return Err(format!(
            "tick {} and {}; {:?} and {:?}",
            host.tick,
            guest.tick,
            ids(host),
            ids(guest)
        ));
    }
    let mut pieces: Vec<_> = host.pieces.iter().collect();
    pieces.sort_by_key(|p| p.id);
    for (p, q) in pieces.into_iter().zip(&guest.pieces) {
        let looks = |p: &sev_sim::Piece| {
            let state = State::of(&p.mind, p.homeward);
            (p.id, p.origin, p.kind, p.legs, p.parts, p.target, state)
        };
        let turned = (p.yaw - q.yaw + 3.2).rem_euclid(std::f32::consts::TAU) - 3.2;
        let near = p.pos.distance(q.pos) < 0.01 && (p.y - q.y).abs() < 0.02 && turned.abs() < 0.02;
        if looks(p) != looks(q) || !near {
            return Err(format!("{p:?}\n{q:?}"));
        }
    }
    let far = |(a, b): (&Samurai, &Samurai)| a.pos.distance(b.pos);
    let worst = host.players.iter().zip(&guest.players).map(far);
    let worst = worst.fold(0.0, f32::max);
    let floor = |w: &World| {
        let mut ways: Vec<_> = w.ways.iter().map(|w| (w.piece, w.from, w.ticks)).collect();
        let mut rings: Vec<_> = w.circles.iter().map(|c| (c.piece, c.lands)).collect();
        ways.sort_unstable();
        rings.sort_unstable();
        let falls = |s: &sev_sim::Stall| std::mem::discriminant(s);
        (ways, rings, w.stalls.each_ref().map(falls), w.rescues)
    };
    if floor(host) != floor(guest) {
        return Err(format!("{:?}\n{:?}", floor(host), floor(guest)));
    }
    if worst > 0.02 || host.score != guest.score {
        return Err(format!(
            "a samurai is {worst} m off, {:?} and {:?}",
            host.score, guest.score
        ));
    }
    Ok(())
}

/// Four phones that cut whatever comes, in every weather. Somebody drops out and comes back, somebody stops the game, a run ends and another begins,
/// in any order. Whenever it stands still, all four show the same.
#[test]
fn whenever_the_game_stops_everybody_shows_the_same() {
    let (mut stops, mut returns, mut runs) = (0, 0, 0);
    for (seed, weather) in seeds(40).flat_map(|s| [(s, CALM), (s, ROUGH), (s, POOR)]) {
        script(|s| {
            *s = Script {
                no_knockdowns: true,
                fill_to: 90,
                crowd: (seed % 2 == 0).then_some(Crowd::Worst),
                ..Default::default()
            }
        });
        let mut dice = Dice(seed * 7 + weather.loss as u64);
        let mut party = Party::new(4, seed, weather, config(Scenario::Stress));
        party.play();
        for round in 0..5 {
            let what = format!("seed {seed}, loss {}, round {round}", weather.loss);
            party.pass(1.0 + dice.unit() * 2.0);
            match dice.below(3) {
                0 => {
                    let who = 1 + dice.below(3);
                    party.wire.cut(who, true);
                    party.pass(1.0 + dice.unit() * 4.0);
                    party.wire.cut(who, false);
                    party.pass(3.0);
                    let back = party.pass_until(6.0, |p| p.all(|p| *p == Phase::Playing));
                    assert!(back, "{what}: {:?}", party.phases());
                    returns += 1;
                }
                1 => {
                    let tick = party.phones[0].world().tick;
                    script(|s| s.end_at = Some(tick + 5));
                    let over = party.pass_until(5.0, |p| p.all(|p| *p == Phase::Results));
                    assert!(over, "{what}: {:?}", party.phases());
                    script(|s| s.end_at = None);
                    party.phones.iter_mut().for_each(|p| p.session.play_again());
                    let on = party.pass_until(9.0, |p| p.all(|p| *p == Phase::Playing));
                    assert!(on, "{what}: {:?}", party.phases());
                    party.pass(dice.unit() * 2.0);
                    runs += 1;
                }
                _ => {}
            }
            let who = dice.below(4);
            party.phones[who].session.pause();
            let is_paused = |p: &Phase| matches!(p, Phase::Paused { .. });
            assert!(party.pass_until(4.0, |p| p.all(is_paused)), "{what}");
            party.pass(1.5);
            for i in 1..4 {
                let (host, guest) = (party.phones[0].world(), party.phones[i].world());
                if let Err(why) = same(host, guest) {
                    panic!("{what}, phone {i}: {why}");
                }
            }
            stops += 1;
            let who = dice.below(4);
            party.phones[who].session.resume();
            let on = party.pass_until(8.0, |p| p.all(|p| *p == Phase::Playing));
            assert!(on, "{what}: {:?}", party.phases());
        }
    }
    println!("{stops} stops, {returns} returns, {runs} runs: all the same");
}

type Told = Vec<Record>;

thread_local! {
    /// What the host has to tell of the pieces, by tick.
    static TRUTH: RefCell<Vec<(u32, Told)>> = RefCell::default();
}

/// The watched simulation, with a list of all it was.
struct Written(Box<dyn Run>);

impl Written {
    fn write(self) -> Written {
        let world = self.0.world();
        TRUTH.with(|t| t.borrow_mut().push((world.tick, records(world))));
        self
    }
}

impl Run for Written {
    fn step(&mut self, inputs: &[PlayerInput]) {
        self.0.step(inputs);
        let world = self.0.world();
        TRUTH.with(|t| t.borrow_mut().push((world.tick, records(world))));
    }
    fn world(&self) -> &World {
        self.0.world()
    }
    fn events(&self) -> &[Event] {
        self.0.events()
    }
    fn set_here(&mut self, player: u8, here: bool) {
        self.0.set_here(player, here);
    }
    fn set_late(&mut self, player: u8, ticks: u8) {
        self.0.set_late(player, ticks);
    }
    fn set_sight(&mut self, player: u8, late: u8, sight: Option<Sight>) {
        self.0.set_sight(player, late, sight);
    }
}

const WRITTEN: Rules = Rules {
    new_run: |config: RunConfig| {
        TRUTH.with(|t| t.borrow_mut().clear());
        Box::new(Written((WATCHED.new_run)(config)).write())
    },
    ..WATCHED
};

/// In every frame, while they play: everything that the guest keeps of any tick is to the last bit what the host had in that tick, and of the newest
/// snapshot that it says it has nothing is missing and nothing is there that had gone. Every stop sends all of it anew, so there are few.
#[test]
fn what_is_told_as_changes_is_to_the_last_bit_what_the_host_has() {
    for (seed, weather) in seeds(40).flat_map(|s| [(s, CALM), (s, ROUGH), (s, POOR)]) {
        script(|s| {
            *s = Script {
                no_knockdowns: true,
                fill_to: 60,
                crowd: Some([Crowd::Real, Crowd::Worst][seed as usize % 2]),
                ..Default::default()
            }
        });
        let mut duo = duo_with(
            seed,
            Carrier::Wifi,
            weather,
            config(Scenario::Stress),
            WRITTEN,
        );
        duo.play();
        duo.pass(2.0);
        let mut dice = Dice(seed + 900);
        let (mut looked, mut newest, mut cuts, mut left) = (0u64, 0, 0, 0u64);
        for frame in 0..60 * 25 {
            // A third of a second without a word now and then, and once so long that it has to come back.
            if dice.below(240) == 0 {
                duo.wire.cut(1, true);
                duo.pass(0.1 + dice.unit() * 0.6);
                duo.wire.cut(1, false);
                cuts += 1;
            }
            if frame == 700 {
                duo.wire.cut(1, true);
                duo.pass(3.5);
                duo.wire.cut(1, false);
                assert!(duo.pass_until(9.0, |d| d.both(|p| *p == Phase::Playing)));
            }
            duo.pass(1.0 / 60.0);
            let guest = &duo.guest.session.guest_for_tests().replica;
            assert_eq!(guest.distrusted(), None, "seed {seed}, frame {frame}");
            let (Some(have), true) = (guest.have(), duo.guest.phase() == Phase::Playing) else {
                continue;
            };
            TRUTH.with(|truth| {
                let truth = truth.borrow();
                let at = |tick: u32| {
                    let i = truth
                        .binary_search_by_key(&tick, |t| t.0)
                        .expect("a tick there was");
                    &truth[i].1
                };
                for (id, track) in &guest.tracks {
                    let (tick, record) = track.last.as_ref().unwrap();
                    if *tick < have {
                        // Word from before it went, which came last: see "a late packet".
                        left += 1;
                        continue;
                    }
                    let real = at(*tick).iter().find(|r| r.id == *id);
                    assert_eq!(Some(record), real, "seed {seed}, tick {tick}");
                    looked += 1;
                }
                if have == guest.newest {
                    let is_new = |t: &&crate::replica::Track| t.last.as_ref().unwrap().0 >= have;
                    let here = guest.tracks.values().filter(is_new).count();
                    assert_eq!(here, at(have).len(), "seed {seed}, tick {have}");
                    newest += 1;
                }
            });
        }
        println!(
            "seed {seed}, loss {}: {looked} pieces, {newest} whole snapshots, {cuts} silences, {left} left over",
            weather.loss
        );
        assert!(looked > 50_000 && newest > 300 && left == 0);
    }
}

/// After eighteen minutes the lower half of the tick, by which a guest says what it has, begins again at nought: nothing is told in full because of it,
/// and nothing is wrong.
#[test]
fn nothing_happens_as_the_lower_half_of_the_tick_begins_again() {
    script(|s| {
        *s = Script {
            no_knockdowns: true,
            crowd: Some(Crowd::Worst),
            skip_to: 1085,
            ..Default::default()
        }
    });
    let mut duo = duo_with(5, Carrier::Wifi, CALM, config(Scenario::Stress), WRITTEN);
    duo.play();
    let (mut looked, mut sizes) = (0, Vec::new());
    let mut had = Vec::new();
    // From some seconds before to some after.
    for from in [65_236, 65_436, 65_636, 65_836u32] {
        assert!(duo.pass_until(20.0, |d| d.host.world().tick >= from));
        let before = duo.host.session.stats().bytes_out;
        while duo.host.world().tick < from + 200 {
            duo.pass(1.0 / 60.0);
            let guest = &duo.guest.session.guest_for_tests().replica;
            had.push(duo.host.world().tick - guest.have().unwrap());
            TRUTH.with(|truth| {
                let truth = truth.borrow();
                for (id, track) in &guest.tracks {
                    let (tick, record) = track.last.as_ref().unwrap();
                    let i = truth.binary_search_by_key(tick, |t| t.0).unwrap();
                    let real = truth[i].1.iter().find(|r| r.id == *id);
                    assert_eq!(Some(record), real, "tick {tick}");
                    looked += 1;
                }
            });
        }
        sizes.push(duo.host.session.stats().bytes_out - before);
    }
    let behind = had.iter().max().unwrap();
    println!("{looked} pieces alike; bytes in each 200 ticks, the second pair after it: {sizes:?}; never more than {behind} ticks behind");
    assert!(looked > 50_000 && *behind < 12);
    let (least, most) = (sizes.iter().min().unwrap(), sizes.iter().max().unwrap());
    assert!(*most < least * 3 / 2, "{sizes:?}");
}

// ------------------------------------------------------------------------------------------------------------------------------- the own clock

const ROUND: u32 = 200;
const WIND: u32 = 54;

/// One that winds up, strikes and gets over it, again and again.
struct Swatter {
    sim: Sim,
    world: World,
    events: Vec<Event>,
    late: u32,
    /// As it was told when the wind-up began.
    more: u32,
}

impl Run for Swatter {
    fn step(&mut self, inputs: &[PlayerInput]) {
        let real = &mut self.sim.world_mut().pieces;
        real.iter_mut()
            .for_each(|p| p.mind = Mind::Arrive { t: 0.0 });
        self.sim.step(inputs);
        self.world.clone_from(self.sim.world());
        let n = self.world.tick % ROUND;
        if n == 0 {
            self.more = self.late;
        }
        let (wind, p) = (WIND + self.more, &mut self.world.pieces[0]);
        let secs = |ticks: u32| ticks as f32 * DT;
        let attack = AttackKind::Swat;
        (p.pos, p.vel) = (Vec2::new(3.0, 3.0), Vec2::ZERO);
        p.mind = match n {
            n if n < wind => Mind::WindUp {
                attack,
                t: secs(n),
                total: secs(wind) - 1e-3,
            },
            n if n < wind + 9 => Mind::Strike {
                attack,
                t: secs(n - wind),
                total: secs(9) - 1e-3,
            },
            n if n < wind + 40 => Mind::Recover {
                t: secs(n - wind - 9),
                total: secs(31),
            },
            _ => Mind::Roam,
        };
        self.events = match n {
            0 => vec![Event::WindUp {
                piece: p.id,
                attack,
            }],
            n if n == wind => vec![Event::Strike {
                piece: p.id,
                attack,
            }],
            _ => Vec::new(),
        };
    }
    fn world(&self) -> &World {
        &self.world
    }
    fn events(&self) -> &[Event] {
        &self.events
    }
    fn set_here(&mut self, player: u8, here: bool) {
        self.sim.set_here(player, here);
    }
    fn set_late(&mut self, _: u8, ticks: u8) {
        self.late = ticks as u32;
    }
}

const SWATTING: Rules = Rules {
    new_run: |config: RunConfig| {
        let sim = Sim::new(config);
        Box::new(Swatter {
            world: sim.world().clone(),
            sim,
            events: Vec::new(),
            late: 0,
            more: 0,
        })
    },
    ..REAL
};

pub fn duo_with(
    seed: u64,
    carrier: Carrier,
    weather: Weather,
    config: RunConfig,
    rules: Rules,
) -> Duo {
    let wire = Wire::new(seed, weather);
    let (heron, otter) = (guest("Heron", 3), guest("Otter", 5));
    let door = Some(wire.listener());
    let host = Session::host_with(heron.clone(), config, door, carrier, rules);
    let join = Session::join_with(otter, heron, wire.dialler(), carrier, rules);
    Duo {
        wire,
        host: Phone::new(host, seed + 1, 1.0 / 60.0),
        guest: Phone::new(join, seed + 2, 1.0 / 61.7),
        check: |_| {},
    }
}

pub fn swatted(seed: u64, carrier: Carrier, weather: Weather) -> Duo {
    let mut duo = duo_with(seed, carrier, weather, config(Scenario::Quiet), SWATTING);
    (duo.host.thumb.idle, duo.guest.thumb.idle) = (true, true);
    duo.play();
    duo.pass(2.0);
    duo
}

pub fn blows(phone: &Phone) -> usize {
    let is_blow = |e: &&Event| matches!(e, Event::Strike { .. });
    phone.events.iter().filter(is_blow).count()
}

/// On a good link, with nothing that comes between: as many blows as on the host, and each of them seen as well as heard.
#[test]
fn on_a_good_link_every_blow_is_shown_and_none_that_is_not() {
    for (seed, carrier, weather) in [
        (1, Carrier::Wifi, CALM),
        (2, Carrier::Bluetooth, CALM),
        (3, Carrier::Bluetooth, RADIO),
    ] {
        let mut duo = swatted(seed, carrier, weather);
        // From one pause between two attacks to another.
        let calm = |d: &Duo| (150..190).contains(&(d.host.world().tick % ROUND));
        assert!(duo.pass_until(5.0, calm));
        let before = (blows(&duo.host), blows(&duo.guest));
        let (mut drawn, mut strikes, mut frames) = (0, false, 0);
        while frames < 60 * 60 || !calm(&duo) {
            frames += 1;
            duo.pass(1.0 / 60.0);
            let p = &duo.guest.world().pieces[0];
            let now = matches!(p.mind, Mind::Strike { .. });
            drawn += (now && !strikes) as usize;
            strikes = now;
        }
        let host = blows(&duo.host) - before.0;
        let heard = blows(&duo.guest) - before.1;
        println!("{carrier:?}: {host} blows, {heard} heard, {drawn} drawn");
        assert!(host > 15 && heard == host && drawn == host);
    }
}

/// Somebody stops the game around a blow: this phone, whose clock is ahead, has just seen it, and sees it again when the game goes on.
#[test]
fn a_blow_around_a_pause_is_struck_once() {
    let mut counts = Vec::new();
    for at in WIND - 4..WIND + 16 {
        let mut duo = swatted(10 + at as u64, Carrier::Wifi, CALM);
        let early = |d: &Duo| (100..150).contains(&(d.host.world().tick % ROUND));
        assert!(duo.pass_until(5.0, early));
        let start = (blows(&duo.host), blows(&duo.guest));
        assert!(duo.pass_until(5.0, |d| d.host.world().tick % ROUND < 20));
        assert!(duo.pass_until(5.0, |d| d.host.world().tick % ROUND >= at));
        duo.host.session.pause();
        // The last tick is the one in which all stand still. The blow came then, or comes later: that is what the host's own events say.
        let struck = blows(&duo.host) - start.0;
        duo.pass(1.0);
        let stopped = duo.host.world().tick % ROUND;
        duo.host.session.resume();
        assert!(duo.pass_until(6.0, |d| d.both(|p| *p == Phase::Playing)));
        duo.pass(1.5);
        let all = (blows(&duo.host) - start.0, blows(&duo.guest) - start.1);
        counts.push((stopped, struck, all.0, all.1));
    }
    println!("stopped in this tick of the attack, blows until then, blows on the host, on the guest: {counts:?}");
    assert!(counts.iter().all(|c| c.2 == c.3));
}

/// Three half minutes of the real game each, on good links and on bad ones: what the host says struck, what was seen to strike on the other phone, and
/// what of that never happened, was left out, or came twice.
#[test]
fn what_struck_and_what_was_seen_to_strike() {
    for (carrier, weather, name) in [
        (Carrier::Wifi, CALM, "good Wi-Fi"),
        (Carrier::Bluetooth, RADIO, "Bluetooth"),
        (Carrier::Wifi, ROUGH, "bad Wi-Fi"),
    ] {
        let (mut real, mut never, mut left_out, mut twice, mut hurts, mut unseen) =
            (0, 0, 0, 0, 0, 0);
        for seed in seeds(3) {
            script(|s| {
                *s = Script {
                    no_knockdowns: true,
                    ..Default::default()
                }
            });
            let mut duo = Duo::new(seed, weather, carrier, config(Scenario::Stress));
            duo.play();
            duo.pass(3.0);
            let (mut here, mut there): (Vec<_>, Vec<_>) = Default::default();
            let mut seen = (duo.host.events.len(), duo.guest.events.len());
            for frame in 0..60 * 30 {
                duo.pass(1.0 / 60.0);
                let blows = |phone: &Phone, from: usize, to: &mut Vec<(i32, u32, AttackKind)>| {
                    for e in &phone.events[from..] {
                        if let Event::Strike { piece, attack } = *e {
                            to.push((frame, piece, attack));
                        }
                    }
                };
                blows(&duo.host, seen.0, &mut here);
                blows(&duo.guest, seen.1, &mut there);
                for e in &duo.guest.events[seen.1..] {
                    if let Event::Hurt {
                        player: 1, piece, ..
                    } = *e
                    {
                        hurts += 1;
                        // Whoever is hurt must have seen that one strike not long before. A dash lasts for up to 72 frames, and hurts at its end as well.
                        let near = |b: &&(i32, u32, AttackKind)| b.1 == piece && frame - b.0 < 80;
                        unseen += !there.iter().any(|b| near(&b)) as usize;
                    }
                }
                seen = (duo.host.events.len(), duo.guest.events.len());
            }
            // Both ends of the half minute are open.
            let inside = |b: &&(i32, u32, AttackKind)| (30..60 * 30 - 30).contains(&b.0);
            let same = |a: &(i32, u32, AttackKind), b: &(i32, u32, AttackKind)| {
                a.1 == b.1 && a.2 == b.2 && (a.0 - b.0).abs() < 30
            };
            real += here.iter().filter(inside).count();
            left_out += (here.iter().filter(inside))
                .filter(|a| !there.iter().any(|b| same(a, b)))
                .count();
            never += (there.iter().filter(inside))
                .filter(|a| !here.iter().any(|b| same(a, b)))
                .count();
            for (i, a) in there.iter().enumerate() {
                let again = there[..i].iter().filter(|b| same(a, b)).count();
                let on_host = here.iter().filter(|b| same(a, b)).count();
                twice += (again > 0 && again >= on_host && on_host > 0) as usize;
            }
        }
        println!(
            "{name}: {real} blows; {never} seen that never came, {left_out} never seen, {twice} seen twice; \
             {hurts} hurts, {unseen} of them by one not seen to strike"
        );
        assert!(real > 30 && left_out == 0 && twice == 0);
        // On a bad link the word of the blow can come after the word of the hurt.
        assert!(unseen == 0 || weather.loss > 0.0);
        let most = if weather.loss > 0.0 { 4 } else { 10 };
        assert!(never * most <= real, "{never} of {real}");
    }
}

// ------------------------------------------------------------------------------------------------------------------------- the ends of the numbers

/// Ticks near the last that there is, the same piece told as gone and as there, attacks announced for the end of time, clocks before and after all
/// of it: nothing stops the phone, and nothing it shows is anything but a number.
#[test]
fn the_ends_of_the_numbers_and_pieces_that_come_back_stop_nothing() {
    let mut dice = Dice(77);
    let ends = [
        0,
        1,
        2,
        3599,
        65_535,
        65_536,
        u32::MAX - 3600,
        u32::MAX - 1,
        u32::MAX,
    ];
    let kinds = [
        AttackKind::Swat,
        AttackKind::LegCharge,
        AttackKind::Slam,
        AttackKind::Dash,
    ];
    let (mut shown, mut twice) = (0, 0);
    for round in 0..600u32 {
        let mut world = busy_world(40);
        world.tick = ends[dice.below(ends.len())];
        let mut replica = phone_with(&world);
        let mut view = world.clone();
        let mut out = Vec::new();
        for _ in 0..12 {
            let on = [0, 1, 2, 90, 3600][dice.below(5)];
            world.tick = world.tick.saturating_add(on);
            world.score.ticks = ends[dice.below(ends.len())];
            let attack = kinds[dice.below(4)];
            for p in &mut world.pieces {
                let total = [0.0, 0.016, 1.0, 4.0][dice.below(4)];
                let t = dice.unit() as f32 * 4.0;
                p.mind = match dice.below(4) {
                    0 => Mind::WindUp { attack, t, total },
                    1 => Mind::Strike { attack, t, total },
                    2 => Mind::Recover { t, total },
                    _ => Mind::Roam,
                };
            }
            // Some go, and come back.
            let from = dice.below(40);
            let gone: Vec<_> = world.pieces.drain(from.min(world.pieces.len())..).collect();
            for part in told(&world).1 {
                if let Some(part) = replica.read(&part) {
                    replica.insert(0.0, part, false, dice.below(2) == 0);
                }
            }
            world.pieces.extend(gone);
            let piece = dice.below(41) as u32;
            let blow = Event::Strike { piece, attack };
            let hurt = Event::Tripped { player: 1, piece };
            let tick = ends[dice.below(ends.len())];
            replica.push_events(tick, vec![blow, hurt], 1);
            let own = world.tick as f64 + dice.unit() * 200.0 - 100.0;
            replica.own = (dice.below(5) > 0).then_some(own);
            for _ in 0..3 {
                replica.advance(DT as f64, round as f64, 2, dice.below(2) == 0);
                replica.show(&mut view);
                replica.take_events(&mut out);
                for p in &view.pieces {
                    assert!(
                        p.pos.is_finite() && p.y.is_finite() && p.yaw.is_finite(),
                        "{p:?}"
                    );
                    assert!(p.vel.is_finite() && p.vy.is_finite() && p.aim.is_finite());
                }
                assert!(
                    view.pieces.windows(2).all(|w| w[0].id <= w[1].id),
                    "round {round}"
                );
                shown += view.pieces.len();
                twice += view
                    .pieces
                    .windows(2)
                    .filter(|w| w[0].id == w[1].id)
                    .count();
            }
        }
    }
    println!("{shown} pieces shown, {twice} of them twice");
    assert!(shown > 100_000, "{shown}");
}

/// A host that means harm goes on for ten minutes with ever new pieces: what the phone keeps of them does not grow.
#[test]
fn ever_new_pieces_do_not_fill_the_memory() {
    let mut world = busy_world(512);
    world.tick = 100;
    let mut replica = phone_with(&world);
    let mut view = world.clone();
    let mut most = (0, 0);
    for round in 1..300u32 {
        world.tick += 60;
        for (i, p) in world.pieces.iter_mut().enumerate() {
            p.id = round * 1000 + i as u32;
            p.origin = p.id;
        }
        for part in told(&world).1 {
            let part = replica.read(&part).expect("it can be read");
            replica.insert(round as f64, part, false, true);
        }
        replica.advance(1.0, round as f64, 2, true);
        replica.show(&mut view);
        most = (
            most.0.max(replica.tracks.len()),
            most.1.max(view.pieces.len()),
        );
        most.0 = most.0.max(replica.weight().1);
    }
    println!("at most {most:?} kept and shown");
    assert!(most.0 <= 64 * 512 && most.1 <= 1024, "{most:?}");
}

// ------------------------------------------------------------------------------------------------------------------------------- the older tests

/// The runs in bad weather excuse a blow too many on the other phone if its own clock has taken one back, but not if the host had that one all the
/// same: then it was struck twice.
#[test]
fn the_older_tests_notice_a_blow_that_is_struck_twice() {
    let strike = |piece| Event::Strike {
        piece,
        attack: AttackKind::Swat,
    };
    let host: Vec<Event> = (0..12).map(strike).collect();
    let mut phone = host.clone();
    phone.push(strike(5));
    let all = |events: &[Event]| super::runs::sorted(events, |_| true);
    let (host, phone) = (all(&host), all(&phone));
    let judged = std::panic::catch_unwind(|| {
        super::runs::agree_on_events(host, phone, &[strike(5)]);
    });
    assert!(judged.is_err(), "nothing noticed");
}
