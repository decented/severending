//! Every screen that is not the run itself. Each draws itself and says what was asked of it.

use super::night;
use super::where_to;
use super::*;
use crate::settings::{place_key, Best, Graphics, Save, STICK_MM};
use crate::text;
use egui::{vec2, Align2, Color32, Rect, Stroke};
use sev_net::{Carrier, Closed, Room, View};
use sev_sim::{Place, Scenario};

#[derive(Clone, PartialEq, Debug)]
pub enum Cmd {
    Nearby,
    Practice,
    Settings,
    Credits,
    /// True for Endless.
    Mode(bool),
    Back,
    Host,
    /// Host, once a place has been chosen.
    HostWhere,
    /// The host looks at the places again, the room open.
    WhereTo,
    ChoosePlace(Place),
    Licences,
    Search,
    Retry,
    ChangeConnection,
    Carrier(Carrier),
    Join(Room),
    Reroll,
    Ready(bool),
    /// The host has tapped somebody's card: ask before anything happens.
    AskRemove(u8),
    Keep,
    Remove(u8),
    /// Out of this room and back to the list of them.
    Rooms,
    StartPractice,
    Resume,
    PlayAgain,
    Leave,
    Changed,
}

/// How long the room search runs before admitting it has found nothing.
pub const SEARCH_PATIENCE: f32 = 8.0;

fn centred(c: egui::Pos2, w: f32, h: f32) -> Rect {
    Rect::from_center_size(c, vec2(w, h))
}

/// Darken the fair enough for text while keeping it alive behind.
pub fn scrim(ui: &Ui, strength: f32) {
    let s = ui.screen;
    gradient(
        &ui.p,
        s,
        alpha(Palette::INK, strength * 0.9),
        alpha(Palette::INK, strength),
    );
    vignette(
        &ui.p,
        s,
        s.height() * 0.45,
        alpha(Color32::from_rgb(8, 4, 20), strength),
    );
}

pub(super) fn heading(ui: &Ui, s: &str) {
    let y = ui.safe.top() + 36.0;
    title(
        &ui.p,
        egui::pos2(ui.safe.center().x, y),
        Align2::CENTER_CENTER,
        s,
        30.0,
        Palette::CREAM,
    );
}

/// Crest, name and a small "tap for another" hint.
fn guest_chip(ui: &mut Ui, save: &Save, right: egui::Pos2) -> bool {
    let rect = Rect::from_min_size(egui::pos2(right.x - 210.0, right.y), vec2(210.0, 52.0));
    let (click, a) = ui.touch(id_of("guest"), rect);
    ui.p.rect_filled(rect.shrink(a * 1.5), 26.0, alpha(Palette::INK, 0.82));
    ui.p.rect_stroke(
        rect.shrink(a * 1.5),
        26.0,
        Stroke::new(1.5_f32, alpha(Palette::LINE, 0.9)),
        egui::StrokeKind::Inside,
    );
    crest::badge(
        &ui.p,
        rect.left_center() + vec2(26.0, 0.0),
        22.0,
        save.crest,
        Palette::VERMILION,
    );
    fitted(
        &ui.p,
        rect.left_center() + vec2(56.0, -9.0),
        Align2::LEFT_CENTER,
        &save.name,
        display(18.0),
        Palette::CREAM,
        144.0,
    );
    fitted(
        &ui.p,
        rect.left_center() + vec2(56.0, 12.0),
        Align2::LEFT_CENTER,
        "Tap for a new name",
        body(10.5),
        Palette::MUTED,
        144.0,
    );
    click
}

pub fn title_screen(ui: &mut Ui, save: &Save, place: Place, version: &str) -> Vec<Cmd> {
    let mut out = Vec::new();
    let s = ui.screen;
    let safe = ui.safe;
    gradient(
        &ui.p,
        Rect::from_min_max(egui::pos2(s.left(), s.bottom() * 0.45), s.max),
        Color32::TRANSPARENT,
        alpha(Palette::INK, 0.92),
    );
    vignette(&ui.p, s, s.height() * 0.3, Color32::from_black_alpha(110));
    let cx = safe.center().x;
    let size = (safe.width() * 0.094).min(86.0);
    logo(
        &ui.p,
        egui::pos2(cx, safe.top() + safe.height() * 0.34),
        size,
        (ui.enter * 0.8).min(1.0),
        ui.time,
    );
    title(
        &ui.p,
        egui::pos2(cx, safe.top() + safe.height() * 0.34 + size * 0.95),
        Align2::CENTER_CENTER,
        "Cut them down. They keep coming.",
        17.0,
        Palette::CREAM,
    );

    let y = safe.bottom() - 50.0 + (1.0 - ease_out(ui.enter)) * 30.0;
    if ui.button(
        centred(egui::pos2(cx, y - 4.0), 230.0, 58.0),
        "Play nearby",
        Kind::Primary,
    ) {
        out.push(Cmd::Nearby);
    }
    // On a narrow screen the side buttons give up width, never the edge.
    let side = ((safe.width() - 230.0) / 2.0 - 24.0).min(184.0);
    let from = 115.0 + 10.0 + side * 0.5;
    if ui.button(
        centred(egui::pos2(cx - from, y), side, 50.0),
        "Practice alone",
        Kind::Plain,
    ) {
        out.push(Cmd::Practice);
    }
    if ui.button(
        centred(egui::pos2(cx + from, y), side, 50.0),
        "Settings",
        Kind::Plain,
    ) {
        out.push(Cmd::Settings);
    }
    if guest_chip(ui, save, egui::pos2(safe.right() - 14.0, safe.top() + 12.0)) {
        out.push(Cmd::Reroll);
    }
    let left = safe.left() + 24.0;
    let wide = (safe.right() - 328.0 - left - 10.0).min(190.0);
    let best = save.best(place);
    let mut lines = Vec::new();
    if save.lantern_count() > 0 {
        lines.push((format!("{} of 12 lanterns", save.lantern_count()), 15.0));
    }
    if best != Best::default() {
        lines.push((where_to::name(place).to_string(), 13.0));
    }
    if best.night > 0 {
        lines.push((format!("Best night {}", best.night), 13.0));
    }
    if best.score > 0 {
        lines.push((
            format!("Endless {} · {}", text::clock(best.time), best.score),
            13.0,
        ));
    }
    let mut y = safe.top() + 16.0;
    if save.lantern_count() > 0 {
        night::lantern(&ui.p, egui::pos2(left + 9.0, y + 10.0), 10.0, true);
    }
    for (i, (line, size)) in lines.iter().enumerate() {
        let x = if i == 0 && save.lantern_count() > 0 {
            left + 24.0
        } else {
            left
        };
        let font = fit(&ui.p, line, display(*size), wide - (x - left));
        let r = title(
            &ui.p,
            egui::pos2(x, y),
            Align2::LEFT_TOP,
            line,
            font.size / text_scale(),
            Palette::CREAM,
        );
        y = r.bottom();
    }
    // Beside the name, above the logo: the bottom row has no room to spare on a short screen.
    let credits = Rect::from_min_size(
        egui::pos2(safe.right() - 328.0, safe.top() + 14.0),
        vec2(96.0, 48.0),
    );
    if ui.button(credits, "Credits", Kind::Quiet) {
        out.push(Cmd::Credits);
    }
    text(
        &ui.p,
        egui::pos2(safe.right() - 26.0, safe.bottom() - 4.0),
        Align2::RIGHT_BOTTOM,
        version,
        body(10.0),
        alpha(Palette::MUTED, 0.7),
    );
    out
}

fn wifi_icon(p: &egui::Painter, c: egui::Pos2, r: f32, col: Color32) {
    for (i, k) in [1.0, 0.64, 0.3].iter().enumerate() {
        let pts: Vec<_> = (0..=12)
            .map(|j| {
                let a = (-135.0 + j as f32 * 7.5_f32).to_radians();
                c + vec2(a.cos(), a.sin()) * r * *k + vec2(0.0, r * 0.45)
            })
            .collect();
        p.line(
            pts,
            Stroke::new(r * 0.17, alpha(col, 1.0 - i as f32 * 0.05)),
        );
    }
    p.circle_filled(c + vec2(0.0, r * 0.45), r * 0.13, col);
}

fn bt_icon(p: &egui::Painter, c: egui::Pos2, r: f32, col: Color32) {
    let at = |x: f32, y: f32| c + vec2(x * r, y * r);
    p.line(
        vec![
            at(-0.45, -0.45),
            at(0.45, 0.45),
            at(0.0, 0.9),
            at(0.0, -0.9),
            at(0.45, -0.45),
            at(-0.45, 0.45),
        ],
        Stroke::new(r * 0.16, col),
    );
}

fn carrier_icon(p: &egui::Painter, c: egui::Pos2, r: f32, carrier: Carrier, col: Color32) {
    match carrier {
        Carrier::Wifi => wifi_icon(p, c, r, col),
        Carrier::Bluetooth => bt_icon(p, c, r, col),
    }
}

fn carrier_name(c: Carrier) -> &'static str {
    match c {
        Carrier::Wifi => "Wi-Fi",
        Carrier::Bluetooth => "Bluetooth",
    }
}

pub fn nearby(ui: &mut Ui, carrier: Carrier, note: Option<&str>) -> Vec<Cmd> {
    let mut out = Vec::new();
    scrim(ui, 0.78);
    heading(ui, "Play nearby");
    if ui.back() {
        out.push(Cmd::Back);
    }
    let safe = ui.safe;
    let cx = safe.center().x;
    let seg = centred(egui::pos2(cx, safe.top() + 88.0), 300.0, 44.0);
    if let Some(i) = ui.segmented(
        seg,
        "carrier",
        &["Wi-Fi", "Bluetooth"],
        (carrier == Carrier::Bluetooth) as usize,
    ) {
        out.push(Cmd::Carrier(if i == 0 {
            Carrier::Wifi
        } else {
            Carrier::Bluetooth
        }));
    }
    let top = safe.top() + 130.0;
    let h = (safe.bottom() - top - 50.0).min(200.0);
    for (i, (name, line, col)) in [
        (
            "Host",
            "Open a room and wait for friends",
            Palette::VERMILION,
        ),
        (
            "Join",
            "Find a room that is already open",
            Palette::TURQUOISE,
        ),
    ]
    .iter()
    .enumerate()
    {
        let rect = Rect::from_min_size(
            egui::pos2(cx - 290.0 + i as f32 * 300.0, top),
            vec2(280.0, h),
        );
        let (click, a) = ui.touch(id_of(name), rect);
        let face = ui.slab(
            rect,
            mix(Palette::PANEL, *col, 0.1 + a * 0.2),
            Color32::from_rgb(0x10, 0x09, 0x26),
            a,
        );
        let c = face.center();
        crest::emblem(
            &ui.p,
            c - vec2(0.0, h * 0.22),
            h * 0.16,
            if i == 0 { 0 } else { 6 },
            *col,
            Palette::PANEL,
        );
        title(
            &ui.p,
            c + vec2(0.0, h * 0.1),
            Align2::CENTER_CENTER,
            name,
            38.0,
            Palette::CREAM,
        );
        paragraph(
            &ui.p,
            egui::pos2(c.x, c.y + h * 0.26),
            250.0,
            line,
            body(13.0),
            Palette::MUTED,
        );
        if click {
            out.push(if i == 0 { Cmd::HostWhere } else { Cmd::Search });
        }
    }
    let foot = match (note, carrier) {
        (Some(n), _) => n,
        (None, Carrier::Wifi) => "Both phones on the same Wi-Fi or hotspot. No internet needed.",
        (None, Carrier::Bluetooth) => "Two players. Works with Wi-Fi and mobile data off.",
    };
    let col = if note.is_some() {
        Palette::AMBER
    } else {
        Palette::MUTED
    };
    fitted(
        &ui.p,
        egui::pos2(cx, safe.bottom() - 24.0),
        Align2::CENTER_CENTER,
        foot,
        body(14.0),
        col,
        safe.width() - 24.0,
    );
    out
}

/// Three blades chasing round: we are looking.
fn spinner(ui: &Ui, c: egui::Pos2, r: f32) {
    for i in 0..3 {
        let base = ui.time as f32 * 4.0 + i as f32 * std::f32::consts::TAU / 3.0;
        let pts: Vec<_> = (0..10)
            .map(|j| {
                c + vec2(
                    (base + j as f32 * 0.14).cos(),
                    (base + j as f32 * 0.14).sin(),
                ) * r
            })
            .collect();
        ui.p.line(
            pts,
            Stroke::new(
                5.0_f32,
                [Palette::VERMILION, Palette::TURQUOISE, Palette::LIME][i],
            ),
        );
    }
}

/// Under the list, and wherever there is none: a room with another version of the game is not in it, and somebody nearby is waiting for this phone there.
pub const ANOTHER_VERSION: &str = concat!(
    "A room nearby has another version of the game. Everybody needs the same one; this phone has ",
    env!("CARGO_PKG_VERSION"),
    "."
);

/// `other`: a room of another version is near.
pub fn join(
    ui: &mut Ui,
    carrier: Carrier,
    rooms: &[Room],
    other: bool,
    searching: f32,
    note: Option<&str>,
) -> Vec<Cmd> {
    let mut out = Vec::new();
    scrim(ui, 0.8);
    heading(ui, "Join a room");
    if ui.back() {
        out.push(Cmd::ChangeConnection);
    }
    let safe = ui.safe;
    let cx = safe.center().x;
    let failed = rooms.is_empty() && (searching >= SEARCH_PATIENCE || note.is_some());
    if rooms.is_empty() && !failed {
        let c = egui::pos2(cx, safe.center().y);
        spinner(ui, c - vec2(0.0, 18.0), 30.0);
        title(
            &ui.p,
            c + vec2(0.0, 42.0),
            Align2::CENTER_CENTER,
            "Looking for rooms…",
            22.0,
            Palette::CREAM,
        );
        let h = paragraph(
            &ui.p,
            c + vec2(0.0, 62.0),
            420.0,
            &format!(
                "Searching over {}. Ask your partner to tap Host.",
                carrier_name(carrier)
            ),
            body(14.0),
            Palette::MUTED,
        );
        if other {
            another_version(ui, c + vec2(0.0, 72.0 + h));
        }
    } else if failed {
        let r = ui.panel(centred(
            egui::pos2(cx, safe.center().y + 24.0),
            580.0,
            268.0,
        ));
        title(
            &ui.p,
            egui::pos2(r.center().x, r.top() + 36.0),
            Align2::CENTER_CENTER,
            if other {
                "No room you can join"
            } else {
                "No room found"
            },
            28.0,
            Palette::CREAM,
        );
        let why = note.map(str::to_string).unwrap_or_else(|| {
            match carrier {
                _ if other => ANOTHER_VERSION,
                Carrier::Wifi => "Check that both phones are on the same Wi-Fi or hotspot and that your partner is hosting. Some public networks keep phones apart: try Bluetooth.",
                Carrier::Bluetooth => "Check that Bluetooth is on, that your partner is hosting over Bluetooth, and that the phones are close together.",
            }
            .to_string()
        });
        paragraph(
            &ui.p,
            egui::pos2(r.center().x, r.top() + 66.0),
            490.0,
            &why,
            body(15.0),
            Palette::MUTED,
        );
        if ui.button(
            centred(
                egui::pos2(r.center().x - 132.0, r.bottom() - 46.0),
                200.0,
                50.0,
            ),
            "Retry",
            Kind::Primary,
        ) {
            out.push(Cmd::Retry);
        }
        if ui.button(
            centred(
                egui::pos2(r.center().x + 132.0, r.bottom() - 46.0),
                250.0,
                50.0,
            ),
            "Change connection",
            Kind::Plain,
        ) {
            out.push(Cmd::ChangeConnection);
        }
    } else {
        // Four rooms and the line under them only fit closer together.
        let (high, apart) = if other && rooms.len() > 3 {
            (50.0, 56.0)
        } else {
            (56.0, 68.0)
        };
        let row = |i: usize| {
            let y = safe.top() + 72.0 + high / 2.0 + i as f32 * apart;
            centred(egui::pos2(cx, y), 520.0, high)
        };
        if other {
            let last = row(rooms.len().min(4) - 1).bottom();
            another_version(ui, egui::pos2(cx, last + 10.0));
        }
        for (i, room) in rooms.iter().take(4).enumerate() {
            let rect = row(i);
            let full = room.players >= room.max_players && !room.playing;
            let (click, a) = ui.touch(id_of(&room.id), rect);
            let face = ui.slab(
                rect,
                mix(Palette::PANEL_HI, Color32::WHITE, a * 0.12),
                Palette::INK,
                a,
            );
            crest::badge(
                &ui.p,
                face.left_center() + vec2(34.0, 0.0),
                22.0,
                room.host.crest,
                Palette::VERMILION,
            );
            fitted(
                &ui.p,
                face.left_center() + vec2(68.0, 0.0),
                Align2::LEFT_CENTER,
                &room.host.name,
                display(23.0),
                Palette::CREAM,
                200.0,
            );
            text(
                &ui.p,
                face.right_center() - vec2(178.0, 0.0),
                Align2::RIGHT_CENTER,
                &format!("{}/{}", room.players, room.max_players),
                display(20.0),
                if full { Palette::MUTED } else { Palette::LIME },
            );
            carrier_icon(
                &ui.p,
                face.right_center() - vec2(145.0, 2.0),
                12.0,
                room.carrier,
                Palette::MUTED,
            );
            // What stands in the way, where the connection's name would be. A game under way can still be
            // knocked on.
            let (word, colour) = match (full, room.playing) {
                (true, _) => ("Full", Palette::CREAM),
                (false, true) => ("Playing", Palette::AMBER),
                _ => (carrier_name(room.carrier), Palette::MUTED),
            };
            fitted(
                &ui.p,
                face.right_center() - vec2(122.0, 0.0),
                Align2::LEFT_CENTER,
                word,
                body(14.0),
                colour,
                88.0,
            );
            if !full {
                text(
                    &ui.p,
                    face.right_center() - vec2(20.0, 0.0),
                    Align2::RIGHT_CENTER,
                    "›",
                    display(34.0),
                    Palette::CREAM,
                );
            }
            if click && !full {
                out.push(Cmd::Join(room.clone()));
            }
        }
    }
    out
}

fn another_version(ui: &mut Ui, at: egui::Pos2) {
    paragraph(
        &ui.p,
        at,
        500.0,
        ANOTHER_VERSION,
        body(14.0),
        Palette::AMBER,
    );
}

/// What Endless says while it is shut.
pub const CLOSED_LINE: &str = "Get through a night to open this";

pub fn mode_line(scenario: Scenario, passages: bool) -> &'static str {
    match scenario {
        Scenario::Night if passages => "Five minutes. Last until dawn.",
        // The third lantern asks for more points than time alone can give.
        Scenario::Night => "No crossing bonus: two lanterns at most.",
        Scenario::Run => "No dawn. Last as long as you can.",
        _ => "A test scene.",
    }
}

/// Night or Endless, side by side. Endless is shown shut until it has been opened.
pub(super) fn mode_choice(ui: &mut Ui, r: Rect, endless: bool, open: bool) -> Option<bool> {
    let mut hit = None;
    let w = (r.width() - 8.0) / 2.0;
    for (i, name) in ["Night", "Endless"].iter().enumerate() {
        let cell =
            Rect::from_min_size(r.min + vec2(i as f32 * (w + 8.0), 0.0), vec2(w, r.height()));
        let chosen = endless == (i == 1);
        // The command line can choose Endless before it has been opened.
        let shut = i == 1 && !open && !chosen;
        let (click, a) = ui.touch(id_of("mode") ^ (i as u64 + 1), cell);
        let face = cell.shrink(a * 1.5);
        let fill = if chosen {
            Palette::LIME
        } else if shut {
            alpha(Palette::INK, 0.7)
        } else {
            Palette::PANEL_HI
        };
        ui.p.rect_filled(face, 12.0, fill);
        ui.p.rect_stroke(
            face,
            12.0,
            Stroke::new(1.5_f32, Palette::LINE),
            egui::StrokeKind::Inside,
        );
        let ink = if chosen {
            Palette::INK
        } else if shut {
            alpha(Palette::MUTED, 0.6)
        } else {
            Palette::CREAM
        };
        let at = face.center() + vec2(if shut { 10.0 } else { 0.0 }, 0.0);
        let label = text(&ui.p, at, Align2::CENTER_CENTER, name, display(20.0), ink);
        if shut {
            let c = egui::pos2(label.left() - 14.0, at.y + 2.0);
            ui.p.circle_stroke(c - vec2(0.0, 5.0), 5.0, Stroke::new(2.5_f32, ink));
            ui.p.rect_filled(
                Rect::from_center_size(c + vec2(0.0, 2.0), vec2(16.0, 12.0)),
                2.0,
                ink,
            );
        }
        if click && !shut {
            hit = Some(i == 1);
        }
    }
    hit
}

pub fn practice(ui: &mut Ui, save: &mut Save, place: Place, fixed: Option<Scenario>) -> Vec<Cmd> {
    let mut out = Vec::new();
    scrim(ui, 0.72);
    heading(ui, &format!("Practice: {}", where_to::name(place)));
    if ui.back() {
        out.push(Cmd::Back);
    }
    let safe = ui.safe;
    let cx = safe.center().x;
    let short = safe.height() < 400.0;
    let top = if short { 60.0 } else { 70.0 };
    let r = ui.panel(Rect::from_min_size(
        egui::pos2(cx - 270.0, safe.top() + top),
        vec2(540.0, (safe.height() - top - 72.0).min(232.0)),
    ));
    let c = egui::pos2(r.left() + 100.0, r.top() + 66.0);
    glow(&ui.p, c, 80.0, 80.0, alpha(Palette::VERMILION, 0.35));
    crest::seat_badge(&ui.p, c, 42.0, 0, Palette::VERMILION);
    let font = fit(&ui.p, &save.name, display(21.0), 180.0);
    title(
        &ui.p,
        c + vec2(0.0, 62.0),
        Align2::CENTER_CENTER,
        &save.name,
        font.size / text_scale(),
        Palette::CREAM,
    );
    let bits = save.lanterns_at(place_key(place));
    for i in 0..3 {
        let at = c + vec2((i as f32 - 1.0) * 36.0, 116.0);
        night::lantern(&ui.p, at, 15.0, bits & (1 << i) != 0);
    }
    let x = r.left() + 210.0;
    let scenario = fixed.unwrap_or_else(|| save.scenario(place));
    let open = save.endless_open(place);
    let row = Rect::from_min_size(egui::pos2(x, r.top() + 16.0), vec2(308.0, 50.0));
    if let Some(endless) = mode_choice(ui, row, scenario == Scenario::Run, open) {
        out.push(Cmd::Mode(endless));
    }
    fitted(
        &ui.p,
        egui::pos2(row.center().x, r.top() + 84.0),
        Align2::CENTER_CENTER,
        if open {
            mode_line(scenario, save.settings.passages)
        } else {
            CLOSED_LINE
        },
        body(14.0),
        Palette::MUTED,
        row.width(),
    );
    for (i, (label, value)) in [
        ("Crossing bonus", &mut save.settings.passages),
        ("Horde matches your skill", &mut save.settings.adaptive),
    ]
    .into_iter()
    .enumerate()
    {
        let row = Rect::from_min_size(
            egui::pos2(x, r.top() + 102.0 + i as f32 * 50.0),
            vec2(308.0, 48.0),
        );
        text(
            &ui.p,
            row.left_center(),
            Align2::LEFT_CENTER,
            label,
            bold(16.0),
            Palette::CREAM,
        );
        if ui.toggle(row, label, *value) {
            *value = !*value;
            out.push(Cmd::Changed);
        }
    }
    if ui.button(
        centred(
            egui::pos2(cx, safe.bottom() - if short { 36.0 } else { 46.0 }),
            260.0,
            if short { 56.0 } else { 60.0 },
        ),
        "Start",
        Kind::Primary,
    ) {
        out.push(Cmd::StartPractice);
    }
    out
}

/// The number that fills the screen before a run and after a pause.
/// The run is on and the place is not there yet.
pub fn getting_ready(ui: &mut Ui, place: Place) {
    ui.p.rect_filled(ui.screen, 0.0, Palette::INK);
    let line = format!("Getting the {} ready…", where_to::name(place));
    let c = ui.safe.center();
    title(&ui.p, c, Align2::CENTER_CENTER, &line, 26.0, Palette::CREAM);
}

/// It never will be: there is no playing on without it.
pub fn no_place(ui: &mut Ui, place: Place) -> Vec<Cmd> {
    ui.p.rect_filled(ui.screen, 0.0, Palette::INK);
    let line = format!(
        "The {} could not be loaded. Close other apps, or close Severending and open it again.",
        where_to::name(place)
    );
    notice(
        ui,
        "Something is missing",
        &line,
        None,
        None,
        "Back to the start",
    )
}

pub fn countdown(ui: &mut Ui, left: f32, resuming: bool, night: bool, place: Place) {
    if night && !resuming {
        start_card(ui, left, place);
        return;
    }
    let c = ui.safe.center() - vec2(0.0, 20.0);
    vignette(
        &ui.p,
        ui.screen,
        ui.screen.height() * 0.4,
        Color32::from_black_alpha(130),
    );
    let n = left.ceil().max(1.0) as u32;
    let phase = 1.0 - (left - left.floor());
    let size = 130.0 + (1.0 - ease_out(phase * 3.0)) * 60.0;
    glow(&ui.p, c, 190.0, 130.0, alpha(Palette::INK, 0.8));
    ui.p.circle_stroke(c, 86.0, Stroke::new(6.0_f32, alpha(Palette::INK, 0.8)));
    let arc: Vec<_> = (0..=60)
        .map(|i| {
            let a = -std::f32::consts::FRAC_PI_2
                + i as f32 / 60.0 * std::f32::consts::TAU * (1.0 - phase);
            c + vec2(a.cos(), a.sin()) * 86.0
        })
        .collect();
    ui.p.line(arc, Stroke::new(5.0_f32, Palette::LIME));
    title(
        &ui.p,
        c,
        Align2::CENTER_CENTER,
        &n.to_string(),
        size / text_scale(),
        Palette::CREAM,
    );
    let caption = Rect::from_center_size(c + vec2(0.0, 122.0), vec2(300.0, 40.0));
    ui.p.rect_filled(caption, 20.0, alpha(Palette::INK, 0.88));
    title(
        &ui.p,
        c + vec2(0.0, 122.0),
        Align2::CENTER_CENTER,
        if resuming {
            "Back into it"
        } else {
            "Stay on your feet"
        },
        24.0,
        Palette::CREAM,
    );
}

/// Kept light and off the middle, so the camera's way down can be seen.
fn start_card(ui: &Ui, left: f32, place: Place) {
    let safe = ui.safe;
    let c = egui::pos2(safe.center().x, safe.top() + safe.height() * 0.24);
    glow(
        &ui.p,
        c + vec2(0.0, 14.0),
        340.0,
        90.0,
        alpha(Palette::INK, 0.9),
    );
    title(
        &ui.p,
        c,
        Align2::CENTER_CENTER,
        &format!("The {}", where_to::name(place)),
        42.0,
        Palette::CREAM,
    );
    title(
        &ui.p,
        c + vec2(0.0, 46.0),
        Align2::CENTER_CENTER,
        "Last until dawn",
        22.0,
        Palette::AMBER,
    );
    let n = egui::pos2(c.x, safe.bottom() - 62.0);
    ui.p.circle_filled(n, 34.0, alpha(Palette::INK, 0.85));
    ui.p.circle_stroke(n, 34.0, Stroke::new(3.0_f32, Palette::LIME));
    title(
        &ui.p,
        n,
        Align2::CENTER_CENTER,
        &(left.ceil().max(1.0) as u32).to_string(),
        38.0 / text_scale(),
        Palette::CREAM,
    );
}

/// A stroke diagram for the move card: a dot where the thumb lands and an arrowed path.
pub fn gesture_icon(p: &egui::Painter, c: egui::Pos2, r: f32, path: &[egui::Vec2], col: Color32) {
    let pts: Vec<_> = path.iter().map(|v| c + *v * r).collect();
    p.line(pts.clone(), Stroke::new(r * 0.2, col));
    p.circle_filled(pts[0], r * 0.2, col);
    let end = pts[pts.len() - 1];
    let d = (end - pts[pts.len() - 2]).normalized();
    let n = vec2(-d.y, d.x);
    poly(
        p,
        vec![
            end + d * r * 0.42,
            end - d * r * 0.12 + n * r * 0.34,
            end - d * r * 0.12 - n * r * 0.34,
        ],
        col,
    );
}

fn line_path(x: f32, y: f32) -> [egui::Vec2; 2] {
    [vec2(-x, -y) * 0.8, vec2(x, y) * 0.8]
}

fn circle_path(clockwise: bool) -> Vec<egui::Vec2> {
    let s = if clockwise { 1.0 } else { -1.0 };
    (0..=22)
        .map(|i| {
            let a = -std::f32::consts::FRAC_PI_2 + s * i as f32 / 22.0 * 5.6;
            vec2(a.cos(), a.sin()) * 0.78
        })
        .collect()
}

fn move_card(ui: &Ui, r: Rect) {
    let d = std::f32::consts::FRAC_1_SQRT_2;
    let cells: [(&str, Vec<egui::Vec2>, Color32); 9] = [
        ("Rise left", line_path(-d, -d).to_vec(), Palette::BLADE),
        ("Jump", line_path(0.0, -1.0).to_vec(), Palette::LIME),
        ("Rise right", line_path(d, -d).to_vec(), Palette::BLADE),
        ("Sweep left", line_path(-1.0, 0.0).to_vec(), Palette::BLADE),
        ("Spin (circle)", circle_path(true), Palette::AMBER),
        ("Sweep right", line_path(1.0, 0.0).to_vec(), Palette::BLADE),
        ("Chop left", line_path(-d, d).to_vec(), Palette::BLADE),
        ("Roll", line_path(0.0, 1.0).to_vec(), Palette::LIME),
        ("Chop right", line_path(d, d).to_vec(), Palette::BLADE),
    ];
    let w = r.width() / 3.0;
    let h = r.height() / 3.0;
    for (i, (name, path, col)) in cells.iter().enumerate() {
        let cell = Rect::from_min_size(
            r.min + vec2((i % 3) as f32 * w, (i / 3) as f32 * h),
            vec2(w, h),
        )
        .shrink(3.0);
        ui.p.rect_filled(cell, 10.0, alpha(Palette::INK, 0.75));
        gesture_icon(
            &ui.p,
            cell.center() - vec2(0.0, 8.0),
            (cell.height() * 0.3).min(22.0),
            path,
            *col,
        );
        fitted(
            &ui.p,
            egui::pos2(cell.center().x, cell.bottom() - 10.0),
            Align2::CENTER_CENTER,
            name,
            bold(11.0),
            Palette::MUTED,
            cell.width() - 6.0,
        );
    }
}

/// `who` asked, if it was not you.
pub fn pause(ui: &mut Ui, who: Option<String>, swap: bool) -> Vec<Cmd> {
    let mut out = Vec::new();
    scrim(ui, 0.7);
    let safe = ui.safe;
    let r = ui.panel(centred(
        safe.center(),
        (safe.width() - 60.0).min(700.0),
        (safe.height() - 40.0).min(330.0),
    ));
    let left = r.left() + 118.0;
    title(
        &ui.p,
        egui::pos2(left, r.top() + 42.0),
        Align2::CENTER_CENTER,
        "Paused",
        36.0,
        Palette::CREAM,
    );
    let who = match who {
        Some(n) => format!("{n} asked for a rest."),
        None => "The horde is politely waiting.".to_string(),
    };
    paragraph(
        &ui.p,
        egui::pos2(left, r.top() + 64.0),
        204.0,
        &who,
        body(12.0),
        Palette::MUTED,
    );
    if ui.button(
        centred(egui::pos2(left, r.bottom() - 164.0), 190.0, 56.0),
        "Resume",
        Kind::Primary,
    ) {
        out.push(Cmd::Resume);
    }
    if ui.button(
        centred(egui::pos2(left, r.bottom() - 98.0), 190.0, 48.0),
        "Settings",
        Kind::Plain,
    ) {
        out.push(Cmd::Settings);
    }
    if ui.button(
        centred(egui::pos2(left, r.bottom() - 38.0), 190.0, 48.0),
        "Leave",
        Kind::Quiet,
    ) {
        out.push(Cmd::Leave);
    }
    let card = Rect::from_min_max(
        egui::pos2(r.left() + 236.0, r.top() + 40.0),
        r.max - vec2(14.0, 14.0),
    );
    let hand = if swap {
        "Draw on the left side"
    } else {
        "Draw on the right side"
    };
    text(
        &ui.p,
        egui::pos2(card.center().x, r.top() + 22.0),
        Align2::CENTER_CENTER,
        hand,
        bold(14.0),
        Palette::MUTED,
    );
    move_card(ui, card);
    out
}

pub struct Outcome<'a> {
    pub view: &'a View,
    /// The place's records before this run.
    pub previous: Best,
    /// What the run has just opened.
    pub opened: Vec<String>,
    /// What is known of how it ended.
    pub known: super::night::Known,
    /// Seconds since that is known.
    pub since: f32,
    /// The host may take somebody's place away, and the seat being asked about.
    pub can_remove: bool,
    pub asking: Option<u8>,
}

pub fn results(ui: &mut Ui, o: &Outcome) -> Vec<Cmd> {
    if o.view.config.scenario == Scenario::Night {
        return night::results(ui, o);
    }
    let mut out = Vec::new();
    // Hold on the last ridiculous impact before the numbers arrive.
    let t = ((o.since - 0.9) / 0.35).clamp(0.0, 1.0);
    if t <= 0.0 {
        return out;
    }
    ui.p.set_opacity(ease_out(t));
    scrim(ui, 0.76);
    let safe = ui.safe;
    let w = (safe.width() - 40.0).min(720.0);
    let r = ui.panel(centred(safe.center(), w, (safe.height() - 30.0).min(340.0)));
    let score = o.view.world.score;
    let passages = o.view.config.passages;
    let secs = score.seconds();
    let total = score.total(passages);
    let lx = r.left() + w * 0.25;
    text(
        &ui.p,
        egui::pos2(lx, r.top() + 30.0),
        Align2::CENTER_CENTER,
        "You stayed up",
        bold(14.0),
        Palette::MUTED,
    );
    title(
        &ui.p,
        egui::pos2(lx, r.top() + 78.0),
        Align2::CENTER_CENTER,
        &text::clock(secs),
        72.0 / text_scale(),
        Palette::CREAM,
    );
    if secs > o.previous.time {
        text(
            &ui.p,
            egui::pos2(lx, r.top() + 126.0),
            Align2::CENTER_CENTER,
            "Your longest yet",
            bold(15.0),
            Palette::LIME,
        );
    } else {
        text(
            &ui.p,
            egui::pos2(lx, r.top() + 126.0),
            Align2::CENTER_CENTER,
            &format!("Longest before: {}", text::clock(o.previous.time)),
            body(14.0),
            Palette::MUTED,
        );
    }
    let bx = Rect::from_min_max(
        egui::pos2(r.left() + w * 0.5, r.top() + 22.0),
        egui::pos2(r.right() - 24.0, r.top() + 144.0),
    );
    ui.p.rect_filled(bx, 12.0, alpha(Palette::INK, 0.8));
    let row = |y: f32, a: &str, b: String, col: Color32, big: bool| {
        let f = if big { display(26.0) } else { body(15.0) };
        text(
            &ui.p,
            egui::pos2(bx.left() + 16.0, bx.top() + y),
            Align2::LEFT_CENTER,
            a,
            f.clone(),
            col,
        );
        text(
            &ui.p,
            egui::pos2(bx.right() - 16.0, bx.top() + y),
            Align2::RIGHT_CENTER,
            &b,
            f,
            col,
        );
    };
    row(
        20.0,
        &format!("{secs} seconds × 10"),
        format!("{}", secs * 10),
        Palette::CREAM,
        false,
    );
    if passages {
        let n = score.passages;
        row(
            44.0,
            &format!("{n} crossing{} × 40", if n == 1 { "" } else { "s" }),
            format!("{}", n.saturating_mul(40)),
            Palette::CREAM,
            false,
        );
    } else {
        row(
            44.0,
            "Crossing bonus off",
            "0".into(),
            Palette::MUTED,
            false,
        );
    }
    let tryout = o.view.config.scenario == Scenario::Tryout;
    let label = if tryout { "Score" } else { "Team score" };
    row(76.0, label, total.to_string(), Palette::LIME, true);
    let prev = if total > o.previous.score {
        "A new best score".to_string()
    } else {
        format!("Best before: {}", o.previous.score)
    };
    row(103.0, &prev, String::new(), Palette::MUTED, false);

    let line = o
        .view
        .world
        .over
        .map(|e| {
            let told = if tryout {
                text::tryout_ending
            } else {
                text::ending
            };
            told(&e, o.view.me, &o.view.seats)
        })
        .unwrap_or_else(|| text::NO_BLOW.to_string());
    paragraph(
        &ui.p,
        egui::pos2(r.center().x, r.top() + 168.0),
        w - 70.0,
        &line,
        bold(18.0),
        Palette::AMBER,
    );

    night::roster(
        ui,
        o,
        r.center().x,
        r.bottom() - 108.0,
        r.width() - 30.0,
        &mut out,
    );
    if o.asking.is_some() {
        night::keep_or_remove(ui, o, egui::pos2(r.center().x, r.bottom() - 52.0), &mut out);
    } else if ui.button(
        centred(
            egui::pos2(r.center().x - 80.0, r.bottom() - 52.0),
            280.0,
            64.0,
        ),
        "Play again",
        Kind::Primary,
    ) {
        out.push(Cmd::PlayAgain);
    }
    if o.asking.is_none()
        && ui.button(
            centred(
                egui::pos2(r.center().x + 180.0, r.bottom() - 48.0),
                170.0,
                52.0,
            ),
            "Leave",
            Kind::Plain,
        )
    {
        out.push(Cmd::Leave);
    }
    ui.p.set_opacity(1.0);
    out
}

pub fn waiting(ui: &mut Ui, view: &View, left: f32) -> Vec<Cmd> {
    let mut out = Vec::new();
    scrim(ui, 0.72);
    let r = ui.panel(centred(
        ui.safe.center(),
        540.0,
        (ui.safe.height() - 16.0).min(330.0),
    ));
    let c = egui::pos2(r.center().x, r.top() + 76.0);
    ui.p.circle_stroke(c, 48.0, Stroke::new(8.0_f32, Palette::INK));
    let k = (left / 10.0).clamp(0.0, 1.0);
    let arc: Vec<_> = (0..=60)
        .map(|i| {
            let a = -std::f32::consts::FRAC_PI_2 + i as f32 / 60.0 * std::f32::consts::TAU * k;
            c + vec2(a.cos(), a.sin()) * 48.0
        })
        .collect();
    ui.p.line(arc, Stroke::new(7.0_f32, Palette::AMBER));
    title(
        &ui.p,
        c,
        Align2::CENTER_CENTER,
        &format!("{}", left.ceil() as u32),
        40.0,
        Palette::CREAM,
    );
    title(
        &ui.p,
        egui::pos2(r.center().x, r.top() + 156.0),
        Align2::CENTER_CENTER,
        "Waiting for your partner",
        26.0,
        Palette::CREAM,
    );
    let name = view
        .seats
        .iter()
        .enumerate()
        .find(|(i, s)| *i != view.me as usize && !s.connected)
        .map(|(_, s)| s.guest.name.clone());
    let night = "The night is frozen until";
    let line = match name {
        Some(n) => format!("{n}'s phone has gone quiet. {night} they are back."),
        None => format!("The other phone has gone quiet. {night} it is back."),
    };
    paragraph(
        &ui.p,
        egui::pos2(r.center().x, r.top() + 182.0),
        500.0,
        &line,
        body(14.0),
        Palette::MUTED,
    );
    if ui.button(
        centred(egui::pos2(r.center().x, r.bottom() - 36.0), 180.0, 48.0),
        "Leave",
        Kind::Quiet,
    ) {
        out.push(Cmd::Leave);
    }
    out
}

/// `first` is what to do besides leaving, if there is anything.
fn notice(
    ui: &mut Ui,
    heading: &str,
    line: &str,
    extra: Option<&str>,
    first: Option<(&str, Cmd)>,
    leave: &str,
) -> Vec<Cmd> {
    let mut out = Vec::new();
    scrim(ui, 0.82);
    let r = ui.panel(centred(ui.safe.center(), 540.0, 290.0));
    title(
        &ui.p,
        egui::pos2(r.center().x, r.top() + 46.0),
        Align2::CENTER_CENTER,
        heading,
        30.0,
        Palette::CREAM,
    );
    let h = paragraph(
        &ui.p,
        egui::pos2(r.center().x, r.top() + 76.0),
        490.0,
        line,
        body(15.0),
        Palette::MUTED,
    );
    if let Some(e) = extra {
        title(
            &ui.p,
            egui::pos2(r.center().x, (r.top() + 100.0 + h).max(r.top() + 156.0)),
            Align2::CENTER_CENTER,
            e,
            24.0,
            Palette::AMBER,
        );
    }
    let y = r.bottom() - 46.0;
    let (x, width, kind) = match first {
        Some((label, cmd)) => {
            let at = egui::pos2(r.center().x - 95.0, y);
            if ui.button(centred(at, 290.0, 54.0), label, Kind::Primary) {
                out.push(cmd);
            }
            (r.center().x + 155.0, 170.0, Kind::Plain)
        }
        None => (r.center().x, 240.0, Kind::Primary),
    };
    if ui.button(centred(egui::pos2(x, y), width, 54.0), leave, kind) {
        out.push(Cmd::Leave);
    }
    out
}

pub fn interrupted(ui: &mut Ui, view: &View) -> Vec<Cmd> {
    let s = view.world.score;
    let kept = format!(
        "{}  ·  {} points",
        text::clock(s.seconds()),
        s.total(view.config.passages)
    );
    let why = if view.partner_left && view.seats.len() > 2 {
        "Everybody else has left."
    } else if view.partner_left {
        "Your partner has left."
    } else {
        "Your partner did not come back in time."
    };
    let line = format!("{why} It does not count for your records. The score when it stopped:");
    // The room outlives the run: whoever dropped out finds the way back there.
    let first = Some(("Back to the room", Cmd::PlayAgain));
    notice(ui, "Game stopped early", &line, Some(&kept), first, "Leave")
}

pub fn closed(ui: &mut Ui, why: Closed, room_max: u8) -> Vec<Cmd> {
    let full = format!("That room already has {room_max} samurai.");
    let line = match why {
        Closed::HostLeft => "The host has left, so the room is closed.",
        Closed::RoomFull => &full,
        Closed::WrongVersion => {
            concat!(
                "The host has another version of the game. Everybody needs the same one; this phone has ",
                env!("CARGO_PKG_VERSION"),
                "."
            )
        }
        Closed::Unreachable => {
            "The room could not be reached. Move closer and check the connection."
        }
        Closed::Left => "You left the room.",
        Closed::Removed => "The host has closed your place in this room.",
    };
    let heading = match why {
        Closed::RoomFull => "Room full",
        Closed::Removed => "Removed",
        Closed::WrongVersion => "Another version",
        _ => "Room closed",
    };
    let mut out = notice(ui, heading, line, None, None, "Back");
    // Somebody removed goes to the other rooms, not to the front page.
    if why == Closed::Removed && !out.is_empty() {
        out = vec![Cmd::Rooms];
    }
    out
}

/// How long a knock goes unanswered before we say so.
const PATIENCE: f64 = 3.0;
pub const IN_A_GAME: [&str; 2] = [
    "They are in the middle of a game.",
    "You get in at the next break.",
];
/// No answer yet, and what to look at.
pub fn no_answer(carrier: Carrier) -> [&'static str; 2] {
    let hint = match carrier {
        Carrier::Wifi => "Are both phones on the same Wi-Fi?",
        Carrier::Bluetooth => "Keep both phones close together.",
    };
    ["No answer yet.", hint]
}

/// Waiting to be let in. `waited` is how long so far; `been_in` says this phone was in the room already and
/// has only lost it; `playing` that the host has answered: they are in the middle of a game.
pub fn connecting(
    ui: &mut Ui,
    carrier: Carrier,
    waited: f64,
    been_in: bool,
    playing: bool,
) -> Vec<Cmd> {
    let mut out = Vec::new();
    scrim(ui, 0.82);
    let c = ui.safe.center();
    let long = waited >= PATIENCE || playing;
    let grow = text_scale();
    // Three lanterns swaying: something calm to watch for what may be minutes.
    for k in 0..3 {
        let phase = ui.time * 1.3 - k as f64 * 0.9;
        let sway = phase.sin() as f32;
        let at = c + vec2(
            (k as f32 - 1.0) * 56.0 + sway * 5.0,
            -84.0 + sway.abs() * 3.0,
        );
        ui.p.line_segment(
            [
                c + vec2((k as f32 - 1.0) * 56.0, -122.0),
                at - vec2(0.0, 15.0),
            ],
            Stroke::new(1.5_f32, Palette::LINE),
        );
        night::lantern(&ui.p, at, 17.0, true);
    }
    let line = |y: f32, s: &str, size: f32, colour| {
        fitted(
            &ui.p,
            c + vec2(0.0, y),
            Align2::CENTER_CENTER,
            s,
            display(size),
            colour,
            ui.safe.width() - 40.0,
        );
    };
    if long && (playing || !been_in) {
        let said = if playing {
            IN_A_GAME
        } else {
            no_answer(carrier)
        };
        line(-20.0, said[0], 24.0, Palette::CREAM);
        line(-20.0 + 30.0 * grow, said[1], 24.0, Palette::LIME);
    } else {
        line(-6.0, "Knocking on the door…", 26.0, Palette::CREAM);
    }
    let (label, size) = if long {
        ("Stop waiting", vec2(300.0, 64.0))
    } else {
        ("Cancel", vec2(180.0, 48.0))
    };
    let button = Rect::from_center_size(c + vec2(0.0, 100.0), size);
    if ui.button(button, label, Kind::Plain) {
        out.push(Cmd::Rooms);
    }
    out
}

pub fn settings(
    ui: &mut Ui,
    save: &mut Save,
    scroll: &mut Scroll,
    version: &str,
    vibrator: bool,
    tryout: bool,
) -> Vec<Cmd> {
    let mut out = Vec::new();
    scrim(ui, 0.86);
    heading(ui, "Settings");
    if ui.back() {
        out.push(Cmd::Back);
    }
    let safe = ui.safe;
    let area = Rect::from_min_max(
        egui::pos2(safe.center().x - 296.0, safe.top() + 68.0),
        egui::pos2(safe.center().x + 296.0, safe.bottom() - 6.0),
    )
    .intersect(safe.shrink2(vec2(8.0, 0.0)));
    let offset = scroll.follow(ui, area);
    let outside = ui.p.clone();
    ui.p = outside.with_clip_rect(area);
    ui.clip = Some(area);
    let w = area.width() - 16.0;
    let x = area.left() + 4.0;
    let rh = 52.0;
    let mut y = area.top() - offset;
    let s = &mut save.settings;
    let mut changed = false;

    // One row: its name on the left, its control on the right.
    let row = |ui: &Ui, y: &mut f32, name: &str, taken: f32| -> Rect {
        let r = Rect::from_min_size(egui::pos2(x, *y), vec2(w, rh - 4.0));
        ui.p.rect_filled(r, 12.0, alpha(Palette::PANEL, 0.92));
        let inner = r.shrink2(vec2(14.0, 0.0));
        fitted(
            &ui.p,
            inner.left_center(),
            Align2::LEFT_CENTER,
            name,
            bold(15.0),
            Palette::CREAM,
            inner.width() - taken - 10.0,
        );
        *y += rh;
        inner
    };
    let control = |r: Rect, width: f32| {
        Rect::from_min_max(
            egui::pos2(r.right() - width, r.top() + 4.0),
            egui::pos2(r.right(), r.bottom() - 4.0),
        )
    };
    let toggle = |ui: &mut Ui, y: &mut f32, name: &str, v: &mut bool, changed: &mut bool| {
        let r = row(ui, y, name, 60.0);
        if ui.toggle(r, name, *v) {
            *v = !*v;
            *changed = true;
        }
    };
    let section = |ui: &Ui, y: &mut f32, name: &str| {
        let r = text(
            &ui.p,
            egui::pos2(x + 14.0, *y + 4.0),
            Align2::LEFT_TOP,
            name,
            bold(13.0),
            Palette::LIME,
        );
        *y = r.bottom() + 6.0;
    };

    section(ui, &mut y, "Seeing and hearing");
    let r = row(ui, &mut y, "Text size", 210.0);
    if let Some(i) = ui.segmented(
        control(r, 210.0),
        "text",
        &["100 %", "115 %", "130 %"],
        s.text_size as usize,
    ) {
        s.text_size = i as u8;
        changed = true;
    }
    toggle(
        ui,
        &mut y,
        "Captions for sounds",
        &mut s.captions,
        &mut changed,
    );
    let r = row(ui, &mut y, "Warning colours", 300.0);
    if let Some(i) = ui.segmented(
        control(r, 300.0),
        "marks",
        &["Standard", "Blue and orange"],
        s.blue_orange as usize,
    ) {
        s.blue_orange = i == 1;
        changed = true;
    }
    toggle(
        ui,
        &mut y,
        "Calmer camera",
        &mut s.reduced_motion,
        &mut changed,
    );
    toggle(
        ui,
        &mut y,
        "Less screen shake",
        &mut s.reduced_shake,
        &mut changed,
    );

    section(ui, &mut y, "Thumbs");
    toggle(ui, &mut y, "Swap hands", &mut s.swap_hands, &mut changed);
    let r = row(ui, &mut y, "Stick size", 230.0);
    let chosen = STICK_MM
        .iter()
        .enumerate()
        .min_by(|a, b| {
            (a.1 - s.stick_mm)
                .abs()
                .total_cmp(&(b.1 - s.stick_mm).abs())
        })
        .map(|c| c.0)
        .unwrap_or(1);
    if let Some(i) = ui.segmented(
        control(r, 230.0),
        "stick",
        &["Small", "Medium", "Large"],
        chosen,
    ) {
        s.stick_mm = STICK_MM[i];
        changed = true;
    }
    toggle(ui, &mut y, "Aiming help", &mut s.aim_help, &mut changed);
    if vibrator {
        toggle(ui, &mut y, "Vibration", &mut s.vibration, &mut changed);
    } else {
        let r = row(ui, &mut y, "Vibration", 150.0);
        fitted(
            &ui.p,
            r.right_center(),
            Align2::RIGHT_CENTER,
            "Not on this device",
            body(12.0),
            Palette::MUTED,
            150.0,
        );
    }

    section(ui, &mut y, "Sound");
    for (name, v) in [
        ("Music", &mut s.music),
        ("Effects", &mut s.effects),
        ("Background noise", &mut s.background),
    ] {
        let r = row(ui, &mut y, name, 240.0);
        if let Some(n) = ui.slider(control(r, 240.0).expand2(vec2(0.0, 4.0)), *v) {
            if n != *v {
                *v = n;
                changed = true;
            }
        }
    }

    section(ui, &mut y, "Game");
    let r = row(ui, &mut y, "Graphics", 210.0);
    let g = match s.graphics {
        Graphics::Auto => 0,
        Graphics::Low => 1,
        Graphics::High => 2,
    };
    if let Some(i) = ui.segmented(control(r, 210.0), "graphics", &["Auto", "Low", "High"], g) {
        s.graphics = [Graphics::Auto, Graphics::Low, Graphics::High][i];
        changed = true;
    }
    toggle(ui, &mut y, "Crossing bonus", &mut s.passages, &mut changed);
    // The Try-out's horde comes the same way to everybody.
    if !tryout {
        toggle(
            ui,
            &mut y,
            "Horde matches your skill",
            &mut s.adaptive,
            &mut changed,
        );
    }

    scroll.most = (y + offset - area.bottom()).max(0.0);
    ui.p = outside;
    ui.clip = None;
    scroll.bar(ui, area);

    // The version label: hold it to show the frame counter.
    let vr = Rect::from_min_size(
        egui::pos2(safe.right() - 194.0, safe.top() + 12.0),
        vec2(180.0, 48.0),
    );
    let shown = if s.show_fps {
        format!("{version} · counter on")
    } else {
        version.to_string()
    };
    fitted(
        &ui.p,
        vr.center(),
        Align2::CENTER_CENTER,
        &shown,
        body(11.0),
        Palette::MUTED,
        vr.width(),
    );
    if ui.long_press(vr, 0.6) {
        s.show_fps = !s.show_fps;
        changed = true;
    }
    if changed {
        out.push(Cmd::Changed);
    }
    out
}
