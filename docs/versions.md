# Versions

Every new version that is put on a device gets a number of its own, higher than every one before it (the exceptions so far are below): in `Cargo.toml`, on the first page of the game and in Android's list of apps. A version is written down here as soon as it is on a device. From then on `tools/build-apk.sh` builds that number, or a lower one, only from the commit that stands here.

Devices with different versions of the messages cannot play together: all players in a shared game have to update. A build that listens to launch arguments (`DIAG=1`) carries `-test` behind its number.

| Number | Commit | App | Messages | On devices since | What is new |
|---|---|---|---|---|---|
| 0.1.0 | 8fac7e3 | normal | 5 | 23 December 2026 | The first game: the Lantern Fair, nights and Endless, up to four on one Wi-Fi |
| 0.1.0 | f4988ef | Try-out | 5 | 25 December 2026 | A small app of its own for one player |
| 0.1.0 | 887b77a | normal | 5 | 26 December 2026 | The first game, repaired |
| 0.2.0 | 51faa5a | normal | 9 | 26 December 2026 | Drawing of arms, legs and swords put right; hits, cuts and pauses reach the partner in time; a phone that was lost gets back in |
| 0.3.0 | a517d2e | normal | 10 | 28 December 2026 | Samurai and zombies have bodies that push against each other; the Rammer comes; warnings are not drowned; the own samurai of whoever joined slides instead of jumping |
| 0.3.0 | 95993e1 | normal | 10 | 28 December 2026 | The same version once more, signed with the release key: the first on GitHub and Zapstore |
| 0.4.0 | fc946ee | normal | 11 | 30 December 2026 | The Lobber comes, which picks up arms and hands and throws them at a circle on the floor; the Rammer breaks off its charge when its target leaves; the records of a shared game are kept more reliably |
| 0.5.0 | b8673ff | normal | 11 | 31 December 2026 | Last until dawn: the clock counts down, the sun comes up and every zombie crumbles to ash; the first zombie comes at once, and an arrow shows where; a phone that joined waits to hear how the night ended |

Exceptions: the first three were given the same number. 0.3.0 was built from two commits, first with the debug key and then with the release key. 0.4.0 is on two test phones with the debug key, from an earlier commit than the release.

0.2.1 is kept free for the way back from 0.2.0: 887b77a once more, under a number that Android takes over 0.2.0. It is on no device.

Everything before the second row of 0.3.0 was signed with a debug key. Android takes no update from one key to the other: those copies have to be uninstalled first.

0.3.1 is kept free for the way back from 0.3.0: 51faa5a once more, under a number that Android takes over 0.3.0. After it, or beside it, the next new version is 0.3.2 or higher.

Before the release of 0.4.0, a copy of 9d71a14 with that number, signed with the debug key, was put on two test phones. It has to be uninstalled there before the released 0.4.0 can go on.
