//! Who arrives, when and where, and how that answers the way the team has been playing.

use crate::nav::Field;
use crate::rng::Rng;
use crate::tune::*;
use crate::types::*;
use crate::Sim;
use glam::Vec2;

const SAMPLES: usize = 20;

/// One second of one player's behaviour.
#[derive(Clone, Copy, Debug, Default)]
struct Sample {
    outer: bool,
    narrow: bool,
}

/// Walkers coming in one behind the other through one gate.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Parade {
    pub gate: u8,
    pub left: u8,
    pub next: u32,
    /// It opens an act: the places kept for that are its own.
    pub opens: bool,
    /// Who they are, counted from the end.
    pub who: [ZombieKind; PARADE_MOST],
}

#[derive(Clone, Debug, Default)]
pub(crate) struct Director {
    /// Scripted arrivals still to come: tick, kind, gate (or any).
    pub(crate) script: Vec<(u32, ZombieKind, Option<u8>)>,
    pub(crate) next_arrival: u32,
    pub(crate) waiting: u8,
    /// A night's processions: when the next sets off, and what is left of the one coming in.
    pub(crate) next_parade: u32,
    pub(crate) parade: Option<Parade>,
    /// The last act whose opening procession has come in.
    pub(crate) opened: u8,
    /// When somebody last came in, and when somebody was last on their feet.
    pub(crate) last_arrival: u32,
    pub(crate) last_whole: u32,
    /// The gate that those who have had enough of running after somebody make for, and the way there.
    pub(crate) round_by: Option<u8>,
    pub(crate) round_way: Field,
    /// Which stalls were down when it was worked out.
    pub(crate) round_for: u8,
    /// Whether Rammers come too: in Endless and in the nights.
    pub(crate) rammers: bool,
    /// Whether Lobbers do, by dice of their own, and what those have said of the next to come.
    lobbers: Option<Rng>,
    lobber_next: Option<bool>,
    pending: Option<(Response, ZombieKind, u8)>,
    skip: bool,
    last_used: [Option<u32>; 5],
    samples: [[Sample; SAMPLES]; MAX_PLAYERS],
    current: [Sample; MAX_PLAYERS],
    apart: [f32; SAMPLES],
    at: usize,
}

pub(crate) fn secs(t: f32) -> u32 {
    (t * TICK_HZ as f32) as u32
}

/// The first of these comes beside the others, who come when they would have come without it.
fn comes_beside(kind: ZombieKind) -> bool {
    matches!(kind, ZombieKind::Rammer | ZombieKind::Lobber)
}

impl Sim {
    pub(crate) fn script_run(&mut self, jitter: bool) {
        use ZombieKind::*;
        let opening: [(f32, ZombieKind, Option<u8>); 4] = if jitter {
            let [a, b, c, d] = OPENING_RUN;
            [(a, Shuffler, None), (b, Sprinter, None), (c, Shuffler, None), (d, Sprinter, None)]
        } else {
            // The brief's first minute: a shuffler across open ground, a sprinter on the way to the gate,
            // a second shuffler by the low rail and another sprinter closing from the flank.
            let [a, b, c, d] = OPENING_FIXED;
            [(a, Shuffler, Some(0)), (b, Sprinter, Some(2)), (c, Shuffler, Some(1)), (d, Sprinter, Some(0))]
        };
        for (t, kind, gate) in opening {
            let t = if jitter { t + self.rng.range(-OPENING_JITTER, OPENING_JITTER) } else { t };
            self.director.script.push((secs(t), kind, gate));
        }
        self.director.next_arrival = secs(if jitter { STEADY_FROM_RUN } else { STEADY_FROM_FIXED });
    }

    pub(crate) fn direct(&mut self) {
        let tick = self.world.tick;
        match self.config.scenario {
            Scenario::Run | Scenario::Night | Scenario::FirstMinute | Scenario::Tryout => {}
            Scenario::Stress => return,
            Scenario::Quiet => return self.recall_wanderers(),
        }
        self.observe();
        let gentle = self.gentle();
        if self.config.adaptive && !gentle && tick.is_multiple_of(DECIDE_TICKS) {
            self.decide();
        }
        self.run_script();
        let night = self.config.scenario == Scenario::Night;
        if self.on_their_feet() > 0 {
            self.director.last_whole = self.world.score.ticks;
        }
        if night {
            self.step_night();
        } else {
            if tick >= self.director.next_arrival {
                self.next_batch(tick as f32 * DT, if gentle { GENTLE_GAP } else { 1.0 });
            }
            if self.must_come() && self.heads() < self.many().zombies {
                // Whoever is next in the script does not wait for their turn, a first Rammer or Lobber apart.
                match self.director.script.iter_mut().find(|next| !comes_beside(next.1)) {
                    Some(next) => next.0 = next.0.min(tick),
                    None => self.director.waiting = self.director.waiting.max(1),
                }
            }
        }
        while self.director.waiting > 0 {
            let arrived = if let Some((response, kind, gate)) = self.director.pending {
                let ok = self.try_arrive(kind, Some(gate), false);
                if ok {
                    self.director.pending = None;
                    self.events.push(Event::Director(response));
                }
                ok
            } else {
                let rammer = self.rammer_next();
                let walker = if night { self.tune().walkers[self.act() as usize] } else { SHUFFLERS };
                let other = if self.rng.f32() < walker { ZombieKind::Shuffler } else { ZombieKind::Sprinter };
                let other = if !rammer && self.lobber_next() { ZombieKind::Lobber } else { other };
                let gate = self.first_gate();
                let came = self.try_arrive(if rammer { ZombieKind::Rammer } else { other }, gate, false);
                if came {
                    self.director.lobber_next = None;
                }
                came
            };
            if !arrived {
                break;
            }
            self.director.waiting -= 1;
        }
    }

    /// Sends in whoever the script has due.
    pub(crate) fn run_script(&mut self) {
        let mut i = 0;
        while i < self.director.script.len() {
            let (at, kind, gate) = self.director.script[i];
            let came = at <= self.world.tick
                && match kind {
                    // The first one comes beside the others: they come when they would have come without it.
                    _ if comes_beside(kind) => self.send_in(kind, gate, false),
                    _ => self.try_arrive(kind, gate, false),
                };
            if came {
                self.director.script.remove(i);
            } else {
                i += 1;
            }
        }
    }

    /// The pace of endless, `t` seconds in: how many are to come now, and when the next. `slower` stretches the gap.
    pub(crate) fn next_batch(&mut self, t: f32, slower: f32) {
        let batch = if t > BATCHES_AFTER { 1 + self.rng.below(BATCH_MAX as usize) as u8 } else { 1 };
        self.director.waiting = (self.director.waiting + batch).min(BATCH_MAX);
        // A batch earns a longer breather.
        let gap = (GAP_START - t / GAP_RAMP).max(GAP_MIN) * (0.5 + 0.5 * batch as f32) * self.rng.range(1.0 - GAP_JITTER, 1.0 + GAP_JITTER);
        self.director.next_arrival = self.world.tick + secs(gap * slower);
    }

    /// Rammers come as well: the first after 35 to 45 s, then one in seven of those who come, and no more at a time than there may be.
    pub(crate) fn let_rammers_come(&mut self) {
        self.director.rammers = true;
        // By dice of its own: until it comes, everything is as it would be without it.
        let first = Rng::new(self.config.seed ^ 0x5a33).range(RAMMER_FIRST.0, RAMMER_FIRST.1);
        self.director.script.push((secs(first), ZombieKind::Rammer, None));
    }

    /// For tools and tests that are about the others: no Rammer comes in this run. Before its first tick, everything else is as if there were none.
    pub fn keep_rammers_out(&mut self) {
        self.director.rammers = false;
        self.director.script.retain(|next| next.1 != ZombieKind::Rammer);
    }

    /// Lobbers come as well, at the fair and in the Bathhouse: the first after 60 to 75 s, then one in eight, and no more at a time than there may be.
    pub(crate) fn let_lobbers_come(&mut self) {
        if !matches!(self.config.place, Place::Fair | Place::Bath) {
            return;
        }
        let mut dice = Rng::new(self.config.seed ^ 0x10bb);
        let first = dice.range(LOBBER_FIRST.0, LOBBER_FIRST.1);
        self.director.lobbers = Some(dice);
        self.director.script.push((secs(first), ZombieKind::Lobber, None));
    }

    /// The same for Lobbers.
    pub fn keep_lobbers_out(&mut self) {
        self.director.lobbers = None;
        self.director.script.retain(|next| next.1 != ZombieKind::Lobber);
    }

    /// Whether the next single is to be a Lobber: not before the first has come as it should. It is thrown for once for each who comes, however long they
    /// have to wait for a gate.
    fn lobber_next(&mut self) -> bool {
        let awaited = self.director.script.iter().any(|next| next.1 == ZombieKind::Lobber);
        let Some(dice) = self.director.lobbers.as_mut().filter(|_| !awaited) else { return false };
        let is_one = *self.director.lobber_next.get_or_insert_with(|| dice.f32() < LOBBER_SHARE);
        is_one && self.lobbers_up() < self.lobbers_most()
    }

    /// Whether the next single is to be a Rammer: not before the first has come as it should.
    fn rammer_next(&mut self) -> bool {
        let awaited = self.director.script.iter().any(|next| next.1 == ZombieKind::Rammer);
        self.director.rammers && !awaited && self.rng.f32() < RAMMER_SHARE && self.rammers_up() < self.many().rammers
    }

    /// Gate nearest `want` that is far enough from every player.
    fn gate_near(&self, want: Vec2) -> Option<u8> {
        let mut best: Option<(u8, f32)> = None;
        for (i, g) in self.arena.spawns.iter().enumerate() {
            let d = g.pos.distance_squared(want);
            if self.gate_open(i) && best.is_none_or(|b| d < b.1) {
                best = Some((i as u8, d));
            }
        }
        best.map(|b| b.0)
    }

    /// Every samurai but those whose phones are missing from a run of three or four.
    pub(crate) fn here(&self) -> impl Iterator<Item = &Samurai> {
        self.world.players.iter().filter(|s| !matches!(s.stance, Stance::Away { .. }))
    }

    pub(crate) fn gate_open(&self, gate: usize) -> bool {
        // The rest of a procession is no surprise to anybody: only standing right in the gate turns it away.
        let walking_in = self.director.parade.is_some_and(|p| p.gate as usize == gate);
        self.clear_of(gate) >= if walking_in { PARADE_MIN_DIST } else { ARRIVE_MIN_DIST }
    }

    /// How far the nearest samurai is from a gate.
    pub(crate) fn clear_of(&self, gate: usize) -> f32 {
        let at = self.arena.spawns[gate].pos;
        self.here().map(|s| s.pos.distance(at)).fold(f32::MAX, f32::min)
    }

    /// Sends a zombie through a gate, `opens` if as one of a procession that opens an act. False, with nothing changed, at a cap or with no gate free.
    /// The next is counted from this one.
    pub(crate) fn try_arrive(&mut self, kind: ZombieKind, gate: Option<u8>, opens: bool) -> bool {
        let came = self.send_in(kind, gate, opens);
        if came && self.config.scenario == Scenario::Night {
            self.somebody_came();
        } else if came {
            (self.director.last_arrival, self.director.last_whole) = (self.world.score.ticks, self.world.score.ticks);
        }
        came
    }

    /// The same, with the clock of arrivals left as it is.
    fn send_in(&mut self, kind: ZombieKind, gate: Option<u8>, opens: bool) -> bool {
        let night = self.config.scenario == Scenario::Night;
        let full = self.on_their_feet() >= self.many().wholes || self.heads() >= self.newcomers_stop(opens);
        // With the fair nearly full in a night, one of the same kind who had fallen far behind goes round and comes in again. Quite full, anyone.
        let round = if night && (full || self.packed()) { self.straggler(kind) } else { None };
        let round = round.filter(|&i| full || self.world.pieces[i].kind == kind);
        if full && round.is_none() {
            return false;
        }
        let gate = match gate {
            Some(g) if self.gate_open(g as usize) => g,
            _ => {
                let n = self.arena.spawns.len();
                let start = self.rng.below(n);
                match (0..n).map(|k| (start + k) % n).find(|&g| self.gate_open(g)) {
                    Some(g) => g as u8,
                    None => return false,
                }
            }
        };
        if let Some(i) = round {
            self.come_in_again(i, gate);
        } else {
            let spawn = &self.arena.spawns[gate as usize];
            let (pos, yaw) = (spawn.pos, crate::geom::yaw_of(spawn.facing));
            let id = self.add_piece(kind, Parts::ALL, None, pos, yaw, Mind::Arrive { t: 0.0 });
            self.events.push(Event::Arrive { piece: id, kind, spawn: gate });
            self.jam.fresh = self.world.tick;
        }
        true
    }

    /// The quiet fair's one shuffler walks back in through a gate if it gets far away.
    fn recall_wanderers(&mut self) {
        for i in 0..self.world.pieces.len() {
            let p = &self.world.pieces[i];
            if p.shape != Shape::Whole
                || p.mind != Mind::Roam
                || self.world.players.iter().any(|s| s.pos.distance(p.pos) < self.arena.wander_limit())
            {
                continue;
            }
            let near = self.world.players.first().map_or(Vec2::ZERO, |s| s.pos);
            if let Some(g) = self.gate_near(near) {
                self.come_in_again(i, g);
            }
        }
    }

    fn come_in_again(&mut self, i: usize, gate: u8) {
        let spawn = &self.arena.spawns[gate as usize];
        let p = &mut self.world.pieces[i];
        p.pos = spawn.pos;
        p.yaw = crate::geom::yaw_of(spawn.facing);
        p.mind = Mind::Arrive { t: 0.0 };
        self.extra[i].off = false;
        self.events.push(Event::Arrive { piece: p.id, kind: p.kind, spawn: gate });
    }

    /// Those on their feet whom nobody has on the screen, with how far they are from the nearest samurai. A building hides no one: everything
    /// is seen from above.
    pub(crate) fn stragglers(&self) -> impl Iterator<Item = (usize, f32)> + '_ {
        let far = |p: &Piece| self.here().map(|s| s.pos.distance(p.pos)).fold(f32::MAX, f32::min);
        let some = self.world.pieces.iter().enumerate().filter(|(_, p)| p.shape == Shape::Whole && p.mind == Mind::Roam);
        // Somebody with their arms full stays with what they are about.
        let some = some.filter(|(_, p)| !self.has_errand(p.id));
        some.map(move |(i, p)| (i, far(p))).filter(|s| s.1 > STRAGGLER)
    }

    /// The furthest of them, of this kind if there is one.
    fn straggler(&self, kind: ZombieKind) -> Option<usize> {
        let rank = |s: &(usize, f32)| s.1 + if self.world.pieces[s.0].kind == kind { 1000.0 } else { 0.0 };
        self.stragglers().max_by(|a, b| rank(a).total_cmp(&rank(b))).map(|s| s.0)
    }

    fn observe(&mut self) {
        if !self.world.tick.is_multiple_of(TICK_HZ) {
            return;
        }
        let d = &mut self.director;
        for (k, s) in self.world.players.iter().enumerate() {
            let mut sample = std::mem::take(&mut d.current[k]);
            let outer = self.arena.outer();
            sample.outer = s.vel.length() > OUTER_SPEED && (s.pos.x.abs() > outer.x || s.pos.y.abs() > outer.y);
            sample.narrow = self.arena.passages.iter().any(|p| s.pos.cmpge(p.min).all() && s.pos.cmple(p.max).all());
            d.samples[k][d.at] = sample;
        }
        d.apart[d.at] = match self.world.players.as_slice() {
            [_] => 0.0,
            [a, b] => a.pos.distance(b.pos),
            // Of three or four, the two who are furthest apart.
            all => {
                let here = |s: &&Samurai| s.connected;
                let pairs = all.iter().filter(here).flat_map(|a| all.iter().filter(here).map(|b| a.pos.distance(b.pos)));
                pairs.fold(0.0, f32::max)
            }
        };
        d.at = (d.at + 1) % SAMPLES;
    }

    /// The response to the last twenty seconds, and where its newcomer should appear.
    fn read_play(&self) -> Option<(Response, ZombieKind, u8)> {
        let d = &self.director;
        let down = |s: &Samurai| matches!(s.stance, Stance::Down { .. });
        // A friend running to a rescue is not a habit to punish.
        let rescuing = self.world.players.iter().any(down);
        if rescuing {
            return None;
        }
        let players = self.world.players.iter().enumerate().filter(|(_, s)| s.connected);
        let fresh = |r: Response| self.act_allows(r) && d.last_used[r as usize].is_none_or(|t| self.world.tick >= t + REPEAT_BLOCK_TICKS);
        for (k, s) in players.clone() {
            let outer = d.samples[k].iter().filter(|x| x.outer).count();
            if outer as f32 >= SAMPLES as f32 * OUTER_SHARE && fresh(Response::SprinterAhead) {
                let gate = self.gate_near(s.pos + s.vel.normalize_or_zero() * INTERCEPT_AHEAD)?;
                return Some((Response::SprinterAhead, ZombieKind::Sprinter, gate));
            }
        }
        for (k, s) in players.clone() {
            let narrow = d.samples[k].iter().filter(|x| x.narrow).count();
            if narrow as f32 >= SAMPLES as f32 * NARROW_SHARE && fresh(Response::LaneSprinter) {
                let gate = self.gate_near(s.pos)?;
                return Some((Response::LaneSprinter, ZombieKind::Sprinter, gate));
            }
        }
        let apart = d.apart.iter().sum::<f32>() / SAMPLES as f32;
        if apart > SPLIT_UP && fresh(Response::WalkersBothWays) {
            let gate = self.gate_near(self.world.players[0].pos)?;
            return Some((Response::WalkersBothWays, ZombieKind::Shuffler, gate));
        }
        None
    }

    fn decide(&mut self) {
        let tick = self.world.tick;
        if self.knockdown_tick.is_some_and(|t| tick - t <= DECIDE_TICKS) && !self.director.skip {
            self.director.skip = true;
            self.director.pending = None;
            self.director.last_used[Response::Mercy as usize] = Some(tick);
            self.events.push(Event::Director(Response::Mercy));
            self.knockdown_tick = None;
            return;
        }
        self.director.skip = false;
        if let Some((response, kind, gate)) = self.read_play() {
            self.director.last_used[response as usize] = Some(tick);
            self.director.pending = Some((response, kind, gate));
            if response == Response::WalkersBothWays {
                // The second walker heads for the other player.
                let lead = self.world.players[0].pos;
                let other = match self.world.players.as_slice() {
                    [_, b] => Some(b.pos),
                    all => all.iter().filter(|s| s.connected).map(|s| s.pos).max_by(|a, b| a.distance(lead).total_cmp(&b.distance(lead))),
                };
                if let Some(other) = other.and_then(|at| self.gate_near(at)) {
                    self.director.script.push((tick, ZombieKind::Shuffler, Some(other)));
                }
            }
        }
    }
}
