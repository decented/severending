//! The run's overlay. Kept to the top strip and to things in the world, so the thumbs have the lower screen.

use super::captions::Captions;
use super::menus::gesture_icon;
use super::tip::Tips;
use super::*;
use crate::gesture::{Touches, INSTANT_MM};
use crate::text;
use egui::{vec2, Align2, Color32, Pos2, Rect, Stroke};
use glam::Vec3;
use sev_net::{Carrier, View};
use sev_render::Camera;
use sev_sim::arena::Axis;
use sev_sim::{tune, Action, Arena, Samurai, Scenario, Shape, Stance, TICK_HZ};

/// What the HUD remembers between frames.
#[derive(Default)]
pub struct HudState {
    /// Finished strokes, fading: points in millimetres and age in seconds.
    pub trails: Vec<(Vec<glam::Vec2>, f32)>,
    live: Vec<glam::Vec2>,
    pub snags: u32,
    /// Seconds left of the "jump over it" sketch.
    pub hint: f32,
    /// Seconds since balance was last lost, per player.
    pub hurt: [f32; 4],
    pub ping: [f32; 4],
    /// A short banner and its age.
    pub banner: Option<(String, f32)>,
    /// The line at the start of an act: which, whether it gave you balance back, and its age.
    pub act: Option<(u8, bool, f32)>,
    /// Seconds since your own balance was last short of full.
    pub short: f32,
}

impl HudState {
    pub fn new() -> HudState {
        HudState {
            hurt: [9.0; 4],
            ping: [9.0; 4],
            short: 9.0,
            ..HudState::default()
        }
    }

    pub fn snag(&mut self) {
        self.snags += 1;
        if self.snags >= 3 {
            self.snags = 0;
            self.hint = 5.0;
        }
    }

    /// Follow the strokes being drawn so they can fade after the finger lifts.
    pub fn follow(&mut self, touches: &Touches, dt: f32) {
        let now: Vec<glam::Vec2> = touches
            .strokes()
            .next()
            .map(|s| s.points.iter().map(|p| p.0).collect())
            .unwrap_or_default();
        let continued = !now.is_empty() && self.live.first() == now.first();
        if !continued && self.live.len() > 2 && travelled(&self.live) > 5.0 {
            self.trails.push((std::mem::take(&mut self.live), 0.0));
        }
        self.live = now;
        self.hint = (self.hint - dt).max(0.0);
        for h in self.hurt.iter_mut().chain(self.ping.iter_mut()) {
            *h += dt;
        }
        for t in &mut self.trails {
            t.1 += dt;
        }
        self.trails.retain(|t| t.1 < TRAIL_SECS);
        self.short += dt;
        if let Some(a) = &mut self.act {
            a.2 += dt;
            if a.2 >= ACT_SECS {
                self.act = None;
            }
        }
        if let Some(b) = &mut self.banner {
            b.1 += dt;
            if b.1 > 2.2 {
                self.banner = None;
            }
        }
    }
}

const TRAIL_SECS: f32 = 0.28;
const ACT_SECS: f32 = 1.6;
/// The night's clock warms up for the last of it.
const LAST_PUSH: u32 = 25;
/// For so many seconds of a night an arrow shows where the first of them is, unless one is on the screen.
const FIND_FIRST: u32 = 12;

/// Seconds to dawn, rounded up so the night starts at its full length and ends at nought.
pub fn night_left(ticks: u32) -> u32 {
    (tune::NIGHT_LENGTH as u32 * TICK_HZ)
        .saturating_sub(ticks)
        .div_ceil(TICK_HZ)
}

pub fn act_line(act: u8) -> &'static str {
    if act >= 2 {
        "Everything at once"
    } else {
        "Here they come"
    }
}

/// The sign a seat is drawn with in play: the one on its helmet, so no two are ever alike.
pub fn shown_crest(_view: &View, seat: usize) -> u8 {
    (seat % 4) as u8
}

/// The line about somebody whose phone has gone, and how long they are still waited for.
pub fn away_line(view: &View) -> Option<String> {
    let lines: Vec<String> = view
        .world
        .players
        .iter()
        .enumerate()
        .filter(|(i, _)| *i != view.me as usize)
        .filter_map(|(i, p)| match p.stance {
            Stance::Away { t } if t < tune::AWAY_TIME => {
                let name = view.seats.get(i).map_or("Partner", |s| &s.guest.name);
                let left = (tune::AWAY_TIME - t).ceil() as u32;
                Some(format!("{name} is away, {left}"))
            }
            _ => None,
        })
        .collect();
    (!lines.is_empty()).then(|| lines.join("  ·  "))
}

/// Out of the run for good.
fn has_left(view: &View, seat: usize) -> bool {
    view.seats.get(seat).is_some_and(|s| s.gone)
        || view
            .world
            .players
            .get(seat)
            .is_some_and(|p| matches!(p.stance, Stance::Away { t } if t >= tune::AWAY_TIME))
}

/// The two lower corners, where the thumbs rest.
pub fn thumb_areas(safe: Rect) -> [Rect; 2] {
    let size = vec2(safe.width() * 0.28, safe.height() * 0.45);
    [
        Rect::from_min_size(pos2(safe.left(), safe.bottom() - size.y), size),
        Rect::from_min_size(safe.max - size, size),
    ]
}

/// Keep a marker's plate (radius `r`, with `below` points hanging under its centre) on screen, under the top
/// strip and clear of the thumbs.
pub fn keep_clear(safe: Rect, at: Pos2, r: f32, below: f32) -> Pos2 {
    let mut c = pos2(
        at.x.clamp(safe.left() + r + 6.0, safe.right() - r - 6.0),
        at.y.clamp(
            safe.top() + TOP_STRIP * text_scale() + r,
            safe.bottom() - below - 6.0,
        ),
    );
    for area in thumb_areas(safe) {
        if c.x + r > area.left() && c.x - r < area.right() && c.y + below > area.top() {
            c.y = area.top() - below;
        }
    }
    c
}

/// How far down the screen "You're down!" stands.
const DOWN_AT: f32 = 0.74;

/// Height of the clock, pips and passage line.
const TOP_STRIP: f32 = 110.0;

fn travelled(p: &[glam::Vec2]) -> f32 {
    p.windows(2).map(|w| w[0].distance(w[1])).sum()
}

/// Where a world point lands on screen, and whether it is in front of the camera.
pub fn project(cam: &Camera, screen: Rect, at: Vec3) -> (Pos2, bool) {
    let clip = cam.view_proj(screen.width() / screen.height()) * at.extend(1.0);
    let w = clip.w.abs().max(1e-4);
    let p = pos2(
        screen.center().x + clip.x / w * screen.width() * 0.5,
        screen.center().y - clip.y / w * screen.height() * 0.5,
    );
    (p, clip.w > 0.0)
}

fn ground(cam: &Camera, screen: Rect, p: glam::Vec2, y: f32) -> (Pos2, bool) {
    project(cam, screen, Vec3::new(p.x, y, p.y))
}

/// A thick ribbon that swells towards its leading end.
fn blade_trail(p: &egui::Painter, pts: &[Pos2], colour: Color32, width: f32, fade: f32) {
    if pts.len() < 2 {
        return;
    }
    let mut mesh = egui::epaint::Mesh::default();
    let mut core = egui::epaint::Mesh::default();
    let n = pts.len();
    for i in 0..n {
        let a = pts[i.saturating_sub(1)];
        let b = pts[(i + 1).min(n - 1)];
        let d = (b - a).normalized();
        let normal = vec2(-d.y, d.x);
        let u = i as f32 / (n - 1) as f32;
        let w = width * (0.15 + 0.85 * u);
        for (m, k, c) in [
            (&mut mesh, 1.0, alpha(colour, fade * u * 0.55)),
            (&mut core, 0.34, alpha(Palette::BLADE, fade * u)),
        ] {
            for side in [-1.0, 1.0] {
                m.vertices.push(egui::epaint::Vertex {
                    pos: pts[i] + normal * w * k * side,
                    uv: egui::epaint::WHITE_UV,
                    color: c,
                });
            }
            if i > 0 {
                let v = m.vertices.len() as u32;
                m.indices.extend([v - 4, v - 3, v - 2, v - 3, v - 1, v - 2]);
            }
        }
    }
    p.add(egui::epaint::Shape::mesh(mesh));
    p.add(egui::epaint::Shape::mesh(core));
}

fn swipe_colour(a: Option<Action>, seat: usize) -> Color32 {
    match a {
        Some(Action::Spin { .. }) => Palette::AMBER,
        Some(Action::Jump | Action::Roll) => Palette::LIME,
        _ => seat_colour(seat),
    }
}

/// The dark behind a samurai's sign, diamonds and state: dark enough to read on snow.
pub const BACKING: Color32 = Color32::from_rgba_premultiplied(0x15, 0x0e, 0x29, 0xe6);
/// What the state is written in.
const STATE_INK: Color32 = Palette::AMBER;

/// Where each samurai's group stands beside the clock: your own first and large, on the left, the others
/// on the right, side by side when there are two and as small upright cards when there are more.
pub fn group_rects(clock: Rect, players: usize, me: usize, grow: f32) -> Vec<(usize, Rect)> {
    let top = clock.top();
    let own = vec2(100.0, 40.0 + 15.0 * grow);
    let mut out = vec![(
        me,
        Rect::from_min_size(pos2(clock.left() - 6.0 - own.x, top), own),
    )];
    let size = if players > 2 {
        vec2(54.0, 44.0 + 15.0 * grow)
    } else {
        vec2(78.0, 32.0 + 15.0 * grow)
    };
    for (n, seat) in (0..players.min(4)).filter(|i| *i != me).enumerate() {
        let x = clock.right() + 6.0 + n as f32 * (size.x + 3.0);
        out.push((seat, Rect::from_min_size(pos2(x, top), size)));
    }
    out
}

/// Balance, by the clock, on its backing.
fn group(
    ui: &Ui,
    state: &HudState,
    seat: usize,
    player: &Samurai,
    left: bool,
    rect: Rect,
    own: bool,
) {
    let col = seat_colour(seat);
    let hurt = state.hurt[seat % 4];
    let shake = if hurt < 0.35 {
        (hurt * 70.0).sin() * 5.0 * (1.0 - hurt / 0.35)
    } else {
        0.0
    };
    let rect = rect.translate(vec2(shake, 0.0));
    ui.p.rect_filled(rect, 10.0, BACKING);
    let upright = !own && rect.width() < 70.0;
    // The sign, and where the three diamonds go.
    let (badge, r, first, step, k) = if own {
        let c = rect.min + vec2(23.0, 21.0);
        (c, 18.0, c + vec2(30.0, 0.0), 17.0, 0.9)
    } else if upright {
        let c = pos2(rect.center().x, rect.top() + 15.0);
        (c, 12.0, pos2(c.x - 14.0, rect.top() + 36.0), 14.0, 0.6)
    } else {
        let c = rect.min + vec2(18.0, 17.0);
        (c, 13.0, c + vec2(23.0, 0.0), 13.0, 0.65)
    };
    plate(ui, badge, r, seat, col);
    for i in 0..3u8 {
        let c = first + vec2(i as f32 * step, 0.0);
        let lit = i < player.balance && !left;
        let d = vec![
            c + vec2(0.0, -11.0) * k,
            c + vec2(8.0, 0.0) * k,
            c + vec2(0.0, 11.0) * k,
            c + vec2(-8.0, 0.0) * k,
        ];
        // An empty one is still there to be counted.
        poly(&ui.p, d.clone(), if lit { col } else { Palette::PANEL_HI });
        ui.p.add(egui::Shape::closed_line(
            d,
            Stroke::new(1.6_f32, if lit { alpha(Color32::WHITE, 0.7) } else { col }),
        ));
    }
    let word = if left {
        Some("Left")
    } else if matches!(player.stance, Stance::Away { .. }) {
        Some("Away")
    } else if !player.connected {
        Some("Lost")
    } else if matches!(player.stance, Stance::Down { .. }) {
        Some("Down")
    } else {
        None
    };
    if let Some(word) = word {
        fitted(
            &ui.p,
            pos2(rect.center().x, rect.bottom() - 2.0 - 7.0 * text_scale()),
            Align2::CENTER_CENTER,
            word,
            bold(11.0),
            STATE_INK,
            rect.width() - 4.0,
        );
    }
}

/// The clock's plate, top centre.
pub fn clock_rect(safe: Rect, grow: f32) -> Rect {
    Rect::from_min_size(
        pos2(safe.center().x - 62.0 * grow, safe.top() + 8.0),
        vec2(124.0, 70.0) * grow,
    )
}

/// Where the line about somebody away is centred: clear under the passage line's place.
pub fn away_at(safe: Rect, grow: f32) -> Pos2 {
    let strip = clock_rect(safe, grow).bottom() + 8.0 + PASSAGE_LINE.y * grow;
    pos2(safe.center().x, strip + 7.0 + 11.0 * grow)
}

/// A seat's sign in its colour and ring on a dark plate.
fn plate(ui: &Ui, c: Pos2, r: f32, seat: usize, col: Color32) {
    crest::seat_badge(&ui.p, c, r, seat, col);
}

/// A plate with a pointer towards `dir`.
fn marker(ui: &Ui, c: Pos2, r: f32, dir: egui::Vec2, seat: usize, col: Color32) {
    let side = vec2(-dir.y, dir.x);
    for (grow, colour) in [(3.0, Palette::INK), (0.0, col)] {
        poly(
            &ui.p,
            vec![
                c + dir * (r * 1.45 + grow),
                c + dir * r * 0.7 + side * (r * 0.5 + grow),
                c + dir * r * 0.7 - side * (r * 0.5 + grow),
            ],
            colour,
        );
    }
    plate(ui, c, r, seat, col);
}

/// Plate radius in points: 6 mm across for a partner, a little more for yourself.
pub fn marker_radius(pt_per_mm: f32, own: bool) -> f32 {
    pt_per_mm * if own { 2.9 } else { 2.7 }
}

/// Your own marker, always there. Returns where it went.
fn own_marker(ui: &Ui, cam: &Camera, me: &Samurai, seat: usize, r: f32) -> Option<Pos2> {
    let (p, front) = ground(cam, ui.screen, me.pos, me.y + HEAD);
    if !front {
        return None;
    }
    let c = keep_clear(ui.safe, p - vec2(0.0, r * 1.45 + 2.0), r, r * 1.45);
    marker(ui, c, r, vec2(0.0, 1.0), seat, seat_colour(seat));
    if matches!(me.stance, Stance::Down { .. }) {
        down_sign(ui, c - vec2(0.0, r + 26.0), seat_colour(seat), 9.0);
    }
    Some(c)
}

/// Where a samurai's head is, in metres above the floor.
const HEAD: f32 = 2.0;

/// Side by side with a marker already there rather than one hiding the other.
fn beside(at: Pos2, taken: Option<Pos2>, r: f32) -> Pos2 {
    match taken.filter(|m| m.distance(at) < r * 2.7) {
        Some(own) if at.x < own.x => pos2(own.x - r * 2.7, at.y),
        Some(own) => pos2(own.x + r * 2.7, at.y),
        None => at,
    }
}

/// Clear of every marker placed so far.
fn clear_of(mut at: Pos2, placed: &[Pos2], safe: Rect, r: f32) -> Pos2 {
    for _ in 0..3 {
        for &m in placed {
            at = beside(at, Some(m), r);
        }
    }
    at.x = at.x.clamp(safe.left() + r + 6.0, safe.right() - r - 6.0);
    // Still on one another at an edge: go below instead.
    for _ in 0..3 {
        if placed.iter().any(|m| m.distance(at) < r * 2.0) {
            at.y += r * 2.5;
        }
    }
    at
}

/// The partner's marker: over their head, or pinned near the screen edge when they are out of view.
#[allow(clippy::too_many_arguments)]
fn partner_marker(
    ui: &Ui,
    cam: &Camera,
    me: &Samurai,
    other: &Samurai,
    seat: usize,
    ping: f32,
    r: f32,
    placed: &mut Vec<Pos2>,
    marks: &mut Vec<Rect>,
) {
    let (p, front) = ground(cam, ui.screen, other.pos, other.y + HEAD);
    let down = matches!(other.stance, Stance::Down { .. });
    let col = seat_colour(seat);
    if front && ui.screen.shrink(8.0).contains(p) {
        let c = keep_clear(ui.safe, p - vec2(0.0, r * 1.45 + 2.0), r, r * 1.45);
        let c = clear_of(c, placed, ui.safe, r);
        placed.push(c);
        marker(ui, c, r, vec2(0.0, 1.0), seat, col);
        marks.push(mark_rect(c, r));
        if down {
            down_sign(ui, c - vec2(0.0, r + 26.0), col, ping);
            marks.push(sign_rect(c - vec2(0.0, r + 26.0)));
        }
        return;
    }
    let mid = ui.screen.center();
    let mut d = p - mid;
    if !front {
        d = -d;
    }
    let d = if d == egui::Vec2::ZERO {
        vec2(0.0, 1.0)
    } else {
        d
    };
    let half = ui.safe.size() * 0.5;
    let k = (half.x / d.x.abs().max(1.0)).min(half.y / d.y.abs().max(1.0));
    // Room at the sides for the pointer and underneath for the distance.
    let inner = ui.safe.shrink2(vec2(r * 0.5, 0.0));
    let c = clear_of(
        keep_clear(inner, mid + d * k, r, r + 20.0),
        placed,
        inner,
        r,
    );
    let mine_at = placed.first().copied();
    placed.push(c);
    marker(ui, c, r, d.normalized(), seat, col);
    // With the distance under it.
    let below = vec2(0.0, 12.0 * text_scale());
    marks.push(mark_rect(c, r).union(mark_rect(c, r).translate(below)));
    if down {
        // Towards the middle, where there is room, unless your own marker is there.
        let inward = if c.x < mid.x { 1.0 } else { -1.0 };
        let sign = |side: f32| c + vec2(side * (r + 34.0), 0.0);
        let taken = mine_at.is_some_and(|m| m.distance(sign(inward)) < r + 40.0);
        let at = sign(if taken { -inward } else { inward });
        down_sign(ui, at, col, ping);
        marks.push(sign_rect(at));
    }
    let dist = me.pos.distance(other.pos).round() as u32;
    title(
        &ui.p,
        c + vec2(0.0, r + 11.0),
        Align2::CENTER_CENTER,
        &format!("{dist} m"),
        14.0,
        Palette::CREAM,
    );
}

/// The nearest zombie at the start of a night, as long as none is on the screen: the gates are all a little way off.
fn first_unseen(screen: Rect, cam: &Camera, view: &View, me: &Samurai) -> Option<glam::Vec2> {
    let early =
        view.config.scenario == Scenario::Night && view.world.score.ticks < FIND_FIRST * TICK_HZ;
    if !early || view.world.over.is_some() || matches!(me.stance, Stance::Down { .. }) {
        return None;
    }
    let seen = |at: glam::Vec2| {
        let (p, front) = ground(cam, screen, at, 1.0);
        front && screen.shrink(12.0).contains(p)
    };
    let whole = || view.world.pieces.iter().filter(|p| p.shape == Shape::Whole);
    if whole().any(|p| seen(p.pos)) {
        return None;
    }
    let far = |p: &&sev_sim::Piece| p.pos.distance_squared(me.pos);
    whole()
        .min_by(|a, b| far(a).total_cmp(&far(b)))
        .map(|p| p.pos)
}

/// An arrow at the edge of the screen towards somebody out of view, with how far they are. Returns what it takes up.
fn way_to(
    ui: &Ui,
    cam: &Camera,
    me: &Samurai,
    to: glam::Vec2,
    r: f32,
    placed: &mut Vec<Pos2>,
) -> Rect {
    let mid = ui.screen.center();
    let (p, front) = ground(cam, ui.screen, to, 1.0);
    let d = if front { p - mid } else { mid - p };
    let d = if d == egui::Vec2::ZERO {
        vec2(0.0, 1.0)
    } else {
        d
    };
    let half = ui.safe.size() * 0.5;
    let k = (half.x / d.x.abs().max(1.0)).min(half.y / d.y.abs().max(1.0));
    let inner = ui.safe.shrink2(vec2(r * 0.5, 0.0));
    let c = clear_of(
        keep_clear(inner, mid + d * k, r, r + 20.0),
        placed,
        inner,
        r,
    );
    placed.push(c);
    let beat = 1.0 + 0.12 * (ui.time * 6.0).sin() as f32;
    let (dir, big) = (d.normalized(), r * beat);
    let side = vec2(-dir.y, dir.x);
    for (grow, colour) in [(3.0, Palette::INK), (0.0, Palette::AMBER)] {
        // The shaft, then the head: each of them is convex.
        let (wide, neck, tail) = (big * 0.34 + grow, big * 0.2, big * 1.05 + grow);
        poly(
            &ui.p,
            vec![
                c + dir * neck + side * wide,
                c - dir * tail + side * wide,
                c - dir * tail - side * wide,
                c + dir * neck - side * wide,
            ],
            colour,
        );
        poly(
            &ui.p,
            vec![
                c + dir * (big * 1.35 + grow * 1.6),
                c - dir * grow + side * (big * 0.95 + grow * 1.6),
                c - dir * grow - side * (big * 0.95 + grow * 1.6),
            ],
            colour,
        );
    }
    title(
        &ui.p,
        c + vec2(0.0, r + 13.0),
        Align2::CENTER_CENTER,
        &format!("{} m", me.pos.distance(to).round() as u32),
        14.0,
        Palette::CREAM,
    );
    mark_rect(c, r).union(mark_rect(c, r).translate(vec2(0.0, 12.0 * text_scale())))
}

/// What a marker takes up, whichever way it points, and what the sign over whoever is down does.
fn mark_rect(c: Pos2, r: f32) -> Rect {
    Rect::from_center_size(c, Vec2::splat((r * 1.45 + 3.0) * 2.0))
}
fn sign_rect(c: Pos2) -> Rect {
    Rect::from_center_size(c, Vec2::splat(60.0))
}

/// Downed is its own shape: a flashing warning triangle, not just a colour.
fn down_sign(ui: &Ui, at: Pos2, col: Color32, ping: f32) {
    let pulse = 1.0
        + ((ui.time * 6.0).sin() as f32) * 0.08
        + if ping < 0.6 { (0.6 - ping) * 0.8 } else { 0.0 };
    if ping < 0.6 {
        ui.p.circle_stroke(
            at,
            20.0 + ping * 60.0,
            Stroke::new(3.0_f32, alpha(Palette::AMBER, 1.0 - ping / 0.6)),
        );
    }
    let r = 23.0 * pulse;
    let tri = vec![
        at + vec2(0.0, -r),
        at + vec2(r * 1.08, r * 0.82),
        at + vec2(-r * 1.08, r * 0.82),
    ];
    poly(&ui.p, tri.clone(), Palette::INK);
    ui.p.add(egui::Shape::closed_line(
        tri,
        Stroke::new(4.0_f32, Palette::AMBER),
    ));
    title(
        &ui.p,
        at + vec2(0.0, 5.0),
        Align2::CENTER_CENTER,
        "!",
        27.0,
        col,
    );
}

fn rescue_ring(ui: &Ui, cam: &Camera, player: &Samurai) {
    if player.rescue <= 0.0 {
        return;
    }
    // Drawn flat on the floor, under the fallen samurai.
    let arc = |k: f32| -> Vec<Pos2> {
        (0..=48)
            .map(|i| {
                let a = i as f32 / 48.0 * std::f32::consts::TAU * k;
                let at = player.pos + glam::Vec2::new(a.sin(), -a.cos()) * 1.25;
                ground(cam, ui.screen, at, 0.05).0
            })
            .collect()
    };
    ui.p.line(arc(1.0), Stroke::new(7.0_f32, alpha(Palette::INK, 0.8)));
    ui.p.line(
        arc(player.rescue.min(1.0)),
        Stroke::new(5.0_f32, Palette::LIME),
    );
}

/// The passage line: no more than half the area of the banner it replaced.
pub const PASSAGE_LINE: egui::Vec2 = egui::Vec2::new(236.0, 22.0);

/// The two corners of the end of a passage that is entered.
pub(super) fn mouth(p: &sev_sim::arena::Passage, from_max: bool) -> [glam::Vec2; 2] {
    let end = if from_max { p.max } else { p.min };
    match p.axis {
        Axis::X => [p.min.y, p.max.y].map(|y| glam::Vec2::new(end.x, y)),
        Axis::Z => [p.min.x, p.max.x].map(|x| glam::Vec2::new(x, end.y)),
    }
}

fn passage(ui: &Ui, cam: &Camera, view: &View, top: f32) {
    let Some(offer) = &view.world.offer else {
        return;
    };
    let Some(p) = Arena::of(view.world.place)
        .passages
        .get(offer.passage as usize)
    else {
        return;
    };
    let [a, b] = mouth(p, offer.from_max);
    let entrance = (a + b) * 0.5;
    let cx = ui.safe.center().x;
    let n = view.world.players.len().clamp(1, 4);
    let grow = text_scale();
    let size = vec2(
        PASSAGE_LINE.x * grow + 22.0 * n.saturating_sub(2) as f32,
        PASSAGE_LINE.y * grow,
    );
    let pill = Rect::from_center_size(pos2(cx, top), size);
    let h = pill.height();
    let crests = pill.right() - 16.0 - 22.0 * (n as f32 - 1.0);
    ui.p.rect_filled(pill, h * 0.5, alpha(Palette::INK, 0.88));
    ui.p.rect_stroke(
        pill,
        h * 0.5,
        Stroke::new(1.0_f32, alpha(Palette::LIME, 0.8)),
        egui::StrokeKind::Inside,
    );
    fitted(
        &ui.p,
        pos2(pill.left() + 28.0, top),
        Align2::LEFT_CENTER,
        &p.name,
        display(13.0),
        Palette::LIME,
        crests - 16.0 - 36.0 * grow - (pill.left() + 28.0),
    );
    text(
        &ui.p,
        pos2(crests - 16.0, top),
        Align2::RIGHT_CENTER,
        &format!("{}s", offer.left.ceil().max(0.0) as u32),
        display(13.0),
        Palette::CREAM,
    );
    // A sign for each samurai, filling as they get through.
    for i in 0..n {
        let c = pos2(crests + i as f32 * 22.0, top);
        let col = seat_colour(i);
        ui.p.circle_filled(c, 9.0, Palette::INK);
        match offer.progress[i] {
            2 => {
                ui.p.circle_filled(c, 9.0, col);
                crest::seat_emblem(&ui.p, c, 5.5, i, Palette::INK, col);
            }
            1 => {
                let half: Vec<_> = (0..=12)
                    .map(|j| {
                        let a = j as f32 / 12.0 * std::f32::consts::PI;
                        c + vec2(a.cos(), a.sin()) * 9.0
                    })
                    .collect();
                poly(&ui.p, half, alpha(col, 0.8));
                crest::seat_emblem(&ui.p, c, 5.5, i, Palette::CREAM, Palette::INK);
            }
            _ => crest::seat_emblem(&ui.p, c, 5.5, i, alpha(col, 0.35), Palette::INK),
        }
        ui.p.circle_stroke(c, 9.0, Stroke::new(1.5_f32, col));
    }
    // Which way: an arrow in the pill, and a marker over the entrance when it is in view.
    let me = view
        .world
        .players
        .get(view.me as usize)
        .map(|s| s.pos)
        .unwrap_or_default();
    let (a, _) = ground(cam, ui.screen, me, 0.0);
    let (b, front) = ground(cam, ui.screen, entrance, 0.0);
    let mut d = (b - a).normalized();
    if !front {
        d = -d;
    }
    if d == egui::Vec2::ZERO {
        d = vec2(0.0, -1.0);
    }
    let n = vec2(-d.y, d.x);
    let c = pos2(pill.left() + 15.0, top);
    poly(
        &ui.p,
        vec![
            c + d * 8.0,
            c - d * 5.0 + n * 6.5,
            c - d * 1.5,
            c - d * 5.0 - n * 6.5,
        ],
        Palette::LIME,
    );
    if front && ui.screen.shrink(20.0).contains(b) && b.y > top + 40.0 {
        let bob = (ui.time * 4.0).sin() as f32 * 5.0;
        let at = b - vec2(0.0, 34.0 + bob);
        for k in 0..2 {
            let o = at + vec2(0.0, k as f32 * 11.0);
            ui.p.line(
                vec![
                    o + vec2(-13.0, -8.0),
                    o + vec2(0.0, 2.0),
                    o + vec2(13.0, -8.0),
                ],
                Stroke::new(5.0_f32, Palette::LIME),
            );
        }
    }
}

pub struct HudIn<'a> {
    pub view: &'a View,
    pub camera: Camera,
    pub touches: &'a Touches,
    pub state: &'a HudState,
    pub pt_per_mm: f32,
    pub carrier: Carrier,
    pub practice: bool,
    pub captions: &'a Captions,
    pub tips: &'a Tips,
}

/// Where the pause button sits: fingers landing here are not gestures or steering.
pub fn pause_rect(safe: Rect) -> Rect {
    Rect::from_min_size(
        pos2(safe.right() - 62.0, safe.top() + 8.0),
        vec2(52.0, 48.0),
    )
}

/// Three short bars, one an act, filling as the night goes by.
fn act_marks(ui: &Ui, c: Pos2, w: f32, ticks: u32, warm: bool) {
    let t = ticks as f32 / TICK_HZ as f32;
    let ends = [tune::ACTS[1], tune::ACTS[2], tune::NIGHT_LENGTH];
    let mut x = c.x - w * 0.5;
    for (start, end) in tune::ACTS.into_iter().zip(ends) {
        let len = w * (end - start) / tune::NIGHT_LENGTH;
        let bar = Rect::from_min_size(pos2(x, c.y - 2.0), vec2(len - 3.0, 4.0));
        ui.p.rect_filled(bar, 2.0, alpha(Palette::LINE, 0.9));
        let k = ((t - start) / (end - start)).clamp(0.0, 1.0);
        if k > 0.0 {
            let mut fill = bar;
            fill.set_width(bar.width() * k);
            let col = if warm { Palette::AMBER } else { Palette::CREAM };
            ui.p.rect_filled(fill, 2.0, col);
        }
        x += len;
    }
}

/// Returns true if pause was pressed.
pub fn hud(ui: &mut Ui, h: &HudIn) -> bool {
    let view = h.view;
    let cam = &h.camera;
    let safe = ui.safe;
    let me = view.me as usize;
    let Some(mine) = view.world.players.get(me) else {
        return false;
    };

    // Peril: one balance left, or down.
    let down = matches!(mine.stance, Stance::Down { .. });
    if down || mine.balance <= 1 {
        let beat = 0.75 + 0.25 * ((ui.time * 5.0).sin() as f32);
        let k = if down { 0.85 } else { 0.55 * beat };
        vignette(
            &ui.p,
            ui.screen,
            ui.screen.height() * 0.3,
            alpha(Color32::from_rgb(0xc8, 0x14, 0x46), k),
        );
    }
    if h.state.hurt[me % 4] < 0.4 {
        vignette(
            &ui.p,
            ui.screen,
            ui.screen.height() * 0.4,
            alpha(Palette::VERMILION, 0.7 * (1.0 - h.state.hurt[me % 4] / 0.4)),
        );
    }
    // A soft shade behind the top strip.
    gradient(
        &ui.p,
        Rect::from_min_size(ui.screen.min, vec2(ui.screen.width(), 84.0)),
        alpha(Palette::INK, 0.62),
        Color32::TRANSPARENT,
    );

    for p in &view.world.players {
        if matches!(p.stance, Stance::Down { .. }) {
            rescue_ring(ui, cam, p);
        }
    }
    // The line about somebody away takes some of the top, and the markers keep under it.
    let whole = ui.safe;
    if away_line(view).is_some() {
        ui.safe.min.y += 40.0 * text_scale();
    }
    let mut placed: Vec<Pos2> = own_marker(ui, cam, mine, me, marker_radius(h.pt_per_mm, true))
        .into_iter()
        .collect();
    // Where nothing else may be written: see `tip`.
    let own = placed
        .iter()
        .map(|c| mark_rect(*c, marker_radius(h.pt_per_mm, true)));
    let mut taken: Vec<Rect> = own.collect();
    for (i, p) in view.world.players.iter().enumerate() {
        if i != me && !has_left(view, i) {
            partner_marker(
                ui,
                cam,
                mine,
                p,
                i,
                h.state.ping[i % 4],
                marker_radius(h.pt_per_mm, false),
                &mut placed,
                &mut taken,
            );
        }
    }

    if let Some(at) = first_unseen(ui.screen, cam, view, mine) {
        let r = marker_radius(h.pt_per_mm, false);
        taken.push(way_to(ui, cam, mine, at, r, &mut placed));
    }

    ui.safe = whole;

    // Clock and score, top centre.
    let cx = safe.center().x;
    let y = safe.top() + 8.0;
    let score = view.world.score;
    let night = view.config.scenario == Scenario::Night;
    let left = night_left(score.ticks);
    let warm = night && left <= LAST_PUSH;
    let grow = text_scale();
    let pill = clock_rect(safe, grow);
    if warm {
        let beat = 0.5 + 0.5 * (ui.time * 4.0).sin() as f32;
        glow(
            &ui.p,
            pill.center(),
            96.0,
            50.0,
            alpha(Palette::AMBER, 0.3 + 0.2 * beat),
        );
    }
    poly(
        &ui.p,
        cut_shape(pill.translate(vec2(0.0, 3.0)), 13.0, 16.0),
        Color32::from_black_alpha(90),
    );
    poly(
        &ui.p,
        cut_shape(pill, 13.0, 16.0),
        alpha(Palette::INK, 0.92),
    );
    text(
        &ui.p,
        pos2(cx, y + 11.0 * grow),
        Align2::CENTER_CENTER,
        if night { "Time until dawn" } else { "Time" },
        bold(11.0),
        if warm { Palette::AMBER } else { Palette::MUTED },
    );
    title(
        &ui.p,
        pos2(cx, y + 31.0 * grow),
        Align2::CENTER_CENTER,
        &text::clock(if night { left } else { score.seconds() }),
        30.0,
        if warm { Palette::AMBER } else { Palette::CREAM },
    );
    if night {
        act_marks(ui, pos2(cx, y + 49.0 * grow), 92.0, score.ticks, warm);
    }
    text(
        &ui.p,
        pos2(cx, y + 60.0 * grow),
        Align2::CENTER_CENTER,
        &format!("{} points", score.total(view.config.passages)),
        bold(12.0),
        Palette::LIME,
    );
    taken.push(pill);
    for (seat, rect) in group_rects(pill, view.world.players.len(), me, grow) {
        taken.push(rect);
        if let Some(p) = view.world.players.get(seat) {
            group(ui, h.state, seat, p, has_left(view, seat), rect, seat == me);
        }
    }
    // The act line borrows the passage line's place for its moment, to stay clear of your marker. Nobody crosses anything lying down.
    let line_y = pill.bottom() + 8.0 + PASSAGE_LINE.y * grow * 0.5;
    // Kept free if possible even while there is none: it may come any moment.
    let crowd = view.world.players.len().saturating_sub(2) as f32;
    let wide = vec2(PASSAGE_LINE.x * grow + 22.0 * crowd, PASSAGE_LINE.y * grow);
    let strip = Rect::from_center_size(pos2(cx, line_y), wide);
    if view.world.offer.is_some() {
        taken.push(strip);
    }
    if h.state.act.is_none() && !down {
        passage(ui, cam, view, line_y);
    }
    let mut under = line_y + 24.0 * grow;
    if let Some(s) = away_line(view) {
        let font = fit(&ui.p, &s, bold(14.0), safe.width() * 0.7);
        let w = width_of(&ui.p, &s, &font);
        let mut at = away_at(safe, grow);
        if h.state.act.is_some() {
            // Under the act's two lines for their moment.
            at.y = line_y + 52.0 * grow;
        }
        let plate = Rect::from_center_size(at, vec2(w + 20.0, font.size + 8.0));
        ui.p.rect_filled(plate, 8.0, BACKING);
        taken.push(plate);
        under = at.y + font.size + 8.0;
        text(&ui.p, at, Align2::CENTER_CENTER, &s, font, Palette::AMBER);
    }

    if let Some((act, steadied, age)) = h.state.act {
        let a = ((ACT_SECS - age) * 4.0).min(1.0) * (age * 8.0).min(1.0);
        let c = pos2(cx, line_y + 6.0 * grow);
        glow(&ui.p, c, 240.0, 40.0, alpha(Palette::INK, 0.85 * a));
        taken.push(title(
            &ui.p,
            c,
            Align2::CENTER_CENTER,
            act_line(act),
            28.0,
            alpha(Palette::AMBER, a),
        ));
        if steadied {
            taken.push(title(
                &ui.p,
                c + vec2(0.0, 23.0 * grow),
                Align2::CENTER_CENTER,
                "You get one diamond back",
                14.0,
                alpha(Palette::LIME, a),
            ));
        }
    }
    if let Some((s, age)) = &h.state.banner {
        let a = ((2.2 - age) * 3.0).min(1.0) * (age * 6.0).min(1.0);
        let words = title(
            &ui.p,
            pos2(
                cx,
                if h.state.act.is_some() {
                    safe.top() + safe.height() * DOWN_AT
                } else {
                    under + 6.0 * grow
                },
            ),
            Align2::CENTER_CENTER,
            s,
            21.0,
            alpha(Palette::CREAM, a),
        );
        taken.push(words);
    }
    if down {
        // Between the thumbs, below the samurai: above are the signs that say where everybody is.
        let up = if h.captions.list.is_empty() {
            0.0
        } else {
            0.08
        };
        let y = safe.top() + safe.height() * (DOWN_AT - up);
        title(
            &ui.p,
            pos2(cx, y),
            Align2::CENTER_CENTER,
            "You're down!",
            34.0,
            Palette::AMBER,
        );
        let line = if view.world.players.len() > 2 {
            "Crawl to a friend. Swipe to call them."
        } else if view.world.players.len() > 1 {
            "Crawl to your partner. Swipe to call them."
        } else {
            "Nobody is coming."
        };
        title(
            &ui.p,
            pos2(cx, y + 28.0 * grow),
            Align2::CENTER_CENTER,
            line,
            15.0,
            Palette::CREAM,
        );
    }

    // The sketch for someone who keeps catching their feet.
    if h.state.hint > 0.0 {
        let (p, _) = ground(cam, ui.screen, mine.pos, 0.0);
        let c = p + vec2(84.0, -26.0);
        let a = (h.state.hint * 2.0).min(1.0);
        ui.p.circle_filled(c, 34.0, alpha(Palette::INK, 0.85 * a));
        let slide = ((ui.time * 1.4) % 1.0) as f32;
        gesture_icon(
            &ui.p,
            c + vec2(0.0, 6.0 - slide * 8.0),
            22.0,
            &[vec2(0.0, 0.7), vec2(0.0, -0.7)],
            alpha(Palette::LIME, a),
        );
        title(
            &ui.p,
            c + vec2(0.0, 46.0),
            Align2::CENTER_CENTER,
            "Swipe up to jump",
            14.0,
            alpha(Palette::CREAM, a),
        );
        let round = Rect::from_center_size(c, Vec2::splat(68.0));
        let words = Rect::from_center_size(c + vec2(0.0, 46.0), vec2(150.0, 20.0) * grow);
        taken.extend([round, words]);
    }

    // The thumbs: a faint stick and the blade's trail.
    let k = h.pt_per_mm;
    let to = |p: glam::Vec2| pos2(p.x * k, p.y * k);
    if let Some(s) = h.touches.stick() {
        let r = h.touches.layout.stick_radius_mm * k;
        ui.p.circle_filled(to(s.origin), r, alpha(Palette::INK, 0.22));
        ui.p.circle_stroke(
            to(s.origin),
            r,
            Stroke::new(2.0_f32, alpha(Palette::CREAM, 0.35)),
        );
        let d = to(s.thumb) - to(s.origin);
        let knob = to(s.origin)
            + if d.length() > r {
                d.normalized() * r
            } else {
                d
            };
        ui.p.circle_filled(knob, r * 0.42, alpha(seat_colour(me), 0.5));
        ui.p.circle_stroke(
            knob,
            r * 0.42,
            Stroke::new(2.0_f32, alpha(Palette::CREAM, 0.7)),
        );
    }
    for (pts, age) in &h.state.trails {
        let v: Vec<Pos2> = pts.iter().map(|p| to(*p)).collect();
        blade_trail(&ui.p, &v, seat_colour(me), 9.0, 1.0 - age / TRAIL_SECS);
    }
    for s in h.touches.strokes() {
        if s.points.len() > 1
            && s.points[0]
                .0
                .distance(s.points[s.points.len() - 1].0)
                .max(travelled_of(&s))
                > 2.0
        {
            let from = s.points.len().saturating_sub(28);
            let v: Vec<Pos2> = s.points[from..].iter().map(|p| to(p.0)).collect();
            let col = swipe_colour(s.predicted, me);
            blade_trail(&ui.p, &v, col, INSTANT_MM * 0.7, 1.0);
        }
    }

    // Pause, top right.
    let rect = pause_rect(safe);
    let (click, a) = ui.touch(id_of("pause"), rect);
    let face = ui.slab(
        rect.shrink(3.0),
        mix(alpha(Palette::INK, 0.85), Palette::PANEL_HI, a),
        Color32::from_black_alpha(120),
        a,
    );
    for x in [-6.0, 6.0] {
        ui.p.rect_filled(
            Rect::from_center_size(face.center() + vec2(x, 0.0), vec2(6.0, 18.0)),
            2.0,
            Palette::CREAM,
        );
    }
    if !h.practice {
        // Below the button when the far seats need the room beside it.
        let c = if view.world.players.len() > 2 {
            pos2(rect.right(), rect.bottom() + 16.0)
        } else {
            pos2(rect.left() - 20.0, rect.center().y)
        };
        match h.carrier {
            Carrier::Wifi => text(
                &ui.p,
                c,
                Align2::RIGHT_CENTER,
                "Wi-Fi",
                bold(11.0),
                Palette::MUTED,
            ),
            Carrier::Bluetooth => text(
                &ui.p,
                c,
                Align2::RIGHT_CENTER,
                "Bluetooth",
                bold(11.0),
                Palette::MUTED,
            ),
        };
    }
    h.captions.draw(ui, cam, mine.pos);
    // The pause button with what stands beside or below it, the thumbs, the captions, and as much as these may ever take.
    let corner = Rect::from_min_max(rect.min - vec2(80.0, 0.0), rect.max + vec2(0.0, 26.0));
    taken.push(if h.practice { rect } else { corner });
    let [left, right] = thumb_areas(safe);
    let low = captions::MOST as f32 * (14.0 * grow + 14.0) + 6.0;
    let words = pos2(left.right(), safe.bottom() - low);
    taken.extend([left, right]);
    taken.extend(h.captions.drawn.borrow().iter());
    let kept = [strip, Rect::from_min_max(words, right.left_bottom())];
    h.tips.draw(ui, cam, view, &taken, &kept);
    click
}

fn travelled_of(s: &crate::gesture::StrokeView) -> f32 {
    s.points.windows(2).map(|w| w[0].0.distance(w[1].0)).sum()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Whoever of one to four players it is: the moment they can move, a zombie is on their screen or an arrow shows the way to it.
    #[test]
    fn everybody_sees_the_first_zombie_or_an_arrow_to_it() {
        use sev_sim::{Place, RunConfig, Sim};
        for (place, players, seed) in [Place::Fair, Place::Bath, Place::Train, Place::Snow]
            .into_iter()
            .flat_map(|p| (1..=4u8).flat_map(move |n| (0..5u64).map(move |s| (p, n, s))))
        {
            let config = RunConfig {
                seed,
                players,
                place,
                scenario: Scenario::Night,
                ..RunConfig::default()
            };
            let mut sim = Sim::new(config);
            sim.step(&[]);
            let mut view = crate::demo::view("night-hud").expect("a view");
            (view.world, view.config) = (sim.world().clone(), config);
            for me in 0..players as usize {
                // Where the camera of a run begins, over the shoulder.
                let mine = &view.world.players[me];
                let target = Vec3::new(mine.pos.x, 0.75, mine.pos.y);
                let tilt = 60.0_f32.to_radians();
                let cam = Camera {
                    eye: target + Vec3::new(0.0, tilt.sin(), tilt.cos()) * 15.2,
                    target,
                    fov_y: 41.0_f32.to_radians(),
                };
                for size in [vec2(914.0, 411.0), vec2(640.0, 360.0), vec2(1024.0, 768.0)] {
                    let screen = Rect::from_min_size(pos2(0.0, 0.0), size);
                    let first = view.world.pieces[0].pos;
                    let (at, front) = ground(&cam, screen, first, 1.0);
                    let seen = front && screen.shrink(12.0).contains(at);
                    let arrow = first_unseen(screen, &cam, &view, mine);
                    let who =
                        format!("{place:?}, {players} players, seat {me}, seed {seed}, {size:?}");
                    assert_eq!(arrow, (!seen).then_some(first), "{who}");
                }
            }
        }
    }

    #[test]
    fn the_night_clock_counts_down_to_dawn() {
        assert_eq!(night_left(0), 300);
        assert_eq!(night_left(1), 300);
        assert_eq!(night_left(TICK_HZ), 299);
        assert_eq!(night_left(300 * TICK_HZ), 0);
        assert_eq!(night_left(400 * TICK_HZ), 0);
    }

    #[test]
    fn the_passage_line_is_at_most_half_the_old_banner() {
        let line = std::hint::black_box(PASSAGE_LINE);
        assert!(line.x * line.y <= 330.0 * 36.0 * 0.5);
    }

    #[test]
    fn markers_stay_on_screen_and_off_the_thumbs() {
        let safe = Rect::from_min_max(pos2(48.0, 0.0), pos2(890.0, 395.0));
        let (r, below) = (19.0, 39.0);
        for x in (-200..1200).step_by(37) {
            for y in (-200..700).step_by(29) {
                let c = keep_clear(safe, pos2(x as f32, y as f32), r, below);
                let plate = Rect::from_min_max(c - vec2(r, r), c + vec2(r, below));
                assert!(safe.contains_rect(plate), "{plate:?}");
                assert!(thumb_areas(safe)
                    .iter()
                    .all(|a| !a.shrink(0.5).intersects(plate)));
                assert!(!pause_rect(safe).intersects(plate));
            }
        }
    }

    #[test]
    fn a_partner_straight_ahead_does_not_cover_your_own_marker() {
        let own = pos2(400.0, 120.0);
        for x in [390.0, 400.0, 410.0] {
            let c = beside(pos2(x, 118.0), Some(own), 19.0);
            assert!(c.distance(own) > 2.0 * 19.0, "{c:?}");
        }
        let far = pos2(700.0, 118.0);
        assert_eq!(beside(far, Some(own), 19.0), far);
    }

    #[test]
    fn two_of_the_same_crest_are_drawn_apart() {
        let mut view = crate::demo::view("night-hud").expect("a posed view");
        view.seats[1].guest.crest = view.seats[0].guest.crest;
        assert_ne!(shown_crest(&view, 0), shown_crest(&view, 1));
    }

    #[test]
    fn somebody_away_is_counted_down_and_then_is_not() {
        let mut view = crate::demo::view("night-hud").expect("a posed view");
        assert_eq!(away_line(&view), None);
        view.world.players[1].stance = Stance::Away { t: 3.5 };
        let name = view.seats[1].guest.name.clone();
        assert_eq!(away_line(&view), Some(format!("{name} is away, 7")));
        view.world.players[1].stance = Stance::Away { t: tune::AWAY_TIME };
        assert_eq!(away_line(&view), None);
        assert!(has_left(&view, 1) && !has_left(&view, 0));
    }

    #[test]
    fn four_markers_in_one_spot_are_still_four() {
        let safe = Rect::from_min_max(pos2(0.0, 0.0), pos2(640.0, 360.0));
        for at in [pos2(300.0, 180.0), pos2(25.0, 180.0), pos2(615.0, 180.0)] {
            let mut placed = vec![at];
            for _ in 0..3 {
                let c = clear_of(at, &placed, safe, 19.0);
                assert!(
                    placed.iter().all(|m| m.distance(c) >= 38.0),
                    "{placed:?} {c:?}"
                );
                placed.push(c);
            }
        }
    }

    #[test]
    fn states_are_readable_on_the_brightest_floor() {
        let channel = |v: f32| {
            if v <= 0.04045 {
                v / 12.92
            } else {
                ((v + 0.055) / 1.055).powf(2.4)
            }
        };
        let light =
            |c: [f32; 3]| 0.2126 * channel(c[0]) + 0.7152 * channel(c[1]) + 0.0722 * channel(c[2]);
        // The backing over pure white, which is brighter than any floor.
        let [r, g, b, a] = BACKING.to_array().map(|v| v as f32 / 255.0);
        let behind = light([r, g, b].map(|v| v + (1.0 - a)));
        for ink in [STATE_INK, Palette::CREAM] {
            let [r, g, b, _] = ink.to_array().map(|v| v as f32 / 255.0);
            let ratio = (light([r, g, b]) + 0.05) / (behind + 0.05);
            assert!(ratio >= 4.5, "{ratio}");
        }
    }

    #[test]
    fn the_groups_keep_clear_of_each_other_and_of_the_lines_below() {
        for size in [vec2(640.0, 360.0), vec2(866.0, 395.0), vec2(914.0, 411.0)] {
            for grow in [1.0, 1.15, 1.3] {
                let safe = Rect::from_min_size(Pos2::ZERO, size);
                let clock = clock_rect(safe, grow);
                let strip_top = clock.bottom() + 8.0;
                let away = away_at(safe, grow);
                assert!(away.y - 11.0 * grow > strip_top + PASSAGE_LINE.y * grow);
                for players in 1..=4 {
                    for me in 0..players {
                        let all = group_rects(clock, players, me, grow);
                        assert_eq!((all.len(), all[0].0), (players, me));
                        for (i, (_, r)) in all.iter().enumerate() {
                            assert!(safe.contains_rect(*r), "{r:?}");
                            assert!(r.bottom() < strip_top, "{r:?} {strip_top}");
                            assert!(!r.intersects(clock) && !r.intersects(pause_rect(safe)));
                            assert!(all[i + 1..].iter().all(|(_, o)| !o.intersects(*r)));
                        }
                    }
                }
            }
        }
    }
}
