//! The seam to `sev-sim`. Sessions only use the simulation through this, so tests can put a scripted one in its place.

use sev_sim::{
    Body, Event, Ground, PlayerInput, RunConfig, Samurai, Sight, Sim, World, MAX_PLAYERS,
};

pub trait Run: Send {
    fn step(&mut self, inputs: &[PlayerInput]);
    fn world(&self) -> &World;
    fn events(&self) -> &[Event];
    /// Only in a run that began with three or four: this player's phone is missing, or back.
    fn set_here(&mut self, player: u8, here: bool);
    /// By how many ticks this player sees everything later than the host does.
    fn set_late(&mut self, player: u8, ticks: u8);
    /// The same without a limit, and what this player had seen when they made the input used in the coming tick.
    fn set_sight(&mut self, _player: u8, _late: u8, _sight: Option<Sight>) {}
    /// How far each samurai was moved in the last tick so that nobody is left in anybody.
    fn made_room(&self) -> [f32; MAX_PLAYERS] {
        [0.0; MAX_PLAYERS]
    }
}

#[derive(Clone, Copy)]
pub struct Rules {
    pub new_run: fn(RunConfig) -> Box<dyn Run>,
    /// A tick of one samurai among the bodies near it.
    pub step_samurai: fn(&mut Samurai, &PlayerInput, Ground, &mut [Body], &mut Vec<Event>, u8),
    /// After everybody has moved: room is made, as far as that goes without a search for it.
    pub give_way: fn(Ground, &mut [Samurai], &mut [Body]),
}

impl Run for Sim {
    fn step(&mut self, inputs: &[PlayerInput]) {
        Sim::step(self, inputs);
    }
    fn world(&self) -> &World {
        Sim::world(self)
    }
    fn events(&self) -> &[Event] {
        Sim::events(self)
    }
    fn set_here(&mut self, player: u8, here: bool) {
        Sim::set_here(self, player, here);
    }
    fn set_late(&mut self, player: u8, ticks: u8) {
        Sim::set_late(self, player as usize, ticks);
    }
    fn set_sight(&mut self, player: u8, late: u8, sight: Option<Sight>) {
        Sim::set_sight(self, player as usize, late, sight);
    }
    fn made_room(&self) -> [f32; MAX_PLAYERS] {
        *Sim::made_room(self)
    }
}

pub const REAL: Rules = Rules {
    new_run: |config| Box::new(Sim::new(config)),
    step_samurai: sev_sim::step_among,
    give_way: sev_sim::bodies::give_way,
};
