//! Whoever joined and lasts a whole night has its lanterns and its points for good, although they were out of touch twice on the way and once more
//! as the bell rang: three phones, the real session, the real rules and the real bell.

use sev_net::{Guest, Phase, Room, Session, View};
use sev_sim::{lanterns, End, Event, PlayerInput, RunConfig, Scenario, TICK_HZ};
use severending::audio_glue::Audio;
use severending::bot::Bot;
use severending::cli::Options;
use severending::game::{FrameIn, Game, Insets};
use severending::net_glue::Run;
use severending::platform::Desktop;
use severending::render_glue::library;
use severending::settings::{place_key, Save};
use std::net::{SocketAddr, UdpSocket};
use std::time::Duration;

const DT: f32 = 1.0 / 60.0;

/// Between one phone and the host: passes everything on, or nothing.
struct Relay {
    near: UdpSocket,
    far: UdpSocket,
    phone: Option<SocketAddr>,
    host: SocketAddr,
    up: bool,
}

impl Relay {
    fn new(host: SocketAddr) -> Relay {
        let open = || {
            let s = UdpSocket::bind("127.0.0.1:0").unwrap();
            s.set_nonblocking(true).unwrap();
            s
        };
        Relay {
            near: open(),
            far: open(),
            phone: None,
            host,
            up: true,
        }
    }
    fn pump(&mut self) {
        let mut b = [0; 2048];
        while let Ok((n, from)) = self.near.recv_from(&mut b) {
            self.phone = Some(from);
            if self.up {
                let _ = self.far.send_to(&b[..n], self.host);
            }
        }
        while let Ok((n, _)) = self.far.recv_from(&mut b) {
            if let (true, Some(to)) = (self.up, self.phone) {
                let _ = self.near.send_to(&b[..n], to);
            }
        }
    }
}

/// A session with a capable player at it.
struct Played(Session, Bot);

impl Run for Played {
    fn update(&mut self, dt: f32, _: PlayerInput) {
        let input = self.1.input(self.0.view(), dt);
        self.0.update(dt, input);
    }
    fn view(&self) -> &View {
        self.0.view()
    }
    fn drain_events(&mut self) -> Vec<Event> {
        self.0.drain_events()
    }
    fn set_ready(&mut self, ready: bool) {
        self.0.set_ready(ready);
    }
    fn start_now(&mut self) {}
    fn pause(&mut self) {}
    fn resume(&mut self) {}
    fn play_again(&mut self) {
        self.0.play_again();
    }
    fn leave(&mut self) {
        self.0.leave();
    }
}

fn person(name: &str) -> Guest {
    Guest {
        name: name.into(),
        crest: 1,
    }
}

#[test]
fn whoever_joined_has_the_lanterns_of_a_whole_night() {
    // Not every night is lasted, and no two are quite the same over a real net. SEV_NIGHTS=5 for more of them.
    let asked = std::env::var("SEV_NIGHTS").ok();
    let many = asked.and_then(|n| n.parse().ok()).unwrap_or(1);
    let lasted = (0..6 * many as u16)
        .filter(|&k| night(41_321 + k, 11 + k as u64))
        .take(many)
        .count();
    assert_eq!(lasted, many, "too few nights were lasted");
}

/// Whether it was lasted. What is kept has to be right either way.
fn night(port: u16, seed: u64) -> bool {
    let config = RunConfig {
        scenario: Scenario::Night,
        seed,
        ..RunConfig::default()
    };
    let session = Session::host_wifi_on(person("Heron"), config, port).unwrap();
    let addr: SocketAddr = ([127, 0, 0, 1], session.local_addr().unwrap().port()).into();
    let mut host = Played(session, Bot::default());
    let mut other = Played(
        Session::join_wifi(person("Otter"), &Room::at(addr)),
        Bot::default(),
    );
    let mut relay = Relay::new(addr);
    let session = Session::join_wifi(person("Crane"), &Room::at(relay.near.local_addr().unwrap()));
    let (models, _) = library(config.place);
    let opts = Options {
        seed: Some(5),
        ..Options::default()
    };
    let dir = std::env::temp_dir().join(format!("severending-night-{}-{port}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let (desktop, silent) = (Box::new(Desktop), Audio::silent());
    let mut g = Game::new(opts, Some(dir.clone()), &models, desktop, silent);
    g.run = Some(Box::new(Played(session, Bot::default())));
    let mut n = 0u32;
    let mut seen = [0u32; 2];
    // Out of touch for so long each time that the game notices.
    let mut away = [(60, 4.0f32), (200, 6.0), (296, 7.0)]
        .into_iter()
        .peekable();
    let mut left = 0.0;
    loop {
        host.update(DT, PlayerInput::default());
        host.drain_events();
        other.update(DT, PlayerInput::default());
        other.drain_events();
        relay.pump();
        g.frame(&FrameIn {
            dt: DT,
            size_px: (2400, 1080),
            native_ppp: 2.625,
            mm_per_px: 0.06,
            insets: Insets::default(),
        });
        relay.pump();
        std::thread::sleep(Duration::from_micros(200));
        n += 1;
        assert!(n < 40_000, "it does not end");
        let guest = g.run.as_ref().unwrap().view().phase;
        match (host.view().phase, guest) {
            (Phase::Lobby, Phase::Lobby) if host.view().seats.len() == 3 => {
                host.set_ready(true);
                other.set_ready(true);
                g.run.as_mut().unwrap().set_ready(true);
            }
            (_, Phase::Playing) => seen[0] += 1,
            (_, Phase::Waiting { .. }) => seen[1] += 1,
            (Phase::Results, Phase::Results) => break,
            (_, Phase::Interrupted | Phase::Closed(_)) => panic!("lost for good"),
            _ => {}
        }
        left -= DT;
        if away
            .peek()
            .is_some_and(|a| host.view().world.score.seconds() >= a.0)
        {
            left = away.next().unwrap().1;
        }
        relay.up = left <= 0.0;
    }
    for _ in 0..60 {
        host.update(DT, PlayerInput::default());
        other.update(DT, PlayerInput::default());
        relay.pump();
        g.frame(&FrameIn {
            dt: DT,
            size_px: (2400, 1080),
            native_ppp: 2.625,
            mm_per_px: 0.06,
            insets: Insets::default(),
        });
        relay.pump();
        std::thread::sleep(Duration::from_micros(200));
    }
    let (world, config) = (&host.view().world, &host.view().config);
    // As it is found when the app is opened again.
    drop(g);
    let save = Save::load(&dir);
    std::fs::remove_dir_all(&dir).unwrap();
    let kept = (
        save.lanterns_at(place_key(config.place)),
        save.best(config.place).night,
    );
    println!(
        "seed {seed}: {:?} after {} s with {} crossings, playing for {} s and out of touch for {} s here; kept {kept:?}",
        world.over,
        world.score.ticks / TICK_HZ,
        world.score.passages,
        seen[0] / 60,
        seen[1] / 60
    );
    assert_eq!(
        kept,
        (lanterns(world, config), world.score.total(config.passages))
    );
    let lasted = world.over == Some(End::Bell);
    assert_eq!(lasted, kept.0 & 1 == 1);
    if lasted {
        assert!(
            away.peek().is_none() && seen[1] > 60,
            "it was out of touch three times"
        );
    }
    lasted
}
