//! The numbers that stand for kinds, states, attacks and parts between the phones. They are written down here, once, and never come from the order
//! in which the rules list them. Whatever has no number here does not compile, and a number that stands for nothing is refused: nothing is ever
//! taken for something else.

use sev_sim::{AttackKind, Mind, Parts, ZombieKind};

/// Both directions from one list, so that they cannot disagree. Two of the same number do not compile either.
macro_rules! numbered {
    ($number:ident, $named:ident, $of:ident, $($name:ident = $n:literal),+ $(,)?) => {
        pub fn $number(value: $of) -> u32 {
            match value {
                $($of::$name => $n,)+
            }
        }
        #[deny(unreachable_patterns)]
        pub fn $named(number: u32) -> Option<$of> {
            Some(match number {
                $($n => $of::$name,)+
                _ => return None,
            })
        }
    };
}

/// Bits of a kind of zombie: all eight are taken.
pub const KIND: u32 = 3;
numbered! {
    kind_number, kind_of, ZombieKind,
    Shuffler = 0,
    Sprinter = 1,
    Boxer = 2,
    Hugger = 3,
    Drummer = 4,
    Rammer = 5,
    Stitcher = 6,
    Lobber = 7,
}

/// Bits of an attack: room for 32.
pub const ATTACK: u32 = 5;
numbered! {
    attack_number, attack_of, AttackKind,
    Swat = 0,
    Dash = 1,
    Jab = 2,
    Headbutt = 3,
    Kick = 4,
    LegCharge = 5,
    ArmSwing = 6,
    GlovePunch = 7,
    Trip = 8,
    AnkleGrab = 9,
    Mousetrap = 10,
    Spring = 11,
    Hug = 12,
    Thump = 13,
    Hop = 14,
    Ram = 15,
    Slam = 16,
    Throw = 17,
}

/// What a piece is doing, as it is told.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum State {
    Arrive,
    Roam,
    Tumble,
    Tripped,
    WindUp,
    Strike,
    Recover,
    Held,
    Drum,
    Away,
    /// On its feet and on its way home.
    Homeward,
    /// In the air: a Lobber has thrown it.
    Thrown,
}

/// Bits of a state: room for 32.
pub const STATE: u32 = 5;
numbered! {
    state_number, state_of, State,
    Arrive = 0,
    Roam = 1,
    Tumble = 2,
    Tripped = 3,
    WindUp = 4,
    Strike = 5,
    Recover = 6,
    Held = 7,
    Drum = 8,
    Away = 9,
    Homeward = 10,
    Thrown = 11,
}

impl State {
    /// Whoever is sent home while still down says so once up: only then does it look any different.
    pub fn of(mind: &Mind, homeward: bool) -> State {
        match mind {
            Mind::Arrive { .. } => State::Arrive,
            Mind::Roam if homeward => State::Homeward,
            Mind::Roam => State::Roam,
            Mind::Tumble { .. } => State::Tumble,
            Mind::Tripped { .. } => State::Tripped,
            Mind::WindUp { .. } => State::WindUp,
            Mind::Strike { .. } => State::Strike,
            Mind::Recover { .. } => State::Recover,
            Mind::Held { .. } => State::Held,
            Mind::Drum { .. } => State::Drum,
            Mind::Away { .. } => State::Away,
            Mind::Thrown { .. } => State::Thrown,
        }
    }
}

/// Bits of a set of parts: head with torso, two legs, two arms, two hands.
pub const PARTS: u32 = 7;
const HANDS: [(Parts, Parts); 2] = [
    (Parts::PALM_L, Parts::FINGERS_L),
    (Parts::PALM_R, Parts::FINGERS_R),
];
const BODY: [Parts; 5] = [
    Parts::HEAD_TORSO,
    Parts::LEG_L,
    Parts::LEG_R,
    Parts::ARM_L,
    Parts::ARM_R,
];

/// The number of these parts, and which hands lack their palm or their fingers. The rules before the hands stay whole still cut fingers off: as
/// long as they do, two bits for each hand say what the seven cannot.
pub fn parts_number(parts: Parts) -> (u32, Option<u32>) {
    let parts = parts.singly();
    let body = BODY.iter().enumerate();
    let body = body.fold(0, |n, (i, &p)| n | (parts.any(p) as u32) << i);
    let hands = HANDS.iter().enumerate();
    let (mut whole, mut split, mut is_split) = (0, 0, false);
    for (i, &(palm, fingers)) in hands {
        whole |= (parts.any(palm.with(fingers)) as u32) << (BODY.len() + i);
        split |= (parts.any(palm) as u32 | (parts.any(fingers) as u32) << 1) << (2 * i);
        is_split |= parts.any(palm) != parts.any(fingers);
    }
    (body | whole, is_split.then_some(split))
}

/// The parts of a number, always written the way the rules write them. `None` for no parts at all, or if hands said to be split are not.
pub fn parts_of(number: u32, split: Option<u32>) -> Option<Parts> {
    let mut parts = Parts(0);
    for (i, &p) in BODY.iter().enumerate() {
        if number >> i & 1 != 0 {
            parts = parts.with(p);
        }
    }
    for (i, &(palm, fingers)) in HANDS.iter().enumerate() {
        let here = number >> (BODY.len() + i) & 1 != 0;
        let which = split.map_or(if here { 3 } else { 0 }, |s| s >> (2 * i) & 3);
        if here != (which != 0) {
            return None;
        }
        if which & 1 != 0 {
            parts = parts.with(palm);
        }
        if which & 2 != 0 {
            parts = parts.with(fingers);
        }
    }
    let parts = parts.tidy();
    let sound = parts.0 != 0 && parts_number(parts) == (number, split);
    sound.then_some(parts)
}

#[cfg(test)]
mod tests {
    use super::*;
    use sev_sim::Shape;

    /// Every number below the room there is stands for one thing or for nothing, and what it stands for has just that number.
    #[test]
    fn numbers_go_both_ways_and_the_free_ones_stand_for_nothing() {
        let (mut kinds, mut attacks, mut states) = (0, 0, 0);
        for n in 0..1000 {
            if let Some(kind) = kind_of(n) {
                assert_eq!(kind_number(kind), n);
                kinds += 1;
            }
            if let Some(attack) = attack_of(n) {
                assert!(attack_number(attack) == n && n < 1 << ATTACK);
                attacks += 1;
            }
            if let Some(state) = state_of(n) {
                assert!(state_number(state) == n && n < 1 << STATE);
                states += 1;
            }
        }
        assert_eq!((kinds, attacks, states), (1 << KIND, 18, 12));
    }

    /// Events and the last blow are written by a library that counts in the order of the rules' lists. Those numbers are the same ones, so that
    /// nobody can move an entry of a list and have two phones of one version of this protocol mean different things.
    #[test]
    fn the_events_count_the_same_way() {
        let byte = |bytes: Vec<u8>| {
            assert_eq!(bytes.len(), 1);
            bytes[0] as u32
        };
        for n in 0..1 << ATTACK {
            if let Some(attack) = attack_of(n) {
                assert_eq!(byte(postcard::to_stdvec(&attack).unwrap()), n, "{attack:?}");
            }
        }
        for n in 0..1 << KIND {
            let kind = kind_of(n).expect("all are taken");
            assert_eq!(byte(postcard::to_stdvec(&kind).unwrap()), n, "{kind:?}");
        }
        let shapes = [
            Shape::Whole,
            Shape::Upper,
            Shape::Legs,
            Shape::Arm,
            Shape::Sleeve,
            Shape::Hand,
            Shape::Palm,
            Shape::Fingers,
            Shape::Leg,
        ];
        for (n, shape) in shapes.iter().enumerate() {
            assert_eq!(byte(postcard::to_stdvec(shape).unwrap()), n as u32);
        }
    }

    #[test]
    fn all_parts_come_through_and_no_others() {
        let mut seen = 0;
        for bits in 1..1u16 << 10 {
            let parts = Parts(bits);
            // Nobody has a pair of legs and a single one.
            if parts != parts.tidy() || parts.has(Parts::LEGS) && bits >> 8 != 0 {
                continue;
            }
            let (number, split) = parts_number(parts);
            assert!(number < 1 << PARTS);
            assert_eq!(parts_of(number, split), Some(parts), "{bits:#b}");
            seen += 1;
        }
        assert_eq!(seen, 4 * 128 - 1);
        assert_eq!(parts_number(Parts::ALL), (0x7f, None));
        assert_eq!(parts_of(0, None), None);
        let mut let_in = 0;
        for number in 0..1 << PARTS {
            for split in 0..16 {
                if let Some(parts) = parts_of(number, Some(split)) {
                    assert_eq!(parts_number(parts), (number, Some(split)));
                    let_in += 1;
                }
            }
            assert_eq!(parts_of(number, None).is_some(), number != 0);
        }
        assert_eq!(let_in + 127, seen);
    }
}
