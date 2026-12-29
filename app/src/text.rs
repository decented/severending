//! Words the game says.

use sev_net::Seat;
use sev_sim::{AttackKind, End, FinalBlow, Shape, ZombieKind};

pub fn clock(seconds: u32) -> String {
    format!("{}:{:02}", seconds / 60, seconds % 60)
}

pub const NO_BLOW: &str = "Nobody is quite sure what happened.";

/// The line under the numbers on the results screen.
pub fn ending(end: &End, me: u8, seats: &[Seat]) -> String {
    match end {
        End::Fell(b) => final_blow(b, me, seats),
        End::Bell => "The bell rang. They lost interest.".into(),
    }
}

/// The same in the Try-out, where loose legs run on by themselves.
pub fn tryout_ending(end: &End, me: u8, seats: &[Seat]) -> String {
    match end {
        End::Fell(b) if (b.shape, b.attack) == (Shape::Legs, AttackKind::LegCharge) => {
            "A pair of sprinter legs went straight through you. Nobody was steering.".into()
        }
        _ => ending(end, me, seats),
    }
}

/// Who landed the last blow, told drily.
pub fn final_blow(b: &FinalBlow, me: u8, seats: &[Seat]) -> String {
    let who = if b.player == me {
        "you".to_string()
    } else {
        seats
            .get(b.player as usize)
            .map(|s| s.guest.name.clone())
            .unwrap_or_else(|| "your partner".into())
    };
    let kind = match b.kind {
        ZombieKind::Shuffler => "shuffler",
        ZombieKind::Sprinter => "sprinter",
        ZombieKind::Boxer => "boxer",
        ZombieKind::Hugger => "hugger",
        ZombieKind::Drummer => "drummer",
        ZombieKind::Rammer => "rammer",
        ZombieKind::Stitcher => "stitcher",
        ZombieKind::Lobber => "lobber",
    };
    use AttackKind as A;
    match (b.shape, b.attack) {
        // What is thrown does not fight: it is no hand by the ankle, and no arm that travels alone.
        (Shape::Hand, A::Throw) => format!("A lobber threw {who} a hand. Overarm."),
        (_, A::Throw) => {
            format!("A lobber threw an arm at {who}. Somebody will want it back.")
        }
        (Shape::Hand, A::GlovePunch) => {
            format!("A boxing glove with no boxer in it floored {who}.")
        }
        (Shape::Hand, _) => format!("A single {kind} hand got {who} by the ankle. Just the hand."),
        (Shape::Palm, _) => {
            format!("A {kind}'s palm, lying very still, caught {who} like a mousetrap.")
        }
        (Shape::Fingers, _) => {
            let whose = if b.player == me { "your" } else { "their" };
            format!("Four {kind} fingers flicked {who} off {whose} feet. Four.")
        }
        (Shape::Sleeve, _) => format!("An arm with no hand on it tripped {who} up. No hands."),
        (Shape::Arm, A::GlovePunch) => {
            format!("A boxer's arm lunged at {who} on its own. It seemed pleased.")
        }
        (Shape::Arm, _) => {
            format!("A {kind}'s arm, travelling alone, had the last word with {who}.")
        }
        (Shape::Legs, A::LegCharge) => format!("Half a sprinter, the bottom half, ran {who} over."),
        (Shape::Legs, A::Ram) => {
            format!("A rammer's legs ran {who} over. They didn't need the rest.")
        }
        (Shape::Legs, _) => {
            format!("A pair of {kind} legs kicked {who}. They had nothing else to do.")
        }
        (Shape::Leg, A::Hop) => {
            format!("One {kind} leg took a flying leap at {who}. One was plenty.")
        }
        (Shape::Leg, A::Trip) => {
            format!("A {kind} leg, hopping past on its own, tripped {who} up. It is still hopping.")
        }
        (Shape::Leg, _) => format!("One {kind} leg, all on its own, was too much for {who}."),
        (Shape::Upper, A::Headbutt) => {
            format!("The top half of a {kind} headbutted {who}. Commitment.")
        }
        (Shape::Upper, A::Slam) => format!("Half a rammer came down on {who}. On purpose."),
        (Shape::Upper, _) => format!("Half a {kind} was still more than enough for {who}."),
        (Shape::Whole, A::Dash) => {
            format!("A sprinter squeaked, ran and went straight through {who}.")
        }
        (Shape::Whole, A::Ram) => {
            format!(
                "A rammer put its head down and went straight through {who}. It had given notice."
            )
        }
        (Shape::Whole, A::Headbutt) => {
            format!("A {kind} had no arms left for {who}, so it used its head.")
        }
        (Shape::Whole, A::Jab) => format!("A boxer tapped its gloves and then tapped {who}."),
        (Shape::Whole, _) => format!("A perfectly ordinary {kind} swatted {who}. Embarrassing."),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn feet_belong_to_somebody() {
        let b = FinalBlow {
            player: 0,
            kind: ZombieKind::Shuffler,
            shape: Shape::Fingers,
            attack: AttackKind::Spring,
        };
        assert!(final_blow(&b, 0, &[]).contains("you off your feet"));
        assert!(final_blow(&b, 1, &[]).contains("off their feet"));
    }

    #[test]
    fn lines_read_properly() {
        assert_eq!(clock(95), "1:35");
        let b = FinalBlow {
            player: 0,
            kind: ZombieKind::Boxer,
            shape: Shape::Hand,
            attack: AttackKind::GlovePunch,
        };
        assert!(final_blow(&b, 0, &[]).ends_with("floored you."));
        let b = FinalBlow {
            player: 0,
            kind: ZombieKind::Shuffler,
            shape: Shape::Whole,
            attack: AttackKind::Headbutt,
        };
        assert!(!final_blow(&b, 0, &[]).contains("swatted"), "with what?");
    }

    /// Whatever it has thrown: the rules name that as the one that hit.
    #[test]
    fn what_a_lobber_throws_has_a_line_of_its_own() {
        let told = |shape, attack| {
            let b = FinalBlow {
                player: 0,
                kind: ZombieKind::Lobber,
                shape,
                attack,
            };
            final_blow(&b, 0, &[])
        };
        let arm = "A lobber threw an arm at you. Somebody will want it back.";
        assert_eq!(told(Shape::Arm, AttackKind::Throw), arm);
        assert_eq!(told(Shape::Sleeve, AttackKind::Throw), arm);
        assert_eq!(
            told(Shape::Hand, AttackKind::Throw),
            "A lobber threw you a hand. Overarm."
        );
        assert!(told(Shape::Whole, AttackKind::Swat).contains("swatted"));
        assert!(told(Shape::Hand, AttackKind::Jab).contains("by the ankle"));
    }

    #[test]
    fn a_rammer_and_each_half_of_one_have_a_line_of_their_own() {
        use AttackKind::{Headbutt, Kick, Ram, Slam, Swat};
        let told = |shape, attack| {
            let b = FinalBlow {
                player: 0,
                kind: ZombieKind::Rammer,
                shape,
                attack,
            };
            final_blow(&b, 0, &[])
        };
        assert_eq!(
            told(Shape::Whole, Ram),
            "A rammer put its head down and went straight through you. It had given notice."
        );
        assert_eq!(
            told(Shape::Legs, Ram),
            "A rammer's legs ran you over. They didn't need the rest."
        );
        assert_eq!(
            told(Shape::Upper, Slam),
            "Half a rammer came down on you. On purpose."
        );
        // Whatever else one does is told as before, and that is true of it.
        assert!(told(Shape::Whole, Swat).contains("swatted"));
        assert!(told(Shape::Whole, Headbutt).contains("used its head"));
        assert!(told(Shape::Upper, Headbutt).contains("headbutted"));
        assert!(told(Shape::Legs, Kick).contains("kicked"));
    }

    #[test]
    fn each_kind_of_loose_leg_has_a_line_of_its_own() {
        use AttackKind::{Hop, LegCharge, Trip};
        use ZombieKind::{Shuffler, Sprinter};
        let blow = |kind, shape, attack| {
            End::Fell(FinalBlow {
                player: 0,
                kind,
                shape,
                attack,
            })
        };
        let pair = blow(Sprinter, Shape::Legs, LegCharge);
        let leap = blow(Sprinter, Shape::Leg, Hop);
        let trip = blow(Shuffler, Shape::Leg, Trip);
        let lines = [pair, leap, trip].map(|e| tryout_ending(&e, 0, &[]));
        assert!(lines[0].starts_with("A pair of sprinter legs"));
        assert!(lines[1].starts_with("One sprinter leg"));
        assert!(lines[2].starts_with("A shuffler leg"));
        for line in &lines {
            assert!(line.contains(" you") && line.len() < 90, "{line}");
        }
        // The normal game's own line stays what it was.
        assert_eq!(
            ending(&pair, 0, &[]),
            "Half a sprinter, the bottom half, ran you over."
        );
        assert_eq!(
            tryout_ending(&End::Bell, 0, &[]),
            ending(&End::Bell, 0, &[])
        );
    }
}
