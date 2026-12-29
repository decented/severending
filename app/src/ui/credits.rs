//! Who made it and what it is made of. Scrolls under the thumb.

use super::menus::{scrim, Cmd};
use super::*;
use egui::{vec2, Align2, Rect};
use std::sync::Arc;

const LICENCE: &str = include_str!("../../assets/fonts/exo2/OFL.txt");

/// The recordings used, one line each.
fn recordings() -> Vec<String> {
    // The file's own two heading lines are already said on this screen.
    sev_audio::CREDITS
        .lines()
        .filter(|l| !l.is_empty() && !l.starts_with("Music and sound") && !l.ends_with(':'))
        .map(str::to_string)
        .collect()
}

enum Line {
    Head(&'static str, f32),
    Text(String),
    Small(String),
}

fn lines() -> Vec<Line> {
    use Line::*;
    let mut v = vec![
        Head("Severending", 36.0),
        Text("Built by Decented".into()),
        Text("Built on ForgeSworn".into()),
        Text("Music and sound by Decented, CC BY 4.0".into()),
        Head("Recordings (CC0)", 22.0),
    ];
    v.extend(recordings().into_iter().map(Small));
    v.extend([
        Head("Fonts", 22.0),
        Text("Lilita One, © 2011 Juan Montoreano".into()),
        Text("Exo 2, © 2013 The Exo 2 Project Authors".into()),
        Text("Both under the SIL Open Font Licence 1.1".into()),
    ]);
    // The licence asks to travel with the fonts.
    if let Some(body) = LICENCE.find("PREAMBLE").map(|i| &LICENCE[i..]) {
        v.extend(
            body.split("\n\n")
                .map(|p| Small(p.replace('\n', " ").replace("-----", ""))),
        );
    }
    v
}

/// Every library's licence text, written by `tools/notices.sh` from what is in the Android build.
pub const LICENCES: &str = include_str!("../../assets/licences.txt");

/// The licence texts, one line of the file at a time, however many there are. Only what shows is drawn.
pub fn licences(ui: &mut Ui, scroll: &mut Scroll) -> Vec<Cmd> {
    let mut out = Vec::new();
    scrim(ui, 0.94);
    let safe = ui.safe;
    let area = Rect::from_min_max(
        egui::pos2(safe.left() + 84.0, safe.top() + 10.0),
        egui::pos2(safe.right() - 84.0, safe.bottom() - 6.0),
    );
    let offset = scroll.follow(ui, area);
    ui.p.rect_filled(
        area.expand2(vec2(14.0, 2.0)),
        14.0,
        alpha(Palette::INK, 0.9),
    );
    let p = ui.p.with_clip_rect(area);
    let width = area.width() - 20.0;
    let font = body(12.0);
    let key = egui::Id::new(("licences", width as u32, font.size.to_bits()));
    // Where each line starts, worked out once for each width and text size.
    let tops = ui.p.ctx().data_mut(|d| d.get_temp::<Arc<Vec<f32>>>(key));
    let tops = tops.unwrap_or_else(|| {
        let mut y = 0.0;
        let mut tops = Vec::new();
        for line in LICENCES.lines() {
            tops.push(y);
            y += if line.is_empty() {
                font.size * 0.6
            } else {
                p.layout(line.to_string(), font.clone(), Palette::MUTED, width)
                    .size()
                    .y
            };
        }
        tops.push(y);
        let tops = Arc::new(tops);
        ui.p.ctx().data_mut(|d| d.insert_temp(key, tops.clone()));
        tops
    });
    scroll.most = (tops.last().copied().unwrap_or(0.0) - area.height() + 16.0).max(0.0);
    let first = tops.partition_point(|&t| t <= offset).saturating_sub(1);
    for (line, &top) in LICENCES.lines().zip(tops.iter()).skip(first) {
        let y = area.top() + 8.0 + top - offset;
        if y > area.bottom() {
            break;
        }
        let galley = p.layout(line.to_string(), font.clone(), Palette::MUTED, width);
        p.galley(egui::pos2(area.left(), y), galley, Palette::MUTED);
    }
    scroll.bar(ui, area);
    if ui.back() {
        out.push(Cmd::Back);
    }
    out
}

pub fn credits(ui: &mut Ui, scroll: &mut Scroll) -> Vec<Cmd> {
    let mut out = Vec::new();
    scrim(ui, 0.9);
    let safe = ui.safe;
    let area = Rect::from_min_max(
        egui::pos2(safe.left() + 126.0, safe.top() + 10.0),
        egui::pos2(safe.right() - 126.0, safe.bottom() - 6.0),
    );
    let offset = scroll.follow(ui, area);
    let p = ui.p.with_clip_rect(area);
    let cx = safe.center().x;
    let width = area.width().min(600.0);
    let mut y = area.top() + 8.0 - offset;
    for line in lines() {
        let (s, font, colour, gap) = match line {
            Line::Head(s, size) => (s.to_string(), display(size), Palette::CREAM, 14.0),
            Line::Text(s) => (s, bold(16.0), Palette::CREAM, 4.0),
            Line::Small(s) => (s, body(12.0), Palette::MUTED, 4.0),
        };
        if gap > 10.0 {
            y += gap;
        }
        let h = paragraph(&p, egui::pos2(cx, y), width, &s, font, colour);
        y += h + gap.min(6.0);
    }
    scroll.most = (y + offset - area.bottom() + 16.0).max(0.0);
    scroll.bar(ui, area);
    text(
        &ui.p,
        egui::pos2(safe.left() + 42.0, safe.top() + 74.0),
        Align2::CENTER_CENTER,
        "Credits",
        bold(13.0),
        Palette::MUTED,
    );
    if ui.back() {
        out.push(Cmd::Back);
    }
    let licences = Rect::from_min_size(
        egui::pos2(safe.right() - 122.0, safe.bottom() - 60.0),
        vec2(108.0, 48.0),
    );
    if ui.button(licences, "Licences", Kind::Quiet) {
        out.push(Cmd::Licences);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::{recordings, LICENCES};

    #[test]
    fn the_licences_are_in_the_app() {
        assert!(LICENCES.len() > 20_000);
        for name in [
            "egui", "wgpu", "winit", "oboe", "libc++", "Lilita", "Ubuntu",
        ] {
            assert!(LICENCES.contains(name), "{name}");
        }
        assert!(LICENCES.contains("Apache License") && LICENCES.contains("SIL OPEN FONT"));
        // Its own, and that of its music and sound.
        assert!(LICENCES.contains("Severending: MIT") && LICENCES.contains("(c) 2026 decented"));
        assert!(LICENCES.contains("Attribution 4.0 International"));
    }

    #[test]
    fn every_recording_is_listed_without_the_headings() {
        let list = recordings();
        assert!(list.len() > 10, "{list:?}");
        assert!(list.iter().all(|l| l.contains(" by ")), "{list:?}");
    }
}
