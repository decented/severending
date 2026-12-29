//! How each scenario starts.

use crate::cut::shape_of;
use crate::geom;
use crate::types::*;
use crate::Sim;
use glam::{vec2, Vec2};

impl Sim {
    pub(crate) fn set_up(&mut self) {
        match self.config.scenario {
            Scenario::Run | Scenario::Tryout if self.config.players <= 1 => self.script_gently(),
            Scenario::Run | Scenario::Tryout => self.script_run(true),
            Scenario::Night => self.script_night(),
            Scenario::FirstMinute => self.script_run(false),
            Scenario::Quiet => {
                self.add_piece(ZombieKind::Shuffler, Parts::ALL, None, vec2(0.0, -5.0), 0.0, Mind::Roam);
            }
            Scenario::Stress => self.set_up_stress(),
        }
        // Not in the Try-out, and not in the first minute, which is the same every time.
        if matches!(self.config.scenario, Scenario::Run | Scenario::Night) {
            self.let_rammers_come();
            self.let_lobbers_come();
        }
    }

    /// Twenty wholes and forty loose parts, the drum bridge open and, with two players, one waiting to be rescued.
    fn set_up_stress(&mut self) {
        const KINDS: [ZombieKind; 3] = [ZombieKind::Shuffler, ZombieKind::Sprinter, ZombieKind::Boxer];
        let split = [
            Parts::HEAD_TORSO,
            Parts::LEGS,
            Parts::ARM_L,
            Parts::PALM_L.with(Parts::FINGERS_L),
            Parts::ARM_R.with(Parts::PALM_R).with(Parts::FINGERS_R),
        ];
        let spot = |sim: &mut Sim| loop {
            let p = vec2(sim.rng.range(-12.0, 12.0), sim.rng.range(-8.0, 10.0));
            if geom::is_free(sim.arena, p, 0.5) && sim.world.players.iter().all(|s| s.pos.distance(p) > 3.0) {
                break p;
            }
        };
        for i in 0..20 {
            let pos = spot(self);
            let yaw = self.rng.range(-3.1, 3.1);
            self.add_piece(KINDS[i % 3], Parts::ALL, None, pos, yaw, Mind::Roam);
        }
        for i in 0..8 {
            let mut origin = None;
            for parts in split {
                let pos = spot(self);
                let id = self.add_piece(KINDS[i % 3], parts, origin, pos, 0.0, Mind::Roam);
                origin.get_or_insert(id);
            }
        }
        debug_assert!(self.world.pieces.iter().all(|p| p.shape == shape_of(p.parts)));
        self.start_offer(1, false);
        if let [_, b] = self.world.players.as_mut_slice() {
            b.balance = 0;
            b.stance = Stance::Down { t: 0.0 };
        }
    }

    /// Adds a piece. With no `origin` it is its own.
    pub(crate) fn add_piece(
        &mut self,
        kind: ZombieKind,
        parts: Parts,
        origin: Option<PieceId>,
        pos: Vec2,
        yaw: f32,
        mind: Mind,
    ) -> PieceId {
        let id = self.next_id;
        self.next_id += 1;
        let phase = self.rng.f32();
        let shape = shape_of(parts);
        self.world.pieces.push(Piece {
            id,
            origin: origin.unwrap_or(id),
            kind,
            legs: kind,
            shape,
            parts,
            pos: geom::collide_on(self.ground(), pos, crate::cut::radius_of(shape), false, crate::stalls::is_big(shape)),
            y: 0.0,
            vel: Vec2::ZERO,
            vy: 0.0,
            yaw,
            mind,
            aim: yaw,
            target: 0,
            phase,
            born_swing: 0,
            timer: 0.0,
            timer2: 0.0,
            homeward: false,
        });
        self.extra.push(Default::default());
        id
    }

    /// Puts a whole zombie in the arena, standing and ready. For tools and tests.
    pub fn spawn_zombie(&mut self, kind: ZombieKind, pos: Vec2, yaw: f32) -> PieceId {
        self.add_piece(kind, Parts::ALL, None, pos, yaw, Mind::Roam)
    }
}
