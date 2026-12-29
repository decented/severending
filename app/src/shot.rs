//! Headless screenshots: the real screens on a virtual 60 Hz clock, the last frame written to a PNG.

use crate::audio_glue::Audio;
use crate::cli::Options;
use crate::demo::{self, Demo};
use crate::game::{FrameIn, Game, Insets, Screen, TouchPhase};
use crate::gfx::{Gpu, Offscreen, Painter, Quality, SHOT_FORMAT};
use crate::platform::Desktop;
use crate::settings::{Graphics, PLACE};
use crate::ui::menus::Cmd;
use sev_net::{Carrier, Guest, Room};

const DT: f32 = 1.0 / 60.0;

fn rooms() -> Vec<Room> {
    let room = |id: &str, a, b, crest, players, carrier| Room {
        id: id.into(),
        host: Guest {
            name: crate::settings::guest_name(a, b),
            crest,
        },
        players,
        max_players: if carrier == Carrier::Wifi { 4 } else { 2 },
        playing: false,
        carrier,
    };
    vec![
        room("a", 9, 6, 4, 1, Carrier::Wifi),
        room("b", 22, 14, 2, 1, Carrier::Wifi),
        room("c", 4, 29, 6, 4, Carrier::Wifi),
    ]
}

/// Set a game up to show a screen. `live` asks for a real run instead of a posed one.
pub fn pose(game: &mut Game, name: &str, live: bool) {
    match name {
        "where" => game.screen = Screen::Where,
        "where-all" => {
            game.screen = Screen::Where;
            game.save.record_night(PLACE, 0b111, 3300);
            game.save.record_night("bathhouse", 0b001, 2000);
        }
        "licences" => game.screen = Screen::Licences,
        "nearby" => game.screen = Screen::Nearby,
        "join" | "join-failed" | "join-other" | "join-other-four" | "join-other-looking"
        | "join-other-failed" => {
            game.screen = Screen::Join;
            game.other_version = name.starts_with("join-other");
            match name {
                "join" | "join-other" | "join-other-four" => {
                    game.rooms = rooms();
                    game.rooms[1].playing = true;
                }
                "join-other-looking" => {}
                _ => game.searching = 60.0,
            }
            if name == "join-other-four" {
                let mut fourth = game.rooms[0].clone();
                fourth.id = "d".into();
                game.rooms.push(fourth);
            }
        }
        "practice" => game.screen = Screen::Practice,
        "practice-open" => {
            game.screen = Screen::Practice;
            game.save.record_night(PLACE, 0b101, 3300);
        }
        "credits" => game.screen = Screen::Credits,
        "title-records" => {
            game.save.record_night(PLACE, 0b101, 3300);
            game.save.record(sev_sim::Place::Fair, 94, 1020);
        }
        "settings" => game.screen = Screen::Settings,
        "tryout" => game.save.record_tryout(94, 1020),
        _ => {
            if let Some(view) = demo::view(name).filter(|_| !live) {
                let asked = name.ends_with("-remove");
                game.run = Some(Box::new(Demo(view)));
                if asked {
                    game.perform(Cmd::AskRemove(1));
                }
                if name.starts_with("night-") {
                    game.save.record_night(PLACE, 0, 2140);
                }
                // Alone, so there is no connection to show.
                game.practice |= name.starts_with("tryout");
                if name == "tryout-results" {
                    game.save.record_tryout(94, 1020);
                }
                if name.starts_with("results") {
                    game.save.record(sev_sim::Place::Fair, 94, 1020);
                }
                if name == "room-bt" {
                    game.carrier = Carrier::Bluetooth;
                }
                game.room_max = 4;
                if name == "captions" {
                    game.save.settings.captions = true;
                }
            }
        }
    }
}

/// What has to happen shortly before the picture is taken: a posed run sends no events and makes no sounds.
pub fn late(game: &mut Game, name: &str) {
    // A knock just made, one long unanswered, and one answered from the middle of a game.
    if name == "connecting" {
        game.connecting_since = Some(game.time);
    }
    if name == "connecting-playing" {
        game.told_to_wait = true;
    }
    if name == "connecting-long" {
        game.connecting_since = Some(game.time - 60.0);
    }
    if name == "act-line" {
        game.hud.act = Some((1, true, 0.0));
    }
    if matches!(name, "night-ram" | "night-slam" | "night-lob") {
        game.tips = Default::default();
    }
    if name == "captions" {
        game.captions
            .say("Attack coming from behind", Some(glam::Vec2::new(0.0, 8.0)));
        game.captions
            .say("A gate opens", Some(glam::Vec2::new(-20.0, 0.0)));
    }
}

pub fn run(mut opts: Options) -> Result<(), String> {
    let name = opts.shot.clone().ok_or("no --shot screen")?;
    let path = opts.out.clone().ok_or("no --out file")?;
    // A picture of a place alone, for the Where to screen.
    let still = name == "still";
    if !still && !demo::SCREENS.contains(&name.as_str()) {
        return Err(format!(
            "unknown screen {name:?}; screens: {}",
            demo::SCREENS.join(", ")
        ));
    }
    let (w, h) = opts.size;
    let ppp = opts.ppp;
    opts.tryout |= name.starts_with("tryout");
    // A scenario or the bot asks for a real run rather than a posed one.
    let live = opts.scenario.is_some() || opts.bot;
    // Night results hold for the bell before there is anything to see.
    let at = if name.starts_with("night-results") {
        opts.at.max(4.5)
    } else {
        opts.at
    };
    let gpu = Gpu::headless()?;
    let mut quality = Quality::new(&gpu.adapter);
    quality.update(Graphics::High, 0.0);
    let place = opts.place.unwrap_or_default();
    let mut painter = Painter::new(&gpu, SHOT_FORMAT, quality.tier, place);
    let (library, _) = crate::render_glue::library(place);
    let mut game = Game::new(opts, None, &library, Box::new(Desktop), Audio::silent());
    game.save.settings.text_size = game.opts.text_size;
    pose(&mut game, &name, live);

    let size = (w, h);
    let mm_per_px = 0.15875 / crate::game::ui_ppp(size, ppp);
    let frames = ((at / DT).round() as u32).max(2);
    let mut textures = egui::TexturesDelta::default();
    let mut last = None;
    let px = |x: f32, y: f32| (x * w as f32, y * h as f32);
    for i in 0..frames {
        // Put thumbs on the glass for the run's picture: steering on the left, a cut being drawn on the right.
        if matches!(name.as_str(), "hud" | "night-hud") && !live {
            let left = frames.saturating_sub(12);
            if i == left {
                game.touch(1, TouchPhase::Down, px(0.14, 0.72), 0.0);
                game.touch(1, TouchPhase::Move, px(0.165, 0.66), 0.0);
            }
            if i + 6 >= frames && i < frames - 1 {
                let k = (i + 6 - frames) as f32 / 5.0;
                let p = px(0.70 + 0.16 * k, 0.74 - 0.17 * k + 0.07 * (k * 3.1).sin());
                game.touch(
                    2,
                    if i + 6 == frames {
                        TouchPhase::Down
                    } else {
                        TouchPhase::Move
                    },
                    p,
                    0.0,
                );
            }
        }
        if i + 40 == frames.max(40) {
            late(&mut game, &name);
        }
        let (mut out, ui_ppp) = game.frame(&FrameIn {
            dt: DT,
            size_px: size,
            native_ppp: ppp,
            mm_per_px,
            insets: {
                let [left, top, right, bottom] = game.opts.insets;
                Insets {
                    left,
                    top,
                    right,
                    bottom,
                }
            },
        });
        textures.append(std::mem::take(&mut out.textures_delta));
        last = Some((out, ui_ppp));
    }
    let (mut out, ui_ppp) = last.ok_or("nothing to draw")?;
    out.textures_delta = textures;
    let target = Offscreen::new(&gpu.device, w, h);
    if still {
        out.shapes.clear();
    }
    painter.stand_in(&gpu, game.place(), true);
    painter.paint(
        &gpu,
        &target.view,
        size,
        &quality,
        game.scene(),
        &game.egui,
        out,
        ui_ppp,
    );
    target.save_png(&gpu, &path)?;
    println!("wrote {} ({w}x{h}, {name}, t={at}s)", path.display());
    Ok(())
}
