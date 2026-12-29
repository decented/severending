//! Sessions: practice, host and guest behind one [`Session`]. See `docs/SPEC.md`.
//!
//! The app calls [`Session::update`] once per frame and draws [`Session::view`]. It never touches a socket or a `Sim`.

pub mod frame;
pub mod link;
mod moved;

mod ahead;
mod among;
mod blend;
mod channel;
mod eyes;
mod guest;
mod host;
mod inputs;
mod lan;
mod late;
mod numbers;
mod predict;
mod record;
mod remote;
mod replica;
mod round;
mod rules;
mod session;
mod snapshot;
mod steady;
#[cfg(test)]
mod tests;
mod wire;

pub use lan::{set_socket_binder, WifiBrowser};
pub use predict::Drift;
pub use session::{Connect, Session, Stats};

use sev_sim::{RunConfig, World};

/// A guest identity made up on the spot: no account, nothing stored but the last name used.
#[derive(Clone, PartialEq, Eq, Debug, serde::Serialize, serde::Deserialize)]
pub struct Guest {
    /// At most 16 characters.
    pub name: String,
    /// Index into the app's crest list.
    pub crest: u8,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, serde::Serialize, serde::Deserialize)]
pub enum Carrier {
    Wifi,
    Bluetooth,
}

/// A nearby room, as shown on the Join screen.
#[derive(Clone, PartialEq, Debug)]
pub struct Room {
    /// Opaque: pass the room back to [`Session::join_wifi`].
    pub id: String,
    pub host: Guest,
    pub players: u8,
    pub max_players: u8,
    /// In the middle of a run, or about to be. Whoever knocks now gets in at the next break.
    pub playing: bool,
    pub carrier: Carrier,
}

#[derive(Clone, PartialEq, Debug)]
pub struct Seat {
    pub guest: Guest,
    pub ready: bool,
    pub connected: bool,
    /// Left, or missing for so long that the run goes on without them for good. The seat stays until the room is a lobby again.
    pub gone: bool,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Phase {
    /// Guest only: reaching the host.
    Connecting,
    Lobby,
    /// Everyone is ready: seconds left.
    Countdown(f32),
    Playing,
    /// Agreed pause, asked for by this seat.
    Paused {
        by: u8,
    },
    /// A phone dropped out: seconds left in the 10 s window. The simulation is stopped. The host only waits in a run that began with two:
    /// with three or four it goes on, and the seat shows as not connected.
    Waiting {
        seat: u8,
        left: f32,
    },
    /// Shared 3 s countdown back into the run.
    Resuming(f32),
    Results,
    /// The reconnect window ran out. The last agreed result is still in `view().world.score`, never counted as a completed run.
    Interrupted,
    /// Host left, refused us, or could not be reached.
    Closed(Closed),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, serde::Serialize, serde::Deserialize)]
pub enum Closed {
    HostLeft,
    RoomFull,
    /// The host has taken this phone's seat away, and will not have it back in this room.
    Removed,
    WrongVersion,
    Unreachable,
    Left,
}

/// What to draw this frame.
#[derive(Clone)]
pub struct View {
    /// Local samurai predicted, everything else interpolated about 100 ms back (on the host: the sim itself, blended between ticks).
    pub world: World,
    pub config: RunConfig,
    pub seats: Vec<Seat>,
    /// Which player this phone controls.
    pub me: u8,
    pub phase: Phase,
    /// Round trip in milliseconds, if there is a partner. On the host the longest of them.
    pub rtt_ms: Option<u32>,
    /// Host only: everybody else is gone. With one partner: said goodbye, rather than dropped out.
    pub partner_left: bool,
}
