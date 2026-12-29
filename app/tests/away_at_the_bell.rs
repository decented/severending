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
use severending::settings::{place_key, Save};
use std::net::{SocketAddr, UdpSocket};
use std::path::PathBuf;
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

/// Where one phone keeps its save.
fn folder(port: u16) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("severending-away-{}-{port}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn person(name: &str) -> Guest {
    Guest {
        name: name.into(),
        crest: 1,
    }
}

#[test]
fn the_lanterns_of_a_phone_that_was_away_at_the_end() {
    // Nobody moves a thumb, so the end can be told beforehand: by the same evening over the same net, as how late the others see a blow decides whom
    // it hits.
    let end = evening(41_311, None, 0);
    evening(41_312, Some(end), 0);
}

/// Out of touch for longer than anybody waits, the phone shows that the game was broken off. For the others it was over before that, and so it is for
/// this one once the link is there again: what it has won is not lost.
#[test]
fn a_phone_that_had_given_up_before_it_heard_of_the_end() {
    let end = evening(41_313, None, 0);
    evening(41_314, Some(end), 480);
}

/// Without an `end` it is only played to see when it ends, in ticks. The link stays away for so many pictures `longer`.
fn evening(port: u16, end: Option<u32>, longer: u32) -> u32 {
    let config = RunConfig {
        scenario: Scenario::Night,
        ..RunConfig::default()
    };
    let mut host = Session::host_wifi_on(person("Heron"), config, port).unwrap();
    let addr: SocketAddr = ([127, 0, 0, 1], host.local_addr().unwrap().port()).into();
    let mut other = Session::join_wifi(person("Otter"), &Room::at(addr));
    let mut relay = Relay::new(addr);
    let session = Session::join_wifi(person("Crane"), &Room::at(relay.near.local_addr().unwrap()));
    let (models, _) = library(Place::Fair);
    let dir = folder(port);
    let mut g = Game::new(
        Options {
            seed: Some(5),
            ..Options::default()
        },
        Some(dir.clone()),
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
        std::fs::remove_dir_all(&dir).unwrap();
        return host.view().world.tick;
    };
    while host.view().world.tick + 60 < end {
        step(&mut host, &mut other, &mut g, &mut relay);
        assert_eq!(host.view().phase, Phase::Playing, "over before {end}");
    }
    relay.up = false;
    while host.view().phase != Phase::Results {
        step(&mut host, &mut other, &mut g, &mut relay);
    }
    let away = host.view().world.tick + 60 - end;
    println!(
        "over in tick {}, foretold {end}, away for {away} ticks of it",
        host.view().world.tick
    );
    assert!(
        away < 10 * 60,
        "for whoever is away longer the night is over by the rules: {away}"
    );
    // The host looks at the results for three seconds, goes back to the room, and takes two more to pick the Bathhouse.
    (0..180).for_each(|_| step(&mut host, &mut other, &mut g, &mut relay));
    host.play_again();
    (0..120).for_each(|_| step(&mut host, &mut other, &mut g, &mut relay));
    host.set_config(RunConfig {
        place: Place::Bath,
        ..host.view().config
    });
    (0..longer).for_each(|_| step(&mut host, &mut other, &mut g, &mut relay));
    let gave_up = phase(&g) == Phase::Interrupted;
    assert_eq!(gave_up, longer > 0, "{:?}", phase(&g));
    relay.up = true;
    (0..360).for_each(|_| step(&mut host, &mut other, &mut g, &mut relay));
    let kept = |p| (g.save.lanterns_at(place_key(p)), g.save.best(p));
    assert_eq!(phase(&g), Phase::Results);
    assert_eq!(kept(Place::Bath).0, 0, "lanterns where nobody has been");
    assert_eq!(kept(Place::Bath).1.night, 0, "nor a night");
    assert_ne!(kept(Place::Fair).1.night, 0);
    // Out of touch once more and told of it again: nothing is added, and that is what is found when the app is opened again.
    let once = g.save.clone();
    relay.up = false;
    (0..300).for_each(|_| step(&mut host, &mut other, &mut g, &mut relay));
    relay.up = true;
    (0..360).for_each(|_| step(&mut host, &mut other, &mut g, &mut relay));
    assert_eq!(g.save, once);
    assert_eq!(Save::load(&dir), once);
    std::fs::remove_dir_all(&dir).unwrap();
    end
}

/// A phone has given up, and the others have been back in the room and are in another game. What comes of that one is not for it, whether it is there again
/// in the middle of it or not before its end.
#[test]
fn the_results_of_another_game_are_not_for_a_phone_that_had_given_up() {
    another_game(41_315, true);
    another_game(41_316, false);
}

fn another_game(port: u16, in_the_middle: bool) {
    let config = RunConfig {
        scenario: Scenario::Night,
        ..RunConfig::default()
    };
    let mut host = Session::host_wifi_on(person("Heron"), config, port).unwrap();
    let addr: SocketAddr = ([127, 0, 0, 1], host.local_addr().unwrap().port()).into();
    let mut other = Session::join_wifi(person("Otter"), &Room::at(addr));
    let mut relay = Relay::new(addr);
    let mut lost = Session::join_wifi(person("Crane"), &Room::at(relay.near.local_addr().unwrap()));
    let (models, _) = library(Place::Fair);
    let opts = Options {
        seed: Some(5),
        ..Options::default()
    };
    let (desktop, silent) = (Box::new(Desktop), Audio::silent());
    let dir = folder(port);
    let mut g = Game::new(opts, Some(dir.clone()), &models, desktop, silent);
    let mut results = 0;
    let mut n = 0;
    // With everybody idle a night is over within a minute.
    let mut step = |host: &mut Session, other: &mut Session, relay: &mut Relay, g: &mut Game| {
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
        n += 1;
        assert!(n < 40_000, "it does not end");
        let phase = g.run.as_ref().unwrap().view().phase;
        results += (phase == Phase::Results) as u32;
        (phase, results)
    };
    lost.set_ready(true);
    g.run = Some(Box::new(lost));
    while host.view().phase != Phase::Playing {
        if host.view().seats.len() == 3 && host.view().phase == Phase::Lobby {
            host.set_ready(true);
            other.set_ready(true);
            g.run.as_mut().unwrap().set_ready(true);
        }
        step(&mut host, &mut other, &mut relay, &mut g);
    }
    // Long enough in it that its results would be worth something.
    (0..600).for_each(|_| drop(step(&mut host, &mut other, &mut relay, &mut g)));
    relay.up = false;
    while host.view().phase != Phase::Results {
        step(&mut host, &mut other, &mut relay, &mut g);
    }
    let first = host.view().world.score;
    // The other phone shows the end a moment later.
    (0..120).for_each(|_| drop(step(&mut host, &mut other, &mut relay, &mut g)));
    host.play_again();
    other.play_again();
    while host.view().phase != Phase::Playing {
        step(&mut host, &mut other, &mut relay, &mut g);
    }
    assert_eq!(host.view().seats.len(), 2, "its seat is gone");
    relay.up = in_the_middle;
    while host.view().phase != Phase::Results {
        step(&mut host, &mut other, &mut relay, &mut g);
    }
    relay.up = true;
    let mut last = (Phase::Playing, 0);
    for _ in 0..600 {
        last = step(&mut host, &mut other, &mut relay, &mut g);
    }
    println!(
        "the first over after {} s, the second after {} s; at last {last:?}",
        first.seconds(),
        host.view().world.score.seconds()
    );
    assert_eq!(
        last.1, 0,
        "it was shown the results of a game it was not in"
    );
    assert_eq!(g.save.best(Place::Fair).night, 0);
    assert_eq!(g.save.lanterns_at(place_key(Place::Fair)), 0);
    let found = Save::load(&dir);
    assert_eq!(found.best(Place::Fair).night, 0);
    assert_eq!(found.lantern_count(), 0);
    std::fs::remove_dir_all(&dir).unwrap();
}
