//! The host's end of the guest's inputs: one is used per tick, in order, whatever the network does to them.

use crate::snapshot::InputReport;
use crate::wire::{unpack_mv, Inputs, NumberedAction};
use glam::Vec2;
use sev_sim::PlayerInput;
use std::collections::{BTreeMap, VecDeque};

/// Inputs in hand when the first one is used.
const HEAD_START: u32 = 2;
/// More than this waiting means the simulation fell behind, not that the guest is eager: skip ahead.
const TOO_MANY: u32 = 15;
/// Newest input this far behind means the guest stalled: wait for it instead of discarding all it sends.
const TOO_LATE: u32 = 6;
/// A guest that has gone quiet keeps walking this long, then stops.
const KEEP_WALKING: u32 = 15;
/// An action this late would surprise everybody. It is spent without effect.
const STALE_ACTION: u32 = 45;
const REPORT_OVER: usize = 30;

pub struct InputQueue {
    epoch: u8,
    /// The input the next tick will use. `None` until the first one arrives.
    next: Option<u32>,
    newest: u32,
    /// Each with the newest snapshot that its phone had confirmed by then.
    mvs: BTreeMap<u32, (Vec2, Option<u32>)>,
    /// The same, but only what its phone is sure to have had by then: an input that comes again beside a newer one was made before that one's snapshot
    /// may have been there.
    sure: BTreeMap<u32, Option<u32>>,
    /// The newest snapshot confirmed when the last packet came.
    before: Option<u32>,
    /// The newest snapshot confirmed so far, for the inputs that come next.
    pub confirmed: Option<u32>,
    /// The newest snapshot that its phone had when it made the input used last.
    pub seen: Option<u32>,
    /// The newest one that it is sure to have had.
    pub sure_seen: Option<u32>,
    actions: VecDeque<NumberedAction>,
    last_mv: Vec2,
    missing: u32,
    last_action: u32,
    margins: VecDeque<i32>,
}

impl InputQueue {
    pub fn new() -> InputQueue {
        InputQueue {
            epoch: 0,
            next: None,
            newest: 0,
            mvs: BTreeMap::new(),
            sure: BTreeMap::new(),
            before: None,
            confirmed: None,
            seen: None,
            sure_seen: None,
            actions: VecDeque::new(),
            last_mv: Vec2::ZERO,
            missing: 0,
            last_action: 0,
            margins: VecDeque::new(),
        }
    }

    /// The simulation starts moving: only inputs made for this epoch count.
    pub fn start(&mut self, epoch: u8) {
        *self = InputQueue {
            epoch,
            last_action: self.last_action,
            ..InputQueue::new()
        };
    }

    pub fn push(&mut self, inputs: &Inputs) {
        // Sequence numbers start at one and rise by 60 a second; the top of the range is only ever a lie.
        if inputs.epoch != self.epoch || inputs.mvs.is_empty() || inputs.newest > u32::MAX / 2 {
            return;
        }
        let newest = inputs.newest;
        if newest >= self.newest {
            let jump = match self.next {
                None => Some(newest.saturating_sub(HEAD_START)),
                Some(next) if newest > next + TOO_MANY => Some(newest - HEAD_START),
                Some(next) if newest + TOO_LATE < next => Some(newest.saturating_sub(1)),
                Some(_) => None,
            };
            if let Some(to) = jump {
                self.next = Some(to);
                self.margins.clear();
            }
            self.newest = newest;
        }
        let Some(next) = self.next else { return };
        for (back, mv) in inputs.mvs.iter().rev().enumerate() {
            let Some(seq) = newest.checked_sub(back as u32) else {
                break;
            };
            if seq >= next {
                let seen = self.confirmed;
                self.mvs.entry(seq).or_insert((unpack_mv(*mv), seen));
                let sure = if back == 0 { seen } else { self.before };
                self.sure.entry(seq).or_insert(sure);
            }
        }
        self.before = self.confirmed;
        while self.mvs.len() > 64 {
            self.mvs.pop_first();
        }
        while self.sure.len() > 64 {
            self.sure.pop_first();
        }
        for action in &inputs.actions {
            // Repeated until confirmed, always oldest first: anything up to `last_action` has been here before.
            if action.num > self.last_action && self.actions.len() < 32 {
                self.last_action = action.num;
                self.actions.push_back(*action);
            }
        }
    }

    /// The input for this tick.
    pub fn take(&mut self) -> PlayerInput {
        let Some(seq) = self.next else {
            return PlayerInput::default();
        };
        self.next = Some(seq + 1);
        match self.mvs.remove(&seq) {
            Some((mv, seen)) => {
                (self.last_mv, self.missing) = (mv, 0);
                self.seen = self.seen.max(seen);
            }
            None => {
                self.missing += 1;
                if self.missing > KEEP_WALKING {
                    self.last_mv = Vec2::ZERO;
                }
            }
        }
        while self.mvs.first_key_value().is_some_and(|(s, _)| *s < seq) {
            self.mvs.pop_first();
        }
        while let Some(sure) = self.sure.first_entry().filter(|e| *e.key() <= seq) {
            self.sure_seen = self.sure_seen.max(sure.remove());
        }
        if self.margins.len() >= REPORT_OVER {
            self.margins.pop_front();
        }
        self.margins
            .push_back((self.newest as i64 - seq as i64).clamp(-100, 100) as i32);

        while self
            .actions
            .front()
            .is_some_and(|a| a.seq + STALE_ACTION < seq)
        {
            self.actions.pop_front();
        }
        let due = self.actions.front().is_some_and(|a| a.seq <= seq);
        let action = if due { self.actions.pop_front() } else { None };
        PlayerInput {
            mv: self.last_mv,
            action: action.map(|a| a.action),
            action_num: action.map_or(0, |a| a.num),
        }
    }

    /// Movements and actions that wait.
    #[cfg(test)]
    pub fn queues(&self) -> (usize, usize) {
        (self.mvs.len(), self.actions.len())
    }

    /// The input used last, and whether it was there and not one guessed from those before.
    #[cfg(test)]
    pub fn used(&self) -> Option<(u32, bool)> {
        Some((self.next?.checked_sub(1)?, self.missing == 0))
    }

    pub fn report(&self) -> InputReport {
        InputReport {
            epoch: self.epoch,
            last_input: self.next.and_then(|n| n.checked_sub(1)),
            last_action: self.last_action,
            margin: self.margins.iter().min().copied().unwrap_or(2) as i8,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sev_sim::Action;

    fn packet(newest: u32, count: u32, actions: Vec<NumberedAction>) -> Inputs {
        Inputs {
            epoch: 0,
            newest,
            mvs: (0..count)
                .map(|i| [(newest + 1 - count + i) as u8 as i8 / 2, 0])
                .collect(),
            actions,
            have: None,
        }
    }

    #[test]
    fn each_input_is_used_once_in_order_and_repeats_fill_gaps() {
        let mut q = InputQueue::new();
        assert_eq!(q.take(), PlayerInput::default());
        q.push(&packet(10, 8, vec![]));
        for seq in 8..60u32 {
            let input = q.take();
            assert_eq!(input.mv, unpack_mv([seq as i8 / 2, 0]), "{seq}");
            assert_eq!(q.report().last_input, Some(seq));
            // Two of every three packets are lost.
            if seq % 3 == 0 {
                q.push(&packet(seq + 4, 8, vec![]));
            }
        }
        assert!(q.report().margin >= 1);
    }

    #[test]
    fn an_action_is_used_once_even_if_its_input_came_too_late() {
        let mut q = InputQueue::new();
        q.push(&packet(10, 8, vec![]));
        (0..6).for_each(|_| _ = q.take());
        let late = NumberedAction {
            num: 1,
            seq: 9,
            action: Action::Roll,
        };
        let next = NumberedAction {
            num: 2,
            seq: 15,
            action: Action::Jump,
        };
        let mut used = Vec::new();
        for i in 0..20 {
            q.push(&packet(12 + i, 8, vec![late, next]));
            let input = q.take();
            if let Some(a) = input.action {
                used.push((input.action_num, a));
            }
        }
        assert_eq!(used, [(1, Action::Roll), (2, Action::Jump)]);
        q.push(&packet(
            400,
            8,
            vec![NumberedAction {
                num: 3,
                seq: 200,
                action: Action::Roll,
            }],
        ));
        assert!(
            (0..60).all(|_| q.take().action.is_none()),
            "a stale action is spent, not used"
        );
        assert_eq!(q.report().last_action, 3);
    }

    #[test]
    fn stalls_on_either_side_do_not_add_lasting_delay() {
        let mut q = InputQueue::new();
        q.push(&packet(10, 8, vec![]));
        // The host stood still while the guest went on.
        q.push(&packet(70, 8, vec![]));
        q.take();
        assert_eq!(q.report().last_input, Some(68));
        // The guest stood still while the host went on: it stops walking, then picks up where the guest is.
        (0..100).for_each(|_| _ = q.take());
        assert_eq!(q.take().mv, Vec2::ZERO);
        q.push(&packet(71, 8, vec![]));
        q.take();
        assert_eq!(q.report().last_input, Some(70));
    }
}
