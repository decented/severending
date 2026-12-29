//! What each phone has seen, for the rules that wait until an attack has been seen (`tune::Pace`). Like [`crate::late`] it asks the phone nothing: all that
//! comes from it is which packets it has confirmed.

use sev_sim::Sight;

/// Ticks over which it is evened out.
const SMOOTH: f32 = 60.0;
/// Nobody is taken to be later than this.
const MOST: u32 = 30;
/// A phone that has confirmed nothing new for this many ticks longer than usual is out of touch. Nothing waits for it: it would not see it in time however
/// long that was. "Than usual" matters: over poor Bluetooth the last word of a phone that is there is often more than half a second old.
const SILENT: u32 = 30;
/// One gap between two confirmed snapshots counts for no more than this many ticks, or a single stall would outweigh a second of play.
const GAP: u32 = 6;

/// What a phone has seen, and how late it usually sees things. Unlike [`crate::late::Late`] it learns only from what is confirmed, never from silence.
#[derive(Default)]
pub struct Eyes {
    seen: Option<u32>,
    late: Option<f32>,
    /// How far off that they are, on average.
    off: f32,
}

impl Eyes {
    /// The input used for `tick` was made when its phone was sure to have the snapshot `seen`. To be called once a tick.
    pub fn next(&mut self, seen: Option<u32>, tick: u32) -> Option<Sight> {
        let Some(seen) = seen.filter(|s| *s <= tick) else {
            *self = Eyes::default();
            return None;
        };
        let before = self.seen.replace(seen);
        if let Some(before) = before.filter(|b| *b < seen) {
            // Whatever began after the one and by the other is seen now: on average that is halfway.
            let now = (tick as f32 - (before + 1 + seen) as f32 / 2.0).min(MOST as f32);
            let share = (seen - before).min(GAP) as f32 / SMOOTH;
            let off = self.late.map_or(0.0, |late| (now - late).abs());
            self.off += (off - self.off) * share;
            self.late = Some(self.late.map_or(now, |late| late + (now - late) * share));
        }
        let late = self.late.unwrap_or((tick - seen).min(MOST) as f32);
        (tick - seen <= SILENT + late.round() as u32).then_some(Sight {
            seen,
            late: late.round() as u8,
            uneven: (2.0 * self.off).round().min(MOST as f32) as u8,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Told only what is confirmed, silence teaches nothing, and after half a second of it nobody waits. Whoever comes back is as late as before.
    #[test]
    fn silence_makes_nobody_later() {
        let mut eyes = Eyes::default();
        assert_eq!(eyes.next(None, 9), None);
        let steady = |eyes: &mut Eyes, ticks: std::ops::Range<u32>| {
            let all = ticks.map(|tick| eyes.next(Some((tick - 8) / 2 * 2), tick));
            all.last().unwrap().unwrap().late
        };
        let usual = steady(&mut eyes, 20..600);
        assert!((8..=9).contains(&usual), "{usual}");
        for tick in 600..900 {
            let sight = eyes.next(Some(590), tick);
            assert_eq!(sight.is_some(), tick <= 590 + usual as u32 + SILENT);
            assert!(sight.is_none_or(|s| s.late == usual && s.seen == 590));
        }
        let back = steady(&mut eyes, 900..902);
        assert!(back <= usual + 3, "{back}");
        assert_eq!(steady(&mut eyes, 902..1000), usual);
    }

    /// A link that is six ticks slower every other tenth of a second is known to be uneven, and one that never changes is not.
    #[test]
    fn an_uneven_link_is_known_as_one() {
        let uneven = |more: u32| {
            let (mut eyes, mut seen) = (Eyes::default(), 0);
            let all = (20..900).map(|tick| {
                let late = 8 + more * (tick / 6 % 2);
                seen = seen.max((tick - late) / 2 * 2);
                eyes.next(Some(seen), tick).unwrap().uneven
            });
            all.last().unwrap()
        };
        assert_eq!(uneven(0), 0);
        assert!((3..=8).contains(&uneven(6)), "{}", uneven(6));
    }
}
