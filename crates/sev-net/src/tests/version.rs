//! Two phones with the same version number have to mean the same by the same bytes, and to work out the same from them. Nothing but this test notices
//! if a build changes what is sent, or what is worked out from it, and keeps the number.

use crate::numbers::{attack_of, kind_of};
use crate::record::Sum;
use crate::snapshot::{encode_since, read, InputReport, Shelf, PART};
use crate::wire::*;
use crate::{Closed, Guest};
use glam::Vec2;
use sev_sim::{
    Action, Against, Bell, Circle, End, Event, FinalBlow, Mind, PassageOffer, Piece, Place,
    Response, RunConfig, Samurai, Scenario, Score, Seam, Shape, Side, Stall, Stance, Swing, Way,
    World,
};

/// The version, the checksum of all that is sent in the scene below, and that of what a guest makes of it. If either is another, the phones of
/// before no longer understand this one, or see something else than it does: raise [`PROTOCOL`], and put the new numbers here.
const AGREED: (u8, u32, u32) = (11, 0xcbe6_944b, 0xaefc_3e86);

/// Of bytes (FNV-1a). Whatever changes in them changes it.
struct Of(u32);

impl Of {
    fn new() -> Of {
        Of(0x811c_9dc5)
    }
    fn add(&mut self, bytes: &[u8]) {
        let len = (bytes.len() as u32).to_le_bytes();
        for b in len.iter().chain(bytes) {
            self.0 = (self.0 ^ *b as u32).wrapping_mul(0x0100_0193);
        }
    }
}

const PARTS: [u16; 10] = [0xff, 0xfd, 0x02, 0x54, 0x08, 0xa0, 0x100, 0x200, 0x05, 0x10];

/// Every kind, set of parts, state and attack there is, with numbers that are written down here and are no work of the rules.
fn scene(tick: u32) -> World {
    let at = |n: u32, from: f32, step: f32, many: u32| from + step * (n * 37 % many) as f32;
    let pieces = (0..130u32).map(|id| {
        let attack = attack_of(id % 18).unwrap();
        let (t, total) = ((id % 40) as f32 / 60.0, 0.75);
        let mind = match id % 11 {
            0 => Mind::Arrive { t },
            1 => Mind::Tumble { t, total },
            2 => Mind::Tripped { t, total },
            3 => Mind::WindUp { attack, t, total },
            4 => Mind::Strike { attack, t, total },
            5 => Mind::Recover { t, total },
            6 => Mind::Held { by: id - 1 },
            7 => Mind::Drum { t },
            8 => Mind::Away { t, total },
            9 => Mind::Thrown { t, total },
            _ => Mind::Roam,
        };
        let parts = sev_sim::Parts(PARTS[id as usize % PARTS.len()]);
        let high = id % 5 == 0;
        let mut piece = Piece {
            id: id * 3,
            origin: id / 4 * 12,
            kind: kind_of(id % 8).unwrap(),
            legs: kind_of(id / 8 % 8).unwrap(),
            shape: Shape::Whole,
            parts,
            pos: Vec2::new(at(id, -24.0, 0.2, 240), at(id, -17.0, 0.3, 113)),
            y: if high { 0.75 } else { 0.0 },
            vel: Vec2::new(at(id, -6.0, 0.125, 97), at(id, -4.0, 0.125, 64)),
            vy: if high { -3.0 } else { 0.0 },
            yaw: at(id, -3.0, 0.0625, 96),
            mind,
            aim: at(id, -3.0, 0.0625, 95),
            target: (id % 4) as u8,
            phase: at(id, 0.0, 0.015625, 64),
            born_swing: 0,
            timer: 0.0,
            timer2: 0.0,
            homeward: id % 20 == 9,
        };
        piece.settle();
        piece
    });
    let pieces: Vec<Piece> = pieces.collect();
    let marked = || pieces.iter().filter(|p| p.id % 7 == 0);
    let ways = marked().map(|p| Way {
        piece: p.id,
        points: std::array::from_fn(|k| p.pos + Vec2::new(k as f32 * 2.0, (k % 2) as f32)),
        count: 2 + (p.id % 4) as u8,
        half: 0.6,
        from: tick + 40,
        ticks: 72,
    });
    let circles = marked().map(|p| Circle {
        piece: p.id,
        at: p.pos,
        radius: 2.5,
        lands: tick + 60,
    });
    let winds = |p: &&Piece| matches!(p.mind, Mind::WindUp { .. });
    let off = |p: &Piece| (p.id, p.pos + Vec2::new(0.25, -0.5));
    let places = pieces.iter().filter(winds).step_by(2).map(off).collect();
    let (ways, circles) = (ways.collect(), circles.collect());
    let samurai = |n: u8, stance: Stance| Samurai {
        pos: Vec2::new(n as f32 - 1.5, 2.25),
        y: 0.0,
        vel: Vec2::new(1.5, -0.5),
        vy: 0.0,
        yaw: 0.5,
        stance,
        balance: 3 - n % 3,
        shield: 0.25,
        rescue: 0.5,
        last_action_num: 7,
        buffered: Some(Action::Slash(Swing::UpLeft)),
        connected: n != 2,
    };
    World {
        tick,
        players: vec![
            samurai(0, Stance::Free),
            samurai(
                1,
                Stance::Slash {
                    swing: Swing::DownRight,
                    t: 0.25,
                    centre: 1.0,
                },
            ),
            samurai(2, Stance::Away { t: 1.5 }),
            samurai(3, Stance::Down { t: 2.0 }),
        ],
        pieces,
        offer: Some(PassageOffer {
            passage: 1,
            from_max: true,
            left: 4.0,
            progress: [0, 1, 2, 0],
        }),
        score: Score {
            ticks: tick,
            passages: 3,
        },
        stalls: [
            Stall::Up { rest: 2.0 },
            Stall::Falling { t: 0.25 },
            Stall::Down { left: 3.0 },
            Stall::Rising { t: 0.5 },
        ],
        rescues: 2,
        over: Some(End::Fell(FinalBlow {
            player: 1,
            kind: sev_sim::ZombieKind::Boxer,
            shape: Shape::Upper,
            attack: sev_sim::AttackKind::GlovePunch,
        })),
        place: Place::Train,
        bell: Bell::Ring { t: 0.75 },
        ways,
        circles,
        places,
    }
}

/// A moment later: some have gone on as they did, some do something else, some have gone and others have come.
fn later(world: &World, ticks: u32) -> World {
    let mut next = scene(world.tick + ticks);
    next.pieces.retain(|p| p.id % 11 != 0);
    for p in &mut next.pieces {
        match p.id % 5 {
            0 => p.pos += p.vel * ticks as f32 / 60.0,
            1 => p.pos.x += 0.75,
            2 => p.yaw += 0.5,
            3 => p.mind = Mind::Roam,
            _ => {}
        }
    }
    for k in 0..6 {
        let mut new = next.pieces[k].clone();
        new.id = 1000 + k as u32 * 2;
        next.pieces.push(new);
    }
    next.ways.retain(|w| w.piece % 2 == 0);
    next.circles.retain(|c| c.piece % 2 == 1);
    next
}

/// One of every sort, as far as it has a form of its own.
fn events() -> Vec<Event> {
    let (player, piece, dir, at) = (1, 300, Vec2::new(0.5, -0.5), [1.0, 0.5, -2.0]);
    let attack = sev_sim::AttackKind::LegCharge;
    vec![
        Event::SwingStart {
            player,
            action: Action::Spin { clockwise: true },
            centre: 0.5,
        },
        Event::Cut {
            player,
            seam: Seam::Wrist(Side::Right),
            kind: sev_sim::ZombieKind::Hugger,
            kept: 300,
            loose: 301,
            at,
            dir,
        },
        Event::Bat {
            player,
            piece,
            at,
            dir,
        },
        Event::WindUp { piece, attack },
        Event::Strike { piece, attack },
        Event::Hurt {
            player,
            piece,
            balance: 2,
        },
        Event::Down { player },
        Event::Rescued { fallen: 1, by: 2 },
        Event::Director(Response::Mercy),
        Event::StallCut { player, stall: 1 },
        Event::Act { act: 1 },
        Event::RunOver,
        Event::Beam { player, balance: 1 },
        Event::Overboard { piece, at, dir },
        Event::BellHit { player },
        Event::Picked { by: 9, piece },
        Event::PlayerLeft { player },
        Event::Homeward { piece, home: 9 },
        Event::RamOver {
            piece,
            against: Against::Stall,
        },
        Event::Shoved { player, piece, dir },
        Event::Thrown { by: 9, piece },
        Event::CameDown { piece, pos: dir },
    ]
}

fn talk(sent: &mut Of) {
    let guest = Guest {
        name: "Name".into(),
        crest: 3,
    };
    let hello = Hello {
        guest: guest.clone(),
        back: Some(5),
        join: 6,
        attempt: 7,
        gave_up: false,
        echo: Some([8; 16]),
        proof: Some([9; 16]),
    };
    sent.add(&hello.signed(&[3; 16], 11));
    for message in [
        ToHost::Hello(hello),
        ToHost::Ready(true),
        ToHost::Pause,
        ToHost::Resume,
        ToHost::Again,
        ToHost::Bye,
    ] {
        sent.add(&control(&message));
    }
    let seat = SeatInfo {
        guest,
        ready: true,
        again: false,
        connected: true,
        gone: false,
    };
    let config = RunConfig {
        seed: 12,
        players: 4,
        scenario: Scenario::Night,
        aim_assist: true,
        passages: false,
        adaptive: true,
        place: Place::Snow,
    };
    let stage = |stage: Stage| ToGuest::Stage {
        stage,
        epoch: 2,
        tick: 900,
        agreed: Score {
            ticks: 800,
            passages: 1,
        },
    };
    for message in [
        ToGuest::Welcome {
            room: 1,
            token: Some([2; 16]),
        },
        ToGuest::Room {
            seats: vec![seat],
            you: 1,
            config,
        },
        stage(Stage::Lobby),
        stage(Stage::Countdown(3.0)),
        stage(Stage::Playing),
        stage(Stage::Paused { by: 1 }),
        stage(Stage::Waiting { seat: 1, left: 9.0 }),
        stage(Stage::Resuming(2.0)),
        stage(Stage::Results),
        stage(Stage::Interrupted),
        ToGuest::Bye,
    ] {
        sent.add(&control(&message));
    }
    event_messages(900, &events())
        .iter()
        .for_each(|m| sent.add(m));
    let actions = [
        Action::Slash(Swing::Left),
        Action::Slash(Swing::DownLeft),
        Action::Spin { clockwise: false },
        Action::Jump,
        Action::Roll,
        Action::Ping,
    ];
    for have in [None, Some(4000)] {
        let actions = actions.iter().zip(1..).map(|(a, num)| NumberedAction {
            num,
            seq: 890 + num,
            action: *a,
        });
        let inputs = Inputs {
            epoch: 2,
            newest: 900,
            mvs: (0..10).map(|i| [i * 12 - 60, 100 - i * 9]).collect(),
            actions: actions.collect(),
            have,
        };
        sent.add(&inputs.write());
    }
    let mut head = Vec::new();
    Header {
        session: 1,
        seq: 2,
        ack: Some((3, 4)),
        ack_delay: 5,
        from_host: true,
        messages: 6,
        lossy: true,
    }
    .write(&mut head);
    // The number of the version stands in these. It is not what they are about.
    head[1] = 0;
    sent.add(&head);
    let mut question = challenge(1, &[2; 16]);
    question[1] = 0;
    sent.add(&question);
    let mut no = refusal(1, Some(Closed::RoomFull));
    no[1] = 0;
    sent.add(&no);
}

#[test]
fn raise_the_version_if_this_changes() {
    let (mut sent, mut foreseen) = (Of::new(), Of::new());
    talk(&mut sent);
    let world = scene(5_000);
    let mut shelf = Shelf::default();
    shelf.put(&world, 3);
    let report = InputReport {
        epoch: 2,
        last_input: Some(900),
        last_action: 7,
        margin: -1,
    };
    for part in encode_since(&shelf, &world, None, report, PART) {
        sent.add(&snapshot_message(true, &part));
        let part = read(&part, &shelf).expect("the scene can be told");
        for record in &part.records {
            // What it is taken for as it stands, the shape by its parts among it.
            let piece = record.piece(world.tick);
            foreseen.add(&[piece.shape as u8]);
            for ticks in [0, 1, 2, 4, 9, 30, 90] {
                let mut sum = Sum::default();
                record.onward(ticks).count_into(&mut sum);
                foreseen.add(&sum.end().to_le_bytes());
            }
        }
    }
    let base = world.tick;
    for ticks in [2, 4, 90] {
        let next = later(&world, ticks);
        let mut shelf = Shelf::default();
        shelf.put(&world, 3);
        shelf.put(&next, 3);
        for part in encode_since(&shelf, &next, Some(base), report, PART) {
            sent.add(&part);
            assert!(read(&part, &shelf).is_some());
        }
    }
    println!("({PROTOCOL}, {:#010x}, {:#010x})", sent.0, foreseen.0);
    assert_eq!(
        (PROTOCOL, sent.0, foreseen.0),
        AGREED,
        "what the phones have in common has changed: raise PROTOCOL in wire.rs, then put the new numbers in AGREED"
    );
}
