//! One line the first time a Rammer is about to run near you, the first time what is left of one is about to slam, and the first time something is
//! about to be thrown at where you are: what helps against it.

use super::hud::{mouth, project};
use super::*;
use egui::{pos2, vec2, Pos2, Rect, Stroke};
use glam::{Vec2, Vec3};
use sev_net::{Phase, View};
use sev_render::Camera;
use sev_sim::{tune, Arena, AttackKind, Mind, Piece, PieceId, Samurai, Scenario, Stance, World};
use std::cell::Cell;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tip {
    Run,
    Slam,
    Lob,
}

impl Tip {
    pub fn line(self) -> &'static str {
        match self {
            Tip::Run => "Rammer! Step off its line.",
            Tip::Slam => "Get out of the circle, or jump!",
            Tip::Lob => "Step out of the circle.",
        }
    }

    /// Where there is no room for that.
    fn short(self) -> &'static str {
        match self {
            Tip::Run => "Step off its line!",
            Tip::Slam | Tip::Lob => self.line(),
        }
    }
}

/// How long each is up. The one about a run is gone with the run if that is over before.
const SECS: f32 = 3.0;
/// How long it has to have stood, if something has it go early, to count as said.
const ENOUGH: f32 = 1.5;
/// From how far away, in metres: a run comes from up to eleven.
const RUN_NEAR: f32 = 12.0;
const SLAM_NEAR: f32 = 5.0;
/// How far outside a throw's circle it still is about you.
const LOB_NEAR: f32 = 0.6;

/// A throw as its circle has it.
#[derive(Clone, Copy, Debug)]
struct Lob {
    /// What is thrown, where that comes down and in which tick.
    load: PieceId,
    spot: Vec2,
    lands: u32,
}

/// Every circle of something in somebody's hand, and who winds up with that.
fn lobs(world: &World) -> impl Iterator<Item = (&Piece, Lob)> {
    world.circles.iter().filter_map(|c| {
        let load = world.pieces.iter().find(|p| p.id == c.piece)?;
        let Mind::Held { by } = load.mind else {
            return None;
        };
        let from = world.pieces.iter().find(|p| p.id == by)?;
        let lob = Lob {
            load: c.piece,
            spot: c.at,
            lands: c.lands,
        };
        Some((from, lob))
    })
}

struct Now {
    tip: Tip,
    age: f32,
    /// Who it is about, and where that one was last.
    piece: PieceId,
    at: Vec2,
    /// Whom that one is after.
    after: u8,
    /// It runs already.
    runs: bool,
    lob: Option<Lob>,
    /// It does not count as said: there is no place for it, or there was not for long enough.
    unsaid: bool,
    /// It has gone early, and does not come back for this wind-up or run.
    went: bool,
    /// It has made way once for something that came under it.
    moved: Cell<bool>,
}

/// What has been said since the app was started, and what is being said. Kept in memory only.
#[derive(Default)]
pub struct Tips {
    ran: bool,
    slammed: bool,
    lobbed: bool,
    now: Option<Now>,
    /// Where it stands and in which of its forms, for as long as nothing gets in its way there.
    spot: Cell<Option<(Pos2, usize)>>,
    /// Whether the last picture found a place for it.
    room: Cell<Option<bool>>,
    /// Where the last frame drew it.
    pub drawn: Cell<Option<Rect>>,
}

impl Tips {
    /// What is being said.
    pub fn now(&self) -> Option<Tip> {
        self.now.as_ref().filter(|n| !n.unsaid).map(|n| n.tip)
    }

    /// Lets what is being said go. What does not count as said is told again another time.
    fn drop_now(&mut self) {
        if let Some(now) = self.now.take().filter(|n| n.unsaid) {
            match now.tip {
                Tip::Run => self.ran = false,
                Tip::Slam => self.slammed = false,
                Tip::Lob => self.lobbed = false,
            }
        }
    }

    /// Told by what the pieces are at, so that a joining phone needs no word of its beginning. Nothing is said to whoever is down, and a pause does
    /// not use up the time.
    pub fn follow(&mut self, view: &View, dt: f32) {
        if matches!(
            view.phase,
            Phase::Paused { .. } | Phase::Waiting { .. } | Phase::Resuming(_)
        ) {
            return;
        }
        match (self.room.take(), &mut self.now) {
            (Some(true), Some(now)) => now.unsaid = false,
            (Some(false), Some(now)) if now.age >= ENOUGH => self.now = None,
            (Some(false), Some(now)) => {
                now.unsaid = true;
                now.went |= now.age > 0.0;
            }
            _ => {}
        }
        let world = &view.world;
        let line = |p: &Piece| world.ways.iter().any(|w| w.piece == p.id);
        let plays = view.phase == Phase::Playing
            && world.over.is_none()
            && matches!(view.config.scenario, Scenario::Night | Scenario::Run);
        let lies = |s: &Samurai| {
            matches!(
                s.stance,
                Stance::Down { .. } | Stance::Rising { .. } | Stance::Away { .. }
            )
        };
        let me = world.players.get(view.me as usize);
        let Some(me) = me.filter(|s| plays && s.connected && !lies(s)) else {
            self.drop_now();
            return;
        };
        // A throw that is called off takes its circle with it: there is nothing to step out of, and it was not said.
        if let Some((now, lob)) = self.now.as_mut().and_then(|n| n.lob.map(|l| (n, l))) {
            match world.circles.iter().find(|c| c.piece == lob.load) {
                Some(c) => {
                    now.lob = Some(Lob {
                        spot: c.at,
                        lands: c.lands,
                        ..lob
                    })
                }
                None if world.tick.saturating_add(1) < lob.lands => {
                    now.unsaid = true;
                    self.drop_now();
                }
                None => {}
            }
        }
        // So does a run: with the line on the floor there is nothing to step off. Broken off before it ran it was not said, over it was.
        if let Some(now) = self.now.as_mut().filter(|n| n.tip == Tip::Run) {
            let p = world.pieces.iter().find(|p| p.id == now.piece);
            // Broken off and begun again at once it has no line for some pictures on a phone that joined.
            match p.filter(|p| line(p)).map(|p| (p.mind, p.target)) {
                Some((
                    Mind::WindUp {
                        attack: AttackKind::Ram,
                        ..
                    },
                    after,
                )) => {
                    // It has turned to your samurai: that is another line, and the first about it for you.
                    if after == view.me && std::mem::replace(&mut now.after, after) != after {
                        (now.age, now.went) = (0.0, false);
                        now.moved.set(false);
                        self.spot.set(None);
                    }
                }
                Some((
                    Mind::Strike {
                        attack: AttackKind::Ram,
                        ..
                    },
                    _,
                )) => now.runs = true,
                _ => {
                    now.unsaid |= !now.runs;
                    self.drop_now();
                }
            }
        }
        if let Some(now) = &mut self.now {
            if !now.unsaid {
                now.age += dt;
            }
            let p = world.pieces.iter().find(|p| p.id == now.piece);
            // Without a place it is tried again as long as this wind-up or run goes on, so that it still fits.
            let goes_on = |p: &Piece| {
                let run = match now.tip {
                    Tip::Run => AttackKind::Ram,
                    Tip::Slam => AttackKind::Slam,
                    Tip::Lob => AttackKind::Throw,
                };
                matches!(p.mind, Mind::WindUp { attack, .. } | Mind::Strike { attack, .. } if attack == run)
            };
            if now.age < SECS && (!now.unsaid || p.is_some_and(goes_on)) {
                if let Some(p) = p {
                    now.at = p.pos;
                }
                return;
            }
            self.drop_now();
        }
        for (tip, attack, near, said) in [
            (Tip::Run, AttackKind::Ram, RUN_NEAR, &mut self.ran),
            (Tip::Slam, AttackKind::Slam, SLAM_NEAR, &mut self.slammed),
        ] {
            let far = |p: &Piece| p.pos.distance(me.pos);
            let begins = |p: &&Piece| {
                matches!(p.mind, Mind::WindUp { attack: a, .. } if a == attack)
                    && (tip != Tip::Run || line(p))
            };
            let first = world
                .pieces
                .iter()
                .filter(begins)
                .filter(|p| far(p) <= near);
            let Some(p) = first.min_by(|a, b| far(a).total_cmp(&far(b))) else {
                continue;
            };
            if !std::mem::replace(said, true) {
                self.now = Some(Now {
                    tip,
                    age: 0.0,
                    piece: p.id,
                    at: p.pos,
                    after: p.target,
                    runs: false,
                    lob: None,
                    unsaid: false,
                    went: false,
                    moved: Cell::new(false),
                });
                self.spot.set(None);
                self.room.set(None);
                return;
            }
        }
        // Told by the circle and not by who throws: that one may be nine metres off, or mean somebody else.
        let far = |l: &Lob| l.spot.distance(me.pos);
        let first = lobs(world)
            .filter(|(_, l)| far(l) <= tune::THROW_RADIUS + LOB_NEAR && world.tick < l.lands)
            .min_by(|a, b| a.1.lands.cmp(&b.1.lands));
        if let Some((from, lob)) = first.filter(|_| !std::mem::replace(&mut self.lobbed, true)) {
            self.now = Some(Now {
                tip: Tip::Lob,
                age: 0.0,
                piece: from.id,
                at: from.pos,
                after: from.target,
                runs: false,
                lob: Some(lob),
                unsaid: false,
                went: false,
                moved: Cell::new(false),
            });
            self.spot.set(None);
            self.room.set(None);
        }
    }

    /// On a plate of its own, clear of everything in `taken` and of whatever else has to be acted on, if it can be of what may come into `kept` as
    /// well, of the floor between that one and your samurai and of the far end of its line. It stays where it is until something gets in its way; where
    /// no place is free, it is not there.
    pub fn draw(&self, ui: &Ui, camera: &Camera, view: &View, taken: &[Rect], kept: &[Rect]) {
        self.drawn.set(None);
        let (Some(now), Some(me)) = (&self.now, view.world.players.get(view.me as usize)) else {
            return;
        };
        if now.went {
            return;
        }
        let floor = between(ui, camera, now, me.pos);
        let others = others(ui, camera, view, now);
        let end = far_end(ui, camera, now, me.pos);
        // On one line or on two; where that has no room beside the floor in question, the short sentence, and then smaller, but not smaller than the
        // points under the clock.
        let (line, short) = (now.tip.line(), now.tip.short());
        let forms = [(line, 17.0), (short, 17.0), (short, 14.0), (short, 12.0)].map(|(s, size)| {
            let font = fit(&ui.p, s, bold(size), ui.safe.width() * 0.8);
            [s.to_string(), split(s)].map(|words| {
                let laid =
                    ui.p.layout_no_wrap(words.clone(), font.clone(), Palette::CREAM);
                (words, font.clone(), laid.size() + vec2(26.0, 12.0))
            })
        });
        let forms = forms.as_flattened();
        let plate = |at: Pos2, form: usize| Rect::from_center_size(at, forms[form].2);
        let clear = |r: Rect, of: &[Rect]| !of.iter().any(|t| t.intersects(r.expand(3.0)));
        let free =
            |r: Rect| ui.safe.shrink(4.0).contains_rect(r) && clear(r, taken) && clear(r, &others);
        // How much of the floor in question lies under it.
        let hides = |r: Rect| -> f32 {
            let over = floor.iter().map(|f| f.intersect(r.expand(5.0)));
            over.filter(|o| o.is_positive()).map(|o| o.area()).sum()
        };
        // It makes way once for something that comes under it, and the next time it goes.
        if self
            .spot
            .get()
            .is_some_and(|(at, form)| !clear(plate(at, form), &others))
            && now.moved.replace(true)
        {
            self.room.set(Some(false));
            self.spot.set(None);
            return;
        }
        let stays = self.spot.get().filter(|(at, form)| {
            let r = plate(*at, *form);
            free(r) && hides(r) == 0.0
        });
        let spot = stays.or_else(|| {
            // Nearest to the middle of the top, where the other lines are; on one line rather than on two.
            let top = pos2(ui.safe.center().x, ui.safe.top() + ui.safe.height() * 0.3);
            let mut best: Option<(f32, Pos2, usize)> = None;
            for (form, (_, _, size)) in forms.iter().enumerate() {
                // As it is meant to be, if that lies on nothing.
                if form % 2 == 0 && best.is_some_and(|b| hides(plate(b.1, b.2)) == 0.0) {
                    break;
                }
                let room = ui.safe.shrink(5.0).shrink2(*size * 0.5);
                for k in 0..33 * 41 {
                    let (x, y) = ((k % 33) as f32 / 32.0, (k / 33) as f32 / 40.0);
                    let at = room.lerp_inside(vec2(x, y));
                    let r = plate(at, form);
                    if !free(r) {
                        continue;
                    }
                    let late = if clear(r, kept) { 0.0 } else { 400.0 };
                    let behind = if clear(r, &end) { 0.0 } else { 200.0 };
                    let cost = at.distance(top)
                        + (form % 2) as f32 * 40.0
                        + late
                        + behind
                        + hides(r) * 10.0;
                    if best.is_none_or(|b| cost < b.0) {
                        best = Some((cost, at, form));
                    }
                }
            }
            best.map(|b| (b.1, b.2))
        });
        self.spot.set(spot);
        self.room.set(Some(spot.is_some()));
        let Some((at, form)) = spot else { return };
        let r = plate(at, form);
        let a = (now.age * 10.0 + 0.4).min(1.0) * ((SECS - now.age) * 5.0).clamp(0.0, 1.0);
        ui.p.rect_filled(r, 9.0, alpha(Palette::INK, 0.94 * a));
        ui.p.rect_stroke(
            r,
            9.0,
            Stroke::new(2.0_f32, alpha(Palette::AMBER, a)),
            egui::StrokeKind::Inside,
        );
        let (words, font, _) = forms[form].clone();
        let mut job =
            egui::text::LayoutJob::simple(words, font, alpha(Palette::CREAM, a), f32::INFINITY);
        job.halign = egui::Align::Center;
        let words = ui.p.layout_job(job);
        let top = pos2(at.x, at.y - words.size().y * 0.5);
        ui.p.galley(top, words, Palette::CREAM);
        self.drawn.set(Some(r));
    }
}

/// Where a place in the world is seen.
fn seen(ui: &Ui, camera: &Camera, at: Vec2, y: f32) -> (Pos2, bool) {
    project(camera, ui.screen, Vec3::new(at.x, y, at.y))
}

/// Round all of those points that are in front of the camera.
fn bounds(points: &[(Pos2, bool)]) -> Rect {
    let all = points.iter().filter(|p| p.1).map(|p| p.0);
    all.fold(Rect::NOTHING, |r, p| r.union(Rect::from_min_max(p, p)))
}

/// A strip of floor from `a` to `b`, `half` wide to either side and `high` at its two ends, in as many pieces as `steps` so that a slanting one takes
/// no more than it covers.
fn strip(
    ui: &Ui,
    camera: &Camera,
    [a, b]: [Vec2; 2],
    half: f32,
    high: f32,
    steps: usize,
) -> impl Iterator<Item = Rect> {
    let wide = (b - a).perp().normalize_or_zero() * half;
    let across: Vec<_> = (0..=steps)
        .map(|k| {
            let at = a.lerp(b, k as f32 / steps as f32);
            let high = if k == 0 || k == steps { high } else { 0.0 };
            [
                seen(ui, camera, at - wide, 0.0),
                seen(ui, camera, at + wide, 0.0),
                seen(ui, camera, at - wide, high),
                seen(ui, camera, at + wide, high),
            ]
        })
        .collect();
    (0..steps).map(move |k| bounds(&[across[k], across[k + 1]].concat()))
}

fn circle(ui: &Ui, camera: &Camera, at: Vec2, radius: f32) -> Rect {
    let round = |k: usize| {
        let turn = Vec2::from_angle(k as f32 / 16.0 * std::f32::consts::TAU);
        seen(ui, camera, at + turn * radius, 0.0)
    };
    bounds(&std::array::from_fn::<_, 16, _>(round))
}

/// What must stay in sight, as it is seen: the floor between whoever it is about and your samurai, both of them as tall as they are, and the circle of a
/// slam, or that of a throw and its way through the air.
fn between(ui: &Ui, camera: &Camera, now: &Now, me: Vec2) -> Vec<Rect> {
    let mut all: Vec<Rect> = strip(ui, camera, [now.at, me], 0.7, 2.0, 24).collect();
    if now.tip == Tip::Slam {
        all.push(circle(ui, camera, now.at, tune::SLAM_RADIUS));
    }
    if let Some(lob) = now.lob {
        all.push(circle(ui, camera, lob.spot, tune::THROW_RADIUS));
        all.extend((1..16).map(|k| {
            let (at, high) = sev_sim::arc(now.at, lob.spot, k as f32 / 16.0);
            let ends = [high - 0.3, high + 0.3].map(|y| [-0.3, 0.3].map(|x| (x, y)));
            let round = ends
                .as_flattened()
                .iter()
                .map(|(x, y)| seen(ui, camera, at + Vec2::X * *x, y.max(0.0)));
            bounds(&round.collect::<Vec<_>>())
        }));
    }
    all
}

/// Where a run can still get to behind your samurai.
fn far_end(ui: &Ui, camera: &Camera, now: &Now, me: Vec2) -> Vec<Rect> {
    let past = tune::RAM.travel - now.at.distance(me);
    if now.tip != Tip::Run || past <= 0.0 {
        return Vec::new();
    }
    let on = (me - now.at).normalize_or_zero();
    strip(ui, camera, [me, me + on * past], 0.7, 0.0, 16).collect()
}

/// What else has to be acted on, besides the one it is about: whoever else winds up or runs, with their line or circle as announced, whatever else is
/// thrown, a partner who is down with the ring, and the entrance of the way out with the mark over it.
fn others(ui: &Ui, camera: &Camera, view: &View, now: &Now) -> Vec<Rect> {
    let about = now.piece;
    let world = &view.world;
    let body = |at: Vec2, half: f32, high: f32| {
        let corners = [Vec2::X, Vec2::Y, -Vec2::X, -Vec2::Y].map(|d| at + d * half);
        let both = corners.map(|c| [seen(ui, camera, c, 0.0), seen(ui, camera, c, high)]);
        bounds(both.as_flattened())
    };
    let mut all = Vec::new();
    let attacks = |p: &&Piece| matches!(p.mind, Mind::WindUp { .. } | Mind::Strike { .. });
    for p in world
        .pieces
        .iter()
        .filter(attacks)
        .filter(|p| p.id != about)
    {
        all.push(body(p.pos, 0.7, 2.0));
        let ways = world.ways.iter().filter(|w| w.piece == p.id);
        for w in ways.filter(|w| world.tick < w.from.saturating_add(w.ticks as u32)) {
            for leg in w.points[..(w.count as usize).min(w.points.len())].windows(2) {
                let steps = (leg[0].distance(leg[1]) * 2.0).ceil().max(1.0) as usize;
                all.extend(strip(ui, camera, [leg[0], leg[1]], w.half, 0.0, steps));
            }
        }
    }
    // The circle of a throw belongs to what is thrown, not to who throws it.
    let own = |id| id == about || now.lob.is_some_and(|l| l.load == id);
    let circles = world.circles.iter().filter(|c| !own(c.piece));
    let coming = circles.filter(|c| world.tick < c.lands);
    all.extend(coming.map(|c| circle(ui, camera, c.at, c.radius)));
    for (i, p) in world.players.iter().enumerate() {
        if i != view.me as usize && p.connected && matches!(p.stance, Stance::Down { .. }) {
            all.push(body(p.pos, 0.8, 1.0));
            all.push(circle(ui, camera, p.pos, 1.25));
        }
    }
    let open = world.offer.as_ref().and_then(|o| {
        let p = Arena::of(world.place).passages.get(o.passage as usize)?;
        Some(mouth(p, o.from_max))
    });
    if let Some([a, b]) = open {
        let steps = (a.distance(b) * 2.0).ceil().max(1.0) as usize;
        all.extend(strip(ui, camera, [a, b], 0.5, 0.0, steps));
        let (at, front) = seen(ui, camera, (a + b) * 0.5, 0.0);
        if front {
            let mark = at - vec2(0.0, 32.0);
            all.push(Rect::from_center_size(mark, vec2(34.0, 36.0)));
        }
    }
    all
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::Vec2;
    use sev_net::Phase;
    use sev_sim::{
        attack_shape, tune, AttackKind, Band, Mind, Parts, Scenario, Stance, ZombieKind,
    };

    const DT: f32 = 1.0 / 60.0;

    /// A night in which whoever is `far` metres off winds this up. Set by hand.
    fn night(attack: AttackKind, far: f32) -> View {
        let mut view = crate::demo::view("night-hud").expect("a posed view");
        let me = view.world.players[0].pos;
        view.world.pieces.truncate(1);
        let p = &mut view.world.pieces[0];
        p.kind = ZombieKind::Rammer;
        p.parts = if attack == AttackKind::Ram {
            Parts::ALL
        } else {
            Parts::ALL.without(Parts::LEGS)
        };
        p.shape = sev_sim::cut::shape_of(p.parts);
        p.pos = me + Vec2::new(0.0, far);
        let total = if attack == AttackKind::Ram {
            tune::RAM.wind
        } else {
            tune::SLAM.wind
        };
        p.mind = Mind::WindUp {
            attack,
            t: 0.1,
            total,
        };
        crate::demo::lay_lines(&mut view.world);
        view
    }

    fn said(tips: &mut Tips, view: &View) -> Option<Tip> {
        tips.follow(view, DT);
        tips.now()
    }

    fn runs(secs: f32) -> Mind {
        Mind::Strike {
            attack: AttackKind::Ram,
            t: 0.1,
            total: secs,
        }
    }

    #[test]
    fn each_is_said_once_for_three_seconds() {
        let mut tips = Tips::default();
        for (attack, tip) in [(AttackKind::Ram, Tip::Run), (AttackKind::Slam, Tip::Slam)] {
            let mut calm = night(attack, 3.0);
            calm.world.pieces[0].mind = Mind::Roam;
            assert_eq!(said(&mut tips, &calm), None);
            assert_eq!(said(&mut tips, &night(attack, 3.0)), Some(tip));
            // The wind-up is long over, the line stays for its time: about a run as long as that goes on, about a slam in any case.
            if tip == Tip::Run {
                calm.world.pieces[0].mind = runs(9.0);
            }
            let more = (0..400)
                .take_while(|_| said(&mut tips, &calm).is_some())
                .count();
            assert!((more as f32 * DT - 3.0).abs() < 0.05, "{more} pictures");
            assert_eq!(said(&mut tips, &night(attack, 3.0)), None, "never again");
        }
    }

    /// Broken off, struck, gone or without a line: as there is no run any more nothing is said of it, from the same picture on, and the next one
    /// brings it again. A run that has been run was explained, and what was said of it goes as it ends.
    #[test]
    fn a_run_that_is_called_off_was_not_explained() {
        let mut tips = Tips::default();
        let near = night(AttackKind::Ram, 6.0);
        let ends: [fn(&mut View); 4] = [
            |v| v.world.pieces[0].mind = Mind::Roam,
            |v| v.world.pieces[0].mind = Mind::Tripped { t: 0.0, total: 2.0 },
            |v| v.world.pieces.clear(),
            |v| v.world.ways.clear(),
        ];
        for (n, end) in ends.into_iter().enumerate() {
            for after in [1, 40, 83] {
                for _ in 0..after {
                    assert_eq!(said(&mut tips, &near), Some(Tip::Run), "{n}, {after}");
                }
                let mut view = night(AttackKind::Ram, 6.0);
                end(&mut view);
                assert_eq!(said(&mut tips, &view), None, "{n}, {after}");
            }
        }
        for _ in 0..80 {
            assert_eq!(said(&mut tips, &near), Some(Tip::Run));
        }
        let mut view = night(AttackKind::Ram, 6.0);
        view.world.pieces[0].mind = runs(0.6);
        for _ in 0..36 {
            assert_eq!(said(&mut tips, &view), Some(Tip::Run), "it runs");
        }
        view.world.pieces[0].mind = Mind::Recover { t: 0.0, total: 1.6 };
        assert_eq!(said(&mut tips, &view), None, "it is over");
        assert_eq!(said(&mut tips, &near), None, "never again");
    }

    /// Whoever it turns to is told as if it had just begun, for as long as anybody. For everybody else nothing begins.
    #[test]
    fn whoever_a_rammer_turns_to_is_told_from_the_beginning() {
        for me in [0, 1] {
            let mut tips = Tips::default();
            let mut view = night(AttackKind::Ram, 6.0);
            view.world.players[1] = Samurai::at(view.world.players[0].pos + Vec2::X);
            view.world.players.push(Samurai::at(Vec2::new(4.0, 1.0)));
            view.me = me;
            view.world.pieces[0].target = 2;
            for _ in 0..60 {
                assert_eq!(said(&mut tips, &view), Some(Tip::Run));
            }
            view.world.players[2].connected = false;
            view.world.pieces[0].target = 1;
            let more = (0..400)
                .take_while(|_| said(&mut tips, &view).is_some())
                .count();
            let due = if me == 1 { 3.0 } else { 2.0 };
            assert!((more as f32 * DT - due).abs() < 0.05, "{me}: {more}");
        }
    }

    #[test]
    fn only_near_by_on_ones_feet_and_while_a_night_or_an_endless_run_is_played() {
        let first = |view: &View| said(&mut Tips::default(), view);
        assert_eq!(first(&night(AttackKind::Ram, 11.9)), Some(Tip::Run));
        assert_eq!(first(&night(AttackKind::Ram, 12.1)), None);
        assert_eq!(first(&night(AttackKind::Slam, 4.9)), Some(Tip::Slam));
        assert_eq!(first(&night(AttackKind::Slam, 5.1)), None);
        assert_eq!(first(&night(AttackKind::Swat, 2.0)), None);
        let with = |change: &dyn Fn(&mut View)| {
            let mut view = night(AttackKind::Ram, 6.0);
            change(&mut view);
            first(&view)
        };
        assert_eq!(with(&|v| v.config.scenario = Scenario::Run), Some(Tip::Run));
        assert_eq!(with(&|v| v.config.scenario = Scenario::Tryout), None);
        assert_eq!(with(&|v| v.phase = Phase::Countdown(1.0)), None);
        assert_eq!(with(&|v| v.phase = Phase::Results), None);
        let lies = Stance::Down { t: 1.0 };
        assert_eq!(with(&|v| v.world.players[0].stance = lies), None);
        // The other one is down: that is no matter.
        assert_eq!(with(&|v| v.world.players[1].stance = lies), Some(Tip::Run));
    }

    /// Somebody `far` metres off winds up a throw at `spot` from your samurai, a second and a half before it is down.
    fn lob(far: f32, spot: f32) -> View {
        let mut view = crate::demo::view("night-lob").expect("a posed view");
        let me = view.world.players[0].pos;
        view.world.pieces[0].pos = me + Vec2::new(0.0, far);
        view.world.circles[0].at = me + Vec2::new(spot, 0.0);
        view.world.circles[0].lands = view.world.tick + 90;
        view
    }

    #[test]
    fn a_throw_is_explained_to_whoever_it_comes_down_on() {
        let first = |view: &View| said(&mut Tips::default(), view);
        assert_eq!(first(&lob(9.0, 0.0)), Some(Tip::Lob));
        assert_eq!(first(&lob(9.0, 1.4)), Some(Tip::Lob));
        assert_eq!(first(&lob(3.0, 1.6)), None, "it is thrown at somebody else");
        let mut bare = lob(5.0, 0.0);
        bare.world.circles.clear();
        assert_eq!(first(&bare), None);
        let (band, _) = attack_shape(AttackKind::Throw, ZombieKind::Lobber);
        assert_eq!(band, Band::All);
        assert!(!Tip::Lob.line().contains("jump") && Tip::Lob.line().contains("circle"));
    }

    /// It stays for its three seconds, though the part is down long before; never again after that. Called off, in the hand or a moment later, it goes in
    /// the same picture and comes back the next time.
    #[test]
    fn a_throw_that_is_called_off_was_not_explained() {
        let mut tips = Tips::default();
        for after in [1, 40, 85] {
            let mut view = lob(6.0, 0.3);
            for _ in 0..after {
                assert_eq!(said(&mut tips, &view), Some(Tip::Lob), "{after}");
                view.world.tick += 1;
            }
            view.world.circles.clear();
            view.world.pieces[0].mind = Mind::Tripped { t: 0.0, total: 2.0 };
            assert_eq!(said(&mut tips, &view), None, "{after}");
        }
        let mut view = lob(6.0, 0.3);
        let mut shown = 0;
        for _ in 0..400 {
            shown += u32::from(said(&mut tips, &view).is_some());
            view.world.tick += 1;
            if view
                .world
                .circles
                .first()
                .is_some_and(|c| view.world.tick >= c.lands)
            {
                view.world.circles.clear();
                view.world.pieces[0].mind = Mind::Roam;
            }
        }
        assert!((shown as f32 * DT - 3.0).abs() < 0.05, "{shown} pictures");
        assert_eq!(said(&mut tips, &lob(6.0, 0.3)), None, "never again");
    }

    /// Whoever could not be told the first time is told the next; a pause does not use the line up; and it goes as one falls.
    #[test]
    fn it_waits_for_whoever_cannot_read_it() {
        let mut tips = Tips::default();
        let near = night(AttackKind::Ram, 6.0);
        let with = |change: &dyn Fn(&mut View)| {
            let mut view = night(AttackKind::Ram, 6.0);
            change(&mut view);
            view
        };
        let fallen = with(&|v| v.world.players[0].stance = Stance::Down { t: 1.0 });
        assert_eq!(said(&mut tips, &fallen), None);
        assert_eq!(said(&mut tips, &near), Some(Tip::Run));
        let paused = with(&|v| v.phase = Phase::Paused { by: 0 });
        for _ in 0..600 {
            assert_eq!(said(&mut tips, &paused), Some(Tip::Run));
        }
        assert_eq!(said(&mut tips, &near), Some(Tip::Run));
        assert_eq!(said(&mut tips, &fallen), None);
        assert_eq!(said(&mut tips, &near), None, "it has been said");
    }

    /// Both sentences are true by the rules: nothing but stepping aside helps against a run, a slam can be jumped as well.
    #[test]
    fn what_is_said_is_true() {
        let band = |attack| attack_shape(attack, ZombieKind::Rammer).0;
        assert_eq!(band(AttackKind::Ram), Band::All);
        assert_eq!(band(AttackKind::Slam), Band::Low);
        assert!(!Tip::Run.line().contains("jump") && Tip::Run.line().contains("line"));
        assert!(Tip::Slam.line().contains("jump") && Tip::Slam.line().contains("circle"));
    }
}
