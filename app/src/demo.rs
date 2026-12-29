//! Posed sessions for screenshots: each screen with something believable in it, with no network and no luck.

use crate::net_glue::Run;
use crate::settings::guest_name;
use glam::Vec2;
use sev_net::{Guest, Phase, Seat, View};
use sev_sim::*;

mod tryout;

pub struct Demo(pub View);

impl Run for Demo {
    fn update(&mut self, _dt: f32, _input: PlayerInput) {}
    fn view(&self) -> &View {
        &self.0
    }
    fn drain_events(&mut self) -> Vec<Event> {
        Vec::new()
    }
    fn set_ready(&mut self, ready: bool) {
        self.0.seats[0].ready = ready;
    }
    fn start_now(&mut self) {}
    fn pause(&mut self) {}
    fn resume(&mut self) {}
    fn play_again(&mut self) {}
    fn leave(&mut self) {}
    fn can_remove(&self) -> bool {
        true
    }
    fn remove(&mut self, seat: u8) {
        self.0.seats.remove(seat as usize);
    }
}

fn piece(id: u32, kind: ZombieKind, x: f32, z: f32, yaw: f32) -> Piece {
    Piece {
        id,
        origin: id,
        kind,
        legs: kind,
        shape: Shape::Whole,
        parts: Parts::ALL,
        pos: Vec2::new(x, z),
        y: 0.0,
        vel: Vec2::ZERO,
        vy: 0.0,
        yaw,
        mind: Mind::Roam,
        aim: yaw,
        target: 0,
        phase: id as f32 * 0.17 % 1.0,
        born_swing: 0,
        timer: 0.0,
        timer2: 0.0,
        homeward: false,
    }
}

pub const SCREENS: [&str; 64] = [
    "tryout",
    "tryout-hud",
    "tryout-legs",
    "tryout-lines-2",
    "tryout-lines-3",
    "tryout-lines-4",
    "tryout-results",
    "connecting",
    "connecting-long",
    "connecting-playing",
    "room-removed",
    "results-new",
    "room-remove",
    "results-remove",
    "night-results-remove",
    "room-start",
    "room-waiting",
    "room-guest",
    "where",
    "where-all",
    "licences",
    "room-3",
    "room-4",
    "room-bt",
    "room-full",
    "hud-4",
    "results-4",
    "night-results-4",
    "captions",
    "night-down",
    "title-records",
    "practice-open",
    "credits",
    "lobby-guest",
    "night-countdown",
    "night-hud",
    "night-ram",
    "night-slam",
    "night-lob",
    "night-last",
    "act-line",
    "night-results",
    "night-results-one",
    "night-lost",
    "title",
    "nearby",
    "join",
    "join-failed",
    "join-other",
    "join-other-four",
    "join-other-looking",
    "join-other-failed",
    "hosting",
    "lobby",
    "practice",
    "countdown",
    "hud",
    "pause",
    "results",
    "waiting",
    "interrupted",
    "closed",
    "closed-version",
    "settings",
];

/// Lays the line of every Rammer that is about to run, as the rules do in every tick.
pub fn lay_lines(world: &mut World) {
    world.ways.clear();
    for p in &world.pieces {
        let (Mind::WindUp { t, total, .. }, Some(ram)) = (p.mind, ram_of(p, world.ground())) else {
            continue;
        };
        let along = ram.path.points();
        let mut points = [Vec2::ZERO; WAY_POINTS];
        points[..along.len()].copy_from_slice(along);
        world.ways.push(Way {
            piece: p.id,
            points,
            count: along.len() as u8,
            half: ram.half_width,
            from: world.tick + ((total - t) / DT) as u32,
            ticks: (ram.path.length() / tune::RAM_SPEED / DT) as u16,
        });
    }
}

/// The session behind a screenshot screen, if it needs one.
pub fn view(screen: &str) -> Option<View> {
    // The same results, the question being asked over them.
    match screen {
        s if s.starts_with("tryout") => return tryout::view(s),
        "results-remove" => return view("results-4"),
        "night-results-remove" => return view("night-results-4"),
        _ => {}
    }
    let phase = match screen {
        "hosting" | "lobby" | "lobby-guest" | "room-3" | "room-4" | "room-bt" | "room-start"
        | "room-waiting" | "room-guest" | "room-remove" => Phase::Lobby,
        "hud-4" | "captions" => Phase::Playing,
        "results-4" | "night-results-4" => Phase::Results,
        "room-full" => Phase::Closed(sev_net::Closed::RoomFull),
        "room-removed" => Phase::Closed(sev_net::Closed::Removed),
        "connecting" | "connecting-long" | "connecting-playing" => Phase::Connecting,
        "countdown" | "night-countdown" => Phase::Countdown(2.4),
        "hud" | "night-hud" | "night-ram" | "night-slam" | "night-lob" | "night-last"
        | "night-down" | "act-line" => Phase::Playing,
        "pause" => Phase::Paused { by: 0 },
        "results" | "results-new" | "night-results" | "night-results-one" | "night-lost" => {
            Phase::Results
        }
        "waiting" => Phase::Waiting { seat: 1, left: 6.3 },
        "interrupted" => Phase::Interrupted,
        "closed" => Phase::Closed(sev_net::Closed::HostLeft),
        "closed-version" => Phase::Closed(sev_net::Closed::WrongVersion),
        _ => return None,
    };
    let config = RunConfig {
        seed: 3,
        players: 2,
        scenario: if screen.starts_with("night-")
            || screen.starts_with("room-")
            || screen == "hud-4"
            || screen == "captions"
            || screen == "act-line"
            || screen.starts_with("lobby")
            || screen == "hosting"
        {
            Scenario::Night
        } else {
            Scenario::Run
        },
        ..RunConfig::default()
    };
    let mut world = Sim::new(config).world().clone();
    world.players = vec![
        Samurai::at(Vec2::new(0.0, 1.0)),
        Samurai::at(Vec2::new(-15.0, 3.0)),
    ];
    world.players[0].balance = 2;
    world.players[1].balance = 0;
    world.players[1].stance = Stance::Down { t: 1.0 };
    world.pieces = vec![
        piece(1, ZombieKind::Shuffler, 3.0, -1.5, -0.9),
        piece(2, ZombieKind::Boxer, -3.5, -0.5, 1.2),
        piece(3, ZombieKind::Sprinter, 1.0, -5.0, 0.0),
        piece(4, ZombieKind::Shuffler, -2.0, 4.5, 2.6),
    ];
    world.score = Score {
        ticks: 107 * TICK_HZ,
        passages: 2,
    };
    world.offer = Some(PassageOffer {
        passage: 0,
        from_max: false,
        left: 7.2,
        progress: [2, 0, 0, 0],
    });
    if matches!(screen, "results" | "results-4" | "results-new") {
        world.over = Some(End::Fell(FinalBlow {
            player: 0,
            kind: ZombieKind::Boxer,
            shape: Shape::Hand,
            attack: AttackKind::GlovePunch,
        }));
    }
    match screen {
        "night-results" => {
            world.score = Score {
                ticks: 300 * TICK_HZ,
                passages: 7,
            };
            world.over = Some(End::Bell);
        }
        "night-results-one" => {
            world.score = Score {
                ticks: 300 * TICK_HZ,
                passages: 1,
            };
            world.rescues = 2;
            world.over = Some(End::Bell);
        }
        "night-lost" => {
            world.score.ticks = 228 * TICK_HZ;
            world.over = Some(End::Fell(FinalBlow {
                player: 0,
                kind: ZombieKind::Sprinter,
                shape: Shape::Legs,
                attack: AttackKind::LegCharge,
            }));
        }
        // Both on screen and close, the clock in its last push.
        "night-last" => {
            world.score.ticks = 281 * TICK_HZ;
            world.players[1] = Samurai::at(Vec2::new(1.4, 0.6));
            world.players[1].balance = 1;
            world.offer = None;
        }
        // The first of its kind, whole or what is left of it. Set by hand.
        "night-ram" | "night-slam" => {
            let slam = screen == "night-slam";
            world.score.ticks = 96 * TICK_HZ;
            world.pieces[0] = if slam {
                piece(1, ZombieKind::Rammer, 1.8, -0.4, -0.9)
            } else {
                piece(1, ZombieKind::Rammer, 4.0, -3.5, -0.7)
            };
            let p = &mut world.pieces[0];
            (p.timer, p.timer2) = (p.pos.x, p.pos.y);
            let (attack, t, total) = if slam {
                p.parts = Parts::ALL.without(Parts::LEGS);
                p.shape = Shape::Upper;
                (AttackKind::Slam, 0.5, tune::SLAM.wind)
            } else {
                (AttackKind::Ram, 1.0, tune::RAM.wind)
            };
            p.mind = Mind::WindUp { attack, t, total };
            lay_lines(&mut world);
        }
        // An arm in its hand, right back, and the circle where your samurai stands. Set by hand.
        "night-lob" => {
            world.score.ticks = 100 * TICK_HZ;
            world.pieces[0] = piece(1, ZombieKind::Lobber, 3.4, -1.6, -0.92);
            let (t, total) = (0.9, tune::THROW.wind);
            world.pieces[0].mind = Mind::WindUp {
                attack: AttackKind::Throw,
                t,
                total,
            };
            let mut load = piece(5, ZombieKind::Shuffler, 3.0, -1.3, -0.92);
            load.parts = Parts::ARM_L.with(Parts::PALM_L).with(Parts::FINGERS_L);
            (load.shape, load.y) = (Shape::Arm, tune::HOLD_HEIGHT);
            load.mind = Mind::Held { by: 1 };
            world.pieces.push(load);
            let left = (total - t + tune::THROW_AIR) * TICK_HZ as f32;
            world.circles.push(sev_sim::Circle {
                piece: 5,
                at: world.players[0].pos,
                radius: tune::THROW_RADIUS,
                lands: world.tick + left as u32,
            });
        }
        // You are the one who is down, the partner dead ahead and out of the picture.
        "night-down" => {
            world.score.ticks = 205 * TICK_HZ;
            world.players[0].balance = 0;
            world.players[0].stance = Stance::Down { t: 1.0 };
            world.players[1] = Samurai::at(Vec2::new(0.4, -14.0));
        }
        "night-results-4" => {
            world.score = Score {
                ticks: 300 * TICK_HZ,
                passages: 7,
            };
            world.over = Some(End::Bell);
        }
        "night-hud" | "act-line" | "hud-4" | "captions" => world.score.ticks = 84 * TICK_HZ,
        _ => {}
    }
    let guest = |a, b, crest| Guest {
        name: guest_name(a, b),
        crest,
    };
    let mut seats = vec![
        Seat {
            guest: guest(2, 0, 1),
            ready: screen == "lobby",
            connected: true,
            gone: false,
        },
        Seat {
            guest: guest(9, 6, 4),
            ready: false,
            connected: !matches!(screen, "waiting" | "interrupted"),
            gone: false,
        },
    ];
    if screen == "hosting" || screen == "room-bt" {
        seats.truncate(1);
    }
    let crowd = matches!(
        screen,
        "room-3"
            | "room-4"
            | "room-start"
            | "room-waiting"
            | "room-guest"
            | "room-remove"
            | "hud-4"
            | "results-4"
            | "night-results-4"
    );
    if crowd {
        seats[0].ready = true;
        seats[1].ready = true;
        for (i, (a, b)) in [(17, 13), (10, 11)].into_iter().enumerate() {
            if screen == "room-3" && i == 1 {
                break;
            }
            seats.push(Seat {
                guest: guest(a, b, i as u8),
                ready: i == 0,
                connected: screen != "room-4" || i == 0,
                gone: false,
            });
        }
    }
    if matches!(screen, "hud-4" | "results-4" | "night-results-4") {
        world.players[1] = Samurai::at(Vec2::new(2.4, -0.6));
        world.players.push(Samurai::at(Vec2::new(-14.0, -4.0)));
        world.players.push(Samurai::at(Vec2::new(12.0, 2.0)));
        world.players[2].stance = Stance::Down { t: 1.0 };
        world.players[2].balance = 0;
        world.players[3].stance = Stance::Away { t: 3.5 };
        world.players[3].connected = false;
        seats[3].connected = false;
    }
    // The host has yet to say so: with everybody else ready, or not.
    if matches!(screen, "room-start" | "room-waiting" | "room-guest") {
        for (i, s) in seats.iter_mut().enumerate() {
            s.ready = i == 1 || (i == 2 && screen == "room-start");
            s.connected = true;
        }
        if screen == "room-guest" {
            seats[3].gone = true;
            seats[3].connected = false;
        }
        if screen == "room-start" {
            seats.truncate(3);
        }
    }
    // Somebody who came in after the run: a seat, and no samurai in what was played.
    if screen == "results-new" {
        let mut late = seats[1].clone();
        late.guest = guest(17, 13, 2);
        late.ready = false;
        seats.push(late);
    }
    Some(View {
        world,
        config,
        seats,
        me: match screen {
            "room-guest" => 2,
            "lobby-guest" => 1,
            _ => 0,
        },
        phase,
        rtt_ms: Some(12),
        partner_left: false,
    })
}
