//! The effects: how the mixer should treat each one, and how to build a stand-in
//! for those without a recording.

use crate::bank::Pack;
use crate::dsp::{env, Buf, Rng, Svf, SR};
use crate::Sfx;
use std::f32::consts::TAU;

/// Playback rules for one effect.
#[derive(Clone, Copy)]
pub struct Rule {
    /// Peak level at gain 1.0.
    pub level: f32,
    /// Most copies sounding at once.
    pub voices: u8,
    /// Random playback-rate spread, either side of 1.
    pub jitter: f32,
    /// Higher is harder to steal.
    pub priority: f32,
    /// Reverb send.
    pub room: f32,
    /// How many variants to build where there is no recording.
    pub variants: u8,
    /// Seconds before the same sound may start again.
    pub gap: f32,
    /// Is left out rather than steal from anything that matters more.
    pub yields: bool,
}

impl Rule {
    const fn every(self, gap: f32) -> Rule {
        Rule { gap, ..self }
    }

    const fn yielding(self) -> Rule {
        Rule {
            yields: true,
            ..self
        }
    }
}

const fn rule(level: f32, voices: u8, jitter: f32, priority: f32, room: f32, variants: u8) -> Rule {
    Rule {
        level,
        voices,
        jitter,
        priority,
        room,
        variants,
        // Copies within a few milliseconds only pile up into a louder smear.
        gap: 0.018,
        yields: false,
    }
}

pub fn pack_of(s: Sfx) -> Pack {
    use Sfx::*;
    match s {
        // DrumHup and Thump are the Rammer's slam as well, and that comes everywhere.
        HugMmm | HugAww | PickUp | DrumPulse => Pack::Kinds,
        RollWet | SlideWet | SplashSmall | SplashBig | ClimbOut | SteamHiss => Pack::Bath,
        TrainHorn | Beam | Bonk | Overboard | LampPass => Pack::Train,
        StepSnow | StepPath | SlideSnow | BellStruck | BellWave => Pack::Snow,
        _ => Pack::Core,
    }
}

/// Recordings that never say that a blow is coming, by their number: less than 40 in 100 of their energy lies above 300 Hz, and a phone's speaker gives
/// little below that. As usual sounds they stay.
pub fn too_low_to_warn(s: Sfx, pitch: f32) -> &'static [u8] {
    match s {
        // groan_2 and groan_4: 15 and 8 in 100, where the others have 88 and more.
        Sfx::Groan => &[1, 3],
        // The third: 22 in 100, where the others have 51 and 70.
        Sfx::Kick => &[2],
        // The first, fourth and fifth: 13, 65 and 29 in 100 as whoever is about to run calls, and less when it comes out a little lower, where the others
        // have 94 and more. Asked for lower it is the drummer's, higher a slam: those are drawn from all six.
        Sfx::DrumHup if (1.06..1.25).contains(&pitch) => &[0, 3, 4],
        _ => &[],
    }
}

/// How much louder a sound is when it says that a blow is coming.
pub fn louder_to_warn(s: Sfx) -> f32 {
    match s {
        // Small feet are made to be hardly noticed: in a full place nobody would notice a warning of theirs either.
        Sfx::Scuttle => 2.6,
        Sfx::DrumHup => 1.5,
        // Only a run is warned of with it, and what a phone's speaker gives of it is much less than of the squeak that a run used to have.
        Sfx::Kick => 2.5,
        // As it was made it is a toy's: a throw is called with it, over a full place and from nine metres off.
        Sfx::Boing => 1.5,
        _ => 1.0,
    }
}

pub fn rule_for(s: Sfx) -> Rule {
    use Sfx::*;
    match s {
        Swing => rule(0.55, 3, 0.05, 1.5, 0.04, 4),
        SwingHeavy => rule(0.60, 2, 0.04, 1.6, 0.06, 3),
        Spin => rule(0.68, 2, 0.03, 1.8, 0.08, 3),
        Clack => rule(0.80, 6, 0.04, 2.0, 0.10, 5),
        Bat => rule(0.86, 4, 0.05, 1.4, 0.08, 4),
        Whiff => rule(0.38, 2, 0.07, 0.8, 0.02, 3),
        Jump => rule(0.46, 2, 0.04, 1.0, 0.03, 2),
        Land => rule(0.42, 2, 0.06, 1.0, 0.04, 3),
        Roll => rule(0.38, 2, 0.05, 1.0, 0.03, 2),
        Snag => rule(0.52, 2, 0.05, 1.2, 0.04, 2),
        Groan => rule(0.64, 3, 0.05, 1.4, 0.10, 4),
        Squeak => rule(0.55, 2, 0.03, 3.0, 0.10, 3),
        GloveTap => rule(0.84, 2, 0.04, 2.5, 0.08, 3),
        Punch => rule(0.75, 3, 0.05, 1.3, 0.05, 3),
        Kick => rule(0.72, 3, 0.05, 1.3, 0.05, 3),
        Snap => rule(0.62, 3, 0.05, 1.3, 0.07, 3),
        Boing => rule(0.70, 3, 0.07, 1.2, 0.08, 3),
        Scuttle => rule(0.22, 3, 0.08, 0.7, 0.05, 4),
        Hurt => rule(0.72, 2, 0.04, 2.5, 0.07, 3),
        Dodge => rule(0.48, 2, 0.04, 1.2, 0.08, 2),
        HelpCall => rule(0.47, 1, 0.008, 4.0, 0.22, 1),
        Rescued => rule(0.52, 1, 0.0, 3.5, 0.22, 1),
        Arrive => rule(0.45, 2, 0.05, 0.9, 0.15, 3),
        BellOpen => rule(0.54, 2, 0.003, 3.5, 0.28, 1),
        BellCross => rule(0.50, 3, 0.006, 2.5, 0.25, 2),
        BellDone => rule(0.60, 1, 0.0, 3.5, 0.28, 1),
        Tick => rule(0.36, 1, 0.0, 3.0, 0.05, 1),
        Go => rule(0.80, 1, 0.0, 4.0, 0.18, 1),
        GameOver => rule(0.56, 1, 0.0, 4.0, 0.25, 1),
        UiTap => rule(0.26, 2, 0.015, 3.0, 0.03, 2),
        UiBack => rule(0.28, 2, 0.015, 3.0, 0.03, 2),
        UiReady => rule(0.40, 1, 0.0, 3.0, 0.10, 1),
        StepSoft => rule(0.11, 3, 0.09, 0.4, 0.02, 5),
        Slice => rule(0.84, 6, 0.04, 2.2, 0.10, 4),
        Snick => rule(0.82, 6, 0.05, 1.8, 0.08, 4),
        Moan => rule(0.25, 6, 0.06, 0.6, 0.12, 3),
        Yelp => rule(0.45, 6, 0.06, 1.1, 0.06, 3),
        StallCrack => rule(0.80, 3, 0.04, 2.6, 0.12, 2),
        StallCrash => rule(0.84, 3, 0.04, 2.8, 0.16, 2),
        StallHeave => rule(0.42, 2, 0.04, 1.6, 0.10, 2),
        DrumCall => rule(0.84, 1, 0.0, 4.0, 0.24, 1),
        NightBell => rule(0.84, 1, 0.0, 4.0, 0.30, 1),
        Sigh => rule(0.52, 1, 0.0, 3.0, 0.12, 1),
        LanternLit => rule(0.45, 1, 0.0, 3.5, 0.14, 3),
        // The hugger and the drummer. HugAww and DrumHup are their wind-ups; joins,
        // idle voices and the drum pulse never push anything else out.
        HugMmm => rule(0.24, 2, 0.05, 0.9, 0.10, 1).every(0.5).yielding(),
        HugAww => rule(0.45, 2, 0.04, 2.6, 0.10, 1).every(0.25),
        PickUp => rule(0.45, 2, 0.06, 1.2, 0.06, 1).every(0.10),
        Join => rule(0.40, 2, 0.06, 0.5, 0.08, 1).every(0.16).yielding(),
        DrumHup => rule(0.40, 2, 0.03, 2.6, 0.10, 1).every(0.2),
        DrumPulse => rule(0.40, 2, 0.02, 0.8, 0.12, 1).every(0.3).yielding(),
        Thump => rule(0.48, 2, 0.04, 1.6, 0.10, 1).every(0.1),
        // The bathhouse.
        RollWet => rule(0.30, 2, 0.05, 1.0, 0.04, 1),
        SlideWet => rule(0.34, 2, 0.05, 1.0, 0.04, 1).every(0.1),
        SplashSmall => rule(0.40, 3, 0.07, 0.8, 0.08, 1).every(0.06).yielding(),
        SplashBig => rule(0.65, 2, 0.04, 1.6, 0.14, 1).every(0.15),
        ClimbOut => rule(0.45, 2, 0.05, 1.2, 0.08, 1).every(0.2),
        SteamHiss => rule(0.30, 2, 0.03, 2.0, 0.08, 1).every(0.5),
        // The night train. The horn warns of the beam.
        TrainHorn => rule(0.75, 1, 0.0, 4.0, 0.20, 1).every(1.0),
        Beam => rule(0.70, 2, 0.02, 3.0, 0.12, 1).every(0.3),
        Bonk => rule(0.70, 3, 0.05, 1.6, 0.08, 1).every(0.05),
        Overboard => rule(0.18, 2, 0.04, 1.2, 0.15, 1).every(0.2),
        LampPass => rule(0.25, 2, 0.06, 0.6, 0.05, 1).every(0.1).yielding(),
        // The snow bell.
        StepSnow => rule(0.072, 3, 0.09, 0.4, 0.02, 1).every(0.045).yielding(),
        StepPath => rule(0.064, 3, 0.09, 0.4, 0.02, 1).every(0.045).yielding(),
        SlideSnow => rule(0.35, 2, 0.05, 1.0, 0.03, 1).every(0.1),
        BellStruck => rule(0.84, 2, 0.003, 4.0, 0.28, 1).every(0.5),
        BellWave => rule(0.50, 2, 0.01, 2.5, 0.22, 1).every(0.3),
    }
}

/// A struck block of wood with its two strongest modes.
pub fn wood(b: &mut Buf, at: f32, f: f32, amp: f32, rng: &mut Rng) {
    b.partial(at, f, 0.085, amp);
    b.partial(at, f * 1.58, 0.05, amp * 0.55);
    b.partial(at, f * 2.63, 0.028, amp * 0.3);
    b.burst(at, f * 2.2, 1.2, 0.012, amp * 0.8, rng);
}

/// Inharmonic bronze: beating pairs of partials, the low ones ringing longest.
pub fn bronze(b: &mut Buf, at: f32, f: f32, t60: f32, amp: f32, rng: &mut Rng) {
    const PARTIALS: [(f32, f32, f32); 8] = [
        (0.5, 1.0, 0.35),
        (1.0, 0.8, 1.0),
        (1.19, 0.65, 0.5),
        (1.56, 0.5, 0.3),
        (2.0, 0.45, 0.55),
        (2.66, 0.3, 0.35),
        (3.76, 0.2, 0.2),
        (5.12, 0.12, 0.12),
    ];
    for (ratio, ring, a) in PARTIALS {
        let p = f * ratio;
        if p > 9_000.0 {
            continue;
        }
        let beat = rng.range(0.6, 2.2);
        b.partial(at, p, t60 * ring, amp * a * 0.65);
        b.partial(at, p + beat, t60 * ring * 0.9, amp * a * 0.35);
    }
    b.burst(at, (f * 4.0).min(6_000.0), 1.0, 0.02, amp * 0.5, rng);
}

/// A plain voiced sound through two moving formants: the zombies' throat.
///
/// `pitch`, `f1`, `f2` and `level` are envelopes over seconds.
pub fn voice(
    b: &mut Buf,
    pitch: &[(f32, f32)],
    f1: &[(f32, f32)],
    f2: &[(f32, f32)],
    level: &[(f32, f32)],
    wobble: f32,
    rng: &mut Rng,
) {
    let len = level[level.len() - 1].0;
    let (mut a, mut c, mut d) = (Svf::default(), Svf::default(), Svf::default());
    let mut ph = 0.0f32;
    let mut drift = 0.0f32;
    b.add(0.0, len, |t| {
        drift += (rng.bi() - drift) * 0.002;
        let f0 = env(t, pitch) * (1.0 + wobble * (TAU * 5.5 * t).sin() + drift * 0.6);
        ph = (ph + f0 / SR).fract();
        // A rounded pulse: rich in harmonics without the edge of a raw saw.
        let mut src = 0.0;
        let step = TAU * ph;
        let (s1, c1) = step.sin_cos();
        let (mut sk, mut ck) = (s1, c1);
        for k in 1..=22 {
            src += sk / (k as f32).powf(1.1);
            let next = sk * c1 + ck * s1;
            ck = ck * c1 - sk * s1;
            sk = next;
        }
        src += rng.bi() * 0.12;
        let y1 = a.run(src, env(t, f1), 5.0).band;
        let y2 = c.run(src, env(t, f2), 7.0).band;
        let body = d.run(src, f0 * 1.5, 1.0).low;
        (y1 + y2 * 0.6 + body * 0.18) * env(t, level)
    });
}

/// Build one variant of an effect.
/// What stands in for an effect with no synthesised sound of its own.
fn stand_in(s: Sfx) -> Sfx {
    match s {
        Sfx::Moan | Sfx::Yelp | Sfx::Sigh => Sfx::Groan,
        Sfx::StallCrack | Sfx::StallCrash | Sfx::StallHeave => Sfx::Bat,
        Sfx::DrumCall => Sfx::Go,
        Sfx::NightBell => Sfx::BellDone,
        Sfx::LanternLit => Sfx::BellCross,
        _ => Sfx::Clack,
    }
}

pub fn build(s: Sfx, v: u8) -> Vec<f32> {
    let rng = &mut Rng::new(0x5EF0_0000 + (s as u64) * 64 + u64::from(v));
    // A per-variant size factor, so variants differ in more than their noise.
    let k = 1.0 + (f32::from(v % 5) - 2.0) * 0.045 + rng.bi() * 0.02;
    let b = match s {
        Sfx::Swing => {
            let mut b = Buf::new(0.24);
            let peak = 0.085 * k;
            b.whoosh(
                0.0,
                &[(0.0, 500.0 * k), (peak, 2100.0 * k), (0.22, 800.0)],
                &[(0.0, 0.0), (peak, 1.0), (0.14, 0.45), (0.23, 0.0)],
                1.6,
                1.0,
                rng,
            );
            b.whoosh(
                0.0,
                &[(0.0, 180.0), (peak, 420.0 * k), (0.2, 200.0)],
                &[(0.0, 0.0), (peak, 1.0), (0.2, 0.0)],
                1.0,
                0.55,
                rng,
            );
            b
        }
        Sfx::SwingHeavy => {
            let mut b = Buf::new(0.44);
            let peak = 0.17 * k;
            b.whoosh(
                0.0,
                &[(0.0, 220.0), (peak, 1300.0 * k), (0.42, 350.0)],
                &[(0.0, 0.0), (peak, 1.0), (0.27, 0.5), (0.43, 0.0)],
                1.8,
                1.0,
                rng,
            );
            b.whoosh(
                0.0,
                &[(0.0, 80.0), (peak, 210.0 * k), (0.4, 90.0)],
                &[(0.0, 0.0), (peak, 1.0), (0.4, 0.0)],
                1.4,
                1.1,
                rng,
            );
            b.saturate(1.3);
            b
        }
        Sfx::Spin => {
            let mut b = Buf::new(0.62);
            // Two and a half passes of the blade, rising then falling.
            for (i, (at, f, a)) in [
                (0.02, 900.0, 0.7),
                (0.17, 1500.0, 1.0),
                (0.34, 1100.0, 0.75),
            ]
            .into_iter()
            .enumerate()
            {
                let f = f * k * (1.0 + i as f32 * 0.02);
                b.whoosh(
                    at,
                    &[(0.0, f * 0.35), (0.1, f), (0.24, f * 0.4)],
                    &[(0.0, 0.0), (0.1, 1.0), (0.25, 0.0)],
                    2.6,
                    a,
                    rng,
                );
            }
            b.whoosh(
                0.0,
                &[(0.0, 120.0), (0.3, 340.0), (0.6, 110.0)],
                &[(0.0, 0.0), (0.28, 1.0), (0.6, 0.0)],
                1.2,
                0.6,
                rng,
            );
            b
        }
        Sfx::Clack => {
            let mut b = Buf::new(0.48);
            // The wooden knock.
            wood(&mut b, 0.0, 760.0 * k, 1.0, rng);
            b.thump(0.0, 320.0 * k, 190.0, 0.01, 0.06, 0.6);
            b.burst(0.0, 2_600.0, 0.8, 0.014, 1.5, rng);
            // The short ring of the blade.
            b.partial(0.002, 3_140.0 * k, 0.24, 0.16);
            b.partial(0.002, 3_162.0 * k, 0.22, 0.10);
            b.partial(0.002, 4_730.0 * k, 0.14, 0.08);
            // Paper: a fluttering rustle that thins out.
            let rate = rng.range(28.0, 38.0);
            let mut f = Svf::default();
            let mut g = Svf::default();
            b.add(0.035, 0.36, |t| {
                let x = f.run(rng.bi(), 3_800.0 - 4_000.0 * t, 0.9).band;
                let x = g.run(x, 6_500.0, 0.7).low;
                let beat = (TAU * rate * (1.0 - t * 0.6) * t).sin().max(0.0);
                x * beat * beat * env(t, &[(0.0, 0.0), (0.03, 0.4), (0.36, 0.0)])
            });
            b.saturate(1.2);
            b
        }
        Sfx::Bat => {
            let mut b = Buf::new(0.3);
            b.thump(0.0, 330.0 * k, 125.0 * k, 0.025, 0.14, 1.0);
            b.partial(0.0, 420.0 * k, 0.11, 0.55);
            b.partial(0.0, 690.0 * k, 0.07, 0.35);
            b.burst(0.0, 1_500.0, 0.7, 0.04, 1.2, rng);
            b.saturate(1.6);
            b
        }
        Sfx::Whiff => {
            let mut b = Buf::new(0.2);
            b.whoosh(
                0.0,
                &[(0.0, 1_600.0), (0.08, 3_800.0 * k), (0.19, 2_000.0)],
                &[(0.0, 0.0), (0.07, 1.0), (0.19, 0.0)],
                2.0,
                1.0,
                rng,
            );
            b
        }
        Sfx::Jump => {
            let mut b = Buf::new(0.2);
            let mut ph = 0.0;
            b.add(0.0, 0.17, |t| {
                ph += TAU * (230.0 * k + 2_100.0 * t) / SR;
                (ph.sin() + 0.2 * (2.0 * ph).sin())
                    * env(t, &[(0.0, 0.0), (0.012, 1.0), (0.17, 0.0)])
                    * 0.6
            });
            b.burst(0.0, 900.0, 0.8, 0.09, 0.7, rng);
            b
        }
        Sfx::Land => {
            let mut b = Buf::new(0.24);
            b.thump(0.0, 150.0 * k, 62.0, 0.025, 0.16, 1.0);
            b.burst(0.0, 420.0 * k, 0.6, 0.08, 1.3, rng);
            b.burst(0.012, 2_200.0, 0.8, 0.05, 0.25, rng);
            b
        }
        Sfx::Roll => {
            let mut b = Buf::new(0.5);
            for (at, a) in [(0.02, 0.7), (0.17, 1.0), (0.33, 0.6)] {
                b.thump(at, 130.0 * k, 70.0, 0.02, 0.11, a);
                b.burst(at, 500.0 * k, 0.6, 0.09, a, rng);
            }
            b.whoosh(
                0.0,
                &[(0.0, 700.0), (0.25, 1_700.0 * k), (0.48, 600.0)],
                &[(0.0, 0.0), (0.12, 1.0), (0.48, 0.0)],
                0.9,
                0.55,
                rng,
            );
            b
        }
        Sfx::Snag => {
            let mut b = Buf::new(0.34);
            let mut f = Svf::default();
            b.add(0.0, 0.16, |t| {
                let teeth = ((t * (70.0 + 260.0 * t) * k).fract() < 0.35) as u8 as f32;
                f.run(rng.bi() * teeth, 1_700.0 + 5_000.0 * t, 1.6).band
                    * env(t, &[(0.0, 0.0), (0.02, 1.0), (0.13, 0.8), (0.16, 0.0)])
                    * 1.6
            });
            b.thump(0.15, 180.0 * k, 90.0, 0.02, 0.15, 0.9);
            b.partial(0.15, 250.0 * k, 0.1, 0.3);
            b
        }
        Sfx::Groan => {
            let mut b = Buf::new(0.82);
            let base = [112.0, 96.0, 128.0, 104.0][usize::from(v % 4)];
            // "uuu-EHH-huh?": sags in the middle and lifts at the end, pleased with itself.
            let tail = [1.34, 1.18, 1.26, 1.45][usize::from(v % 4)];
            voice(
                &mut b,
                &[
                    (0.0, base * 0.9),
                    (0.18, base * 1.22),
                    (0.46, base * 0.86),
                    (0.55, base * 0.9),
                    (0.74, base * tail),
                ],
                &[(0.0, 320.0), (0.25, 660.0), (0.5, 460.0), (0.74, 560.0)],
                &[(0.0, 760.0), (0.25, 1_180.0), (0.5, 880.0), (0.74, 1_500.0)],
                &[
                    (0.0, 0.0),
                    (0.07, 0.85),
                    (0.3, 1.0),
                    (0.5, 0.35),
                    (0.59, 0.95),
                    (0.8, 0.0),
                ],
                0.022,
                rng,
            );
            b.lowpass(3_600.0);
            b.saturate(1.3);
            b
        }
        Sfx::Squeak => {
            let mut b = Buf::new(0.44);
            // Stick-slip soles: two chirps, then a longer one that climbs.
            for (at, len, f0, f1, a) in [
                (0.0, 0.06, 1_250.0, 1_850.0, 0.7),
                (0.085, 0.065, 1_400.0, 2_050.0, 0.85),
                (0.18, 0.22, 1_500.0, 2_450.0, 1.0),
            ] {
                let mut ph = 0.0f32;
                let mut jit = 0.0f32;
                let grain = rng.range(95.0, 130.0);
                b.add(at, len, |t| {
                    jit += (rng.bi() - jit) * 0.008;
                    let u = t / len;
                    let rise = 1.0 - (1.0 - u) * (1.0 - u) * (1.0 - u);
                    let f = (f0 + (f1 - f0) * rise) * k * (1.0 + jit * 0.22);
                    ph += TAU * f / SR;
                    let tone = ph.sin() + 0.45 * (2.0 * ph).sin() + 0.18 * (3.0 * ph).sin();
                    let chatter = 0.78 + 0.22 * (TAU * grain * t).sin();
                    tone * chatter * env(u, &[(0.0, 0.0), (0.12, 1.0), (0.75, 0.8), (1.0, 0.0)]) * a
                });
                b.burst(at, 2_800.0, 2.0, len * 0.8, a * 0.3, rng);
            }
            b.lowpass(6_500.0);
            b
        }
        Sfx::GloveTap => {
            let mut b = Buf::new(0.42);
            for (at, a, p) in [(0.0, 0.85, 1.0), (0.2, 1.0, 1.08)] {
                b.thump(at, 260.0 * k * p, 135.0 * p, 0.012, 0.08, a * 0.9);
                b.burst(at, 950.0 * k * p, 1.3, 0.045, a * 1.6, rng);
                b.burst(at, 2_400.0 * p, 1.0, 0.016, a * 0.8, rng);
                // A little leather creak after the contact.
                b.burst(at + 0.018, 520.0 * p, 4.0, 0.05, a * 0.5, rng);
            }
            b.saturate(1.4);
            b
        }
        Sfx::Punch => {
            let mut b = Buf::new(0.26);
            b.thump(0.0, 210.0 * k, 68.0, 0.02, 0.17, 1.0);
            b.burst(0.0, 1_100.0 * k, 0.8, 0.045, 1.5, rng);
            b.burst(0.0, 300.0, 0.7, 0.1, 0.8, rng);
            b.saturate(1.8);
            b
        }
        Sfx::Kick => {
            let mut b = Buf::new(0.34);
            b.whoosh(
                0.0,
                &[(0.0, 300.0), (0.08, 1_200.0 * k)],
                &[(0.0, 0.0), (0.07, 1.0), (0.09, 0.0)],
                1.5,
                0.5,
                rng,
            );
            b.thump(0.07, 165.0 * k, 52.0, 0.03, 0.22, 1.0);
            b.burst(0.07, 650.0 * k, 0.8, 0.06, 1.4, rng);
            b.saturate(1.7);
            b
        }
        Sfx::Snap => {
            let mut b = Buf::new(0.3);
            b.burst(0.0, 3_200.0 * k, 1.0, 0.008, 1.2, rng);
            b.burst(0.011, 2_300.0 * k, 1.0, 0.016, 2.0, rng);
            wood(&mut b, 0.012, 540.0 * k, 0.8, rng);
            b.partial(0.012, 2_150.0 * k, 0.16, 0.22);
            b.partial(0.012, 2_193.0 * k, 0.14, 0.18);
            b
        }
        Sfx::Boing => {
            let mut b = Buf::new(0.55);
            let (mut ph, mut lfo) = (0.0f32, 0.0f32);
            b.add(0.0, 0.53, |t| {
                lfo += TAU * (13.0 + 16.0 * t) * k / SR;
                let depth = 0.42 * (-t * 5.0).exp();
                let f = (170.0 + 330.0 * (1.0 - (-t * 14.0).exp())) * k * (1.0 + depth * lfo.sin());
                ph += TAU * f / SR;
                (ph + 1.4 * (-t * 9.0).exp() * (2.0 * ph).sin()).sin()
                    * env(t, &[(0.0, 0.0), (0.006, 1.0), (0.2, 0.55), (0.53, 0.0)])
            });
            b.burst(0.0, 1_400.0, 1.0, 0.02, 0.5, rng);
            b
        }
        Sfx::Scuttle => {
            let mut b = Buf::new(0.4);
            let mut at = 0.0;
            for i in 0..9 {
                let f = rng.range(900.0, 1_900.0) * k;
                let a = rng.range(0.45, 1.0) * if i % 2 == 0 { 1.0 } else { 0.7 };
                b.burst(at, f, 3.5, 0.018, a * 2.0, rng);
                b.partial(at, f * 0.42, 0.022, a * 0.35);
                at += rng.range(0.028, 0.046);
            }
            b
        }
        Sfx::Hurt => {
            let mut b = Buf::new(0.38);
            let base = 210.0 * k;
            voice(
                &mut b,
                &[(0.0, base * 1.15), (0.06, base), (0.3, base * 0.55)],
                &[(0.0, 620.0), (0.3, 320.0)],
                &[(0.0, 1_050.0), (0.3, 700.0)],
                &[(0.0, 0.0), (0.02, 1.0), (0.14, 0.7), (0.32, 0.0)],
                0.0,
                rng,
            );
            let p = b.peak().max(1e-9);
            b.0.iter_mut().for_each(|s| *s /= p);
            b.thump(0.0, 190.0, 60.0, 0.025, 0.16, 0.9);
            b.burst(0.0, 900.0, 0.8, 0.05, 1.0, rng);
            b.saturate(1.5);
            b
        }
        Sfx::Dodge => {
            let mut b = Buf::new(0.34);
            b.whoosh(
                0.0,
                &[(0.0, 700.0), (0.13, 3_400.0 * k)],
                &[(0.0, 0.0), (0.09, 1.0), (0.16, 0.0)],
                2.2,
                1.0,
                rng,
            );
            b.partial(0.09, 2_349.3 * k, 0.22, 0.12);
            b.partial(0.12, 3_136.0 * k, 0.18, 0.08);
            b
        }
        Sfx::HelpCall => {
            let mut b = Buf::new(0.78);
            // Up a fourth and held: "o-OI!"
            for (at, len, f) in [(0.0, 0.2, 880.0), (0.23, 0.5, 1_174.66)] {
                let mut ph = 0.0f32;
                b.add(at, len, |t| {
                    let bend = 1.0 - 0.05 * (-t * 40.0).exp();
                    let vib = 1.0 + 0.012 * (TAU * 7.0 * t).sin() * (t * 6.0).min(1.0);
                    ph += TAU * f * bend * vib / SR;
                    (ph.sin() + 0.4 * (2.0 * ph).sin() + 0.22 * (3.0 * ph).sin())
                        * env(t, &[(0.0, 0.0), (0.015, 1.0), (len * 0.7, 0.8), (len, 0.0)])
                });
                b.burst(at, f * 2.0, 3.0, 0.07, 0.35, rng);
            }
            b.lowpass(5_000.0);
            b
        }
        Sfx::Rescued => {
            let mut b = Buf::new(1.4);
            for (i, f) in [293.66, 392.0, 440.0, 587.33, 880.0]
                .into_iter()
                .enumerate()
            {
                let mut p = crate::dsp::pluck(f, 0.9, 0.45, 0.0, 0.9, rng);
                p.lowpass(4_500.0);
                let pk = p.peak().max(1e-9);
                p.0.iter_mut().for_each(|s| *s /= pk);
                let mut it = p.0.into_iter();
                b.add(i as f32 * 0.085, 0.9, |_| it.next().unwrap_or(0.0));
            }
            bronze(&mut b, 0.34, 1_174.66, 0.9, 0.55, rng);
            b
        }
        Sfx::Arrive => {
            let mut b = Buf::new(0.55);
            b.whoosh(
                0.0,
                &[(0.0, 140.0), (0.25, 900.0 * k), (0.4, 250.0)],
                &[(0.0, 0.0), (0.24, 1.0), (0.4, 0.0)],
                1.3,
                0.8,
                rng,
            );
            wood(&mut b, 0.24, 310.0 * k, 0.8, rng);
            wood(&mut b, 0.34, 260.0 * k, 0.55, rng);
            b
        }
        Sfx::BellOpen => {
            let mut b = Buf::new(3.3);
            bronze(&mut b, 0.0, 440.0, 3.0, 1.0, rng);
            bronze(&mut b, 0.36, 587.33, 2.6, 0.7, rng);
            b
        }
        Sfx::BellCross => {
            let mut b = Buf::new(1.25);
            bronze(
                &mut b,
                0.0,
                if v == 0 { 1_174.66 } else { 1_318.5 },
                1.1,
                1.0,
                rng,
            );
            b
        }
        Sfx::BellDone => {
            let mut b = Buf::new(3.4);
            bronze(&mut b, 0.0, 587.33, 1.8, 0.7, rng);
            bronze(&mut b, 0.17, 783.99, 1.8, 0.75, rng);
            bronze(&mut b, 0.34, 880.0, 1.8, 0.8, rng);
            bronze(&mut b, 0.58, 1_174.66, 2.7, 1.0, rng);
            b
        }
        Sfx::Tick => {
            let mut b = Buf::new(0.12);
            wood(&mut b, 0.0, 1_320.0, 1.0, rng);
            b
        }
        Sfx::Go => {
            let mut b = Buf::new(1.2);
            b.thump(0.0, 190.0, 72.0, 0.03, 0.7, 1.0);
            b.burst(0.0, 700.0, 0.6, 0.09, 1.2, rng);
            wood(&mut b, 0.0, 990.0, 0.7, rng);
            bronze(&mut b, 0.01, 880.0, 1.0, 0.45, rng);
            b.saturate(1.3);
            b
        }
        Sfx::GameOver => {
            let mut b = Buf::new(2.5);
            // A sagging little cadence, then the big drum.
            for (at, len, f) in [
                (0.0, 0.3, 587.33),
                (0.3, 0.3, 466.16),
                (0.6, 0.3, 440.0),
                (0.95, 1.1, 293.66),
            ] {
                let mut ph = 0.0f32;
                let mut breath = Svf::default();
                b.add(at, len, |t| {
                    let droop = if len > 1.0 { 1.0 - 0.045 * t * t } else { 1.0 };
                    let vib = 1.0 + 0.014 * (TAU * 5.0 * t).sin() * (t * 3.0).min(1.0);
                    ph += TAU * f * droop * vib / SR;
                    let air = breath.run(rng.bi(), f * 2.0, 4.0).band * 0.25;
                    (ph.sin() + 0.3 * (2.0 * ph).sin() + 0.12 * (3.0 * ph).sin() + air)
                        * env(t, &[(0.0, 0.0), (0.03, 0.6), (len * 0.6, 0.45), (len, 0.0)])
                });
            }
            b.thump(0.95, 140.0, 55.0, 0.04, 1.2, 0.9);
            b.burst(0.95, 500.0, 0.6, 0.1, 0.8, rng);
            b
        }
        Sfx::UiTap => {
            let mut b = Buf::new(0.12);
            wood(&mut b, 0.0, 930.0 * k, 1.0, rng);
            b
        }
        Sfx::UiBack => {
            let mut b = Buf::new(0.14);
            wood(&mut b, 0.0, 600.0 * k, 1.0, rng);
            b
        }
        Sfx::UiReady => {
            let mut b = Buf::new(0.7);
            wood(&mut b, 0.0, 784.0, 0.8, rng);
            wood(&mut b, 0.09, 1_174.66, 1.0, rng);
            bronze(&mut b, 0.09, 1_174.66, 0.55, 0.35, rng);
            b
        }
        Sfx::StepSoft => {
            let mut b = Buf::new(0.09);
            b.burst(0.0, 380.0 * k * k, 0.8, 0.05, 1.0, rng);
            b.burst(0.008, 1_500.0 * k, 0.8, 0.03, 0.25, rng);
            b.thump(0.0, 110.0, 70.0, 0.01, 0.05, 0.5);
            b
        }
        other => return build(stand_in(other), v),
    };
    b.finish()
}
