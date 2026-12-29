# Waiting only as long as somebody needs

This is one answer to [Fair warnings in multiplayer](network-fairness.md): another rule for how much longer an
attack winds up when a partner sees it late. It is built into the host, switched off, and measured against the
released rule on top of 0.4.0 (`3ef95d9`). `PACE` in `crates/sev-sim/src/tune.rs` switches it on. Three changes to
what a partner's phone draws apply with either rule; they are under "What moves on the screen".

## The idea

The released rule adds a partner's whole delay to every attack that can reach them, up to 12 ticks, whatever
the attack. Two things follow.

- A Sprinter's charge winds up for 54 ticks. Even 300 ms away a partner has time to answer it, but it still
  winds up for 12 more, and everybody waits.
- A hand's grab winds up for 27. Over a poor link 12 more are too few, and the partner is hit whatever they
  do.

The proposed rule, `Pace::Needed(Pace::PROPOSED)`, asks two other questions.

1. **What is missing?** To answer an attack 330 ms after seeing it takes 25 ticks from the moment the host can
   use the answer. A wind-up that is long enough already gets nothing. A short one gets what it lacks: 17
   ticks at the most, and 24 for a hand's grab and a sleeve's trip, which wind up for less time than any other.
2. **Have they seen this one?** The host knows which snapshots a phone has confirmed. While a partner whom the
   attack can reach has confirmed none since it began, the wind-up goes on growing, a tick at a time, up to
   the same limits. That covers the packet that was lost just then, which no average knows of.

A phone that has gone quiet for half a second longer than usual is not waited for. The messages stay as they
are: the host decides differently, and a partner's phone is told the length of a wind-up in every snapshot
already.

Since the first proposal (`Pace::FIRST`: 17 for every attack) four things are new.

- **Grabs and trips have their own limit**, 24. Nothing else may wait longer than before.
- **Nobody is taken to see an attack later than 26 ticks**, whatever their phone says. So a charge and a thrown
  lob never grow, and a jab by 3 ticks at the most.
- **Whoever comes within reach later is waited for too.** In a fight of four that was where blows still came too
  soon.
- **An uneven link begins with a little more**: half of how much later than usual its phone often sees things.
  Most waits are then settled before the attack is first drawn.

## What it does

Seven attacks, 40 of each per link and rule, run through the real host and guest over simulated links. An
attack is fair if it hurts whoever stands still, and if somebody who sets off 330 ms after it shows on their
own screen, or later, still gets away. The second number is how many ticks longer it wound up on average.

| Link | Released | First proposal | Proposed |
|---|---:|---:|---:|
| Good Wi-Fi | 100 %, +4.0 | 100 %, +0.9 | 100 %, +1.1 |
| Bluetooth | 100 %, +7.0 | 100 %, +2.0 | 100 %, +2.2 |
| Bad Wi-Fi | 100 %, +12.0 | 100 %, +5.4 | 100 %, +5.8 |
| Poor Bluetooth | 64.3 %, +12.0 | 86.4 %, +10.3 | 98.9 %, +12.8 |
| Internet, 80 ms there and back | 100 %, +8.0 | 100 %, +2.0 | 100 %, +2.3 |
| Internet, 150 ms | 100 %, +12.0 | 100 %, +4.4 | 100 %, +4.8 |
| Internet, 150 ms, 125 of them to the host | 99.6 %, +12.0 | 100 %, +4.4 | 100 %, +4.8 |
| Internet, 150 ms, 125 of them to the partner | 100 %, +12.0 | 100 %, +4.5 | 100 %, +4.8 |
| Internet, 220 ms | 83.9 %, +12.0 | 100 %, +7.2 | 100 %, +7.7 |
| Internet, 300 ms | 64.6 %, +12.0 | 84.3 %, +9.8 | 100 %, +11.5 |
| Internet, 80 ms, with gaps of 100 ms | 98.2 %, +11.3 | 100 %, +4.2 | 100 %, +4.8 |
| Good Wi-Fi, nothing for 100 ms | 97.1 %, +4.3 | 100 %, +1.3 | 100 %, +1.4 |
| Good Wi-Fi, nothing for 200 ms | 88.2 %, +4.3 | 100 %, +2.4 | 100 %, +2.5 |
| Internet, 80 ms, nothing for 200 ms | 87.9 %, +8.0 | 99.6 %, +4.2 | 100 %, +4.3 |

Over poor Bluetooth it waits slightly longer than the released rule, and is fair where that is not. On every
other link it waits less.

What the separate limit does for the two attacks it is for, fair of 100 and ticks added:

| Link | Trip: released | first | proposed | Grab: released | first | proposed |
|---|---:|---:|---:|---:|---:|---:|
| Poor Bluetooth | 0, +12.0 | 62, +17.0 | 98, +23.4 | 2, +12.0 | 45, +17.0 | 98, +23.6 |
| Internet, 220 ms | 40, +12.0 | 100, +16.0 | 100, +16.8 | 48, +12.0 | 100, +16.0 | 100, +16.7 |
| Internet, 300 ms | 0, +12.0 | 48, +17.0 | 100, +22.0 | 0, +12.0 | 42, +17.0 | 100, +22.0 |

What a poor link costs the others: a minute of a full fight with four bots, 40 times, with one on the host, two
on ordinary links and one on a poor link. Mean ticks added to each attack, and blows that came too soon for
whoever was hit:

| The one / two others | On the one: released | proposed | On the others: released | proposed | Too soon, of 100, for the one: released | proposed | for the others: released | proposed |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| 12 ticks late / 4 late | 11.4 | 0.8 | 3.3 | 0.1 | 0.0 | 0.0 | 0.6 | 0.0 |
| 22 ticks late / 4 late | 11.4 | 2.1 | 3.3 | 0.2 | 16.1 | 0.0 | 0.6 | 0.0 |
| 22 ticks late / 8 late | 11.3 | 1.9 | 6.1 | 0.3 | 3.6 | 0.0 | 0.8 | 0.0 |
| 17 ticks late / 15 late | 11.4 | 1.3 | 8.7 | 0.9 | 3.8 | 0.0 | 4.7 | 0.0 |
| silent / 4 late | 12.0 | 0.0 | 3.5 | 0.1 | 17.6 | 25.0 | 0.0 | 0.0 |

These waits are shorter than in the first table because most attacks in a real fight are long ones. The blows on
the one are few, 26 to 42 in a cell, so those shares are rough. A phone that has fallen silent
for good gets nothing extra from this rule, and the 12 ticks of the released one do not save it either.

## What moves on the screen

The released rule settles a wind-up in its first tick, so it never moves. With this one a strike can be put off
after it is on the partner's screen. 280 attacks per link, seen on the partner's phone:

| Link | Put off once seen, of 100: first | proposed | Nine in ten by no more than, ticks | The most | By more than 3 ticks, of 100: first | proposed |
|---|---:|---:|---:|---:|---:|---:|
| Good Wi-Fi | 5 | 0 | 0 | 1 | 0 | 0 |
| Bluetooth | 22 | 8 | 0 | 1 | 0 | 0 |
| Bad Wi-Fi | 22 | 11 | 1 | 5 | 2 | 1 |
| Poor Bluetooth | 25 | 14 | 1 | 25 | 11 | 1 |
| Internet, 80 ms | 16 | 4 | 0 | 1 | 0 | 0 |
| Internet, 150 ms | 20 | 7 | 0 | 2 | 0 | 0 |
| Internet, 220 ms | 29 | 15 | 1 | 4 | 1 | 0 |
| Internet, 300 ms | 25 | 13 | 1 | 4 | 2 | 0 |
| Internet, 80 ms, with gaps of 100 ms | 24 | 9 | 0 | 12 | 4 | 2 |
| Good Wi-Fi, nothing for 200 ms | 25 | 22 | 2 | 13 | 5 | 5 |

- **Nothing steps back any more.** The pose and the ring on the floor used to follow the new length at once, and
  went back by up to 8.8 % of the wind-up. Now the rest is spread over the time there is
  (`crates/sev-net/src/steady.rs`): they go on from where they were, more slowly. Not one attack in the table went
  back by more than 1 %.
- **A strike that was drawn a few ticks too soon waits** in its first pose, instead of turning into a wind-up
  again. Over poor Bluetooth, 6 of 840 attacks on three sets of seeds still did turn back, with more than a few
  ticks to come, against 3 with the released rule. On the other links none did.
- **The 25 ticks over poor Bluetooth are not the rule's doing.** If the link falls silent for about half a second
  in the middle of a wind-up, the phone draws the strike and then learns that it has not happened. On two other
  sets of seeds that was up to 36 ticks with the released rule and up to 40 with this one.
- **A Lobber's thrown arm no longer jumps.** Over poor Bluetooth it could move by up to 1.04 m in one frame in
  0.4.0, as it landed or when the throw was called off, and by up to 1.23 m with this rule. The test allows about
  0.74 m: 14.5 of 100 landings were over that with the released rule and 56.5 with this one. The phone went back
  to the picture of everybody else too early, and too fast (`crates/sev-net/src/ahead.rs`). Now none is over it
  with either rule, on the same 40 seeds.
- **Warning sounds** that come in several beats are spaced when they begin and do not follow.

## Somebody who cheats

A phone can only say that it has seen something later than it has. Four bots again, 24 fights. The cheat really
sees everything 8 ticks late. Mean ticks added to each attack that can reach it:

| What it confirms | Released | First proposal | Proposed |
|---|---:|---:|---:|
| The truth, 8 ticks late | 7.6 | 0.4 | 0.4 |
| Everything 50 ticks late | 11.4 | 15.6 | 2.7 |
| Nothing of a grab or a trip until it is over | 8.2 | 0.8 | 1.0 |
| Nothing of any attack until it is over | 11.0 | 2.5 | 1.4 |
| Nothing for as long as it is still waited for, then everything | 11.5 | 2.4 | 2.6 |
| Nothing for a second, then everything for a second | 11.4 | 3.2 | 1.3 |
| For comparison, the truth, 22 ticks late | 11.5 | 2.1 | 2.0 |

- **It gains less than today**, and not much more than an honest phone 22 ticks late is given.
- **Grabs and trips are the exception.** A cheat gets up to 24 ticks on those, where 12 is the most today and an
  honest phone 8 ticks late gets 7. There are only 14 to 25 of them in each cell.
- **The others hardly notice.** They wait 0.1 to 0.2 ticks an attack for any of these cheats, 3.2 to 3.4 today.
- **It cannot be told from a bad link.** Whoever says that everything arrives 26 ticks late may be lying or may be
  far away. The rule only limits what the claim is worth.

## What it costs

- **Enough time instead of the same time.** The released rule gives a partner nearly as long as the host has: a
  tenth of a second less at the most, on links up to ordinary Bluetooth. This one promises 330 ms and the way
  out, no more. A partner now has up to 0.11 s less than the host over good Wi-Fi, 0.17 s over Bluetooth and 0.3 s
  over bad Wi-Fi, where the suite allows 0.1, 0.1 and 0.2. Grabs and trips lose no more than before on the links up
  to ordinary Bluetooth. In all of these runs the partner still had a way out. Bad Wi-Fi was measured with the six
  long attacks only (charges, runs, the hop and the slam), not with the short ones.
- **A grab or a trip can wind up for 51 ticks instead of 27.** That happens at around 300 ms and over poor
  Bluetooth, where today those two cannot be answered at all. It has to be looked at on a phone.

## What this does not show

- Every link is simulated. Nothing here has run on a phone, and the internet links are guesses: steady delay,
  jitter, gaps and loss.
- "Seen" means that the phone confirmed the snapshot. Whether it drew it, the host cannot know.
- The staged attacks have one attacker and one partner. The full fight is four bots with steady delays in the
  simulation alone, without a network. What a third player on a good link sees when an attack waits for somebody
  else is measured on the host only.
- The rule was tuned on other seeds than those in the tables. The drawing of a strike that comes too soon was put
  right on the seeds of the first tables, so what moves on the screen was measured on seeds that had not been used.

## Trying it

```sh
SEV_NET_SEEDS=40 SEV_NET_FIRST=3001 cargo test --release -p sev-net fair:: -- --nocapture --test-threads=1
SEV_NET_SEEDS=40 SEV_NET_FIRST=4001 cargo test --release -p sev-net what_it_looks_like -- --nocapture
cargo test --release -p sev-sim --test pace
```

`SEV_RULES` picks the rules to compare: `flat`, or the limit, the limit for grabs and trips, and the latest that
anybody is taken to be, then `c` for whoever comes later and `j5` for half of the unevenness, as in
`SEV_RULES="flat 17,17,99 17,24,26,c,j5"`. The tests fail if the last rule is less fair than the first on any
link, if it waits longer on average where the first is fair already (95 of 100) or by two ticks more where it is
not, if a cheat costs the others more, or if anything drawn goes back.

With `PACE` as it is, `Flat`, 957 tests of the whole suite pass and 38 fail. The same 38 fail in 0.4.0 without this
change. It was run on macOS, where `lan.rs` needs a small fix to build. With `PACE` set to
`Pace::Needed(Pace::PROPOSED)` 938 pass and 57 fail. Two of the 38 pass then
(`what_is_announced_is_what_comes` and `few_blows_are_shown_that_the_host_had_cut_short`), and 21 others fail:

- **10 expect the released rule**: that no other is switched on, or that a wind-up is longer by exactly the whole
  delay. The two that look for a way out in the Bathhouse and at the Fair are among them. They still find one
  every time, and fail on the length alone. Four stop in their setup, and hold in a copy whose setup allows for
  what an attack really waited.
- **8 ask that a partner has nearly as long as the host**: five of `a_partners_warning_*`,
  `a_partner_gets_out_of_every_short_attack_that_the_host_gets_out_of` and both of
  `a_partner_can_wait_nearly_as_long_as_the_host`. This rule gives that up on purpose. They would need new limits.
- **3 are chance, or at their limit with either rule.** Over more seeds there is no real difference.
  `what_matters_most_is_heard_in_time_on_a_narrow_radio` passes with both rules over 80 seeds.
  `whoever_joined_hears_of_their_own_bumps_at_once_and_only_once` allows 0.15 m, and over 40 seeds its worst link
  has 0.147 with the released rule and 0.151 with this one: just under, and just over.
  `called_off_or_turned_to_the_next_both_phones_have_it_right` fails with the released rule as well if it plays
  the same game (seed 11).
