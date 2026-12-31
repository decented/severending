//! The results of a night: lanterns if the bell rang, how close it was if not.

use super::hud::night_left;
use super::menus::{scrim, Cmd, Outcome};
use super::room::short_name;
use super::*;
use crate::text;
use egui::{vec2, Align2, Color32, Pos2, Rect, Stroke};
use sev_net::View;
use sev_sim::{lanterns, tune, End, Scenario, TICK_HZ};
use std::cmp::Ordering;

/// How long the ending plays before the results come up: the sun is up by then, and the last of them ash.
pub const BELL_HOLD: f32 = 3.2;
pub const FELL_HOLD: f32 = 0.9;
/// Whoever has yet to hear how a night they lasted ended waits for so long. Then the results come up with what there is.
pub const WAIT_MOST: f32 = 5.0;
/// In so long the results fade in.
pub const FADE: f32 = 0.3;
/// Between one lantern lighting and the next.
pub const LANTERN_GAP: f32 = 0.35;

/// Without the end itself nobody knows of rescues, and so of the lanterns.
pub const NOT_ALL_HEARD: &str =
    "Your phone did not hear everything about the end, so no lantern is lit.";
/// Over the picture while that may still come.
pub const IT_IS_OVER: &str = "The night is over";

/// What this phone knows of how a run ended. To be asked with the results only: the score is then the host's last word on it, before that it is a guess.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Known {
    Bell,
    #[default]
    Fell,
    /// Nobody has said how it ended, but it was as long as a night is, so it was lasted.
    Lasted,
    /// Nobody has said, and there is no night of that length.
    Nothing,
}

impl Known {
    /// An end that was told counts before anything else. Without one the length tells: in the tick in which the last of them falls the clock stands still,
    /// so a night that is lost is always short of its full length, and at that the bell rings.
    pub fn of(view: &View) -> Known {
        let full = (tune::NIGHT_LENGTH * TICK_HZ as f32) as u32;
        match view.world.over {
            Some(End::Bell) => Known::Bell,
            Some(End::Fell(_)) => Known::Fell,
            None if view.config.scenario != Scenario::Night => Known::Fell,
            None => match view.world.score.ticks.cmp(&full) {
                Ordering::Less => Known::Fell,
                Ordering::Equal => Known::Lasted,
                Ordering::Greater => Known::Nothing,
            },
        }
    }

    /// Whether the end may still be heard of.
    pub fn is_open(self) -> bool {
        matches!(self, Known::Lasted | Known::Nothing)
    }

    /// How long after it is known the results come up.
    pub fn hold(self) -> f32 {
        match self {
            Known::Bell => BELL_HOLD,
            Known::Fell => FELL_HOLD,
            Known::Lasted | Known::Nothing => WAIT_MOST,
        }
    }
}

/// When lantern `i` has its turn, in seconds since it is known that the bell rang.
pub fn lantern_at(i: usize) -> f32 {
    BELL_HOLD + 0.2 + i as f32 * LANTERN_GAP
}

/// Who was there, for up to four, and who wants another go.
pub fn roster(ui: &mut Ui, o: &Outcome, cx: f32, y: f32, width: f32, out: &mut Vec<Cmd>) {
    let seats = &o.view.seats;
    if seats.len() < 2 {
        return;
    }
    // The question takes the names' place, so that it covers nothing of the results.
    if let Some(s) = o.asking.and_then(|i| seats.get(i as usize)) {
        fitted(
            &ui.p,
            egui::pos2(cx, y),
            Align2::CENTER_CENTER,
            &format!("Remove {}?", short_name(&s.guest.name)),
            display(20.0),
            Palette::AMBER,
            width,
        );
        return;
    }
    let each = (width / seats.len() as f32).min(170.0);
    let left = cx - each * seats.len() as f32 * 0.5;
    for (i, seat) in seats.iter().enumerate() {
        let x = left + i as f32 * each;
        if o.can_remove && i != o.view.me as usize && !seat.gone {
            let hit = Rect::from_min_max(
                egui::pos2(x + 1.0, y - 28.0),
                egui::pos2(x + each - 3.0, y + 20.0),
            );
            let (click, a) = ui.touch(id_of(&format!("remove{i}")), hit);
            ui.p.rect_filled(
                hit.shrink2(vec2(0.0, 6.0)),
                12.0,
                alpha(Palette::PANEL_HI, 0.6 + 0.4 * a),
            );
            if click {
                out.push(Cmd::AskRemove(i as u8));
            }
        }
        crest::seat_badge(&ui.p, egui::pos2(x + 16.0, y), 13.0, i, seat_colour(i));
        let me = i == o.view.me as usize;
        let left = !me && (seat.gone || !seat.connected);
        let again = !me && !left && seat.ready;
        // Marked on the sign as well as in words and colour.
        let c = egui::pos2(x + 16.0, y);
        if left {
            ui.p.line_segment(
                [c + vec2(-12.0, 12.0), c + vec2(12.0, -12.0)],
                Stroke::new(3.0_f32, Palette::MUTED),
            );
        }
        if again {
            let at = c + vec2(9.0, 9.0);
            ui.p.circle_filled(at, 7.0, Palette::LIME);
            ui.p.line(
                vec![
                    at + vec2(-3.5, 0.0),
                    at + vec2(-1.0, 2.5),
                    at + vec2(3.5, -2.5),
                ],
                Stroke::new(2.0_f32, Palette::INK),
            );
        }
        // A seat taken since the run began has no samurai in it.
        let new = !me && !left && !again && i >= o.view.world.players.len();
        let colour = if left {
            Palette::MUTED
        } else if again {
            Palette::LIME
        } else {
            Palette::CREAM
        };
        let name = if me {
            "You".to_string()
        } else {
            seat.guest.name.clone()
        };
        let state = if left {
            "has left"
        } else if again {
            "again!"
        } else if new {
            "has joined"
        } else {
            ""
        };
        let font = bold(13.0);
        let room = each - 37.0;
        let name = if width_of(&ui.p, &name, &font) <= room {
            name
        } else {
            short_name(&name).to_string()
        };
        let widest = if width_of(&ui.p, &name, &font) > width_of(&ui.p, state, &font) {
            &name
        } else {
            state
        };
        let font = fit(&ui.p, widest, font, room);
        let word = if state.is_empty() {
            name
        } else {
            format!("{name}\n{state}")
        };
        text(
            &ui.p,
            egui::pos2(x + 34.0, y),
            Align2::LEFT_CENTER,
            &word,
            font,
            colour,
        );
    }
}

/// Keep or Remove, where Play again and Leave were.
pub fn keep_or_remove(ui: &mut Ui, o: &Outcome, at: Pos2, out: &mut Vec<Cmd>) {
    let Some(seat) = o.asking else {
        return;
    };
    let keep = Rect::from_center_size(at - vec2(110.0, 0.0), vec2(200.0, 52.0));
    if ui.button(keep, "Keep", Kind::Primary) {
        out.push(Cmd::Keep);
    }
    let remove = Rect::from_center_size(at + vec2(110.0, 0.0), vec2(200.0, 52.0));
    if ui.button(remove, "Remove", Kind::Plain) {
        out.push(Cmd::Remove(seat));
    }
}

/// Play again and Leave, the first far the bigger.
fn buttons(ui: &mut Ui, r: Rect, out: &mut Vec<Cmd>) {
    let play = Rect::from_center_size(
        egui::pos2(r.center().x - 90.0, r.bottom() - 40.0),
        vec2(320.0, 60.0),
    );
    if ui.button(play, "Play again", Kind::Primary) {
        out.push(Cmd::PlayAgain);
    }
    leave(ui, r, out);
}

fn leave(ui: &mut Ui, r: Rect, out: &mut Vec<Cmd>) {
    let leave = Rect::from_center_size(
        egui::pos2(r.center().x + 180.0, r.bottom() - 37.0),
        vec2(160.0, 52.0),
    );
    if ui.button(leave, "Leave", Kind::Plain) {
        out.push(Cmd::Leave);
    }
}

/// A paper lantern of half-height `h`. Unlit ones are only an outline.
pub fn lantern(p: &egui::Painter, c: Pos2, h: f32, lit: bool) {
    let w = h * 0.78;
    let body: Vec<Pos2> = (0..32)
        .map(|i| {
            let a = i as f32 / 32.0 * std::f32::consts::TAU;
            c + vec2(a.cos() * w, a.sin() * h * 0.82)
        })
        .collect();
    let edge = if lit { Palette::AMBER } else { Palette::MUTED };
    if lit {
        glow(p, c, h * 2.1, h * 2.1, alpha(Palette::AMBER, 0.45));
        poly(p, body.clone(), Color32::from_rgb(0xff, 0x8a, 0x3a));
        glow(p, c, w * 0.85, h * 0.7, Color32::from_rgb(0xff, 0xf0, 0xb0));
    }
    p.add(egui::Shape::closed_line(body, Stroke::new(h * 0.07, edge)));
    for k in [-0.42, 0.0, 0.42] {
        let y = c.y + k * h;
        let half = w * (1.0 - (k / 0.82) * (k / 0.82)).sqrt();
        p.line_segment(
            [egui::pos2(c.x - half, y), egui::pos2(c.x + half, y)],
            Stroke::new(h * 0.035, alpha(edge, 0.55)),
        );
    }
    let cap = if lit { Palette::INK } else { Palette::MUTED };
    for side in [-1.0, 1.0] {
        p.rect_filled(
            Rect::from_center_size(c + vec2(0.0, side * h * 0.86), vec2(w * 0.95, h * 0.16)),
            3.0,
            cap,
        );
    }
    p.line_segment(
        [c + vec2(0.0, h * 0.94), c + vec2(0.0, h * 1.18)],
        Stroke::new(h * 0.08, edge),
    );
}

pub fn results(ui: &mut Ui, o: &Outcome) -> Vec<Cmd> {
    let mut out = Vec::new();
    let end = o.view.world.over;
    let wait = o.known.hold();
    let safe = ui.safe;
    let r = Rect::from_center_size(
        safe.center(),
        vec2(
            (safe.width() - 40.0).min(720.0),
            (safe.height() - 16.0).min(360.0),
        ),
    );
    if o.since < wait {
        // Nothing is claimed that is not known, and nobody has to stay for it. Both are where they will be on the results.
        if o.known.is_open() && o.since >= FELL_HOLD {
            let at = egui::pos2(r.center().x, r.top() + 10.0);
            title(
                &ui.p,
                at,
                Align2::CENTER_TOP,
                IT_IS_OVER,
                30.0,
                Palette::CREAM,
            );
            leave(ui, r, &mut out);
        }
        return out;
    }
    ui.p.set_opacity(ease_out((o.since - wait) / FADE));
    scrim(ui, 0.8);
    let r = ui.panel(r);
    let cx = r.center().x;
    let score = o.view.world.score.total(o.view.config.passages);
    let best = if score > o.previous.night {
        "Your best night yet".to_string()
    } else {
        format!("Best night before: {}", o.previous.night)
    };
    // The lines stack by their own heights, so larger text never runs into the next one.
    let heading = |ui: &Ui, y: &mut f32, s: &str, size: f32, col| {
        let at = egui::pos2(cx, *y);
        *y = title(&ui.p, at, Align2::CENTER_TOP, s, size, col).bottom();
    };
    let line = |ui: &Ui, y: &mut f32, s: &str, font, col| {
        let at = egui::pos2(cx, *y);
        *y = fitted(
            &ui.p,
            at,
            Align2::CENTER_TOP,
            s,
            font,
            col,
            r.width() - 30.0,
        )
        .bottom();
    };
    let mut y = r.top() + 10.0;
    if o.known == Known::Bell {
        heading(ui, &mut y, "You lasted the night", 30.0, Palette::CREAM);
        let bits = lanterns(&o.view.world, &o.view.config);
        let clean = if o.view.world.players.len() > 1 {
            "No rescue needed"
        } else {
            "Two diamonds left"
        };
        let words = [
            "Lasted the night".to_string(),
            clean.to_string(),
            format!("Team score {}", tune::night(o.view.config.place).score),
        ];
        let centre = y + 34.0;
        for (i, what) in words.iter().enumerate() {
            let c = egui::pos2(cx + (i as f32 - 1.0) * 180.0, centre);
            let lit = bits & (1 << i) != 0 && o.since >= lantern_at(i);
            // A little jump as it catches.
            let pop = if lit {
                1.0 + 0.3 * (1.0 - ease_out((o.since - lantern_at(i)) / 0.25))
            } else {
                1.0
            };
            lantern(&ui.p, c, 27.0 * pop, lit);
            fitted(
                &ui.p,
                c + vec2(0.0, 34.0),
                Align2::CENTER_TOP,
                what,
                bold(14.0),
                if lit { Palette::CREAM } else { Palette::MUTED },
                174.0,
            );
        }
        y = centre + 36.0 + bold(14.0).size * 1.35;
        heading(ui, &mut y, &format!("{score} points"), 26.0, Palette::LIME);
        line(ui, &mut y, &best, body(12.0), Palette::MUTED);
    } else if o.known.is_open() {
        let what = if o.known == Known::Lasted {
            "You lasted the night"
        } else {
            IT_IS_OVER
        };
        heading(ui, &mut y, what, 30.0, Palette::CREAM);
        y += 22.0;
        y += paragraph(
            &ui.p,
            egui::pos2(cx, y),
            r.width() - 70.0,
            NOT_ALL_HEARD,
            bold(16.0),
            Palette::AMBER,
        ) + 14.0;
        heading(ui, &mut y, &format!("{score} points"), 26.0, Palette::LIME);
        line(ui, &mut y, &best, body(12.0), Palette::MUTED);
    } else {
        // Fewer lines than a night lasted, so they start lower.
        y += 22.0;
        let left = night_left(o.view.world.score.ticks);
        if left <= 60 {
            line(
                ui,
                &mut y,
                "So close to morning",
                bold(14.0),
                Palette::MUTED,
            );
        }
        y += 6.0;
        heading(
            ui,
            &mut y,
            &format!("{} from dawn", text::clock(left)),
            42.0,
            Palette::CREAM,
        );
        let why = end
            .map(|e| text::ending(&e, o.view.me, &o.view.seats))
            .unwrap_or_else(|| text::NO_BLOW.to_string());
        y += 4.0;
        y += paragraph(
            &ui.p,
            egui::pos2(cx, y),
            r.width() - 70.0,
            &why,
            bold(16.0),
            Palette::AMBER,
        ) + 4.0;
        heading(ui, &mut y, &format!("{score} points"), 26.0, Palette::LIME);
        line(ui, &mut y, &best, body(12.0), Palette::MUTED);
    }
    if !o.opened.is_empty() {
        line(
            ui,
            &mut y,
            &o.opened.join(" · "),
            bold(14.0),
            Palette::AMBER,
        );
    }
    roster(ui, o, cx, r.bottom() - 90.0, r.width() - 30.0, &mut out);
    if o.asking.is_some() {
        keep_or_remove(ui, o, egui::pos2(cx, r.bottom() - 38.0), &mut out);
    } else {
        buttons(ui, r, &mut out);
    }
    ui.p.set_opacity(1.0);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_bell_is_given_time_and_a_loss_is_not_dwelt_on() {
        assert_eq!(Known::Bell.hold(), 3.2);
        assert!(Known::Fell.hold() < 2.0);
        assert!((lantern_at(2) - lantern_at(1) - 0.35).abs() < 1e-6);
        assert!(lantern_at(0) >= BELL_HOLD);
    }

    /// One tick decides, and only while nobody has said how it ended.
    #[test]
    fn what_was_told_counts_before_the_length_and_the_length_to_the_tick() {
        let full = (tune::NIGHT_LENGTH * TICK_HZ as f32) as u32;
        let mut view = crate::demo::view("night-lost").expect("a posed view");
        let fell = view.world.over;
        assert!(matches!(fell, Some(End::Fell(_))));
        view.config.scenario = Scenario::Night;
        let mut known = |ticks, over| {
            (view.world.score.ticks, view.world.over) = (ticks, over);
            Known::of(&view)
        };
        for ticks in [0, full - 1, full, full + 1] {
            assert_eq!(known(ticks, Some(End::Bell)), Known::Bell, "{ticks}");
            assert_eq!(known(ticks, fell), Known::Fell, "{ticks}");
        }
        assert_eq!(known(0, None), Known::Fell);
        assert_eq!(known(full - 1, None), Known::Fell);
        assert_eq!(known(full, None), Known::Lasted);
        assert_eq!(known(full + 1, None), Known::Nothing);
        // There is no such length in Endless.
        view.config.scenario = Scenario::Run;
        (view.world.score.ticks, view.world.over) = (full, None);
        assert_eq!(Known::of(&view), Known::Fell);
    }
}
