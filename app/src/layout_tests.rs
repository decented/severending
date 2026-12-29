//! Every screen at three text sizes on three phones: nothing outside the safe area, no button on another or
//! smaller than a thumb, no words on top of words or spilling out of their button.

use crate::audio_glue::Audio;
use crate::cli::Options;
use crate::game::{FrameIn, Game, Insets, Screen, TouchPhase};
use crate::ui::menus::Cmd;
use crate::ui::SHRUNK;
use crate::{demo, shot};
use egui::{pos2, Color32, Rect, Shape};
use sev_net::Carrier;
use sev_render::Library;
use sev_sim::Place;

/// Name, pixels, the window's own pixels per point, insets in points.
type Phone = (&'static str, (u32, u32), f32, [f32; 4]);
const PHONES: [Phone; 4] = [
    ("pixel 8", (2400, 1080), 2.625, [48.0, 0.0, 0.0, 16.0]),
    (
        "oneplus 8t, turned",
        (2400, 1080),
        2.625,
        [0.0, 0.0, 48.0, 16.0],
    ),
    ("no cutout", (2400, 1080), 2.625, [0.0; 4]),
    ("1280x720", (1280, 720), 2.625, [0.0; 4]),
];

struct Word {
    text: String,
    ink: Rect,
    /// Inside a scrolling list, so it may run off the top or bottom.
    scrolled: Option<Rect>,
}

fn words(shape: &Shape, clip: Rect, screen: Rect, out: &mut Vec<Word>) {
    match shape {
        Shape::Vec(v) => v.iter().for_each(|s| words(s, clip, screen, out)),
        Shape::Text(t) => {
            let colour = t
                .galley
                .job
                .sections
                .first()
                .map_or(t.fallback_color, |s| s.format.color);
            // A shadow lies under its own words.
            if colour == Color32::from_black_alpha(150) || colour.a() == 0 {
                return;
            }
            let ink = t.galley.mesh_bounds.translate(t.pos.to_vec2());
            if ink.is_positive() {
                out.push(Word {
                    text: t.galley.text().to_string(),
                    ink,
                    scrolled: (!clip.contains_rect(screen)).then_some(clip),
                });
            }
        }
        _ => {}
    }
}

fn overlap(a: Rect, b: Rect) -> bool {
    let i = a.intersect(b);
    i.width() > 1.0 && i.height() > 1.0
}

/// Text may give way to its room a little, never so far that the larger sizes mean nothing.
const LEAST_KEPT: f32 = 0.88;

pub struct Shown {
    shrunk: Vec<(String, f32)>,
    words: Vec<Word>,
    hits: Vec<Rect>,
    safe: Rect,
}

pub fn game(screen: &str, text_size: u8) -> Game {
    let opts = Options {
        seed: Some(5),
        tryout: screen.starts_with("tryout"),
        ..Options::default()
    };
    let mut g = Game::new(
        opts,
        None,
        &Library::default(),
        Box::new(crate::platform::Desktop),
        Audio::silent(),
    );
    g.save.settings.text_size = text_size;
    shot::pose(&mut g, screen, false);
    g
}

pub fn frame(g: &mut Game, phone: usize) -> egui::FullOutput {
    let (_, size, ppp, [left, top, right, bottom]) = PHONES[phone];
    g.frame(&FrameIn {
        dt: 0.1,
        size_px: size,
        native_ppp: ppp,
        mm_per_px: 0.15875 / crate::game::ui_ppp(size, ppp),
        insets: Insets {
            left,
            top,
            right,
            bottom,
        },
    })
    .0
}

fn show(g: &mut Game, screen: &str, phone: usize) -> Shown {
    // Past the bell's hold and the screen's arrival.
    for _ in 0..50 {
        frame(g, phone);
    }
    shot::late(g, screen);
    frame(g, phone);
    SHRUNK.with_borrow_mut(Vec::clear);
    let out = frame(g, phone);
    let (_, size, ppp, _) = PHONES[phone];
    let ppp = crate::game::ui_ppp(size, ppp);
    let full = Rect::from_min_max(
        pos2(0.0, 0.0),
        pos2(size.0 as f32 / ppp, size.1 as f32 / ppp),
    );
    let mut found = Vec::new();
    for s in &out.shapes {
        words(&s.shape, s.clip_rect, full, &mut found);
    }
    Shown {
        shrunk: SHRUNK.take(),
        words: found,
        hits: g.hits().to_vec(),
        safe: g.safe(),
    }
}

/// Everything that is said in a frame.
pub fn words_of(out: &egui::FullOutput) -> Vec<String> {
    let full = Rect::from_min_max(pos2(0.0, 0.0), pos2(4000.0, 4000.0));
    let mut found = Vec::new();
    for s in &out.shapes {
        words(&s.shape, s.clip_rect, full, &mut found);
    }
    found.into_iter().map(|w| w.text).collect()
}

fn faults(s: &Shown) -> Vec<String> {
    let mut bad = Vec::new();
    let safe = s.safe.expand(0.6);
    let visible = |w: &Word| w.scrolled.map_or(w.ink, |c| w.ink.intersect(c));
    for (i, w) in s.words.iter().enumerate() {
        let seen = visible(w);
        match w.scrolled {
            None if !safe.contains_rect(w.ink) => {
                bad.push(format!("{:?} outside the safe area: {:?}", w.text, w.ink))
            }
            Some(c) if w.ink.left() < c.left() - 0.6 || w.ink.right() > c.right() + 0.6 => {
                bad.push(format!("{:?} cut off at the side", w.text))
            }
            _ => {}
        }
        if !seen.is_positive() {
            continue;
        }
        for v in &s.words[i + 1..] {
            if overlap(seen, visible(v)) {
                bad.push(format!("{:?} lies on {:?}", w.text, v.text));
            }
        }
        for h in &s.hits {
            if h.contains(seen.center()) && !h.expand(1.0).contains_rect(seen) {
                bad.push(format!("{:?} spills out of its button {h:?}", w.text));
            }
        }
    }
    for (text, kept) in &s.shrunk {
        if *kept < LEAST_KEPT {
            bad.push(format!("{text:?} shrunk to {:.0} %", kept * 100.0));
        }
    }
    for (i, h) in s.hits.iter().enumerate() {
        if h.width() < 47.9 || h.height() < 47.9 {
            bad.push(format!("a button of {:?}", h.size()));
        }
        if !safe.contains_rect(*h) {
            bad.push(format!("a button outside the safe area: {h:?}"));
        }
        for other in &s.hits[i + 1..] {
            if overlap(*h, *other) {
                bad.push(format!("buttons overlap: {h:?} {other:?}"));
            }
        }
    }
    bad
}

#[test]
fn every_screen_fits_every_phone_at_every_text_size() {
    let mut bad = Vec::new();
    for screen in demo::SCREENS {
        for size in 0..3 {
            for (phone, p) in PHONES.iter().enumerate() {
                let mut g = game(screen, size);
                let shown = show(&mut g, screen, phone);
                assert!(!shown.words.is_empty(), "{screen} says nothing");
                for f in faults(&shown) {
                    bad.push(format!("{screen}, text {size}, {}: {f}", p.0));
                }
            }
        }
    }
    let n = bad.len();
    bad.truncate(90);
    assert!(n == 0, "{n} faults:\n{}", bad.join("\n"));
}

/// Drag a list to its end and look again.
#[test]
fn the_long_lists_scroll_to_their_ends() {
    for screen in ["settings", "credits", "licences"] {
        for size in 0..3 {
            for (phone, p) in PHONES.iter().enumerate() {
                let mut g = game(screen, size);
                for _ in 0..3 {
                    frame(&mut g, phone);
                }
                let (_, px, _, _) = PHONES[phone];
                let x = px.0 as f32 * 0.5;
                for _ in 0..if screen == "licences" { 2 } else { 6 } {
                    let low = (x, px.1 as f32 * 0.9);
                    let high = (x, px.1 as f32 * 0.25);
                    g.touch(3, TouchPhase::Down, low, 0.0);
                    frame(&mut g, phone);
                    g.touch(3, TouchPhase::Move, high, 0.0);
                    frame(&mut g, phone);
                    g.touch(3, TouchPhase::Up, high, 0.0);
                    frame(&mut g, phone);
                }
                let shown = show(&mut g, screen, phone);
                let bad = faults(&shown);
                assert!(bad.is_empty(), "{screen}, text {size}, {}: {bad:?}", p.0);
                assert!(g.screen != Screen::Title, "a drag pressed something");
            }
        }
    }
}

/// Where a button's words are, in pixels.
fn find(g: &mut Game, label: &str) -> (f32, f32) {
    let mut out = None;
    for _ in 0..6 {
        out = Some(frame(g, 0));
    }
    let (_, size, ppp, _) = PHONES[0];
    let ppp = crate::game::ui_ppp(size, ppp);
    let full = Rect::from_min_max(pos2(0.0, 0.0), pos2(4000.0, 4000.0));
    let mut found = Vec::new();
    for s in out.expect("frames").shapes {
        words(&s.shape, s.clip_rect, full, &mut found);
    }
    let w = found
        .iter()
        .find(|w| w.text == label)
        .unwrap_or_else(|| panic!("no {label:?} on screen"));
    (w.ink.center().x * ppp, w.ink.center().y * ppp)
}

pub fn press(g: &mut Game, label: &str) {
    let at = find(g, label);
    g.touch(5, TouchPhase::Down, at, 0.0);
    frame(g, 0);
    g.touch(5, TouchPhase::Up, at, 0.0);
    frame(g, 0);
}

#[test]
fn a_first_timer_is_playing_in_three_taps() {
    let mut g = game("title", 0);
    press(&mut g, "Practice alone");
    assert_eq!(g.screen, Screen::Where);
    press(&mut g, "Lantern Fair");
    assert_eq!(g.screen, Screen::Practice);
    press(&mut g, "Start");
    assert!(g.has_session());
}

#[test]
fn the_tryout_is_played_after_one_tap() {
    let mut g = game("tryout", 0);
    press(&mut g, "Play");
    let config = g.run.as_ref().expect("a run").view().config;
    assert_eq!(config.scenario, sev_sim::Scenario::Tryout);
    assert_eq!((config.place, config.players), (Place::Fair, 1));

    let mut g = game("tryout", 0);
    for (label, screen) in [("Settings", Screen::Settings), ("Credits", Screen::Credits)] {
        press(&mut g, label);
        assert_eq!(g.screen, screen);
        g.back();
        frame(&mut g, 0);
        assert_eq!(g.screen, Screen::Title);
    }
    press(&mut g, "Credits");
    press(&mut g, "Licences");
    assert_eq!(
        g.screen,
        Screen::Licences,
        "the licences come with every app"
    );
    g.back();
    g.back();
    assert_eq!(g.screen, Screen::Title);
    g.back();
    assert!(g.quit);
}

#[test]
fn back_goes_one_step_back_everywhere() {
    let mut g = game("title", 0);
    let back = |g: &mut Game, want: Screen| {
        g.back();
        frame(g, 0);
        assert_eq!(g.screen, want);
    };
    press(&mut g, "Practice alone");
    press(&mut g, "Lantern Fair");
    back(&mut g, Screen::Where);
    back(&mut g, Screen::Title);
    press(&mut g, "Play nearby");
    press(&mut g, "Host");
    assert_eq!(g.screen, Screen::Where);
    back(&mut g, Screen::Nearby);
    back(&mut g, Screen::Title);
    press(&mut g, "Credits");
    press(&mut g, "Licences");
    assert_eq!(g.screen, Screen::Licences);
    back(&mut g, Screen::Credits);
    back(&mut g, Screen::Title);
    press(&mut g, "Settings");
    back(&mut g, Screen::Title);
    assert!(!g.quit);
    back(&mut g, Screen::Title);
    assert!(g.quit);
}

/// A place that cannot be chosen is not.
#[test]
fn a_closed_place_does_nothing() {
    let mut g = game("where", 0);
    press(&mut g, "Bathhouse");
    assert_eq!(g.screen, Screen::Where);
    press(&mut g, "Night Train");
    assert_eq!(g.screen, Screen::Where);
    let mut g = game("where-all", 0);
    press(&mut g, "Bathhouse");
    assert_eq!(g.screen, Screen::Practice);
    assert_eq!(g.config(1).place, sev_sim::Place::Bath);
}

#[test]
fn a_room_of_two_three_or_four_and_who_may_start_it() {
    use crate::ui::room::capacity;
    use sev_net::Carrier;
    assert_eq!(
        (capacity(Carrier::Wifi), capacity(Carrier::Bluetooth)),
        (4, 2)
    );
    let said = |screen: &str| -> (Vec<String>, Game) {
        let mut g = game(screen, 0);
        let s = show(&mut g, screen, 0);
        (s.words.into_iter().map(|w| w.text).collect(), g)
    };
    let count = |w: &[String], what: &str| w.iter().filter(|t| *t == what).count();
    // Two, three and four seats, the rest of the places empty.
    for (screen, empty) in [("room-bt", 1), ("hosting", 3), ("lobby", 2), ("room-3", 1)] {
        assert_eq!(count(&said(screen).0, "Empty"), empty, "{screen}");
    }
    let (full, _) = said("room-4");
    assert_eq!(
        (count(&full, "Empty"), count(&full, "Lost contact")),
        (0, 1)
    );
    // Only the host, and only once all the others are ready.
    let (w, mut g) = said("room-start");
    assert_eq!(count(&w, "Start"), 1);
    press(&mut g, "Start");
    assert!(g.run.as_ref().expect("a room").view().seats[0].ready);
    let (w, mut g) = said("room-waiting");
    // The host's Start is there, dull: pressing it does nothing.
    assert_eq!(count(&w, "Start"), 1);
    press(&mut g, "Start");
    assert!(!g.run.as_ref().expect("a room").view().seats[0].ready);
    let (w, _) = said("room-guest");
    assert_eq!((count(&w, "Start"), count(&w, "I'm ready")), (0, 1));
    assert_eq!((count(&w, "Ready"), count(&w, "Has left")), (1, 1));
}

#[test]
fn captions_never_lie_under_a_thumb() {
    use crate::ui::hud::thumb_areas;
    for size in 0..3 {
        for (phone, p) in PHONES.iter().enumerate() {
            let mut g = game("captions", size);
            show(&mut g, "captions", phone);
            g.captions.say("Plucky Heron is down, a long way off", None);
            frame(&mut g, phone);
            let pills = g.caption_pills();
            assert_eq!(pills.len(), 2, "text {size}, {}", p.0);
            for pill in pills {
                assert!(g.safe().contains_rect(pill), "{pill:?}");
                for thumb in thumb_areas(g.safe()) {
                    assert!(!pill.intersects(thumb), "text {size}, {}: {pill:?}", p.0);
                }
            }
        }
    }
}

#[test]
fn nobody_is_removed_with_one_tap() {
    let seats = |g: &Game| g.run.as_ref().expect("a room").view().seats.len();
    let words = |s: Shown| -> Vec<String> { s.words.into_iter().map(|w| w.text).collect() };
    for screen in ["room-remove", "results-remove", "night-results-remove"] {
        let mut g = game(screen, 0);
        let w = words(show(&mut g, screen, 0));
        assert!(w.iter().any(|t| t.ends_with("Turnip?")), "{screen}: {w:?}");
        let before = seats(&g);
        // Back goes one step: the question goes, the room stays.
        g.back();
        frame(&mut g, 0);
        assert_eq!((seats(&g), g.run.is_some()), (before, true), "{screen}");
        g.perform(Cmd::AskRemove(1));
        frame(&mut g, 0);
        press(&mut g, "Keep");
        assert_eq!(seats(&g), before, "{screen}");
        g.perform(Cmd::AskRemove(1));
        frame(&mut g, 0);
        // The second half of a double tap: where Remove is, the moment it has appeared.
        let at = find(&mut g, "Remove");
        g.perform(Cmd::Keep);
        frame(&mut g, 0);
        g.perform(Cmd::AskRemove(1));
        frame(&mut g, 0);
        g.touch(5, TouchPhase::Down, at, 0.0);
        frame(&mut g, 0);
        g.touch(5, TouchPhase::Up, at, 0.0);
        frame(&mut g, 0);
        assert_eq!(seats(&g), before, "{screen}");
        for _ in 0..40 {
            frame(&mut g, 0);
        }
        press(&mut g, "Remove");
        assert_eq!(seats(&g), before - 1, "{screen}");
    }
    // A guest has nothing to remove anybody with.
    let mut g = game("room-guest", 0);
    let w = words(show(&mut g, "room-guest", 0));
    assert!(w.iter().all(|t| !t.contains("remove")), "{w:?}");
}

#[test]
fn a_removed_phone_reads_why_and_goes_to_the_rooms() {
    for by_gesture in [false, true] {
        let mut g = game("room-removed", 0);
        let s = show(&mut g, "room-removed", 0);
        let line = "The host has closed your place in this room.";
        assert!(s.words.iter().any(|w| w.text == line));
        if by_gesture {
            g.back();
            frame(&mut g, 0);
        } else {
            press(&mut g, "Back");
        }
        assert!(g.run.is_none() && g.screen == Screen::Join);
    }
}

#[test]
fn the_longest_names_fit_too() {
    let mut bad = Vec::new();
    for name in [
        "Mellow Marmot",
        "Mellow Dumpling",
        "Rowdy Walrus",
        "Gentle Magpie",
    ] {
        for screen in [
            "room-4",
            "room-remove",
            "hud-4",
            "results-4",
            "night-results-4",
        ] {
            for size in 0..3 {
                for (phone, p) in PHONES.iter().enumerate() {
                    let mut g = game(screen, size);
                    let mut view = crate::demo::view(screen).expect("posed");
                    for seat in view.seats.iter_mut().skip(1) {
                        seat.guest.name = name.to_string();
                    }
                    g.run = Some(Box::new(crate::demo::Demo(view)));
                    if screen == "room-remove" {
                        g.perform(Cmd::AskRemove(1));
                    }
                    let shown = show(&mut g, screen, phone);
                    for f in faults(&shown) {
                        bad.push(format!("{name}, {screen}, text {size}, {}: {f}", p.0));
                    }
                }
            }
        }
    }
    bad.truncate(30);
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

#[test]
fn every_room_line_fits_the_smallest_screen() {
    let mut bad = Vec::new();
    for people in 1..=4usize {
        for me in 0..people.min(2) {
            for code in 0..3usize.pow(people as u32 - 1) {
                let mut g = game("room-4", 2);
                let mut view = crate::demo::view("room-4").expect("posed");
                view.seats.truncate(people);
                view.me = me as u8;
                let mut c = code;
                for (i, seat) in view.seats.iter_mut().enumerate() {
                    seat.guest.name = "Mellow Dumpling".to_string();
                    seat.gone = false;
                    (seat.ready, seat.connected) = (c % 3 == 0, c % 3 != 2);
                    if i != me {
                        c /= 3;
                    }
                }
                g.run = Some(Box::new(crate::demo::Demo(view)));
                for f in faults(&show(&mut g, "room-4", 3)) {
                    bad.push(format!("{people} people, seat {me}, {code}: {f}"));
                }
            }
        }
    }
    bad.truncate(30);
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

#[test]
fn somebody_who_has_just_come_in_is_named() {
    let mut g = game("hosting", 0);
    show(&mut g, "hosting", 0);
    g.run = Some(Box::new(crate::demo::Demo(
        crate::demo::view("room-waiting").expect("posed"),
    )));
    let words = |g: &mut Game| -> Vec<String> {
        let out = frame(g, 0);
        let mut found = Vec::new();
        for c in &out.shapes {
            words(&c.shape, c.clip_rect, Rect::EVERYTHING, &mut found);
        }
        found.into_iter().map(|w| w.text).collect()
    };
    assert!(words(&mut g).iter().any(|w| w.contains("has just joined")));
    for _ in 0..50 {
        frame(&mut g, 0);
    }
    assert!(words(&mut g).iter().all(|w| !w.contains("has just joined")));
}

#[test]
fn the_second_palette_reaches_the_stage() {
    let colours = |blue_orange| -> Vec<[f32; 4]> {
        let mut g = game("night-hud", 0);
        g.save.settings.blue_orange = blue_orange;
        let mut view = crate::demo::view("night-hud").expect("posed");
        let at = view.world.players[0].pos;
        for piece in &mut view.world.pieces {
            piece.mind = sev_sim::Mind::WindUp {
                attack: sev_sim::AttackKind::Jab,
                t: 0.2,
                total: 0.6,
            };
            piece.pos = at + glam::Vec2::new(1.0, 1.0);
        }
        g.run = Some(Box::new(crate::demo::Demo(view)));
        show(&mut g, "night-hud", 0);
        g.scene_decals()
    };
    assert_ne!(colours(false), colours(true));
}

/// A posed room in which things happen.
struct Noisy(sev_net::View, Vec<sev_sim::Event>);

impl crate::net_glue::Run for Noisy {
    fn update(&mut self, _: f32, _: sev_sim::PlayerInput) {}
    fn view(&self) -> &sev_net::View {
        &self.0
    }
    fn drain_events(&mut self) -> Vec<sev_sim::Event> {
        std::mem::take(&mut self.1)
    }
    fn set_ready(&mut self, _: bool) {}
    fn start_now(&mut self) {}
    fn pause(&mut self) {}
    fn resume(&mut self) {}
    fn play_again(&mut self) {}
    fn leave(&mut self) {}
}

#[test]
fn captions_come_through_the_stage_with_where_from() {
    let mut g = game("night-hud", 0);
    g.save.settings.captions = true;
    let mut view = crate::demo::view("night-hud").expect("posed");
    view.world.players[0].yaw = 0.0;
    let me = view.world.players[0].pos;
    view.world.pieces[0].pos = me + glam::Vec2::new(0.0, -2.0);
    view.world.pieces[1].pos = me + glam::Vec2::new(1.5, 1.5);
    let events = vec![
        sev_sim::Event::WindUp {
            piece: view.world.pieces[0].id,
            attack: sev_sim::AttackKind::Jab,
        },
        sev_sim::Event::Arrive {
            piece: view.world.pieces[1].id,
            kind: sev_sim::ZombieKind::Boxer,
            spawn: 0,
        },
    ];
    g.run = Some(Box::new(Noisy(view, events)));
    frame(&mut g, 0);
    let said = &g.captions.list;
    let lines: Vec<&str> = said.iter().map(|c| c.text.as_str()).collect();
    assert_eq!(lines, ["Attack coming from behind", "A gate opens"]);
    assert!(said.iter().all(|c| c.at.is_some()));
    frame(&mut g, 0);
    assert_eq!(g.caption_pills().len(), 2);
}

#[test]
fn a_knock_nobody_answers_is_explained_and_can_be_given_up() {
    let texts = |s: &Shown| -> Vec<String> { s.words.iter().map(|w| w.text.clone()).collect() };
    for size in 0..3 {
        let mut g = game("connecting", size);
        let early = texts(&show(&mut g, "connecting", 3));
        assert!(early.iter().any(|w| w.starts_with("Knocking")), "{early:?}");
        assert!(!early.iter().any(|w| w.contains("next break")), "{early:?}");
        // Three seconds on.
        for _ in 0..30 {
            frame(&mut g, 3);
        }
        let out = frame(&mut g, 3);
        let mut found = Vec::new();
        for c in &out.shapes {
            words(&c.shape, c.clip_rect, Rect::EVERYTHING, &mut found);
        }
        for line in crate::ui::menus::no_answer(Carrier::Wifi) {
            assert!(found.iter().any(|w| w.text == line), "text {size}: {line}");
        }
        assert!(found.iter().any(|w| w.text == "Stop waiting"));
        g.carrier = Carrier::Bluetooth;
        let near = crate::ui::menus::no_answer(Carrier::Bluetooth)[1];
        frame(&mut g, 3);
        let mut found = Vec::new();
        for c in &frame(&mut g, 3).shapes {
            words(&c.shape, c.clip_rect, Rect::EVERYTHING, &mut found);
        }
        assert!(
            found.iter().any(|w| w.text == near) && !found.iter().any(|w| w.text.contains("Wi-Fi"))
        );
        // Once the host has said that they are playing, that is what we say, and at once.
        let mut g = game("connecting-playing", size);
        let told = texts(&show(&mut g, "connecting-playing", 3));
        for line in crate::ui::menus::IN_A_GAME {
            assert!(told.iter().any(|w| w == line), "text {size}: {told:?}");
        }
    }
    for by_gesture in [false, true] {
        let mut g = game("connecting-long", 0);
        show(&mut g, "connecting-long", 0);
        if by_gesture {
            g.back();
            frame(&mut g, 0);
        } else {
            press(&mut g, "Stop waiting");
        }
        assert!(g.run.is_none() && g.screen == Screen::Join);
    }
}

/// Whoever looks for a room of another version reads why it is not there, with rooms in the list and without, and which version this phone has.
#[test]
fn a_room_of_another_version_is_told_of() {
    let line = crate::ui::menus::ANOTHER_VERSION;
    assert!(line.contains(env!("CARGO_PKG_VERSION")));
    for (screen, other, buttons) in [
        ("join", false, 4),
        ("join-other", true, 4),
        ("join-other-four", true, 5),
        ("join-other-looking", true, 1),
        ("join-failed", false, 3),
        ("join-other-failed", true, 3),
    ] {
        let mut g = game(screen, 1);
        let s = show(&mut g, screen, 0);
        let said: Vec<&str> = s.words.iter().map(|w| w.text.as_str()).collect();
        let told = said.join(" ").replace('\n', " ").contains(line);
        assert_eq!((told, s.hits.len()), (other, buttons), "{screen}: {said:?}");
    }
}

#[test]
fn a_room_in_a_game_says_so_and_can_still_be_tapped() {
    let mut g = game("join", 2);
    let s = show(&mut g, "join", 3);
    let count = |what: &str| s.words.iter().filter(|w| w.text == what).count();
    assert_eq!((count("Playing"), count("Full"), s.hits.len()), (1, 1, 4));
}

/// The room outlives a run that stopped early, so that whoever dropped out can be met there again.
#[test]
fn after_a_run_that_stopped_early_there_is_a_way_back_to_the_room() {
    for me in [0, 1] {
        let mut view = demo::view("interrupted").unwrap();
        view.me = me;
        let mut g = game("interrupted", 2);
        g.run = Some(Box::new(demo::Demo(view)));
        show(&mut g, "interrupted", 0);
        find(&mut g, "Back to the room");
        press(&mut g, "Leave");
        assert!(g.run.is_none());
    }
}

/// Whatever a phone cannot load, nobody is left standing in the dark with it.
#[test]
fn a_place_that_is_not_there_is_said_and_can_be_left() {
    for screen in ["hud", "pause"] {
        let mut view = demo::view(screen).unwrap();
        view.config.place = Place::Bath;
        let mut g = game(screen, 2);
        g.stages_come = true;
        g.run = Some(Box::new(demo::Demo(view)));
        if screen == "hud" {
            let words = show(&mut g, screen, 0).words;
            assert!(words
                .iter()
                .any(|w| w.text.contains("Getting the Bathhouse ready")));
        }
        g.no_place = Some(Place::Bath);
        show(&mut g, screen, 0);
        press(&mut g, "Back to the start");
        assert!(g.run.is_none(), "{screen}");
    }
}

/// Where a place in the world is seen, in points.
fn seen_at(g: &Game, phone: usize, at: glam::Vec3) -> Option<egui::Pos2> {
    let (_, size, ppp, _) = PHONES[phone];
    let ppp = crate::game::ui_ppp(size, ppp);
    let screen = egui::vec2(size.0 as f32 / ppp, size.1 as f32 / ppp);
    let clip = g.scene().camera.view_proj(screen.x / screen.y) * at.extend(1.0);
    let half = |x: f32, all: f32| (1.0 + x / clip.w) * all * 0.5;
    (clip.w > 0.0).then(|| pos2(half(clip.x, screen.x), half(-clip.y, screen.y)))
}

/// A night in which `attack` is wound up `far` metres off, on that side: 0 is up the screen. Set by hand.
fn first_meeting(attack: sev_sim::AttackKind, far: f32, side: f32) -> sev_net::View {
    use sev_sim::{tune, Mind};
    let slam = attack == sev_sim::AttackKind::Slam;
    if attack == sev_sim::AttackKind::Throw {
        // Straight at your samurai: its circle is round that one's feet.
        let mut view = demo::view("night-lob").expect("posed");
        let me = view.world.players[0].pos;
        let at = me + glam::Vec2::new(side.sin(), -side.cos()) * far;
        view.world.pieces[0].pos = at;
        view.world.pieces.last_mut().expect("its load").pos = at.move_towards(me, 0.5);
        return view;
    }
    let mut view = demo::view(if slam { "night-slam" } else { "night-ram" }).expect("posed");
    let me = view.world.players[0].pos;
    let p = &mut view.world.pieces[0];
    p.pos = me + glam::Vec2::new(side.sin(), -side.cos()) * far;
    (p.timer, p.timer2) = (p.pos.x, p.pos.y);
    let total = if slam {
        tune::SLAM.wind
    } else {
        tune::RAM.wind
    };
    p.mind = Mind::WindUp {
        attack,
        t: 0.2,
        total,
    };
    demo::lay_lines(&mut view.world);
    view
}

/// The first line about a Rammer keeps clear of everything there is on the screen, and of the floor between it and the own samurai.
#[test]
fn what_helps_is_said_beside_the_line_and_not_on_it() {
    use crate::ui::hud::{away_at, clock_rect, group_rects, thumb_areas};
    use glam::Vec3;
    use sev_sim::AttackKind;
    let (mut shown, mut nowhere, mut on_the_line) = (0, Vec::new(), Vec::new());
    let (mut behind, mut short, mut small) = (0, 0, 0);
    for size in 0..3 {
        for (phone, p) in PHONES.iter().enumerate() {
            for (attack, dists) in [
                (AttackKind::Ram, &[4.0, 7.0, 11.0][..]),
                (AttackKind::Slam, &[1.5, 4.5][..]),
                (AttackKind::Throw, &[3.0, 6.0, 9.0][..]),
            ] {
                for &far in dists {
                    for side in 0..8 {
                        for with in ["nothing", "captions", "act", "away", "away, captions"] {
                            let side = side as f32 * std::f32::consts::FRAC_PI_4;
                            let mut view = first_meeting(attack, far, side);
                            if with.starts_with("away") {
                                view.world.players[1].stance = sev_sim::Stance::Away { t: 3.5 };
                            }
                            let mut g = game("night-hud", size);
                            g.save.settings.captions = with.ends_with("captions");
                            let what = format!(
                                "{attack:?} {far} m, {side:.1}, text {size}, {}, {with}",
                                p.0
                            );
                            let me = view.world.players[0].pos;
                            let from = view.world.pieces[0].pos;
                            g.run = Some(Box::new(crate::demo::Demo(view)));
                            for _ in 0..15 {
                                frame(&mut g, phone);
                            }
                            g.tips = Default::default();
                            if with == "act" {
                                g.hud.act = Some((1, true, 0.0));
                            }
                            if with.ends_with("captions") {
                                g.captions
                                    .say("Rammer legs are about to charge", Some(from));
                                g.captions.say("The ground is about to shake", Some(from));
                            }
                            for _ in 0..3 {
                                frame(&mut g, phone);
                            }
                            let Some(plate) = g.tip_plate() else {
                                nowhere.push(what);
                                continue;
                            };
                            shown += 1;
                            let safe = g.safe();
                            assert!(safe.contains_rect(plate), "{what}: {plate:?}");
                            let grow = crate::ui::text_scale();
                            let clock = clock_rect(safe, grow);
                            let mut others = vec![
                                ("the clock", clock),
                                ("pause", crate::ui::hud::pause_rect(safe)),
                            ];
                            others.extend(thumb_areas(safe).map(|a| ("a thumb", a)));
                            others.extend(g.caption_pills().into_iter().map(|c| ("a caption", c)));
                            let groups = group_rects(clock, 2, 0, grow);
                            others.extend(groups.into_iter().map(|c| ("a group", c.1)));
                            // As in the picture: the line about the passage, the act's two, and the one about somebody away.
                            let strip = Rect::from_min_size(
                                pos2(clock.center().x - 118.0 * grow, clock.bottom() + 8.0),
                                crate::ui::hud::PASSAGE_LINE * grow,
                            );
                            others.push(("the passage line", strip));
                            if with.starts_with("away") {
                                let at = away_at(safe, grow);
                                let line = Rect::from_center_size(at, egui::vec2(160.0, 20.0));
                                others.push(("who is away", line));
                            }
                            for (name, other) in others {
                                assert!(!plate.intersects(other), "{what}: on {name}");
                            }
                            // The words of the plate and no others lie on it: names, marks and acts as they are drawn.
                            let out = frame(&mut g, phone);
                            let mut found = Vec::new();
                            for s in &out.shapes {
                                words(&s.shape, s.clip_rect, Rect::EVERYTHING, &mut found);
                            }
                            let plate = g.tip_plate().expect("still there");
                            let on_it = found.iter().filter(|w| overlap(w.ink, plate));
                            let said: String = on_it.map(|w| w.text.as_str()).collect();
                            let lines: &[&str] = match attack {
                                AttackKind::Ram => {
                                    &["Rammer! Step off its line.", "Step off its line!"]
                                }
                                AttackKind::Slam => &["Get out of the circle, or jump!"],
                                _ => &["Step out of the circle."],
                            };
                            let said = said.replace('\n', " ");
                            assert!(lines.contains(&said.as_str()), "{what}: {said}");
                            short += (said != lines[0]) as u32;
                            // Never smaller than the points under the clock.
                            let (big, least) = (17.0 * grow, 12.0 * grow);
                            let high = plate.height() - 12.0;
                            let rows = if high > big * 1.6 { 2.0 } else { 1.0 };
                            assert!(high / rows > least, "{what}: {high} for {rows} rows");
                            small += (high / rows < big) as u32;
                            let covers = (0..=40).any(|k| {
                                let at = from.lerp(me, k as f32 / 40.0);
                                [0.0, 1.0].iter().any(|y| {
                                    seen_at(&g, phone, Vec3::new(at.x, *y, at.y))
                                        .is_some_and(|p| plate.contains(p))
                                })
                            });
                            // Nor on the circle of a throw, or on the way there through the air.
                            let radius = sev_sim::tune::THROW_RADIUS;
                            let lob = attack == AttackKind::Throw
                                && ((0..16).any(|k| {
                                    let turn = std::f32::consts::TAU * k as f32 / 16.0;
                                    let at = me + glam::Vec2::from_angle(turn) * radius;
                                    seen_at(&g, phone, Vec3::new(at.x, 0.0, at.y))
                                        .is_some_and(|p| plate.contains(p))
                                }) || (0..=40).any(|k| {
                                    let (at, high) = sev_sim::arc(from, me, k as f32 / 40.0);
                                    seen_at(&g, phone, Vec3::new(at.x, high, at.y))
                                        .is_some_and(|p| plate.contains(p))
                                }));
                            let covers = covers || lob;
                            // Behind the samurai, where a run ends, it may lie on the line. Only counted.
                            let on = (me - from).normalize_or_zero();
                            let past = (sev_sim::tune::RAM.travel - far).max(0.0);
                            let far_end = (1..=40).any(|k| {
                                let at = me + on * (past * k as f32 / 40.0);
                                seen_at(&g, phone, Vec3::new(at.x, 0.0, at.y))
                                    .is_some_and(|p| plate.contains(p))
                            });
                            behind += (attack == AttackKind::Ram && far_end) as u32;
                            if covers {
                                on_the_line.push(what);
                            }
                        }
                    }
                }
            }
        }
    }
    println!(
        "{} of {shown} on the line, {} not at all",
        on_the_line.len(),
        nowhere.len()
    );
    println!("{behind} on the end of the line behind the samurai, {short} in the short sentence, {small} in smaller type");
    assert!(nowhere.is_empty(), "{nowhere:#?}");
    assert!(on_the_line.is_empty(), "{on_the_line:#?}");
}

/// The smallest screen there is, at the largest text.
const SMALLEST: usize = 3;
const LARGEST: u8 = 2;

/// The place on the floor that is seen at `at`, in points.
fn floor_at(g: &Game, at: egui::Pos2) -> glam::Vec2 {
    let (_, size, ppp, _) = PHONES[SMALLEST];
    let ppp = crate::game::ui_ppp(size, ppp);
    let screen = egui::vec2(size.0 as f32 / ppp, size.1 as f32 / ppp);
    let back = g.scene().camera.view_proj(screen.x / screen.y).inverse();
    let (x, y) = (at.x / screen.x * 2.0 - 1.0, 1.0 - at.y / screen.y * 2.0);
    let near = back.project_point3(glam::Vec3::new(x, y, 0.2));
    let far = back.project_point3(glam::Vec3::new(x, y, 0.8));
    let p = near.lerp(far, near.y / (near.y - far.y));
    glam::Vec2::new(p.x, p.z)
}

/// A game on that screen looking at `view`, the first line about a Rammer not yet said.
fn meets(view: sev_net::View) -> Game {
    let mut g = game("night-hud", LARGEST);
    g.run = Some(Box::new(crate::demo::Demo(view)));
    for _ in 0..15 {
        frame(&mut g, SMALLEST);
    }
    g.tips = Default::default();
    for _ in 0..3 {
        frame(&mut g, SMALLEST);
    }
    g
}

/// Somebody else winds up a charge along these places on the floor.
fn also_runs(view: &mut sev_net::View, who: usize, along: &[glam::Vec2]) {
    use sev_sim::{tune, Mind};
    let p = &mut view.world.pieces[who];
    p.pos = along[0];
    p.mind = Mind::WindUp {
        attack: sev_sim::AttackKind::LegCharge,
        t: 0.2,
        total: tune::RAM.wind,
    };
    let mut points = [*along.last().expect("a line"); 5];
    points[..along.len()].copy_from_slice(along);
    view.world.ways.push(sev_sim::Way {
        piece: p.id,
        points,
        count: along.len() as u8,
        half: tune::RAM_GIRTH + tune::SAMURAI_RADIUS,
        from: view.world.tick + 60,
        ticks: 60,
    });
}

/// With the lines of other attackers, a partner who is down and the way out in the way there is no place for the first line about a Rammer: it is not said,
/// and the next Rammer brings it.
#[test]
fn with_no_free_place_the_first_line_waits_for_the_next_rammer() {
    use glam::Vec2;
    use sev_sim::{AttackKind, Mind, Stance};
    let calm = first_meeting(AttackKind::Ram, 7.0, std::f32::consts::FRAC_PI_2);
    let g = meets(calm.clone());
    let safe = g.safe();
    let at = |x: f32, y: f32| floor_at(&g, safe.min + safe.size() * egui::vec2(x, y));
    let mut full = calm.clone();
    for (who, high, low) in [(1, 0.2, 0.38), (2, 0.56, 0.74)] {
        let along = [at(0.05, high), at(0.95, high), at(0.95, low), at(0.05, low)];
        also_runs(&mut full, who, &along);
    }
    full.world.players[1].pos = at(0.5, 0.82);
    full.world.players[1].stance = Stance::Down { t: 1.0 };
    // Market Lane, entered from its near end: its mouth is on the screen, to the left.
    let offer = full.world.offer.as_mut().expect("a way out");
    (offer.passage, offer.from_max) = (0, true);

    let mut g = meets(full);
    for _ in 0..10 {
        frame(&mut g, SMALLEST);
        assert_eq!(g.tip_plate(), None, "no place is free");
    }
    let mut over = calm.clone();
    over.world.pieces[0].mind = Mind::Roam;
    g.run = Some(Box::new(crate::demo::Demo(over)));
    frame(&mut g, SMALLEST);
    assert_eq!(g.tips.now(), None, "it was not said");
    let mut next = calm;
    next.world.offer = None;
    next.world.players[1].pos = Vec2::new(-15.0, 3.0);
    g.run = Some(Box::new(crate::demo::Demo(next)));
    for _ in 0..3 {
        frame(&mut g, SMALLEST);
    }
    assert!(g.tip_plate().is_some(), "the next Rammer brings it");
}

/// With one other attacker about, where the line would have stood, it is shown where it covers nothing of that one.
#[test]
fn the_first_line_covers_nothing_of_another_attacker() {
    use glam::{Vec2, Vec3};
    let calm = first_meeting(sev_sim::AttackKind::Ram, 7.0, std::f32::consts::FRAC_PI_2);
    let g = meets(calm.clone());
    let alone = g.tip_plate().expect("shown");
    let from = floor_at(&g, alone.center() + egui::vec2(0.0, 20.0));
    let to = from + Vec2::new(-5.0, 0.0);
    let mut view = calm;
    also_runs(&mut view, 1, &[from, to]);
    let half = view.world.ways[0].half;
    let g = meets(view);
    let plate = g.tip_plate().expect("there is room elsewhere");
    let aside = (to - from).perp().normalize();
    let line = (0..=40).flat_map(|k| {
        let at = from.lerp(to, k as f32 / 40.0);
        [-half, 0.0, half].map(|w| Vec3::new(at.x + aside.x * w, 0.0, at.y + aside.y * w))
    });
    let body = [0.0, 1.0, 2.0].map(|y| Vec3::new(from.x, y, from.y));
    let on = line
        .chain(body)
        .filter(|p| seen_at(&g, SMALLEST, *p).is_some_and(|p| plate.contains(p)));
    assert_eq!(
        on.count(),
        0,
        "{plate:?} lies on the other one, alone it was at {alone:?}"
    );
}
