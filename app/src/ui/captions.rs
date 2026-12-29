//! Words for what can be heard, with an arrow to where it comes from. Off unless asked for.

use super::hud::{project, thumb_areas};
use super::*;
use egui::{pos2, vec2, Align2, Rect};
use glam::{Vec2, Vec3};
use sev_audio::Sfx;
use sev_net::View;
use sev_render::Camera;
use sev_sim::{Arena, AttackKind, Event, Shape, Stall};

const SECS: f32 = 2.5;
/// Never more than this many at once.
pub const MOST: usize = 2;
/// A wind-up further off than this is nobody's business yet.
const NEAR: f32 = 6.0;
/// Something is thrown from up to nine metres off, and whoever throws takes a step or two before.
const THROW_NEAR: f32 = sev_sim::tune::THROW.range + 2.0;
/// Whatever has a line on the floor comes from further: a Rammer sets off from up to so far away. Off the walls it comes from any side.
const LINE_NEAR: f32 = 11.0;

/// From how far away a wind-up is worth words.
fn near(attack: AttackKind) -> f32 {
    if sev_sim::is_charge(attack) {
        LINE_NEAR
    } else {
        NEAR
    }
}

#[derive(Clone, PartialEq, Debug)]
pub struct Caption {
    pub text: String,
    /// Where on the ground it comes from.
    pub at: Option<Vec2>,
    pub age: f32,
}

#[derive(Default)]
pub struct Captions {
    pub list: Vec<Caption>,
    /// Where the last frame drew them.
    pub drawn: std::cell::RefCell<Vec<Rect>>,
}

impl Captions {
    pub fn clear(&mut self) {
        self.list.clear();
    }

    pub fn tick(&mut self, dt: f32) {
        for c in &mut self.list {
            c.age += dt;
        }
        self.list.retain(|c| c.age < SECS);
    }

    /// Say it, or keep saying it. The oldest makes way.
    pub fn say(&mut self, text: impl Into<String>, at: Option<Vec2>) {
        let text = text.into();
        if let Some(c) = self.list.iter_mut().find(|c| c.text == text) {
            (c.at, c.age) = (at, 0.0);
            return;
        }
        if self.list.len() >= MOST {
            self.list.remove(0);
        }
        self.list.push(Caption { text, at, age: 0.0 });
    }

    /// What this frame's events and sounds have to say to whoever cannot hear them.
    pub fn hear(&mut self, view: &View, events: &[Event], sounds: &[Sfx]) {
        let me = view.me as usize;
        let world = &view.world;
        let Some(mine) = world.players.get(me) else {
            return;
        };
        let who = |id| world.pieces.iter().find(|p| p.id == id);
        let piece = |id| who(id).map(|p| p.pos);
        for e in events {
            match *e {
                Event::WindUp { piece: id, attack } => {
                    let facing = Vec2::new(mine.yaw.sin(), mine.yaw.cos());
                    if let Some(p) = who(id) {
                        let at = p.pos;
                        let to = at - mine.pos;
                        if sev_sim::charge_of(p, world.ground()).is_some() {
                            if to.length() < LINE_NEAR {
                                let text = if p.shape == Shape::Leg {
                                    "A leg is about to leap"
                                } else {
                                    "Legs are about to charge"
                                };
                                self.say(text, Some(at));
                            }
                        } else if attack == AttackKind::Throw {
                            // From whichever side: it comes down on you from above, and the call is heard before that.
                            if to.length() < THROW_NEAR {
                                self.say("A Lobber is about to throw", Some(at));
                            }
                        } else if to.length() < near(attack)
                            && to.normalize_or_zero().dot(facing) < -0.25
                        {
                            let text = match (attack, p.shape) {
                                (AttackKind::Ram, Shape::Whole) => "A Rammer is about to charge",
                                (AttackKind::Ram, _) => "Rammer legs are about to charge",
                                (AttackKind::Slam, _) => "The ground is about to shake",
                                _ => "Attack coming from behind",
                            };
                            self.say(text, Some(at));
                        }
                    }
                }
                Event::Down { player } if player as usize != me => {
                    let name = view
                        .seats
                        .get(player as usize)
                        .map_or("Your partner", |s| s.guest.name.as_str());
                    let at = world.players.get(player as usize).map(|s| s.pos);
                    self.say(format!("{name} is down"), at);
                }
                _ => {}
            }
        }
        let arena = Arena::of(view.config.place);
        let bell = Some(Vec2::new(arena.bell[0], arena.bell[2]));
        for sfx in sounds {
            match sfx {
                // Only a gate that can be heard is worth a line: somebody comes through one all night long.
                Sfx::Arrive => {
                    let at = events.iter().find_map(|e| match e {
                        Event::Arrive { piece: id, .. } => piece(*id),
                        _ => None,
                    });
                    self.say("A gate opens", at);
                }
                Sfx::BellOpen => self.say("Bell: a crossing opens", bell),
                Sfx::NightBell => self.say("The night bell rings", bell),
                Sfx::BellStruck => self.say("The great bell rings", bell),
                Sfx::TrainHorn => self.say("Train horn: get ready to roll", None),
                Sfx::StallCrack | Sfx::StallCrash => {
                    let at = world
                        .stalls
                        .iter()
                        .zip(&arena.stalls)
                        .find(|(s, _)| matches!(s, Stall::Falling { .. }))
                        .map(|(_, spot)| spot.post);
                    self.say("A stall is falling", at);
                }
                _ => {}
            }
        }
    }

    /// Low and in the middle, between the thumbs. Returns where each one went.
    pub fn draw(&self, ui: &Ui, camera: &Camera, me: Vec2) {
        let safe = ui.safe;
        let [left, right] = thumb_areas(safe);
        let widest = right.left() - left.right() - 12.0;
        let cx = safe.center().x;
        let mut bottom = safe.bottom() - 6.0;
        let mut drawn = Vec::new();
        for c in self.list.iter().rev() {
            let font = fit(&ui.p, &c.text, bold(14.0), widest - 44.0);
            let w = width_of(&ui.p, &c.text, &font) + if c.at.is_some() { 44.0 } else { 20.0 };
            let h = font.size + 10.0;
            let pill = Rect::from_min_size(pos2(cx - w * 0.5, bottom - h), vec2(w, h));
            bottom = pill.top() - 4.0;
            ui.p.rect_filled(pill, 8.0, alpha(Palette::INK, 0.9));
            let mut x = pill.left() + 10.0;
            if let Some(at) = c.at {
                arrow(
                    ui,
                    pos2(x + 8.0, pill.center().y),
                    towards(camera, ui.screen, me, at),
                );
                x += 24.0;
            }
            text(
                &ui.p,
                pos2(x, pill.center().y),
                Align2::LEFT_CENTER,
                &c.text,
                font,
                Palette::CREAM,
            );
            drawn.push(pill);
        }
        self.drawn.replace(drawn);
    }
}

/// The way from your samurai to there, on screen.
pub fn towards(camera: &Camera, screen: Rect, me: Vec2, at: Vec2) -> egui::Vec2 {
    let ground = |p: Vec2| project(camera, screen, Vec3::new(p.x, 1.0, p.y));
    let (a, _) = ground(me);
    let (b, front) = ground(at);
    let d = if front { b - a } else { a - b };
    if d.length() < 1.0 {
        vec2(0.0, 1.0)
    } else {
        d.normalized()
    }
}

fn arrow(ui: &Ui, c: egui::Pos2, d: egui::Vec2) {
    let n = vec2(-d.y, d.x);
    poly(
        &ui.p,
        vec![
            c + d * 8.0,
            c - d * 6.0 + n * 7.0,
            c - d * 2.0,
            c - d * 6.0 - n * 7.0,
        ],
        Palette::AMBER,
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    fn heard(view: &View, events: &[Event], sounds: &[Sfx]) -> Vec<String> {
        let mut c = Captions::default();
        c.hear(view, events, sounds);
        c.list.into_iter().map(|c| c.text).collect()
    }

    #[test]
    fn what_is_heard_is_written() {
        let mut view = crate::demo::view("night-hud").expect("a posed view");
        view.world.players[0].yaw = 0.0;
        view.world.players[0].pos = Vec2::ZERO;
        view.world.pieces[0].pos = Vec2::new(0.0, -2.0);
        view.world.pieces[1].pos = Vec2::new(0.0, 2.0);
        let wind = |i: usize| Event::WindUp {
            piece: view.world.pieces[i].id,
            attack: sev_sim::AttackKind::Jab,
        };
        assert_eq!(heard(&view, &[wind(0)], &[]), ["Attack coming from behind"]);
        assert!(heard(&view, &[wind(1)], &[]).is_empty(), "that one is seen");
        let name = &view.seats[1].guest.name;
        assert_eq!(
            heard(&view, &[Event::Down { player: 1 }], &[]),
            [format!("{name} is down")]
        );
        assert!(heard(&view, &[Event::Down { player: 0 }], &[]).is_empty());
        assert_eq!(
            heard(&view, &[], &[Sfx::BellOpen, Sfx::StallCrack]),
            ["Bell: a crossing opens", "A stall is falling"]
        );
        assert!(heard(&view, &[], &[Sfx::Swing, Sfx::Moan]).is_empty());
    }

    #[test]
    fn whoever_comes_off_the_walls_is_announced_from_any_side() {
        use sev_sim::{tune, AttackKind, Mind, Parts};
        let mut view = crate::demo::view("night-hud").expect("a posed view");
        view.world.players[0].yaw = 0.0;
        view.world.players[0].pos = Vec2::ZERO;
        let mut said = |parts, attack, total, z: f32| {
            let p = &mut view.world.pieces[0];
            (p.parts, p.shape) = (parts, sev_sim::cut::shape_of(parts));
            (p.pos, p.timer, p.timer2) = (Vec2::new(0.0, z), 0.0, z);
            p.mind = Mind::WindUp {
                attack,
                t: 0.0,
                total,
            };
            let piece = p.id;
            let mut c = Captions::default();
            c.hear(&view, &[Event::WindUp { piece, attack }], &[]);
            c.list
        };
        let hop = said(Parts::LEG_L, AttackKind::Hop, tune::HOP.wind, 4.0);
        assert_eq!(hop[0].text, "A leg is about to leap");
        assert_eq!(hop[0].at, Some(Vec2::new(0.0, 4.0)), "with its arrow");
        let crooked = tune::CROOKED_CHARGE.wind;
        let pair = said(Parts::LEGS, AttackKind::LegCharge, crooked, 8.0);
        assert_eq!(pair[0].text, "Legs are about to charge");
        assert!(said(Parts::LEGS, AttackKind::LegCharge, crooked, 12.0).is_empty());
        // A line on the floor comes from further than a fist, and from behind there are words for it.
        let ram = tune::RAM.wind;
        let mut far = |attack, total, z| said(Parts::ALL, attack, total, z).len();
        assert_eq!(far(AttackKind::Ram, ram, -9.0), 1);
        assert_eq!(far(AttackKind::Ram, ram, 9.0), 0, "that one is seen");
        assert_eq!(far(AttackKind::Ram, ram, -12.0), 0);
        assert_eq!(far(AttackKind::Swat, tune::SWAT.wind, -9.0), 0);
        // And they say what it is.
        let ram = said(Parts::ALL, AttackKind::Ram, ram, -9.0);
        assert_eq!(ram[0].text, "A Rammer is about to charge");
        let legs = said(Parts::LEGS, AttackKind::Ram, tune::LEG_RAM.wind, -5.0);
        assert_eq!(legs[0].text, "Rammer legs are about to charge");
        let half = Parts::ALL.without(Parts::LEGS);
        let slam = said(half, AttackKind::Slam, tune::SLAM.wind, -2.0);
        assert_eq!(slam[0].text, "The ground is about to shake");
        // A leg that trips is like anybody else.
        let trip = said(Parts::LEG_R, AttackKind::Trip, tune::LEG_TRIP.wind, -1.0);
        assert_eq!(trip[0].text, "Attack coming from behind");
    }

    #[test]
    fn a_throw_is_announced_from_any_side_with_the_way_to_who_throws() {
        let view = crate::demo::view("night-lob").expect("a posed view");
        let me = view.world.players[0].pos;
        let throws = Event::WindUp {
            piece: 1,
            attack: AttackKind::Throw,
        };
        for (at, words) in [
            (Vec2::new(0.0, -9.5), 1),
            (Vec2::new(0.0, 9.5), 1),
            (Vec2::new(8.0, 0.0), 1),
            (Vec2::new(0.0, 11.5), 0),
        ] {
            let mut view = view.clone();
            view.world.pieces[0].pos = me + at;
            let mut c = Captions::default();
            c.hear(&view, &[throws], &[]);
            assert_eq!(c.list.len(), words, "{at}");
            if let Some(said) = c.list.first() {
                assert_eq!(said.text, "A Lobber is about to throw");
                assert_eq!(said.at, Some(me + at));
            }
        }
    }

    #[test]
    fn a_gate_nobody_can_hear_is_not_announced() {
        let view = crate::demo::view("night-hud").expect("a posed view");
        let arrive = Event::Arrive {
            piece: view.world.pieces[2].id,
            kind: sev_sim::ZombieKind::Boxer,
            spawn: 0,
        };
        assert!(heard(&view, &[arrive], &[]).is_empty());
        assert_eq!(heard(&view, &[arrive], &[Sfx::Arrive]), ["A gate opens"]);
    }

    #[test]
    fn two_at_most_and_none_said_twice() {
        let mut c = Captions::default();
        c.say("one", None);
        c.say("two", None);
        c.tick(1.0);
        c.say("two", None);
        assert_eq!(c.list.len(), 2);
        c.say("three", None);
        let said: Vec<_> = c.list.iter().map(|c| c.text.as_str()).collect();
        assert_eq!(said, ["two", "three"]);
        c.tick(SECS);
        assert!(c.list.is_empty());
    }
}
