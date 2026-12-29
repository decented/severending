//! As `away_at_the_bell`, with packets lost, doubled and out of order, and on into the next run.
//! Of three phones one is out of touch while the night ends. The host is quick to go back to the room and picks another place before that phone
//! is heard again: where are its lanterns kept?

use sev_net::{Guest, Phase, Room, Session, View};
use sev_sim::{End, Event, Place, PlayerInput, RunConfig, Scenario};
use severending::audio_glue::Audio;
use severending::cli::Options;
use severending::game::{FrameIn, Game, Insets};
use severending::net_glue::Run;
use severending::platform::Desktop;
use severending::render_glue::library;
use severending::settings::place_key;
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
    dice: u64,
    late: Vec<(u32, bool, Vec<u8>)>,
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
            dice: 7,
            late: Vec::new(),
        }
    }
    fn roll(&mut self, n: u64) -> u64 {
        self.dice = self
            .dice
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (self.dice >> 33) % n
    }
    /// One in ten lost, one in twenty doubled, all of them up to eight frames late, each by its own time.
    fn take(&mut self, to_host: bool, packet: &[u8]) {
        if !self.up || self.roll(10) == 0 {
            return;
        }
        for _ in 0..1 + (self.roll(20) == 0) as u32 {
            let wait = self.roll(16) as u32;
            self.late.push((wait, to_host, packet.to_vec()));
        }
    }
    fn pump(&mut self) {
        let mut b = [0; 2048];
        while let Ok((n, from)) = self.near.recv_from(&mut b) {
            self.phone = Some(from);
            self.take(true, &b[..n]);
        }
        while let Ok((n, _)) = self.far.recv_from(&mut b) {
            self.take(false, &b[..n]);
        }
        for (wait, to_host, packet) in std::mem::take(&mut self.late) {
            if wait > 0 {
                self.late.push((wait - 1, to_host, packet));
            } else if to_host {
                let _ = self.far.send_to(&packet, self.host);
            } else if let Some(to) = self.phone {
                let _ = self.near.send_to(&packet, to);
            }
        }
    }
}

/// As in `held_place`: the night ends with the bell, whatever became of those who only stood about.
struct Won(Session, View);

impl Run for Won {
    fn update(&mut self, dt: f32, input: PlayerInput) {
        self.0.update(dt, input);
        self.1 = self.0.view().clone();
        if self.1.phase == Phase::Results {
            self.1.world.over = Some(End::Bell);
        }
    }
    fn view(&self) -> &View {
        &self.1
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
fn in_bad_weather_and_on_into_the_next_run() {
    for round in 0..6 {
        // Nobody moves a thumb, so the end can be told beforehand: by the same evening over the same net, as how late the others see a blow
        // decides whom it hits.
        let end = evening(round, None);
        evening(round, Some(end));
    }
}

/// Without an `end` it is only played to see when it ends, in ticks.
fn evening(round: u64, end: Option<u32>) -> u32 {
    let config = RunConfig {
        scenario: Scenario::Night,
        ..RunConfig::default()
    };
    let mut host = Session::host_wifi_on(person("Heron"), config, 41_321 + round as u16).unwrap();
    let addr: SocketAddr = ([127, 0, 0, 1], host.local_addr().unwrap().port()).into();
    let mut other = Session::join_wifi(person("Otter"), &Room::at(addr));
    let mut relay = Relay::new(addr);
    relay.dice = 1000 + round;
    let session = Session::join_wifi(person("Crane"), &Room::at(relay.near.local_addr().unwrap()));
    let (models, _) = library(Place::Fair);
    let mut g = Game::new(
        Options {
            seed: Some(5),
            ..Options::default()
        },
        None,
        &models,
        Box::new(Desktop),
        Audio::silent(),
    );
    let view = session.view().clone();
    g.run = Some(Box::new(Won(session, view)));

    let step = |host: &mut Session, other: &mut Session, g: &mut Game, relay: &mut Relay| {
        for s in [&mut *host, &mut *other] {
            s.update(DT, PlayerInput::default());
            s.drain_events();
        }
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
    };
    let phase = |g: &Game| g.run.as_ref().unwrap().view().phase;
    let mut n = 0;
    while host.view().phase != Phase::Lobby
        || host.view().seats.len() < 3
        || phase(&g) != Phase::Lobby
        || other.view().phase != Phase::Lobby
    {
        step(&mut host, &mut other, &mut g, &mut relay);
        n += 1;
        assert!(n < 3000);
    }
    host.set_ready(true);
    other.set_ready(true);
    g.run.as_mut().unwrap().set_ready(true);
    while host.view().phase != Phase::Playing {
        step(&mut host, &mut other, &mut g, &mut relay);
    }
    let Some(end) = end else {
        while host.view().phase != Phase::Results {
            step(&mut host, &mut other, &mut g, &mut relay);
        }
        return host.view().world.tick;
    };
    while host.view().world.tick + 10 + 40 * (round as u32 % 3) < end {
        step(&mut host, &mut other, &mut g, &mut relay);
        assert_eq!(
            host.view().phase,
            Phase::Playing,
            "round {round}: over before {end}"
        );
    }
    relay.up = false;
    while host.view().phase != Phase::Results {
        step(&mut host, &mut other, &mut g, &mut relay);
    }
    // The host looks at the results for three seconds, goes back to the room, and takes two more to pick the Bathhouse.
    (0..180).for_each(|_| step(&mut host, &mut other, &mut g, &mut relay));
    host.play_again();
    (0..120).for_each(|_| step(&mut host, &mut other, &mut g, &mut relay));
    host.set_config(RunConfig {
        place: Place::Bath,
        ..host.view().config
    });
    relay.up = true;
    (0..360).for_each(|_| step(&mut host, &mut other, &mut g, &mut relay));
    let kept = |g: &Game, p| (g.save.lanterns_at(place_key(p)), g.save.best(p));
    assert_eq!(phase(&g), Phase::Results, "round {round}");
    assert_eq!(kept(&g, Place::Bath).0, 0, "lanterns where nobody has been");
    assert_eq!(kept(&g, Place::Bath).1.night, 0, "nor a night");
    let won = kept(&g, Place::Fair);
    let nothing = kept(&g, Place::Bath);
    assert_ne!(won.1.night, 0);
    assert_eq!(g.place(), Place::Fair);
    // It stays there until its player has seen enough.
    (0..600).for_each(|_| step(&mut host, &mut other, &mut g, &mut relay));
    assert_eq!((phase(&g), g.place()), (Phase::Results, Place::Fair));
    assert_eq!(
        (kept(&g, Place::Fair), kept(&g, Place::Bath)),
        (won, nothing)
    );
    other.play_again();
    g.perform(severending::ui::menus::Cmd::PlayAgain);
    let mut n = 0;
    while [host.view().phase, other.view().phase, phase(&g)] != [Phase::Playing; 3] {
        step(&mut host, &mut other, &mut g, &mut relay);
        assert_ne!(phase(&g), Phase::Results, "the old results are back");
        n += 1;
        assert!(
            n < 1500,
            "round {round}: {:?} {:?}",
            host.view().phase,
            phase(&g)
        );
    }
    assert_eq!(g.place(), Place::Bath);
    assert_eq!(
        (kept(&g, Place::Fair), kept(&g, Place::Bath)),
        (won, nothing)
    );
    let mut n = 0;
    while phase(&g) != Phase::Results {
        step(&mut host, &mut other, &mut g, &mut relay);
        n += 1;
        assert!(
            n < 12_000,
            "round {round}: {:?} {:?}",
            host.view().phase,
            phase(&g)
        );
    }
    (0..60).for_each(|_| step(&mut host, &mut other, &mut g, &mut relay));
    assert_eq!(kept(&g, Place::Fair), won, "the first night is left alone");
    assert_ne!(kept(&g, Place::Bath).1.night, 0);
    end
}
